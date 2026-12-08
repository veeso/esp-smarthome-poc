//! Test doubles of the devices, for tests on a regular computer.
//!
//! The doubles never wait: their futures are ready on the first poll.

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::convert::Infallible;

use crate::{BLOCK_SAMPLES, MicError, Microphone, Speaker, SpeakerError, Switch};

/// An LED that only remembers whether it is on.
#[derive(Clone, Copy, Debug, Default)]
pub struct MockLed {
    on: bool,
}

impl MockLed {
    /// An LED that is off.
    #[must_use]
    pub const fn new() -> Self {
        Self { on: false }
    }
}

impl Switch for MockLed {
    type Error = Infallible;

    fn turn_on(&mut self) -> Result<(), Self::Error> {
        self.on = true;
        Ok(())
    }

    fn turn_off(&mut self) -> Result<(), Self::Error> {
        self.on = false;
        Ok(())
    }

    fn is_on(&self) -> bool {
        self.on
    }
}

/// The state that the microphone and the speaker share, like the real bus.
#[derive(Debug, Default)]
struct Bus {
    capturing: bool,
    amplifier_on: bool,
}

/// A microphone that delivers scripted blocks.
#[derive(Debug)]
pub struct MockMicrophone {
    bus: Rc<RefCell<Bus>>,
    blocks: alloc::vec::IntoIter<[i16; BLOCK_SAMPLES]>,
    failure: Option<MicError>,
}

impl MockMicrophone {
    /// Makes the next [`Microphone::start`] fail with `error`.
    pub const fn fail_next_start(&mut self, error: MicError) {
        self.failure = Some(error);
    }
}

impl Drop for MockMicrophone {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Microphone for MockMicrophone {
    #[expect(
        clippy::unused_async_trait_impl,
        reason = "the test double finishes at once"
    )]
    async fn start(&mut self) -> Result<(), MicError> {
        self.stop();
        let mut bus = self.bus.borrow_mut();
        bus.amplifier_on = false;
        if let Some(error) = self.failure.take() {
            return Err(error);
        }
        bus.capturing = true;
        Ok(())
    }

    fn stop(&mut self) {
        self.bus.borrow_mut().capturing = false;
    }

    fn is_running(&self) -> bool {
        self.bus.borrow().capturing
    }

    #[expect(
        clippy::unused_async_trait_impl,
        reason = "the test double finishes at once"
    )]
    async fn read_block(&mut self, out: &mut [i16; BLOCK_SAMPLES]) -> Result<(), MicError> {
        if !self.is_running() {
            return Err(MicError::Dma);
        }
        let block = self.blocks.next().ok_or(MicError::Dma)?;
        *out = block;
        Ok(())
    }
}

/// A speaker that records what it plays.
#[derive(Debug)]
pub struct MockSpeaker {
    bus: Rc<RefCell<Bus>>,
    played: Vec<Vec<i16>>,
}

impl MockSpeaker {
    /// The phrases played so far, oldest first.
    #[must_use]
    pub fn played(&self) -> &[Vec<i16>] {
        &self.played
    }
}

impl Switch for MockSpeaker {
    type Error = SpeakerError;

    fn turn_on(&mut self) -> Result<(), SpeakerError> {
        let mut bus = self.bus.borrow_mut();
        if bus.capturing {
            return Err(SpeakerError::Busy);
        }
        bus.amplifier_on = true;
        Ok(())
    }

    fn turn_off(&mut self) -> Result<(), SpeakerError> {
        self.bus.borrow_mut().amplifier_on = false;
        Ok(())
    }

    fn is_on(&self) -> bool {
        self.bus.borrow().amplifier_on
    }
}

impl Speaker for MockSpeaker {
    #[expect(
        clippy::unused_async_trait_impl,
        reason = "the test double finishes at once"
    )]
    async fn play(&mut self, pcm: &[i16]) -> Result<(), SpeakerError> {
        if !self.is_on() {
            return Err(SpeakerError::Shutdown);
        }
        if !pcm.is_empty() {
            self.played.push(pcm.to_vec());
        }
        Ok(())
    }
}

/// A microphone that delivers `blocks` and the speaker that shares its bus.
///
/// The bus starts idle, with the amplifier off. Like the real bus, a capture
/// shuts the amplifier down and keeps it down.
#[must_use]
pub fn mock_audio(blocks: Vec<[i16; BLOCK_SAMPLES]>) -> (MockMicrophone, MockSpeaker) {
    let bus = Rc::new(RefCell::new(Bus::default()));
    let microphone = MockMicrophone {
        bus: Rc::clone(&bus),
        blocks: blocks.into_iter(),
        failure: None,
    };
    let speaker = MockSpeaker {
        bus,
        played: Vec::new(),
    };
    (microphone, speaker)
}

#[cfg(test)]
mod tests {
    use core::pin::pin;
    use core::task::{Context, Poll, Waker};

    use super::*;

    /// Polls a future of a double once; doubles never wait.
    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        match future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("a test double never waits"),
        }
    }

    #[test]
    fn should_switch_leds_independently() {
        let mut red = MockLed::new();
        let mut green = MockLed::new();
        assert_eq!(red.turn_on(), Ok(()));
        assert!(red.is_on() && !green.is_on());
        assert_eq!(green.turn_on(), Ok(()));
        assert_eq!(red.turn_off(), Ok(()));
        assert!(!red.is_on() && green.is_on());
    }

    #[test]
    fn should_deliver_scripted_blocks_only_while_capturing() {
        let (mut mic, _speaker) = mock_audio(vec![[1; BLOCK_SAMPLES], [2; BLOCK_SAMPLES]]);
        let mut block = [0; BLOCK_SAMPLES];
        assert_eq!(block_on(mic.read_block(&mut block)), Err(MicError::Dma));
        assert_eq!(block_on(mic.start()), Ok(()));
        assert!(mic.is_running());
        assert_eq!(block_on(mic.read_block(&mut block)), Ok(()));
        assert_eq!(block, [1; BLOCK_SAMPLES]);
        mic.stop();
        assert!(!mic.is_running());
        assert_eq!(block_on(mic.read_block(&mut block)), Err(MicError::Dma));
        assert_eq!(
            block, [1; BLOCK_SAMPLES],
            "a failed read leaves the block as it was"
        );
        block_on(mic.start()).unwrap();
        assert_eq!(block_on(mic.read_block(&mut block)), Ok(()));
        assert_eq!(block, [2; BLOCK_SAMPLES]);
        assert_eq!(block_on(mic.read_block(&mut block)), Err(MicError::Dma));
    }

    #[test]
    fn should_recover_from_a_failed_start() {
        let (mut mic, mut speaker) = mock_audio(vec![[3; BLOCK_SAMPLES]]);
        speaker.turn_on().unwrap();
        mic.fail_next_start(MicError::Overrun);
        assert_eq!(block_on(mic.start()), Err(MicError::Overrun));
        assert!(!mic.is_running());
        assert!(!speaker.is_on());
        assert_eq!(block_on(mic.start()), Ok(()));
        assert!(mic.is_running());
    }

    #[test]
    fn should_refuse_to_play_while_shut_down() {
        let (_mic, mut speaker) = mock_audio(Vec::new());
        assert!(!speaker.is_on());
        assert_eq!(block_on(speaker.play(&[1, 2])), Err(SpeakerError::Shutdown));
        assert_eq!(block_on(speaker.play(&[])), Err(SpeakerError::Shutdown));
        assert_eq!(speaker.played(), [] as [Vec<i16>; 0]);
    }

    #[test]
    fn should_not_record_empty_playback() {
        let (_mic, mut speaker) = mock_audio(Vec::new());
        speaker.turn_on().unwrap();

        assert_eq!(block_on(speaker.play(&[])), Ok(()));
        assert_eq!(speaker.played(), [] as [Vec<i16>; 0]);
        assert!(speaker.is_on());
    }

    #[test]
    fn should_play_while_enabled_and_then_shut_down() {
        let (_mic, mut speaker) = mock_audio(Vec::new());
        assert_eq!(speaker.turn_on(), Ok(()));
        assert_eq!(block_on(speaker.play(&[1, -2, 3])), Ok(()));
        assert_eq!(speaker.turn_off(), Ok(()));
        assert!(!speaker.is_on());
        assert_eq!(speaker.played(), [vec![1, -2, 3]]);
    }

    #[test]
    fn should_keep_the_amplifier_shut_down_while_capturing() {
        let (mut mic, mut speaker) = mock_audio(Vec::new());
        speaker.turn_on().unwrap();
        block_on(mic.start()).unwrap();
        assert!(
            !speaker.is_on(),
            "starting a capture shuts the amplifier down"
        );
        assert_eq!(speaker.turn_on(), Err(SpeakerError::Busy));
        assert_eq!(block_on(speaker.play(&[1])), Err(SpeakerError::Shutdown));
        assert_eq!(block_on(speaker.play(&[])), Err(SpeakerError::Shutdown));
        mic.stop();
        assert_eq!(speaker.turn_on(), Ok(()));
        assert!(speaker.is_on());
    }

    #[test]
    fn should_release_the_bus_when_the_microphone_is_dropped() {
        let (mut mic, mut speaker) = mock_audio(Vec::new());
        block_on(mic.start()).unwrap();
        assert_eq!(speaker.turn_on(), Err(SpeakerError::Busy));
        drop(mic);
        assert!(!speaker.is_on());
        assert_eq!(speaker.turn_on(), Ok(()));
    }
}
