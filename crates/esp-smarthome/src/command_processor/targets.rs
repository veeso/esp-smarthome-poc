//! The targets of a turn: the lamps of the catalog and the timer.

use alloc::vec;

use esp_agent::entity_resolution::{TargetCatalog, TargetLookup, TargetMatch};
use esp_agent::turns::targets;

use super::LampId;
use super::handler::without_please;

/// The identity of the timer, which no lamp of a catalog uses.
const TIMER: LampId = LampId::MAX;

/// Timer selectors, including the indefinite article in “set a timer for …”.
///
/// Keeping the article in the selector lets one command template cover both forms.
static TIMER_NAME: TargetCatalog<LampId> = targets! {
    device Timer = 1, "timer" {}
    group ["a timer", "an timer", "my timer"] = [Timer];
};

/// Returns whether `selector` names the timer.
pub(super) fn is_timer(selector: &str) -> bool {
    TIMER_NAME.contains_selector(without_please(selector))
}

/// The lamps of a catalog, and the timer next to them.
pub(super) struct Targets<'p>(pub(super) &'p TargetCatalog<LampId>);

impl TargetLookup for Targets<'_> {
    type Target = LampId;

    fn resolve_targets(&self, selector: &str) -> TargetMatch<LampId> {
        if is_timer(selector) {
            TargetMatch::Resolved(vec![TIMER])
        } else {
            self.0.resolve_targets(selector)
        }
    }

    fn contains_selector(&self, selector: &str) -> bool {
        is_timer(selector) || self.0.contains_selector(selector)
    }

    fn visit_words(&self, visit: &mut dyn FnMut(&str)) {
        TIMER_NAME.visit_words(visit);
        self.0.visit_words(visit);
    }

    fn matches_target(&self, target: LampId, reply: &str) -> bool {
        self.0.matches_target(target, reply)
    }
}
