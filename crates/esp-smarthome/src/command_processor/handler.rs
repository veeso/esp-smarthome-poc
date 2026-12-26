//! The esp-agent side of one turn: parsing, target lookup, lamp dispatch and timer requests.

use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;

use esp_agent::Embedder;
use esp_agent::entity_resolution::{TargetCatalog, TargetLookup as _, TargetMatch};
use esp_agent::ranking::SearchError;
use esp_agent::turns::{
    Command, DraftLimits, DraftTurnOutcome, ParseOutcome, TargetSelector, TurnHandler, TurnQuery,
    Vocabulary,
};

use super::action::{TimerOperation, VoiceCommandField};
use super::targets::{Targets, is_timer};
use super::{ANY_LAMP, Action, LampId, LampSwitch, VoiceCommand};
use crate::timers::{TimerCommand, TimerDuration, valid_amount_punctuation};

/// The politeness word that does not change what a transcript asks for.
const PLEASE: &str = "please";

/// The verb that the patterns spell as speech recognition mishears “start”.
const MISHEARD_START: &str = "star";

/// What a successful turn switched.
pub(super) struct Switched {
    pub(super) action: Action,
    pub(super) lamps: Vec<LampId>,
}

/// What a failed turn leaves to do.
pub(super) enum Failure {
    /// The first lamp that did not switch.
    Lamp { action: Action, lamp: LampId },
    /// A timer request, which the caller runs after the turn.
    Timer(TimerCommand),
    /// The named timer operation is unsupported.
    UnsupportedTimer,
}

/// What a turn of the conversation returns.
pub(super) type Outcome = DraftTurnOutcome<Switched, Failure, LampId, VoiceCommandField>;

/// The state of one turn.
pub(super) struct Turn<'p, S> {
    /// The transcript before esp-agent corrects its words and punctuation.
    transcript: &'p str,
    targets: Targets<'p>,
    lamps: &'p mut S,
    /// The embedder of the conversation, which recognizes the verb of a timer command.
    embedder: Embedder,
    /// The requested name of a target that the catalog does not hold.
    missing: Cell<Option<String>>,
    /// A corrected line without its “please”, when it is no complete command, and
    /// whether the word came first.
    polite: Cell<Option<(String, bool)>>,
}

impl<'p, S> Turn<'p, S> {
    pub(super) fn new(
        transcript: &'p str,
        catalog: &'p TargetCatalog<LampId>,
        lamps: &'p mut S,
        embedder: Embedder,
    ) -> Self {
        Self {
            transcript,
            targets: Targets(catalog),
            lamps,
            embedder,
            missing: Cell::new(None),
            polite: Cell::new(None),
        }
    }

    /// Takes the line that the turn read next to a corrected “please”, when it is no
    /// complete command, and whether the word came first.
    ///
    /// The conversation reads an unfinished command only in a whole line, so the caller
    /// runs another turn over this one.
    pub(super) fn take_polite(&self) -> Option<(String, bool)> {
        self.polite.take()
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
    type Target = LampId;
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
        // Spelling correction can turn “pleas” into “please” inside the turn.
        let line = without_please(input);
        // A spelled “please” left the transcript before the turn, so one at the start of
        // `input` is the corrected first word of the transcript.
        let leading = !input.trim_start().starts_with(line);
        let said = said(self.transcript, leading);
        let vocabulary = Vocabulary::<VoiceCommand>::derived();
        let command = vocabulary
            .parse_turn(line, embedder, min_similarity, query, &self.targets)?
            .filter(|command| fits(command, line, said, embedder));
        if command.is_some() {
            return Ok(command);
        }
        if line.len() < input.trim().len() {
            // The fewest corrections come first, so the first line is kept. The turn
            // over it refuses a word that denies the duration.
            let polite = self.polite.take().unwrap_or_else(|| (line.into(), leading));
            self.polite.set(Some(polite));
        }
        Ok(None)
    }

    fn names_target(&self, selector: &str) -> bool {
        // The default resolves the selector, which would record a wrong missing name.
        self.targets.contains_selector(without_please(selector))
    }

    fn accepts_pattern_command(&self, line: &str, target: Option<&str>) -> bool {
        // The conversation reads these commands without `parse`, so the rules of `fits`
        // apply here too.
        let Some(target) = target else {
            return misses_lamp(line);
        };
        // A corrected “please” is no lamp, alone or next to one, so `parse` reads the
        // line without it.
        if target.eq_ignore_ascii_case(PLEASE) || without_please(target) != target.trim() {
            return false;
        }
        match Vocabulary::<TimerOperation>::derived().parse(line) {
            Some(command) => {
                is_timer(target)
                    && timer_operation(line, self.transcript, &self.embedder)
                        == Some(command.action)
                    && valid_amount_punctuation(self.transcript)
            }
            // A lamp command, or the answer to a question.
            None => !is_timer(target),
        }
    }

    fn resolve_targets(&self, selector: &str) -> TargetMatch<LampId> {
        let selector = without_please(selector);
        let matched = self.targets.resolve_targets(selector);
        self.missing
            .set((matched == TargetMatch::Missing).then(|| requested_name(selector).into()));
        matched
    }

    fn visit_words(&self, visit: &mut dyn FnMut(&str)) {
        // “star” is itself a misheard “start”, so no word is corrected toward it.
        Vocabulary::<VoiceCommand>::derived().visit_words(&mut |word| {
            if word != MISHEARD_START {
                visit(word);
            }
        });
        self.targets.visit_words(visit);
        TimerDuration::visit_words(visit);
        visit(PLEASE);
    }

    fn matches_target(&self, target: LampId, reply: &str) -> bool {
        self.targets.matches_target(target, without_please(reply))
    }

    fn dispatch(
        &mut self,
        action: VoiceCommand,
        targets: &[LampId],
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

/// Returns whether `line` is a lamp command that misses its lamp.
///
/// Every timer pattern names its target today. The action is checked all the same, so
/// that a timer pattern without one never asks which lamp.
fn misses_lamp(line: &str) -> bool {
    let Ok(ParseOutcome::Incomplete(mut draft)) =
        VoiceCommand::parse_draft(line, &DraftLimits::default())
    else {
        return false;
    };
    draft.fill(VoiceCommandField::Target, ANY_LAMP).is_ok()
        && matches!(
            draft.try_complete().map(|command| command.action),
            Ok(VoiceCommand::TurnOn | VoiceCommand::TurnOff)
        )
}

/// Recognizes a timer operation in the transcript or its spelling correction.
/// A word present in the model (for example “get”) keeps its own meaning.
/// Unfamiliar spellings such as “cansel” can use the correction from this turn.
fn timer_operation(line: &str, transcript: &str, embedder: &Embedder) -> Option<TimerOperation> {
    let vocabulary = Vocabulary::<TimerOperation>::derived();
    if let Some(command) = vocabulary.parse(transcript) {
        return Some(command.action);
    }
    if transcript == line {
        return None;
    }
    let verb = transcript.split_whitespace().next()?;
    let tokenizer = embedder.tokenizer();
    if matches!(tokenizer.encode_with_unk(verb).as_slice(), [id] if *id != tokenizer.unk_id()) {
        return None;
    }
    vocabulary.parse(line).map(|command| command.action)
}

/// Returns `transcript` without its first word, if `leading` tells that the word is a
/// misheard “please”. The verb of the command follows it.
pub(super) fn said(transcript: &str, leading: bool) -> &str {
    let transcript = transcript.trim_start();
    match transcript.split_once(char::is_whitespace) {
        Some((_, rest)) if leading => rest.trim_start(),
        _ => transcript,
    }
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
pub(super) fn without_please(input: &str) -> &str {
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
