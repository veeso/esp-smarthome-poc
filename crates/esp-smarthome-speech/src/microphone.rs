//! The microphone of the voice input, with its filter and speech detection.

use alloc::boxed::Box;
use alloc::vec;
use core::error::Error;
use core::fmt;

use embassy_time::{Duration, with_timeout};
use esp_smarthome::voice_input::high_pass::HighPass;
use esp_smarthome::voice_input::speech::SpeechEvent;
use esp_smarthome_hw::esp32s3::Mic;
use esp_smarthome_hw::{MicError, Microphone as _};
use oido::{BLOCK_SAMPLES, SegmentEvent, Segmenter};

use crate::capture::{COMMAND_CAPACITY, READ_TIMEOUT_MS, SEGMENTER_CONFIG, START_TIMEOUT_MS};

/// Why a capture failed.
#[derive(Clone, Copy, Debug)]
pub enum CaptureError {
    /// The driver reported an error.
    Mic(MicError),
    /// The microphone did not answer in time.
    Timeout,
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mic(error) => fmt::Display::fmt(error, f),
            Self::Timeout => f.write_str("microphone timed out"),
        }
    }
}

impl Error for CaptureError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Mic(error) => Some(error),
            Self::Timeout => None,
        }
    }
}

/// Records one utterance at a time and tells when speech comes and goes.
///
/// A failed capture leaves the microphone stopped.
pub struct Microphone {
    mic: Mic,
    /// Filters the audio before the segmenter and the transcription.
    high_pass: HighPass,
    segmenter: Segmenter<'static>,
    block: Box<[i16; BLOCK_SAMPLES]>,
}

impl fmt::Debug for Microphone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Microphone").finish_non_exhaustive()
    }
}

impl Microphone {
    /// Sets up the capture of `mic`.
    ///
    /// The utterance buffer lives as long as the program and is large enough to
    /// land in PSRAM, so call this once.
    #[must_use]
    pub fn new(mic: Mic) -> Self {
        let utterance = vec![0; COMMAND_CAPACITY].leak();
        Self {
            mic,
            high_pass: HighPass::new(),
            segmenter: Segmenter::with_config(utterance, SEGMENTER_CONFIG),
            block: Box::new([0; BLOCK_SAMPLES]),
        }
    }

    /// Starts a fresh capture of at most `capacity` samples.
    ///
    /// # Errors
    ///
    /// Fails when the microphone does not start in time.
    pub async fn start(&mut self, capacity: usize) -> Result<(), CaptureError> {
        self.segmenter.restart(capacity);
        match with_timeout(Duration::from_millis(START_TIMEOUT_MS), self.mic.start()).await {
            Ok(Ok(())) => {
                self.high_pass.reset();
                Ok(())
            }
            Ok(Err(error)) => Err(self.fail(CaptureError::Mic(error))),
            Err(_timeout) => Err(self.fail(CaptureError::Timeout)),
        }
    }

    /// Records the next block, and returns what the segmenter heard in it.
    ///
    /// # Errors
    ///
    /// Fails when no block arrives.
    pub async fn next_speech(&mut self) -> Result<Option<SpeechEvent>, CaptureError> {
        let read = self.mic.read_block(&mut self.block);
        match with_timeout(Duration::from_millis(READ_TIMEOUT_MS), read).await {
            Ok(Ok(())) => {
                self.high_pass.process(&mut self.block[..]);
                Ok(match self.segmenter.feed(&self.block[..]) {
                    SegmentEvent::Idle => None,
                    SegmentEvent::SpeechStarted => Some(SpeechEvent::SpeechStarted),
                    SegmentEvent::SpeechDropped => Some(SpeechEvent::SpeechDropped),
                    SegmentEvent::UtteranceReady => Some(SpeechEvent::UtteranceReady),
                })
            }
            Ok(Err(error)) => Err(self.fail(CaptureError::Mic(error))),
            Err(_timeout) => Err(self.fail(CaptureError::Timeout)),
        }
    }

    /// Returns whether the microphone is still recording.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.mic.is_running()
    }

    /// Stops the capture, if it runs.
    pub fn stop(&mut self) {
        self.mic.stop();
    }

    /// Returns what was recorded of the utterance.
    #[must_use]
    pub fn utterance(&self) -> &[i16] {
        self.segmenter.utterance()
    }

    /// Stops the capture that failed with `error`.
    fn fail(&mut self, error: CaptureError) -> CaptureError {
        self.mic.stop();
        error
    }
}
