//! Interprets lamp commands with esp-agent and answers each transcript with one reply.

use core::fmt;

use esp_agent::{Agent, AgentError, Knowledge, Model, TargetCatalog, TargetId};

use self::handler::Turn;
use crate::protocol::{Request, SpokenReply};

mod action;
mod handler;
mod reply;

#[doc(inline)]
pub use action::Action;

/// The most lamps the agent offers in one question and remembers for “it”.
pub const MEMORY: usize = 4;

/// Understands lamp commands and answers each transcript with one reply.
///
/// An ambiguous command is answered with a question, and the next transcript can
/// pick the lamp. “it” refers to the last lamp that switched.
#[derive(Debug)]
pub struct CommandProcessor<'k, S> {
    agent: Agent<'k, Action>,
    catalog: &'k TargetCatalog,
    lamps: S,
}

impl<'k, S> CommandProcessor<'k, S>
where
    S: LampSwitch,
{
    /// Creates a processor that switches the lamps of `catalog` through `lamps`.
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
    /// let knowledge = Knowledge::new(Embedder::new(POTION));
    /// let mut processor = CommandProcessor::new(POTION, &knowledge, &LAMPS, DeskLamp { on: false })?;
    /// let reply = processor.handle(Request::Transcript("turn on the desk lamp".into())).unwrap();
    /// assert_eq!(reply.text, "Desk lamp turned on");
    /// assert!(processor.lamps().on);
    /// # Ok::<(), esp_agent::AgentError>(())
    /// ```
    pub fn new(
        model: Model,
        knowledge: &'k Knowledge<Action>,
        catalog: &'k TargetCatalog,
        lamps: S,
    ) -> Result<Self, AgentError> {
        let agent = Agent::builder(model, knowledge).context(MEMORY).build()?;
        Ok(Self {
            agent,
            catalog,
            lamps,
        })
    }

    /// Handles one request, and returns the reply to speak, if any.
    ///
    /// A [`Request::Transcript`] always gets one reply. A [`Request::Cancel`]
    /// drops the pending question without a reply, and keeps the last lamp.
    pub fn handle(&mut self, request: Request) -> Option<SpokenReply> {
        match request {
            Request::Transcript(text) => {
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
