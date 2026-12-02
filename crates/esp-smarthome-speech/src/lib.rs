//! Speech capture settings, Oído decoding and memory setup shared by the ESP32-S3 firmwares.

#![no_std]
#![deny(clippy::large_stack_frames)]
#![expect(
    clippy::multiple_crate_versions,
    reason = "the ESP crates depend on several versions of shared crates"
)]

extern crate alloc;

#[cfg(target_os = "none")]
pub mod capture;
#[cfg(target_os = "none")]
pub mod heap;
#[cfg(target_os = "none")]
pub mod microphone;
pub mod models;
#[cfg(target_os = "none")]
pub mod second_core;
#[cfg(target_os = "none")]
pub mod speech_to_text;
