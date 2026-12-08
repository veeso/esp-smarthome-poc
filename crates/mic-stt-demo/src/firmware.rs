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

use alloc::boxed::Box;
use alloc::vec;

use embassy_executor::Spawner;
use embassy_time::{Duration, Instant, Timer};
use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::gpio::{Level, Output, OutputConfig};
use esp_hal::timer::timg::TimerGroup;
use esp_smarthome::voice_input::command_capture::COMMAND_WAIT_MS;
use esp_smarthome::voice_input::wake_phrase::WAKE_PHRASE;
use esp_smarthome_hw::esp32s3::{Mic, console, microphone};
use esp_smarthome_hw::{MicError, Microphone as _};
use esp_smarthome_speech::capture::{COMMAND_CAPACITY, WAKE_CAPACITY};
use esp_smarthome_speech::heap;
use esp_smarthome_speech::microphone::Microphone;
use esp_smarthome_speech::second_core::SecondCore;
use esp_smarthome_speech::speech_to_text::SpeechToText;
use log::{info, warn};
use oido::BLOCK_SAMPLES;

use crate::oido_models;
use crate::state::{Effect, Event, Machine, State};

/// Blocks of the boot check of the microphone (1 s).
const CHECK_BLOCKS: usize = 50;

/// Pause before the capture is retried after a failed start.
const RETRY_DELAY_MS: u64 = 500;

// The default app descriptor required by the ESP-IDF bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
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
    let timers = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timers.timer0);
    let second_core: &'static SecondCore =
        Box::leak(Box::new(SecondCore::start(peripherals.CPU_CTRL)));

    // The green LED, active high.
    let led = Output::new(peripherals.GPIO11, Level::Low, OutputConfig::default());
    // GPIO12 stays low to keep the amplifier shut down.
    let mut mic = microphone(
        peripherals.I2S0,
        peripherals.DMA_CH0,
        peripherals.GPIO4,
        peripherals.GPIO5,
        peripherals.GPIO6,
        peripherals.GPIO12,
    )
    .expect("the I2S configuration should be valid");

    let mut clip = vec![0; CHECK_BLOCKS * BLOCK_SAMPLES];
    match record(&mut mic, &mut clip).await {
        Ok(()) => {
            let peak = clip.iter().map(|sample| sample.unsigned_abs()).max();
            info!("mic peak over 1 s: {peak}", peak = peak.unwrap_or(0));
        }
        Err(error) => {
            warn!("microphone check failed: {error:?}");
            mic.stop();
        }
    }

    let mut stt = SpeechToText::load(
        second_core,
        &oido_models::ACOUSTIC_MODEL.0,
        &oido_models::LANGUAGE_MODEL.0,
    )
    .unwrap_or_else(|error| panic!("speech engine failed to load: {error}"));
    let text = stt.transcribe(&clip);
    info!("self-test transcript: {text:?}");
    drop(clip);

    info!("mic-stt-demo ready");
    let machine = Machine::new(now_ms());
    let demo = Demo {
        state: machine.state(),
        machine,
        mic: Microphone::new(mic),
        led,
        stt,
    };
    demo.run().await
}

/// The state machine and the hardware that it drives.
struct Demo {
    machine: Machine,
    /// The state whose entry actions ran last.
    state: State,
    mic: Microphone,
    led: Output<'static>,
    stt: SpeechToText,
}

impl Demo {
    /// Feeds the machine with what the microphone hears and with the time.
    async fn run(mut self) -> ! {
        let state = self.machine.state();
        self.perform(Some(Effect::Enter(state))).await;

        loop {
            let event = match self.mic.next_speech().await {
                Ok(speech) => speech.map(Event::Speech),
                Err(error) => {
                    warn!("capture failed: {error}");
                    Some(Event::CaptureFailed)
                }
            };
            if let Some(event) = event {
                self.feed(event).await;
            }
            self.feed(Event::Tick).await;
        }
    }

    async fn feed(&mut self, event: Event<'_>) {
        let effect = self.machine.on_event(event, now_ms());
        self.perform(effect).await;
    }

    /// Carries out `effect` and every effect that follows from it.
    async fn perform(&mut self, mut effect: Option<Effect>) {
        while let Some(next) = effect {
            effect = match next {
                Effect::Enter(state) => self.enter(state).await,
                Effect::Transcribe => {
                    let text = self.transcribe_utterance();
                    info!("wake transcript: {text:?}");
                    self.machine.on_event(Event::Transcript(&text), now_ms())
                }
            };
        }
    }

    /// Sets the LED and runs the entry action of `state`.
    async fn enter(&mut self, state: State) -> Option<Effect> {
        // The LED of `AwaitCommand` lights only once the microphone records.
        if state != State::AwaitCommand {
            self.led.set_level(state.indicator_on().into());
        }
        info!("state: {state:?}");
        let previous = core::mem::replace(&mut self.state, state);
        match state {
            // After a dropped burst the wake capture and the segmenter go on:
            // a restart would leave the microphone deaf while it starts up.
            State::AwaitWake if previous == State::ConfirmWake && self.mic.is_running() => None,
            State::AwaitWake => {
                let failure = self.start_capture(WAKE_CAPACITY).await;
                if failure.is_none() {
                    info!("listening for {WAKE_PHRASE:?}");
                }
                failure
            }
            // The capture goes on with the wake clip.
            State::ConfirmWake => None,
            State::AwaitCommand => {
                let failure = self.start_capture(COMMAND_CAPACITY).await;
                if failure.is_some() {
                    return failure;
                }
                // The wait starts, and is said, once the microphone listens,
                // so that no word is lost.
                self.led.set_level(state.indicator_on().into());
                info!(
                    "listening for a command ({seconds} s)",
                    seconds = COMMAND_WAIT_MS / 1_000
                );
                self.machine.on_event(Event::CaptureStarted, now_ms())
            }
            State::HandleCommand => {
                let text = self.transcribe_utterance();
                if text.trim().is_empty() {
                    info!("command: no words recognized");
                } else {
                    info!("command: {text}");
                }
                self.machine.on_event(Event::Transcript(&text), now_ms())
            }
        }
    }

    /// Stops the capture and transcribes what it recorded.
    fn transcribe_utterance(&mut self) -> alloc::string::String {
        self.mic.stop();
        self.stt.transcribe(self.mic.utterance())
    }

    /// Starts a fresh capture; a failure is reported to the machine.
    async fn start_capture(&mut self, capacity: usize) -> Option<Effect> {
        match self.mic.start(capacity).await {
            Ok(()) => return None,
            Err(error) => warn!("capture did not start: {error}"),
        }
        Timer::after(Duration::from_millis(RETRY_DELAY_MS)).await;
        self.machine.on_event(Event::CaptureFailed, now_ms())
    }
}

/// Milliseconds since boot.
fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// Fills `clip`, a whole number of blocks long, with microphone audio.
async fn record(mic: &mut Mic, clip: &mut [i16]) -> Result<(), MicError> {
    mic.start().await?;
    let (blocks, _) = clip.as_chunks_mut::<BLOCK_SAMPLES>();
    for block in blocks {
        mic.read_block(block).await?;
    }
    mic.stop();
    Ok(())
}
