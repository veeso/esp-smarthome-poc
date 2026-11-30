//! Filters the microphone audio before speech detection.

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
    ///
    /// # Examples
    ///
    /// ```
    /// use esp_smarthome::voice_input::high_pass::HighPass;
    ///
    /// let mut pcm = [-3_000; 16_000];
    /// HighPass::new().process(&mut pcm);
    /// assert!(pcm[8_000..].iter().all(|sample: &i16| sample.abs() <= 1));
    /// ```
    #[must_use]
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

#[cfg(test)]
mod tests {
    extern crate std;

    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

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
}
