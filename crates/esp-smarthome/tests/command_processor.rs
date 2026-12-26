//! Interprets lamp and timer commands through esp-agent with usem-500k-en and records their effects.

use esp_agent::entity_resolution::TargetCatalog;
use esp_agent::turns::targets;
use esp_agent::{Embedder, model};
use esp_smarthome::command_processor::{Action, CommandProcessor, LampId, LampSwitch, SwitchError};
use esp_smarthome::lamps::{BLUE_LAMP, LAMPS, RED_LAMP};
use esp_smarthome::protocol::{Next, Request, SpokenReply};
use esp_smarthome::timers::{TimeUnit, TimerCommand, TimerControl, TimerDuration, TimerError};

static EMBEDDER: Embedder =
    Embedder::new(model!("../../models/usem-500k-en", encoding = "int8-row"));

/// One lamp, so “the lamp” names it.
static ONE_LAMP: TargetCatalog<LampId> = targets! {
    device Lamp = 1, "lamp" {}
};

/// Two lamps without a common name, so no word names both.
static NAMED_LAMPS: TargetCatalog<LampId> = targets! {
    device Desk = 1, "desk lamp" {}
    device Floor = 2, "floor lamp" {}
};

/// Records every switch, and fails each one when broken.
#[derive(Debug, Default)]
struct RecordingLamps {
    switched: Vec<(LampId, Action)>,
    broken: bool,
}

impl LampSwitch for RecordingLamps {
    fn switch(&mut self, lamp: LampId, action: Action) -> Result<(), SwitchError> {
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
    #[expect(
        clippy::unused_async_trait_impl,
        reason = "the test double finishes at once"
    )]
    async fn execute(&mut self, command: TimerCommand) -> Result<(), TimerError> {
        self.requests.push(command);
        self.failure.map_or(Ok(()), Err)
    }
}

fn minutes(amount: u8) -> TimerDuration {
    TimerDuration::new(amount, TimeUnit::Minute).unwrap()
}

fn processor(
    catalog: &TargetCatalog<LampId>,
    lamps: RecordingLamps,
) -> CommandProcessor<'_, RecordingLamps, RecordingTimers> {
    CommandProcessor::new(EMBEDDER, catalog, lamps, RecordingTimers::default())
}

/// A processor over the real lamps, with `timers`.
fn timer_processor(
    timers: RecordingTimers,
) -> CommandProcessor<'static, RecordingLamps, RecordingTimers> {
    CommandProcessor::new(EMBEDDER, &LAMPS, RecordingLamps::default(), timers)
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
        let mut processor = processor(&ONE_LAMP, RecordingLamps::default());
        assert_eq!(say(&mut processor, text), closing(reply), "{text}");
        assert_eq!(processor.lamps().switched, [(1, action)], "{text}");
    }
}

#[test]
fn should_reply_unknown_command_without_switching() {
    let mut processor = processor(&LAMPS, RecordingLamps::default());
    for text in [
        "open the door",
        "what time is it",
        "dim the red lamp",
        "toggle the red lamp",
        "activate the blue lamp",
        "deactivate the red lamp",
        "move the red lamp",
        "do not turn on the red lamp",
    ] {
        assert_eq!(
            say(&mut processor, text),
            closing("Unknown command"),
            "{text}"
        );
    }
    assert_eq!(processor.lamps().switched, [] as [(LampId, Action); 0]);
}

#[test]
fn should_name_an_unknown_lamp() {
    for text in [
        "Turn on the kitchen lamp.",
        "turn on the kitchen lamp pleas",
    ] {
        let mut processor = processor(&LAMPS, RecordingLamps::default());
        assert_eq!(
            say(&mut processor, text),
            question("Unknown lamp kitchen lamp. Please say the command again and name the lamp"),
            "{text}"
        );
        assert_eq!(
            processor.lamps().switched,
            [] as [(LampId, Action); 0],
            "{text}"
        );
    }
}

#[test]
fn should_reply_failure_when_the_switch_fails() {
    let lamps = RecordingLamps {
        broken: true,
        ..RecordingLamps::default()
    };
    let mut processor = processor(&LAMPS, lamps);
    assert_eq!(
        say(&mut processor, "turn on the red lamp"),
        closing("Could not turn on the red lamp")
    );
    assert_eq!(processor.lamps().switched, [(RED_LAMP, Action::TurnOn)]);
}

#[test]
fn should_ask_which_lamp_and_switch_the_answer() {
    for text in ["turn on the lamp", "turn on the lamps"] {
        let mut processor = processor(&LAMPS, RecordingLamps::default());
        assert_eq!(
            say(&mut processor, text),
            question("Which lamp, the red lamp or the blue lamp?"),
            "{text}"
        );
        assert!(processor.lamps().switched.is_empty(), "{text}");
        assert_eq!(
            say(&mut processor, "the blue one"),
            closing("Blue lamp turned on"),
            "{text}"
        );
        assert_eq!(
            processor.lamps().switched,
            [(BLUE_LAMP, Action::TurnOn)],
            "{text}"
        );
    }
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
        let mut processor = processor(&LAMPS, RecordingLamps::default());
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
    let mut processor = processor(&LAMPS, RecordingLamps::default());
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
fn should_read_it_as_the_last_lamp_next_to_a_please() {
    for text in [
        "turn off it pleas",
        "turn off it please",
        "turn off it, please.",
        "pleas turn off it",
    ] {
        let mut processor = processor(&LAMPS, RecordingLamps::default());
        assert_eq!(
            say(&mut processor, "turn on the red lamp"),
            closing("Red lamp turned on")
        );
        assert_eq!(
            say(&mut processor, text),
            closing("Red lamp turned off"),
            "{text}"
        );
        assert_eq!(
            processor.lamps().switched,
            [(RED_LAMP, Action::TurnOn), (RED_LAMP, Action::TurnOff)],
            "{text}"
        );
    }
}

#[test]
fn should_ask_for_a_lamp_when_it_has_no_referent() {
    for text in ["turn it off", "tarn off it"] {
        let mut processor = processor(&LAMPS, RecordingLamps::default());
        assert_eq!(
            say(&mut processor, text),
            question("Please say the command again and name the lamp"),
            "{text}"
        );
        assert_eq!(
            processor.lamps().switched,
            [] as [(LampId, Action); 0],
            "{text}"
        );
    }
}

#[test]
fn should_ignore_a_polite_please() {
    let mut processor = processor(&LAMPS, RecordingLamps::default());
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
        ("turn the red lamp pleas on", closing("Red lamp turned on")),
    ] {
        assert_eq!(say(&mut processor, text), reply, "{text}");
    }
    assert_eq!(
        processor.lamps().switched,
        [
            (RED_LAMP, Action::TurnOn),
            (RED_LAMP, Action::TurnOff),
            (BLUE_LAMP, Action::TurnOn),
            (RED_LAMP, Action::TurnOn)
        ]
    );
}

#[test]
fn should_start_a_timer_from_either_phrasing() {
    for text in [
        "Set a timer for five minutes.",
        "Start a five-minute timer.",
        "Set a timer, please, for five minutes.",
        "set a timer pleas for five minutes",
    ] {
        let mut processor = timer_processor(RecordingTimers::default());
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
fn should_start_a_timer_named_with_the_or_my() {
    let second = |amount| TimerDuration::new(amount, TimeUnit::Second).unwrap();
    for (text, reply, duration) in [
        (
            "set the five minute timer",
            "Five-minute timer started",
            minutes(5),
        ),
        (
            "start the five-minute timer",
            "Five-minute timer started",
            minutes(5),
        ),
        (
            "start my five minute timer",
            "Five-minute timer started",
            minutes(5),
        ),
        (
            "set my ten second timer",
            "Ten-second timer started",
            second(10),
        ),
        (
            "set my ten second timer pleas",
            "Ten-second timer started",
            second(10),
        ),
    ] {
        let mut processor = timer_processor(RecordingTimers::default());
        assert_eq!(say(&mut processor, text), closing(reply), "{text}");
        assert_eq!(
            processor.timers().requests,
            [TimerCommand::Start(duration)],
            "{text}"
        );
    }
}

#[test]
fn should_start_timers_with_two_word_amounts() {
    let mut processor = timer_processor(RecordingTimers::default());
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
        "cancel the timer for five minutes",
        "stop the timer for five minutes",
        "cancel a five minute timer",
        "cancel an five-minute timer",
    ] {
        let mut processor = timer_processor(RecordingTimers::default());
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
    let mut processor = timer_processor(RecordingTimers::default());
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
        "show the five minute timer now",
        "show the five minute lamp",
        "reset the five minute lamp",
        "pause the five minute lamp",
        "show the lamp",
        "pause the red lamp",
        "reset the timer",
        "get a timer for five minutes pleas",
        "get a timer pleas",
        "pleas get a timer",
        "pleas get a timer for five minutes",
        "reset the five minute timer pleas",
        "show the five minute timer pleas",
        "pleas pause the five minute timer",
        "restart a five minute timer pleas",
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
        let timers = RecordingTimers {
            failure: Some(failure),
            ..RecordingTimers::default()
        };
        let mut processor = timer_processor(timers);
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
        let mut processor = timer_processor(RecordingTimers::default());
        assert_eq!(
            say(&mut processor, "turn on the lamp"),
            question("Which lamp, the red lamp or the blue lamp?")
        );
        assert_eq!(say(&mut processor, text), closing(reply), "{text}");
        assert_eq!(say(&mut processor, "red"), closing("Unknown command"));
        assert_eq!(processor.lamps().switched, [] as [(LampId, Action); 0]);
    }
}

#[test]
fn should_drop_a_pending_question_for_a_polite_timer_command() {
    let five = minutes(5);
    for (text, reply, request) in [
        (
            "pleas set a timer for five minutes",
            "Five-minute timer started",
            TimerCommand::Start(five),
        ),
        (
            "set a timer for five minutes pleas",
            "Five-minute timer started",
            TimerCommand::Start(five),
        ),
        (
            "pleas sat a timer for fife minutes",
            "Five-minute timer started",
            TimerCommand::Start(five),
        ),
        (
            "pleas cancel the five minute timer",
            "Five-minute timer cancelled",
            TimerCommand::Cancel(five),
        ),
    ] {
        let mut processor = timer_processor(RecordingTimers::default());
        assert_eq!(
            say(&mut processor, "turn on the lamp"),
            question("Which lamp, the red lamp or the blue lamp?")
        );
        assert_eq!(say(&mut processor, text), closing(reply), "{text}");
        assert_eq!(processor.timers().requests, [request], "{text}");
        assert_eq!(say(&mut processor, "red"), closing("Unknown command"));
        assert_eq!(processor.lamps().switched, [] as [(LampId, Action); 0]);
    }
}

/// A word that no pattern spells can deny the duration, with or without a misheard
/// “please” next to the command.
#[test]
fn should_not_start_a_denied_timer_while_choosing_a_lamp() {
    for text in [
        "set no five minute timer",
        "set a timer without five minutes",
        "pleas set no five minute timer",
        "pleas set a timer without five minutes",
        "set no five minute timer pleas",
        "set a timer without five minutes pleas",
        "pleas stop a not five minute timer",
    ] {
        let mut processor = timer_processor(RecordingTimers::default());
        let which = question("Which lamp, the red lamp or the blue lamp?");
        assert_eq!(say(&mut processor, "turn on the lamp"), which);
        assert_eq!(
            say(&mut processor, text),
            closing("Unknown command"),
            "{text}"
        );
        // The refused command dropped the question.
        assert_eq!(
            say(&mut processor, "red"),
            closing("Unknown command"),
            "{text}"
        );
        assert_eq!(
            processor.timers().requests,
            [] as [TimerCommand; 0],
            "{text}"
        );
        assert_eq!(
            processor.lamps().switched,
            [] as [(LampId, Action); 0],
            "{text}"
        );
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
        (
            "set a timer for for five minutes",
            "Five-minute timer started",
        ),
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
        ("switch off the blue lamp", "Blue lamp turned off"),
        ("turn on the blew lamp", "Blue lamp turned on"),
        (
            "set a timer for five minutes pleas",
            "Five-minute timer started",
        ),
        ("turn on the red lamp pleas", "Red lamp turned on"),
        (
            "pleas set a timer for five minutes",
            "Five-minute timer started",
        ),
        (
            "pleas cancel the five minute timer",
            "Five-minute timer cancelled",
        ),
    ] {
        let mut processor = timer_processor(RecordingTimers::default());
        assert_eq!(say(&mut processor, text), closing(reply), "{text}");
    }
}

#[test]
fn should_read_a_duration_that_holds_the_article() {
    let hour = TimerDuration::new(1, TimeUnit::Hour).unwrap();
    let second = TimerDuration::new(1, TimeUnit::Second).unwrap();
    for (text, reply, request) in [
        (
            "set an hour timer",
            "One-hour timer started",
            TimerCommand::Start(hour),
        ),
        (
            "start an hour timer",
            "One-hour timer started",
            TimerCommand::Start(hour),
        ),
        (
            "set a minute timer",
            "One-minute timer started",
            TimerCommand::Start(minutes(1)),
        ),
        (
            "set a second timer",
            "One-second timer started",
            TimerCommand::Start(second),
        ),
        (
            "stop a five minute timer",
            "Five-minute timer cancelled",
            TimerCommand::Cancel(minutes(5)),
        ),
        (
            "stop an eight minute timer",
            "Eight-minute timer cancelled",
            TimerCommand::Cancel(minutes(8)),
        ),
        (
            "cancel an hour timer",
            "One-hour timer cancelled",
            TimerCommand::Cancel(hour),
        ),
        (
            "cancel a one hour timer",
            "One-hour timer cancelled",
            TimerCommand::Cancel(hour),
        ),
    ] {
        let mut processor = timer_processor(RecordingTimers::default());
        assert_eq!(say(&mut processor, text), closing(reply), "{text}");
        assert_eq!(processor.timers().requests, [request], "{text}");
    }
}

/// esp-agent refuses a command whose duration stands between words that no pattern
/// spells, because such a word can also deny the duration.
#[test]
fn should_refuse_a_duration_among_words_that_no_pattern_spells() {
    let mut processor = timer_processor(RecordingTimers::default());
    assert_eq!(say(&mut processor, "set a timer").next, Next::AwaitAnswer);
    for text in [
        "set a timer five minutes",
        "start a timer five minutes",
        "set a timer to five minutes",
        "set a timer lasting five minutes",
        "set a timer for about five minutes",
        "set a timer for exactly five minutes",
        "set a new five minute timer",
        "set a timer for not five minutes",
        "set a timer without five minutes",
        "set no five minute timer",
        "stop a not five minute timer",
        "set the not five minute timer",
        "start my new five minute timer",
        "set the about five minute timer",
        "cancel a not five minute timer",
        "cancel an about one hour timer",
        "set your five minute timer",
    ] {
        assert_eq!(
            say(&mut processor, text),
            closing("Unknown command"),
            "{text}"
        );
    }
    // The first refused command dropped the question.
    assert_eq!(
        say(&mut processor, "five minutes"),
        closing("Unknown command")
    );
    assert_eq!(processor.timers().requests, [] as [TimerCommand; 0]);
}

/// The misheard “star” is a verb of its own, so a word that denies the duration is
/// refused after it as after “start”, with and without a question.
#[test]
fn should_refuse_a_denied_duration_after_a_misheard_start() {
    for first in [None, Some("turn on the lamp"), Some("set a timer")] {
        for text in [
            "star a not five minute timer",
            "star no five minute timer",
            "star a timer for not five minutes",
            "star a timer without five minutes",
            "star the not five minute timer",
            "star a timer for about five minutes",
            "pleas star a not five minute timer",
            "star a timer without five minutes pleas",
        ] {
            let mut processor = timer_processor(RecordingTimers::default());
            if let Some(first) = first {
                assert_eq!(say(&mut processor, first).next, Next::AwaitAnswer);
            }
            assert_eq!(
                say(&mut processor, text),
                closing("Unknown command"),
                "{first:?} {text}"
            );
            // The refused command dropped the question.
            for answer in ["red", "five minutes"] {
                assert_eq!(
                    say(&mut processor, answer),
                    closing("Unknown command"),
                    "{first:?} {text}"
                );
            }
            assert_eq!(
                processor.timers().requests,
                [] as [TimerCommand; 0],
                "{first:?} {text}"
            );
            assert!(processor.lamps().switched.is_empty(), "{first:?} {text}");
        }
    }
}

/// “star” starts a timer in every form that “start” does.
#[test]
fn should_start_a_timer_for_a_misheard_start() {
    for first in [None, Some("turn on the lamp"), Some("set a timer")] {
        for (text, amount) in [
            ("star a five minute timer", 5),
            ("star a timer for five minutes", 5),
            ("star the timer for two minutes", 2),
            ("star my ten minute timer", 10),
            ("star five minute timer", 5),
            ("star a minute timer", 1),
            ("pleas star a five minute timer", 5),
            ("star a five minute timer pleas", 5),
            ("star a fife minute tamer", 5),
        ] {
            let mut processor = timer_processor(RecordingTimers::default());
            if let Some(first) = first {
                assert_eq!(say(&mut processor, first).next, Next::AwaitAnswer);
            }
            assert_eq!(
                say(&mut processor, text).next,
                Next::EndConversation,
                "{first:?} {text}"
            );
            assert_eq!(
                processor.timers().requests,
                [TimerCommand::Start(minutes(amount))],
                "{first:?} {text}"
            );
            assert!(processor.lamps().switched.is_empty(), "{first:?} {text}");
        }
    }
}

#[test]
fn should_refuse_a_timer_it_cannot_time() {
    let mut processor = timer_processor(RecordingTimers::default());
    for text in [
        "set",
        "set a five minute",
        "cancel the five minute",
        "reset timer",
        "restart a timer",
        "set it for five minutes",
        "set a timer for five",
        "set a timer for zero minutes",
        "set a timer for zero point five minutes",
        "set a timer for minus five minutes",
        "set a timer for −five minutes",
        "cancel the -five minute timer",
        "set the -five minute timer",
        "start my zero minute timer",
        "cancel a -five minute timer",
        "cancel a zero point five minute timer",
        "set a timer for -five minutes pleas",
        "set a timer for −five minutes pleas",
        "cancel the -five minute timer pleas",
        "cancel the timer for -five minutes pleas",
        "pleas set a timer for -five minutes",
        "pleas cancel the -five minute timer",
        "set a timer for a million and five minutes",
        "cancel the billion and five minute timer",
        "cancel the zero point five minute timer",
        "cancel the negative five minute timer",
        "set a timer for -5 minutes",
        "set a timer for .5 minutes",
        "cancel the 5.5-minute timer",
        "set a timer for five minutes and ten seconds",
        "set a timer for one hundred five minutes",
        "set a timer for one fifty minutes",
        "set a timer for half an hour",
        "set a timer for an hour and a half",
        "turn on the timer",
        "turn on the timer pleas",
        "pleas turn on the timer",
        "start a five minute lamp",
    ] {
        assert_eq!(
            say(&mut processor, text),
            closing("Unknown command"),
            "{text}"
        );
    }
    assert_eq!(processor.timers().requests, [] as [TimerCommand; 0]);
    assert_eq!(processor.lamps().switched, [] as [(LampId, Action); 0]);
}

#[test]
fn should_remember_the_last_lamp_after_a_timer() {
    let mut processor = timer_processor(RecordingTimers::default());
    say(&mut processor, "turn on the red lamp");
    say(&mut processor, "set a timer for five minutes");
    assert_eq!(
        say(&mut processor, "turn it off"),
        closing("Red lamp turned off")
    );
}

#[test]
fn should_ask_for_a_missing_duration_and_use_the_answer() {
    let five = minutes(5);
    for (command, ask, answer, reply, request) in [
        (
            "Set a timer.",
            "For how long?",
            "Five minutes.",
            "Five-minute timer started",
            TimerCommand::Start(five),
        ),
        (
            "start the timer for",
            "For how long?",
            "For five minutes, please.",
            "Five-minute timer started",
            TimerCommand::Start(five),
        ),
        (
            "start the timer for please",
            "For how long?",
            "five minutes",
            "Five-minute timer started",
            TimerCommand::Start(five),
        ),
        (
            "sat a tamer pleas",
            "For how long?",
            "pleas fife minuets",
            "Five-minute timer started",
            TimerCommand::Start(five),
        ),
        (
            "sat a tamer",
            "For how long?",
            "fife minuets",
            "Five-minute timer started",
            TimerCommand::Start(five),
        ),
        (
            "cancel the timer",
            "How long is the timer?",
            "five minutes",
            "Five-minute timer cancelled",
            TimerCommand::Cancel(five),
        ),
        (
            "stop my timer",
            "How long is the timer?",
            "five-minute",
            "Five-minute timer cancelled",
            TimerCommand::Cancel(five),
        ),
        (
            "set a timer pleas",
            "For how long?",
            "five minutes",
            "Five-minute timer started",
            TimerCommand::Start(five),
        ),
        (
            "cancel the timer pleas",
            "How long is the timer?",
            "five minutes",
            "Five-minute timer cancelled",
            TimerCommand::Cancel(five),
        ),
        (
            "pleas set a timer",
            "For how long?",
            "five minutes",
            "Five-minute timer started",
            TimerCommand::Start(five),
        ),
        (
            "pleas cancel the timer",
            "How long is the timer?",
            "five minutes",
            "Five-minute timer cancelled",
            TimerCommand::Cancel(five),
        ),
    ] {
        let mut processor = timer_processor(RecordingTimers::default());
        assert_eq!(say(&mut processor, command), question(ask), "{command}");
        assert_eq!(
            processor.timers().requests,
            [] as [TimerCommand; 0],
            "{command}"
        );
        assert_eq!(say(&mut processor, answer), closing(reply), "{command}");
        assert_eq!(processor.timers().requests, [request], "{command}");
    }
}

#[test]
fn should_repeat_the_duration_question_until_the_answer_is_valid() {
    let mut processor = timer_processor(RecordingTimers::default());
    assert_eq!(
        say(&mut processor, "set a timer"),
        question("For how long?")
    );
    for answer in [
        "five",
        "zero minutes",
        "zero point five minutes",
        "-five minutes",
        "−five minutes",
        ".5 minutes",
        "not five minutes",
        "one hundred five minutes",
        "five minutes and ten seconds",
        "the red lamp",
        "what time is it",
    ] {
        assert_eq!(
            say(&mut processor, answer),
            question("For how long?"),
            "{answer}"
        );
    }
    assert_eq!(processor.timers().requests, [] as [TimerCommand; 0]);
    assert_eq!(
        say(&mut processor, "two minutes"),
        closing("Two-minute timer started")
    );
}

#[test]
fn should_replace_an_unfinished_command_with_a_new_one() {
    let mut processor = timer_processor(RecordingTimers::default());
    assert_eq!(
        say(&mut processor, "turn on the lamp").next,
        Next::AwaitAnswer
    );
    assert_eq!(
        say(&mut processor, "set a timer"),
        question("For how long?")
    );
    assert_eq!(
        say(&mut processor, "switch on the red lamp"),
        closing("Red lamp turned on")
    );
    assert_eq!(
        say(&mut processor, "five minutes"),
        closing("Unknown command")
    );
    assert_eq!(processor.timers().requests, [] as [TimerCommand; 0]);
    assert_eq!(processor.lamps().switched, [(RED_LAMP, Action::TurnOn)]);
}

#[test]
fn should_drop_an_unfinished_timer_on_cancel() {
    for (cancel, expected) in [
        (
            Request::Transcript("Never mind.".into()),
            Some(closing("Cancelled")),
        ),
        (
            Request::Transcript("never mind pleas".into()),
            Some(closing("Cancelled")),
        ),
        (Request::Cancel, None),
    ] {
        let mut processor = timer_processor(RecordingTimers::default());
        assert_eq!(
            say(&mut processor, "cancel the timer").next,
            Next::AwaitAnswer
        );
        assert_eq!(
            embassy_futures::block_on(processor.handle(cancel)),
            expected
        );
        assert_eq!(
            say(&mut processor, "five minutes"),
            closing("Unknown command")
        );
        assert_eq!(processor.timers().requests, [] as [TimerCommand; 0]);
    }
}

#[test]
fn should_drop_the_question_when_a_transcript_is_too_long() {
    let mut processor = timer_processor(RecordingTimers::default());
    assert_eq!(say(&mut processor, "set a timer").next, Next::AwaitAnswer);
    assert_eq!(
        say(&mut processor, &"five minutes ".repeat(20)),
        closing("Unknown command")
    );
    assert_eq!(
        say(&mut processor, "five minutes"),
        closing("Unknown command")
    );
    assert_eq!(processor.timers().requests, [] as [TimerCommand; 0]);
}

#[test]
fn should_ask_which_lamp_when_a_command_names_none() {
    for (command, answer, reply, switched) in [
        (
            "turn on",
            "red",
            "Red lamp turned on",
            (RED_LAMP, Action::TurnOn),
        ),
        (
            "Turn off, please.",
            "the blue one",
            "Blue lamp turned off",
            (BLUE_LAMP, Action::TurnOff),
        ),
        (
            "pleas turn on",
            "red",
            "Red lamp turned on",
            (RED_LAMP, Action::TurnOn),
        ),
        (
            "pleas tern on",
            "red",
            "Red lamp turned on",
            (RED_LAMP, Action::TurnOn),
        ),
        (
            "turn off pleas",
            "blue",
            "Blue lamp turned off",
            (BLUE_LAMP, Action::TurnOff),
        ),
    ] {
        let mut processor = processor(&LAMPS, RecordingLamps::default());
        for text in [command, "the timer", "the kitchen lamp"] {
            assert_eq!(
                say(&mut processor, text),
                question("Which lamp, the red lamp or the blue lamp?"),
                "{text}"
            );
        }
        assert_eq!(say(&mut processor, answer), closing(reply), "{command}");
        assert_eq!(processor.lamps().switched, [switched], "{command}");
    }
}

#[test]
fn should_ask_which_lamp_when_the_catalog_has_no_common_name() {
    let mut processor = processor(&NAMED_LAMPS, RecordingLamps::default());
    assert_eq!(say(&mut processor, "turn on"), question("Which lamp?"));
    assert_eq!(say(&mut processor, "the attic"), question("Which lamp?"));
    assert_eq!(
        say(&mut processor, "the floor lamp"),
        closing("Floor lamp turned on")
    );
    assert_eq!(processor.lamps().switched, [(2, Action::TurnOn)]);
}

#[test]
fn should_replace_a_question_with_a_polite_unfinished_command() {
    for first in ["set a timer", "turn on the lamp"] {
        let mut processor = timer_processor(RecordingTimers::default());
        assert_eq!(say(&mut processor, first).next, Next::AwaitAnswer);
        assert_eq!(
            say(&mut processor, "pleas cancel the timer"),
            question("How long is the timer?"),
            "{first}"
        );
        assert_eq!(
            say(&mut processor, "five minutes"),
            closing("Five-minute timer cancelled"),
            "{first}"
        );
        assert_eq!(
            processor.timers().requests,
            [TimerCommand::Cancel(minutes(5))],
            "{first}"
        );
        assert!(processor.lamps().switched.is_empty(), "{first}");
    }
}

#[test]
fn should_read_it_as_the_last_lamp_when_no_name_offers_a_choice() {
    let mut processor = processor(&NAMED_LAMPS, RecordingLamps::default());
    assert_eq!(say(&mut processor, "turn off"), question("Which lamp?"));
    assert_eq!(
        say(&mut processor, "it"),
        question("Please say the command again and name the lamp")
    );
    assert_eq!(
        say(&mut processor, "turn on the desk lamp"),
        closing("Desk lamp turned on")
    );
    assert_eq!(say(&mut processor, "turn off"), question("Which lamp?"));
    assert_eq!(say(&mut processor, "it"), closing("Desk lamp turned off"));
    assert_eq!(
        processor.lamps().switched,
        [(1, Action::TurnOn), (1, Action::TurnOff)]
    );
}

#[test]
fn should_ask_for_a_named_lamp_when_too_many_share_a_name() {
    static FIVE_LAMPS: TargetCatalog<LampId> = targets! {
        device Red = 1, "red lamp" {}
        device Blue = 2, "blue lamp" {}
        device Green = 3, "green lamp" {}
        device Desk = 4, "desk lamp" {}
        device Floor = 5, "floor lamp" {}
        choose "lamp" from [Red, Blue, Green, Desk, Floor];
    };
    for text in ["turn on the lamp", "turn on"] {
        let mut processor = processor(&FIVE_LAMPS, RecordingLamps::default());
        assert_eq!(
            say(&mut processor, text),
            question("Please say the command again and name the lamp"),
            "{text}"
        );
        assert_eq!(
            say(&mut processor, "turn on the desk lamp"),
            closing("Desk lamp turned on"),
            "{text}"
        );
        assert_eq!(processor.lamps().switched, [(4, Action::TurnOn)], "{text}");
    }
}

#[test]
fn should_switch_the_only_lamp_when_a_command_names_none() {
    let mut processor = processor(&ONE_LAMP, RecordingLamps::default());
    assert_eq!(say(&mut processor, "turn on"), closing("Lamp turned on"));
    assert_eq!(processor.lamps().switched, [(1, Action::TurnOn)]);
}

/// The word after a misheard “please” is the verb that the user said, so “get” is
/// not read as the “set” that it is corrected to.
#[test]
fn should_repeat_the_lamp_question_after_a_polite_unsupported_timer_request() {
    let mut processor = timer_processor(RecordingTimers::default());
    let which = question("Which lamp, the red lamp or the blue lamp?");
    assert_eq!(say(&mut processor, "turn on the lamp"), which);
    assert_eq!(
        say(&mut processor, "pleas get a timer for five minutes"),
        which
    );
    assert_eq!(say(&mut processor, "red"), closing("Red lamp turned on"));
    assert_eq!(processor.lamps().switched, [(RED_LAMP, Action::TurnOn)]);
    assert_eq!(processor.timers().requests, [] as [TimerCommand; 0]);
}

#[test]
fn should_not_pick_a_lamp_with_it_while_choosing() {
    for previous in [None, Some("turn on the red lamp")] {
        let mut processor = processor(&LAMPS, RecordingLamps::default());
        if let Some(command) = previous {
            assert_eq!(say(&mut processor, command), closing("Red lamp turned on"));
        }
        for text in ["turn off", "it"] {
            assert_eq!(
                say(&mut processor, text),
                question("Which lamp, the red lamp or the blue lamp?"),
                "{previous:?} {text}"
            );
        }
        assert_eq!(
            say(&mut processor, "blue"),
            closing("Blue lamp turned off"),
            "{previous:?}"
        );
        assert_eq!(
            processor.lamps().switched.last(),
            Some(&(BLUE_LAMP, Action::TurnOff)),
            "{previous:?}"
        );
    }
}
