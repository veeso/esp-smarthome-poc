//! Host latency of the microphone demo's decoder on the pinned 16 kHz clips.

use std::time::Instant;

use oido::{BeamConfig, Decoding, LanguageModel, Model, Transcriber};

#[test]
#[ignore = "run in release mode on an idle host"]
fn transcription_latency() {
    let model = Model::parse(oido_reference::model_blob()).unwrap();
    let lm = LanguageModel::parse(oido_reference::lm_blob()).unwrap();
    let mut transcriber = Transcriber::new(
        &model,
        Decoding::Beam {
            language_model: Some(&lm),
            config: BeamConfig::default(),
        },
    )
    .unwrap();
    for name in ["b05", "b14", "b16"] {
        let pcm = oido_reference::clip(name);
        let expected = transcriber.transcribe(&pcm).unwrap();
        let mut times = [0; 7];
        for time in &mut times {
            let start = Instant::now();
            let text = transcriber.transcribe(&pcm).unwrap();
            *time = start.elapsed().as_micros();
            assert_eq!(text, expected);
        }
        times.sort_unstable();
        eprintln!(
            "{name}: {median} µs (median of 7); {expected}",
            median = times[3]
        );
    }
}
