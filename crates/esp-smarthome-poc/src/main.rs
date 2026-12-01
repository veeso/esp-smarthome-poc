//! ESP32-S3 firmware of the smart home proof of concept.
//!
//! Three Embassy tasks run the controller services, and talk only through
//! channels of capacity one. `VoiceInput` uses the microphone, Oído and the
//! green LED, `SpeechOutput` speaks with PicoTTS through the amplifier, and
//! `CommandProcessor` is still a stand-in.
//!
//! Flash it with `just run <board>`.
//!
//! The firmware links the `oido` crate, so the flashed binary as distributed is
//! licensed under the GNU GPL version 3. It also links PicoTTS and its US
//! English voice, which are licensed under the Apache License 2.0.

#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]
#![deny(clippy::large_stack_frames)]

extern crate alloc;

mod channels;
mod command_processor;
use esp_smarthome_speech::heap;
mod speech_output;
mod voice_input;

use embassy_executor::Spawner;
use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::timer::timg::TimerGroup;
use esp_smarthome_hw::esp32s3::{Led, audio};
use log::info;

// The default app descriptor required by the ESP-IDF bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);
    let psram_bytes = heap::init(peripherals.PSRAM);
    info!("PSRAM: {psram_bytes} bytes");
    let timers = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timers.timer0, peripherals.FROM_CPU_INTR0);

    info!("{greeting}", greeting = esp_smarthome::greeting());

    // The green LED, active high.
    let led = Led::new(peripherals.GPIO11);
    // The microphone and the amplifier share the I2S bus. The amplifier
    // starts shut down, with GPIO12 low.
    let (mic, speaker) = audio(
        peripherals.I2S0,
        peripherals.DMA_CH0,
        peripherals.GPIO4,
        peripherals.GPIO5,
        peripherals.GPIO6,
        peripherals.GPIO7,
        peripherals.GPIO12,
    )
    .expect("the I2S configuration should be valid");
    let service =
        voice_input::Service::new(mic, led, peripherals.CPU_CTRL, peripherals.FROM_CPU_INTR1);
    // Loaded after Oído, which first reserves its internal RAM.
    let speech = speech_output::Service::new(speaker);

    spawner.spawn(voice_input::run(service).expect("the task should be spawned once"));
    spawner.spawn(command_processor::run().expect("the task should be spawned once"));
    spawner.spawn(speech_output::run(speech).expect("the task should be spawned once"));
    core::future::pending().await
}
