//! The `CommandProcessor` task.
//!
//! It sends timer requests to the timer service and speaks its acknowledged outcome.
//! Other transcripts go to esp-agent with the potion-base-2M model for lamp control.

use esp_agent::{Embedder, Knowledge, Model};
use esp_smarthome::command_processor::{Action, CommandProcessor};
use esp_smarthome::lamps::{LAMPS, Lamps};
use esp_smarthome::services::process_request;
use esp_smarthome::timers::TimerClient;
use esp_smarthome_hw::esp32s3::Led;
use log::info;

use self::led_lamp::LedLamp;
use crate::channels::{REPLIES, REQUESTS, TIMER_COMMANDS, TIMER_OUTCOMES};

mod led_lamp;

/// Answers each request with the reply to speak, if any.
#[embassy_executor::task]
pub async fn run(model: Model, red: Led, blue: Led) {
    let knowledge = Knowledge::<Action>::new(Embedder::new(model));
    let mut processor = CommandProcessor::new(
        model,
        &knowledge,
        &LAMPS,
        Lamps::new(LedLamp::new("red", red), LedLamp::new("blue", blue)),
        TimerClient::new(&TIMER_COMMANDS, &TIMER_OUTCOMES),
    )
    .expect("the store uses the same model");
    loop {
        process_request(&REQUESTS, &REPLIES, async |request| {
            info!("request: {request:?}");
            processor.handle(request).await
        })
        .await;
    }
}
