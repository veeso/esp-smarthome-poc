//! The esp-agent side of one turn: parsing, target lookup and lamp dispatch.

use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;

use esp_agent::{
    Command, TargetCatalog, TargetId, TargetMatch, TurnCommands as _, TurnHandler, Vocabulary,
};

use super::{Action, LampSwitch};

/// The politeness word that does not change what a transcript asks for.
const PLEASE: &str = "please";

/// What a successful turn switched.
pub(super) struct Switched {
    pub(super) action: Action,
    pub(super) lamps: Vec<TargetId>,
}

/// The first lamp of a turn that did not switch.
pub(super) struct Failure {
    pub(super) action: Action,
    pub(super) lamp: TargetId,
}

/// The state of one turn.
pub(super) struct Turn<'p, S> {
    catalog: &'p TargetCatalog,
    lamps: &'p mut S,
    /// The requested name of a target that the catalog does not hold.
    missing: Cell<Option<String>>,
}

impl<'p, S> Turn<'p, S> {
    pub(super) fn new(catalog: &'p TargetCatalog, lamps: &'p mut S) -> Self {
        Self {
            catalog,
            lamps,
            missing: Cell::new(None),
        }
    }

    /// Returns the name the turn looked up and did not find.
    pub(super) fn into_missing(self) -> Option<String> {
        self.missing.into_inner()
    }
}

impl<S> TurnHandler<Action> for Turn<'_, S>
where
    S: LampSwitch,
{
    type Success = Switched;
    type Error = Failure;

    fn cancels(&self, input: &str) -> bool {
        Vocabulary::<Action>::derived().cancels(without_please(input))
    }

    fn parse<'a>(
        &self,
        input: &'a str,
        _suggested: Option<&Action>,
    ) -> Option<Command<'a, Action>> {
        Action::parse_command(without_please(input))
    }

    fn resolve_targets(&self, selector: &str) -> TargetMatch {
        let matched = self.catalog.resolve_targets(selector);
        if matched == TargetMatch::Missing {
            self.missing.set(Some(requested_name(selector).into()));
        }
        matched
    }

    fn matches_target(&self, target: TargetId, reply: &str) -> bool {
        self.catalog.matches_target(target, without_please(reply))
    }

    fn dispatch(
        &mut self,
        action: Action,
        targets: &[TargetId],
    ) -> Result<Self::Success, Self::Error> {
        for &lamp in targets {
            if self.lamps.switch(lamp, action).is_err() {
                return Err(Failure { action, lamp });
            }
        }
        Ok(Switched {
            action,
            lamps: targets.to_vec(),
        })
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
