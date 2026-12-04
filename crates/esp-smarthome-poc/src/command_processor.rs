//! The `CommandProcessor` task.
//!
//! Every transcript goes to esp-agent with the potion-base-2M model. A timer request
//! goes on to the timer service, and the task speaks its acknowledged outcome.

use alloc::boxed::Box;

use esp_agent::{Embedder, Knowledge, Model};
use esp_smarthome::command_processor::{CommandProcessor, VoiceCommand};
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
    let knowledge = Knowledge::<VoiceCommand>::new(Embedder::new(model));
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
            Box::pin(processor.handle(request)).await
        })
        .await;
    }
}
