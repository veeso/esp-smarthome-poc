//! Interprets lamp and timer commands and answers each transcript with one reply.
//!
//! Every transcript goes to one esp-agent turn, so that a misheard word is corrected
//! toward the vocabulary. A turn that asks for a timer is handed back, and then changes
//! the timers through [`TimerControl`].

use core::{fmt, hint};

use esp_agent::turns::{Conversation, TargetCatalog, TargetId, TurnOutcome};
use esp_agent::{Agent, Query};

use self::handler::Turn;
use self::reply::Answer;
use crate::protocol::{Request, SpokenReply};
use crate::timers::TimerControl;

mod action;
mod handler;
mod reply;
mod targets;

#[doc(inline)]
pub use action::{Action, VoiceCommand};

/// The most lamps the agent offers in one question and remembers for “it”.
pub const MEMORY: usize = 4;

/// The lowest similarity at which esp-agent accepts a transcript as a command.
///
/// It was measured with INT8 usem-500k-en. At 0.40 “toggle the red lamp” turns the
/// lamp off, and at 0.46 “switch on the red lamp” fails.
const MIN_SIMILARITY: f32 = 0.43;

/// Understands lamp and timer commands and answers each transcript with one reply.
///
/// An ambiguous lamp command is answered with a question, and the next transcript
/// can pick the lamp. “it” refers to the last lamp that switched. A timer command
/// starts or cancels a timer, and drops a pending question.
///
/// Esp-agent interprets every transcript, timer commands included.
#[derive(Debug)]
pub struct CommandProcessor<'k, S, T> {
    conversation: Conversation<VoiceCommand>,
    catalog: &'k TargetCatalog,
    lamps: S,
    timers: T,
    /// Whether the last reply was a question that the next transcript can answer.
    awaiting_answer: bool,
}

impl<'k, S, T> CommandProcessor<'k, S, T>
where
    S: LampSwitch,
    T: TimerControl,
{
    /// Creates a processor that understands commands with the model of `agent`,
    /// switches the lamps of `catalog` through `lamps`, and starts and cancels
    /// timers through `timers`.
    ///
    /// # Examples
    ///
    /// ```
    /// use esp_agent::{Agent, model};
    /// use esp_agent::turns::{TargetCatalog, TargetId, targets};
    /// use esp_smarthome::command_processor::{Action, CommandProcessor, LampSwitch, SwitchError};
    /// use esp_smarthome::protocol::Request;
    /// use esp_smarthome::timers::{TimerCommand, TimerControl, TimerError};
    ///
    /// static AGENT: Agent = Agent::new(model!("../../models/usem-500k-en", encoding = "int8-row"));
    /// static LAMPS: TargetCatalog = targets! { device Desk = 1, "desk lamp" {} };
    ///
    /// struct DeskLamp { on: bool }
    ///
    /// impl LampSwitch for DeskLamp {
    ///     fn switch(&mut self, _: TargetId, action: Action) -> Result<(), SwitchError> {
    ///         self.on = action == Action::TurnOn;
    ///         Ok(())
    ///     }
    /// }
    ///
    /// struct NoTimers;
    ///
    /// impl TimerControl for NoTimers {
    ///     async fn execute(&mut self, _: TimerCommand) -> Result<(), TimerError> {
    ///         Err(TimerError::Full)
    ///     }
    /// }
    ///
    /// let mut processor = CommandProcessor::new(&AGENT, &LAMPS, DeskLamp { on: false }, NoTimers);
    /// let request = Request::Transcript("turn on the desk lamp".into());
    /// let reply = embassy_futures::block_on(processor.handle(request)).unwrap();
    /// assert_eq!(reply.text, "Desk lamp turned on");
    /// assert!(processor.lamps().on);
    /// ```
    #[must_use]
    pub fn new(agent: &Agent, catalog: &'k TargetCatalog, lamps: S, timers: T) -> Self {
        Self {
            conversation: agent.conversation_builder().context(MEMORY).build(),
            catalog,
            lamps,
            timers,
            awaiting_answer: false,
        }
    }

    /// Handles one request, and returns the reply to speak, if any.
    ///
    /// A [`Request::Transcript`] always gets one reply. A [`Request::Cancel`]
    /// drops the pending question without a reply, and keeps the last lamp.
    pub async fn handle(&mut self, request: Request) -> Option<SpokenReply> {
        let answer = match request {
            Request::Transcript(mut text) => {
                handler::remove_inner_please(&mut text);
                self.interpret(&text)
            }
            Request::Cancel => {
                self.conversation.cancel();
                self.awaiting_answer = false;
                return None;
            }
        };
        Some(match answer {
            Answer::Speak(reply) => reply,
            Answer::Timer(command) => {
                let result = self.timers.execute(command).await;
                reply::timer(command, result)
            }
        })
    }

    /// Runs one esp-agent turn over `text`.
    fn interpret(&mut self, text: &str) -> Answer {
        // `Conversation::turn` picks between this minimum and 1.0, and LLVM folds the two
        // known values into a float constant pool that the Xtensa backend of the
        // esp toolchain cannot select. An opaque value avoids the pool.
        let minimum = hint::black_box(MIN_SIMILARITY);
        let mut turn = Turn::new(
            text,
            self.catalog,
            &mut self.lamps,
            minimum,
            self.awaiting_answer,
        );
        let outcome = self
            .conversation
            .turn(Query::new(text), minimum, &mut turn)
            .expect("semantic ranking needs no lexical index");
        let missing = turn.into_missing();
        self.awaiting_answer = matches!(outcome, TurnOutcome::Clarify(_));
        reply::reply(&outcome, missing.as_deref(), self.catalog)
    }

    /// Returns the lamp switch.
    #[must_use]
    pub const fn lamps(&self) -> &S {
        &self.lamps
    }

    /// Returns the timer control.
    #[must_use]
    pub const fn timers(&self) -> &T {
        &self.timers
    }
}

/// Switches the lamps that commands act on.
pub trait LampSwitch {
    /// Applies `action` to `lamp`.
    ///
    /// It is called once per lamp a command acts on.
    ///
    /// # Errors
    ///
    /// Returns [`SwitchError`] when the lamp did not switch.
    fn switch(&mut self, lamp: TargetId, action: Action) -> Result<(), SwitchError>;
}

/// A lamp did not switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchError;

impl fmt::Display for SwitchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the lamp did not switch")
    }
}

impl core::error::Error for SwitchError {}

#[cfg(test)]
mod tests {
    use alloc::string::ToString as _;

    use super::SwitchError;

    #[test]
    fn should_describe_the_switch_error() {
        let error: &dyn core::error::Error = &SwitchError;
        assert_eq!(error.to_string(), "the lamp did not switch");
    }
}
