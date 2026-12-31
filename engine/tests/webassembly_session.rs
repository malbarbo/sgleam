//! A Ctrl-C in a session on WebAssembly. The interrupt is one flag for the
//! whole process, so this test has a process of its own.

#![cfg(unix)]

use std::io::Write;
use std::time::{Duration, Instant};

use engine::error::SgleamError;
use engine::host::{HostOptions, check_interrupt, clear_interrupt};
use engine::webassembly::{Io, Session};
use gleam_core::webassembly::Generated;

/// A stdout that sends the signal of Ctrl-C to this process when the program
/// writes, and then does not return for a time, as a pipe that no one reads.
struct InterruptOnWrite;

impl Write for InterruptOnWrite {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        interrupt();
        std::thread::sleep(Duration::from_millis(400));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn interrupt() {
    // SAFETY: `kill` only sends a signal, and the engine handles SIGINT.
    unsafe { libc::kill(libc::getpid(), libc::SIGINT) };
}

/// A program that runs `body`, whose module has the name `$module`.
fn program(module: &str, body: &str) -> Generated {
    let wat = format!(
        r#"(module ${module}
            (import "wasi_snapshot_preview1" "fd_write"
              (func $fd_write (param i32 i32 i32 i32) (result i32)))
            (import "sgleam" "sleep" (func $sleep (param i64) (result i32)))
            (memory (export "memory") 1)
            (func $print
              (i32.store (i32.const 4) (i32.const 1))
              (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8))))
            (func (export "run") {body}))"#
    );
    Generated {
        wasm: wat::parse_str(wat).expect("a valid module"),
        exports: vec![],
        leaves_values: false,
    }
}

/// Checks that an interrupt stops `body`, and that the session goes on after
/// `clear_interrupt`.
fn check_interrupted(session: &mut Session, module: &str, body: &str) {
    let result = session.run(program(module, body));
    assert!(
        matches!(result, Err(SgleamError::Interrupted)),
        "{module}: {result:?}"
    );
    clear_interrupt();
    let result = session.run(program(&format!("after_{module}"), ""));
    assert!(result.is_ok(), "after {module}: {result:?}");
}

#[test]
fn an_interrupt_stops_a_program_and_not_the_session() {
    let io = Io {
        stdin: Box::new(std::io::empty()),
        stdout: Box::new(InterruptOnWrite),
        stderr: Box::new(std::io::sink()),
    };
    let mut session = Session::new(HostOptions::default(), io).expect("a session");

    check_interrupted(&mut session, "loop", "(call $print) (loop $l (br $l))");

    // The program sleeps when the signal comes, from another thread.
    let start = Instant::now();
    let signal = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(100));
        interrupt();
    });
    check_interrupted(
        &mut session,
        "sleep",
        "(drop (call $sleep (i64.const 60000)))",
    );
    signal.join().expect("the signal");
    assert!(start.elapsed() < Duration::from_secs(30));

    // Between two programs, when the next one ends and when it does not.
    for (module, body) in [("ends", ""), ("loops", "(loop $l (br $l))")] {
        interrupt();
        while !check_interrupt() {
            std::thread::yield_now();
        }
        check_interrupted(&mut session, module, body);
    }
}
