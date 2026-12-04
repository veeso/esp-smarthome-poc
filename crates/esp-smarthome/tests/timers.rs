//! Exercises timer requests and individual deadline tasks with a manually advanced clock.

use core::cell::{Cell, RefCell};
use core::future::{pending, ready};
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use esp_smarthome::protocol::{ANNOUNCEMENT_CAPACITY, Announcement};
use esp_smarthome::timers::{
    TimeUnit, TimerCommand, TimerDuration, TimerError, TimerWorkers, run_service,
};

fn minutes(amount: u8) -> TimerDuration {
    TimerDuration::new(amount, TimeUnit::Minute).unwrap()
}

#[test]
fn should_deliver_each_expiration_once_and_cancel_other_timers_while_the_queue_is_full() {
    let workers = TimerWorkers::<NoopRawMutex>::new();
    let commands = Channel::new();
    let outcomes = Channel::new();
    let announcements = Channel::new();
    let now = Cell::new(0);
    let starts = RefCell::new(Vec::new());
    let mut service = pin!(run_service(
        &workers,
        &commands,
        &outcomes,
        &announcements,
        || now.get(),
        |slot, deadline| starts.borrow_mut().push((slot, deadline))
    ));
    let mut context = Context::from_waker(Waker::noop());
    macro_rules! poll_service {
        () => {
            assert!(service.as_mut().poll(&mut context).is_pending())
        };
    }
    macro_rules! request {
        ($command:expr, $result:expr) => {{
            commands.try_send($command).unwrap();
            poll_service!();
            assert_eq!(outcomes.try_receive(), Ok($result));
        }};
    }

    let filler = Announcement {
        text: "earlier timer".into(),
    };
    for _ in 0..ANNOUNCEMENT_CAPACITY {
        announcements.try_send(filler.clone()).unwrap();
    }
    request!(TimerCommand::Start(minutes(2)), Ok(()));
    now.set(1_000);
    request!(TimerCommand::Start(minutes(5)), Ok(()));
    let [(two, 120_000), (five, 301_000)] = starts.borrow()[..] else {
        panic!("one worker must start at each deadline")
    };
    now.set(120_000);
    // At the deadline the timer has expired, whichever task polls first.
    request!(TimerCommand::Cancel(minutes(2)), Err(TimerError::NotFound));
    let mut elapsed = pin!(workers.wait(two, ready(())));
    assert_eq!(elapsed.as_mut().poll(&mut context), Poll::Ready(()));
    poll_service!();
    request!(TimerCommand::Cancel(minutes(2)), Err(TimerError::NotFound));
    commands.try_send(TimerCommand::Cancel(minutes(5))).unwrap();
    poll_service!();
    outcomes.try_receive().unwrap_err();
    // The worker runs late. Cancellation was accepted before it observed expiration.
    let mut cancelled = pin!(workers.wait(five, ready(())));
    assert_eq!(cancelled.as_mut().poll(&mut context), Poll::Ready(()));
    poll_service!();
    assert_eq!(outcomes.try_receive(), Ok(Ok(())));

    request!(TimerCommand::Start(minutes(1)), Ok(()));
    let &(reused, 180_000) = starts.borrow().last().unwrap() else {
        panic!("the replacement must have its own deadline")
    };
    assert_eq!(five, reused);
    let deadline = Signal::<NoopRawMutex, ()>::new();
    let mut replacement = pin!(workers.wait(reused, deadline.wait()));
    assert_eq!(replacement.as_mut().poll(&mut context), Poll::Pending);
    now.set(180_000);
    deadline.signal(());
    assert_eq!(replacement.as_mut().poll(&mut context), Poll::Ready(()));
    poll_service!();
    for _ in 0..ANNOUNCEMENT_CAPACITY {
        assert_eq!(announcements.try_receive(), Ok(filler.clone()));
        poll_service!();
    }
    assert_eq!(
        announcements.try_receive(),
        Ok(minutes(2).elapsed_announcement())
    );
    assert_eq!(
        announcements.try_receive(),
        Ok(minutes(1).elapsed_announcement())
    );
    poll_service!();
    announcements.try_receive().unwrap_err();
}

#[test]
fn should_acknowledge_voice_commands_and_cancel_the_oldest_matching_duration() {
    use esp_agent::{Embedder, Knowledge, Model, TargetId, model};
    use esp_smarthome::command_processor::{
        Action, CommandProcessor, LampSwitch, SwitchError, VoiceCommand,
    };
    use esp_smarthome::lamps::LAMPS;
    use esp_smarthome::protocol::Request;
    use esp_smarthome::timers::{MAX_TIMERS, TimerClient};

    static POTION: Model = model!("../../models/potion-base-2M");
    struct NoLamps;
    impl LampSwitch for NoLamps {
        fn switch(&mut self, _: TargetId, _: Action) -> Result<(), SwitchError> {
            panic!("a timer must not switch a lamp")
        }
    }

    let workers = TimerWorkers::<NoopRawMutex>::new();
    let commands = Channel::new();
    let outcomes = Channel::new();
    let announcements = Channel::new();
    let starts = RefCell::new(Vec::new());
    let now = Cell::new(0);
    let mut service = pin!(run_service(
        &workers,
        &commands,
        &outcomes,
        &announcements,
        || now.get(),
        |slot, deadline| starts.borrow_mut().push((slot, deadline))
    ));
    let knowledge = Knowledge::<VoiceCommand>::new(Embedder::new(POTION));
    let mut processor = CommandProcessor::new(
        POTION,
        &knowledge,
        &LAMPS,
        NoLamps,
        TimerClient::new(&commands, &outcomes),
    )
    .unwrap();
    let mut context = Context::from_waker(Waker::noop());
    for (number, (spoken, expected)) in [
        ("start a sixty-second timer", "Sixty-second timer started"),
        ("set a timer for one minute", "One-minute timer started"),
        ("set a timer for two minutes", "Two-minute timer started"),
        ("start a five-minute timer", "Five-minute timer started"),
        (
            "start a three-minute timer",
            "Cannot start another timer yet",
        ),
        ("cancel the one-minute timer", "One-minute timer cancelled"),
    ]
    .into_iter()
    .enumerate()
    {
        now.set(u64::try_from(number).unwrap() * 1_000);
        let mut reply = pin!(processor.handle(Request::Transcript(spoken.into())));
        assert!(reply.as_mut().poll(&mut context).is_pending());
        assert!(service.as_mut().poll(&mut context).is_pending());
        if spoken.starts_with("cancel") {
            assert!(reply.as_mut().poll(&mut context).is_pending());
            let oldest = starts.borrow()[0].0;
            let mut worker = pin!(workers.wait(oldest, pending()));
            assert_eq!(worker.as_mut().poll(&mut context), Poll::Ready(()));
            assert!(service.as_mut().poll(&mut context).is_pending());
        }
        let Poll::Ready(Some(reply)) = reply.as_mut().poll(&mut context) else {
            panic!("the applied command needs an acknowledged reply")
        };
        assert_eq!(reply.text, expected);
    }
    assert_eq!(starts.borrow().len(), MAX_TIMERS);
    // All surviving deadline tasks wake before the service polls them.
    for &(slot, _) in starts.borrow()[1..].iter().rev() {
        let mut worker = pin!(workers.wait(slot, ready(())));
        assert_eq!(worker.as_mut().poll(&mut context), Poll::Ready(()));
    }
    assert!(service.as_mut().poll(&mut context).is_pending());
    for expected in [
        "Your one-minute timer has elapsed",
        "Your two-minute timer has elapsed",
        "Your five-minute timer has elapsed",
    ] {
        assert_eq!(announcements.try_receive().unwrap().text, expected);
    }
    announcements.try_receive().unwrap_err();
}
