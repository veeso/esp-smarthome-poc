//! Interprets lamp and timer commands and answers each transcript with one reply.
//!
//! A timer command is read before the esp-agent turn, and changes the timers through
//! [`TimerControl`]. Every other transcript goes to esp-agent as a lamp command.

use core::fmt;

use esp_agent::{Agent, AgentError, Knowledge, Model, TargetCatalog, TargetId};

use self::handler::Turn;
use crate::protocol::{Request, SpokenReply};
use crate::timers::{TimerCommand, TimerControl};

mod action;
mod handler;
mod reply;

#[doc(inline)]
pub use action::Action;

/// The most lamps the agent offers in one question and remembers for “it”.
pub const MEMORY: usize = 4;

/// Understands lamp and timer commands and answers each transcript with one reply.
///
/// An ambiguous lamp command is answered with a question, and the next transcript
/// can pick the lamp. “it” refers to the last lamp that switched. A timer command
/// starts or cancels a timer, and drops a pending question.
#[derive(Debug)]
pub struct CommandProcessor<'k, S, T> {
    agent: Agent<'k, Action>,
    catalog: &'k TargetCatalog,
    lamps: S,
    timers: T,
}

impl<'k, S, T> CommandProcessor<'k, S, T>
where
    S: LampSwitch,
    T: TimerControl,
{
    /// Creates a processor that switches the lamps of `catalog` through `lamps`
    /// and starts and cancels timers through `timers`.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::ModelMismatch`] when `knowledge` was embedded with
    /// another model than `model`.
    ///
    /// # Examples
    ///
    /// ```
    /// use esp_agent::{Embedder, Knowledge, Model, TargetCatalog, TargetId, model, targets};
    /// use esp_smarthome::command_processor::{Action, CommandProcessor, LampSwitch, SwitchError};
    /// use esp_smarthome::protocol::Request;
    /// use esp_smarthome::timers::{TimerCommand, TimerControl, TimerError};
    ///
    /// static POTION: Model = model!("../../models/potion-base-2M");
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
    /// let knowledge = Knowledge::new(Embedder::new(POTION));
    /// let mut processor =
    ///     CommandProcessor::new(POTION, &knowledge, &LAMPS, DeskLamp { on: false }, NoTimers)?;
    /// let request = Request::Transcript("turn on the desk lamp".into());
    /// let reply = embassy_futures::block_on(processor.handle(request)).unwrap();
    /// assert_eq!(reply.text, "Desk lamp turned on");
    /// assert!(processor.lamps().on);
    /// # Ok::<(), esp_agent::AgentError>(())
    /// ```
    pub fn new(
        model: Model,
        knowledge: &'k Knowledge<Action>,
        catalog: &'k TargetCatalog,
        lamps: S,
        timers: T,
    ) -> Result<Self, AgentError> {
        let agent = Agent::builder(model, knowledge).context(MEMORY).build()?;
        Ok(Self {
            agent,
            catalog,
            lamps,
            timers,
        })
    }

    /// Handles one request, and returns the reply to speak, if any.
    ///
    /// A [`Request::Transcript`] always gets one reply. A [`Request::Cancel`]
    /// drops the pending question without a reply, and keeps the last lamp.
    pub async fn handle(&mut self, request: Request) -> Option<SpokenReply> {
        match request {
            Request::Transcript(text) => {
                if let Some(command) = TimerCommand::parse(&text) {
                    self.agent.cancel();
                    let result = self.timers.execute(command).await;
                    return Some(reply::timer(command, result));
                }
                let mut turn = Turn::new(self.catalog, &mut self.lamps);
                let outcome = self.agent.turn(&text, &mut turn);
                let missing = turn.into_missing();
                Some(reply::reply(&outcome, missing.as_deref(), self.catalog))
            }
            Request::Cancel => {
                self.agent.cancel();
                None
            }
        }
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
