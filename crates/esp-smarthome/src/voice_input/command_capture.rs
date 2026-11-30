//! Decides when the recording of a command ends.
//!
//! A [`CommandCapture`] covers one command window: the wait for the command to
//! start, and the command itself. The caller owns the microphone and the clock.

use crate::voice_input::speech::SpeechEvent;

/// How long a command may take to start, in milliseconds.
pub const COMMAND_WAIT_MS: u64 = 10_000;

/// Longest command, from its onset, in milliseconds.
pub const COMMAND_MAX_MS: u64 = 30_000;

/// How a command window ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureOutcome {
    /// A command was recorded and can be transcribed.
    Recorded,
    /// No command started in time.
    Silence,
}

/// Follows the recording of one command.
///
/// Times are milliseconds of any clock that does not go back. Any input not
/// listed here returns `None` and changes nothing.
///
/// - No speech: [`SpeechEvent::SpeechStarted`] records the onset. A tick
///   [`COMMAND_WAIT_MS`] after the start of the wait returns
///   [`CaptureOutcome::Silence`].
/// - Speech: [`SpeechEvent::SpeechDropped`] forgets the onset, so the wait
///   still counts from its start. [`SpeechEvent::UtteranceReady`], or a tick
///   [`COMMAND_MAX_MS`] after the onset, returns [`CaptureOutcome::Recorded`].
///
/// Drop the capture after its first outcome: later calls are not guarded.
///
/// # Examples
///
/// ```
/// use esp_smarthome::voice_input::command_capture::{CaptureOutcome, CommandCapture};
/// use esp_smarthome::voice_input::speech::SpeechEvent;
///
/// let mut capture = CommandCapture::new(0);
/// assert_eq!(capture.on_speech(SpeechEvent::SpeechStarted, 2_000), None);
/// assert_eq!(
///     capture.on_speech(SpeechEvent::UtteranceReady, 4_000),
///     Some(CaptureOutcome::Recorded)
/// );
/// ```
#[derive(Debug)]
pub struct CommandCapture {
    /// When the wait for the command began.
    wait_from: u64,
    /// When the speech that is being recorded began.
    onset: Option<u64>,
}

impl CommandCapture {
    /// Creates a capture whose wait starts at `now_ms`.
    ///
    /// Create it once the microphone listens, so that no word is lost.
    #[must_use]
    pub const fn new(now_ms: u64) -> Self {
        Self {
            wait_from: now_ms,
            onset: None,
        }
    }

    /// Restarts the wait at `now_ms` if no speech is being recorded.
    pub fn restart_wait(&mut self, now_ms: u64) {
        if self.onset.is_none() {
            self.wait_from = now_ms;
        }
    }

    /// Applies what the segmenter heard at `now_ms`.
    pub fn on_speech(&mut self, event: SpeechEvent, now_ms: u64) -> Option<CaptureOutcome> {
        match (self.onset, event) {
            (None, SpeechEvent::SpeechStarted) => {
                if now_ms.saturating_sub(self.wait_from) > COMMAND_WAIT_MS {
                    return Some(CaptureOutcome::Silence);
                }
                self.onset = Some(now_ms);
                None
            }
            (Some(_), SpeechEvent::SpeechDropped) => {
                self.onset = None;
                None
            }
            (Some(_), SpeechEvent::UtteranceReady) => Some(CaptureOutcome::Recorded),
            _ => None,
        }
    }

    /// Ends the window when the wait or the command is over at `now_ms`.
    pub fn on_tick(&mut self, now_ms: u64) -> Option<CaptureOutcome> {
        let (since, limit, outcome) = match self.onset {
            Some(onset) => (onset, COMMAND_MAX_MS, CaptureOutcome::Recorded),
            None => (self.wait_from, COMMAND_WAIT_MS, CaptureOutcome::Silence),
        };
        (now_ms.saturating_sub(since) >= limit).then_some(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_accept_speech_at_the_deadline_and_reject_later_onsets() {
        for (elapsed, expected) in [(10_000, None), (10_001, Some(CaptureOutcome::Silence))] {
            let mut capture = CommandCapture::new(1_000);
            assert_eq!(capture.on_tick(10_990), None);
            assert_eq!(
                capture.on_speech(SpeechEvent::SpeechStarted, 1_000 + elapsed),
                expected
            );
        }
    }

    #[test]
    fn should_give_up_after_10_seconds_of_silence() {
        let mut capture = CommandCapture::new(1_000);
        assert_eq!(capture.on_tick(10_999), None);
        assert_eq!(capture.on_tick(11_000), Some(CaptureOutcome::Silence));
    }

    #[test]
    fn should_keep_listening_once_a_command_starts() {
        let mut capture = CommandCapture::new(1_000);
        assert_eq!(capture.on_speech(SpeechEvent::SpeechStarted, 10_900), None);
        assert_eq!(capture.on_tick(12_000), None);
    }

    #[test]
    fn should_record_the_command_when_it_ends() {
        let mut capture = CommandCapture::new(0);
        capture.on_speech(SpeechEvent::SpeechStarted, 2_000);
        assert_eq!(
            capture.on_speech(SpeechEvent::UtteranceReady, 4_000),
            Some(CaptureOutcome::Recorded)
        );
    }

    #[test]
    fn should_cap_the_command_at_30_seconds() {
        let mut capture = CommandCapture::new(0);
        capture.on_speech(SpeechEvent::SpeechStarted, 2_000);
        assert_eq!(capture.on_tick(31_999), None);
        assert_eq!(capture.on_tick(32_000), Some(CaptureOutcome::Recorded));
    }

    #[test]
    fn should_keep_the_wait_deadline_after_dropped_speech() {
        let mut capture = CommandCapture::new(1_000);
        capture.on_speech(SpeechEvent::SpeechStarted, 5_000);
        assert_eq!(capture.on_speech(SpeechEvent::SpeechDropped, 6_000), None);
        assert_eq!(capture.on_tick(10_999), None);
        assert_eq!(capture.on_tick(11_000), Some(CaptureOutcome::Silence));
    }

    #[test]
    fn should_ignore_speech_ends_without_an_onset() {
        let mut capture = CommandCapture::new(1_000);
        assert_eq!(capture.on_speech(SpeechEvent::UtteranceReady, 2_000), None);
        assert_eq!(capture.on_speech(SpeechEvent::SpeechDropped, 3_000), None);
        assert_eq!(capture.on_tick(11_000), Some(CaptureOutcome::Silence));
    }
}
