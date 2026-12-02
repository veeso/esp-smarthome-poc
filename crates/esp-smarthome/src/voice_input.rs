//! The conversation state of `VoiceInput`.
//!
//! `VoiceInput` knows only what it listens for, not the conversation. The
//! pending question belongs to `CommandProcessor`.
//!
//! The submodules hold the microphone side of `VoiceInput`: the wake phrase,
//! the filter and the capture state machines. The firmware owns the hardware.

pub mod command_capture;
pub mod high_pass;
pub mod listener;
pub mod speech;
pub mod wake_detector;
pub mod wake_phrase;

use crate::protocol::{Next, PlaybackFinished, Request};

/// What `VoiceInput` is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Listening for the wake phrase.
    AwaitWake,
    /// Listening for a command after the wake phrase.
    AwaitCommand,
    /// Listening for the answer to a question.
    AwaitAnswer,
    /// Waiting for the reply to be played.
    AwaitReply,
    /// Waiting for a timer announcement to be played.
    Announcing,
}

impl State {
    /// Whether the green indicator is on in this state.
    #[must_use]
    pub const fn indicator_on(self) -> bool {
        !matches!(self, Self::AwaitWake | Self::Announcing)
    }

    /// Returns what the microphone listens for in this state.
    #[must_use]
    pub const fn listen(self) -> Listen {
        match self {
            Self::AwaitWake => Listen::WakePhrase,
            Self::AwaitCommand | Self::AwaitAnswer => Listen::Command,
            Self::AwaitReply | Self::Announcing => Listen::Nothing,
        }
    }
}

/// What the microphone listens for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listen {
    /// The wake phrase.
    WakePhrase,
    /// A command, or the answer to a question.
    Command,
    /// Nothing, so the controller never hears itself.
    Nothing,
}

/// Something that happened to `VoiceInput`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event<'t> {
    /// The wake phrase was heard.
    WakeAccepted,
    /// A command or an answer was transcribed.
    Command(&'t str),
    /// No command arrived: timeout or capture failure.
    CommandMissed,
    /// `SpeechOutput` is done with the reply.
    PlaybackFinished(PlaybackFinished),
    /// A timer announcement was taken and forwarded to `SpeechOutput`.
    Announcement,
}

/// Decides what `VoiceInput` listens for and what it sends.
///
/// # Examples
///
/// ```
/// use esp_smarthome::protocol::Request;
/// use esp_smarthome::voice_input::{Event, State, VoiceInput};
///
/// let mut input = VoiceInput::new();
/// assert_eq!(input.on_event(Event::WakeAccepted), None);
/// assert_eq!(
///     input.on_event(Event::Command("turn on the desk lamp")),
///     Some(Request::Transcript("turn on the desk lamp".into()))
/// );
/// assert_eq!(input.state(), State::AwaitReply);
/// ```
#[derive(Debug)]
pub struct VoiceInput {
    state: State,
}

impl Default for VoiceInput {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceInput {
    /// Creates an input in [`State::AwaitWake`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: State::AwaitWake,
        }
    }

    /// Returns the current state.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Applies `event`, and returns the request for `CommandProcessor`, if any.
    ///
    /// Any event not listed here changes nothing. A command is usable when it
    /// holds at least one alphanumeric character, and it is sent trimmed.
    ///
    /// - `AwaitWake`: `WakeAccepted` enters `AwaitCommand`. `Announcement`
    ///   enters `Announcing`.
    /// - `AwaitCommand`: a usable `Command` sends it and enters `AwaitReply`;
    ///   an unusable one, or `CommandMissed`, enters `AwaitWake`.
    /// - `AwaitAnswer`: a usable `Command` sends it and enters `AwaitReply`;
    ///   an unusable one, or `CommandMissed`, sends [`Request::Cancel`] and
    ///   enters `AwaitWake`.
    /// - `AwaitReply`: `PlaybackFinished` with `EndConversation` enters
    ///   `AwaitWake`. With `AwaitAnswer`, a played question enters
    ///   `AwaitAnswer`, and a failed one sends [`Request::Cancel`] and enters
    ///   `AwaitWake`.
    /// - `Announcing`: `PlaybackFinished` enters `AwaitWake`, whether or not it
    ///   played and whatever it says comes next.
    pub fn on_event(&mut self, event: Event<'_>) -> Option<Request> {
        let (next, request) = match (self.state, event) {
            (State::AwaitWake, Event::WakeAccepted) => (State::AwaitCommand, None),
            (State::AwaitWake, Event::Announcement) => (State::Announcing, None),
            (State::AwaitCommand | State::AwaitAnswer, Event::Command(text))
                if text.chars().any(char::is_alphanumeric) =>
            {
                (
                    State::AwaitReply,
                    Some(Request::Transcript(text.trim().into())),
                )
            }
            (State::AwaitCommand, Event::Command(_) | Event::CommandMissed)
            | (State::Announcing, Event::PlaybackFinished(_))
            | (
                State::AwaitReply,
                Event::PlaybackFinished(PlaybackFinished {
                    next: Next::EndConversation,
                    ..
                }),
            ) => (State::AwaitWake, None),
            (State::AwaitAnswer, Event::Command(_) | Event::CommandMissed)
            | (
                State::AwaitReply,
                Event::PlaybackFinished(PlaybackFinished {
                    result: Err(_),
                    next: Next::AwaitAnswer,
                }),
            ) => (State::AwaitWake, Some(Request::Cancel)),
            (
                State::AwaitReply,
                Event::PlaybackFinished(PlaybackFinished {
                    result: Ok(()),
                    next: Next::AwaitAnswer,
                }),
            ) => (State::AwaitAnswer, None),
            _ => return None,
        };
        self.state = next;
        request
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString as _;

    use super::*;
    use crate::protocol::PlaybackError;

    const ALL: [State; 5] = [
        State::AwaitWake,
        State::AwaitCommand,
        State::AwaitAnswer,
        State::AwaitReply,
        State::Announcing,
    ];

    fn finished(result: Result<(), PlaybackError>, next: Next) -> Event<'static> {
        Event::PlaybackFinished(PlaybackFinished { result, next })
    }

    /// An input that has reached `state` through the shortest path.
    fn input_in(state: State) -> VoiceInput {
        let path: &[Event<'_>] = match state {
            State::AwaitWake => &[],
            State::AwaitCommand => &[Event::WakeAccepted],
            State::Announcing => &[Event::Announcement],
            State::AwaitReply => &[Event::WakeAccepted, Event::Command("turn on the lamp")],
            State::AwaitAnswer => &[
                Event::WakeAccepted,
                Event::Command("turn on the lamp"),
                finished(Ok(()), Next::AwaitAnswer),
            ],
        };
        let mut input = VoiceInput::new();
        for &event in path {
            let _ = input.on_event(event);
        }
        assert_eq!(input.state(), state);
        input
    }

    #[test]
    fn should_start_awaiting_the_wake_phrase() {
        assert_eq!(VoiceInput::new().state(), State::AwaitWake);
    }

    #[test]
    fn should_light_the_indicator_only_during_a_conversation() {
        for (state, on) in ALL.into_iter().zip([false, true, true, true, false]) {
            assert_eq!(state.indicator_on(), on, "{state:?}");
        }
    }

    #[test]
    fn should_listen_for_the_wake_phrase_a_command_or_nothing() {
        let expected = [
            Listen::WakePhrase,
            Listen::Command,
            Listen::Command,
            Listen::Nothing,
            Listen::Nothing,
        ];
        for (state, listen) in ALL.into_iter().zip(expected) {
            assert_eq!(state.listen(), listen, "{state:?}");
        }
    }

    #[test]
    fn should_await_a_command_after_the_wake_phrase() {
        let mut input = input_in(State::AwaitWake);
        assert_eq!(input.on_event(Event::WakeAccepted), None);
        assert_eq!(input.state(), State::AwaitCommand);
    }

    #[test]
    fn should_send_a_usable_command_trimmed_and_await_the_reply() {
        for state in [State::AwaitCommand, State::AwaitAnswer] {
            let mut input = input_in(state);
            assert_eq!(
                input.on_event(Event::Command("  turn on the lamp. ")),
                Some(Request::Transcript("turn on the lamp.".to_string())),
                "{state:?}"
            );
            assert_eq!(input.state(), State::AwaitReply, "{state:?}");
        }
    }

    #[test]
    fn should_reset_without_a_message_when_the_command_is_missed() {
        for event in [
            Event::CommandMissed,
            Event::Command(""),
            Event::Command("  ... "),
        ] {
            let mut input = input_in(State::AwaitCommand);
            assert_eq!(input.on_event(event), None, "{event:?}");
            assert_eq!(input.state(), State::AwaitWake, "{event:?}");
        }
    }

    #[test]
    fn should_cancel_when_the_answer_is_missed() {
        for event in [
            Event::CommandMissed,
            Event::Command(""),
            Event::Command("  ... "),
        ] {
            let mut input = input_in(State::AwaitAnswer);
            assert_eq!(input.on_event(event), Some(Request::Cancel), "{event:?}");
            assert_eq!(input.state(), State::AwaitWake, "{event:?}");
        }
    }

    #[test]
    fn should_end_the_conversation_after_the_last_reply() {
        for result in [
            Ok(()),
            Err(PlaybackError::Synthesis),
            Err(PlaybackError::Speaker),
        ] {
            let mut input = input_in(State::AwaitReply);
            assert_eq!(
                input.on_event(finished(result, Next::EndConversation)),
                None
            );
            assert_eq!(input.state(), State::AwaitWake, "{result:?}");
        }
    }

    #[test]
    fn should_await_an_answer_after_a_question() {
        let mut input = input_in(State::AwaitReply);
        assert_eq!(input.on_event(finished(Ok(()), Next::AwaitAnswer)), None);
        assert_eq!(input.state(), State::AwaitAnswer);
    }

    #[test]
    fn should_cancel_when_a_question_fails_to_play() {
        for error in [PlaybackError::Synthesis, PlaybackError::Speaker] {
            let mut input = input_in(State::AwaitReply);
            assert_eq!(
                input.on_event(finished(Err(error), Next::AwaitAnswer)),
                Some(Request::Cancel),
                "{error:?}"
            );
            assert_eq!(input.state(), State::AwaitWake, "{error:?}");
        }
    }

    #[test]
    fn should_ignore_events_that_do_not_apply() {
        let cases = [
            (State::AwaitWake, Event::Command("turn on the lamp")),
            (State::AwaitWake, Event::CommandMissed),
            (State::AwaitWake, finished(Ok(()), Next::EndConversation)),
            (State::AwaitWake, finished(Ok(()), Next::AwaitAnswer)),
            (State::AwaitCommand, Event::WakeAccepted),
            (State::AwaitCommand, finished(Ok(()), Next::EndConversation)),
            (State::AwaitAnswer, Event::WakeAccepted),
            (State::AwaitAnswer, finished(Ok(()), Next::AwaitAnswer)),
            (State::AwaitReply, Event::WakeAccepted),
            (State::AwaitReply, Event::Command("turn on the lamp")),
            (State::AwaitReply, Event::CommandMissed),
            (State::AwaitCommand, Event::Announcement),
            (State::AwaitAnswer, Event::Announcement),
            (State::AwaitReply, Event::Announcement),
            (State::Announcing, Event::WakeAccepted),
            (State::Announcing, Event::Command("turn on the lamp")),
            (State::Announcing, Event::CommandMissed),
            (State::Announcing, Event::Announcement),
        ];
        for (state, event) in cases {
            let mut input = input_in(state);
            assert_eq!(input.on_event(event), None, "{state:?} {event:?}");
            assert_eq!(input.state(), state, "{event:?}");
        }
    }

    #[test]
    fn should_await_playback_of_an_announcement_taken_while_idle() {
        let mut input = input_in(State::AwaitWake);
        assert_eq!(input.on_event(Event::Announcement), None);
        assert_eq!(input.state(), State::Announcing);
    }

    #[test]
    fn should_listen_for_the_wake_phrase_after_any_announcement_playback() {
        for result in [
            Ok(()),
            Err(PlaybackError::Synthesis),
            Err(PlaybackError::Speaker),
        ] {
            for next in [Next::EndConversation, Next::AwaitAnswer] {
                let mut input = input_in(State::Announcing);
                assert_eq!(input.on_event(finished(result, next)), None, "{result:?}");
                assert_eq!(input.state(), State::AwaitWake, "{result:?} {next:?}");
            }
        }
    }
}
