//! The interrupt is one flag for the whole process, so this test has a
//! process of its own.

#![cfg(unix)]

use std::io::Write;

use engine::error::SgleamError;
use engine::host::{HostOptions, clear_interrupt};
use engine::webassembly::{Io, run_with};

/// A stdout that sends the signal of Ctrl-C to this process when the program
/// writes, so the signal comes after the program started.
struct InterruptOnWrite;

impl Write for InterruptOnWrite {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        // SAFETY: `kill` only sends a signal, and the engine handles SIGINT.
        unsafe { libc::kill(libc::getpid(), libc::SIGINT) };
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Runs a module with `functions`, where `$forever` has no end, and checks
/// that an interrupt stops it.
fn check_interrupt(functions: &str) {
    let program = wat::parse_str(format!(
        r#"(module
            (import "wasi_snapshot_preview1" "fd_write"
              (func $fd_write (param i32 i32 i32 i32) (result i32)))
            (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
            (memory (export "memory") 1)
            {functions}
            (func (export "_start")
              (i32.store (i32.const 4) (i32.const 1))
              (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))
              (call $forever)))"#
    ))
    .expect("a valid module");
    clear_interrupt();
    let io = Io {
        stdin: Box::new(std::io::empty()),
        stdout: Box::new(InterruptOnWrite),
        stderr: Box::new(std::io::sink()),
    };
    let result = run_with(&program, HostOptions::default(), &[], io);
    assert!(
        matches!(result, Err(SgleamError::Interrupted)),
        "{result:?} from {functions}"
    );
}

#[test]
fn an_interrupt_stops_a_program_that_loops() {
    check_interrupt("(func $forever (loop $again (br $again)))");
    check_interrupt("(func $forever (return_call $forever))");
    // The exception of the program can take the place of the one that an
    // engine ends the program with, but not at each run.
    for _ in 0..10 {
        check_interrupt(
            "(tag $e)
            (func $throw (param anyref) (throw $e))
            (elem declare func $throw)
            (func $forever
              (loop $again
                (block $caught
                  (try_table (catch_all $caught)
                    (drop (call $try (ref.func $throw) (ref.null any)))))
                (br $again)))",
        );
    }
}
