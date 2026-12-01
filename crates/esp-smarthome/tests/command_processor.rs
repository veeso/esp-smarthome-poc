//! Interprets lamp commands through esp-agent with potion-base-2M and recording lamps.

use esp_agent::{Embedder, Knowledge, Model, TargetCatalog, TargetId, model, targets};
use esp_smarthome::command_processor::{Action, CommandProcessor, LampSwitch, SwitchError};
use esp_smarthome::protocol::{Next, Request, SpokenReply};

static POTION: Model = model!("../../models/potion-base-2M");

/// One lamp, so “the lamp” names it.
static ONE_LAMP: TargetCatalog = targets! {
    device Lamp = 1, "lamp" {}
};

/// Two lamps that “lamp” could mean.
static TWO_LAMPS: TargetCatalog = targets! {
    device Red = 1, "red lamp" { replies ["red", "red one"]; }
    device Blue = 2, "blue lamp" { replies ["blue", "blue one"]; }
    choose "lamp" from [Red, Blue];
};

const RED: TargetId = 1;
const BLUE: TargetId = 2;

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

fn knowledge() -> Knowledge<Action> {
    Knowledge::new(Embedder::new(POTION))
}

fn processor<'k>(
    knowledge: &'k Knowledge<Action>,
    catalog: &'k TargetCatalog,
    lamps: RecordingLamps,
) -> CommandProcessor<'k, RecordingLamps> {
    CommandProcessor::new(POTION, knowledge, catalog, lamps).expect("the store uses potion-base-2M")
}

/// Sends a transcript; every transcript must get exactly one reply.
fn say(processor: &mut CommandProcessor<'_, RecordingLamps>, text: &str) -> SpokenReply {
    processor
        .handle(Request::Transcript(text.into()))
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
    let mut processor = processor(&store, &TWO_LAMPS, RecordingLamps::default());
    for text in ["open the door", "what time is it", "turn on"] {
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
    let mut processor = processor(&store, &TWO_LAMPS, RecordingLamps::default());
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
    let mut processor = processor(&store, &TWO_LAMPS, lamps);
    assert_eq!(
        say(&mut processor, "turn on the red lamp"),
        closing("Could not turn on the red lamp")
    );
    assert_eq!(processor.lamps().switched, [(RED, Action::TurnOn)]);
}

#[test]
fn should_ask_which_lamp_and_switch_the_answer() {
    let store = knowledge();
    let mut processor = processor(&store, &TWO_LAMPS, RecordingLamps::default());
    assert_eq!(
        say(&mut processor, "turn on the lamp"),
        question("Which lamp, the red lamp or the blue lamp?"),
    );
    assert!(processor.lamps().switched.is_empty());
    assert_eq!(
        say(&mut processor, "the blue one"),
        closing("Blue lamp turned on")
    );
    assert_eq!(processor.lamps().switched, [(BLUE, Action::TurnOn)]);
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
        let mut processor = processor(&store, &TWO_LAMPS, RecordingLamps::default());
        assert_eq!(
            say(&mut processor, "turn on the red lamp"),
            closing("Red lamp turned on")
        );
        assert_eq!(
            say(&mut processor, "turn off the lamp").next,
            Next::AwaitAnswer
        );
        assert_eq!(processor.handle(cancel), expected);
        assert_eq!(say(&mut processor, "blue"), closing("Unknown command"));
        assert_eq!(
            say(&mut processor, "turn it off"),
            closing("Red lamp turned off")
        );
        assert_eq!(
            processor.lamps().switched,
            [(RED, Action::TurnOn), (RED, Action::TurnOff)]
        );
    }
}

#[test]
fn should_switch_the_last_lamp_after_a_cancel() {
    let store = knowledge();
    let mut processor = processor(&store, &TWO_LAMPS, RecordingLamps::default());
    assert_eq!(
        say(&mut processor, "turn on the red lamp"),
        closing("Red lamp turned on")
    );
    assert_eq!(processor.handle(Request::Cancel), None);
    assert_eq!(
        say(&mut processor, "turn it off"),
        closing("Red lamp turned off")
    );
    assert_eq!(
        processor.lamps().switched,
        [(RED, Action::TurnOn), (RED, Action::TurnOff)]
    );
}

#[test]
fn should_ask_for_a_lamp_when_it_has_no_referent() {
    let store = knowledge();
    let mut processor = processor(&store, &TWO_LAMPS, RecordingLamps::default());
    assert_eq!(
        say(&mut processor, "turn it off"),
        question("Please say the command again and name the lamp"),
    );
    assert!(processor.lamps().switched.is_empty());
}

#[test]
fn should_ignore_a_polite_please() {
    let store = knowledge();
    let mut processor = processor(&store, &TWO_LAMPS, RecordingLamps::default());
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
            (RED, Action::TurnOn),
            (RED, Action::TurnOff),
            (BLUE, Action::TurnOn)
        ]
    );
}
