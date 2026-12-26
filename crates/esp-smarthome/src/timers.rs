//! Spoken timers and the service that starts one independently cancellable task per timer.

use core::fmt;

mod command;
mod duration;
mod service;

#[doc(inline)]
pub use command::TimerCommand;
pub(crate) use duration::valid_amount_punctuation;
#[doc(inline)]
pub use duration::{TimeUnit, TimerDuration};
#[doc(inline)]
pub use service::{TimerClient, TimerWorkers, run_service};

/// The most timers that run at once.
pub const MAX_TIMERS: usize = 4;

/// Why a timer request failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerError {
    /// All [`MAX_TIMERS`] slots are running timers or waiting to queue their announcements.
    Full,
    /// No running timer has the requested length.
    NotFound,
}

impl fmt::Display for TimerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Full => "no timer slot is available",
            Self::NotFound => "no matching timer is running",
        })
    }
}

impl core::error::Error for TimerError {}

/// Sends a timer command and waits for the service to apply it.
pub trait TimerControl {
    /// Returns the outcome of starting or cancelling the requested timer.
    ///
    /// # Errors
    ///
    /// Returns [`TimerError::Full`] if all slots are occupied, or
    /// [`TimerError::NotFound`] if no running timer matches a cancellation.
    fn execute(&mut self, command: TimerCommand) -> impl Future<Output = Result<(), TimerError>>;
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString as _;

    use super::TimerError;

    #[test]
    fn should_describe_timer_errors() {
        for (error, message) in [
            (TimerError::Full, "no timer slot is available"),
            (TimerError::NotFound, "no matching timer is running"),
        ] {
            let error: &dyn core::error::Error = &error;
            assert_eq!(error.to_string(), message);
        }
    }
}
