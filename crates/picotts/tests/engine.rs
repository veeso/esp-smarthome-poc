//! Loads the bundled voice into the PicoTTS engine.

use picotts::{Engine, Error, en_us};

#[test]
fn should_reject_a_misaligned_resource() {
    let shifted = &en_us::TEXT_ANALYSIS.0[1..];
    // SAFETY: `new` rejects a misaligned resource before reading it.
    let result = unsafe { Engine::new(shifted, &en_us::SIGNAL_GENERATION.0) };
    assert_eq!(result.err(), Some(Error::Misaligned));
}

#[test]
fn should_reject_a_truncated_resource() {
    let truncated = &en_us::SIGNAL_GENERATION.0[..1_024];
    // SAFETY: the text analysis resource is genuine lingware, and the loader
    // rejects the truncated one because its declared data length exceeds the
    // 1 KiB slice, before it reads the data.
    let result = unsafe { Engine::new(&en_us::TEXT_ANALYSIS.0, truncated) };
    assert!(matches!(result, Err(Error::Status(_))));
}

#[test]
fn should_reject_a_resource_without_the_svox_header() {
    static ZEROS: &picotts::Aligned<[u8]> = &picotts::Aligned([0; 64]);
    // SAFETY: the loader rejects the zeros because they lack the SVOX marker,
    // before it reads further.
    let result = unsafe { Engine::new(&ZEROS.0, &en_us::SIGNAL_GENERATION.0) };
    assert!(matches!(result, Err(Error::Status(_))));
}

#[test]
fn should_load_again_after_a_drop() {
    drop(Engine::en_us().expect("first load"));
    Engine::en_us().expect("second load");
}

fn peak(pcm: &[i16]) -> u16 {
    pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0)
}

#[test]
fn should_synthesize_speech_from_text() {
    let mut engine = Engine::en_us().expect("voice");
    let mut pcm = Vec::new();
    engine
        .synthesize("Hello world.", &mut pcm)
        .expect("synthesis");
    // Between 0.4 s and 3 s of audible 16 kHz speech.
    assert!(
        (6_400..48_000).contains(&pcm.len()),
        "{len}",
        len = pcm.len()
    );
    assert!(peak(&pcm) > 1_000, "{peak}", peak = peak(&pcm));
}

#[test]
fn should_give_the_same_samples_for_the_same_text() {
    let mut engine = Engine::en_us().expect("voice");
    let (mut first, mut second) = (Vec::new(), Vec::new());
    engine
        .synthesize("The lamp is on.", &mut first)
        .expect("first");
    engine
        .synthesize("The lamp is on.", &mut second)
        .expect("second");
    assert_eq!(first, second);
}

#[test]
fn should_append_to_the_output() {
    let mut engine = Engine::en_us().expect("voice");
    let mut pcm = vec![7i16; 3];
    engine.synthesize("Hi.", &mut pcm).expect("synthesis");
    assert_eq!(&pcm[..3], &[7, 7, 7]);
    assert!(pcm.len() > 3);
}

#[test]
fn should_produce_no_speech_for_empty_text() {
    let mut engine = Engine::en_us().expect("voice");
    let mut pcm = Vec::new();
    engine.synthesize("", &mut pcm).expect("synthesis");
    assert!(peak(&pcm) < 1_000, "{peak}", peak = peak(&pcm));
}

#[test]
fn should_reject_text_with_a_nul_byte() {
    let mut engine = Engine::en_us().expect("voice");
    let mut pcm = Vec::new();
    assert_eq!(
        engine.synthesize("on\0off", &mut pcm),
        Err(Error::InvalidText)
    );
    assert_eq!(pcm, [] as [i16; 0]);
    engine.synthesize("Hi.", &mut pcm).expect("still usable");
}

/// `" (C) SVOX AG "` with every byte lowered by 0x20, as resources start.
const SVOX_MARKER: [u8; 13] = [
    0x00, 0x08, 0x23, 0x09, 0x00, 0x33, 0x36, 0x2F, 0x38, 0x00, 0x21, 0x27, 0x00,
];

/// `PICO_EXC_FILE_CORRUPT`, the status of PicoTTS for a malformed resource.
const PICO_EXC_FILE_CORRUPT: i32 = -42;

/// Builds a 24-byte resource: the marker, a header of `header_len` zero bytes
/// (no header fields), the data length `data_len`, then zeros.
const fn resource(header_len: u8, data_len: u8) -> [u8; 24] {
    let mut raw = [0; 24];
    let mut i = 0;
    while i < SVOX_MARKER.len() {
        raw[i] = SVOX_MARKER[i];
        i += 1;
    }
    raw[13] = header_len;
    raw[15 + header_len as usize] = data_len;
    raw
}

#[test]
fn should_reject_a_resource_without_data() {
    // One header byte puts the data area at byte 20, a multiple of 4.
    static EMPTY: &picotts::Aligned<[u8]> = &picotts::Aligned(resource(1, 0));
    // SAFETY: the loader rejects the empty data area after checking the
    // outer header, before it reads the data.
    let result = unsafe { Engine::new(&EMPTY.0, &en_us::SIGNAL_GENERATION.0) };
    assert_eq!(result.err(), Some(Error::Status(PICO_EXC_FILE_CORRUPT)));
}

#[test]
fn should_reject_a_resource_with_misaligned_data() {
    // An empty header puts the data area at byte 19.
    static SHIFTED: &picotts::Aligned<[u8]> = &picotts::Aligned(resource(0, 1));
    // SAFETY: the loader rejects the misaligned data area after checking
    // the outer header, before it reads the data.
    let result = unsafe { Engine::new(&SHIFTED.0, &en_us::SIGNAL_GENERATION.0) };
    assert_eq!(result.err(), Some(Error::Status(PICO_EXC_FILE_CORRUPT)));
}

#[test]
fn should_speak_a_pitch_level_that_overflows() {
    let mut engine = Engine::en_us().expect("voice");
    let mut pcm = Vec::new();
    engine
        .synthesize(
            r#"<pitch level="99999999999999999999999">Hello.</pitch>"#,
            &mut pcm,
        )
        .expect("synthesis");
}

#[test]
fn should_speak_all_of_a_text_longer_than_the_input_buffer() {
    const SENTENCE: &str = "The lamp is on. ";
    const REPEATS: usize = 40;
    let mut engine = Engine::en_us().expect("voice");
    let (mut single, mut long) = (Vec::new(), Vec::new());
    engine.synthesize(SENTENCE, &mut single).expect("single");
    let text = SENTENCE.repeat(REPEATS);
    // Well past `PICODATA_BUFSIZE_TEXT`, the 260-byte text buffer of PicoTTS.
    assert!(text.len() > 2 * 260);
    engine.synthesize(&text, &mut long).expect("long");
    assert!(
        long.len() >= (REPEATS - 1) * single.len(),
        "{long} samples for {REPEATS} times {single}",
        long = long.len(),
        single = single.len()
    );
}
