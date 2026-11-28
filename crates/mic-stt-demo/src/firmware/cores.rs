//! The second core, which runs half of each linear layer of the speech engine.

use core::hint::spin_loop;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

use esp_hal::peripherals::{CPU_CTRL, FROM_CPU_INTR1};
use esp_hal::system::Stack;
use oido::Parallel;
use static_cell::ConstStaticCell;

/// Bytes of the stack of the second core.
///
/// A job of the speech engine holds an unpacked weight tile of 12 KB.
const STACK_BYTES: usize = 32 * 1024;

/// The stack of the second core, in internal RAM.
static STACK: ConstStaticCell<Stack<STACK_BYTES>> = ConstStaticCell::new(Stack::new());

/// The job that waits for the second core, or null.
static JOB: AtomicPtr<Job<'static>> = AtomicPtr::new(ptr::null_mut());

/// Set by the second core once it has run the job that it took.
static DONE: AtomicBool = AtomicBool::new(false);

/// The second job of a [`SecondCore::join`].
struct Job<'a>(&'a mut (dyn FnMut() + Send));

/// Runs the second job of each [`Parallel::join`] on the second core.
#[derive(Debug)]
pub struct SecondCore {
    /// Only [`SecondCore::start`] makes one.
    _started: (),
}

impl SecondCore {
    /// Starts the second core, which then waits for jobs.
    ///
    /// # Panics
    ///
    /// Panics when called a second time, because the stack is taken.
    pub fn start(cpu_control: CPU_CTRL<'static>, int1: FROM_CPU_INTR1<'static>) -> Self {
        esp_rtos::start_second_core(cpu_control, int1, STACK.take(), || {
            loop {
                run_waiting_job();
            }
        });
        Self { _started: () }
    }
}

impl Parallel for SecondCore {
    fn join(&self, first: &mut (dyn FnMut() + Send), second: &mut (dyn FnMut() + Send)) {
        let mut job = Job(second);
        DONE.store(false, Ordering::Relaxed);
        // The second core sees the job, and everything that it refers to, once
        // it takes the pointer with `Acquire`.
        JOB.store((&raw mut job).cast(), Ordering::Release);
        first();
        // `job` must outlive its run, so this waits even if `first` was quick.
        while !DONE.load(Ordering::Acquire) {
            spin_loop();
        }
    }
}

/// Runs the job that waits, if there is one.
fn run_waiting_job() {
    let job = JOB.swap(ptr::null_mut(), Ordering::Acquire);
    if job.is_null() {
        spin_loop();
        return;
    }
    // SAFETY: `join` published a pointer to a live `Job` and does not return,
    // nor touch the job, until `DONE` is set below. Only this core takes jobs,
    // and the swap took this one, so nothing else refers to it meanwhile.
    unsafe { ((*job).0)() };
    DONE.store(true, Ordering::Release);
}
