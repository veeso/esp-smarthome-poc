//! ESP32-S3 firmware of the smart home proof of concept.
//!
//! `VoiceInput` uses the microphone, Oído and the green LED. `SpeechOutput`
//! speaks with PicoTTS through the amplifier. `CommandProcessor` sends every
//! transcript to esp-agent with usem-500k-en, to control the lamps and to read
//! timer commands for the timer service. The timer service starts one task per
//! timer and sends each expiration to `VoiceInput`, which requests playback
//! while it waits for the wake phrase. The command model is embedded in the
//! firmware image. After initializing PSRAM, boot maps the `oido_am` and
//! `oido_lm` partitions for `VoiceInput`.
//!
//! Flash the models and the firmware with `just run <board>`.
//!
//! The firmware links the `oido` crate, so the flashed binary as distributed is
//! licensed under the GNU GPL version 3. It also links PicoTTS and its US
//! English voice, which are licensed under the Apache License 2.0.

#![no_std]
#![no_main]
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

extern crate alloc;

mod agent_model;
mod channels;
mod command_processor;
mod partition;
mod speech_models;
mod speech_output;
mod timer_service;
mod voice_input;

use embassy_executor::Spawner;
use esp_backtrace as _;
use esp_bootloader_esp_idf::partitions::FlashStorage;
use esp_hal::clock::CpuClock;
use esp_hal::flash::{Config as FlashConfig, Flash};
use esp_hal::peripherals::FLASH;
use esp_hal::timer::timg::TimerGroup;
use esp_smarthome_hw::esp32s3::{Led, audio, console};
use esp_smarthome_speech::heap;
use log::info;

use crate::speech_models::SpeechModels;

// The default app descriptor required by the ESP-IDF bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);
    console::init(
        peripherals.USB_DEVICE,
        peripherals.GPIO20,
        peripherals.GPIO19,
        peripherals.UART0,
        peripherals.GPIO43,
    );
    let psram_bytes = heap::init(peripherals.PSRAM);
    info!("PSRAM: {psram_bytes} bytes");
    let speech_models = map_speech_models(peripherals.FLASH);
    let timers = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timers.timer0);

    info!("{greeting}", greeting = esp_smarthome::greeting());

    // The green LED, active high.
    let led = Led::new(peripherals.GPIO11);
    // The red lamp LED, active high. It starts off.
    let red = Led::new(peripherals.GPIO8);
    // The blue lamp LED, active high. It starts off.
    let blue = Led::new(peripherals.GPIO13);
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
    let service = voice_input::Service::new(mic, led, peripherals.CPU_CTRL, speech_models);
    // Loaded after Oído, which first reserves its internal RAM.
    let speech = speech_output::Service::new(speaker);
    info!(
        "heap after setup: {free} bytes free",
        free = esp_alloc::HEAP.free()
    );

    spawner.spawn(voice_input::run(service).expect("the task should be spawned once"));
    spawner.spawn(
        command_processor::run(agent_model::EMBEDDER, red, blue)
            .expect("the task should be spawned once"),
    );
    spawner.spawn(speech_output::run(speech).expect("the task should be spawned once"));
    spawner.spawn(timer_service::run(spawner).expect("the task should be spawned once"));
    core::future::pending().await
}

/// Maps the Oído models, and panics when it cannot.
///
/// It is a function of its own so that the panic messages stay out of the stack frame
/// of `main`.
#[inline(never)]
fn map_speech_models(flash: FLASH<'static>) -> SpeechModels {
    let mut flash: FlashStorage<'static> =
        Flash::new(flash, FlashConfig::default()).expect("the bootloader identified the flash");
    info!(
        "flash: {capacity} bytes detected",
        capacity = flash.capacity()
    );
    // Mapped after `heap::init`, so the pages follow the PSRAM mapping.
    speech_models::map(partition::read(&mut flash))
}
