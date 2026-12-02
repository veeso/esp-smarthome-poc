//! The `VoiceInput` service.
//!
//! It listens for “smart home”, records one command, sends its transcript and
//! waits for playback. While it waits for the wake phrase, it also takes timer
//! announcements from the timer service and has them spoken. Its listener
//! connects the microphone to the shared speech runtime.

#![expect(
    clippy::large_stack_frames,
    reason = "the task of `run` races the announcements against the wake phrase, which makes its poll frame 1115 bytes, and the macro hides it from a lint level on the function"
)]

mod indicator;
mod listener;

use alloc::boxed::Box;

use embassy_time::Instant;
use esp_hal::peripherals::{CPU_CTRL, FROM_CPU_INTR1};
use esp_smarthome::voice_input::VoiceInput;
use esp_smarthome::voice_input::listener::{Announcements, listen_step};
use esp_smarthome_hw::esp32s3::{Led, Mic};
use esp_smarthome_speech::microphone::Microphone;
use esp_smarthome_speech::second_core::SecondCore;
use esp_smarthome_speech::speech_to_text::SpeechToText;

use self::indicator::Indicator;
use self::listener::Listener;
use crate::channels::{ANNOUNCEMENTS, FINISHED, REPLIES, REQUESTS};
use crate::speech_models::SpeechModels;

/// The hardware that [`run`] drives.
#[derive(Debug)]
pub struct Service {
    listener: Listener,
    indicator: Indicator,
}

impl Service {
    /// Starts the second core, loads the speech models and sets up the capture.
    ///
    /// The service lives as long as the program, so call this once, after the
    /// heaps are set up and the scheduler runs.
    ///
    /// # Panics
    ///
    /// Panics when called a second time, or when a model fails to load.
    #[expect(
        clippy::large_stack_frames,
        reason = "one-time driver setup uses the main core stack"
    )]
    pub fn new(
        mic: Mic,
        led: Led,
        cpu_control: CPU_CTRL<'static>,
        int1: FROM_CPU_INTR1<'static>,
        models: SpeechModels,
    ) -> &'static mut Self {
        let second_core: &'static SecondCore =
            Box::leak(Box::new(SecondCore::start(cpu_control, int1)));
        let stt = SpeechToText::load(second_core, models.acoustic, models.language).unwrap_or_else(
            |error| {
                if error.is_fixed_by_flashing() {
                    panic!("{error}; write the models and the firmware with `just run`")
                }
                panic!("speech engine failed to load: {error}")
            },
        );
        let microphone = Microphone::new(mic);
        Box::leak(Box::new(Self {
            listener: Listener::new(microphone, stt),
            indicator: Indicator::new(led),
        }))
    }
}

/// Listens for the wake phrase and the commands, and sends them as requests.
///
/// It also forwards timer announcements to the speaker while it waits for the
/// wake phrase.
#[embassy_executor::task]
pub async fn run(service: &'static mut Service) {
    let Service {
        listener,
        indicator,
    } = service;
    let mut input = VoiceInput::new();
    let announcements = Announcements {
        incoming: &ANNOUNCEMENTS,
        replies: &REPLIES,
    };
    loop {
        listen_step(
            &mut input,
            &REQUESTS,
            &FINISHED,
            &announcements,
            listener,
            |on| indicator.set(on),
            || Instant::now().as_millis(),
        )
        .await;
    }
}
