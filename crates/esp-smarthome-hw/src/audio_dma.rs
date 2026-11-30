//! Adapt the HAL's DMA stream buffers to the controller's frame readers and writers.

use crate::audio_control::{DMA_BYTES, DMA_CHUNK_BYTES};
use crate::pcm::{Chunks, FRAME_BYTES, SpeechFrames};
use crate::{BLOCK_SAMPLES, MicError, SpeakerError};

const _: () = assert!(DMA_BYTES.is_multiple_of(DMA_CHUNK_BYTES));

/// Bytes of one block of frames (20 ms).
const BLOCK_BYTES: usize = BLOCK_SAMPLES * FRAME_BYTES;

/// Blocks dropped after a start.
///
/// The INMP441 sends zeros for 2^18 bit clocks (256 ms) after its clock starts.
/// Passed on, they would set the noise floor of the segmenter to silence and
/// make the room noise look like speech.
const SETTLE_BLOCKS: usize = 15;

pub(crate) trait RxStream: Chunks {
    /// Counts bytes in the source, including those read but not yet released.
    fn available_bytes(&mut self) -> usize;

    /// Waits for possible new data, or returns false on a DMA error.
    async fn wait_for_more(&mut self) -> bool;
}

/// Keeps partial reads local: esp-hal 1.2.x's `peek` ignores the read offset
/// when the cursor is in the final descriptor. Only return whole descriptors
/// to the HAL, which keeps its offset at zero without copying audio.
pub(crate) struct RxChunks<S> {
    pub(crate) source: S,
    /// Bytes read from the current descriptor but not yet released to DMA.
    pending: usize,
    /// Full length of the contiguous span from the latest peek.
    span: usize,
}

impl<S: Chunks> RxChunks<S> {
    pub(crate) const fn new(source: S) -> Self {
        Self {
            source,
            pending: 0,
            span: 0,
        }
    }

    pub(crate) const fn unread_bytes(&self, available: usize) -> usize {
        available.saturating_sub(self.pending)
    }

    /// Advances by exactly `bytes` without copying, or returns false if the data runs out.
    fn discard(&mut self, mut bytes: usize) -> bool {
        while bytes != 0 {
            let count = bytes.min(self.peek().len());
            if count == 0 {
                return false;
            }
            self.consume(count);
            bytes -= count;
        }
        true
    }
}

impl<S: RxStream> RxChunks<S> {
    /// Waits for and discards the startup blocks before capture can deliver live samples.
    ///
    /// # Errors
    ///
    /// Fails if DMA overruns, the wait fails, or a full block cannot be discarded.
    pub(crate) async fn settle(&mut self) -> Result<(), MicError> {
        for _ in 0..SETTLE_BLOCKS {
            self.wait_for_block().await?;
            if !self.discard(BLOCK_BYTES) {
                return Err(MicError::Dma);
            }
        }
        Ok(())
    }

    /// Waits until a full block of unread frames is ready.
    pub(crate) async fn wait_for_block(&mut self) -> Result<(), MicError> {
        loop {
            let available = self.source.available_bytes();
            // With data in every descriptor, the DMA has nowhere left to write.
            // I²S can close a descriptor early, even in the middle of a frame.
            if available > DMA_BYTES - DMA_CHUNK_BYTES {
                return Err(MicError::Overrun);
            }
            if self.unread_bytes(available) >= BLOCK_BYTES {
                return Ok(());
            }
            if !self.source.wait_for_more().await {
                // The driver reports every failure alike.
                let full = self.source.available_bytes() > DMA_BYTES - DMA_CHUNK_BYTES;
                return Err(if full {
                    MicError::Overrun
                } else {
                    MicError::Dma
                });
            }
        }
    }
}

impl<S: Chunks> Chunks for RxChunks<S> {
    fn peek(&mut self) -> &[u8] {
        let bytes = self.source.peek();
        self.span = bytes.len();
        &bytes[self.pending..]
    }

    fn consume(&mut self, bytes: usize) {
        let read = self.pending + bytes;
        debug_assert!(read <= self.span);
        // HAL peek stops at the end of the ring, at an unfinished descriptor,
        // or after a descriptor that completed short. Only the last descriptor
        // in the span can have fewer than DMA_CHUNK_BYTES bytes.
        let release = if read == self.span {
            read
        } else {
            read / DMA_CHUNK_BYTES * DMA_CHUNK_BYTES
        };
        if release != 0 {
            self.source.consume(release);
        }
        self.pending = read - release;
        self.span -= release;
    }
}

pub(crate) trait TxBuffer: Sized {
    type Parts;

    fn split(self) -> Self::Parts;
    fn from_parts(parts: Self::Parts) -> Result<Self, SpeakerError>;
    fn push_with(&mut self, fill: impl FnOnce(&mut [u8]) -> usize);
}

pub(crate) fn prefill_tx<B: TxBuffer>(
    buffer: B,
    frames: &mut SpeechFrames<'_>,
) -> Result<B, SpeakerError> {
    // A stopped HAL buffer retains the old phrase's pre-filled length. Rebuild
    // it from the same storage so the new phrase starts at byte zero.
    let mut buffer = B::from_parts(buffer.split())?;
    buffer.push_with(|bytes| frames.fill(bytes));
    Ok(buffer)
}

#[cfg(test)]
mod tests;
