//! The drivers of the ESP32-S3.
//!
//! [`Led`] drives an LED on a GPIO pin. [`audio`] sets up the I²S bus that the
//! microphone and the speaker amplifier share, and returns the [`Mic`] and the
//! [`Speaker`] that use it. Use [`microphone`] for capture without playback.
//! [`console`] sends the log to both serial ports of the board.

mod audio;
pub mod console;
mod led;

#[doc(inline)]
pub use audio::{Mic, Speaker, audio, microphone};
#[doc(inline)]
pub use led::Led;
