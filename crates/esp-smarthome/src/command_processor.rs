//! Interprets lamp and timer commands and answers each transcript with one reply.
//!
//! Every transcript goes to an esp-agent turn, so that a misheard word is corrected
//! toward the vocabulary. A command that misses its lamp or duration is kept and asked
//! about. A turn that asks for a timer is handed back, and then changes the timers
//! through [`TimerControl`].

use alloc::string::String;
use core::{fmt, hint};

use esp_agent::entity_resolution::TargetCatalog;
use esp_agent::turns::{
    Conversation, DraftConversation, DraftError, DraftLimits, DraftTurnOutcome,
};
use esp_agent::{Embedder, Query};

use self::action::VoiceCommandField;
use self::handler::{Outcome, Turn};
use self::reply::Answer;
use crate::protocol::{Request, SpokenReply};
use crate::timers::{TimerControl, valid_amount_punctuation};

mod action;
mod handler;
mod reply;
mod targets;

#[doc(inline)]
pub use action::{Action, VoiceCommand};

/// The identity of a lamp in a catalog. `LampId::MAX` is reserved for the timer.
pub type LampId = u32;

/// The most lamps the agent offers in one question and remembers for “it”.
pub const MEMORY: usize = 4;

/// The word for a lamp that stands for any of them.
const ANY_LAMP: &str = "lamp";

/// The lowest similarity at which esp-agent accepts a transcript as a command.
///
/// It was measured with INT8 usem-500k-en. At 0.40 “toggle the red lamp” turns the
/// lamp off, and at 0.46 “switch on the red lamp” fails.
const MIN_SIMILARITY: f32 = 0.43;

/// Understands lamp and timer commands and answers each transcript with one reply.
///
/// An ambiguous lamp command is answered with a question, and the next transcript
/// can pick the lamp. A command that misses its lamp or duration is answered with a
/// question too, and runs once the answer is valid. A refused answer repeats the
/// question, unless the transcript is recognized as a new command: that ends the
/// question even when the new command is refused. “it” refers to the last lamp
/// that switched. A timer command starts or cancels a timer, and drops a pending
/// question.
///
/// Esp-agent interprets every transcript, timer commands included.
#[derive(Debug)]
pub struct CommandProcessor<'k, S, T> {
    conversation: DraftConversation<VoiceCommand, LampId>,
    catalog: &'k TargetCatalog<LampId>,
    lamps: S,
    timers: T,
}

impl<'k, S, T> CommandProcessor<'k, S, T>
where
    S: LampSwitch,
    T: TimerControl,
{
    /// Creates a processor that understands commands with `embedder`,
    /// switches the lamps of `catalog` through `lamps`, and starts and cancels
    /// timers through `timers`.
    ///
    /// # Examples
    ///
    /// ```
    /// use esp_agent::{Embedder, model};
    /// use esp_agent::entity_resolution::TargetCatalog;
    /// use esp_agent::turns::targets;
    /// use esp_smarthome::command_processor::{
    ///     Action, CommandProcessor, LampId, LampSwitch, SwitchError,
    /// };
    /// use esp_smarthome::protocol::Request;
    /// use esp_smarthome::timers::{TimerCommand, TimerControl, TimerError};
    ///
    /// static EMBEDDER: Embedder = Embedder::new(model!("../../models/usem-500k-en", encoding = "int8-row"));
    /// static LAMPS: TargetCatalog<LampId> = targets! { device Desk = 1, "desk lamp" {} };
    ///
    /// struct DeskLamp { on: bool }
    ///
    /// impl LampSwitch for DeskLamp {
    ///     fn switch(&mut self, _: LampId, action: Action) -> Result<(), SwitchError> {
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
    /// let mut processor = CommandProcessor::new(EMBEDDER, &LAMPS, DeskLamp { on: false }, NoTimers);
    /// let request = Request::Transcript("turn on the desk lamp".into());
    /// let reply = embassy_futures::block_on(processor.handle(request)).unwrap();
    /// assert_eq!(reply.text, "Desk lamp turned on");
    /// assert!(processor.lamps().on);
    /// ```
    #[must_use]
    pub fn new(
        embedder: Embedder,
        catalog: &'k TargetCatalog<LampId>,
        lamps: S,
        timers: T,
    ) -> Self {
        Self {
            conversation: Conversation::builder(embedder)
                .context(MEMORY)
                .drafts(DraftLimits::default())
                .build(),
            catalog,
            lamps,
            timers,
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
                self.interpret(handler::without_please(&text))
            }
            Request::Cancel => {
                self.conversation.cancel();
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

    /// Interprets `text`, and words the reply to it.
    fn interpret(&mut self, text: &str) -> Answer {
        // Correcting a word can drop the sign of an amount, so a signed or fractional
        // answer to a duration question is read as it is.
        let asks_duration = self
            .conversation
            .pending_field()
            .is_some_and(|field| field != VoiceCommandField::Target);
        let minimum = if asks_duration && !valid_amount_punctuation(text) {
            1.0
        } else {
            MIN_SIMILARITY
        };
        let (mut outcome, mut missing, polite) = self.turn(text, text, minimum);
        // A misheard “please” is corrected inside the turn, which reads only a complete
        // command without it. An unfinished one gets a turn of its own, as it does when
        // the word is spelled right. The guards of that turn still read what was said,
        // because the corrected line has lost the sign of an amount and the verb.
        if let Some((command, leading)) = polite
            && matches!(
                outcome,
                DraftTurnOutcome::Unrecognized
                    | DraftTurnOutcome::Rejected(_)
                    | DraftTurnOutcome::NeedTarget
                    | DraftTurnOutcome::Clarify(_)
            )
        {
            (outcome, missing, _) = self.turn(&command, handler::said(text, leading), minimum);
        }
        if let DraftTurnOutcome::NeedField(VoiceCommandField::Target) = outcome {
            // “turn on” asks the same question as “turn on the lamp”.
            (outcome, missing, _) = self.turn(ANY_LAMP, ANY_LAMP, minimum);
        }
        // A refused answer leaves its question open, so ask it again.
        if let DraftTurnOutcome::Rejected(_) = outcome
            && let Some(field) = self.conversation.pending_field()
        {
            outcome = DraftTurnOutcome::NeedField(field);
        }
        reply::reply(&outcome, missing.as_deref(), self.catalog)
    }

    /// Runs one esp-agent turn over `text`, and returns its outcome, the target name
    /// that it did not find, and the line that it read next to a corrected “please”
    /// without finding a complete command, with whether the word came first.
    ///
    /// `transcript` is the line as the user said it, which the turn checks the sign of
    /// an amount and the verb of a timer command in.
    fn turn(
        &mut self,
        text: &str,
        transcript: &str,
        minimum: f32,
    ) -> (Outcome, Option<String>, Option<(String, bool)>) {
        let embedder = *self.conversation.embedder();
        // The conversation picks between this minimum and 1.0, and LLVM folds the two
        // known values into a float constant pool that the Xtensa backend of the
        // esp toolchain cannot select. An opaque value avoids the pool.
        let minimum = hint::black_box(minimum);
        let mut turn = Turn::new(transcript, self.catalog, &mut self.lamps, embedder);
        let outcome = match self.conversation.turn(Query::new(text), minimum, &mut turn) {
            Ok(outcome) => outcome,
            // More lamps share the name than a question can offer, as when a complete
            // command names them. The conversation has dropped the unfinished command.
            Err(DraftError::StateLimit) => DraftTurnOutcome::NeedTarget,
            // A line over the input, field, or work limit has dropped the pending
            // command. Any other error keeps it, and the reply ends the conversation.
            Err(_) => DraftTurnOutcome::Unrecognized,
        };
        let polite = turn.take_polite();
        (outcome, turn.into_missing(), polite)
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
    fn switch(&mut self, lamp: LampId, action: Action) -> Result<(), SwitchError>;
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
