//! Converts the I²S frames of the microphone to 16-bit PCM.

/// Bytes of one stereo frame: two 32-bit slots, left then right.
pub const FRAME_BYTES: usize = 8;

/// Writes the top 16 bits of each left word of `raw` into `out`.
///
/// The words are little-endian. Returns the samples written, which is the
/// number of whole frames of `raw` or the length of `out`, whichever is less.
pub fn left_slot_to_pcm16(raw: &[u8], out: &mut [i16]) -> usize {
    let mut written = 0;
    for (sample, frame) in out.iter_mut().zip(raw.chunks_exact(FRAME_BYTES)) {
        // The upper half of the little-endian left word.
        *sample = i16::from_le_bytes([frame[2], frame[3]]);
        written += 1;
    }
    written
}

/// A second-order Butterworth high-pass filter at 100 Hz for 16 kHz audio.
///
/// It removes the offset and the rumble of the microphone, which lie below
/// the voice. Left in, they waver enough to look like speech to the segmenter
/// and hold utterances open.
#[derive(Clone, Copy, Debug, Default)]
pub struct HighPass {
    /// State of the transposed direct form II.
    s1: f32,
    s2: f32,
}

impl HighPass {
    /// Feed-forward coefficients: `b0`, `b1 = -2 * b0`, and `b2 = b0`.
    const B0: f32 = 0.972_613_9;
    const B1: f32 = -1.945_227_8;
    /// Feedback coefficients `a1` and `a2`, normalized by `a0`.
    const A1: f32 = -1.944_477_7;
    const A2: f32 = 0.945_978;

    /// A filter at rest.
    pub const fn new() -> Self {
        Self { s1: 0.0, s2: 0.0 }
    }

    /// Forgets the past input, as for a fresh capture.
    pub const fn reset(&mut self) {
        *self = Self::new();
    }

    /// Filters `pcm` in place, saturating at the limits of 16 bits.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the conversion saturates, which is the intended clipping"
    )]
    pub fn process(&mut self, pcm: &mut [i16]) {
        for sample in pcm {
            let x = f32::from(*sample);
            let y = Self::B0 * x + self.s1;
            self.s1 = Self::B1 * x - Self::A1 * y + self.s2;
            self.s2 = Self::B0 * x - Self::A2 * y;
            *sample = y as i16;
        }
    }
}

/// A stream of bytes that is handed out in contiguous parts, like a DMA buffer.
pub trait Chunks {
    /// The next contiguous part, empty when there is no data.
    fn peek(&mut self) -> &[u8];

    /// Drops the first `bytes` bytes.
    fn consume(&mut self, bytes: usize);
}

/// Fills `out` from `source`, which may split a frame between two parts.
///
/// Returns `false` when `source` runs dry.
pub fn read_frames(source: &mut impl Chunks, out: &mut [i16]) -> bool {
    let mut filled = 0;
    while filled < out.len() {
        let whole = left_slot_to_pcm16(source.peek(), &mut out[filled..]);
        if whole > 0 {
            source.consume(whole * FRAME_BYTES);
            filled += whole;
            continue;
        }
        // The part ends inside a frame: gather the bytes of that frame.
        let mut frame = [0; FRAME_BYTES];
        let mut have = 0;
        while have < FRAME_BYTES {
            let part = source.peek();
            let take = part.len().min(FRAME_BYTES - have);
            if take == 0 {
                return false;
            }
            frame[have..have + take].copy_from_slice(&part[..take]);
            source.consume(take);
            have += take;
        }
        filled += left_slot_to_pcm16(&frame, &mut out[filled..]);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(left: u32, right: u32) -> [u8; 8] {
        let mut f = [0u8; 8];
        f[..4].copy_from_slice(&left.to_le_bytes());
        f[4..].copy_from_slice(&right.to_le_bytes());
        f
    }

    #[test]
    fn should_take_the_top_16_bits_of_the_left_slot() {
        let raw: Vec<u8> = [
            frame(0x7FFF_FF00, 0x1234_5678),
            frame(0x8000_0000, 0),
            frame(0x0001_0000, 0),
            frame(0xFFFF_0000, 0x7FFF_0000),
            frame(0x0000_FF00, 0),
        ]
        .concat();
        let mut out = [0i16; 5];
        assert_eq!(left_slot_to_pcm16(&raw, &mut out), 5);
        assert_eq!(out, [32_767, -32_768, 1, -1, 0]);
    }

    #[test]
    fn should_ignore_a_trailing_partial_frame() {
        let mut raw = frame(0x0002_0000, 0).to_vec();
        raw.extend_from_slice(&[0xFF; 7]);
        let mut out = [0i16; 4];
        assert_eq!(left_slot_to_pcm16(&raw, &mut out), 1);
        assert_eq!(out[0], 2);
    }

    #[test]
    fn should_stop_when_the_output_is_full() {
        let raw = [
            frame(0x0001_0000, 0),
            frame(0x0002_0000, 0),
            frame(0x0003_0000, 0),
        ]
        .concat();
        let mut out = [0i16; 2];
        assert_eq!(left_slot_to_pcm16(&raw, &mut out), 2);
        assert_eq!(out, [1, 2]);
    }

    #[test]
    fn should_write_nothing_for_empty_input() {
        let mut out = [7i16; 2];
        assert_eq!(left_slot_to_pcm16(&[], &mut out), 0);
        assert_eq!(out, [7, 7]);
    }

    /// Gain of `filter` for a sine of `hertz`, in decibels, once settled.
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "the sample index stays below 2^24 and the sine within 16 bits"
    )]
    fn gain_db(filter: &mut HighPass, hertz: f32) -> f32 {
        let amplitude = 8_000.0;
        let mut pcm: Vec<i16> = (0..16_000)
            .map(|n| {
                let phase = core::f32::consts::TAU * hertz * n as f32 / 16_000.0;
                (amplitude * phase.sin()) as i16
            })
            .collect();
        filter.process(&mut pcm);
        let settled = &pcm[8_000..];
        let peak = settled.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        20.0 * (f32::from(peak) / amplitude).log10()
    }

    #[test]
    fn should_remove_a_constant_offset() {
        let mut filter = HighPass::new();
        let mut pcm = vec![-3_000i16; 16_000];
        filter.process(&mut pcm);
        assert!(
            pcm[8_000..].iter().all(|s| s.abs() <= 1),
            "{tail:?}",
            tail = &pcm[15_990..]
        );
    }

    #[test]
    fn should_cut_rumble_and_pass_speech() {
        let mut filter = HighPass::new();
        assert!(gain_db(&mut filter, 30.0) < -18.0);
        let mut filter = HighPass::new();
        assert!(gain_db(&mut filter, 50.0) < -10.0);
        for hertz in [300.0, 1_000.0, 4_000.0] {
            let mut filter = HighPass::new();
            let gain = gain_db(&mut filter, hertz);
            assert!(gain.abs() < 0.5, "{hertz} Hz: {gain} dB");
        }
    }

    #[test]
    fn should_saturate_instead_of_wrapping() {
        let mut filter = HighPass::new();
        // A full-scale step overshoots before the filter settles.
        let mut pcm = [i16::MIN; 4]
            .into_iter()
            .chain([i16::MAX; 4])
            .collect::<Vec<_>>();
        filter.process(&mut pcm);
        assert!(pcm[4] > 0, "{pcm:?}");
    }

    #[test]
    fn should_forget_its_state_on_reset() {
        let mut filter = HighPass::new();
        let mut loud = [20_000i16; 64];
        filter.process(&mut loud);
        filter.reset();
        let mut silence = [0i16; 64];
        filter.process(&mut silence);
        assert_eq!(silence, [0; 64]);
    }

    /// Hands out `bytes` in parts of `lengths`, like DMA descriptors that close
    /// before they are full.
    struct Parts<'a> {
        bytes: &'a [u8],
        lengths: Vec<usize>,
    }

    impl Chunks for Parts<'_> {
        fn peek(&mut self) -> &[u8] {
            &self.bytes[..self.lengths.first().copied().unwrap_or(0)]
        }

        fn consume(&mut self, bytes: usize) {
            self.bytes = &self.bytes[bytes..];
            self.lengths[0] -= bytes;
            if self.lengths[0] == 0 {
                self.lengths.remove(0);
            }
        }
    }

    #[test]
    fn should_read_frames_that_are_split_between_parts() {
        let raw: Vec<u8> = (1..=6u32)
            .flat_map(|n| frame(n << 16, 0xAAAA_AAAA))
            .collect();
        // The second frame spans three parts and the fifth spans two.
        let mut source = Parts {
            bytes: &raw,
            lengths: vec![12, 2, 2, 17, 15],
        };
        let mut out = [0i16; 6];
        assert!(read_frames(&mut source, &mut out));
        assert_eq!(out, [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn should_report_a_source_that_runs_dry() {
        let raw = frame(0x0001_0000, 0);
        let mut source = Parts {
            bytes: &raw,
            lengths: vec![8],
        };
        assert!(!read_frames(&mut source, &mut [0i16; 2]));
    }
}
