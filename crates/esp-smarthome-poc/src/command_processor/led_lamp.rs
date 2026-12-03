//! A lamp on an LED of the board.

use esp_smarthome::command_processor::SwitchError;
use esp_smarthome::lamps::Power;
use esp_smarthome_hw::Switch as _;
use esp_smarthome_hw::esp32s3::Led;
use log::info;

/// A lamp driven as an LED.
#[derive(Debug)]
pub struct LedLamp {
    color: &'static str,
    led: Led,
}

impl LedLamp {
    /// Drives a lamp on `led`, which is off. The log names it by `color`.
    pub const fn new(color: &'static str, led: Led) -> Self {
        Self { color, led }
    }
}

impl Power for LedLamp {
    fn set_power(&mut self, on: bool) -> Result<(), SwitchError> {
        let state = if on {
            let Ok(()) = self.led.turn_on();
            "on"
        } else {
            let Ok(()) = self.led.turn_off();
            "off"
        };
        info!("{color} LED {state}", color = self.color);
        Ok(())
    }
}
