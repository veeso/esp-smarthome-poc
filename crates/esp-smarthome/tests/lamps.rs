//! Switches the red and blue lamps of the real catalog through `CommandProcessor`,
//! on a simulated board with a red and a blue lamp LED and a green indicator LED.

use std::cell::RefCell;
use std::rc::Rc;

use esp_agent::{Embedder, Knowledge, Model, model};
use esp_smarthome::command_processor::{CommandProcessor, SwitchError, VoiceCommand};
use esp_smarthome::lamps::{LAMPS, Lamps, Power};
use esp_smarthome::protocol::{Next, Request, SpokenReply};
use esp_smarthome::timers::{TimerCommand, TimerControl, TimerError};

static POTION: Model = model!("../../models/potion-base-2M");

/// The LEDs of the board. `VoiceInput` owns the green one, so lamp commands
/// must never change it.
#[derive(Debug, Default)]
struct Board {
    red: LampLed,
    blue: LampLed,
    green: bool,
    broken: bool,
}

/// The state of one lamp LED, and the times it was asked to switch.
#[derive(Debug, Default)]
struct LampLed {
    on: bool,
    switches: usize,
}

/// The color of a simulated lamp LED.
#[derive(Debug, Clone, Copy)]
enum Color {
    Red,
    Blue,
}

/// One lamp LED of a shared board.
#[derive(Debug)]
struct SimulatedLamp {
    board: Rc<RefCell<Board>>,
    color: Color,
}

impl SimulatedLamp {
    fn new(board: &Rc<RefCell<Board>>, color: Color) -> Self {
        Self {
            board: Rc::clone(board),
            color,
        }
    }
}

impl Power for SimulatedLamp {
    fn set_power(&mut self, on: bool) -> Result<(), SwitchError> {
        let mut board = self.board.borrow_mut();
        let broken = board.broken;
        let led = match self.color {
            Color::Red => &mut board.red,
            Color::Blue => &mut board.blue,
        };
        led.switches += 1;
        if broken {
            return Err(SwitchError);
        }
        led.on = on;
        Ok(())
    }
}

/// Refuses every timer; lamp scripts start none.
struct NoTimers;

impl TimerControl for NoTimers {
    async fn execute(&mut self, _: TimerCommand) -> Result<(), TimerError> {
        Err(TimerError::Full)
    }
}

/// Runs `script` on a fresh processor over `board`, and returns the replies.
fn converse(board: &Rc<RefCell<Board>>, script: &[Request]) -> Vec<Option<SpokenReply>> {
    let knowledge = Knowledge::<VoiceCommand>::new(Embedder::new(POTION));
    let lamps = Lamps::new(
        SimulatedLamp::new(board, Color::Red),
        SimulatedLamp::new(board, Color::Blue),
    );
    let mut processor = CommandProcessor::new(POTION, &knowledge, &LAMPS, lamps, NoTimers)
        .expect("the store uses potion-base-2M");
    script
        .iter()
        .cloned()
        .map(|request| embassy_futures::block_on(processor.handle(request)))
        .collect()
}

fn say(text: &str) -> Request {
    Request::Transcript(text.into())
}

fn closing(text: &str) -> SpokenReply {
    SpokenReply {
        text: text.into(),
        next: Next::EndConversation,
    }
}

/// A board with the green indicator lit, as it is while a command is handled.
fn listening_board() -> Rc<RefCell<Board>> {
    Rc::new(RefCell::new(Board {
        green: true,
        ..Board::default()
    }))
}

#[test]
fn should_start_off_and_switch_the_red_lamp_on_and_off() {
    let board = listening_board();
    assert!(!board.borrow().red.on);
    let replies = converse(&board, &[say("turn on the red lamp")]);
    assert_eq!(replies, [Some(closing("Red lamp turned on"))]);
    assert!(board.borrow().red.on);

    let replies = converse(&board, &[say("Turn the red lamp off.")]);
    assert_eq!(replies, [Some(closing("Red lamp turned off"))]);
    let board = board.borrow();
    assert!(!board.red.on);
    assert!(board.green, "the green indicator belongs to VoiceInput");
    assert_eq!(board.red.switches, 2);
    assert_eq!(board.blue.switches, 0);
}

#[test]
fn should_keep_the_red_lamp_on_when_asked_twice() {
    let board = listening_board();
    let replies = converse(
        &board,
        &[say("turn on the red lamp"), say("turn on the red lamp")],
    );
    assert_eq!(
        replies,
        [
            Some(closing("Red lamp turned on")),
            Some(closing("Red lamp turned on"))
        ]
    );
    assert!(board.borrow().red.on);
}

#[test]
fn should_start_off_and_switch_the_blue_lamp_on_and_off() {
    let board = listening_board();
    assert!(!board.borrow().blue.on);
    let replies = converse(&board, &[say("turn on the blue lamp")]);
    assert_eq!(replies, [Some(closing("Blue lamp turned on"))]);
    assert!(board.borrow().blue.on);

    let replies = converse(&board, &[say("turn off the blue lamp")]);
    assert_eq!(replies, [Some(closing("Blue lamp turned off"))]);
    let board = board.borrow();
    assert!(!board.blue.on);
    assert!(board.green, "the green indicator belongs to VoiceInput");
    assert_eq!(board.blue.switches, 2);
    assert_eq!(board.red.switches, 0);
}

#[test]
fn should_reply_failure_and_keep_the_lamps_when_the_leds_fail() {
    let board = listening_board();
    board.borrow_mut().broken = true;
    let replies = converse(
        &board,
        &[say("turn on the red lamp"), say("turn on the blue lamp")],
    );
    assert_eq!(
        replies,
        [
            Some(closing("Could not turn on the red lamp")),
            Some(closing("Could not turn on the blue lamp"))
        ]
    );
    let board = board.borrow();
    assert!(!board.red.on);
    assert!(!board.blue.on);
}

#[test]
fn should_leave_the_lamps_alone_while_only_looking_them_up() {
    let board = listening_board();
    let replies = converse(&board, &[say("turn on the lamp"), Request::Cancel]);
    assert_eq!(
        replies[0].as_ref().map(|reply| reply.next),
        Some(Next::AwaitAnswer)
    );
    assert_eq!(replies[1], None);
    let board = board.borrow();
    assert_eq!(board.red.switches, 0);
    assert_eq!(board.blue.switches, 0);
}
