//! Loads the potion-base-2M model from its flash partition.
//!
//! The model lives in the `model` data partition and not in the firmware
//! image, because the image and the model together pass the size of the app
//! partition. `just run` writes the model to the partition before it flashes
//! the firmware. The module copies the model into PSRAM, because the Oído
//! partitions use the MMU pages that follow the PSRAM mapping.

use alloc::boxed::Box;
use alloc::vec;
use core::fmt;

use embassy_time::Instant;
use esp_agent::model::{Model, ModelError};
use esp_bootloader_esp_idf::partitions::{self, FlashRegion, FlashStorage, PartitionEntry};
use esp_smarthome::model_image::{HEADER_LEN, image_len};
use log::info;

/// Label of the data partition that holds the packed model.
const MODEL_PARTITION: &str = "model";

/// Why the model could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    /// The `model` partition could not be read.
    Read(partitions::Error),
    /// The partition does not hold a model image, as when it was never written.
    Image(ModelError),
}

impl LoadError {
    /// Tells whether writing the model with `just run` can fix the error.
    ///
    /// It can when the partition holds no model. It cannot when
    /// the flash itself could not be read.
    pub const fn is_fixed_by_flashing(&self) -> bool {
        matches!(self, Self::Image(_))
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) => {
                write!(
                    f,
                    "cannot read the `{MODEL_PARTITION}` partition: {error:?}"
                )
            }
            Self::Image(error) => {
                write!(
                    f,
                    "the `{MODEL_PARTITION}` partition holds no model: {error}"
                )
            }
        }
    }
}

/// Copies the packed model from flash into PSRAM and loads it.
///
/// The copy is leaked, because a [`Model`] points at its data for the rest of
/// the run. The reads go through the partition region, which stages them in a
/// DRAM buffer, because the flash driver rejects a buffer in PSRAM.
///
/// # Errors
///
/// - [`LoadError::Read`] when the partition cannot be opened or read.
/// - [`LoadError::Image`] when the partition does not hold a model image.
pub fn load(flash: &mut FlashStorage<'_>, partition: PartitionEntry) -> Result<Model, LoadError> {
    let started = Instant::now();
    let bytes = read_image(flash, partition)?;
    let model = Model::from_bytes(bytes).map_err(LoadError::Image)?;

    info!(
        "agent model: {size} bytes from flash in {ms} ms, {vocab_size} tokens x {dim} dims",
        size = bytes.len(),
        ms = started.elapsed().as_millis(),
        vocab_size = model.vocab_size(),
        dim = model.dim(),
    );
    Ok(model)
}

/// Copies the packed image from flash into PSRAM and leaks it.
///
/// It is a function of its own to keep its buffers out of the stack frame of [`load`].
#[inline(never)]
fn read_image(
    flash: &mut FlashStorage<'_>,
    partition: PartitionEntry,
) -> Result<&'static [u8], LoadError> {
    let mut region = partition.as_flash_region(flash).map_err(LoadError::Read)?;
    let len = read_image_len(&mut region, partition.offset())?;

    // The 8 MiB do not fit internal RAM, so the allocator places them in PSRAM.
    let mut bytes = vec![0u8; len].into_boxed_slice();
    region.read(0, &mut bytes).map_err(LoadError::Read)?;
    Ok(Box::leak(bytes))
}

/// Reads the packed image length before allocating its buffer in PSRAM.
///
/// `offset` is where the partition starts on flash, for the log.
#[inline(never)]
fn read_image_len(region: &mut FlashRegion<'_, '_>, offset: u32) -> Result<usize, LoadError> {
    let partition_len = region.partition_size();
    if partition_len < HEADER_LEN {
        return Err(LoadError::Image(ModelError::Truncated));
    }
    let mut header = [0; HEADER_LEN];
    region.read(0, &mut header).map_err(LoadError::Read)?;
    let len = image_len(&header, partition_len).map_err(LoadError::Image)?;
    info!("agent model: reading {len} bytes at {offset:#x}");
    Ok(len)
}
