//! Loads the potion-base-2M model from its flash partition.
//!
//! The model lives in the `model` data partition and not in the firmware
//! image, because the image and the model together pass the 16 MB limit of an
//! app partition. `just run` writes the model to the partition before it
//! flashes the firmware. The module copies the model into PSRAM, because PSRAM
//! takes the address range where esp-agent's example maps the partition in
//! place.

use alloc::boxed::Box;
use alloc::vec;
use core::fmt;

use embassy_time::Instant;
use esp_agent::{Model, ModelError};
use esp_bootloader_esp_idf::partitions::{self, PARTITION_TABLE_MAX_LEN};
use esp_hal::peripherals::FLASH;
use esp_smarthome::model_image::{HEADER_LEN, image_len};
use esp_storage::{FlashStorage, FlashStorageError};
use log::info;

/// Label of the data partition that holds the packed model.
const MODEL_PARTITION: &str = "model";

/// Why the model could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    /// The partition table could not be read.
    Table(partitions::Error),
    /// The partition table has no `model` partition.
    Missing,
    /// The `model` partition could not be read.
    Read(FlashStorageError),
    /// The partition does not hold a model image, as when it was never written.
    Image(ModelError),
}

impl LoadError {
    /// Tells whether writing the model with `just run` can fix the error.
    ///
    /// It can when the partition is missing or holds no model. It cannot when
    /// the flash itself could not be read.
    pub const fn is_fixed_by_flashing(&self) -> bool {
        matches!(self, Self::Missing | Self::Image(_))
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Table(error) => write!(f, "cannot read the partition table: {error}"),
            Self::Missing => write!(
                f,
                "the partition table has no `{MODEL_PARTITION}` partition"
            ),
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
/// the run.
///
/// # Errors
///
/// - [`LoadError::Table`] when the partition table cannot be read.
/// - [`LoadError::Missing`] when the table has no `model` partition.
/// - [`LoadError::Read`] when the flash read fails.
/// - [`LoadError::Image`] when the partition does not hold a model image.
pub fn load(flash: FLASH<'static>) -> Result<Model, LoadError> {
    let started = Instant::now();
    let mut flash = FlashStorage::new(flash);
    let (offset, partition_len) = find_model_partition(&mut flash)?;
    let len = read_image_len(&mut flash, offset, partition_len)?;

    // The 8 MiB do not fit internal RAM, so the allocator places them in PSRAM.
    let mut bytes = vec![0u8; len].into_boxed_slice();
    flash.read(offset, &mut bytes).map_err(LoadError::Read)?;
    let bytes: &'static [u8] = Box::leak(bytes);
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

/// Reads the packed image length before allocating its buffer in PSRAM.
#[inline(never)]
fn read_image_len(
    flash: &mut FlashStorage<'_>,
    offset: u32,
    partition_len: usize,
) -> Result<usize, LoadError> {
    if partition_len < HEADER_LEN {
        return Err(LoadError::Image(ModelError::Truncated));
    }
    let mut header = [0; HEADER_LEN];
    flash.read(offset, &mut header).map_err(LoadError::Read)?;
    let len = image_len(&header, partition_len).map_err(LoadError::Image)?;
    info!("agent model: reading {len} bytes at {offset:#x}");
    Ok(len)
}

/// Finds the offset and the length of the `model` partition.
///
/// It is a function of its own so that the partition table buffer does not
/// share a stack frame with the load.
#[inline(never)]
fn find_model_partition(flash: &mut FlashStorage<'_>) -> Result<(u32, usize), LoadError> {
    info!(
        "flash: {capacity} bytes detected",
        capacity = flash.capacity()
    );
    // On the heap, because the firmware denies large stack frames.
    let mut buffer = vec![0u8; PARTITION_TABLE_MAX_LEN];
    let table = partitions::read_partition_table(flash, &mut buffer).map_err(LoadError::Table)?;
    let partition = table
        .iter()
        .find(|partition| partition.label_as_str() == MODEL_PARTITION)
        .ok_or(LoadError::Missing)?;
    Ok((partition.offset(), partition.len() as usize))
}
