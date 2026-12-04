//! Interprets lamp and timer commands through esp-agent with potion-base-2M and records their effects.

use esp_agent::{Embedder, Knowledge, Model, TargetCatalog, TargetId, model, targets};
use esp_smarthome::command_processor::{
    Action, CommandProcessor, LampSwitch, SwitchError, VoiceCommand,
};
use esp_smarthome::lamps::{BLUE_LAMP, LAMPS, RED_LAMP};
use esp_smarthome::protocol::{Next, Request, SpokenReply};
use esp_smarthome::timers::{TimeUnit, TimerCommand, TimerControl, TimerDuration, TimerError};

static POTION: Model = model!("../../models/potion-base-2M");

/// One lamp, so “the lamp” names it.
static ONE_LAMP: TargetCatalog = targets! {
    device Lamp = 1, "lamp" {}
};

/// Records every switch, and fails each one when broken.
#[derive(Debug, Default)]
struct RecordingLamps {
    switched: Vec<(TargetId, Action)>,
    broken: bool,
}

impl LampSwitch for RecordingLamps {
    fn switch(&mut self, lamp: TargetId, action: Action) -> Result<(), SwitchError> {
        self.switched.push((lamp, action));
        if self.broken {
            Err(SwitchError)
        } else {
            Ok(())
        }
    }
}

/// Records every timer request, and fails each one with `failure`, if any.
#[derive(Debug, Default)]
struct RecordingTimers {
    requests: Vec<TimerCommand>,
    failure: Option<TimerError>,
}

impl TimerControl for RecordingTimers {
    async fn execute(&mut self, command: TimerCommand) -> Result<(), TimerError> {
        self.requests.push(command);
        self.failure.map_or(Ok(()), Err)
    }
}

fn minutes(amount: u8) -> TimerDuration {
    TimerDuration::new(amount, TimeUnit::Minute).unwrap()
}

fn knowledge() -> Knowledge<VoiceCommand> {
    Knowledge::new(Embedder::new(POTION))
}

fn processor<'k>(
    knowledge: &'k Knowledge<VoiceCommand>,
    catalog: &'k TargetCatalog,
    lamps: RecordingLamps,
) -> CommandProcessor<'k, RecordingLamps, RecordingTimers> {
    CommandProcessor::new(
        POTION,
        knowledge,
        catalog,
        lamps,
        RecordingTimers::default(),
    )
    .expect("the store uses potion-base-2M")
}

/// A processor over the real lamps, with `timers`.
fn timer_processor(
    knowledge: &Knowledge<VoiceCommand>,
    timers: RecordingTimers,
) -> CommandProcessor<'_, RecordingLamps, RecordingTimers> {
    CommandProcessor::new(POTION, knowledge, &LAMPS, RecordingLamps::default(), timers)
        .expect("the store uses potion-base-2M")
}

/// Sends a transcript; every transcript must get exactly one reply.
fn say(
    processor: &mut CommandProcessor<'_, RecordingLamps, RecordingTimers>,
    text: &str,
) -> SpokenReply {
    embassy_futures::block_on(processor.handle(Request::Transcript(text.into())))
        .expect("every transcript gets one reply")
}

fn closing(text: &str) -> SpokenReply {
    SpokenReply {
        text: text.into(),
        next: Next::EndConversation,
    }
}

fn question(text: &str) -> SpokenReply {
    SpokenReply {
        text: text.into(),
        next: Next::AwaitAnswer,
    }
}

#[test]
fn should_switch_the_only_lamp_once() {
    for (text, action, reply) in [
        ("Turn on the lamp.", Action::TurnOn, "Lamp turned on"),
        ("turn off the lamp", Action::TurnOff, "Lamp turned off"),
    ] {
        let store = knowledge();
        let mut processor = processor(&store, &ONE_LAMP, RecordingLamps::default());
        assert_eq!(say(&mut processor, text), closing(reply), "{text}");
        assert_eq!(processor.lamps().switched, [(1, action)], "{text}");
    }
}

#[test]
fn should_reply_unknown_command_without_switching() {
    let store = knowledge();
    let mut processor = processor(&store, &LAMPS, RecordingLamps::default());
    for text in [
        "open the door",
        "what time is it",
        "turn on",
        "dim the red lamp",
    ] {
        assert_eq!(
            say(&mut processor, text),
            closing("Unknown command"),
            "{text}"
        );
    }
    assert!(processor.lamps().switched.is_empty());
}

#[test]
fn should_name_an_unknown_lamp() {
    let store = knowledge();
    let mut processor = processor(&store, &LAMPS, RecordingLamps::default());
    assert_eq!(
        say(&mut processor, "Turn on the kitchen lamp."),
        question("Unknown lamp kitchen lamp. Please say the command again and name the lamp"),
    );
    assert!(processor.lamps().switched.is_empty());
}

#[test]
fn should_reply_failure_when_the_switch_fails() {
    let store = knowledge();
    let lamps = RecordingLamps {
        broken: true,
        ..RecordingLamps::default()
    };
    let mut processor = processor(&store, &LAMPS, lamps);
    assert_eq!(
        say(&mut processor, "turn on the red lamp"),
        closing("Could not turn on the red lamp")
    );
    assert_eq!(processor.lamps().switched, [(RED_LAMP, Action::TurnOn)]);
}

#[test]
fn should_ask_which_lamp_and_switch_the_answer() {
    let store = knowledge();
    let mut processor = processor(&store, &LAMPS, RecordingLamps::default());
    assert_eq!(
        say(&mut processor, "turn on the lamp"),
        question("Which lamp, the red lamp or the blue lamp?"),
    );
    assert!(processor.lamps().switched.is_empty());
    assert_eq!(
        say(&mut processor, "the blue one"),
        closing("Blue lamp turned on")
    );
    assert_eq!(processor.lamps().switched, [(BLUE_LAMP, Action::TurnOn)]);
}

#[test]
fn should_cancel_a_question_and_remember_the_last_lamp() {
    for (cancel, expected) in [
        (
            Request::Transcript("never mind".into()),
            Some(closing("Cancelled")),
        ),
        (
            Request::Transcript("Cancel.".into()),
            Some(closing("Cancelled")),
        ),
        (Request::Cancel, None),
    ] {
        let store = knowledge();
        let mut processor = processor(&store, &LAMPS, RecordingLamps::default());
        assert_eq!(
            say(&mut processor, "turn on the red lamp"),
            closing("Red lamp turned on")
        );
        assert_eq!(
            say(&mut processor, "turn off the lamp").next,
            Next::AwaitAnswer
        );
        assert_eq!(
            embassy_futures::block_on(processor.handle(cancel)),
            expected
        );
        assert_eq!(say(&mut processor, "blue"), closing("Unknown command"));
        assert_eq!(
            say(&mut processor, "turn it off"),
            closing("Red lamp turned off")
        );
        assert_eq!(
            processor.lamps().switched,
            [(RED_LAMP, Action::TurnOn), (RED_LAMP, Action::TurnOff)]
        );
    }
}

#[test]
fn should_switch_the_last_lamp_after_a_cancel() {
    let store = knowledge();
    let mut processor = processor(&store, &LAMPS, RecordingLamps::default());
    assert_eq!(
        say(&mut processor, "turn on the red lamp"),
        closing("Red lamp turned on")
    );
    assert_eq!(
        embassy_futures::block_on(processor.handle(Request::Cancel)),
        None
    );
    assert_eq!(
        say(&mut processor, "turn it off"),
        closing("Red lamp turned off")
    );
    assert_eq!(
        processor.lamps().switched,
        [(RED_LAMP, Action::TurnOn), (RED_LAMP, Action::TurnOff)]
    );
}

#[test]
fn should_ask_for_a_lamp_when_it_has_no_referent() {
    let store = knowledge();
    let mut processor = processor(&store, &LAMPS, RecordingLamps::default());
    assert_eq!(
        say(&mut processor, "turn it off"),
        question("Please say the command again and name the lamp"),
    );
    assert!(processor.lamps().switched.is_empty());
}

#[test]
fn should_ignore_a_polite_please() {
    let store = knowledge();
    let mut processor = processor(&store, &LAMPS, RecordingLamps::default());
    for (text, reply) in [
        (
            "Turn on the red lamp, please.",
            closing("Red lamp turned on"),
        ),
        (
            "Please, turn the red lamp off.",
            closing("Red lamp turned off"),
        ),
        (
            "turn on the lamp please",
            question("Which lamp, the red lamp or the blue lamp?"),
        ),
        ("The blue one, please.", closing("Blue lamp turned on")),
        (
            "turn off the lamp",
            question("Which lamp, the red lamp or the blue lamp?"),
        ),
        ("Never mind, please.", closing("Cancelled")),
    ] {
        assert_eq!(say(&mut processor, text), reply, "{text}");
    }
    assert_eq!(
        processor.lamps().switched,
        [
            (RED_LAMP, Action::TurnOn),
            (RED_LAMP, Action::TurnOff),
            (BLUE_LAMP, Action::TurnOn)
        ]
    );
}

#[test]
fn should_start_a_timer_from_either_phrasing() {
    for text in [
        "Set a timer for five minutes.",
        "Start a five-minute timer.",
        "Set a timer, please, for five minutes.",
    ] {
        let store = knowledge();
        let mut processor = timer_processor(&store, RecordingTimers::default());
        assert_eq!(
            say(&mut processor, text),
            closing("Five-minute timer started"),
            "{text}"
        );
        assert_eq!(
            processor.timers().requests,
            [TimerCommand::Start(minutes(5))],
            "{text}"
        );
        assert!(processor.lamps().switched.is_empty(), "{text}");
    }
}

#[test]
fn should_start_timers_with_two_word_amounts() {
    let store = knowledge();
    let mut processor = timer_processor(&store, RecordingTimers::default());
    for (text, reply, amount, unit) in [
        (
            "set an eighty one minute timer",
            "Eighty-one-minute timer started",
            81,
            TimeUnit::Minute,
        ),
        (
            "start an eighty eight minute timer",
            "Eighty-eight-minute timer started",
            88,
            TimeUnit::Minute,
        ),
        (
            "set timer for thirty five seconds",
            "Thirty-five-second timer started",
            35,
            TimeUnit::Second,
        ),
        (
            "start timer for ninety nine minutes",
            "Ninety-nine-minute timer started",
            99,
            TimeUnit::Minute,
        ),
    ] {
        assert_eq!(say(&mut processor, text), closing(reply), "{text}");
        assert_eq!(
            processor.timers().requests.last(),
            Some(&TimerCommand::Start(
                TimerDuration::new(amount, unit).unwrap()
            ))
        );
    }
}

#[test]
fn should_cancel_a_timer_by_its_duration() {
    for text in [
        "cancel the five-minute timer",
        "stop the five minute timer",
        "cancel my five minute timer please",
        "cancel five minute timer",
    ] {
        let store = knowledge();
        let mut processor = timer_processor(&store, RecordingTimers::default());
        assert_eq!(
            say(&mut processor, text),
            closing("Five-minute timer cancelled"),
            "{text}"
        );
        assert_eq!(
            processor.timers().requests,
            [TimerCommand::Cancel(minutes(5))],
            "{text}"
        );
    }
}

#[test]
fn should_keep_a_timer_running_after_an_unsupported_request() {
    let store = knowledge();
    let mut processor = timer_processor(&store, RecordingTimers::default());
    let duration = minutes(5);
    assert_eq!(
        say(&mut processor, "start a five minute timer"),
        closing("Five-minute timer started")
    );
    for text in [
        "show the five minute timer",
        "reset the five minute timer",
        "pause the five minute timer",
        "show my five minute timer",
        "reset my five minute timer",
        "pause my five minute timer",
        "show five minute timer",
        "reset five minute timer",
        "pause five minute timer",
        "check my five minute timer",
        "keep my five minute timer",
        "delay my five minute timer",
        "change my five minute timer",
        "open five minute timer",
        "restart a five minute timer",
        "get a timer for five minutes",
    ] {
        assert_eq!(
            say(&mut processor, text),
            closing("Unknown command"),
            "{text}"
        );
        assert_eq!(processor.timers().requests, [TimerCommand::Start(duration)]);
    }
    assert_eq!(
        say(&mut processor, "cansel the fife minute timer"),
        closing("Five-minute timer cancelled")
    );
    assert_eq!(
        processor.timers().requests,
        [
            TimerCommand::Start(duration),
            TimerCommand::Cancel(duration)
        ]
    );
}

#[test]
fn should_say_why_a_timer_request_failed() {
    for (text, failure, reply) in [
        (
            "set a timer for two minutes",
            TimerError::Full,
            "Cannot start another timer yet",
        ),
        (
            "cancel the two minute timer",
            TimerError::NotFound,
            "No two-minute timer is running",
        ),
    ] {
        let store = knowledge();
        let timers = RecordingTimers {
            failure: Some(failure),
            ..RecordingTimers::default()
        };
        let mut processor = timer_processor(&store, timers);
        assert_eq!(say(&mut processor, text), closing(reply), "{text}");
    }
}

#[test]
fn should_drop_a_pending_question_for_a_timer_command() {
    for (text, reply) in [
        ("set a timer for five minutes", "Five-minute timer started"),
        ("sat a timer for fife minutes", "Five-minute timer started"),
        (
            "set the timer for five minutes",
            "Five-minute timer started",
        ),
        ("set timer for a minute", "One-minute timer started"),
    ] {
        let store = knowledge();
        let mut processor = timer_processor(&store, RecordingTimers::default());
        assert_eq!(
            say(&mut processor, "turn on the lamp"),
            question("Which lamp, the red lamp or the blue lamp?")
        );
        assert_eq!(say(&mut processor, text), closing(reply), "{text}");
        assert_eq!(say(&mut processor, "red"), closing("Unknown command"));
        assert!(processor.lamps().switched.is_empty());
    }
}

#[test]
fn should_understand_misheard_commands() {
    for (text, reply) in [
        ("set a time for five minutes", "Five-minute timer started"),
        ("sat a tamer for fife minuets", "Five-minute timer started"),
        (
            "set the timer for five minutes",
            "Five-minute timer started",
        ),
        ("set a timer for to minutes", "Two-minute timer started"),
        ("star a five minute timer", "Five-minute timer started"),
        ("sett a five minute timer", "Five-minute timer started"),
        ("sttop my five minute timer", "Five-minute timer cancelled"),
        (
            "cansel the fife minute timer",
            "Five-minute timer cancelled",
        ),
        ("turn on the red lamb", "Red lamp turned on"),
        ("tarn off the blue lamp", "Blue lamp turned off"),
        ("switch on the red lamp", "Red lamp turned on"),
    ] {
        let store = knowledge();
        let mut processor = timer_processor(&store, RecordingTimers::default());
        assert_eq!(say(&mut processor, text), closing(reply), "{text}");
    }
}

#[test]
fn should_refuse_a_timer_it_cannot_time() {
    let store = knowledge();
    let mut processor = timer_processor(&store, RecordingTimers::default());
    for text in [
        "set a timer",
        "set a timer for five",
        "set a timer for zero minutes",
        "set a timer for zero point five minutes",
        "set a timer for minus five minutes",
        "set a timer for −five minutes",
        "cancel the -five minute timer",
        "set a timer for a million and five minutes",
        "cancel the billion and five minute timer",
        "cancel the zero point five minute timer",
        "cancel the negative five minute timer",
        "set a timer for -5 minutes",
        "set a timer for .5 minutes",
        "cancel the 5.5-minute timer",
        "cancel the timer",
        "set a timer for five minutes and ten seconds",
        "set a timer for one hundred five minutes",
        "set a timer for one fifty minutes",
        "set a timer for half an hour",
        "set a timer for an hour and a half",
        "turn on the timer",
        "start a five minute lamp",
    ] {
        assert_eq!(
            say(&mut processor, text),
            closing("Unknown command"),
            "{text}"
        );
    }
    assert!(processor.timers().requests.is_empty());
    assert!(processor.lamps().switched.is_empty());
}

#[test]
fn should_remember_the_last_lamp_after_a_timer() {
    let store = knowledge();
    let mut processor = timer_processor(&store, RecordingTimers::default());
    say(&mut processor, "turn on the red lamp");
    say(&mut processor, "set a timer for five minutes");
    assert_eq!(
        say(&mut processor, "turn it off"),
        closing("Red lamp turned off")
    );
}
