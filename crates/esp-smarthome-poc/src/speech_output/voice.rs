//! PicoTTS speech played through the speaker amplifier.

use alloc::vec::Vec;
use core::fmt;

use embassy_time::Instant;
use esp_smarthome::speech_output::{AudioOutput, prepare_reply};
use esp_smarthome_hw::esp32s3::Speaker;
use esp_smarthome_hw::{Speaker as _, Switch as _};
use log::{info, warn};
use picotts::Engine;

/// Samples initially reserved for the speech of a reply: 10 s at 16 kHz.
///
/// The buffer is larger than any internal heap region, so it lands in PSRAM
/// and leaves the internal RAM to the speech recognition.
const RESERVED_SAMPLES: usize = 10 * picotts::SAMPLE_RATE_HZ as usize;

// 128 KiB is the largest internal region, `WORK_HEAP_SIZE` of the speech heap.
const _: () = assert!(RESERVED_SAMPLES * size_of::<i16>() > 128 * 1024);

// The speaker driver must play the speech at the rate PicoTTS synthesizes it.
const _: () = assert!(
    esp_smarthome_hw::SAMPLE_RATE_HZ == picotts::SAMPLE_RATE_HZ,
    "the speaker driver and PicoTTS must use the same sample rate"
);

/// The synthesizer, the speaker and the speech of the current reply.
pub struct Voice {
    engine: Engine,
    speaker: Speaker,
    pcm: Vec<i16>,
}

impl fmt::Debug for Voice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Voice").finish_non_exhaustive()
    }
}

impl Voice {
    /// Loads the US English voice.
    ///
    /// # Panics
    ///
    /// Panics when the voice is invalid or the engine does not fit in the heap.
    pub fn new(speaker: Speaker) -> Self {
        let engine = Engine::en_us()
            .unwrap_or_else(|error| panic!("speech synthesis failed to load: {error}"));
        info!("speech synthesis ready");
        Self {
            engine,
            speaker,
            pcm: Vec::new(),
        }
    }
}

impl AudioOutput for Voice {
    #[expect(
        clippy::cast_precision_loss,
        reason = "the durations are only logged, with one or two decimals"
    )]
    fn synthesize(&mut self, text: &str) -> bool {
        info!("synthesizing {text:?}");
        let start = Instant::now();
        match prepare_reply(&mut self.pcm, |pcm| {
            pcm.try_reserve_exact(RESERVED_SAMPLES)
                .map_err(|_error| picotts::Error::OutputFull)?;
            self.engine.synthesize(text, pcm)
        }) {
            Ok(true) => {}
            Ok(false) => {
                warn!("synthesis produced no audible speech");
                return false;
            }
            Err(error) => {
                warn!("synthesis failed: {error}");
                return false;
            }
        }
        let millis = start.elapsed().as_millis();
        let seconds = self.pcm.len() as f32 / picotts::SAMPLE_RATE_HZ as f32;
        // Real-time factor: processing time over audio time.
        let rtf = millis as f32 / 1_000.0 / seconds;
        info!("synthesized {seconds:.1} s of speech in {millis} ms (RTF {rtf:.2})");
        true
    }

    fn enable_amp(&mut self) -> bool {
        if let Err(error) = self.speaker.turn_on() {
            warn!("amplifier did not wake: {error}");
            return false;
        }
        info!("amplifier on");
        true
    }

    async fn play(&mut self) -> bool {
        if let Err(error) = self.speaker.play(&self.pcm).await {
            warn!("playback failed: {error}");
            return false;
        }
        true
    }

    fn shut_down_amp(&mut self) {
        if let Err(error) = self.speaker.turn_off() {
            warn!("amplifier did not shut down: {error}");
        }
        // Release long replies and partial speech before listening again.
        if self.pcm.capacity() > RESERVED_SAMPLES {
            self.pcm = Vec::new();
        }
        info!("amplifier off");
    }
}
