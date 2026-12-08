//! The internal and external heaps.

use core::alloc::{GlobalAlloc, Layout};

use esp_alloc::{HEAP, HeapRegion, MemoryCapability};
use esp_hal::peripherals::PSRAM;
use esp_hal::psram::{Psram, PsramConfig, PsramMode};

/// Bytes of the second-stage bootloader RAM that are handed to the heap.
const HEAP_SIZE: usize = 65_552;

/// Bytes of internal RAM, taken from the main stack, for the working buffers
/// of the speech engine. They are much faster than PSRAM.
///
/// They include the 8,192 bytes that the reclaimed bootloader RAM lost with
/// esp-hal 1.3, so the internal heap keeps its size.
const WORK_HEAP_SIZE: usize = 136 * 1024;

/// Blocks that an [`InternalReserve`] may hold, one per gap of the heap.
const RESERVE_BLOCKS: usize = 8;

/// Smallest block that an [`InternalReserve`] tries.
const RESERVE_GRAIN: usize = 1_024;

/// Sets up the internal heap and adds the PSRAM to it.
///
/// Returns the bytes of PSRAM, which is 0 when none was found. Must be called
/// once.
pub fn init(psram: PSRAM<'static>) -> usize {
    // The internal region comes first, so that it is preferred.
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: HEAP_SIZE);
    esp_alloc::heap_allocator!(size: WORK_HEAP_SIZE);

    // Both supported boards have octal PSRAM.
    let config = PsramConfig {
        mode: PsramMode::OctalSpi,
        ..PsramConfig::default()
    };
    let (start, size) = Psram::new(psram, config).raw_parts();
    if size > 0 {
        let region = MemoryCapability::External.into();
        // SAFETY: the range stays mapped for the rest of the program, it is not
        // empty, and nothing but the heap uses it.
        unsafe { esp_alloc::HEAP.add_region(HeapRegion::new(start, size, region)) };
    }
    size
}

/// Holds the free internal heap, so that allocations meanwhile go to PSRAM.
///
/// Long-lived buffers, such as those of the models, are made while one is
/// held. The internal RAM is then free for the buffers of each transcription.
#[derive(Debug)]
pub(crate) struct InternalReserve {
    blocks: [Option<(*mut u8, Layout)>; RESERVE_BLOCKS],
}

impl InternalReserve {
    /// Takes the free internal heap, as far as it is in large enough blocks.
    pub(crate) fn take() -> Self {
        let mut reserve = Self {
            blocks: [None; RESERVE_BLOCKS],
        };
        for block in &mut reserve.blocks {
            let mut size =
                HEAP.free_caps(MemoryCapability::Internal.into()) / RESERVE_GRAIN * RESERVE_GRAIN;
            while size >= RESERVE_GRAIN {
                let layout =
                    Layout::from_size_align(size, 4).expect("the size is far below isize::MAX");
                // SAFETY: the layout is not empty.
                let ptr = unsafe { HEAP.alloc_caps(MemoryCapability::Internal.into(), layout) };
                if !ptr.is_null() {
                    *block = Some((ptr, layout));
                    break;
                }
                size -= RESERVE_GRAIN;
            }
            if block.is_none() {
                break;
            }
        }
        reserve
    }
}

impl Drop for InternalReserve {
    fn drop(&mut self) {
        for (ptr, layout) in self.blocks.iter().flatten() {
            // SAFETY: `take` allocated the block from `HEAP` with this layout,
            // and nothing else refers to it.
            unsafe { HEAP.dealloc(*ptr, *layout) };
        }
    }
}
