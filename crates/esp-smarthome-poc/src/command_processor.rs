//! The `CommandProcessor` task.
//!
//! It interprets each command with esp-agent and the potion-base-2M model that
//! the firmware loads from its flash partition, and switches the red lamp on the
//! red LED.

use esp_agent::{Embedder, Knowledge, Model};
use esp_smarthome::command_processor::{Action, CommandProcessor};
use esp_smarthome::lamps::{LAMPS, Lamps};
use esp_smarthome::services::process_request;
use esp_smarthome_hw::esp32s3::Led;
use log::info;

use self::red_lamp::RedLamp;
use crate::channels::{REPLIES, REQUESTS};

mod red_lamp;

/// Answers each request with the reply to speak, if any.
#[embassy_executor::task]
pub async fn run(model: Model, red: Led) {
    let knowledge = Knowledge::<Action>::new(Embedder::new(model));
    let mut processor =
        CommandProcessor::new(model, &knowledge, &LAMPS, Lamps::new(RedLamp::new(red)))
            .expect("the store uses the same model");
    loop {
        process_request(&REQUESTS, &REPLIES, |request| {
            info!("request: {request:?}");
            processor.handle(request)
        })
        .await;
    }
}
