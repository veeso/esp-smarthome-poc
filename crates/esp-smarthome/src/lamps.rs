//! The lamps the controller knows, and the switch that drives them.
//!
//! The controller has two lamps with stable identities: the red lamp and the
//! blue lamp, which are the red and the blue LED of the board. [`LAMPS`] names
//! them for the command processor, and [`Lamps`] switches them.

use esp_agent::entity_resolution::TargetCatalog;
use esp_agent::turns::targets;

use crate::command_processor::{Action, LampId, LampSwitch, SwitchError};

/// The identity of the red lamp in [`LAMPS`].
pub const RED_LAMP: LampId = 1;

/// The identity of the blue lamp in [`LAMPS`].
pub const BLUE_LAMP: LampId = 2;

/// The lamps commands can name.
///
/// The red lamp answers to “red” and “red one”, and the blue lamp to “blue” and
/// “blue one”. “lamp” alone could mean either, so it asks which one.
pub static LAMPS: TargetCatalog<LampId> = targets! {
    device Red = RED_LAMP, "red lamp" { aliases ["red", "red one"]; }
    device Blue = BLUE_LAMP, "blue lamp" { aliases ["blue", "blue one"]; }
    choose "lamp" from [Red, Blue];
};

/// A device that turns on and off.
pub trait Power {
    /// Turns the device on when `on` is `true`, and off otherwise.
    ///
    /// # Errors
    ///
    /// Returns [`SwitchError`] when the device did not switch.
    fn set_power(&mut self, on: bool) -> Result<(), SwitchError>;
}

/// Switches the lamps of [`LAMPS`].
///
/// Each lamp is driven through its own `L`.
///
/// # Examples
///
/// ```
/// use esp_smarthome::command_processor::{Action, LampSwitch, SwitchError};
/// use esp_smarthome::lamps::{Lamps, Power, RED_LAMP};
///
/// #[derive(Debug, Default)]
/// struct Led {
///     on: bool,
/// }
///
/// impl Power for Led {
///     fn set_power(&mut self, on: bool) -> Result<(), SwitchError> {
///         self.on = on;
///         Ok(())
///     }
/// }
///
/// let mut lamps = Lamps::new(Led::default(), Led::default());
/// lamps.switch(RED_LAMP, Action::TurnOn)?;
/// # Ok::<(), SwitchError>(())
/// ```
#[derive(Debug)]
pub struct Lamps<L> {
    red: L,
    blue: L,
}

impl<L> Lamps<L> {
    /// Creates the switch over the devices of the red and the blue lamp.
    ///
    /// Both lamps are expected to be off, as the firmware's LEDs are when it
    /// starts.
    #[must_use]
    pub const fn new(red: L, blue: L) -> Self {
        Self { red, blue }
    }
}

impl<L> LampSwitch for Lamps<L>
where
    L: Power,
{
    fn switch(&mut self, lamp: LampId, action: Action) -> Result<(), SwitchError> {
        match lamp {
            RED_LAMP => self.red.set_power(action == Action::TurnOn),
            BLUE_LAMP => self.blue.set_power(action == Action::TurnOn),
            _ => Err(SwitchError),
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use esp_agent::entity_resolution::TargetMatch;

    use super::{BLUE_LAMP, LAMPS, LampSwitch as _, Lamps, Power, RED_LAMP};
    use crate::command_processor::{Action, SwitchError};

    /// Counts the times a lamp is asked to switch.
    #[derive(Debug, Default)]
    struct CountingLamp {
        switches: usize,
    }

    impl Power for CountingLamp {
        fn set_power(&mut self, _on: bool) -> Result<(), SwitchError> {
            self.switches += 1;
            Ok(())
        }
    }

    #[test]
    fn should_name_each_lamp_with_a_stable_identity() {
        assert_eq!(LAMPS.name(RED_LAMP), Some("red lamp"));
        assert_eq!(LAMPS.name(BLUE_LAMP), Some("blue lamp"));
        assert_eq!(
            LAMPS.resolve_targets("red lamp"),
            TargetMatch::Resolved(vec![RED_LAMP])
        );
        assert_eq!(
            LAMPS.resolve_targets("blue lamp"),
            TargetMatch::Resolved(vec![BLUE_LAMP])
        );
        assert_eq!(
            LAMPS.resolve_targets("lamp"),
            TargetMatch::Ambiguous(vec![RED_LAMP, BLUE_LAMP])
        );
        for (lamp, reply) in [
            (RED_LAMP, "red"),
            (RED_LAMP, "red one"),
            (BLUE_LAMP, "blue"),
            (BLUE_LAMP, "blue one"),
        ] {
            assert!(LAMPS.matches_target(lamp, reply), "{reply}");
        }
        assert!(!LAMPS.matches_target(RED_LAMP, "blue"));
    }

    #[test]
    fn should_refuse_an_unknown_lamp_without_switching() {
        let mut lamps = Lamps::new(CountingLamp::default(), CountingLamp::default());
        assert_eq!(lamps.switch(3, Action::TurnOn), Err(SwitchError));
        assert_eq!(lamps.red.switches, 0);
        assert_eq!(lamps.blue.switches, 0);
    }
}
