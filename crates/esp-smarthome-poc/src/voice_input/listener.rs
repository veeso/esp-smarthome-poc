//! Drives the wake detector and the command capture with the microphone.

use alloc::string::String;

use embassy_time::{Duration, Timer};
use esp_smarthome::voice_input::command_capture::COMMAND_WAIT_MS;
use esp_smarthome::voice_input::listener::AudioInput;
use esp_smarthome::voice_input::speech::SpeechEvent;
use esp_smarthome::voice_input::wake_phrase::WAKE_PHRASE;
use esp_smarthome_speech::capture::{COMMAND_CAPACITY, WAKE_CAPACITY};
use esp_smarthome_speech::microphone::{CaptureError, Microphone};
use esp_smarthome_speech::speech_to_text::SpeechToText;
use log::{info, warn};

/// Pause before the capture is retried after a failure.
const RETRY_DELAY_MS: u64 = 500;

/// Hears the wake phrase and the commands.
///
/// The microphone runs only while one of the methods listens.
#[derive(Debug)]
pub struct Listener {
    microphone: Microphone,
    stt: SpeechToText,
    /// The text of the latest transcription.
    transcript: String,
}

impl Listener {
    /// Listens with `microphone` and transcribes with `stt`.
    #[expect(
        clippy::large_stack_frames,
        reason = "initializing the listener moves the decoder on the main core stack"
    )]
    pub const fn new(microphone: Microphone, stt: SpeechToText) -> Self {
        Self {
            microphone,
            stt,
            transcript: String::new(),
        }
    }
}

impl AudioInput for Listener {
    type Error = CaptureError;

    async fn start_wake(&mut self) -> bool {
        if let Err(error) = self.microphone.start(WAKE_CAPACITY).await {
            warn!("capture did not start: {error}");
            return false;
        }
        info!("listening for {WAKE_PHRASE:?}");
        true
    }

    async fn retry_delay(&mut self) {
        Timer::after(Duration::from_millis(RETRY_DELAY_MS)).await;
    }

    async fn start_command(&mut self) -> bool {
        if let Err(error) = self.microphone.start(COMMAND_CAPACITY).await {
            warn!("capture did not start: {error}");
            return false;
        }
        info!(
            "listening for a command ({seconds} s)",
            seconds = COMMAND_WAIT_MS / 1_000
        );
        true
    }

    async fn next_speech(&mut self) -> Result<Option<SpeechEvent>, CaptureError> {
        self.microphone
            .next_speech()
            .await
            .inspect_err(|error| warn!("capture failed: {error}"))
    }

    fn stop(&mut self) {
        self.microphone.stop();
    }

    fn transcribe(&mut self) -> &str {
        self.transcript = self.stt.transcribe(self.microphone.utterance());
        info!("transcript: {text:?}", text = self.transcript);
        &self.transcript
    }
}
