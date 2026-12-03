//! Sequences the microphone and the green indicator for one conversation step.

use core::fmt;

use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::raw::RawMutex;
use embassy_sync::channel::Channel;

use super::command_capture::{CaptureOutcome, CommandCapture};
use super::speech::SpeechEvent;
use super::wake_detector::{WakeAction, WakeDetector};
use super::{Event, Listen, VoiceInput};
use crate::protocol::{
    ANNOUNCEMENT_CAPACITY, Announcement, Next, PlaybackFinished, Request, SpokenReply,
};
use crate::services::input_step;

/// The capture and recognition operations used by the voice input task.
pub trait AudioInput {
    /// A failed microphone read.
    type Error;

    /// Starts recording one wake clip, returning whether the microphone is ready.
    fn start_wake(&mut self) -> impl Future<Output = bool>;

    /// Waits before retrying a failed wake capture.
    fn retry_delay(&mut self) -> impl Future<Output = ()>;

    /// Starts recording one command, returning whether the microphone is ready.
    fn start_command(&mut self) -> impl Future<Output = bool>;

    /// Records a block and reports the speech detector's event.
    fn next_speech(&mut self) -> impl Future<Output = Result<Option<SpeechEvent>, Self::Error>>;

    /// Stops the microphone, including after a partial start.
    fn stop(&mut self);

    /// Transcribes the recorded audio after the microphone has stopped.
    fn transcribe(&mut self) -> &str;
}

/// Where `VoiceInput` takes timer announcements, and where it forwards them to be spoken.
pub struct Announcements<'a, M: RawMutex> {
    /// From the timer service.
    pub incoming: &'a Channel<M, Announcement, ANNOUNCEMENT_CAPACITY>,
    /// To `SpeechOutput`, shared with `CommandProcessor`.
    pub replies: &'a Channel<M, SpokenReply, 1>,
}

impl<M: RawMutex> fmt::Debug for Announcements<'_, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Announcements").finish_non_exhaustive()
    }
}

/// Drives one wake, command capture, announcement or playback completion.
///
/// The indicator lights when capture starts and turns off when the conversation
/// ends. The clock gives monotonic milliseconds, sampled after microphone I/O.
///
/// While it waits for the wake phrase, an announcement from `announcements`
/// interrupts the wait: the microphone stops, because it shares one bus with the
/// speaker, and the announcement goes to `SpeechOutput` as a reply that ends the
/// conversation. Dropping the wait is safe at any point, because
/// [`AudioInput::stop`] releases the microphone after a partial start. During a
/// conversation, announcements stay in the channel until the next wait for the
/// wake phrase.
pub async fn listen_step<M: RawMutex>(
    input: &mut VoiceInput,
    requests: &Channel<M, Request, 1>,
    finished: &Channel<M, PlaybackFinished, 1>,
    announcements: &Announcements<'_, M>,
    audio: &mut impl AudioInput,
    mut indicate: impl FnMut(bool),
    now_ms: impl Fn() -> u64,
) {
    let listen = input.state().listen();
    let _ = input_step(input, requests, finished, async || {
        Some(match listen {
            Listen::WakePhrase => {
                match select(announcements.incoming.receive(), await_wake(audio, now_ms)).await {
                    Either::First(announcement) => {
                        audio.stop();
                        announcements
                            .replies
                            .send(SpokenReply {
                                text: announcement.text,
                                next: Next::EndConversation,
                            })
                            .await;
                        Event::Announcement
                    }
                    Either::Second(()) => Event::WakeAccepted,
                }
            }
            Listen::Command => record_command(audio, &mut indicate, now_ms).await,
            Listen::Nothing => unreachable!("input_step waits for playback itself"),
        })
    })
    .await;
    if !input.state().indicator_on() {
        indicate(false);
    }
}

async fn await_wake(audio: &mut impl AudioInput, now_ms: impl Fn() -> u64) {
    'rearm: loop {
        while !audio.start_wake().await {
            audio.stop();
            audio.retry_delay().await;
        }
        let mut detector = WakeDetector::new();
        while let Ok(speech) = audio.next_speech().await {
            let now = now_ms();
            let action = speech
                .and_then(|event| detector.on_speech(event, now))
                .or_else(|| detector.on_tick(now));
            if action == Some(WakeAction::Transcribe) {
                audio.stop();
                if detector.on_transcript(audio.transcribe()) == Some(WakeAction::Accept) {
                    return;
                }
                continue 'rearm;
            }
        }
        audio.stop();
        audio.retry_delay().await;
    }
}

async fn record_command<'a>(
    audio: &'a mut impl AudioInput,
    indicate: &mut impl FnMut(bool),
    now_ms: impl Fn() -> u64,
) -> Event<'a> {
    if !audio.start_command().await {
        audio.stop();
        return Event::CommandMissed;
    }
    indicate(true);
    let mut capture = CommandCapture::new(now_ms());
    let outcome = loop {
        let Ok(speech) = audio.next_speech().await else {
            break CaptureOutcome::Silence;
        };
        let now = now_ms();
        if let Some(outcome) = speech
            .and_then(|event| capture.on_speech(event, now))
            .or_else(|| capture.on_tick(now))
        {
            break outcome;
        }
    };
    audio.stop();
    match outcome {
        CaptureOutcome::Silence => Event::CommandMissed,
        CaptureOutcome::Recorded => Event::Command(audio.transcribe()),
    }
}
