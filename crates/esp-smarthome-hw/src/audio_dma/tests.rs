use core::cell::Cell;

use super::*;
use crate::pcm::read_frames;

/// A linear run of completed descriptors, followed by newer data after wrap.
struct LockedRx {
    bytes: Vec<u8>,
    cursor: usize,
}

impl Chunks for LockedRx {
    fn peek(&mut self) -> &[u8] {
        let ring_start = self.cursor / DMA_BYTES * DMA_BYTES;
        let ring_end = ring_start + DMA_BYTES;
        let last_descriptor = ring_end - DMA_CHUNK_BYTES;
        // esp-hal 1.2.2 subtracts the final descriptor offset from the length,
        // but not from the start address.
        let start = if self.cursor >= last_descriptor {
            last_descriptor
        } else {
            self.cursor
        };
        &self.bytes[start..start + (ring_end.min(self.bytes.len()) - self.cursor)]
    }

    fn consume(&mut self, bytes: usize) {
        self.cursor += bytes;
    }
}

#[test]
fn reads_consecutive_blocks_from_a_partly_read_final_descriptor_and_across_wrap() {
    let bytes = (0..4_500i16)
        .flat_map(|sample| {
            let [lo, hi] = sample.to_le_bytes();
            [0, 0, lo, hi, 0, 0, 0, 0]
        })
        .collect();
    let mut source = RxChunks::new(LockedRx { bytes, cursor: 0 });
    let mut block = [0; BLOCK_SAMPLES];
    // Settling drops audio through the same cursor used by capture.
    assert!(source.discard(BLOCK_SAMPLES * FRAME_BYTES));
    for first in (320..4_480i16).step_by(BLOCK_SAMPLES) {
        assert!(read_frames(&mut source, &mut block));
        let expected = core::array::from_fn(|i| first + i16::try_from(i).unwrap());
        assert_eq!(block, expected, "block starting at sample {first}");
    }
    assert_eq!(source.source.cursor, DMA_BYTES);
    assert_eq!(source.unread_bytes(DMA_CHUNK_BYTES), 20 * FRAME_BYTES);
}

/// Exposes completed descriptors to the CPU while DMA owns the rest.
struct CompletingRx<'a> {
    bytes: Vec<u8>,
    completed: &'a Cell<usize>,
    failed: &'a Cell<bool>,
    cursor: usize,
}

impl Chunks for CompletingRx<'_> {
    fn peek(&mut self) -> &[u8] {
        &self.bytes[self.cursor..self.completed.get()]
    }

    fn consume(&mut self, bytes: usize) {
        self.cursor += bytes;
    }
}

impl RxStream for CompletingRx<'_> {
    fn available_bytes(&mut self) -> usize {
        self.completed.get() - self.cursor
    }

    async fn wait_for_more(&mut self) -> bool {
        let before = self.completed.get();
        core::future::poll_fn(|_| {
            if self.failed.get() {
                core::task::Poll::Ready(false)
            } else if self.completed.get() > before {
                core::task::Poll::Ready(true)
            } else {
                core::task::Poll::Pending
            }
        })
        .await
    }
}

#[test]
fn waits_for_all_startup_blocks_before_delivering_live_samples() {
    use core::pin::pin;
    use core::task::{Context, Poll, Waker};

    let bytes = (0..5_500i16)
        .flat_map(|sample| {
            let [lo, hi] = sample.to_le_bytes();
            [0, 0, lo, hi, 0, 0, 0, 0]
        })
        .collect();
    let completed = Cell::new(0);
    let failed = Cell::new(false);
    let mut source = RxChunks::new(CompletingRx {
        bytes,
        completed: &completed,
        failed: &failed,
        cursor: 0,
    });
    let cx = &mut Context::from_waker(Waker::noop());
    let mut settle = Box::pin(source.settle());
    assert!(settle.as_mut().poll(cx).is_pending());
    for bytes in (4_000..=36_000).step_by(4_000) {
        completed.set(bytes);
        assert!(
            settle.as_mut().poll(cx).is_pending(),
            "settling is not done after receiving {bytes} bytes"
        );
    }
    // Ten descriptors contain 5,000 samples, enough to discard 4,800
    // but not enough to deliver the next full block.
    completed.set(40_000);
    assert_eq!(settle.as_mut().poll(cx), Poll::Ready(Ok(())));
    drop(settle);

    let mut read = pin!(async {
        source.wait_for_block().await.unwrap();
        let mut block = [0; BLOCK_SAMPLES];
        read_frames(&mut source, &mut block).then_some(block)
    });
    assert!(read.as_mut().poll(cx).is_pending());
    completed.set(44_000);
    let expected = core::array::from_fn(|i| 4_800 + i16::try_from(i).unwrap());
    assert_eq!(read.as_mut().poll(cx), Poll::Ready(Some(expected)));
}

#[test]
fn waits_for_a_second_descriptor_when_the_first_cannot_fill_the_next_block() {
    use core::pin::pin;
    use core::task::{Context, Poll, Waker};

    let bytes = (0..1_000i16)
        .flat_map(|sample| {
            let [lo, hi] = sample.to_le_bytes();
            [0, 0, lo, hi, 0, 0, 0, 0]
        })
        .collect();
    let completed = Cell::new(4_000);
    let failed = Cell::new(false);
    let mut source = RxChunks::new(CompletingRx {
        bytes,
        completed: &completed,
        failed: &failed,
        cursor: 0,
    });
    let cx = &mut Context::from_waker(Waker::noop());
    assert_eq!(pin!(source.wait_for_block()).poll(cx), Poll::Ready(Ok(())));
    assert!(read_frames(&mut source, &mut [0; BLOCK_SAMPLES]));

    // The HAL still counts 4,000 bytes, but the next block has only 1,440 unread.
    let mut read = pin!(async {
        let mut block = [-1; BLOCK_SAMPLES];
        source.wait_for_block().await.unwrap();
        read_frames(&mut source, &mut block).then_some(block)
    });
    assert!(
        read.as_mut().poll(cx).is_pending(),
        "only 180 samples are unread"
    );

    completed.set(8_000);
    let expected = core::array::from_fn(|i| 320 + i16::try_from(i).unwrap());
    assert_eq!(read.as_mut().poll(cx), Poll::Ready(Some(expected)));
}

#[test]
fn classifies_rx_overruns_before_and_after_a_failed_wait() {
    use core::pin::pin;
    use core::task::{Context, Poll, Waker};

    // Seven full descriptors leave room to write. One more byte can occupy the last descriptor.
    for (initial, after_failure, expected) in [
        (28_000, None, Ok(())),
        (28_001, None, Err(MicError::Overrun)),
        (0, Some(28_001), Err(MicError::Overrun)),
        (0, Some(27_999), Err(MicError::Dma)),
    ] {
        let completed = Cell::new(initial);
        let failed = Cell::new(false);
        let mut source = RxChunks::new(CompletingRx {
            bytes: vec![0; DMA_BYTES],
            completed: &completed,
            failed: &failed,
            cursor: 0,
        });
        let cx = &mut Context::from_waker(Waker::noop());
        let mut wait = pin!(source.wait_for_block());
        if let Some(final_bytes) = after_failure {
            assert!(wait.as_mut().poll(cx).is_pending());
            completed.set(final_bytes);
            failed.set(true);
        }
        assert_eq!(
            wait.as_mut().poll(cx),
            Poll::Ready(expected),
            "{initial} bytes initially, {after_failure:?} after failure"
        );
    }
}

/// Models a short descriptor that hides the next one until it is released.
struct EarlyClosedRx<'a> {
    current: &'a [u8],
    next: &'a [u8],
    releases: Vec<usize>,
}

impl Chunks for EarlyClosedRx<'_> {
    fn peek(&mut self) -> &[u8] {
        self.current
    }

    fn consume(&mut self, bytes: usize) {
        self.releases.push(bytes);
        self.current = &self.current[bytes..];
        if self.current.is_empty() {
            self.current = core::mem::take(&mut self.next);
        }
    }
}

#[test]
fn releases_a_short_rx_descriptor_and_reconstructs_the_split_frame() {
    const SHORT_BYTES: usize = 3_997;
    const PREFIX_BYTES: usize = 3_984;
    let mut first = [0; SHORT_BYTES];
    let mut next = [0; DMA_CHUNK_BYTES];
    // One whole frame and the first five bytes of the next frame.
    first[PREFIX_BYTES..].copy_from_slice(&[0, 0, 0x34, 0x12, 0, 0, 0, 0, 0, 0, 0xDC, 0xFE, 0x10]);
    // The last three bytes of the split frame, then another whole frame.
    next[..11].copy_from_slice(&[0x20, 0x30, 0x40, 0, 0, 0x78, 0x56, 0, 0, 0, 0]);
    let mut source = RxChunks::new(EarlyClosedRx {
        current: &first,
        next: &next,
        releases: Vec::new(),
    });
    assert!(source.discard(PREFIX_BYTES));

    let mut out = [0; 3];
    let complete = read_frames(&mut source, &mut out);
    assert_eq!(source.source.releases, [SHORT_BYTES]);
    assert!(complete);
    assert_eq!(out, [0x1234, -0x124, 0x5678]);
}

/// Models the HAL retaining its prefix length when stopping a DMA transfer.
struct TxRing {
    bytes: Vec<u8>,
    prefilled: usize,
}

impl TxBuffer for TxRing {
    type Parts = Vec<u8>;

    fn split(self) -> Self::Parts {
        self.bytes
    }

    fn from_parts(parts: Self::Parts) -> Result<Self, SpeakerError> {
        Ok(Self {
            bytes: parts,
            prefilled: 0,
        })
    }

    fn push_with(&mut self, fill: impl FnOnce(&mut [u8]) -> usize) {
        self.prefilled += fill(&mut self.bytes[self.prefilled..]);
    }
}

#[test]
fn prefills_only_the_new_phrase_when_reusing_the_playback_ring() {
    let mut buffer = TxRing {
        bytes: vec![0xAA; DMA_BYTES],
        prefilled: 0,
    };
    for (phrase, word) in [(0x4000, 0x2000_0000i32), (-0x2000, -0x1000_0000)] {
        // One sample with the production lead, aligned tail and attenuation.
        let pcm = [phrase];
        let mut frames = SpeechFrames::new(&pcm, 320, 1_679, 1);
        buffer = prefill_tx(buffer, &mut frames).unwrap();
        assert!(frames.is_finished());
        let emitted = &buffer.bytes[..buffer.prefilled];
        let mut expected = vec![0; 16_000];
        expected[2_560..2_564].copy_from_slice(&word.to_le_bytes());
        assert_eq!(emitted.len(), expected.len(), "phrase {phrase}");
        assert_eq!(emitted, expected, "phrase {phrase}");
    }
}
