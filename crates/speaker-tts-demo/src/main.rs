//! ESP32-S3 demo that speaks built-in phrases through an I²S speaker.
//!
//! The phrases play one after another, forever. The states of each phrase:
//!
//! - `Synthesize`: PicoTTS turns the phrase into 16 kHz speech.
//! - `Play`: the speech plays through the I²S amplifier, which is shut down in
//!   the other states.
//! - `Pause`: the speaker rests for 3 s before the next phrase.
//!
//! Flash it with `just run_speaker_demo <board>`.
//!
//! The firmware links PicoTTS and its US English voice, which are licensed
//! under the Apache License 2.0.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![expect(
    clippy::multiple_crate_versions,
    reason = "the ESP crates depend on several versions of shared crates"
)]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]
#![deny(clippy::large_stack_frames)]

#[cfg(target_os = "none")]
extern crate alloc;

#[cfg(target_os = "none")]
mod firmware;
#[cfg_attr(
    all(not(target_os = "none"), not(test)),
    expect(
        dead_code,
        reason = "runs on the chip; the computer build only tests it"
    )
)]
mod phrases;

#[cfg(not(target_os = "none"))]
fn main() {
    eprintln!("speaker-tts-demo runs on the ESP32-S3; flash it with just run_speaker_demo <board>");
}
