//! The interrupt is one flag for the whole process, so this test has a
//! process of its own.

#![cfg(unix)]

use std::time::Duration;

use engine::error::SgleamError;
use engine::host::clear_interrupt;

/// Runs the module of `wat`, which has no end, and checks that an interrupt
/// stops it.
fn check_interrupt(wat: &str) {
    let program = wat::parse_str(wat).expect("a valid module");
    clear_interrupt();
    let signal = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(500));
        // SAFETY: `kill` only sends a signal, and the engine handles SIGINT.
        unsafe { libc::kill(libc::getpid(), libc::SIGINT) };
    });
    let result = engine::webassembly::run(&program, &[]);
    signal.join().expect("a signal that was sent");
    assert!(
        matches!(result, Err(SgleamError::Interrupted)),
        "{result:?} from {wat}"
    );
}

#[test]
fn an_interrupt_stops_a_program_that_loops() {
    let a_loop = r#"(module (func (export "_start") (loop $forever (br $forever))))"#;
    let a_tail_call = r#"(module
        (func $forever (return_call $forever))
        (func (export "_start") (call $forever)))"#;
    // The exception of the program can take the place of the one that an
    // engine ends the program with.
    let a_catch = r#"(module
        (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
        (tag $e)
        (func $throw (param anyref) (throw $e))
        (elem declare func $throw)
        (memory (export "memory") 1)
        (func (export "_start")
          (loop $forever
            (block $caught
              (try_table (catch_all $caught)
                (drop (call $try (ref.func $throw) (ref.null any)))))
            (br $forever))))"#;
    for program in [a_loop, a_tail_call, a_catch, a_catch, a_catch, a_catch] {
        check_interrupt(program);
    }
}
