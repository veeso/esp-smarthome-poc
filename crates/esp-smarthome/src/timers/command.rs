//! The requests that start and cancel a timer.

use super::duration::TimerDuration;

/// A request to start or cancel a timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerCommand {
    /// Start a timer of this length.
    Start(TimerDuration),
    /// Cancel a running timer of this length.
    Cancel(TimerDuration),
}
