//! Maps flash partitions into the data bus of the ESP32-S3, so they read like memory.

use esp_hal::peripherals::MMU_TABLE;
use esp_smarthome::flash_map::{PAGE_SIZE, Region, first_free_entry, plan};

/// The `ext_ram` argument of the ROM mapping call that selects flash instead of PSRAM.
const ACCESS_FLASH: u32 = 0;

unsafe extern "C" {
    fn Cache_Suspend_DCache();

    fn Cache_Resume_DCache(param: u32);

    /// Maps `num` pages of `ext_ram` memory at `paddr` to `vaddr` on the data bus.
    ///
    /// `psize` is the page size in KiB, `fixed` is 0 for consecutive physical pages.
    fn Cache_Dbus_MMU_Set(
        ext_ram: u32,
        vaddr: u32,
        paddr: u32,
        psize: u32,
        num: u32,
        fixed: u32,
    ) -> i32;

    fn Cache_Invalidate_Addr(addr: u32, size: u32);
}

/// Maps whole `partitions` of flash into the address space and returns their bytes.
///
/// The partitions are placed back to back after the last MMU page that is in use, the
/// same way `esp-hal` places PSRAM. Bytes read through the returned slices go through the
/// data cache, so they need no copy into RAM, and each slice starts on a 64 KiB boundary.
///
/// # Panics
///
/// Panics when a partition offset is not a multiple of 64 KiB, when the partitions do not
/// fit in the pages after the firmware image and PSRAM, or when the ROM refuses a mapping.
///
/// # Safety
///
/// - Call it at most once, after `heap::init` has mapped PSRAM. The pages are taken after
///   the last one in use, so a call before PSRAM is mapped would let PSRAM overlap them.
/// - The mapped partitions must never be written or erased while the program runs,
///   because a cached read would then return stale bytes.
/// - Nothing else may map virtual pages after this call.
#[esp_hal::ram]
pub unsafe fn map_partitions<const N: usize>(partitions: [Region; N]) -> [&'static [u8]; N] {
    let entries = MMU_TABLE::regs().entry_iter().count();
    // The firmware image and PSRAM map their pages from entry 0. The final entry belongs to
    // the bootloader and is skipped.
    let first_free = first_free_entry(entries, |entry| {
        !MMU_TABLE::regs().entry(entry).read().invalid().bit()
    });
    let windows = plan(first_free, entries, partitions).unwrap_or_else(|error| panic!("{error}"));

    // The suspended cache cannot read flash, so the code between the calls below touches
    // only values that are already in RAM.
    let mut results = [0_i32; N];
    let mut index = 0;
    #[expect(
        clippy::semicolon_outside_block,
        reason = "the last call returns nothing, so clippy::semicolon_if_nothing_returned wants the semicolon inside"
    )]
    // SAFETY: the ROM functions only touch the cache and the MMU, and the arguments describe
    // free entries and page-aligned flash offsets, as `plan` checked.
    unsafe {
        Cache_Suspend_DCache();
        while index < N {
            let window = &windows[index];
            results[index] = Cache_Dbus_MMU_Set(
                ACCESS_FLASH,
                window.vaddr,
                window.offset,
                64,
                window.pages,
                0,
            );
            index += 1;
        }
        Cache_Resume_DCache(0);
    }
    // Panic after the cache is back, since the panic handler reads flash.
    assert!(
        results.iter().all(|&result| result == 0),
        "mapping the partitions into the data bus failed"
    );

    windows.map(|window| {
        // SAFETY: the range was just mapped and nothing cached it before, and the caller
        // keeps the partitions unchanged for the rest of the run.
        unsafe {
            Cache_Invalidate_Addr(window.vaddr, window.pages * PAGE_SIZE);
            core::slice::from_raw_parts(window.vaddr as *const u8, window.len as usize)
        }
    })
}
