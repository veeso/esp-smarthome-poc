//! Owns the timer slots and acknowledges commands independently of speaker availability.

use alloc::vec::Vec;
use core::fmt;
use core::future::{pending, poll_fn};

use embassy_futures::select::{Either3, select, select3};
use embassy_sync::blocking_mutex::raw::RawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;

use super::{MAX_TIMERS, TimerCommand, TimerControl, TimerDuration, TimerError};
use crate::protocol::{ANNOUNCEMENT_CAPACITY, Announcement};

/// The command processor's connection to its independent timer service.
///
/// A single processor sends one command at a time and waits for its outcome.
pub struct TimerClient<'a, M: RawMutex> {
    commands: &'a Channel<M, TimerCommand, 1>,
    outcomes: &'a Channel<M, Result<(), TimerError>, 1>,
}

impl<'a, M: RawMutex> TimerClient<'a, M> {
    /// Connects the processor to the channels served by [`run_service`].
    #[must_use]
    pub const fn new(
        commands: &'a Channel<M, TimerCommand, 1>,
        outcomes: &'a Channel<M, Result<(), TimerError>, 1>,
    ) -> Self {
        Self { commands, outcomes }
    }
}

impl<M: RawMutex> TimerControl for TimerClient<'_, M> {
    async fn execute(&mut self, command: TimerCommand) -> Result<(), TimerError> {
        self.commands.send(command).await;
        self.outcomes.receive().await
    }
}

impl<M: RawMutex> fmt::Debug for TimerClient<'_, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimerClient").finish_non_exhaustive()
    }
}

/// Cancellation and completion signals for each independently sleeping timer task.
pub struct TimerWorkers<M: RawMutex> {
    cancel: [Signal<M, ()>; MAX_TIMERS],
    finished: [Signal<M, ()>; MAX_TIMERS],
    changed: Signal<M, ()>,
}

impl<M: RawMutex> TimerWorkers<M> {
    /// Creates the signals for an empty timer service.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cancel: [const { Signal::new() }; MAX_TIMERS],
            finished: [const { Signal::new() }; MAX_TIMERS],
            changed: Signal::new(),
        }
    }

    /// Waits in the task spawned for `slot` until cancellation or the deadline.
    ///
    /// # Panics
    ///
    /// Panics if `slot` is outside the range supplied by [`run_service`].
    pub async fn wait(&self, slot: usize, deadline: impl Future<Output = ()>) {
        select(self.cancel[slot].wait(), deadline).await;
        self.finished[slot].signal(());
        self.changed.signal(());
    }
}

impl<M: RawMutex> Default for TimerWorkers<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M: RawMutex> fmt::Debug for TimerWorkers<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimerWorkers").finish_non_exhaustive()
    }
}

struct Timer {
    slot: usize,
    duration: TimerDuration,
    deadline: u64,
}

/// Receives commands from one processor, spawning a task for each accepted start.
///
/// `spawn` starts a task running [`TimerWorkers::wait`] with the supplied slot
/// and absolute deadline in milliseconds. An elapsed timer retains its slot
/// until its announcement is queued. Commands remain available while the queue
/// is full. A cancellation waits for its task to exit before releasing its slot.
pub async fn run_service<M: RawMutex>(
    workers: &TimerWorkers<M>,
    commands: &Channel<M, TimerCommand, 1>,
    outcomes: &Channel<M, Result<(), TimerError>, 1>,
    announcements: &Channel<M, Announcement, ANNOUNCEMENT_CAPACITY>,
    now_ms: impl Fn() -> u64,
    mut spawn: impl FnMut(usize, u64),
) {
    let mut timers = Vec::<Timer>::with_capacity(MAX_TIMERS);
    loop {
        let announce = async {
            let Some((index, timer)) = timers
                .iter()
                .enumerate()
                .filter(|(_, timer)| workers.finished[timer.slot].signaled())
                .min_by_key(|(_, timer)| timer.deadline)
            else {
                return pending().await;
            };
            poll_fn(|cx| announcements.poll_ready_to_send(cx)).await;
            announcements
                .send(timer.duration.elapsed_announcement())
                .await;
            index
        };
        let command = match select3(workers.changed.wait(), announce, commands.receive()).await {
            Either3::First(()) => continue,
            Either3::Second(index) => {
                let timer = timers.remove(index);
                workers.finished[timer.slot].reset();
                continue;
            }
            Either3::Third(command) => command,
        };
        let result = match command {
            TimerCommand::Start(duration) => {
                if let Some(slot) =
                    (0..MAX_TIMERS).find(|slot| timers.iter().all(|timer| timer.slot != *slot))
                {
                    let deadline = now_ms().saturating_add(duration.as_millis());
                    timers.push(Timer {
                        slot,
                        duration,
                        deadline,
                    });
                    spawn(slot, deadline);
                    Ok(())
                } else {
                    Err(TimerError::Full)
                }
            }
            TimerCommand::Cancel(duration) => {
                let now = now_ms();
                let target = timers.iter().position(|timer| {
                    timer.duration.as_millis() == duration.as_millis()
                        && timer.deadline > now
                        && !workers.finished[timer.slot].signaled()
                });
                if let Some(index) = target {
                    let timer = timers.remove(index);
                    workers.cancel[timer.slot].signal(());
                    workers.finished[timer.slot].wait().await;
                    workers.cancel[timer.slot].reset();
                    Ok(())
                } else {
                    Err(TimerError::NotFound)
                }
            }
        };
        outcomes.send(result).await;
    }
}
