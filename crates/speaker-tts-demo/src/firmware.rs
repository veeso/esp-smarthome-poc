//! The demo on the chip.

// The entry point accepts no lint attributes of its own.
#![expect(
    clippy::large_stack_frames,
    reason = "the entry point sets up and owns the drivers, and the main stack holds \
    most of the internal RAM"
)]
#![expect(
    clippy::used_underscore_binding,
    reason = "the expansion of esp_rtos::main forwards the unused spawner"
)]

mod heap;
mod tts;

use embassy_executor::Spawner;
use embassy_time::Timer;
use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::timer::timg::TimerGroup;
use esp_smarthome_hw::esp32s3::{Speaker, audio};
use esp_smarthome_hw::{Speaker as _, SpeakerError, Switch};
use log::{info, warn};

use self::tts::Tts;
use crate::phrases::play_repeatedly;

// The speaker driver must play the speech at the rate PicoTTS synthesizes it.
const _: () = assert!(
    esp_smarthome_hw::SAMPLE_RATE_HZ == picotts::SAMPLE_RATE_HZ,
    "the speaker driver and PicoTTS must use the same sample rate"
);

// The default app descriptor required by the ESP-IDF bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);
    let psram_bytes = heap::init(peripherals.PSRAM);
    info!("PSRAM: {psram_bytes} bytes");
    let timers = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timers.timer0, peripherals.FROM_CPU_INTR0);

    // The microphone shares the I2S bus and stays idle, so that the amplifier
    // is free to play.
    let (_mic, mut speaker) = audio(
        peripherals.I2S0,
        peripherals.DMA_CH0,
        peripherals.GPIO4,
        peripherals.GPIO5,
        peripherals.GPIO6,
        peripherals.GPIO7,
        peripherals.GPIO12,
    )
    .expect("the I2S configuration should be valid");
    let mut tts = Tts::load();
    info!("speaker-tts-demo ready");

    play_repeatedly(
        async |phrase| {
            let pcm = tts.synthesize(phrase);
            if !pcm.is_empty()
                && let Err(error) = speak(&mut speaker, &pcm).await
            {
                warn!("playback failed: {error}");
            }
        },
        async |millis| {
            info!("pausing {seconds} s", seconds = millis / 1_000);
            Timer::after_millis(millis).await;
        },
    )
    .await
}

/// Wakes the amplifier, plays `pcm`, and shuts the amplifier down again.
///
/// The amplifier is shut down afterwards even when the playback fails.
///
/// # Errors
///
/// Fails when the amplifier cannot wake up or the playback breaks.
async fn speak(speaker: &mut Speaker, pcm: &[i16]) -> Result<(), SpeakerError> {
    speaker.turn_on()?;
    let result = speaker.play(pcm).await;
    speaker.turn_off()?;
    result
}
