//! The thread that makes Ctrl-C stop a program.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::error::{SgleamError, show_error};
use crate::host::check_interrupt;

/// How often the program checks for an interrupt.
const TICK: Duration = Duration::from_millis(10);

/// How long a program has to stop after an interrupt. A program that waits
/// in a call of WASI, such as a read of stdin, does not see the interrupt.
const GRACE: Duration = Duration::from_millis(200);

/// A thread that calls a function at each tick, until the drop of the
/// `Ticker`.
pub(super) struct Ticker {
    done: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Ticker {
    pub(super) fn start(mut on_tick: impl FnMut() + Send + 'static) -> Ticker {
        let (done, until) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = until.recv_timeout(TICK) {
                on_tick();
            }
        });
        Ticker {
            done: Some(done),
            thread: Some(thread),
        }
    }

    /// Ends the thread, as the drop does.
    #[cfg(feature = "wamr")]
    pub(super) fn stop(self) {}
}

impl Drop for Ticker {
    fn drop(&mut self) {
        drop(self.done.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Returns the function that a tick calls to end the process when the program
/// does not stop in `GRACE` after an interrupt. It waits longer while
/// `displaying` is true, as only the drop of the display gives the terminal
/// back. The program stops when the call of the host that holds it returns.
pub(super) fn end_if_stuck(displaying: Arc<AtomicBool>) -> impl FnMut() + Send + 'static {
    let mut interrupted = None;
    move || {
        if check_interrupt()
            && interrupted.get_or_insert_with(Instant::now).elapsed() >= GRACE
            && !displaying.load(Ordering::Acquire)
        {
            show_error(&SgleamError::Interrupted);
            std::process::exit(1);
        }
    }
}
