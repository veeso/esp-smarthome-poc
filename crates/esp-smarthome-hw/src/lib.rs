//! Drivers of the microphone, the speaker amplifier, and the LEDs of the
//! ESP32 smart home controller.
//!
//! Each kind of device has one interface, split by capability: [`Switch`] is
//! for devices that turn on and off, such as the LEDs and the speaker
//! amplifier, [`Microphone`] captures audio, and [`Speaker`] plays it. The
//! microphone cannot be turned on and off, because its serial data line only
//! carries audio.
//!
//! The microphone and the speaker amplifier share one I²S peripheral and its
//! BCLK and WS clock pins. The board layer owns that bus and never captures and
//! plays at once. It routes the shared clock pins to the receiver while the
//! microphone captures, and keeps the amplifier in hardware shutdown for that
//! time.
//!
//! The traits, errors, microphone frame conversion in [`pcm`], and optional
//! test doubles build on any target. The ESP32-S3 drivers are in the `esp32s3`
//! module, which exists only on `xtensa-esp32s3-none-elf`.
//!
//! ## Feature flags
//!
//! | name   | description                                                 | default |
//! |--------|-------------------------------------------------------------|---------|
//! | `mock` | Exposes device test doubles outside this crate's own tests. |         |

#![cfg_attr(
    feature = "mock",
    doc = r"
## Test a device without hardware

```rust
use esp_smarthome_hw::mock::{MockLed, mock_audio};
use esp_smarthome_hw::{Microphone, Switch};

let mut led = MockLed::new();
let (mic, speaker) = mock_audio(Vec::new());
led.turn_on().unwrap();
assert!(led.is_on());
assert!(!mic.is_running());
assert!(!speaker.is_on());
```"
)]
#![cfg_attr(not(test), no_std)]
#![expect(
    clippy::multiple_crate_versions,
    reason = "the ESP crates depend on several versions of shared crates"
)]

#[cfg(any(test, feature = "mock"))]
extern crate alloc;

#[cfg(any(test, esp32s3))]
mod audio_control;
#[cfg(any(test, esp32s3))]
mod audio_dma;
mod device;
#[cfg(esp32s3)]
pub mod esp32s3;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod pcm;

#[doc(inline)]
pub use device::{MicError, Microphone, Speaker, SpeakerError, Switch};

/// Sample rate of the microphone and the speaker, in hertz.
pub const SAMPLE_RATE_HZ: u32 = 16_000;

/// Samples of one 20 ms block at [`SAMPLE_RATE_HZ`].
pub const BLOCK_SAMPLES: usize = 320;
