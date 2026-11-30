//! The INMP441 microphone and the MAX98357A amplifier on one I²S bus.
//!
//! The two share the clock pins GPIO4 (BCLK) and GPIO5 (WS), and the firmware
//! never captures and plays at once. Each half runs as clock master, as in the
//! demos: the bus routes the two clock pins to the receiver while the
//! microphone captures and to the transmitter while the speaker plays. A mutex
//! keeps the two from overlapping.

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, with_timeout};
use esp_hal::dma::aligned::DmaAlignedMut;
use esp_hal::dma::{
    DmaDescriptor, DmaRxStreamBuf, DmaRxStreamBufView, DmaTxStreamBuf, DmaTxStreamBufView,
};
use esp_hal::gpio::{Level, Output, OutputConfig, OutputSignal};
use esp_hal::i2s::master::{
    Channels, ConfigError, DataFormat, I2s, I2sRx, I2sRxDmaTransfer, I2sTx, I2sTxDmaTransfer,
    TdmConfig,
};
use esp_hal::peripherals::{DMA_CH0, GPIO4, GPIO5, GPIO6, GPIO7, GPIO12, I2S0};
use esp_hal::time::Rate;
use esp_hal::{Async, dma_rx_stream_buffer, dma_tx_stream_buffer};
use static_cell::StaticCell;

use crate::audio_control::{self, AudioBus, DMA_BYTES, DMA_CHUNK_BYTES, Tx};
use crate::audio_dma::{RxChunks, RxStream, TxBuffer, prefill_tx};
use crate::pcm::{Chunks, FRAME_BYTES, SpeechFrames, read_frames};
use crate::{BLOCK_SAMPLES, MicError, Microphone, SAMPLE_RATE_HZ, SpeakerError, Switch};

/// Bytes of one millisecond of audio.
const BYTES_PER_MS: usize = SAMPLE_RATE_HZ as usize / 1_000 * FRAME_BYTES;

/// Longest wait for a free descriptor, of which one frees every 31.25 ms.
const WAIT_TIMEOUT_MS: u64 = 200;

/// Longest wait for the end of the playback once all of it is queued: the
/// whole DMA buffer and a margin.
const DONE_TIMEOUT_MS: u64 = (DMA_BYTES / BYTES_PER_MS) as u64 + WAIT_TIMEOUT_MS;

/// A running capture.
type RxTransfer = I2sRxDmaTransfer<'static, Async, DmaRxStreamBuf>;

/// A running playback.
type TxTransfer = I2sTxDmaTransfer<'static, Async, DmaTxStreamBuf>;

impl Chunks for RxTransfer {
    fn peek(&mut self) -> &[u8] {
        DmaRxStreamBufView::peek(self)
    }

    fn consume(&mut self, bytes: usize) {
        DmaRxStreamBufView::consume(self, bytes);
    }
}

impl RxStream for RxTransfer {
    fn available_bytes(&mut self) -> usize {
        DmaRxStreamBufView::available_bytes(self)
    }

    async fn wait_for_more(&mut self) -> bool {
        self.wait_for_available_async().await.is_ok()
    }
}

impl TxBuffer for DmaTxStreamBuf {
    type Parts = (
        DmaAlignedMut<'static, [DmaDescriptor]>,
        DmaAlignedMut<'static, [u8]>,
    );

    fn split(self) -> Self::Parts {
        DmaTxStreamBuf::split(self)
    }

    fn from_parts((descriptors, bytes): Self::Parts) -> Result<Self, SpeakerError> {
        Self::new(descriptors, bytes).map_err(|_error| SpeakerError::Dma)
    }

    fn push_with(&mut self, fill: impl FnOnce(&mut [u8]) -> usize) {
        DmaTxStreamBuf::push_with(self, fill);
    }
}

/// The receiver, idle or capturing.
enum Capture {
    Stopped(I2sRx<'static, Async>, DmaRxStreamBuf),
    Running(RxChunks<RxTransfer>),
}

/// The I²S peripheral and the pins that the microphone and the speaker share.
struct Bus {
    /// Empty only while the receiver changes hands.
    capture: Option<Capture>,
    /// The transmitter and its buffer, borrowed by the active playback.
    playback: Option<(I2sTx<'static, Async>, DmaTxStreamBuf)>,
    /// GPIO4, the bit clock.
    bclk: Output<'static>,
    /// GPIO5, the word select.
    ws: Output<'static>,
    /// GPIO12: low shuts the amplifier down, high plays the left slot.
    shutdown: Output<'static>,
}

impl Bus {
    /// Makes the receiver the clock master on the shared pins.
    fn route_to_rx(&self) {
        OutputSignal::I2S0I_BCK.connect_to(&self.bclk);
        OutputSignal::I2S0I_WS.connect_to(&self.ws);
    }

    /// Makes the transmitter the clock master on the shared pins.
    fn route_to_tx(&self) {
        OutputSignal::I2S0O_BCK.connect_to(&self.bclk);
        OutputSignal::I2S0O_WS.connect_to(&self.ws);
    }
}

impl AudioBus for Bus {
    type Tx = TxTransfer;

    fn enable_amp(&mut self) {
        self.shutdown.set_high();
    }

    fn shut_down_amp(&mut self) {
        self.shutdown.set_low();
    }

    fn amp_is_on(&self) -> bool {
        self.shutdown.is_set_high()
    }

    fn start_rx(&mut self) -> Result<(), MicError> {
        self.route_to_rx();
        let Some(Capture::Stopped(rx, buffer)) = self.capture.take() else {
            return Err(MicError::Dma);
        };
        match rx.read(buffer) {
            Ok(transfer) => self.capture = Some(Capture::Running(RxChunks::new(transfer))),
            Err((_error, rx, buffer)) => {
                self.capture = Some(Capture::Stopped(rx, buffer));
                return Err(MicError::Dma);
            }
        }
        Ok(())
    }

    fn stop_rx(&mut self) {
        self.capture = self.capture.take().map(|capture| match capture {
            Capture::Running(transfer) => {
                let (rx, buffer) = transfer.source.stop();
                Capture::Stopped(rx, buffer)
            }
            stopped @ Capture::Stopped(..) => stopped,
        });
    }

    fn start_tx(&mut self, frames: &mut SpeechFrames<'_>) -> Result<TxTransfer, SpeakerError> {
        let (tx, buffer) = self.playback.take().ok_or(SpeakerError::Dma)?;
        let buffer = prefill_tx(buffer, frames)?;

        self.route_to_tx();
        match tx.write(buffer) {
            Ok(transfer) => Ok(transfer),
            Err((_error, tx, buffer)) => {
                self.playback = Some((tx, buffer));
                Err(SpeakerError::Dma)
            }
        }
    }

    fn stop_tx(&mut self, transfer: TxTransfer) {
        self.playback = Some(transfer.stop());
    }
}

/// The bus, shared by the microphone and the speaker.
type SharedBus = Mutex<CriticalSectionRawMutex, Bus>;

static BUS: StaticCell<SharedBus> = StaticCell::new();

/// Sets up 16 kHz transmission and reception of two 32-bit Philips slots on
/// one I²S bus, and returns the microphone and the speaker that share it.
///
/// The microphone sends on `din` (GPIO6) and the amplifier receives on `dout`
/// (GPIO7). Both use the clocks `bclk` (GPIO4) and `ws` (GPIO5). The amplifier
/// starts shut down, with `sd_mode` (GPIO12) low.
///
/// To use [`crate::Speaker::play`], link and initialize an Embassy time driver
/// before playback. For example, enable the `embassy` feature of `esp-rtos` and
/// call `esp_rtos::start` as in the [microphone demo]. With the default
/// `esp-rtos` timer queue, call playback from an Embassy task. If you use a
/// different executor, use a time driver and timer queue compatible with it;
/// the default queue panics when a playback timeout tries to register a
/// non-Embassy waker.
///
/// [microphone demo]: https://github.com/veeso/esp-smarthome-poc/blob/main/crates/mic-stt-demo/src/firmware.rs
///
/// # Errors
///
/// Fails when the I²S peripheral rejects its configuration.
///
/// # Panics
///
/// Panics if the static bus was already initialized by [`audio`] or [`microphone`].
pub fn audio(
    i2s: I2S0<'static>,
    dma: DMA_CH0<'static>,
    bclk: GPIO4<'static>,
    ws: GPIO5<'static>,
    din: GPIO6<'static>,
    dout: GPIO7<'static>,
    sd_mode: GPIO12<'static>,
) -> Result<(Mic, Speaker), ConfigError> {
    let i2s = configure_i2s(i2s, dma)?;
    let rx = i2s.i2s_rx.with_din(din).build();
    let tx = i2s.i2s_tx.with_dout(dout).build();
    let tx_buffer = dma_tx_stream_buffer!(DMA_BYTES, DMA_CHUNK_BYTES);
    let mic = init_mic(rx, bclk, ws, sd_mode, Some((tx, tx_buffer)));
    let speaker = Speaker { bus: mic.bus };
    Ok((mic, speaker))
}

/// Sets up the 16 kHz I²S microphone without a playback buffer.
///
/// Capture uses the same two 32-bit Philips slots as [`audio`], with `bclk`
/// (GPIO4), `ws` (GPIO5), and `din` (GPIO6). The amplifier stays shut down:
/// `sd_mode` (GPIO12) is driven low, and no speaker handle is returned.
///
/// # Errors
///
/// Fails when the I²S peripheral rejects its configuration.
///
/// # Panics
///
/// Panics if the static bus was already initialized by [`audio`] or [`microphone`].
pub fn microphone(
    i2s: I2S0<'static>,
    dma: DMA_CH0<'static>,
    bclk: GPIO4<'static>,
    ws: GPIO5<'static>,
    din: GPIO6<'static>,
    sd_mode: GPIO12<'static>,
) -> Result<Mic, ConfigError> {
    let i2s = configure_i2s(i2s, dma)?;
    let rx = i2s.i2s_rx.with_din(din).build();
    Ok(init_mic(rx, bclk, ws, sd_mode, None))
}

fn configure_i2s(
    i2s: I2S0<'static>,
    dma: DMA_CH0<'static>,
) -> Result<I2s<'static, Async>, ConfigError> {
    let config = TdmConfig::new_tdm_philips()
        .with_sample_rate(Rate::from_hz(SAMPLE_RATE_HZ))
        .with_data_format(DataFormat::Data32Channel32)
        .with_channels(Channels::STEREO);
    Ok(I2s::new(i2s, dma, config)?.into_async())
}

fn init_mic(
    rx: I2sRx<'static, Async>,
    bclk: GPIO4<'static>,
    ws: GPIO5<'static>,
    sd_mode: GPIO12<'static>,
    playback: Option<(I2sTx<'static, Async>, DmaTxStreamBuf)>,
) -> Mic {
    let rx_buffer = dma_rx_stream_buffer!(DMA_BYTES, DMA_CHUNK_BYTES);
    let bus = BUS.init(Mutex::new(Bus {
        capture: Some(Capture::Stopped(rx, rx_buffer)),
        playback,
        bclk: Output::new(bclk, Level::Low, OutputConfig::default()),
        ws: Output::new(ws, Level::Low, OutputConfig::default()),
        shutdown: Output::new(sd_mode, Level::Low, OutputConfig::default()),
    }));
    Mic { bus, guard: None }
}

/// The left-slot microphone on the shared bus, with its data on GPIO6.
///
/// It holds the bus from a successful [`Microphone::start`] until
/// [`Microphone::stop`] or until dropped, and keeps the amplifier shut down
/// for that time.
pub struct Mic {
    bus: &'static SharedBus,
    /// The bus, while a settled capture runs.
    guard: Option<audio_control::Capture<'static, CriticalSectionRawMutex, Bus>>,
}

impl core::fmt::Debug for Mic {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Mic").finish_non_exhaustive()
    }
}

impl Microphone for Mic {
    /// Waits for the bus, which the speaker holds while it plays, and shuts
    /// the amplifier down.
    ///
    /// Takes about 300 ms after the bus is free. Cancelling the start releases
    /// the bus and leaves the amplifier shut down if capture had begun.
    async fn start(&mut self) -> Result<(), MicError> {
        audio_control::restart_capture(self.bus, &mut self.guard, async |bus| {
            running_capture(bus)?.settle().await
        })
        .await
    }

    fn stop(&mut self) {
        self.guard = None;
    }

    fn is_running(&self) -> bool {
        self.guard.is_some()
    }

    async fn read_block(&mut self, out: &mut [i16; BLOCK_SAMPLES]) -> Result<(), MicError> {
        let guard = self.guard.as_mut().ok_or(MicError::Dma)?;
        let transfer = running_capture(guard.bus_mut())?;
        transfer.wait_for_block().await?;
        if read_frames(transfer, out) {
            Ok(())
        } else {
            Err(MicError::Dma)
        }
    }
}

fn running_capture(bus: &mut Bus) -> Result<&mut RxChunks<RxTransfer>, MicError> {
    let Some(Capture::Running(transfer)) = bus.capture.as_mut() else {
        return Err(MicError::Dma);
    };
    Ok(transfer)
}

/// The amplifier on the shared bus, with its data on GPIO7 and its shutdown
/// on GPIO12.
///
/// The amplifier starts shut down. [`Switch::turn_on`] wakes it, and
/// [`crate::Speaker::play`] plays only while it is awake. While the microphone holds
/// the bus, the amplifier stays shut down and `turn_on` fails with
/// [`SpeakerError::Busy`].
pub struct Speaker {
    bus: &'static SharedBus,
}

impl core::fmt::Debug for Speaker {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Speaker").finish_non_exhaustive()
    }
}

impl Switch for Speaker {
    type Error = SpeakerError;

    fn turn_on(&mut self) -> Result<(), SpeakerError> {
        audio_control::turn_amp_on(self.bus)
    }

    /// Shuts the amplifier down.
    ///
    /// While the microphone holds the bus, the amplifier is already shut down.
    fn turn_off(&mut self) -> Result<(), SpeakerError> {
        audio_control::turn_amp_off(self.bus);
        Ok(())
    }

    /// Whether the amplifier is awake, which it never is while the microphone
    /// holds the bus.
    fn is_on(&self) -> bool {
        audio_control::amp_is_on(self.bus)
    }
}

impl crate::Speaker for Speaker {
    /// Plays 16 kHz speech in the left slot and returns once it was heard.
    ///
    /// Playback timeouts require a linked and initialized Embassy time driver;
    /// see [`audio`] for setup.
    ///
    /// Dropping the future stops playback and releases the bus for reuse.
    async fn play(&mut self, pcm: &[i16]) -> Result<(), SpeakerError> {
        audio_control::play(self.bus, pcm).await
    }
}

impl Tx for TxTransfer {
    fn available_bytes(&mut self) -> usize {
        DmaTxStreamBufView::available_bytes(self)
    }

    fn push(&mut self, frames: &mut SpeechFrames<'_>) -> usize {
        self.push_with(|bytes| frames.fill(bytes))
    }

    async fn wait_for_space(&mut self) -> Result<(), SpeakerError> {
        let wait = Duration::from_millis(WAIT_TIMEOUT_MS);
        // The HAL reports a descriptor fault and reaching the end of the
        // descriptor list as the same error.
        audio_control::tx_wait_result(with_timeout(wait, self.wait_for_available_async()).await)
    }

    async fn wait_for_end(&mut self) -> Result<(), SpeakerError> {
        let done = Duration::from_millis(DONE_TIMEOUT_MS);
        // The timeout covers only the wait for `TotalEof`. After it, esp-hal
        // busy-waits without yielding until the I²S transmitter is idle, which
        // `with_timeout` cannot interrupt.
        audio_control::tx_wait_result(with_timeout(done, self.wait_for_done_async()).await)
    }
}
