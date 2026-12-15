//! The esp-agent side of one turn: parsing, target lookup, lamp dispatch and timer requests.

use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;

use esp_agent::model::Embedder;
use esp_agent::ranking::SearchError;
use esp_agent::turns::{
    Command, TargetCatalog, TargetId, TargetLookup as _, TargetMatch, TargetSelector, TurnHandler,
    TurnQuery, Vocabulary,
};

use super::action::TimerOperation;
use super::targets::{Targets, is_timer};
use super::{Action, LampSwitch, VoiceCommand};
use crate::timers::{TimerCommand, TimerDuration};

/// The politeness word that does not change what a transcript asks for.
const PLEASE: &str = "please";

/// What a successful turn switched.
pub(super) struct Switched {
    pub(super) action: Action,
    pub(super) lamps: Vec<TargetId>,
}

/// What a failed turn leaves to do.
pub(super) enum Failure {
    /// The first lamp that did not switch.
    Lamp { action: Action, lamp: TargetId },
    /// A timer request, which the caller runs after the turn.
    Timer(TimerCommand),
    /// The named timer operation is unsupported.
    UnsupportedTimer,
}

/// The state of one turn.
pub(super) struct Turn<'p, S> {
    /// The transcript before esp-agent corrects its words and punctuation.
    transcript: &'p str,
    targets: Targets<'p>,
    lamps: &'p mut S,
    /// The similarity that a timer command needs while a question is pending.
    minimum: f32,
    /// Whether a question is pending, which esp-agent then answers with exact commands only.
    pending: bool,
    /// The requested name of a target that the catalog does not hold.
    missing: Cell<Option<String>>,
}

impl<'p, S> Turn<'p, S> {
    pub(super) fn new(
        transcript: &'p str,
        catalog: &'p TargetCatalog,
        lamps: &'p mut S,
        minimum: f32,
        pending: bool,
    ) -> Self {
        Self {
            transcript,
            targets: Targets(catalog),
            lamps,
            minimum,
            pending,
            missing: Cell::new(None),
        }
    }

    /// Returns the name the turn looked up and did not find.
    pub(super) fn into_missing(self) -> Option<String> {
        self.missing.into_inner()
    }
}

impl<S> TurnHandler<VoiceCommand> for Turn<'_, S>
where
    S: LampSwitch,
{
    type Success = Switched;
    type Error = Failure;

    fn cancels(&self, input: &str) -> bool {
        Vocabulary::<VoiceCommand>::derived().cancels(without_please(input))
    }

    fn parse<'a>(
        &self,
        input: &'a str,
        embedder: &Embedder,
        min_similarity: f32,
        query: &TurnQuery<'_>,
    ) -> Result<Option<Command<'a, VoiceCommand>>, SearchError> {
        self.missing.set(None);
        let line = without_please(input);
        let vocabulary = Vocabulary::<VoiceCommand>::derived();
        let command = vocabulary
            .parse_turn(line, embedder, min_similarity, query, &self.targets)?
            .filter(|command| fits(command, line, self.transcript, embedder));
        if command.is_some() || !self.pending || min_similarity < 1.0 {
            return Ok(command);
        }
        // A pending question gets exact commands only, but a timer command is never
        // an answer to it, so it is ranked as it is without a question.
        Ok(vocabulary
            .parse_turn(line, embedder, self.minimum, query, &self.targets)?
            .filter(|command| {
                is_timer_command(command) && fits(command, line, self.transcript, embedder)
            }))
    }

    fn resolve_targets(&self, selector: &str) -> TargetMatch {
        let matched = self.targets.resolve_targets(selector);
        self.missing
            .set((matched == TargetMatch::Missing).then(|| requested_name(selector).into()));
        matched
    }

    fn visit_words(&self, visit: &mut dyn FnMut(&str)) {
        Vocabulary::<VoiceCommand>::derived().visit_words(visit);
        self.targets.visit_words(visit);
        TimerDuration::visit_words(visit);
        visit(PLEASE);
    }

    fn matches_target(&self, target: TargetId, reply: &str) -> bool {
        self.targets.matches_target(target, without_please(reply))
    }

    fn dispatch(
        &mut self,
        action: VoiceCommand,
        targets: &[TargetId],
    ) -> Result<Self::Success, Self::Error> {
        let action = match action {
            VoiceCommand::TurnOn => Action::TurnOn,
            VoiceCommand::TurnOff => Action::TurnOff,
            VoiceCommand::StartTimer { duration } => {
                return Err(Failure::Timer(TimerCommand::Start(duration)));
            }
            VoiceCommand::CancelTimer { duration } => {
                return Err(Failure::Timer(TimerCommand::Cancel(duration)));
            }
            VoiceCommand::UnsupportedTimer { .. } => return Err(Failure::UnsupportedTimer),
        };
        for &lamp in targets {
            if self.lamps.switch(lamp, action).is_err() {
                return Err(Failure::Lamp { action, lamp });
            }
        }
        Ok(Switched {
            action,
            lamps: targets.to_vec(),
        })
    }
}

/// Returns whether `command` starts or cancels a timer.
fn is_timer_command(command: &Command<'_, VoiceCommand>) -> bool {
    matches!(
        command.action,
        VoiceCommand::StartTimer { .. } | VoiceCommand::CancelTimer { .. }
    )
}

/// Returns whether `command`, read from `line`, is a complete command.
///
/// A lamp command must not name the timer. A timer command must name it, and
/// `line` must say the whole amount of its duration.
fn fits(
    command: &Command<'_, VoiceCommand>,
    line: &str,
    transcript: &str,
    embedder: &Embedder,
) -> bool {
    let names_timer = matches!(command.target, TargetSelector::Explicit(name) if is_timer(name));
    let (operation, duration) = match command.action {
        VoiceCommand::TurnOn | VoiceCommand::TurnOff => return !names_timer,
        VoiceCommand::UnsupportedTimer { .. } => return names_timer,
        VoiceCommand::StartTimer { duration } => (TimerOperation::Start, duration),
        VoiceCommand::CancelTimer { duration } => (TimerOperation::Cancel, duration),
    };
    names_timer
        && timer_operation(line, transcript, embedder) == Some(operation)
        && duration.is_whole_amount_of(line, transcript)
}

/// Recognizes a timer operation in the transcript or its spelling correction.
/// A word present in the model (for example “get”) keeps its own meaning.
/// Unfamiliar spellings such as “cansel” can use the correction from this turn.
fn timer_operation(line: &str, transcript: &str, embedder: &Embedder) -> Option<TimerOperation> {
    let raw = without_please(transcript);
    let vocabulary = Vocabulary::<TimerOperation>::derived();
    if let Some(command) = vocabulary.parse(raw) {
        return Some(command.action);
    }
    if raw == line {
        return None;
    }
    let verb = raw.split_whitespace().next()?;
    let tokenizer = embedder.tokenizer();
    if matches!(tokenizer.encode_with_unk(verb).as_slice(), [id] if *id != tokenizer.unk_id()) {
        return None;
    }
    vocabulary.parse(line).map(|command| command.action)
}

/// Removes standalone “please” between words so the agent can match the full phrase.
pub(super) fn remove_inner_please(input: &mut String) {
    let separator = |c: char| c.is_whitespace() || c == ',';
    while let Some((start, _)) = input.match_indices(['p', 'P']).find(|&(start, _)| {
        let end = start + PLEASE.len();
        input
            .get(start..end)
            .is_some_and(|word| word.eq_ignore_ascii_case(PLEASE))
            && input[..start].ends_with(separator)
            && input[end..].starts_with(separator)
    }) {
        let before = input[..start].trim_end_matches(separator).len();
        let after = input.len()
            - input[start + PLEASE.len()..]
                .trim_start_matches(separator)
                .len();
        input.replace_range(before..after, " ");
    }
}

/// Returns `input` without a “please” at its start or end.
fn without_please(input: &str) -> &str {
    let separator = |c: char| c.is_whitespace() || c == ',';
    let mut text = input.trim();
    if let Some((first, rest)) = text.split_once(separator)
        && first.eq_ignore_ascii_case(PLEASE)
    {
        text = rest.trim_start_matches(separator);
    }
    let sentence =
        text.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '!' | '?'));
    match sentence.rsplit_once(separator) {
        Some((rest, last)) if last.eq_ignore_ascii_case(PLEASE) => rest.trim_end_matches(separator),
        _ => text,
    }
}

/// Returns the target name in `selector`, without the article and final punctuation.
fn requested_name(selector: &str) -> &str {
    let name = selector
        .trim_start()
        .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '!' | '?'));
    match name.get(..4) {
        Some(article) if article.eq_ignore_ascii_case("the ") => name[4..].trim_start(),
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::requested_name;

    #[test]
    fn should_keep_only_the_requested_name() {
        for (selector, name) in [
            ("the kitchen lamp", "kitchen lamp"),
            (" The Kitchen Lamp. ", "Kitchen Lamp"),
            ("garage!", "garage"),
            ("theater lamp", "theater lamp"),
        ] {
            assert_eq!(requested_name(selector), name, "{selector}");
        }
    }
}
