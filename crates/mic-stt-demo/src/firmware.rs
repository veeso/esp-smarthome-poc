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

mod cores;
mod heap;
mod stt;

use alloc::boxed::Box;
use alloc::vec;

use embassy_executor::Spawner;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::gpio::{Level, Output, OutputConfig};
use esp_hal::timer::timg::TimerGroup;
use esp_smarthome_hw::esp32s3::{Mic, microphone};
use esp_smarthome_hw::{MicError, Microphone};
use log::{info, warn};
use oido::{BLOCK_SAMPLES, PREROLL_SAMPLES, SegmentEvent, Segmenter, SegmenterConfig};

// The microphone driver and speech engine must agree on the audio format.
const _: () = assert!(esp_smarthome_hw::BLOCK_SAMPLES == BLOCK_SAMPLES);
const _: () = assert!(
    esp_smarthome_hw::SAMPLE_RATE_HZ == oido::SAMPLE_RATE_HZ,
    "the microphone driver and Oído must use the same sample rate"
);

use self::cores::SecondCore;
use self::stt::Stt;
use crate::pcm::HighPass;
use crate::state::{COMMAND_MAX_MS, COMMAND_WAIT_MS, Effect, Event, Machine, State, WAKE_MAX_MS};
use crate::wake::WAKE_PHRASE;

/// Blocks of the boot check of the microphone (1 s).
const CHECK_BLOCKS: usize = 50;

/// Samples per millisecond of 16 kHz audio.
const SAMPLES_PER_MS: usize = 16;

/// Samples of the longest wake clip, with the audio before the onset.
const WAKE_CAPACITY: usize = utterance_capacity(WAKE_MAX_MS);

/// Samples of the longest command, with the audio before the onset.
const COMMAND_CAPACITY: usize = utterance_capacity(COMMAND_MAX_MS);

/// Samples of the pre-roll and of `millis` of speech.
#[expect(
    clippy::cast_possible_truncation,
    reason = "both clip lengths are far below 2^32 milliseconds"
)]
const fn utterance_capacity(millis: u64) -> usize {
    PREROLL_SAMPLES + SAMPLES_PER_MS * millis as usize
}

/// Thresholds of the speech detector, stricter than those of the C engine.
///
/// Measured on recordings of the INMP441 in a room: its filtered noise wavers
/// by about 5 dB and has clicks of 13 dB. Speech starts 12 dB over the noise
/// floor, so that such clicks start no utterance, and goes on while 7 dB over
/// it, so that the noise does not hold the utterance open.
///
/// In a quiet room the noise sits at about -62 dBFS with clicks up to
/// -45 dBFS, while speech at arm's length peaks at -34 to -28 dBFS. The ratios
/// alone then let the noise start speech and hold it for seconds, so speech
/// must also start above -45 dBFS and stay above -50 dBFS.
const SEGMENTER_CONFIG: SegmenterConfig = SegmenterConfig {
    start_ratio: 16.0,
    stay_ratio: 5.0,
    start_energy: 3.162e-5,
    stay_energy: 1e-5,
};

/// Longest wait for a block, which arrives every 20 ms.
const READ_TIMEOUT_MS: u64 = 200;

/// Longest wait for the microphone to start, which takes about 300 ms.
const START_TIMEOUT_MS: u64 = 1_000;

/// Pause before the capture is retried after a failed start.
const RETRY_DELAY_MS: u64 = 500;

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
    let second_core: &'static SecondCore = Box::leak(Box::new(SecondCore::start(
        peripherals.CPU_CTRL,
        peripherals.FROM_CPU_INTR1,
    )));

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

    // The models keep their buffers for good, so those go to PSRAM.
    let reserve = heap::InternalReserve::take();
    let mut stt = Stt::load(second_core);
    drop(reserve);
    let text = stt.transcribe(&clip);
    info!("self-test transcript: {text:?}");
    drop(clip);

    // Large enough for a command, so it lands in PSRAM.
    let mut utterance = vec![0; COMMAND_CAPACITY];
    info!("mic-stt-demo ready");
    let machine = Machine::new(now_ms());
    let demo = Demo {
        state: machine.state(),
        machine,
        segmenter: Segmenter::with_config(&mut utterance, SEGMENTER_CONFIG),
        high_pass: HighPass::new(),
        mic,
        led,
        stt,
    };
    demo.run().await
}

/// The state machine and the hardware that it drives.
struct Demo<'b> {
    machine: Machine,
    segmenter: Segmenter<'b>,
    /// Filters the audio before the segmenter and the transcription.
    high_pass: HighPass,
    /// The state whose entry actions ran last.
    state: State,
    mic: Mic,
    led: Output<'static>,
    stt: Stt,
}

impl Demo<'_> {
    /// Feeds the machine with what the microphone hears and with the time.
    async fn run(mut self) -> ! {
        let state = self.machine.state();
        self.perform(Some(Effect::Enter(state))).await;

        let mut block: Box<[i16; BLOCK_SAMPLES]> = vec![0; BLOCK_SAMPLES]
            .into_boxed_slice()
            .try_into()
            .expect("the vector has the length of a block");
        loop {
            let read = with_timeout(
                Duration::from_millis(READ_TIMEOUT_MS),
                self.mic.read_block(&mut block),
            )
            .await;
            let event = match read {
                Ok(Ok(())) => match self.segment(&mut block) {
                    SegmentEvent::Idle => None,
                    SegmentEvent::SpeechStarted => Some(Event::SpeechStarted),
                    SegmentEvent::SpeechDropped => Some(Event::SpeechDropped),
                    SegmentEvent::UtteranceReady => Some(Event::UtteranceReady),
                },
                Ok(Err(error)) => {
                    warn!("capture failed: {error:?}");
                    self.mic.stop();
                    Some(Event::CaptureFailed)
                }
                Err(_timeout) => {
                    warn!("capture timed out");
                    self.mic.stop();
                    Some(Event::CaptureFailed)
                }
            };
            if let Some(event) = event {
                self.feed(event).await;
            }
            self.feed(Event::Tick).await;
        }
    }

    /// Filters `block` and feeds it to the segmenter.
    fn segment(&mut self, block: &mut [i16; BLOCK_SAMPLES]) -> SegmentEvent {
        self.high_pass.process(block);
        self.segmenter.feed(&block[..])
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
                self.segmenter.restart(WAKE_CAPACITY);
                let failure = self.start_capture().await;
                if failure.is_none() {
                    info!("listening for {WAKE_PHRASE:?}");
                }
                failure
            }
            // The capture goes on with the wake clip.
            State::ConfirmWake => None,
            State::AwaitCommand => {
                self.segmenter.restart(COMMAND_CAPACITY);
                let failure = self.start_capture().await;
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
        self.stt.transcribe(self.segmenter.utterance())
    }

    /// Starts a fresh capture; a failure is reported to the machine.
    async fn start_capture(&mut self) -> Option<Effect> {
        match with_timeout(Duration::from_millis(START_TIMEOUT_MS), self.mic.start()).await {
            Ok(Ok(())) => {
                self.high_pass.reset();
                return None;
            }
            Ok(Err(error)) => warn!("capture did not start: {error:?}"),
            Err(_timeout) => warn!("capture start timed out"),
        }
        self.mic.stop();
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
