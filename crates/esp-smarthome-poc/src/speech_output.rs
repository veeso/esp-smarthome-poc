//! The `SpeechOutput` service, which speaks each reply with PicoTTS.

mod voice;

use alloc::boxed::Box;

use esp_smarthome::speech_output::speak_step;
use esp_smarthome_hw::esp32s3::Speaker;

use self::voice::Voice;
use crate::channels::{FINISHED, REPLIES};

/// The hardware that [`run`] drives.
#[derive(Debug)]
pub struct Service {
    voice: Voice,
}

impl Service {
    /// Loads the voice and sets up the playback.
    ///
    /// The service lives as long as the program, so call this once, after the
    /// heaps are set up.
    ///
    /// # Panics
    ///
    /// Panics when the voice is invalid or the engine does not fit in the heap.
    pub fn new(speaker: Speaker) -> &'static mut Self {
        Box::leak(Box::new(Self {
            voice: Voice::new(speaker),
        }))
    }
}

/// Speaks each reply, and reports when it is done.
#[embassy_executor::task]
pub async fn run(service: &'static mut Service) {
    loop {
        speak_step(&REPLIES, &FINISHED, &mut service.voice).await;
    }
}
