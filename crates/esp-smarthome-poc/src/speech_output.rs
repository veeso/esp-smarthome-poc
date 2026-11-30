//! The `SpeechOutput` task, which logs replies instead of speaking them.

use embassy_time::Timer;
use esp_smarthome::services::play_reply;
use log::info;

use crate::channels::{FINISHED, REPLIES};

/// Simulated playback time of a reply.
const PLAYBACK_MS: u64 = 1_500;

/// Pretends to speak each reply, and reports when it is done.
#[embassy_executor::task]
pub async fn run() {
    loop {
        play_reply(&REPLIES, &FINISHED, async |text| {
            info!("speaking {text:?}");
            Timer::after_millis(PLAYBACK_MS).await;
            Ok(())
        })
        .await;
    }
}
