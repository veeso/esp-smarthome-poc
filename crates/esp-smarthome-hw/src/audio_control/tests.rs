use core::cell::RefCell;
use core::future::poll_fn;
use core::pin::pin;
use core::sync::atomic::{AtomicBool, Ordering};
use core::task::{Context, Poll, Waker};
use std::rc::Rc;
use std::sync::Arc;
use std::task::Wake;

use embassy_sync::blocking_mutex::raw::NoopRawMutex;

use super::*;

type Bus = Mutex<NoopRawMutex, TestBus>;

#[derive(Default)]
struct WakeFlag(AtomicBool);

impl Wake for WakeFlag {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Dma {
    ring: Vec<u8>,
    read: usize,
    write: usize,
    queued: usize,
    sent: Vec<u8>,
    refill_pending: bool,
    space_error: Option<SpeakerError>,
    end_error: Option<SpeakerError>,
    end_signaled: bool,
}

impl Dma {
    fn drain_descriptor(&mut self) {
        assert!(self.queued >= DMA_CHUNK_BYTES);
        self.sent
            .extend_from_slice(&self.ring[self.read..self.read + DMA_CHUNK_BYTES]);
        self.read = (self.read + DMA_CHUNK_BYTES) % DMA_BYTES;
        self.queued -= DMA_CHUNK_BYTES;
    }

    fn drain_all(&mut self) {
        while self.queued > 0 {
            self.drain_descriptor();
        }
    }
}

struct Transfer(Rc<RefCell<Dma>>);

impl Tx for Transfer {
    fn available_bytes(&mut self) -> usize {
        DMA_BYTES - self.0.borrow().queued
    }

    fn push(&mut self, frames: &mut SpeechFrames<'_>) -> usize {
        let mut dma = self.0.borrow_mut();
        let start = dma.write;
        let end = (start + DMA_BYTES - dma.queued).min(DMA_BYTES);
        let count = frames.fill(&mut dma.ring[start..end]);
        dma.write = (start + count) % DMA_BYTES;
        dma.queued += count;
        count
    }

    async fn wait_for_space(&mut self) -> Result<(), SpeakerError> {
        poll_fn(|_| {
            let mut dma = self.0.borrow_mut();
            if let Some(error) = dma.space_error {
                Poll::Ready(Err(error))
            } else if dma.queued < DMA_BYTES {
                Poll::Ready(Ok(()))
            } else {
                dma.refill_pending = true;
                Poll::Pending
            }
        })
        .await
    }

    async fn wait_for_end(&mut self) -> Result<(), SpeakerError> {
        poll_fn(|_| {
            let dma = self.0.borrow();
            if let Some(error) = dma.end_error {
                Poll::Ready(Err(error))
            } else if dma.end_signaled {
                Poll::Ready(Ok(()))
            } else {
                Poll::Pending
            }
        })
        .await
    }
}

struct TestBus {
    dma: Rc<RefCell<Dma>>,
    tx_ready: bool,
    rx_active: bool,
    amp_on: bool,
    rx_start_error: Option<MicError>,
    tx_start_error: Option<SpeakerError>,
}

impl AudioBus for TestBus {
    type Tx = Transfer;

    fn enable_amp(&mut self) {
        self.amp_on = true;
    }

    fn shut_down_amp(&mut self) {
        self.amp_on = false;
    }

    fn amp_is_on(&self) -> bool {
        self.amp_on
    }

    fn start_rx(&mut self) -> Result<(), MicError> {
        assert!(!self.amp_on, "amplifier must be low before starting RX");
        assert!(self.tx_ready, "TX must stop and restore its parts first");
        assert!(!self.rx_active);
        if let Some(error) = self.rx_start_error.take() {
            return Err(error);
        }
        self.rx_active = true;
        Ok(())
    }

    fn stop_rx(&mut self) {
        assert!(self.rx_active);
        self.rx_active = false;
    }

    fn start_tx(&mut self, frames: &mut SpeechFrames<'_>) -> Result<Transfer, SpeakerError> {
        assert!(!self.rx_active);
        if let Some(error) = self.tx_start_error.take() {
            return Err(error);
        }
        if !core::mem::take(&mut self.tx_ready) {
            return Err(SpeakerError::Dma);
        }
        *self.dma.borrow_mut() = Dma {
            ring: vec![0; DMA_BYTES],
            ..Dma::default()
        };
        let mut transfer = Transfer(Rc::clone(&self.dma));
        transfer.push(frames);
        Ok(transfer)
    }

    fn stop_tx(&mut self, transfer: Transfer) {
        assert!(Rc::ptr_eq(&self.dma, &transfer.0));
        self.tx_ready = true;
    }
}

fn bus() -> (Bus, Rc<RefCell<Dma>>) {
    let dma = Rc::new(RefCell::new(Dma::default()));
    (
        Mutex::new(TestBus {
            dma: Rc::clone(&dma),
            tx_ready: true,
            rx_active: false,
            amp_on: true,
            rx_start_error: None,
            tx_start_error: None,
        }),
        dma,
    )
}

#[test]
fn should_retry_capture_after_rx_dma_fails_to_start() {
    let (bus, _) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    let mut running = None;
    bus.try_lock().unwrap().rx_start_error = Some(MicError::Dma);

    assert_eq!(
        pin!(restart_capture(&bus, &mut running, async |_| Ok(()))).poll(cx),
        Poll::Ready(Err(MicError::Dma))
    );
    assert!(running.is_none());
    let idle = bus.try_lock().unwrap();
    assert!(!idle.rx_active);
    assert!(!idle.amp_on);
    drop(idle);

    assert_eq!(
        pin!(restart_capture(&bus, &mut running, async |_| Ok(()))).poll(cx),
        Poll::Ready(Ok(()))
    );
    assert!(running.as_mut().unwrap().bus_mut().rx_active);
}

#[test]
fn should_stop_rx_before_releasing_the_bus_on_drop() {
    let (bus, _) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    let mut start = pin!(start_capture(&bus));
    let Poll::Ready(Ok(mut capture)) = start.as_mut().poll(cx) else {
        panic!("capture should acquire an idle bus");
    };
    assert!(capture.bus_mut().rx_active);
    assert!(bus.try_lock().is_err());
    drop(capture);
    let bus = bus.try_lock().unwrap();
    assert!(!bus.rx_active, "capture must stop before dropping its lock");
    assert!(!bus.amp_on);
}

#[test]
fn should_release_the_bus_when_start_is_cancelled_while_settling() {
    let (bus, dma) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    let mut running = None;
    let mut start = Box::pin(restart_capture(&bus, &mut running, async |bus| {
        assert!(bus.rx_active);
        core::future::pending().await
    }));
    assert!(start.as_mut().poll(cx).is_pending());
    assert!(bus.try_lock().is_err());
    drop(start);

    assert!(running.is_none());
    let mut unlocked = bus.try_lock().unwrap();
    assert!(!unlocked.rx_active);
    assert!(!unlocked.amp_on);
    unlocked.amp_on = true;
    drop(unlocked);
    finish_short_playback(&bus, &dma, cx);
}

#[test]
fn should_release_rx_on_restart_settle_error_and_allow_another_start() {
    let (bus, _) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    let mut running = None;
    assert_eq!(
        pin!(restart_capture(&bus, &mut running, async |_| Ok(()))).poll(cx),
        Poll::Ready(Ok(()))
    );
    assert!(running.is_some());

    assert_eq!(
        pin!(restart_capture(&bus, &mut running, async |bus| {
            assert!(bus.rx_active);
            Err(MicError::Overrun)
        }))
        .poll(cx),
        Poll::Ready(Err(MicError::Overrun))
    );
    assert!(running.is_none());
    assert!(!bus.try_lock().unwrap().rx_active);

    assert_eq!(
        pin!(restart_capture(&bus, &mut running, async |_| Ok(()))).poll(cx),
        Poll::Ready(Ok(()))
    );
    assert!(running.as_mut().unwrap().bus_mut().rx_active);
    assert!(bus.try_lock().is_err());
}

#[test]
fn should_keep_the_amplifier_off_while_capture_owns_the_bus() {
    let (bus, _) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    turn_amp_off(&bus);
    assert!(!amp_is_on(&bus));
    assert_eq!(turn_amp_on(&bus), Ok(()));
    assert!(amp_is_on(&bus));

    let Poll::Ready(Ok(mut capture)) = pin!(start_capture(&bus)).poll(cx) else {
        panic!("capture should acquire an idle bus");
    };
    assert_eq!(turn_amp_on(&bus), Err(SpeakerError::Busy));
    assert!(!capture.bus_mut().amp_on);
    turn_amp_off(&bus);
    assert!(!amp_is_on(&bus));
    assert!(!capture.bus_mut().amp_on);

    drop(capture);
    assert!(!amp_is_on(&bus));
    assert_eq!(turn_amp_on(&bus), Ok(()));
    assert!(amp_is_on(&bus));
}

#[test]
fn should_distinguish_dma_wait_failure_from_timeout_and_success() {
    assert_eq!(
        tx_wait_result::<(), ()>(Ok(Err(()))),
        Err(SpeakerError::Dma)
    );
    assert_eq!(
        tx_wait_result::<(), ()>(Err(())),
        Err(SpeakerError::Timeout)
    );
    assert_eq!(tx_wait_result::<(), ()>(Ok(Ok(()))), Ok(()));
}

#[test]
fn should_reject_playback_on_the_first_poll_while_capturing() {
    let (bus, _) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    let mut start = pin!(start_capture(&bus));
    let Poll::Ready(Ok(_capture)) = start.as_mut().poll(cx) else {
        panic!("capture should acquire an idle bus");
    };
    assert_eq!(
        pin!(play(&bus, &[1])).poll(cx),
        Poll::Ready(Err(SpeakerError::Shutdown))
    );
    assert_eq!(
        pin!(play(&bus, &[])).poll(cx),
        Poll::Ready(Err(SpeakerError::Shutdown))
    );
}

#[test]
fn should_reject_playback_while_the_idle_bus_is_muted() {
    let (bus, dma) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    bus.try_lock().unwrap().shut_down_amp();
    assert_eq!(
        pin!(play(&bus, &[1])).poll(cx),
        Poll::Ready(Err(SpeakerError::Shutdown))
    );
    assert_eq!(
        pin!(play(&bus, &[])).poll(cx),
        Poll::Ready(Err(SpeakerError::Shutdown))
    );
    bus.try_lock().unwrap().amp_on = true;
    finish_short_playback(&bus, &dma, cx);
}

#[test]
fn should_skip_tx_and_leave_capture_free_to_start_for_empty_playback() {
    let (bus, dma) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    let mut playback = pin!(play(&bus, &[]));

    assert_eq!(playback.as_mut().poll(cx), Poll::Ready(Ok(())));
    assert!(dma.borrow().ring.is_empty(), "TX must not start");
    assert!(
        amp_is_on(&bus),
        "empty playback must not mute the amplifier"
    );
    assert!(matches!(
        pin!(start_capture(&bus)).poll(cx),
        Poll::Ready(Ok(_))
    ));
}

#[test]
fn should_retry_playback_after_tx_dma_fails_to_start() {
    let (bus, dma) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    bus.try_lock().unwrap().tx_start_error = Some(SpeakerError::Dma);

    assert_eq!(
        pin!(play(&bus, &[1])).poll(cx),
        Poll::Ready(Err(SpeakerError::Dma))
    );
    assert!(bus.try_lock().unwrap().tx_ready);
    finish_short_playback(&bus, &dma, cx);
}

#[test]
fn should_wake_waiting_capture_when_playback_is_cancelled_during_completion() {
    assert_cancellation_releases_playback(&[1], false);
}

#[test]
fn should_wake_waiting_capture_when_playback_is_cancelled_during_refill() {
    let pcm = vec![1; 4_001];
    assert_cancellation_releases_playback(&pcm, true);
}

fn assert_cancellation_releases_playback(pcm: &[i16], refill_pending: bool) {
    let (bus, dma) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    let capture_woken = Arc::new(WakeFlag::default());
    let capture_waker = Waker::from(Arc::clone(&capture_woken));
    let capture_cx = &mut Context::from_waker(&capture_waker);
    let mut playback = Box::pin(play(&bus, pcm));
    assert!(playback.as_mut().poll(cx).is_pending());
    assert!(dma.borrow().queued > 0);
    assert_eq!(dma.borrow().refill_pending, refill_pending);
    assert!(bus.try_lock().is_err());

    let mut running = None;
    let mut capture = Box::pin(restart_capture(&bus, &mut running, async |_| Ok(())));
    assert_eq!(capture.as_mut().poll(capture_cx), Poll::Pending);
    capture_woken.0.store(false, Ordering::Relaxed);
    drop(playback);
    assert!(
        capture_woken.0.load(Ordering::Relaxed),
        "cancelling playback must wake the waiting capture"
    );
    assert!(amp_is_on(&bus), "cancelling playback must not mute the amp");
    assert_eq!(capture.as_mut().poll(capture_cx), Poll::Ready(Ok(())));
    drop(capture);
    assert!(running.as_mut().unwrap().bus_mut().rx_active);
    drop(running.take());
    assert_eq!(turn_amp_on(&bus), Ok(()));
    finish_short_playback(&bus, &dma, cx);
}

#[test]
fn should_report_a_refill_wait_error_and_allow_a_retry() {
    let pcm = vec![1; 4_001];
    for error in [SpeakerError::Timeout, SpeakerError::Dma] {
        let (bus, dma) = bus();
        let cx = &mut Context::from_waker(Waker::noop());
        let mut playback = pin!(play(&bus, &pcm));
        assert_eq!(playback.as_mut().poll(cx), Poll::Pending);
        dma.borrow_mut().space_error = Some(error);
        assert_eq!(playback.as_mut().poll(cx), Poll::Ready(Err(error)));
        finish_short_playback(&bus, &dma, cx);
    }
}

#[test]
fn should_retry_after_dma_drains_before_all_frames_are_queued() {
    let (bus, dma) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    let pcm = vec![1; 4_001];
    let mut playback = pin!(play(&bus, &pcm));
    assert!(playback.as_mut().poll(cx).is_pending());
    dma.borrow_mut().drain_all();
    assert_eq!(
        playback.as_mut().poll(cx),
        Poll::Ready(Err(SpeakerError::Underrun))
    );
    finish_short_playback(&bus, &dma, cx);
}

#[test]
fn should_retry_after_dma_signals_end_with_frames_still_queued() {
    let (bus, dma) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    let mut playback = pin!(play(&bus, &[1]));
    assert!(playback.as_mut().poll(cx).is_pending());
    assert!(dma.borrow().queued > 0);
    dma.borrow_mut().end_signaled = true;
    assert_eq!(
        playback.as_mut().poll(cx),
        Poll::Ready(Err(SpeakerError::Underrun))
    );
    finish_short_playback(&bus, &dma, cx);
}

#[test]
fn should_report_a_completion_wait_error_and_allow_a_retry() {
    for error in [SpeakerError::Timeout, SpeakerError::Dma] {
        let (bus, dma) = bus();
        let cx = &mut Context::from_waker(Waker::noop());
        let mut playback = pin!(play(&bus, &[1]));
        assert_eq!(playback.as_mut().poll(cx), Poll::Pending);
        dma.borrow_mut().drain_all();
        assert_eq!(playback.as_mut().poll(cx), Poll::Pending);
        dma.borrow_mut().end_error = Some(error);
        assert_eq!(playback.as_mut().poll(cx), Poll::Ready(Err(error)));
        finish_short_playback(&bus, &dma, cx);
    }
}

fn finish_short_playback(bus: &Bus, dma: &RefCell<Dma>, cx: &mut Context<'_>) {
    let mut playback = pin!(play(bus, &[2]));
    assert_eq!(playback.as_mut().poll(cx), Poll::Pending);
    let mut dma = dma.borrow_mut();
    dma.drain_all();
    dma.end_signaled = true;
    drop(dma);
    assert_eq!(playback.as_mut().poll(cx), Poll::Ready(Ok(())));
}

#[test]
fn should_retry_waiting_capture_without_interrupting_exact_fill_playback() {
    let (bus, dma) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    let capture_woken = Arc::new(WakeFlag::default());
    let capture_waker = Waker::from(Arc::clone(&capture_woken));
    let capture_cx = &mut Context::from_waker(&capture_waker);
    // 320 lead frames, 2,080 samples and 1,600 tail frames fill the 32,000-byte ring.
    let pcm = vec![1; 2_080];
    let mut playback = pin!(play(&bus, &pcm));
    assert_eq!(
        playback.as_mut().poll(cx),
        Poll::Pending,
        "a full initial buffer must not complete playback"
    );
    assert_eq!(dma.borrow().queued, 32_000);
    let mut running = None;
    let mut cancelled = Box::pin(restart_capture(&bus, &mut running, async |_| Ok(())));
    assert_eq!(cancelled.as_mut().poll(cx), Poll::Pending);
    drop(cancelled);
    assert!(running.is_none());
    assert!(bus.try_lock().is_err(), "playback must still own the bus");

    let mut capture = pin!(restart_capture(&bus, &mut running, async |_| Ok(())));
    assert_eq!(capture.as_mut().poll(capture_cx), Poll::Pending);

    dma.borrow_mut().drain_all();
    assert_eq!(dma.borrow().sent.len(), 32_000);
    assert_eq!(
        playback.as_mut().poll(cx),
        Poll::Pending,
        "a drained buffer still needs the completion signal"
    );
    assert_eq!(dma.borrow().queued, 0);
    assert_eq!(capture.as_mut().poll(capture_cx), Poll::Pending);

    capture_woken.0.store(false, Ordering::Relaxed);
    dma.borrow_mut().end_signaled = true;
    assert_eq!(playback.as_mut().poll(cx), Poll::Ready(Ok(())));
    assert!(
        capture_woken.0.load(Ordering::Relaxed),
        "playback completion must wake the retried capture"
    );
    assert_eq!(capture.as_mut().poll(capture_cx), Poll::Ready(Ok(())));
    assert!(bus.try_lock().is_err(), "capture must now own the bus");
}

#[test]
fn should_wrap_playback_and_wait_for_drain_before_capture() {
    let (bus, dma) = bus();
    let cx = &mut Context::from_waker(Waker::noop());
    let capture_woken = Arc::new(WakeFlag::default());
    let capture_waker = Waker::from(Arc::clone(&capture_woken));
    let capture_cx = &mut Context::from_waker(&capture_waker);
    let pcm: Vec<i16> = (1..=4_001).collect();
    let mut playback = pin!(play(&bus, &pcm));
    assert!(playback.as_mut().poll(cx).is_pending());
    assert_eq!(dma.borrow().queued, 32_000);
    let mut running = None;
    let mut start = pin!(restart_capture(&bus, &mut running, async |_| Ok(())));
    assert_eq!(start.as_mut().poll(capture_cx), Poll::Pending);
    // The 320 lead frames, 4,001 samples and 1,679 tail frames occupy
    // twelve 4,000-byte descriptors, four more than the hardware ring.
    for _ in 0..12 {
        dma.borrow_mut().drain_descriptor();
        assert!(playback.as_mut().poll(cx).is_pending());
    }
    assert_eq!(start.as_mut().poll(capture_cx), Poll::Pending);
    capture_woken.0.store(false, Ordering::Relaxed);
    dma.borrow_mut().end_signaled = true;
    assert_eq!(playback.as_mut().poll(cx), Poll::Ready(Ok(())));
    assert!(
        capture_woken.0.load(Ordering::Relaxed),
        "playback completion must wake the waiting capture"
    );
    assert_eq!(start.as_mut().poll(capture_cx), Poll::Ready(Ok(())));
    assert!(bus.try_lock().is_err(), "capture must now own the bus");

    let dma = dma.borrow();
    assert_eq!(dma.sent.len(), 48_000);
    let expected = core::iter::repeat_n(0, 320)
        .chain(pcm.iter().map(|&sample| i32::from(sample) << 15))
        .chain(core::iter::repeat_n(0, 1_679));
    for (frame, sample) in dma.sent.as_chunks::<8>().0.iter().zip(expected) {
        assert_eq!(frame[..4], sample.to_le_bytes());
        assert_eq!(frame[4..], [0; 4]);
    }
}
