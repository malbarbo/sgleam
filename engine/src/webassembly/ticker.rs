//! The thread that makes Ctrl-C stop a program.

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

/// A thread that calls a function of the engine at each tick, while the
/// program runs, and ends the process when the program does not stop in
/// `GRACE` after an interrupt.
pub(super) struct Ticker {
    done: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Ticker {
    pub(super) fn start(on_tick: impl Fn() + Send + 'static) -> Ticker {
        let (done, until) = mpsc::channel();
        let thread = std::thread::spawn(move || tick(on_tick, &until));
        Ticker {
            done: Some(done),
            thread: Some(thread),
        }
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        drop(self.done.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn tick(on_tick: impl Fn(), until: &mpsc::Receiver<()>) {
    let mut interrupted = None;
    while let Err(RecvTimeoutError::Timeout) = until.recv_timeout(TICK) {
        on_tick();
        if check_interrupt() && interrupted.get_or_insert_with(Instant::now).elapsed() >= GRACE {
            show_error(&SgleamError::Interrupted);
            std::process::exit(1);
        }
    }
}
