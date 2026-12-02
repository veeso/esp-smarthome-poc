//! Speech-to-text with Oído models that the caller provides.

use alloc::boxed::Box;
use alloc::string::String;
use core::fmt;

use embassy_time::Instant;
use log::{info, warn};
use oido::{BeamConfig, Decoding, LanguageModel, Model, Parallel, Transcriber};

use crate::heap::InternalReserve;
pub use crate::models::LoadError;

/// The speech engine, which transcribes one utterance at a time.
pub struct SpeechToText {
    transcriber: Transcriber<'static>,
}

impl fmt::Debug for SpeechToText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpeechToText").finish_non_exhaustive()
    }
}

impl SpeechToText {
    /// Parses the models and sets up the beam search on `parallel`.
    ///
    /// `acoustic` and `language` are the bytes of the Oído acoustic and
    /// language models, aligned to 16 bytes. Call this once, because the
    /// parsed models live as long as the program.
    ///
    /// # Errors
    ///
    /// Returns a [`LoadError`] when a model is invalid or the decoder does not
    /// fit in the heap.
    #[expect(
        clippy::large_stack_frames,
        reason = "one-time model setup uses the main core's boot stack"
    )]
    pub fn load(
        parallel: &'static dyn Parallel,
        acoustic: &'static [u8],
        language: &'static [u8],
    ) -> Result<Self, LoadError> {
        let _reserve = InternalReserve::take();
        let model: &'static Model<'static> = Box::leak(Box::new(
            Model::parse(acoustic).map_err(LoadError::AcousticModel)?,
        ));
        let language_model: &'static LanguageModel<'static> = Box::leak(Box::new(
            LanguageModel::parse(language).map_err(LoadError::LanguageModel)?,
        ));
        let decoding = Decoding::Beam {
            language_model: Some(language_model),
            config: BeamConfig::default(),
        };
        let transcriber = Transcriber::new(model, decoding)
            .map_err(LoadError::Decoder)?
            .with_parallel(parallel);
        info!("speech engine ready");
        Ok(Self { transcriber })
    }

    /// Transcribes 16 kHz audio and logs how long it took.
    ///
    /// Returns an empty text when the transcription fails.
    #[expect(
        clippy::cast_precision_loss,
        reason = "the durations are only logged, with two decimals"
    )]
    pub fn transcribe(&mut self, pcm: &[i16]) -> String {
        let seconds = pcm.len() as f32 / oido::SAMPLE_RATE_HZ as f32;
        // The chip is slow at this, so say what it is busy with.
        info!("transcribing {seconds:.1} s of audio");
        let start = Instant::now();
        match self.transcriber.transcribe(pcm) {
            Ok(text) => {
                let millis = start.elapsed().as_millis();
                // Real-time factor: processing time over audio time.
                let rtf = millis as f32 / 1_000.0 / seconds;
                info!("transcribed {seconds:.1} s of audio in {millis} ms (RTF {rtf:.2})");
                text
            }
            Err(error) => {
                warn!("transcription failed: {error}");
                String::new()
            }
        }
    }
}
