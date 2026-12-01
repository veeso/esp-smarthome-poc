//! The green LED that shows that the controller listens or answers.

use esp_smarthome_hw::Switch as _;
use esp_smarthome_hw::esp32s3::Led;
use log::info;

/// The green indicator.
#[derive(Debug)]
pub struct Indicator {
    led: Led,
}

impl Indicator {
    /// Shows the state on `led`.
    pub const fn new(led: Led) -> Self {
        Self { led }
    }

    /// Turns the indicator on or off, and logs each change.
    pub fn set(&mut self, on: bool) {
        if on == self.led.is_on() {
            return;
        }
        let state = if on {
            let Ok(()) = self.led.turn_on();
            "on"
        } else {
            let Ok(()) = self.led.turn_off();
            "off"
        };
        info!("green LED {state}");
    }
}
