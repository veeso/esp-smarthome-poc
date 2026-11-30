//! Shared I²S bus and DMA transfer control, independent of GPIO and DMA registers.

use embassy_sync::blocking_mutex::raw::RawMutex;
use embassy_sync::mutex::{Mutex, MutexGuard};

use crate::pcm::{FRAME_BYTES, SpeechFrames, aligned_tail};
use crate::{MicError, SpeakerError};

/// Bytes of the DMA buffers, which hold 250 ms of audio.
pub(crate) const DMA_BYTES: usize = 32_000;

/// Bytes that one DMA descriptor holds at most.
pub(crate) const DMA_CHUNK_BYTES: usize = 4_000;

/// Silent samples before speech (20 ms), while the amplifier wakes up.
const LEAD_SAMPLES: usize = 320;

/// Silent samples after speech (100 ms), at least.
const TAIL_SAMPLES: usize = 1_600;

/// Bits by which speech is attenuated, 6 dB each.
const VOLUME_SHIFT: u32 = 1;

pub(crate) trait AudioBus {
    type Tx: Tx;

    fn enable_amp(&mut self);
    fn shut_down_amp(&mut self);
    fn amp_is_on(&self) -> bool;
    fn start_rx(&mut self) -> Result<(), MicError>;
    fn stop_rx(&mut self);
    fn start_tx(&mut self, frames: &mut SpeechFrames<'_>) -> Result<Self::Tx, SpeakerError>;
    fn stop_tx(&mut self, transfer: Self::Tx);
}

pub(crate) trait Tx {
    fn available_bytes(&mut self) -> usize;
    fn push(&mut self, frames: &mut SpeechFrames<'_>) -> usize;
    async fn wait_for_space(&mut self) -> Result<(), SpeakerError>;
    async fn wait_for_end(&mut self) -> Result<(), SpeakerError>;
}

/// Enables the amplifier only if capture does not hold the bus.
pub(crate) fn turn_amp_on<M, B>(bus: &Mutex<M, B>) -> Result<(), SpeakerError>
where
    M: RawMutex,
    B: AudioBus,
{
    bus.try_lock()
        .map_err(|_busy| SpeakerError::Busy)?
        .enable_amp();
    Ok(())
}

/// Shuts the amplifier down if capture has not already done so.
pub(crate) fn turn_amp_off<M, B>(bus: &Mutex<M, B>)
where
    M: RawMutex,
    B: AudioBus,
{
    if let Ok(mut bus) = bus.try_lock() {
        bus.shut_down_amp();
    }
}

/// Reports whether the amplifier is enabled, or false during capture.
pub(crate) fn amp_is_on<M, B>(bus: &Mutex<M, B>) -> bool
where
    M: RawMutex,
    B: AudioBus,
{
    bus.try_lock().is_ok_and(|bus| bus.amp_is_on())
}

/// Holds the bus while the microphone captures.
pub(crate) struct Capture<'a, M, B>(MutexGuard<'a, M, B>)
where
    M: RawMutex,
    B: AudioBus;

impl<M, B> Capture<'_, M, B>
where
    M: RawMutex,
    B: AudioBus,
{
    pub(crate) fn bus_mut(&mut self) -> &mut B {
        &mut self.0
    }
}

impl<M, B> Drop for Capture<'_, M, B>
where
    M: RawMutex,
    B: AudioBus,
{
    fn drop(&mut self) {
        // Stop RX before the mutex guard releases the bus.
        self.0.stop_rx();
    }
}

pub(crate) async fn start_capture<M, B>(bus: &Mutex<M, B>) -> Result<Capture<'_, M, B>, MicError>
where
    M: RawMutex,
    B: AudioBus,
{
    let mut bus = bus.lock().await;
    bus.shut_down_amp();
    bus.start_rx()?;
    Ok(Capture(bus))
}

/// Stops the old capture and marks the new one running only after it settles.
pub(crate) async fn restart_capture<'a, M, B>(
    bus: &'a Mutex<M, B>,
    running: &mut Option<Capture<'a, M, B>>,
    settle: impl AsyncFnOnce(&mut B) -> Result<(), MicError>,
) -> Result<(), MicError>
where
    M: RawMutex,
    B: AudioBus,
{
    *running = None;
    let mut capture = start_capture(bus).await?;
    settle(capture.bus_mut()).await?;
    *running = Some(capture);
    Ok(())
}

/// Returns the stopped TX and its buffer to the bus even on cancellation.
struct Playback<'a, B: AudioBus> {
    bus: &'a mut B,
    transfer: Option<B::Tx>,
}

impl<B: AudioBus> Drop for Playback<'_, B> {
    fn drop(&mut self) {
        if let Some(transfer) = self.transfer.take() {
            self.bus.stop_tx(transfer);
        }
    }
}

pub(crate) async fn play<M, B>(bus: &Mutex<M, B>, pcm: &[i16]) -> Result<(), SpeakerError>
where
    M: RawMutex,
    B: AudioBus,
{
    // Only capture can hold the bus: the unique speaker is borrowed mutably
    // by the caller. Capture owns the bus with the amplifier shut down.
    let mut bus = bus.try_lock().map_err(|_busy| SpeakerError::Shutdown)?;
    if !bus.amp_is_on() {
        return Err(SpeakerError::Shutdown);
    }
    if pcm.is_empty() {
        return Ok(());
    }

    let tail = aligned_tail(
        LEAD_SAMPLES + pcm.len(),
        TAIL_SAMPLES,
        DMA_CHUNK_BYTES / FRAME_BYTES,
    );
    let mut frames = SpeechFrames::new(pcm, LEAD_SAMPLES, tail, VOLUME_SHIFT);
    let transfer = bus.start_tx(&mut frames)?;
    let mut playback = Playback {
        bus: &mut *bus,
        transfer: Some(transfer),
    };
    stream(
        playback
            .transfer
            .as_mut()
            .expect("the transfer just started"),
        &mut frames,
    )
    .await
}

/// Classifies a DMA wait wrapped in a timeout.
pub(crate) fn tx_wait_result<D, T>(result: Result<Result<(), D>, T>) -> Result<(), SpeakerError> {
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_error)) => Err(SpeakerError::Dma),
        Err(_timeout) => Err(SpeakerError::Timeout),
    }
}

/// Queues the rest of `frames` and waits until the last of them was sent.
async fn stream(transfer: &mut impl Tx, frames: &mut SpeechFrames<'_>) -> Result<(), SpeakerError> {
    while !frames.is_finished() {
        // With every descriptor back, the DMA reached the end of the list and
        // stopped, so audio queued from now on would never play.
        if transfer.available_bytes() >= DMA_BYTES {
            return Err(SpeakerError::Underrun);
        }
        if transfer.push(frames) == 0 {
            transfer.wait_for_space().await?;
        }
    }

    transfer.wait_for_end().await?;
    // A descriptor that the DMA still owns was queued after the DMA had
    // stopped, and never played.
    if transfer.available_bytes() < DMA_BYTES {
        return Err(SpeakerError::Underrun);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
