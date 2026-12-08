//! Converts audio between 16-bit PCM and the I²S frames of the microphone and
//! the speaker.

/// Bytes of one stereo frame: two 32-bit slots, left then right.
pub const FRAME_BYTES: usize = 8;

/// Writes the top 16 bits of each left word of `raw` into `out`.
///
/// The words are little-endian. Returns the samples written, which is the
/// number of whole frames of `raw` or the length of `out`, whichever is less.
pub fn left_slot_to_pcm16(raw: &[u8], out: &mut [i16]) -> usize {
    let mut written = 0;
    for (sample, frame) in out.iter_mut().zip(raw.as_chunks::<FRAME_BYTES>().0) {
        // The upper half of the little-endian left word.
        *sample = i16::from_le_bytes([frame[2], frame[3]]);
        written += 1;
    }
    written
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
/// Returns `true` when `out` is full, or `false` if `source` runs dry first.
/// On `false`, a prefix of `out` may already have been overwritten, and
/// `source` may have consumed bytes from an incomplete frame as well as complete
/// frames. If partial updates are unacceptable, ensure `source` has at least
/// one complete frame per output sample before calling.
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

/// Silent frames after `frames` frames of lead and speech, at least
/// `min_tail`, so that the whole stream is a multiple of `chunk_frames`.
///
/// The DMA sends only whole descriptors, so the padding makes sure that the
/// last frames are played. `chunk_frames` must not be 0.
#[cfg(any(test, esp32s3))]
#[must_use]
pub(crate) const fn aligned_tail(frames: usize, min_tail: usize, chunk_frames: usize) -> usize {
    let partial = (frames + min_tail) % chunk_frames;
    if partial == 0 {
        min_tail
    } else {
        min_tail + chunk_frames - partial
    }
}

/// The frames of a piece of speech, with silence before and after it.
///
/// The speech is in the left slot of each frame, and the right slot is zero.
#[cfg(any(test, esp32s3))]
#[derive(Debug)]
pub(crate) struct SpeechFrames<'a> {
    pcm: &'a [i16],
    /// Silent frames before the speech.
    lead: usize,
    /// Silent frames after the speech.
    tail: usize,
    /// Bits by which each left word is shifted down.
    shift: u32,
    /// Frames written so far.
    position: usize,
}

#[cfg(any(test, esp32s3))]
impl<'a> SpeechFrames<'a> {
    /// The frames of `pcm` between `lead_samples` and `tail_samples` of silence.
    ///
    /// Each step of `shift` halves the amplitude. It must be below 32.
    #[must_use]
    pub(crate) const fn new(
        pcm: &'a [i16],
        lead_samples: usize,
        tail_samples: usize,
        shift: u32,
    ) -> Self {
        Self {
            pcm,
            lead: lead_samples,
            tail: tail_samples,
            shift,
            position: 0,
        }
    }

    /// Writes the next whole frames into `out` and returns the bytes written.
    ///
    /// The words are little-endian. Bytes of `out` past the last frame stay
    /// as they are. Returns 0 once finished, or if `out` is smaller than
    /// [`FRAME_BYTES`].
    pub(crate) fn fill(&mut self, out: &mut [u8]) -> usize {
        let (frames, _) = out.as_chunks_mut::<FRAME_BYTES>();
        let count = frames.len().min(self.len() - self.position);
        for frame in &mut frames[..count] {
            // The sample takes the top 16 bits of the slot before the shift.
            let left = (i32::from(self.sample(self.position)) << 16) >> self.shift;
            frame[..4].copy_from_slice(&left.to_le_bytes());
            frame[4..].fill(0);
            self.position += 1;
        }
        count * FRAME_BYTES
    }

    /// Whether every frame has been written.
    #[must_use]
    pub(crate) const fn is_finished(&self) -> bool {
        self.position == self.len()
    }

    /// Frames of the whole stream.
    const fn len(&self) -> usize {
        self.lead + self.pcm.len() + self.tail
    }

    /// The sample of the frame at `position`, zero in the silent parts.
    fn sample(&self, position: usize) -> i16 {
        position
            .checked_sub(self.lead)
            .and_then(|index| self.pcm.get(index))
            .copied()
            .unwrap_or(0)
    }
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
        let raw = [frame(0x0001_0000, 0), frame(0x0002_0000, 0)].concat();
        // The second case splits the final frame across two parts and leaves
        // it short even though its left slot is complete.
        for lengths in [vec![8], vec![11, 3]] {
            let bytes = lengths.iter().sum::<usize>();
            let mut source = Parts {
                bytes: &raw[..bytes],
                lengths,
            };
            let mut out = [7i16; 2];
            assert!(!read_frames(&mut source, &mut out), "{bytes} input bytes");
            assert_eq!(out, [1, 7], "{bytes} input bytes");
        }
    }

    fn words(bytes: &[u8]) -> Vec<(i32, i32)> {
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|f| {
                (
                    i32::from_le_bytes(f[..4].try_into().unwrap()),
                    i32::from_le_bytes(f[4..].try_into().unwrap()),
                )
            })
            .collect()
    }

    #[test]
    fn should_shift_signed_samples_into_the_left_slot() {
        let cases = [
            (
                0,
                [i16::MAX, i16::MIN, 1, -1].as_slice(),
                [
                    (0x7FFF_0000, 0),
                    (i32::MIN, 0),
                    (0x0001_0000, 0),
                    (-0x0001_0000, 0),
                ]
                .as_slice(),
                32,
            ),
            (
                1,
                [0x4000, -0x4000].as_slice(),
                [(0x2000_0000, 0), (-0x2000_0000, 0)].as_slice(),
                16,
            ),
        ];
        for (shift, pcm, expected, bytes) in cases {
            let mut frames = SpeechFrames::new(pcm, 0, 0, shift);
            let mut out = [0xAA; 32];
            assert_eq!(frames.fill(&mut out), bytes, "shift {shift}");
            assert_eq!(words(&out[..bytes]), expected, "shift {shift}");
            assert!(frames.is_finished(), "shift {shift}");
        }
    }

    #[test]
    fn should_surround_the_speech_with_silence() {
        let mut frames = SpeechFrames::new(&[5], 2, 3, 0);
        let mut out = [0xAAu8; 48];
        assert_eq!(frames.fill(&mut out), 48);
        let left: Vec<i32> = words(&out).into_iter().map(|(l, _)| l).collect();
        assert_eq!(left, [0, 0, 5 << 16, 0, 0, 0]);
        assert!(frames.is_finished());
    }

    #[test]
    fn should_pad_the_tail_to_a_whole_chunk() {
        assert_eq!(aligned_tail(1_320, 1_600, 500), 1_680);
        assert_eq!(aligned_tail(400, 100, 500), 100);
        assert_eq!(aligned_tail(0, 0, 500), 0);
    }

    #[test]
    fn should_write_only_whole_frames_across_calls() {
        let mut frames = SpeechFrames::new(&[1, 2, 3], 0, 0, 0);
        let mut short = [0xAA; 7];
        assert_eq!(frames.fill(&mut short), 0);
        assert_eq!(short, [0xAA; 7]);

        let mut first = [0xAA; 13];
        assert_eq!(frames.fill(&mut first), 8);
        assert_eq!(words(&first[..8]), [(1 << 16, 0)]);
        assert_eq!(first[8..], [0xAA; 5]);
        assert!(!frames.is_finished());
        let mut rest = [0xAA; 64];
        assert_eq!(frames.fill(&mut rest), 16);
        assert_eq!(words(&rest[..16]), [(2 << 16, 0), (3 << 16, 0)]);
        assert_eq!(rest[16..], [0xAA; 48]);
        assert!(frames.is_finished());
        rest.fill(0xAA);
        assert_eq!(frames.fill(&mut rest), 0);
        assert_eq!(rest, [0xAA; 64]);
    }
}
