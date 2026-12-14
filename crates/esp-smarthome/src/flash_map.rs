//! Plans where flash regions are mapped into the ESP32-S3 data bus.
//!
//! The data bus reaches flash through the MMU, one 64 KiB page at a time. The
//! firmware image and PSRAM already use the first pages, so a region that is
//! mapped later must start after the last used page and never overlap it. The
//! planner holds that arithmetic without touching hardware, and the firmware
//! applies the result.

use core::fmt;

/// Size in bytes of one MMU page, and the alignment of a flash offset.
pub const PAGE_SIZE: u32 = 0x1_0000;

/// Address where the data bus maps the first MMU page.
pub const DATA_BUS_BASE: u32 = 0x3C00_0000;

/// A flash range to map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    /// Offset of the range in flash, a multiple of [`PAGE_SIZE`].
    pub offset: u32,
    /// Length of the range in bytes.
    pub len: u32,
}

/// Where a [`Region`] is mapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// Data bus address of the first byte of the region.
    pub vaddr: u32,
    /// Offset of the region in flash.
    pub offset: u32,
    /// Number of MMU pages the region takes.
    pub pages: u32,
    /// Length of the region in bytes.
    pub len: u32,
}

/// The reason regions cannot be mapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapError {
    /// A region does not start on a page boundary.
    Misaligned {
        /// The offending flash offset.
        offset: u32,
    },
    /// The regions need more pages than the MMU has left.
    NoRoom {
        /// Pages that all regions together need.
        needed: u32,
        /// Pages that are free.
        free: u32,
    },
}

impl fmt::Display for MapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Misaligned { offset } => {
                write!(
                    f,
                    "partition offset {offset:#x} is not a multiple of 64 KiB"
                )
            }
            Self::NoRoom { needed, free } => write!(
                f,
                "the speech models need {needed} MMU pages, but only {free} are free after \
                 the firmware image and PSRAM"
            ),
        }
    }
}

impl core::error::Error for MapError {}

/// Returns the first MMU entry that no mapping uses.
///
/// This is one past the last valid entry among the first `entries - 1`, or 0
/// if none is valid. Gaps between valid entries do not end the scan. The last
/// entry belongs to the bootloader and is never inspected.
#[must_use]
pub fn first_free_entry(entries: usize, is_valid: impl Fn(usize) -> bool) -> usize {
    (0..entries.saturating_sub(1))
        .rev()
        .find(|&entry| is_valid(entry))
        .map_or(0, |entry| entry + 1)
}

/// Places `regions` back to back, starting at MMU entry `first_free`.
///
/// Each region takes as many whole pages as its length needs. The last of the
/// `entries` MMU entries is reserved and never used.
///
/// # Errors
///
/// Returns [`MapError::Misaligned`] if a region offset is not a multiple of
/// [`PAGE_SIZE`], and [`MapError::NoRoom`] if the regions need more pages than
/// are free.
pub fn plan<const N: usize>(
    first_free: usize,
    entries: usize,
    regions: [Region; N],
) -> Result<[Window; N], MapError> {
    if let Some(region) = regions.iter().find(|region| region.offset % PAGE_SIZE != 0) {
        return Err(MapError::Misaligned {
            offset: region.offset,
        });
    }
    let free =
        u32::try_from(entries.saturating_sub(1).saturating_sub(first_free)).unwrap_or(u32::MAX);
    let needed = regions.iter().fold(0_u32, |total, region| {
        total.saturating_add(region.len.div_ceil(PAGE_SIZE))
    });
    if needed > free {
        return Err(MapError::NoRoom { needed, free });
    }
    let mut entry = u32::try_from(first_free).unwrap_or(u32::MAX);
    Ok(regions.map(|region| {
        let pages = region.len.div_ceil(PAGE_SIZE);
        let window = Window {
            vaddr: DATA_BUS_BASE + PAGE_SIZE * entry,
            offset: region.offset,
            pages,
            len: region.len,
        };
        entry += pages;
        window
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_entry_after_the_last_valid_one() {
        // Gaps between IROM and DROM pages do not end the scan, and the last
        // entry belongs to the bootloader, so it is never inspected.
        for (valid, expected) in [
            ([true, true, false, true, false, false, false, false], 4),
            ([false; 8], 0),
            ([false, false, false, false, false, false, false, true], 0),
            ([true; 8], 7),
        ] {
            assert_eq!(
                first_free_entry(valid.len(), |entry| valid[entry]),
                expected
            );
        }
    }

    #[test]
    fn places_regions_back_to_back_after_used_pages() {
        let windows = plan(
            3,
            512,
            [
                Region {
                    offset: 0x40_0000,
                    len: 5_931_424,
                },
                Region {
                    offset: 0xA0_0000,
                    len: 1_288_852,
                },
            ],
        );
        assert_eq!(
            windows,
            Ok([
                Window {
                    vaddr: 0x3C03_0000,
                    offset: 0x40_0000,
                    pages: 91,
                    len: 5_931_424,
                },
                Window {
                    vaddr: 0x3C5E_0000,
                    offset: 0xA0_0000,
                    pages: 20,
                    len: 1_288_852,
                },
            ])
        );
    }

    #[test]
    fn rejects_a_misaligned_offset() {
        let region = Region {
            offset: 0x40_1000,
            len: PAGE_SIZE,
        };
        assert_eq!(
            plan(0, 512, [region]),
            Err(MapError::Misaligned { offset: 0x40_1000 })
        );
    }

    #[test]
    fn rejects_regions_that_do_not_fit() {
        // 8 entries, the last reserved, 2 used: 5 free.
        let fits = Region {
            offset: 0,
            len: 5 * PAGE_SIZE,
        };
        plan(2, 8, [fits]).expect("five free pages hold five pages");
        let too_big = Region {
            offset: 0,
            len: 5 * PAGE_SIZE + 1,
        };
        assert_eq!(
            plan(2, 8, [too_big]),
            Err(MapError::NoRoom { needed: 6, free: 5 })
        );
        assert_eq!(
            plan(9, 8, [fits]),
            Err(MapError::NoRoom { needed: 5, free: 0 })
        );
    }

    #[test]
    fn controller_layout_fits_after_image_and_psram() {
        // A full factory partition (63 pages) plus 16 MiB of PSRAM (256 pages),
        // with the whole oido_am and oido_lm partitions.
        let windows = plan(
            63 + 256,
            512,
            [
                Region {
                    offset: 0x40_0000,
                    len: 0x60_0000,
                },
                Region {
                    offset: 0xA0_0000,
                    len: 0x20_0000,
                },
            ],
        );
        assert!(windows.is_ok(), "{windows:?}");
    }
}
