//! The lamp commands that the controller understands.

use esp_agent::TurnCommands;

/// What a command does to a lamp.
///
/// “it” refers to the last lamp, and “cancel” or “never mind” drops a pending
/// question.
///
/// # Examples
///
/// ```
/// use esp_agent::TurnCommands as _;
/// use esp_smarthome::command_processor::Action;
///
/// let command = Action::parse_command("Turn the red lamp off.");
/// assert_eq!(command.map(|command| command.action), Some(Action::TurnOff));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, TurnCommands)]
#[commands(previous = "it", cancel("cancel", "never mind"))]
pub enum Action {
    /// Turns a lamp on.
    #[command("turn on {target}", "turn {target} on")]
    TurnOn,
    /// Turns a lamp off.
    #[command("turn off {target}", "turn {target} off")]
    TurnOff,
}

impl Action {
    /// Returns the state the action leaves a lamp in, as it is spoken.
    pub(crate) const fn state(self) -> &'static str {
        match self {
            Self::TurnOn => "on",
            Self::TurnOff => "off",
        }
    }
}

#[cfg(test)]
mod tests {
    use esp_agent::TurnCommands as _;

    use super::Action;

    #[test]
    fn should_parse_both_spellings_of_each_action() {
        for (input, action) in [
            ("turn on the red lamp", Action::TurnOn),
            ("Turn the red lamp on.", Action::TurnOn),
            ("turn off the red lamp", Action::TurnOff),
            ("Turn the red lamp off.", Action::TurnOff),
        ] {
            let command = Action::parse_command(input).map(|command| command.action);
            assert_eq!(command, Some(action), "{input}");
        }
        for input in ["open the door", "turn on", "switch on the red lamp"] {
            assert_eq!(
                Action::parse_command(input).map(|command| command.action),
                None,
                "{input}"
            );
        }
    }
}
