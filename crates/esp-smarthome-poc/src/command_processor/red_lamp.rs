//! The red LED, which is the red lamp.

use esp_smarthome::command_processor::SwitchError;
use esp_smarthome::lamps::Power;
use esp_smarthome_hw::Switch as _;
use esp_smarthome_hw::esp32s3::Led;
use log::info;

/// The red lamp.
#[derive(Debug)]
pub struct RedLamp {
    led: Led,
}

impl RedLamp {
    /// Drives the red lamp on `led`, which is off.
    pub const fn new(led: Led) -> Self {
        Self { led }
    }
}

impl Power for RedLamp {
    fn set_power(&mut self, on: bool) -> Result<(), SwitchError> {
        let state = if on {
            let Ok(()) = self.led.turn_on();
            "on"
        } else {
            let Ok(()) = self.led.turn_off();
            "off"
        };
        info!("red LED {state}");
        Ok(())
    }
}
