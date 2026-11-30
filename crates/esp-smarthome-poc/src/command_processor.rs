//! The `CommandProcessor` task.

use esp_smarthome::services::process_request;
use esp_smarthome::stand_in::CommandProcessor;
use log::info;

use crate::channels::{REPLIES, REQUESTS};

/// Answers each request with the reply to speak, if any.
#[embassy_executor::task]
pub async fn run() {
    let mut processor = CommandProcessor::new();
    loop {
        process_request(&REQUESTS, &REPLIES, |request| {
            info!("request: {request:?}");
            processor.handle(request)
        })
        .await;
    }
}
