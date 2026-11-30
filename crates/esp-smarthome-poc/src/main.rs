//! ESP32-S3 firmware of the smart home proof of concept.
//!
//! Three Embassy tasks run the controller services, and talk only through
//! channels of capacity one. The services are scripted stand-ins, so the log
//! shows three conversations, each started by a fresh wake.

#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]
#![deny(clippy::large_stack_frames)]

mod channels;
mod command_processor;
mod speech_output;
mod voice_input;

use embassy_executor::Spawner;
use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::timer::timg::TimerGroup;
use log::info;

/// Bytes of the second-stage bootloader RAM that are handed to the heap.
const HEAP_SIZE: usize = 73_744;

// The default app descriptor required by the ESP-IDF bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: HEAP_SIZE);
    let timers = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timers.timer0, peripherals.FROM_CPU_INTR0);

    info!("{greeting}", greeting = esp_smarthome::greeting());

    spawner.spawn(voice_input::run().expect("the task should be spawned once"));
    spawner.spawn(command_processor::run().expect("the task should be spawned once"));
    spawner.spawn(speech_output::run().expect("the task should be spawned once"));
    core::future::pending().await
}
