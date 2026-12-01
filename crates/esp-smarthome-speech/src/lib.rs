//! Speech capture settings, Oído decoding and memory setup shared by the ESP32-S3 firmwares.

#![no_std]
#![cfg(target_os = "none")]
#![deny(clippy::large_stack_frames)]
#![expect(
    clippy::multiple_crate_versions,
    reason = "the ESP crates depend on several versions of shared crates"
)]

extern crate alloc;

pub mod capture;
pub mod heap;
pub mod microphone;
pub mod second_core;
pub mod speech_to_text;
