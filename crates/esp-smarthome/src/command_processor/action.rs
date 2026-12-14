//! The voice commands that the controller understands.

use esp_agent::turns::TurnCommands;

use crate::timers::TimerDuration;

/// What a command does to a lamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Turns a lamp on.
    TurnOn,
    /// Turns a lamp off.
    TurnOff,
}

/// Every phrase that esp-agent can interpret: lamp and timer commands.
///
/// “it” refers to the last lamp, and “cancel” or “never mind” drops a pending
/// question. A timer is a target named “timer” next to the lamps, because every
/// phrase of esp-agent 0.8 names a target.
///
/// # Examples
///
/// ```
/// use esp_agent::turns::TurnCommands as _;
/// use esp_smarthome::command_processor::VoiceCommand;
///
/// let command = VoiceCommand::parse_command("Turn the red lamp off.");
/// assert_eq!(command.map(|command| command.action), Some(VoiceCommand::TurnOff));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, TurnCommands)]
#[commands(crate = ::esp_agent::turns, previous = "it", cancel("cancel", "never mind"))]
pub enum VoiceCommand {
    /// Turns a lamp on.
    #[command("turn on {target}", "turn {target} on")]
    TurnOn,
    /// Turns a lamp off.
    #[command("turn off {target}", "turn {target} off")]
    TurnOff,
    /// Starts a timer.
    #[command(
        "set {target} for {duration}",
        "start {target} for {duration}",
        "set a {duration} {target}",
        "set an {duration} {target}",
        "start a {duration} {target}",
        "start an {duration} {target}"
    )]
    StartTimer {
        /// How long the timer runs.
        duration: TimerDuration,
    },
    /// Cancels a running timer.
    #[command(
        "cancel the {duration} {target}",
        "cancel my {duration} {target}",
        "cancel {duration} {target}",
        "stop the {duration} {target}",
        "stop my {duration} {target}",
        "stop {duration} {target}"
    )]
    CancelTimer {
        /// How long the timer to cancel runs.
        duration: TimerDuration,
    },
    /// Recognizes unsupported timer operations so they cannot be corrected to a cancellation.
    #[command(
        "show the {duration} {target}",
        "reset the {duration} {target}",
        "pause the {duration} {target}"
    )]
    UnsupportedTimer {
        /// How long the named timer runs.
        duration: TimerDuration,
    },
}

/// Recognizes the requested operation independently of the timer name and duration.
/// The target capture consumes the rest of the request without scoring its words.
#[derive(Clone, Copy, PartialEq, Eq, TurnCommands)]
#[commands(crate = ::esp_agent::turns)]
pub(super) enum TimerOperation {
    #[command("set {target}", "start {target}", "sat {target}", "star {target}")]
    Start,
    #[command("cancel {target}", "stop {target}")]
    Cancel,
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
    use esp_agent::turns::TurnCommands as _;

    use super::VoiceCommand;

    #[test]
    fn should_parse_both_spellings_of_each_action() {
        for (input, action) in [
            ("turn on the red lamp", VoiceCommand::TurnOn),
            ("Turn the red lamp on.", VoiceCommand::TurnOn),
            ("turn off the red lamp", VoiceCommand::TurnOff),
            ("Turn the red lamp off.", VoiceCommand::TurnOff),
        ] {
            let command = VoiceCommand::parse_command(input).map(|command| command.action);
            assert_eq!(command, Some(action), "{input}");
        }
        for input in ["open the door", "turn on", "switch on the red lamp"] {
            assert_eq!(
                VoiceCommand::parse_command(input).map(|command| command.action),
                None,
                "{input}"
            );
        }
    }
}
