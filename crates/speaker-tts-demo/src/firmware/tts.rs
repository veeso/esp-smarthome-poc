//! Text-to-speech with the embedded PicoTTS voice.

use alloc::vec::Vec;
use core::fmt;

use embassy_time::Instant;
use log::{info, warn};
use picotts::Engine;

/// The speech synthesizer, which speaks one text at a time.
pub struct Tts {
    engine: Engine,
}

impl fmt::Debug for Tts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tts").finish_non_exhaustive()
    }
}

impl Tts {
    /// Loads the US English voice.
    ///
    /// # Panics
    ///
    /// Panics when the voice is invalid or the engine does not fit in the heap.
    pub fn load() -> Self {
        let engine = Engine::en_us()
            .unwrap_or_else(|error| panic!("speech synthesis failed to load: {error}"));
        info!("speech synthesis ready");
        Self { engine }
    }

    /// Speaks `text` as 16 kHz samples and logs how long it took.
    ///
    /// Returns no samples when the synthesis fails.
    #[expect(
        clippy::cast_precision_loss,
        reason = "the durations are only logged, with one or two decimals"
    )]
    pub fn synthesize(&mut self, text: &str) -> Vec<i16> {
        info!("synthesizing {text:?}");
        let start = Instant::now();
        let mut pcm = Vec::new();
        match self.engine.synthesize(text, &mut pcm) {
            Ok(()) => {
                let millis = start.elapsed().as_millis();
                let seconds = pcm.len() as f32 / picotts::SAMPLE_RATE_HZ as f32;
                // Real-time factor: processing time over audio time.
                let rtf = millis as f32 / 1_000.0 / seconds;
                info!("synthesized {seconds:.1} s of speech in {millis} ms (RTF {rtf:.2})");
                pcm
            }
            Err(error) => {
                warn!("synthesis failed: {error}");
                Vec::new()
            }
        }
    }
}
