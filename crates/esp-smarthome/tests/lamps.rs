//! Switches the red and blue lamps of the real catalog through `CommandProcessor`,
//! on a simulated board with a red lamp LED and a green indicator LED.

use std::cell::RefCell;
use std::rc::Rc;

use esp_agent::{Embedder, Knowledge, Model, model};
use esp_smarthome::command_processor::{Action, CommandProcessor, SwitchError};
use esp_smarthome::lamps::{LAMPS, Lamps, Power};
use esp_smarthome::protocol::{Next, Request, SpokenReply};
use esp_smarthome::timers::{TimerCommand, TimerControl, TimerError};

static POTION: Model = model!("../../models/potion-base-2M");

/// The LEDs of the board. `VoiceInput` owns the green one, so lamp commands
/// must never change it.
#[derive(Debug, Default)]
struct Board {
    red: bool,
    green: bool,
    red_switches: usize,
    broken: bool,
}

/// The red lamp LED of a shared board.
#[derive(Debug)]
struct SimulatedRed(Rc<RefCell<Board>>);

impl Power for SimulatedRed {
    fn set_power(&mut self, on: bool) -> Result<(), SwitchError> {
        let mut board = self.0.borrow_mut();
        board.red_switches += 1;
        if board.broken {
            return Err(SwitchError);
        }
        board.red = on;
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
    let knowledge = Knowledge::<Action>::new(Embedder::new(POTION));
    let lamps = Lamps::new(SimulatedRed(Rc::clone(board)));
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
    assert!(!board.borrow().red);
    let replies = converse(&board, &[say("turn on the red lamp")]);
    assert_eq!(replies, [Some(closing("Red lamp turned on"))]);
    assert!(board.borrow().red);

    let replies = converse(&board, &[say("Turn the red lamp off.")]);
    assert_eq!(replies, [Some(closing("Red lamp turned off"))]);
    let board = board.borrow();
    assert!(!board.red);
    assert!(board.green, "the green indicator belongs to VoiceInput");
    assert_eq!(board.red_switches, 2);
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
    assert!(board.borrow().red);
}

#[test]
fn should_switch_the_blue_lamp_without_touching_the_leds() {
    let board = listening_board();
    board.borrow_mut().red = true;
    let replies = converse(
        &board,
        &[say("turn off the blue lamp"), say("turn on the blue lamp")],
    );
    assert_eq!(
        replies,
        [
            Some(closing("Blue lamp turned off")),
            Some(closing("Blue lamp turned on"))
        ]
    );
    let board = board.borrow();
    assert!(board.red);
    assert!(board.green);
    assert_eq!(board.red_switches, 0);
}

#[test]
fn should_reply_failure_and_keep_the_red_lamp_when_the_led_fails() {
    let board = listening_board();
    board.borrow_mut().broken = true;
    let replies = converse(&board, &[say("turn on the red lamp")]);
    assert_eq!(replies, [Some(closing("Could not turn on the red lamp"))]);
    assert!(!board.borrow().red);
}

#[test]
fn should_leave_the_red_lamp_alone_while_only_looking_it_up() {
    let board = listening_board();
    let replies = converse(&board, &[say("turn on the lamp"), Request::Cancel]);
    assert_eq!(
        replies[0].as_ref().map(|reply| reply.next),
        Some(Next::AwaitAnswer)
    );
    assert_eq!(replies[1], None);
    let board = board.borrow();
    assert!(!board.red);
    assert_eq!(board.red_switches, 0);
}
