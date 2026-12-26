//! The fixed reply templates, filled from the outcome of a turn.

use alloc::format;
use alloc::string::String;

use esp_agent::entity_resolution::TargetCatalog;
use esp_agent::turns::DraftTurnOutcome;

use super::LampId;
use super::action::VoiceCommandField;
use super::handler::{Failure, Outcome, Switched};
use crate::protocol::{Next, SpokenReply};
use crate::timers::{TimerCommand, TimerError};

/// What a lamp is called when the catalog does not name its id.
const UNNAMED_LAMP: &str = "lamp";

/// What a turn leaves to do.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// Speak this reply.
    Speak(SpokenReply),
    /// Run this timer request, then word its result with [`timer`].
    Timer(TimerCommand),
}

/// Words `outcome` as the one reply to its transcript, or hands back its timer request.
///
/// `missing` is the target name that the turn did not find in `catalog`.
pub(super) fn reply(
    outcome: &Outcome,
    missing: Option<&str>,
    catalog: &TargetCatalog<LampId>,
) -> Answer {
    let (text, next) = match outcome {
        DraftTurnOutcome::Executed(done) => (executed(done, catalog), Next::EndConversation),
        DraftTurnOutcome::Failed(Failure::Timer(command)) => return Answer::Timer(*command),
        DraftTurnOutcome::Failed(Failure::Lamp { action, lamp }) => (
            format!(
                "Could not turn {state} the {name}",
                state = action.state(),
                name = lamp_name(*lamp, catalog)
            ),
            Next::EndConversation,
        ),
        DraftTurnOutcome::Clarify(choices) => (question(choices, catalog), Next::AwaitAnswer),
        DraftTurnOutcome::NeedTarget => (need_target(missing), Next::AwaitAnswer),
        DraftTurnOutcome::NeedField(field) => (need_value(*field).into(), Next::AwaitAnswer),
        DraftTurnOutcome::Unrecognized
        | DraftTurnOutcome::Rejected(_)
        | DraftTurnOutcome::Failed(Failure::UnsupportedTimer) => {
            ("Unknown command".into(), Next::EndConversation)
        }
        DraftTurnOutcome::Cancelled => ("Cancelled".into(), Next::EndConversation),
    };
    Answer::Speak(SpokenReply { text, next })
}

/// Words the `result` of a timer `command`, which always ends the conversation.
pub(super) fn timer(command: TimerCommand, result: Result<(), TimerError>) -> SpokenReply {
    let text = match (command, result) {
        (TimerCommand::Start(duration), Ok(())) => {
            timer_confirmation(duration.spoken(), " timer started")
        }
        (TimerCommand::Cancel(duration), Ok(())) => {
            timer_confirmation(duration.spoken(), " timer cancelled")
        }
        (_, Err(TimerError::Full)) => "Cannot start another timer yet".into(),
        (
            TimerCommand::Start(duration) | TimerCommand::Cancel(duration),
            Err(TimerError::NotFound),
        ) => {
            format!("No {timer} timer is running", timer = duration.spoken())
        }
    };
    SpokenReply {
        text,
        next: Next::EndConversation,
    }
}

/// Appends the confirmation to the nonempty ASCII duration from `spoken()`.
fn timer_confirmation(mut duration: String, suffix: &str) -> String {
    duration[..1].make_ascii_uppercase();
    duration.push_str(suffix);
    duration
}

fn lamp_name(lamp: LampId, catalog: &TargetCatalog<LampId>) -> &'static str {
    catalog.name(lamp).unwrap_or(UNNAMED_LAMP)
}

/// Says which lamps switched, as one sentence with a capital first letter.
fn executed(done: &Switched, catalog: &TargetCatalog<LampId>) -> String {
    let mut text = String::new();
    if let Some((&first, rest)) = done.lamps.split_first() {
        let mut letters = lamp_name(first, catalog).chars();
        if let Some(initial) = letters.next() {
            text.extend(initial.to_uppercase());
            text.push_str(letters.as_str());
        }
        for &lamp in rest {
            text.push_str(" and ");
            text.push_str(lamp_name(lamp, catalog));
        }
    }
    text.push_str(" turned ");
    text.push_str(done.action.state());
    text
}

/// Asks which of `choices` the user means.
fn question(choices: &[LampId], catalog: &TargetCatalog<LampId>) -> String {
    let mut text = String::from("Which lamp, ");
    for (index, &lamp) in choices.iter().enumerate() {
        if index != 0 {
            text.push_str(if index + 1 == choices.len() {
                " or "
            } else {
                ", "
            });
        }
        text.push_str("the ");
        text.push_str(lamp_name(lamp, catalog));
    }
    text.push('?');
    text
}

/// Asks for the value that a command misses.
const fn need_value(field: VoiceCommandField) -> &'static str {
    match field {
        VoiceCommandField::Target => "Which lamp?",
        VoiceCommandField::StartTimerDuration => "For how long?",
        VoiceCommandField::CancelTimerDuration | VoiceCommandField::UnsupportedTimerDuration => {
            "How long is the timer?"
        }
    }
}

/// Asks for a complete command, naming the lamp that was not found, if any.
fn need_target(missing: Option<&str>) -> String {
    const REQUEST: &str = "Please say the command again and name the lamp";
    match missing {
        Some(name) => format!("Unknown lamp {name}. {REQUEST}"),
        None => REQUEST.into(),
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use esp_agent::entity_resolution::TargetCatalog;
    use esp_agent::turns::{DraftTurnOutcome, targets};

    use super::{Answer, LampId, reply};
    use crate::command_processor::Action;
    use crate::command_processor::handler::Switched;
    use crate::protocol::{Next, SpokenReply};

    static THREE_LAMPS: TargetCatalog<LampId> = targets! {
        device Red = 1, "red lamp" {}
        device Blue = 2, "blue lamp" {}
        device Desk = 3, "desk lamp" {}
    };

    /// Returns the reply that `answer` speaks.
    fn spoken(answer: Answer) -> SpokenReply {
        match answer {
            Answer::Speak(reply) => reply,
            Answer::Timer(command) => panic!("expected a spoken reply, got {command:?}"),
        }
    }

    #[test]
    fn should_list_every_lamp_in_order() {
        let question = spoken(reply(
            &DraftTurnOutcome::Clarify(vec![1, 2, 3]),
            None,
            &THREE_LAMPS,
        ));
        assert_eq!(
            question.text,
            "Which lamp, the red lamp, the blue lamp or the desk lamp?"
        );
        assert_eq!(question.next, Next::AwaitAnswer);

        let switched = Switched {
            action: Action::TurnOff,
            lamps: vec![1, 2],
        };
        let done = spoken(reply(
            &DraftTurnOutcome::Executed(switched),
            None,
            &THREE_LAMPS,
        ));
        assert_eq!(done.text, "Red lamp and blue lamp turned off");
        assert_eq!(done.next, Next::EndConversation);
    }
}
