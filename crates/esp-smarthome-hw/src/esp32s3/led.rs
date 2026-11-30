//! An LED on a GPIO pin.

use core::convert::Infallible;

use esp_hal::gpio::{Level, Output, OutputConfig, OutputPin};

use crate::Switch;

/// An LED that is on while its pin is high.
#[derive(Debug)]
pub struct Led {
    pin: Output<'static>,
}

impl Led {
    /// Drives the LED on `pin`, which starts low, so the LED is off.
    pub fn new(pin: impl OutputPin + 'static) -> Self {
        Self {
            pin: Output::new(pin, Level::Low, OutputConfig::default()),
        }
    }
}

impl Switch for Led {
    type Error = Infallible;

    fn turn_on(&mut self) -> Result<(), Self::Error> {
        self.pin.set_high();
        Ok(())
    }

    fn turn_off(&mut self) -> Result<(), Self::Error> {
        self.pin.set_low();
        Ok(())
    }

    fn is_on(&self) -> bool {
        self.pin.is_set_high()
    }
}
