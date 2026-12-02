//! Maps the Oído models from their flash partitions.
//!
//! The acoustic and the language model live in the `oido_am` and `oido_lm` data
//! partitions. This reduces the application image by about 7 MB.
//! `just run` writes them before it flashes the firmware. The module maps the
//! partitions into the data bus after PSRAM and reads the models in place, because
//! copying them would consume another 6.89 MiB of PSRAM.

mod flash_map;

use esp_smarthome::flash_map::Region;
use esp_smarthome_speech::models::FlashModel;
use log::info;

/// The verified Oído model payloads, borrowed directly from flash.
#[derive(Debug, Clone, Copy)]
pub struct SpeechModels {
    /// The bytes of the acoustic model.
    pub acoustic: &'static [u8],
    /// The bytes of the language model.
    pub language: &'static [u8],
}

/// Maps the `oido_am` and `oido_lm` partitions.
///
/// Call it once, after `heap::init`, so that the pages follow the PSRAM mapping, and
/// never write the partitions afterwards.
///
/// # Panics
///
/// Panics when the partitions do not fit in the free MMU pages or a payload
/// differs from its pinned model.
pub fn map(partitions: [Region; 2]) -> SpeechModels {
    // SAFETY: this is the only call. The caller runs it after `heap::init` mapped PSRAM,
    // nothing writes the partitions afterwards, and nothing else maps pages after them.
    let [acoustic, language] = unsafe { flash_map::map_partitions(partitions) };
    let acoustic = FlashModel::Acoustic.payload(acoustic).expect(
        "invalid oido_am model in flash; write the models and the firmware with `just run`",
    );
    let language = FlashModel::Language.payload(language).expect(
        "invalid oido_lm model in flash; write the models and the firmware with `just run`",
    );
    info!(
        "speech models: mapped {acoustic} + {language} bytes",
        acoustic = acoustic.len(),
        language = language.len()
    );
    SpeechModels { acoustic, language }
}
