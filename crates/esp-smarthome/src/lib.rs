//! Hardware-independent logic of the ESP32 smart home proof of concept.
//!
//! The crate is `no_std` and depends on no HAL, so the same code runs in the
//! ESP32-S3 firmware and in tests on a regular computer. Chip setup, linker
//! scripts, and the heap belong to the firmware crate.
//!
//! Three services hold one conversation per wake phrase, and talk only through
//! the messages of [`protocol`]. `VoiceInput` listens and keeps the state of
//! [`voice_input`], `CommandProcessor` acts on commands and `SpeechOutput`
//! speaks the replies with [`speech_output`]. `CommandProcessor` understands lamp
//! and timer commands through [`command_processor`], and [`lamps`] holds the
//! catalog of the red and blue lamps and the switch that drives them. The
//! messages flow `VoiceInput → CommandProcessor → SpeechOutput → VoiceInput`.
//!
//! A fourth service, the timer service, runs beside them. [`timers`] holds the
//! spoken durations, the timer commands and the service that starts a task per timer at
//! the request of `CommandProcessor`. It announces each timer that runs out,
//! and `VoiceInput` forwards the announcement to `SpeechOutput` while it waits
//! for the wake phrase, so announcements flow
//! `TimerService → VoiceInput → SpeechOutput → VoiceInput`.

#![no_std]
#![expect(
    clippy::multiple_crate_versions,
    reason = "esp-agent-pack depends on two versions of syn through half and its macros"
)]

extern crate alloc;

pub mod command_processor;
pub mod flash_map;
pub mod lamps;
pub mod model_image;
pub mod model_partitions;
pub mod protocol;
pub mod services;
pub mod speech_output;
pub mod stand_in;
pub mod timers;
pub mod voice_input;

/// Returns the greeting the firmware logs at startup.
///
/// # Examples
///
/// ```
/// assert_eq!(esp_smarthome::greeting(), "Hello from esp-smarthome-poc!");
/// ```
#[must_use]
pub const fn greeting() -> &'static str {
    "Hello from esp-smarthome-poc!"
}

#[cfg(test)]
mod tests {
    #[test]
    fn greeting_identifies_project() {
        assert_eq!(super::greeting(), "Hello from esp-smarthome-poc!");
    }
}
