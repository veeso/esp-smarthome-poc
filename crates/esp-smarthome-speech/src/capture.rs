//! Audio format, detector thresholds and clip sizes for the INMP441.

use esp_smarthome::voice_input::command_capture::COMMAND_MAX_MS;
use esp_smarthome::voice_input::wake_detector::WAKE_MAX_MS;
use oido::{BLOCK_SAMPLES, PREROLL_SAMPLES, SegmenterConfig};

// The microphone driver and speech engine must agree on the audio format.
const _: () = assert!(esp_smarthome_hw::BLOCK_SAMPLES == BLOCK_SAMPLES);
const _: () = assert!(
    esp_smarthome_hw::SAMPLE_RATE_HZ == oido::SAMPLE_RATE_HZ,
    "the microphone driver and Oído must use the same sample rate"
);

/// Samples per millisecond of 16 kHz audio.
const SAMPLES_PER_MS: usize = 16;

/// Samples of the longest wake clip, with the audio before the onset.
pub const WAKE_CAPACITY: usize = utterance_capacity(WAKE_MAX_MS);

/// Samples of the longest command, with the audio before the onset.
pub const COMMAND_CAPACITY: usize = utterance_capacity(COMMAND_MAX_MS);

/// Samples of the pre-roll and of `millis` of speech.
#[expect(
    clippy::cast_possible_truncation,
    reason = "both clip lengths are far below 2^32 milliseconds"
)]
const fn utterance_capacity(millis: u64) -> usize {
    PREROLL_SAMPLES + SAMPLES_PER_MS * millis as usize
}

/// Thresholds of the speech detector, stricter than those of the C engine.
///
/// Measured on recordings of the INMP441 in a room: its filtered noise wavers
/// by about 5 dB and has clicks of 13 dB. Speech starts 12 dB over the noise
/// floor, so that such clicks start no utterance, and goes on while 7 dB over
/// it, so that the noise does not hold the utterance open.
///
/// In a quiet room the noise sits at about -62 dBFS with clicks up to
/// -45 dBFS, while speech at arm's length peaks at -34 to -28 dBFS. The ratios
/// alone then let the noise start speech and hold it for seconds, so speech
/// must also start above -45 dBFS and stay above -50 dBFS.
pub const SEGMENTER_CONFIG: SegmenterConfig = SegmenterConfig {
    start_ratio: 16.0,
    stay_ratio: 5.0,
    start_energy: 3.162e-5,
    stay_energy: 1e-5,
};

/// Longest wait for a block, which arrives every 20 ms.
pub const READ_TIMEOUT_MS: u64 = 200;

/// Longest wait for the microphone to start, which takes about 300 ms.
pub const START_TIMEOUT_MS: u64 = 1_000;
