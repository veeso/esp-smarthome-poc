//! Starts an Embassy task for each voice timer and queues announcements for idle playback.

use embassy_executor::Spawner;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_time::{Instant, Timer};
use esp_smarthome::timers::{MAX_TIMERS, TimerWorkers, run_service};

use crate::channels::{ANNOUNCEMENTS, TIMER_COMMANDS, TIMER_OUTCOMES};

static WORKERS: TimerWorkers<CriticalSectionRawMutex> = TimerWorkers::new();

/// Acknowledges timer commands and forwards elapsed timers to voice input.
#[embassy_executor::task]
pub async fn run(spawner: Spawner) {
    run_service(
        &WORKERS,
        &TIMER_COMMANDS,
        &TIMER_OUTCOMES,
        &ANNOUNCEMENTS,
        || Instant::now().as_millis(),
        |slot, deadline| {
            spawner.spawn(wait(slot, deadline).expect("each occupied slot has one worker"));
        },
    )
    .await;
}

#[embassy_executor::task(pool_size = MAX_TIMERS)]
async fn wait(slot: usize, deadline: u64) {
    WORKERS
        .wait(slot, Timer::at(Instant::from_millis(deadline)))
        .await;
}
