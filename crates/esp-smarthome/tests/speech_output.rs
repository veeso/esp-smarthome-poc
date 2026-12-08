//! Exercises one reply through synthesis, the amplifier and the speaker.

use core::alloc::{GlobalAlloc, Layout};
use core::cell::Cell;
use core::pin::pin;
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};
use core::task::{Context, Poll, Waker};
use std::alloc::System;

use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::channel::Channel;
use esp_smarthome::protocol::{Next, PlaybackError, PlaybackFinished, SpokenReply};
use esp_smarthome::speech_output::{AudioOutput, prepare_reply, speak_step};

/// Runs the host allocator, with one optional failure for a specific PCM buffer.
struct TestAllocator;

#[global_allocator]
static ALLOCATOR: TestAllocator = TestAllocator;
static FAIL_RESIZE: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());

// SAFETY: all successful operations use System with the original arguments.
// Rejecting a resize leaves the caller's allocation intact.
unsafe impl GlobalAlloc for TestAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller provided a valid allocation layout.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: all live allocations came from System with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if FAIL_RESIZE
            .compare_exchange(ptr, ptr::null_mut(), Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            return ptr::null_mut();
        }
        // SAFETY: the caller supplies the live System allocation, layout and size.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// One call on the output.
#[derive(Debug, PartialEq, Eq)]
enum Io {
    Synthesize(String),
    Enable,
    Play,
    ShutDown,
}

/// The step of a reply that fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fail {
    Nothing,
    Synthesis,
    Enable,
    Play,
}

type Finished = Channel<NoopRawMutex, PlaybackFinished, 1>;

/// Records each call, and checks the amplifier and the completion around it.
struct Output<'a> {
    finished: &'a Finished,
    amp_on: &'a Cell<bool>,
    /// Whether the last sample was heard; `play` waits until it is.
    played: &'a Cell<bool>,
    fail: Fail,
    voice: Option<(picotts::Engine, Vec<i16>)>,
    trace: Vec<Io>,
}

impl<'a> Output<'a> {
    fn new(finished: &'a Finished, amp_on: &'a Cell<bool>, played: &'a Cell<bool>) -> Self {
        Self {
            finished,
            amp_on,
            played,
            fail: Fail::Nothing,
            voice: None,
            trace: Vec::new(),
        }
    }
}

impl AudioOutput for Output<'_> {
    fn synthesize(&mut self, text: &str) -> bool {
        assert!(!self.amp_on.get(), "the amplifier is off during synthesis");
        self.trace.push(Io::Synthesize(text.to_owned()));
        if let Some((engine, pcm)) = &mut self.voice {
            return prepare_reply(pcm, |samples| engine.synthesize(text, samples)).unwrap_or(false);
        }
        self.fail != Fail::Synthesis
    }

    fn enable_amp(&mut self) -> bool {
        self.trace.push(Io::Enable);
        self.amp_on.set(self.fail != Fail::Enable);
        self.amp_on.get()
    }

    async fn play(&mut self) -> bool {
        assert!(self.amp_on.get(), "playback needs the amplifier");
        self.trace.push(Io::Play);
        let played = self.played;
        core::future::poll_fn(|_| {
            if played.get() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
        self.fail != Fail::Play
    }

    fn shut_down_amp(&mut self) {
        assert!(
            self.finished.is_empty(),
            "the completion waits for the shutdown"
        );
        self.trace.push(Io::ShutDown);
        self.amp_on.set(false);
    }
}

fn ready<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("speech output unexpectedly blocked"),
    }
}

fn reply(text: &str, next: Next) -> SpokenReply {
    SpokenReply {
        text: text.to_owned(),
        next,
    }
}

#[test]
fn should_shut_down_the_amplifier_before_each_completion() {
    use Io::{Enable, Play, ShutDown};

    for (fail, calls, result) in [
        (Fail::Nothing, vec![Enable, Play, ShutDown], Ok(())),
        (
            Fail::Synthesis,
            vec![ShutDown],
            Err(PlaybackError::Synthesis),
        ),
        (
            Fail::Enable,
            vec![Enable, ShutDown],
            Err(PlaybackError::Speaker),
        ),
        (
            Fail::Play,
            vec![Enable, Play, ShutDown],
            Err(PlaybackError::Speaker),
        ),
    ] {
        let replies = Channel::new();
        let finished = Channel::new();
        let (amp_on, played) = (Cell::new(false), Cell::new(true));
        let mut output = Output::new(&finished, &amp_on, &played);
        output.fail = fail;
        replies
            .try_send(reply("Which lamp, desk or floor?", Next::AwaitAnswer))
            .unwrap();

        ready(speak_step(&replies, &finished, &mut output));

        let mut expected = vec![Io::Synthesize("Which lamp, desk or floor?".to_owned())];
        expected.extend(calls);
        assert_eq!(output.trace, expected, "{fail:?}");
        assert!(!amp_on.get(), "{fail:?}");
        assert_eq!(
            finished.try_receive().ok().map(|done| done.result),
            Some(result),
            "{fail:?}"
        );
    }
}

#[test]
fn should_leave_the_amplifier_off_while_no_reply_waits() {
    let replies = Channel::new();
    let finished = Channel::new();
    let (amp_on, played) = (Cell::new(false), Cell::new(true));
    let mut output = Output::new(&finished, &amp_on, &played);
    {
        let mut step = pin!(speak_step(&replies, &finished, &mut output));
        let mut context = Context::from_waker(Waker::noop());
        assert!(step.as_mut().poll(&mut context).is_pending());
    };
    assert_eq!(output.trace, [] as [Io; 0]);
    assert!(!amp_on.get());
    assert!(finished.is_empty());
}

#[test]
fn should_keep_the_amplifier_on_until_the_last_sample_has_played() {
    let replies = Channel::new();
    let finished = Channel::new();
    let (amp_on, played) = (Cell::new(false), Cell::new(false));
    let mut output = Output::new(&finished, &amp_on, &played);
    replies
        .try_send(reply("Desk lamp turned on", Next::EndConversation))
        .unwrap();
    {
        let mut step = pin!(speak_step(&replies, &finished, &mut output));
        let mut context = Context::from_waker(Waker::noop());
        assert!(step.as_mut().poll(&mut context).is_pending());
        assert!(amp_on.get(), "the amplifier plays the last sample");
        assert!(finished.is_empty(), "no completion before the last sample");
        played.set(true);
        assert!(step.as_mut().poll(&mut context).is_ready());
    };
    assert_eq!(output.trace.last(), Some(&Io::ShutDown));
    assert!(!amp_on.get());
    assert_eq!(
        finished.try_receive().ok().map(|done| done.result),
        Some(Ok(()))
    );
}

#[test]
fn should_play_the_next_reply_after_a_failure() {
    for fail in [Fail::Synthesis, Fail::Enable, Fail::Play] {
        let replies = Channel::new();
        let finished = Channel::new();
        let (amp_on, played) = (Cell::new(false), Cell::new(true));
        let mut output = Output::new(&finished, &amp_on, &played);
        output.fail = fail;
        replies
            .try_send(reply("Unknown command", Next::EndConversation))
            .unwrap();
        ready(speak_step(&replies, &finished, &mut output));
        assert!(
            finished
                .try_receive()
                .is_ok_and(|done| done.result.is_err()),
            "{fail:?}"
        );

        output.fail = Fail::Nothing;
        output.trace.clear();
        replies
            .try_send(reply("Floor lamp turned off", Next::EndConversation))
            .unwrap();
        ready(speak_step(&replies, &finished, &mut output));
        assert_eq!(
            output.trace,
            [
                Io::Synthesize("Floor lamp turned off".to_owned()),
                Io::Enable,
                Io::Play,
                Io::ShutDown,
            ],
            "{fail:?}"
        );
        assert_eq!(
            finished.try_receive().ok().map(|done| done.result),
            Some(Ok(())),
            "{fail:?}"
        );
    }
}

#[test]
fn should_play_pronounceable_symbols_and_reject_silent_punctuation() {
    check_voice_replies(
        false,
        &[
            ("&", Ok(())),
            ("?!", Err(PlaybackError::Synthesis)),
            ("...", Err(PlaybackError::Synthesis)),
            ("", Err(PlaybackError::Synthesis)),
        ],
    );
}

#[test]
fn should_play_the_next_reply_after_exhausting_the_sample_buffer() {
    let long = "The lamp is on. ".repeat(20);
    check_voice_replies(
        true,
        &[
            (&long, Err(PlaybackError::Synthesis)),
            ("Hi.", Ok(())),
            (&long, Ok(())),
        ],
    );
}

fn check_voice_replies(fail_resize: bool, cases: &[(&str, Result<(), PlaybackError>)]) {
    let replies = Channel::new();
    let finished = Channel::new();
    let (amp_on, played) = (Cell::new(false), Cell::new(true));
    let mut output = Output::new(&finished, &amp_on, &played);
    let mut pcm = Vec::<i16>::with_capacity(160_000);
    if fail_resize {
        FAIL_RESIZE.store(pcm.as_mut_ptr().cast(), Ordering::Relaxed);
    }
    output.voice = Some((picotts::Engine::en_us().expect("English voice"), pcm));
    let mut reference = picotts::Engine::en_us().expect("reference voice");
    for &(text, result) in cases {
        output.trace.clear();
        replies.try_send(reply(text, Next::AwaitAnswer)).unwrap();
        ready(speak_step(&replies, &finished, &mut output));
        assert_eq!(finished.try_receive().unwrap().result, result, "{text:?}");
        assert!(finished.is_empty());
        assert!(!amp_on.get());
        assert_eq!(output.trace.last(), Some(&Io::ShutDown));
        let (_, pcm) = output.voice.as_ref().unwrap();
        if result.is_ok() {
            let mut expected = Vec::new();
            reference.synthesize(text, &mut expected).unwrap();
            assert!(pcm == &expected, "playback must contain only {text:?}");
        } else if fail_resize {
            assert!(!pcm.is_empty(), "allocation failed after partial synthesis");
        }
        assert_eq!(output.trace.contains(&Io::Play), result.is_ok());
        assert_eq!(output.trace.contains(&Io::Enable), result.is_ok());
    }
}
