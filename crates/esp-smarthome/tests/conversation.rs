//! Runs the three controller services together over capacity-one channels.

use core::future::ready;
use core::pin::pin;
use core::task::{Context, Poll, Waker};
use std::cell::Cell;

use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::channel::Channel;
use esp_smarthome::protocol::{Next, PlaybackError, PlaybackFinished, Request, SpokenReply};
use esp_smarthome::recognition::{RECOGNITION, Recognition};
use esp_smarthome::services;
use esp_smarthome::stand_in::CommandProcessor;
use esp_smarthome::voice_input::{Event, State, VoiceInput};

/// A message seen on one of the three channels.
#[derive(Debug, PartialEq, Eq)]
enum Message {
    Request(Request),
    Reply(SpokenReply),
    Finished(PlaybackFinished),
}

/// The three services and the channels between them.
struct Controller {
    input: VoiceInput,
    processor: CommandProcessor,
    playback_error: Option<PlaybackError>,
    requests: Channel<NoopRawMutex, Request, 1>,
    replies: Channel<NoopRawMutex, SpokenReply, 1>,
    finished: Channel<NoopRawMutex, PlaybackFinished, 1>,
    trace: Vec<Message>,
}

impl Controller {
    fn new() -> Self {
        Self {
            input: VoiceInput::new(),
            processor: CommandProcessor::new(),
            playback_error: None,
            requests: Channel::new(),
            replies: Channel::new(),
            finished: Channel::new(),
            trace: Vec::new(),
        }
    }

    /// Feeds one recognition event and delivers every message it causes.
    fn hear(&mut self, event: Event<'_>) {
        ready_now(services::input_step(
            &mut self.input,
            &self.requests,
            &self.finished,
            async || Some(event),
        ));
        self.deliver();
    }

    fn deliver(&mut self) {
        while let Ok(request) = self.requests.try_peek() {
            self.trace.push(Message::Request(request));
            ready_now(services::process_request(
                &self.requests,
                &self.replies,
                |request| self.processor.handle(request),
            ));
            if let Ok(reply) = self.replies.try_peek() {
                ready_now(services::play_reply(
                    &self.replies,
                    &self.finished,
                    async |text| {
                        assert_eq!(text, reply.text);
                        self.playback_error.take().map_or(Ok(()), Err)
                    },
                ));
                self.trace.push(Message::Reply(reply));
                self.trace.push(Message::Finished(
                    self.finished
                        .try_peek()
                        .expect("speech output must send completion"),
                ));
                ready_now(services::input_step(
                    &mut self.input,
                    &self.requests,
                    &self.finished,
                    async || panic!("recognition resumed before completion"),
                ));
            }
        }
    }

    fn take_trace(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.trace)
    }
}

fn ready_now<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("service unexpectedly blocked"),
    }
}

fn transcript(text: &str) -> Message {
    Message::Request(Request::Transcript(text.to_owned()))
}

fn reply(text: &str, next: Next) -> Message {
    Message::Reply(SpokenReply {
        text: text.to_owned(),
        next,
    })
}

fn finished(result: Result<(), PlaybackError>, next: Next) -> Message {
    Message::Finished(PlaybackFinished { result, next })
}

const QUESTION: &str = "Which lamp, desk or floor?";

#[test]
fn should_complete_one_round_trip_per_command() {
    let mut controller = Controller::new();
    controller.hear(Event::WakeAccepted);
    assert!(controller.input.state().indicator_on());
    controller.hear(Event::Command("Turn on the Floor lamp."));
    assert_eq!(
        controller.take_trace(),
        [
            transcript("Turn on the Floor lamp."),
            reply("Floor lamp turned on", Next::EndConversation),
            finished(Ok(()), Next::EndConversation),
        ]
    );
    assert_eq!(controller.input.state(), State::AwaitWake);
    assert!(!controller.input.state().indicator_on());
}

#[test]
fn should_need_a_fresh_wake_for_the_next_command() {
    let mut controller = Controller::new();
    controller.hear(Event::WakeAccepted);
    controller.hear(Event::Command("turn on the floor lamp"));
    let _ = controller.take_trace();
    controller.hear(Event::Command("turn off the floor lamp"));
    assert!(controller.take_trace().is_empty());
    controller.hear(Event::WakeAccepted);
    controller.hear(Event::Command("turn off the floor lamp"));
    assert_eq!(
        controller.take_trace(),
        [
            transcript("turn off the floor lamp"),
            reply("Floor lamp turned off", Next::EndConversation),
            finished(Ok(()), Next::EndConversation),
        ]
    );
}

#[test]
fn should_carry_an_answer_without_a_wake() {
    for (command, answer, confirmation) in [
        ("turn on the lamp", "the floor one", "Floor lamp turned on"),
        ("turn off the lamp", "the desk one", "Desk lamp turned off"),
    ] {
        let mut controller = Controller::new();
        controller.hear(Event::WakeAccepted);
        controller.hear(Event::Command(command));
        assert_eq!(
            controller.take_trace(),
            [
                transcript(command),
                reply(QUESTION, Next::AwaitAnswer),
                finished(Ok(()), Next::AwaitAnswer),
            ]
        );
        assert_eq!(controller.input.state(), State::AwaitAnswer);
        controller.hear(Event::Command(answer));
        assert_eq!(
            controller.take_trace(),
            [
                transcript(answer),
                reply(confirmation, Next::EndConversation),
                finished(Ok(()), Next::EndConversation),
            ]
        );
        assert_eq!(controller.input.state(), State::AwaitWake);
    }
}

#[test]
fn should_cancel_an_unanswered_question() {
    let mut controller = Controller::new();
    controller.hear(Event::WakeAccepted);
    controller.hear(Event::Command("turn on the lamp"));
    let _ = controller.take_trace();
    controller.hear(Event::CommandMissed);
    assert_eq!(controller.take_trace(), [Message::Request(Request::Cancel)]);
    assert!(!controller.input.state().indicator_on());
    // The processor forgot the question, so the old answer is a new command.
    controller.hear(Event::WakeAccepted);
    controller.hear(Event::Command("the floor one"));
    assert_eq!(
        controller.take_trace()[1],
        reply("Unknown command", Next::EndConversation)
    );
}

#[test]
fn should_end_the_conversation_on_a_spoken_cancel() {
    let mut controller = Controller::new();
    controller.hear(Event::WakeAccepted);
    controller.hear(Event::Command("turn on the lamp"));
    let _ = controller.take_trace();
    controller.hear(Event::Command("Never mind."));
    assert_eq!(
        controller.take_trace(),
        [
            transcript("Never mind."),
            reply("Cancelled", Next::EndConversation),
            finished(Ok(()), Next::EndConversation),
        ]
    );
    assert_eq!(controller.input.state(), State::AwaitWake);
}

#[test]
fn should_return_to_the_wake_phrase_after_a_playback_failure() {
    let mut controller = Controller::new();
    controller.playback_error = Some(PlaybackError::Speaker);
    controller.hear(Event::WakeAccepted);
    controller.hear(Event::Command("turn on the floor lamp"));
    assert_eq!(
        controller.take_trace(),
        [
            transcript("turn on the floor lamp"),
            reply("Floor lamp turned on", Next::EndConversation),
            finished(Err(PlaybackError::Speaker), Next::EndConversation),
        ]
    );
    assert_eq!(controller.input.state(), State::AwaitWake);
}

#[test]
fn should_cancel_a_question_that_failed_to_play() {
    let mut controller = Controller::new();
    controller.playback_error = Some(PlaybackError::Speaker);
    controller.hear(Event::WakeAccepted);
    controller.hear(Event::Command("turn on the lamp"));
    assert_eq!(
        controller.take_trace(),
        [
            transcript("turn on the lamp"),
            reply(QUESTION, Next::AwaitAnswer),
            finished(Err(PlaybackError::Speaker), Next::AwaitAnswer),
            Message::Request(Request::Cancel),
        ]
    );
    assert_eq!(controller.input.state(), State::AwaitWake);
    // The speaker plays the next reply normally.
    controller.hear(Event::WakeAccepted);
    controller.hear(Event::Command("turn on the desk lamp"));
    assert_eq!(
        controller.take_trace()[2],
        finished(Ok(()), Next::EndConversation)
    );
}

#[test]
fn should_play_the_firmware_script() {
    let mut controller = Controller::new();
    for event in RECOGNITION {
        controller.hear(ready_now(event.hear(|_| ready(()))));
    }
    let trace = controller.take_trace();
    let replies: Vec<&str> = trace
        .iter()
        .filter_map(|message| match message {
            Message::Reply(reply) => Some(reply.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        replies,
        [
            QUESTION,
            "Floor lamp turned on",
            "Floor lamp turned off",
            QUESTION
        ]
    );
    assert_eq!(trace.last(), Some(&Message::Request(Request::Cancel)));
    assert_eq!(controller.input.state(), State::AwaitWake);
}

#[test]
fn should_end_the_conversation_for_an_unknown_lamp() {
    let mut controller = Controller::new();
    controller.hear(Event::WakeAccepted);
    controller.hear(Event::Command("turn on the garage lamp"));
    assert_eq!(
        controller.take_trace(),
        [
            transcript("turn on the garage lamp"),
            reply("Unknown command", Next::EndConversation),
            finished(Ok(()), Next::EndConversation),
        ]
    );
    assert_eq!(controller.input.state(), State::AwaitWake);
}

#[test]
fn should_wait_for_playback_before_polling_recognition() {
    let mut c = Controller::new();
    c.hear(Event::WakeAccepted);
    ready_now(services::input_step(
        &mut c.input,
        &c.requests,
        &c.finished,
        async || Some(Event::Command("turn on the lamp")),
    ));
    ready_now(services::process_request(
        &c.requests,
        &c.replies,
        |request| c.processor.handle(request),
    ));
    let mut input = pin!(services::input_step(
        &mut c.input,
        &c.requests,
        &c.finished,
        async || { panic!("microphone polled during playback") }
    ));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(input.as_mut().poll(&mut cx).is_pending());
    let played = Cell::new(false);
    let mut output = pin!(services::play_reply(&c.replies, &c.finished, async |_| {
        core::future::poll_fn(|_| {
            if played.get() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
        Ok(())
    }));
    assert!(output.as_mut().poll(&mut cx).is_pending());
    assert!(input.as_mut().poll(&mut cx).is_pending());
    played.set(true);
    assert!(output.as_mut().poll(&mut cx).is_ready());
    assert!(input.as_mut().poll(&mut cx).is_ready());
}

#[test]
fn should_use_the_same_capture_deadlines_after_wakes_and_questions() {
    for answering in [false, true] {
        for (capture, deadline, expected) in [
            (Recognition::Silence, 10_000, Event::CommandMissed),
            (
                Recognition::Speech {
                    onset_ms: 10_000,
                    duration_ms: 1_000,
                    text: "floor",
                },
                11_000,
                Event::Command("floor"),
            ),
            (
                Recognition::Speech {
                    onset_ms: 10_001,
                    duration_ms: 1,
                    text: "floor",
                },
                10_000,
                Event::CommandMissed,
            ),
            (
                Recognition::Speech {
                    onset_ms: 9_999,
                    duration_ms: 40_000,
                    text: "floor",
                },
                39_999,
                Event::Command("floor"),
            ),
        ] {
            let mut c = Controller::new();
            c.hear(Event::WakeAccepted);
            if answering {
                c.hear(Event::Command("turn on the lamp"));
                c.take_trace();
            }
            let now = Cell::new(0);
            let clock = &now;
            let capture = capture.hear(|delay| {
                core::future::poll_fn(move |_| {
                    if clock.get() >= delay {
                        Poll::Ready(())
                    } else {
                        Poll::Pending
                    }
                })
            });
            let mut capture = pin!(capture);
            let mut cx = Context::from_waker(Waker::noop());
            now.set(deadline - 1);
            assert!(capture.as_mut().poll(&mut cx).is_pending());
            assert!(c.input.state().indicator_on());
            now.set(deadline);
            assert_eq!(capture.as_mut().poll(&mut cx), Poll::Ready(expected));
            c.hear(expected);
            if expected == Event::CommandMissed {
                let trace = c.take_trace();
                if answering {
                    assert_eq!(trace, [Message::Request(Request::Cancel)]);
                } else {
                    assert!(trace.is_empty());
                }
            }
        }
    }
}
