//! The wake and command state machine.

use esp_smarthome::voice_input::command_capture::{CaptureOutcome, CommandCapture};
use esp_smarthome::voice_input::speech::SpeechEvent;
use esp_smarthome::voice_input::wake_detector::WAKE_MAX_MS;
use esp_smarthome::voice_input::wake_phrase::is_wake_phrase;

/// What the demo is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Listening for speech that may be the wake phrase.
    AwaitWake,
    /// Recording and transcribing the word to check it.
    ConfirmWake,
    /// Waiting for a command and recording it.
    AwaitCommand,
    /// Transcribing the command.
    HandleCommand,
}

impl State {
    /// Whether the green LED is on in this state.
    pub const fn indicator_on(self) -> bool {
        matches!(self, Self::AwaitCommand)
    }
}

/// Something that happened to the demo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event<'t> {
    /// The microphone started a fresh capture.
    CaptureStarted,
    /// The segmenter reported a change in speech.
    Speech(SpeechEvent),
    /// The requested transcription finished.
    Transcript(&'t str),
    /// Time passed.
    Tick,
    /// The microphone stopped delivering audio.
    CaptureFailed,
}

/// What the firmware has to do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Run the entry actions of a state.
    Enter(State),
    /// Transcribe the recorded audio and report it as [`Event::Transcript`].
    Transcribe,
}

/// Decides the transitions between the states.
///
/// Any event not listed here changes nothing.
///
/// - Every state: `CaptureFailed` enters `AwaitWake`.
/// - `AwaitWake`: `SpeechStarted` enters `ConfirmWake`.
/// - `ConfirmWake`, recording: `SpeechDropped` enters `AwaitWake`;
///   `UtteranceReady`, or a `Tick` [`WAKE_MAX_MS`] after the onset, asks for
///   the transcription.
/// - `ConfirmWake`, transcribing: `Transcript` enters `AwaitCommand` when it
///   holds the wake phrase and `AwaitWake` otherwise.
/// - `AwaitCommand`: [`CommandCapture`] decides whether the recording ended
///   in silence (`AwaitWake`) or with a command (`HandleCommand`).
/// - `HandleCommand`: `Transcript` enters `AwaitWake`.
#[derive(Debug)]
pub struct Machine {
    state: State,
    entered_at: u64,
    command: CommandCapture,
    /// Whether the transcription of the wake clip was requested.
    transcribing: bool,
}

impl Machine {
    /// A machine in `AwaitWake`.
    pub const fn new(now_ms: u64) -> Self {
        Self {
            state: State::AwaitWake,
            entered_at: now_ms,
            command: CommandCapture::new(now_ms),
            transcribing: false,
        }
    }

    /// Returns the current state.
    pub const fn state(&self) -> State {
        self.state
    }

    /// Applies `event`, and returns what the firmware has to do.
    pub fn on_event(&mut self, event: Event<'_>, now_ms: u64) -> Option<Effect> {
        let next = match (self.state, event) {
            (_, Event::CaptureFailed) | (State::HandleCommand, Event::Transcript(_)) => {
                State::AwaitWake
            }
            (State::AwaitWake, Event::Speech(SpeechEvent::SpeechStarted)) => State::ConfirmWake,
            (State::ConfirmWake, Event::Transcript(text)) if self.transcribing => {
                if is_wake_phrase(text) {
                    State::AwaitCommand
                } else {
                    State::AwaitWake
                }
            }
            (State::ConfirmWake, _) if self.transcribing => return None,
            (State::ConfirmWake, Event::Speech(SpeechEvent::SpeechDropped)) => State::AwaitWake,
            (State::ConfirmWake, Event::Speech(SpeechEvent::UtteranceReady)) => {
                return Some(self.transcribe());
            }
            (State::ConfirmWake, Event::Tick)
                if now_ms.saturating_sub(self.entered_at) >= WAKE_MAX_MS =>
            {
                return Some(self.transcribe());
            }
            (State::AwaitCommand, event) => {
                let outcome = match event {
                    Event::CaptureStarted => {
                        self.command.restart_wait(now_ms);
                        return None;
                    }
                    Event::Speech(speech) => self.command.on_speech(speech, now_ms),
                    Event::Tick => self.command.on_tick(now_ms),
                    _ => return None,
                };
                match outcome? {
                    CaptureOutcome::Silence => State::AwaitWake,
                    CaptureOutcome::Recorded => State::HandleCommand,
                }
            }
            _ => return None,
        };
        Some(self.enter(next, now_ms))
    }

    fn enter(&mut self, state: State, now_ms: u64) -> Effect {
        self.state = state;
        self.entered_at = now_ms;
        if state == State::AwaitCommand {
            self.command = CommandCapture::new(now_ms);
        }
        self.transcribing = false;
        Effect::Enter(state)
    }

    fn transcribe(&mut self) -> Effect {
        self.transcribing = true;
        Effect::Transcribe
    }
}

#[cfg(test)]
mod tests {
    use Event::Speech;
    use SpeechEvent::{SpeechDropped, SpeechStarted, UtteranceReady};

    use super::*;

    /// A machine that has reached `state` through the shortest path.
    fn machine_in(state: State) -> Machine {
        let mut machine = Machine::new(0);
        let path = [
            (Speech(SpeechStarted), 0),
            (Speech(UtteranceReady), 500),
            (Event::Transcript("smart home"), 1_000),
            (Speech(UtteranceReady), 2_000),
        ];
        let events = match state {
            State::AwaitWake => 0,
            State::ConfirmWake => 1,
            State::AwaitCommand => 3,
            State::HandleCommand => 4,
        };
        // A command only ends after its speech has started.
        for (nth, &(event, now)) in path.iter().take(events).enumerate() {
            if nth == 3 {
                machine.on_event(Speech(SpeechStarted), 1_500);
            }
            machine.on_event(event, now);
        }
        assert_eq!(machine.state(), state);
        machine
    }

    const ALL: [State; 4] = [
        State::AwaitWake,
        State::ConfirmWake,
        State::AwaitCommand,
        State::HandleCommand,
    ];

    #[test]
    fn should_start_in_await_wake() {
        assert_eq!(Machine::new(0).state(), State::AwaitWake);
    }

    #[test]
    fn should_light_the_indicator_only_while_awaiting_a_command() {
        for (state, on) in ALL.into_iter().zip([false, false, true, false]) {
            assert_eq!(state.indicator_on(), on, "{state:?}");
        }
    }

    #[test]
    fn should_confirm_wake_on_speech() {
        let mut machine = Machine::new(0);
        assert_eq!(
            machine.on_event(Speech(SpeechStarted), 100),
            Some(Effect::Enter(State::ConfirmWake))
        );
    }

    #[test]
    fn should_transcribe_the_wake_clip_when_it_ends() {
        let mut machine = machine_in(State::ConfirmWake);
        assert_eq!(
            machine.on_event(Speech(UtteranceReady), 800),
            Some(Effect::Transcribe)
        );
    }

    #[test]
    fn should_cap_the_wake_clip() {
        let mut machine = machine_in(State::ConfirmWake);
        assert_eq!(machine.on_event(Event::Tick, 2_999), None);
        assert_eq!(
            machine.on_event(Event::Tick, 3_000),
            Some(Effect::Transcribe)
        );
    }

    #[test]
    fn should_request_wake_transcription_once() {
        let mut machine = machine_in(State::ConfirmWake);
        machine.on_event(Speech(UtteranceReady), 800);
        assert_eq!(machine.on_event(Event::Tick, 5_000), None);
        assert_eq!(machine.on_event(Speech(UtteranceReady), 5_000), None);
    }

    #[test]
    fn should_await_a_command_only_after_the_wake_word() {
        for (transcript, next) in [
            ("Smart home.", State::AwaitCommand),
            ("hello", State::AwaitWake),
        ] {
            let mut machine = machine_in(State::ConfirmWake);
            machine.on_event(Speech(UtteranceReady), 500);
            assert_eq!(
                machine.on_event(Event::Transcript(transcript), 1_000),
                Some(Effect::Enter(next)),
                "{transcript:?}"
            );
        }
    }

    #[test]
    fn should_go_back_when_wake_speech_is_dropped() {
        let mut machine = machine_in(State::ConfirmWake);
        assert_eq!(
            machine.on_event(Speech(SpeechDropped), 900),
            Some(Effect::Enter(State::AwaitWake))
        );
    }

    #[test]
    fn should_stop_awaiting_a_command_after_10_seconds() {
        let mut machine = machine_in(State::AwaitCommand);
        assert_eq!(machine.on_event(Event::Tick, 10_999), None);
        assert_eq!(
            machine.on_event(Event::Tick, 11_000),
            Some(Effect::Enter(State::AwaitWake))
        );
    }

    #[test]
    fn should_reject_a_command_that_starts_after_the_wait_between_ticks() {
        let mut machine = machine_in(State::AwaitCommand);
        assert_eq!(machine.on_event(Event::CaptureStarted, 2_000), None);
        assert_eq!(machine.on_event(Event::Tick, 11_990), None);
        assert_eq!(
            machine.on_event(Speech(SpeechStarted), 12_010),
            Some(Effect::Enter(State::AwaitWake))
        );
        assert_eq!(machine.on_event(Event::Tick, 12_010), None);
    }

    #[test]
    fn should_count_the_command_wait_from_the_capture_start() {
        let mut machine = machine_in(State::AwaitCommand);
        assert_eq!(machine.on_event(Event::CaptureStarted, 1_300), None);
        assert_eq!(machine.on_event(Event::Tick, 11_299), None);
        assert_eq!(
            machine.on_event(Event::Tick, 11_300),
            Some(Effect::Enter(State::AwaitWake))
        );
    }

    #[test]
    fn should_keep_listening_once_a_command_starts() {
        let mut machine = machine_in(State::AwaitCommand);
        assert_eq!(machine.on_event(Speech(SpeechStarted), 10_000), None);
        assert_eq!(machine.on_event(Event::Tick, 12_000), None);
    }

    #[test]
    fn should_handle_the_command_when_it_ends() {
        let mut machine = machine_in(State::AwaitCommand);
        machine.on_event(Speech(SpeechStarted), 2_000);
        assert_eq!(
            machine.on_event(Speech(UtteranceReady), 4_000),
            Some(Effect::Enter(State::HandleCommand))
        );
    }

    #[test]
    fn should_cap_the_command_at_30_seconds() {
        let mut machine = machine_in(State::AwaitCommand);
        machine.on_event(Speech(SpeechStarted), 2_000);
        assert_eq!(machine.on_event(Event::Tick, 31_999), None);
        assert_eq!(
            machine.on_event(Event::Tick, 32_000),
            Some(Effect::Enter(State::HandleCommand))
        );
    }

    #[test]
    fn should_keep_the_wait_deadline_on_a_capture_start_after_speech() {
        let mut machine = machine_in(State::AwaitCommand);
        machine.on_event(Speech(SpeechStarted), 5_000);
        assert_eq!(machine.on_event(Event::CaptureStarted, 5_500), None);
        machine.on_event(Speech(SpeechDropped), 6_000);
        assert_eq!(
            machine.on_event(Event::Tick, 11_000),
            Some(Effect::Enter(State::AwaitWake))
        );
    }

    #[test]
    fn should_keep_the_wait_deadline_after_dropped_speech() {
        let mut machine = machine_in(State::AwaitCommand);
        machine.on_event(Speech(SpeechStarted), 5_000);
        assert_eq!(machine.on_event(Speech(SpeechDropped), 6_000), None);
        assert_eq!(machine.on_event(Event::Tick, 10_999), None);
        assert_eq!(
            machine.on_event(Event::Tick, 11_000),
            Some(Effect::Enter(State::AwaitWake))
        );
    }

    #[test]
    fn should_await_wake_after_handling_a_command() {
        for transcript in ["turn on the lamp", ""] {
            let mut machine = machine_in(State::HandleCommand);
            assert_eq!(
                machine.on_event(Event::Transcript(transcript), 3_000),
                Some(Effect::Enter(State::AwaitWake)),
                "{transcript:?}"
            );
        }
    }

    #[test]
    fn should_confirm_wake_again_after_a_rejected_wake_word() {
        let mut machine = machine_in(State::ConfirmWake);
        machine.on_event(Speech(UtteranceReady), 500);
        machine.on_event(Event::Transcript("hello"), 1_000);
        assert_eq!(machine.state(), State::AwaitWake);
        machine.on_event(Speech(SpeechStarted), 2_000);
        assert_eq!(
            machine.on_event(Speech(UtteranceReady), 2_500),
            Some(Effect::Transcribe)
        );
    }

    #[test]
    fn should_confirm_wake_again_after_handling_a_command() {
        let mut machine = machine_in(State::HandleCommand);
        machine.on_event(Event::Transcript("turn on the lamp"), 3_000);
        assert_eq!(machine.state(), State::AwaitWake);
        machine.on_event(Speech(SpeechStarted), 4_000);
        assert_eq!(
            machine.on_event(Speech(UtteranceReady), 4_500),
            Some(Effect::Transcribe)
        );
    }

    #[test]
    fn should_await_wake_after_a_capture_failure() {
        for state in ALL {
            let mut machine = machine_in(state);
            assert_eq!(
                machine.on_event(Event::CaptureFailed, 3_000),
                Some(Effect::Enter(State::AwaitWake)),
                "{state:?}"
            );
            assert_eq!(machine.state(), State::AwaitWake);
        }
    }

    #[test]
    fn should_ignore_events_that_do_not_apply() {
        let cases = [
            (State::AwaitWake, Event::Transcript("smart home")),
            (State::AwaitWake, Event::Tick),
            (State::AwaitWake, Speech(UtteranceReady)),
            (State::AwaitWake, Speech(SpeechDropped)),
            (State::AwaitWake, Event::CaptureStarted),
            (State::ConfirmWake, Event::CaptureStarted),
            (State::ConfirmWake, Event::Transcript("smart home")),
            (State::AwaitCommand, Event::Transcript("smart home")),
            (State::AwaitCommand, Speech(UtteranceReady)),
            (State::AwaitCommand, Speech(SpeechDropped)),
            (State::HandleCommand, Speech(SpeechStarted)),
            (State::HandleCommand, Event::Tick),
        ];
        for (state, event) in cases {
            let mut machine = machine_in(state);
            assert_eq!(machine.on_event(event, 60_000), None, "{state:?} {event:?}");
            assert_eq!(machine.state(), state, "{event:?}");
        }
    }
}
