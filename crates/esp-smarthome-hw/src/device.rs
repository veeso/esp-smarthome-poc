//! The interfaces of the devices of the controller.

use core::error::Error;
use core::fmt::{self, Display};

use crate::BLOCK_SAMPLES;

/// Why the microphone delivers no audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicError {
    /// The DMA transfer failed or no capture runs.
    Dma,
    /// The audio was not read in time and the DMA stopped.
    Overrun,
}

impl Display for MicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Dma => "microphone DMA failed or no capture is running",
            Self::Overrun => "microphone DMA overran because audio was not read in time",
        })
    }
}

impl Error for MicError {}

/// Why the speaker did not play a phrase to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeakerError {
    /// The DMA transfer failed or is not available.
    ///
    /// During a refill wait on the ESP32-S3, the HAL does not distinguish a
    /// descriptor fault from reaching the end of the descriptor list.
    Dma,
    /// The DMA ran out of audio before the end of the samples.
    Underrun,
    /// The DMA did not progress in time.
    ///
    /// This can also be an underrun: a DMA wait that resolves clears every
    /// pending interrupt, including a `TotalEof` that latched just after the
    /// wait read them, and later waits then never see the end of the list.
    Timeout,
    /// The amplifier is shut down, so nothing was played.
    Shutdown,
    /// The microphone captures, and the amplifier must stay shut down.
    Busy,
}

impl Display for SpeakerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Dma => "speaker DMA failed or is unavailable",
            Self::Underrun => "speaker DMA ran out of audio before playback ended",
            Self::Timeout => "speaker DMA did not progress in time",
            Self::Shutdown => "the speaker amplifier is shut down",
            Self::Busy => "the speaker amplifier must stay shut down during microphone capture",
        })
    }
}

impl Error for SpeakerError {}

/// A device that turns on and off: an LED or the speaker amplifier.
pub trait Switch {
    /// Why a switch failed.
    type Error: core::fmt::Debug;

    /// Turns the device on.
    ///
    /// # Errors
    ///
    /// Fails when the device cannot be turned on.
    fn turn_on(&mut self) -> Result<(), Self::Error>;

    /// Turns the device off.
    ///
    /// # Errors
    ///
    /// Fails when the device cannot be turned off.
    fn turn_off(&mut self) -> Result<(), Self::Error>;

    /// Whether the device is on.
    fn is_on(&self) -> bool;
}

/// A microphone that delivers 16 kHz PCM in blocks of [`BLOCK_SAMPLES`].
///
/// A microphone has no switch: it captures between [`Microphone::start`] and
/// [`Microphone::stop`], or until dropped.
#[expect(
    async_fn_in_trait,
    reason = "the firmware runs one executor and needs no Send futures"
)]
pub trait Microphone {
    /// Restarts the capture, which discards the audio that was buffered.
    ///
    /// Returns once the microphone has settled. An error or cancellation
    /// after polling begins leaves the capture stopped.
    ///
    /// # Errors
    ///
    /// Fails when the capture cannot start.
    async fn start(&mut self) -> Result<(), MicError>;

    /// Stops the capture, if it runs.
    fn stop(&mut self);

    /// Whether a capture runs, from a successful start until a stop.
    fn is_running(&self) -> bool;

    /// Waits for the next block of audio.
    ///
    /// # Errors
    ///
    /// Fails when no capture runs or the DMA failed. `out` is then left as it
    /// was.
    async fn read_block(&mut self, out: &mut [i16; BLOCK_SAMPLES]) -> Result<(), MicError>;
}

/// A speaker behind an amplifier that is switched on and off.
#[expect(
    async_fn_in_trait,
    reason = "the firmware runs one executor and needs no Send futures"
)]
pub trait Speaker: Switch<Error = SpeakerError> {
    /// Plays 16 kHz samples and returns once they were heard.
    ///
    /// An empty slice returns immediately without starting playback if the
    /// amplifier is on.
    ///
    /// # Errors
    ///
    /// Fails immediately with [`SpeakerError::Shutdown`] while the amplifier
    /// is off, including during microphone capture. Returns other errors when
    /// the playback breaks.
    async fn play(&mut self, pcm: &[i16]) -> Result<(), SpeakerError>;
}
