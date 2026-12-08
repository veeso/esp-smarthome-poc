//! Reads the model locations from the controller's partition table.

use alloc::vec;

use esp_bootloader_esp_idf::partitions::{
    self, FlashStorage, PARTITION_TABLE_MAX_LEN, PartitionEntry,
};
use esp_smarthome::flash_map::Region;
use esp_smarthome::model_partitions;

/// The partitions that hold the models.
pub struct Partitions {
    /// The `model` partition, which holds the packed command model.
    pub command: PartitionEntry,
    /// The Oído acoustic and language models, in mapping order.
    pub speech: [Region; 2],
}

/// Reads the table once and releases its buffer before the models are loaded.
///
/// # Panics
///
/// Panics when the table cannot be read, or when a model partition is missing.
pub fn read(flash: &mut FlashStorage<'_>) -> Partitions {
    // On the heap, because the firmware denies large stack frames.
    let mut buffer = vec![0u8; PARTITION_TABLE_MAX_LEN];
    let table = partitions::read_partition_table(flash, &mut buffer).unwrap_or_else(|error| {
        panic!("cannot read the partition table: {error}; check the flash size in the log above")
    });
    let models = model_partitions::find(|label| {
        let partition = table.iter().find(|entry| entry.label_as_str() == label)?;
        Some(Region {
            offset: partition.offset(),
            len: partition.len(),
        })
    });
    let command = table
        .iter()
        .find(|entry| entry.offset() == models.command.offset)
        .expect("`find` returns the offset of a table entry");
    Partitions {
        command,
        speech: models.speech,
    }
}
