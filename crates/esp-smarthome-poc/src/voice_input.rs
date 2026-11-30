//! The `VoiceInput` task, which hears a script instead of a microphone.

use embassy_time::Timer;
use esp_smarthome::recognition::RECOGNITION;
use esp_smarthome::services::input_step;
use esp_smarthome::voice_input::{State, VoiceInput};
use log::info;

use crate::channels::{FINISHED, REQUESTS};

/// Plays the recognition script, and sends what it hears as requests.
#[embassy_executor::task]
pub async fn run() {
    let mut input = VoiceInput::new();
    let mut script = RECOGNITION.iter().copied();
    loop {
        let was_on = input.state().indicator_on();
        let recognize = async || Some(script.next()?.hear(Timer::after_millis).await);
        if !input_step(&mut input, &REQUESTS, &FINISHED, recognize).await {
            break;
        }
        log_state(input.state(), was_on);
    }
    info!("script finished");
}

fn log_state(state: State, was_on: bool) {
    if state.indicator_on() != was_on {
        let led = if state.indicator_on() { "on" } else { "off" };
        info!("green LED {led}");
    }
    info!("listening for {listen:?}", listen = state.listen());
}
