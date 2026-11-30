//! Timed microphone stand-in for the controller script.

use crate::voice_input::Event;

/// A scripted wake, utterance or silent capture window.
#[derive(Clone, Copy, Debug)]
pub enum Recognition<'a> {
    /// Hear the wake phrase after a short pause.
    Wake,
    /// Capture speech and return the scripted transcription of the captured audio.
    Speech {
        /// Milliseconds from the start of listening to the first speech.
        onset_ms: u64,
        /// Milliseconds of speech available after onset.
        duration_ms: u64,
        /// Transcript available from the portion captured.
        text: &'a str,
    },
    /// Hear nothing before the command window expires.
    Silence,
}

impl<'a> Recognition<'a> {
    /// Waits for recognition, applying the same capture limits to commands and answers.
    pub async fn hear<F>(self, wait: impl FnOnce(u64) -> F) -> Event<'a>
    where
        F: Future<Output = ()>,
    {
        const WAIT_MS: u64 = 10_000;
        const MAX_CAPTURE_MS: u64 = 30_000;

        let (delay, event) = match self {
            Self::Wake => (2_000, Event::WakeAccepted),
            Self::Speech {
                onset_ms,
                duration_ms,
                text,
            } if onset_ms <= WAIT_MS => (
                onset_ms + duration_ms.min(MAX_CAPTURE_MS),
                Event::Command(text),
            ),
            Self::Silence | Self::Speech { .. } => (WAIT_MS, Event::CommandMissed),
        };
        wait(delay).await;
        event
    }
}

const fn command(text: &str) -> Recognition<'_> {
    Recognition::Speech {
        onset_ms: 1_000,
        duration_ms: 1_000,
        text,
    }
}

/// What the firmware hears across three conversations, in order.
pub static RECOGNITION: &[Recognition<'static>] = &[
    Recognition::Wake,
    command("turn on the lamp"),
    command("the floor one"),
    // The conversation ended, so the next command needs a fresh wake.
    command("turn off the floor lamp"),
    Recognition::Wake,
    command("turn off the floor lamp"),
    Recognition::Wake,
    command("turn on the lamp"),
    Recognition::Silence,
];
