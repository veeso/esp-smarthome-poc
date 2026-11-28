//! Kernels on the vector unit (PIE) of the ESP32-S3.

// Ported from esp32/components/tinyasr/kernels.c:493-557 at commit
// c8d60325ba8bffd4bad65a9ac63c713ee64d1aae, without the zero-overhead loop.
// The compiler may hold a loop of its own in the loop registers, which an
// inline `loopnez` would overwrite.

#[cfg(target_feature = "esp32s3ops")]
use core::arch::asm;

/// Bit of the vector unit, coprocessor 3, in the `CPENABLE` register.
#[cfg(target_feature = "esp32s3ops")]
const CP3: u32 = 1 << 3;

/// Inputs that one pass may sum: the 20-bit lanes of the accumulator hold
/// `512 * 127 * 8 < 2^19` without overflow.
#[cfg(target_feature = "esp32s3ops")]
pub(crate) const PASS_INPUTS: usize = 512;

/// Lets this core run the vector instructions.
///
/// Interrupt handlers save and restore `CPENABLE`, so the bit stays set.
#[cfg(target_feature = "esp32s3ops")]
pub(crate) fn enable() {
    let mut enabled: u32;
    // SAFETY: reading and writing `CPENABLE` only gates coprocessor
    // instructions, and `rsync` waits until the write takes effect.
    unsafe {
        asm!("rsr.cpenable {0}", out(reg) enabled, options(nomem, nostack));
        enabled |= CP3;
        asm!("wsr.cpenable {0}", "rsync", in(reg) enabled, options(nomem, nostack));
    }
}

/// Adds `x · tile[k]` over `k` to the 16 sums of `acc`.
///
/// `tile` holds `x.len()` rows of 16 weights, one per output, and 16 bytes
/// beyond them that are read but not used.
///
/// # Panics
///
/// Panics when `x` is longer than [`PASS_INPUTS`] or not a non-empty multiple
/// of 16, when `tile` is too short, or when either is not 16-byte aligned.
/// [`enable`] must have run on this core.
#[cfg(target_feature = "esp32s3ops")]
pub(crate) fn dot_tile_pass(tile: &[i8], x: &[i8], acc: &mut [i32; 16]) {
    let groups = x.len() / 16;
    assert!(
        groups > 0 && x.len() == groups * 16 && x.len() <= PASS_INPUTS,
        "a pass takes up to {PASS_INPUTS} inputs in groups of 16, not {len}",
        len = x.len()
    );
    assert!(tile.len() >= x.len() * 16 + 16, "the tile is too short");
    assert!(
        tile.as_ptr().addr().is_multiple_of(16) && x.as_ptr().addr().is_multiple_of(16),
        "the vector loads need 16-byte alignment"
    );

    let mut dump = QaccDump([0; 16]);
    #[expect(
        clippy::semicolon_if_nothing_returned,
        reason = "`semicolon_outside_block` wants the semicolon after the block"
    )]
    // SAFETY: the loads stay within `x` and `tile`, which the assertions
    // checked, at the alignment that they need. The stores fill the 64 bytes
    // of `dump`. The compiler uses neither the Q registers nor the
    // accumulator, so clobbering them breaks nothing.
    unsafe {
        asm!(
            "ee.zero.qacc",
            "ee.vld.128.ip q0, {w}, 16",
            "2:",
            "ee.vld.128.ip q7, {x}, 16",
            "ee.vsmulas.s8.qacc.ld.incp q1, {w}, q0, q7, 0",
            "ee.vsmulas.s8.qacc.ld.incp q0, {w}, q1, q7, 1",
            "ee.vsmulas.s8.qacc.ld.incp q1, {w}, q0, q7, 2",
            "ee.vsmulas.s8.qacc.ld.incp q0, {w}, q1, q7, 3",
            "ee.vsmulas.s8.qacc.ld.incp q1, {w}, q0, q7, 4",
            "ee.vsmulas.s8.qacc.ld.incp q0, {w}, q1, q7, 5",
            "ee.vsmulas.s8.qacc.ld.incp q1, {w}, q0, q7, 6",
            "ee.vsmulas.s8.qacc.ld.incp q0, {w}, q1, q7, 7",
            "ee.vsmulas.s8.qacc.ld.incp q1, {w}, q0, q7, 8",
            "ee.vsmulas.s8.qacc.ld.incp q0, {w}, q1, q7, 9",
            "ee.vsmulas.s8.qacc.ld.incp q1, {w}, q0, q7, 10",
            "ee.vsmulas.s8.qacc.ld.incp q0, {w}, q1, q7, 11",
            "ee.vsmulas.s8.qacc.ld.incp q1, {w}, q0, q7, 12",
            "ee.vsmulas.s8.qacc.ld.incp q0, {w}, q1, q7, 13",
            "ee.vsmulas.s8.qacc.ld.incp q1, {w}, q0, q7, 14",
            "ee.vsmulas.s8.qacc.ld.incp q0, {w}, q1, q7, 15",
            "addi {n}, {n}, -1",
            "bnez {n}, 2b",
            "ee.st.qacc_l.l.128.ip {o}, 16",
            "ee.st.qacc_l.h.32.ip {o}, 16",
            "ee.st.qacc_h.l.128.ip {o}, 16",
            "ee.st.qacc_h.h.32.ip {o}, 16",
            w = inout(reg) tile.as_ptr() => _,
            x = inout(reg) x.as_ptr() => _,
            n = inout(reg) groups => _,
            o = inout(reg) dump.0.as_mut_ptr() => _,
            options(nostack),
        )
    };
    for (half, sums) in acc.chunks_exact_mut(8).enumerate() {
        let words = &dump.0[8 * half..][..5];
        for (lane, sum) in sums.iter_mut().enumerate() {
            *sum += lane_20(words, lane);
        }
    }
}

/// The dot product of `a` and `b`, two slices of the same length.
///
/// # Panics
///
/// Panics when the lengths differ or are not a non-empty multiple of 16, or
/// when either slice is not 16-byte aligned. [`enable`] must have run on this
/// core.
#[cfg(target_feature = "esp32s3ops")]
pub(crate) fn dot(a: &[i8], b: &[i8]) -> i32 {
    let groups = a.len() / 16;
    assert!(
        groups > 0 && a.len() == groups * 16 && b.len() == a.len(),
        "the dot product takes equal lengths in groups of 16, not {a_len} and {b_len}",
        a_len = a.len(),
        b_len = b.len()
    );
    assert!(
        a.as_ptr().addr().is_multiple_of(16) && b.as_ptr().addr().is_multiple_of(16),
        "the vector loads need 16-byte alignment"
    );
    let sum: i32;
    #[expect(
        clippy::semicolon_if_nothing_returned,
        reason = "`semicolon_outside_block` wants the semicolon after the block"
    )]
    // SAFETY: the loads stay within `a` and `b`, which the assertions checked,
    // at the alignment that they need. The compiler uses neither the Q
    // registers nor the accumulator, so clobbering them breaks nothing. The
    // sum of at most 2^26 products of int8 fits the 40-bit accumulator; the
    // callers' sums fit in 32 bits, which is all that is read back.
    unsafe {
        asm!(
            "ee.zero.accx",
            "2:",
            "ee.vld.128.ip q0, {a}, 16",
            "ee.vld.128.ip q1, {b}, 16",
            "ee.vmulas.s8.accx q0, q1",
            "addi {n}, {n}, -1",
            "bnez {n}, 2b",
            "rur.accx_0 {n}",
            a = inout(reg) a.as_ptr() => _,
            b = inout(reg) b.as_ptr() => _,
            n = inout(reg) groups => sum,
            options(nostack, readonly),
        )
    };
    sum
}

/// The accumulator as stored: lanes 0 to 7 in the first 20 bytes, lanes 8 to
/// 15 in the 20 bytes from byte 32.
#[cfg(target_feature = "esp32s3ops")]
#[repr(C, align(16))]
struct QaccDump([u32; 16]);

/// Lane `lane` of eight 20-bit two's complement lanes packed in `words`.
#[cfg(any(test, target_feature = "esp32s3ops"))]
#[expect(
    clippy::cast_possible_wrap,
    reason = "the shifts reinterpret the top bits as the sign"
)]
fn lane_20(words: &[u32], lane: usize) -> i32 {
    let bit = 20 * lane;
    let (word, shift) = (bit / 32, bit % 32);
    let low = words[word] >> shift;
    let bits = if shift > 12 {
        low | (words[word + 1] << (32 - shift))
    } else {
        low
    };
    ((bits << 12) as i32) >> 12
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Packs eight 20-bit lanes little-endian into five words.
    fn pack(lanes: [i32; 8]) -> [u32; 5] {
        let mut words = [0u32; 5];
        for (lane, &value) in lanes.iter().enumerate() {
            for bit in 0..20 {
                let set = (value.cast_unsigned() >> bit) & 1;
                let at = 20 * lane + bit;
                words[at / 32] |= set << (at % 32);
            }
        }
        words
    }

    #[test]
    fn should_unpack_every_lane_with_its_sign() {
        let lanes = [1, -1, 0x7_FFFF, -0x8_0000, 12_345, -54_321, 0, -2];
        let words = pack(lanes);
        let unpacked: [i32; 8] = core::array::from_fn(|lane| lane_20(&words, lane));
        assert_eq!(unpacked, lanes);
    }
}
