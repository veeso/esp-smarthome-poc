//! Exercises capture and playback with a simulated microphone and indicator.

use core::cell::Cell;
use core::pin::pin;
use core::task::{Context, Poll, Waker};
use std::collections::VecDeque;

use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use esp_smarthome::protocol::{
    ANNOUNCEMENT_CAPACITY, Announcement, Next, PlaybackFinished, Request, SpokenReply,
};
use esp_smarthome::voice_input::listener::{Announcements, AudioInput, listen_step};
use esp_smarthome::voice_input::speech::SpeechEvent;
use esp_smarthome::voice_input::{Event, State, VoiceInput};

#[derive(Debug, PartialEq, Eq)]
enum WakeIo {
    Start(bool),
    Block(u64, Result<Option<SpeechEvent>, ()>),
    Stop,
    Retry,
    Decode(&'static str),
    /// The microphone waits for sound that never comes.
    Hold,
}

struct Audio<'a> {
    wake: &'a Signal<NoopRawMutex, ()>,
    wake_io: VecDeque<WakeIo>,
    waking: bool,
    running: &'a Cell<bool>,
    transcript: &'a str,
    start_ok: bool,
    blocks: VecDeque<(u64, Result<Option<SpeechEvent>, ()>)>,
    time: &'a Cell<u64>,
    led: &'a Cell<bool>,
    decodes: usize,
}

impl AudioInput for Audio<'_> {
    type Error = ();

    async fn start_wake(&mut self) -> bool {
        assert!(!self.running.get() && !self.led.get());
        if !self.waking {
            self.wake.wait().await;
        }
        self.waking = true;
        self.running.set(true);
        let Some(WakeIo::Start(ok)) = self.wake_io.pop_front() else {
            panic!("unexpected wake capture start");
        };
        ok
    }

    async fn retry_delay(&mut self) {
        assert!(!self.running.get());
        assert_eq!(self.wake_io.pop_front(), Some(WakeIo::Retry));
    }

    #[expect(
        clippy::unused_async_trait_impl,
        reason = "the test double finishes at once"
    )]
    async fn start_command(&mut self) -> bool {
        assert!(!self.running.get());
        // A failed start may already have enabled the peripheral.
        self.running.set(true);
        self.start_ok
    }

    async fn next_speech(&mut self) -> Result<Option<SpeechEvent>, ()> {
        if self.waking {
            assert!(self.running.get() && !self.led.get());
            if self.wake_io.front() == Some(&WakeIo::Hold) {
                self.wake_io.pop_front();
                return core::future::pending().await;
            }
            let Some(WakeIo::Block(now, event)) = self.wake_io.pop_front() else {
                panic!("unexpected wake read");
            };
            self.time.set(now);
            return event;
        }
        assert!(self.running.get() && self.led.get());
        let (now, event) = self.blocks.pop_front().unwrap();
        self.time.set(now);
        event
    }

    fn stop(&mut self) {
        if self.waking {
            assert_eq!(self.wake_io.pop_front(), Some(WakeIo::Stop));
        }
        self.running.set(false);
    }

    fn transcribe(&mut self) -> &str {
        if self.waking {
            assert!(!self.running.get() && !self.led.get());
            let Some(WakeIo::Decode(text)) = self.wake_io.pop_front() else {
                panic!("unexpected wake transcription");
            };
            self.waking = !self.wake_io.is_empty();
            return text;
        }
        assert!(!self.running.get() && self.led.get());
        self.decodes += 1;
        self.transcript
    }
}

fn ready<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("unexpected pending capture"),
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario table drives every capture outcome through playback"
)]
fn should_sequence_command_and_answer_capture_through_playback() {
    for answer in [false, true] {
        for (start_ok, blocks, recorded) in [
            (
                true,
                vec![
                    (10_000, Ok(Some(SpeechEvent::SpeechStarted))),
                    (11_000, Ok(Some(SpeechEvent::UtteranceReady))),
                ],
                true,
            ),
            (
                true,
                vec![(10_001, Ok(Some(SpeechEvent::SpeechStarted)))],
                false,
            ),
            (true, vec![(10_000, Ok(None))], false),
            (true, vec![(50, Err(()))], false),
            (false, vec![], false),
        ] {
            let wake = Signal::new();
            let running = Cell::new(false);
            let time = Cell::new(0);
            let led = Cell::new(false);
            let mut audio = Audio {
                wake: &wake,
                wake_io: VecDeque::new(),
                waking: false,
                running: &running,
                transcript: "lamp",
                start_ok,
                blocks: blocks.into(),
                time: &time,
                led: &led,
                decodes: 0,
            };
            let requests = Channel::<NoopRawMutex, _, 1>::new();
            let finished = Channel::<NoopRawMutex, _, 1>::new();
            let incoming = Channel::<NoopRawMutex, Announcement, ANNOUNCEMENT_CAPACITY>::new();
            let replies = Channel::<NoopRawMutex, SpokenReply, 1>::new();
            let announcements = Announcements {
                incoming: &incoming,
                replies: &replies,
            };
            let mut input = VoiceInput::new();
            accept_wake(&mut input, &requests, &finished, &announcements, &mut audio);
            if answer {
                led.set(true);
                input.on_event(Event::Command("which lamp"));
                input.on_event(Event::PlaybackFinished(PlaybackFinished {
                    result: Ok(()),
                    next: Next::AwaitAnswer,
                }));
            }
            ready(listen_step(
                &mut input,
                &requests,
                &finished,
                &announcements,
                &mut audio,
                |on| {
                    assert!(!on || running.get());
                    led.set(on);
                },
                || time.get(),
            ));
            assert!(!running.get());
            assert_eq!(audio.decodes, usize::from(recorded));
            assert_eq!(led.get(), recorded);
            if recorded {
                assert_eq!(
                    requests.try_receive(),
                    Ok(Request::Transcript("lamp".into()))
                );
                let mut playback = pin!(listen_step(
                    &mut input,
                    &requests,
                    &finished,
                    &announcements,
                    &mut audio,
                    |on| led.set(on),
                    || time.get()
                ));
                assert!(
                    playback
                        .as_mut()
                        .poll(&mut Context::from_waker(Waker::noop()))
                        .is_pending()
                );
                assert!(led.get());
                assert!(!running.get());
                finished
                    .try_send(PlaybackFinished {
                        result: Ok(()),
                        next: Next::EndConversation,
                    })
                    .unwrap();
                ready(playback);
                assert!(!led.get());
            } else if answer {
                assert_eq!(requests.try_receive(), Ok(Request::Cancel));
            }
            requests.try_receive().unwrap_err();
            assert_eq!(input.state(), State::AwaitWake);
            accept_wake(&mut input, &requests, &finished, &announcements, &mut audio);
        }
    }
}

fn accept_wake(
    input: &mut VoiceInput,
    requests: &Channel<NoopRawMutex, Request, 1>,
    finished: &Channel<NoopRawMutex, PlaybackFinished, 1>,
    announcements: &Announcements<'_, NoopRawMutex>,
    audio: &mut Audio<'_>,
) {
    use SpeechEvent::{SpeechDropped, SpeechStarted, UtteranceReady};
    use WakeIo::{Block, Decode, Retry, Start, Stop};

    audio.wake_io = [
        Start(false),
        Stop,
        Retry,
        Start(true),
        Block(0, Ok(Some(SpeechStarted))),
        Block(10, Err(())),
        Stop,
        Retry,
        Start(true),
        Block(4_000, Ok(Some(UtteranceReady))),
        Block(4_100, Ok(Some(SpeechStarted))),
        Block(4_200, Ok(Some(SpeechDropped))),
        Block(4_300, Ok(Some(SpeechStarted))),
        Block(7_300, Ok(None)),
        Stop,
        Decode("hello"),
        Start(true),
        Block(7_400, Ok(Some(SpeechStarted))),
        Block(7_800, Ok(Some(UtteranceReady))),
        Stop,
        Decode("Smart home."),
    ]
    .into();
    let Audio {
        wake,
        led,
        running,
        time,
        ..
    } = *audio;
    let mut waiting = Box::pin(listen_step(
        input,
        requests,
        finished,
        announcements,
        audio,
        |on| led.set(on),
        || time.get(),
    ));
    assert!(
        waiting
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    assert!(!led.get() && !running.get());
    requests.try_receive().unwrap_err();
    wake.signal(());
    ready(waiting);
    assert!(audio.wake_io.is_empty());
    time.set(0);
    assert_eq!(input.state(), State::AwaitCommand);
    assert!(!led.get() && !running.get());
    requests.try_receive().unwrap_err();
}

const ELAPSED: &str = "Your five-minute timer has elapsed";

fn elapsed() -> Announcement {
    Announcement {
        text: ELAPSED.into(),
    }
}

/// Plays the announcement to its end, as `SpeechOutput` would.
fn play_announcement(
    input: &mut VoiceInput,
    requests: &Channel<NoopRawMutex, Request, 1>,
    finished: &Channel<NoopRawMutex, PlaybackFinished, 1>,
    announcements: &Announcements<'_, NoopRawMutex>,
    audio: &mut Audio<'_>,
) {
    let led = audio.led;
    let mut playback = pin!(listen_step(
        input,
        requests,
        finished,
        announcements,
        audio,
        |on| led.set(on),
        || 0,
    ));
    assert!(
        playback
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    finished
        .try_send(PlaybackFinished {
            result: Ok(()),
            next: Next::EndConversation,
        })
        .unwrap();
    ready(playback);
}

/// Plays the forwarded announcement and checks that listening resumes.
fn finish_announcement(
    input: &mut VoiceInput,
    requests: &Channel<NoopRawMutex, Request, 1>,
    finished: &Channel<NoopRawMutex, PlaybackFinished, 1>,
    announcements: &Announcements<'_, NoopRawMutex>,
    audio: &mut Audio<'_>,
) {
    assert_eq!(
        announcements.replies.try_receive(),
        Ok(SpokenReply {
            text: ELAPSED.into(),
            next: Next::EndConversation,
        })
    );
    assert_eq!(input.state(), State::Announcing);
    let led = audio.led;
    play_announcement(input, requests, finished, announcements, audio);
    assert_eq!(input.state(), State::AwaitWake);
    assert!(!led.get());
    requests.try_receive().unwrap_err();
}

#[test]
fn should_stop_the_microphone_to_forward_an_announcement_while_idle() {
    let wake = Signal::new();
    let running = Cell::new(false);
    let time = Cell::new(0);
    let led = Cell::new(false);
    let mut audio = Audio {
        wake: &wake,
        wake_io: [WakeIo::Start(true), WakeIo::Hold, WakeIo::Stop].into(),
        waking: false,
        running: &running,
        transcript: "",
        start_ok: true,
        blocks: VecDeque::new(),
        time: &time,
        led: &led,
        decodes: 0,
    };
    let requests = Channel::<NoopRawMutex, _, 1>::new();
    let finished = Channel::<NoopRawMutex, _, 1>::new();
    let incoming = Channel::<NoopRawMutex, Announcement, ANNOUNCEMENT_CAPACITY>::new();
    let replies = Channel::<NoopRawMutex, SpokenReply, 1>::new();
    let announcements = Announcements {
        incoming: &incoming,
        replies: &replies,
    };
    let mut input = VoiceInput::new();
    wake.signal(());
    let mut listening = Box::pin(listen_step(
        &mut input,
        &requests,
        &finished,
        &announcements,
        &mut audio,
        |on| led.set(on),
        || time.get(),
    ));
    assert!(
        listening
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    assert!(running.get());
    incoming.try_send(elapsed()).unwrap();
    ready(listening);
    assert!(!running.get() && !led.get());
    assert!(audio.wake_io.is_empty());
    finish_announcement(&mut input, &requests, &finished, &announcements, &mut audio);
}

#[test]
fn should_hold_an_announcement_until_the_conversation_ends() {
    let wake = Signal::new();
    let running = Cell::new(false);
    let time = Cell::new(0);
    let led = Cell::new(false);
    let mut audio = Audio {
        wake: &wake,
        wake_io: VecDeque::new(),
        waking: false,
        running: &running,
        transcript: "lamp",
        start_ok: true,
        blocks: [
            (10_000, Ok(Some(SpeechEvent::SpeechStarted))),
            (11_000, Ok(Some(SpeechEvent::UtteranceReady))),
        ]
        .into(),
        time: &time,
        led: &led,
        decodes: 0,
    };
    let requests = Channel::<NoopRawMutex, _, 1>::new();
    let finished = Channel::<NoopRawMutex, _, 1>::new();
    let incoming = Channel::<NoopRawMutex, Announcement, ANNOUNCEMENT_CAPACITY>::new();
    let replies = Channel::<NoopRawMutex, SpokenReply, 1>::new();
    let announcements = Announcements {
        incoming: &incoming,
        replies: &replies,
    };
    let mut input = VoiceInput::new();
    accept_wake(&mut input, &requests, &finished, &announcements, &mut audio);

    // The timer runs out while the user speaks the command.
    incoming.try_send(elapsed()).unwrap();
    ready(listen_step(
        &mut input,
        &requests,
        &finished,
        &announcements,
        &mut audio,
        |on| led.set(on),
        || time.get(),
    ));
    assert_eq!(
        requests.try_receive(),
        Ok(Request::Transcript("lamp".into()))
    );
    assert_eq!(input.state(), State::AwaitReply);
    finished
        .try_send(PlaybackFinished {
            result: Ok(()),
            next: Next::EndConversation,
        })
        .unwrap();
    ready(listen_step(
        &mut input,
        &requests,
        &finished,
        &announcements,
        &mut audio,
        |on| led.set(on),
        || time.get(),
    ));
    assert_eq!(incoming.len(), 1);
    replies.try_receive().unwrap_err();
    assert_eq!(input.state(), State::AwaitWake);

    // Idle again: the announcement plays before the microphone starts.
    ready(listen_step(
        &mut input,
        &requests,
        &finished,
        &announcements,
        &mut audio,
        |on| led.set(on),
        || time.get(),
    ));
    assert!(!running.get());
    assert!(incoming.is_empty());
    finish_announcement(&mut input, &requests, &finished, &announcements, &mut audio);
}
