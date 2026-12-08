//! Replay the pinned speech clips on the demo's two cores, without a microphone.

#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
extern crate alloc;

#[cfg(target_os = "none")]
#[path = "../src/oido_models.rs"]
mod oido_models;

#[cfg(target_os = "none")]
esp_bootloader_esp_idf::esp_app_desc!();

#[cfg(target_os = "none")]
#[esp_hal::main]
fn main() -> ! {
    use alloc::boxed::Box;
    use alloc::vec::Vec;

    use esp_backtrace as _;
    use esp_hal::clock::CpuClock;
    use esp_hal::timer::timg::TimerGroup;
    use esp_smarthome_hw::esp32s3::console;
    use esp_smarthome_speech::heap;
    use esp_smarthome_speech::second_core::SecondCore;
    use esp_smarthome_speech::speech_to_text::SpeechToText;

    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    console::init(p.USB_DEVICE, p.GPIO20, p.GPIO19, p.UART0, p.GPIO43);
    let bytes = heap::init(p.PSRAM);
    log::info!("PSRAM: {bytes} bytes");
    esp_rtos::start(TimerGroup::new(p.TIMG0).timer0);
    let worker = Box::leak(Box::new(SecondCore::start(p.CPU_CTRL)));
    let mut engine = SpeechToText::load(
        worker,
        &oido_models::ACOUSTIC_MODEL.0,
        &oido_models::LANGUAGE_MODEL.0,
    )
    .unwrap_or_else(|error| panic!("speech engine failed to load: {error}"));

    // Golden beam transcripts from the unmodified engine, not the WAV labels.
    for (name, wav, expected) in [
        (
            "b05",
            include_bytes!("../../../models/oido/clips/b05.wav").as_slice(),
            "this is best done in the spring when disturbed plants can recover",
        ),
        (
            "b14",
            include_bytes!("../../../models/oido/clips/b14.wav").as_slice(),
            "as for the ethsaurus has he returned to his submarine cavern",
        ),
        (
            "b16",
            include_bytes!("../../../models/oido/clips/b16.wav").as_slice(),
            "fort was so absorbed in business that he ignored the whole baily question and left them in other darkness",
        ),
    ] {
        // These checksum-pinned mono PCM16 fixtures have a 44-byte WAV header.
        assert_eq!(&wav[36..40], b"data");
        let pcm: Vec<_> = wav[44..]
            .chunks_exact(2)
            .map(|s| i16::from_le_bytes([s[0], s[1]]))
            .collect();
        log::info!("{name}: warm-up");
        assert_eq!(engine.transcribe(&pcm), expected, "{name} warm-up");
        log::info!("{name}: {expected:?}; starting five timed runs");
        for _ in 0..5 {
            assert_eq!(engine.transcribe(&pcm), expected, "{name}");
        }
        log::info!("{name}: {stats}", stats = esp_alloc::HEAP.stats());
    }
    log::info!("benchmark complete");
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(not(target_os = "none"))]
fn main() {
    eprintln!("Flash oido-bench with just run_mic_demo n16r8 '--example oido-bench'");
}
