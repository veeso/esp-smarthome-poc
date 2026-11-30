//! Decides when speech holds the wake phrase.
//!
//! [`WakeDetector`] follows one clip at a time: it waits for speech, asks for
//! the transcription of the clip, and checks the transcript for the wake
//! phrase. The caller owns the microphone, the speech engine and the clock.

use crate::voice_input::speech::SpeechEvent;
use crate::voice_input::wake_phrase::is_wake_phrase;

/// Longest wake clip, from the speech onset, in milliseconds.
pub const WAKE_MAX_MS: u64 = 3_000;

/// What the detector is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakePhase {
    /// Waiting for speech that may be the wake phrase.
    Listening,
    /// Recording the speech.
    Confirming,
    /// Waiting for the transcript of the clip.
    Transcribing,
}

/// What the caller has to do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeAction {
    /// Stop the capture, transcribe the clip and report the transcript.
    Transcribe,
    /// The wake phrase was heard.
    Accept,
    /// The clip held something else: restart the capture that was stopped.
    Rearm,
}

/// Follows speech until it is found to be the wake phrase.
///
/// Times are milliseconds of any clock that does not go back. Any input not
/// listed here returns `None` and changes nothing.
///
/// - [`WakePhase::Listening`]: [`SpeechEvent::SpeechStarted`] records the onset
///   and enters [`WakePhase::Confirming`].
/// - [`WakePhase::Confirming`]: [`SpeechEvent::SpeechDropped`] goes back to
///   [`WakePhase::Listening`] and the capture goes on.
///   [`SpeechEvent::UtteranceReady`], or a tick [`WAKE_MAX_MS`] after the onset,
///   enters [`WakePhase::Transcribing`] with [`WakeAction::Transcribe`].
/// - [`WakePhase::Transcribing`]: a transcript goes back to
///   [`WakePhase::Listening`], with [`WakeAction::Accept`] when it holds the
///   wake phrase and [`WakeAction::Rearm`] otherwise.
///
/// # Examples
///
/// ```
/// use esp_smarthome::voice_input::speech::SpeechEvent;
/// use esp_smarthome::voice_input::wake_detector::{WakeAction, WakeDetector};
///
/// let mut detector = WakeDetector::new();
/// assert_eq!(detector.on_speech(SpeechEvent::SpeechStarted, 0), None);
/// assert_eq!(
///     detector.on_speech(SpeechEvent::UtteranceReady, 800),
///     Some(WakeAction::Transcribe)
/// );
/// assert_eq!(
///     detector.on_transcript("smart home"),
///     Some(WakeAction::Accept)
/// );
/// ```
#[derive(Debug)]
pub struct WakeDetector {
    phase: WakePhase,
    /// When the speech of the clip began.
    onset: u64,
}

impl Default for WakeDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl WakeDetector {
    /// Creates a detector in [`WakePhase::Listening`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: WakePhase::Listening,
            onset: 0,
        }
    }

    /// Returns the current phase.
    #[must_use]
    pub const fn phase(&self) -> WakePhase {
        self.phase
    }

    /// Applies what the segmenter heard at `now_ms`.
    pub fn on_speech(&mut self, event: SpeechEvent, now_ms: u64) -> Option<WakeAction> {
        match (self.phase, event) {
            (WakePhase::Listening, SpeechEvent::SpeechStarted) => {
                self.phase = WakePhase::Confirming;
                self.onset = now_ms;
                None
            }
            (WakePhase::Confirming, SpeechEvent::SpeechDropped) => {
                self.phase = WakePhase::Listening;
                None
            }
            (WakePhase::Confirming, SpeechEvent::UtteranceReady) => Some(self.transcribe()),
            _ => None,
        }
    }

    /// Ends a clip that has reached [`WAKE_MAX_MS`] at `now_ms`.
    pub fn on_tick(&mut self, now_ms: u64) -> Option<WakeAction> {
        let full =
            self.phase == WakePhase::Confirming && now_ms.saturating_sub(self.onset) >= WAKE_MAX_MS;
        full.then(|| self.transcribe())
    }

    /// Checks the transcript of the clip for the wake phrase.
    pub fn on_transcript(&mut self, text: &str) -> Option<WakeAction> {
        if self.phase != WakePhase::Transcribing {
            return None;
        }
        self.phase = WakePhase::Listening;
        Some(if is_wake_phrase(text) {
            WakeAction::Accept
        } else {
            WakeAction::Rearm
        })
    }

    fn transcribe(&mut self) -> WakeAction {
        self.phase = WakePhase::Transcribing;
        WakeAction::Transcribe
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A detector confirming speech that began at `onset`.
    fn confirming(onset: u64) -> WakeDetector {
        let mut detector = WakeDetector::new();
        assert_eq!(detector.on_speech(SpeechEvent::SpeechStarted, onset), None);
        assert_eq!(detector.phase(), WakePhase::Confirming);
        detector
    }

    /// A detector waiting for the transcript of its clip.
    fn transcribing() -> WakeDetector {
        let mut detector = confirming(0);
        assert_eq!(
            detector.on_speech(SpeechEvent::UtteranceReady, 500),
            Some(WakeAction::Transcribe)
        );
        detector
    }

    #[test]
    fn should_start_listening() {
        assert_eq!(WakeDetector::new().phase(), WakePhase::Listening);
    }

    #[test]
    fn should_transcribe_the_wake_clip_when_it_ends() {
        let detector = transcribing();
        assert_eq!(detector.phase(), WakePhase::Transcribing);
    }

    #[test]
    fn should_cap_the_wake_clip() {
        let mut detector = confirming(100);
        assert_eq!(detector.on_tick(3_099), None);
        assert_eq!(detector.on_tick(3_100), Some(WakeAction::Transcribe));
    }

    #[test]
    fn should_request_the_transcription_once() {
        let mut detector = transcribing();
        assert_eq!(detector.on_tick(5_000), None);
        assert_eq!(detector.on_speech(SpeechEvent::UtteranceReady, 5_000), None);
    }

    #[test]
    fn should_accept_only_the_wake_phrase() {
        for (text, action) in [
            ("Smart home.", WakeAction::Accept),
            ("hello", WakeAction::Rearm),
            ("", WakeAction::Rearm),
        ] {
            let mut detector = transcribing();
            assert_eq!(detector.on_transcript(text), Some(action), "{text:?}");
            assert_eq!(detector.phase(), WakePhase::Listening, "{text:?}");
        }
    }

    #[test]
    fn should_go_back_when_wake_speech_is_dropped() {
        let mut detector = confirming(0);
        assert_eq!(detector.on_speech(SpeechEvent::SpeechDropped, 900), None);
        assert_eq!(detector.phase(), WakePhase::Listening);
    }

    #[test]
    fn should_confirm_again_after_a_rejected_transcript() {
        let mut detector = transcribing();
        detector.on_transcript("hello");
        assert_eq!(detector.on_speech(SpeechEvent::SpeechStarted, 2_000), None);
        assert_eq!(
            detector.on_speech(SpeechEvent::UtteranceReady, 2_500),
            Some(WakeAction::Transcribe)
        );
    }

    #[test]
    fn should_ignore_events_that_do_not_apply() {
        let mut listening = WakeDetector::new();
        assert_eq!(listening.on_transcript("smart home"), None);
        assert_eq!(listening.on_tick(60_000), None);
        assert_eq!(listening.on_speech(SpeechEvent::UtteranceReady, 0), None);
        assert_eq!(listening.on_speech(SpeechEvent::SpeechDropped, 0), None);
        assert_eq!(listening.phase(), WakePhase::Listening);

        let mut confirming = confirming(0);
        assert_eq!(confirming.on_transcript("smart home"), None);
        assert_eq!(confirming.on_speech(SpeechEvent::SpeechStarted, 100), None);
        assert_eq!(confirming.phase(), WakePhase::Confirming);

        let mut transcribing = transcribing();
        assert_eq!(
            transcribing.on_speech(SpeechEvent::SpeechStarted, 600),
            None
        );
        assert_eq!(transcribing.phase(), WakePhase::Transcribing);
    }
}
