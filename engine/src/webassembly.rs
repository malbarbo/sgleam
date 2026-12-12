//! Runs a program that gleam compiled to WebAssembly. The program calls the
//! seven WASI functions that `sgleam/wasi` and `gleam/io` import, and
//! `env.wasm_try`, which `failure.isolate` imports. The engine that answers
//! them is `wasmtime`.

mod wasi;
mod wasmtime;

use std::io::{Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gleam_core::webassembly::LinesFunction;

use crate::error::{SgleamError, show_error};
use crate::host::{self, check_interrupt};
use wasi::{WASI, WASI_FUNCTIONS, Wasi};
use wasmtime as engine;

/// The import of `failure.isolate`, which calls a function of the program
/// and returns 1 when a stack overflow ended the call.
const WASM_TRY: (&str, &str) = ("env", "wasm_try");

/// The streams of a program.
pub struct Io {
    pub stdin: Box<dyn Read>,
    pub stdout: Box<dyn Write>,
    pub stderr: Box<dyn Write>,
}

impl Io {
    pub fn std() -> Io {
        Io {
            stdin: Box::new(std::io::stdin()),
            stdout: Box::new(std::io::stdout()),
            stderr: Box::new(std::io::stderr()),
        }
    }
}

/// What ended a program that did not return from `_start`.
#[derive(Debug)]
enum Stop {
    /// `proc_exit`, with its code.
    Exit(i32),
    Interrupted,
    /// The calls on the stack, the last one first, each as [`frame`] gives it.
    StackOverflow(Vec<String>),
    OutOfMemory,
    /// An exception that no one caught.
    Exception,
    Trap(String),
}

/// Runs `program` with `args` on the streams of the process, and returns the
/// code that the program exits with.
pub fn run(program: &[u8], args: &[String]) -> Result<i32, SgleamError> {
    run_with(program, args, Io::std())
}

/// Runs `program` with `args` on `io`. A failure of the program goes to the
/// stdout of `io`, as on the JavaScript target, and the result is
/// `UserProgramFailed`.
pub fn run_with(program: &[u8], args: &[String], io: Io) -> Result<i32, SgleamError> {
    host::init()?;
    engine::run(program, Wasi::new(args, io))
}

/// What a program that stopped ends with. A trap or an exception that no one
/// caught says so on the stdout of `wasi`.
fn stopped(stop: Stop, wasi: &mut Wasi) -> Result<i32, SgleamError> {
    let message = match stop {
        Stop::Exit(code) => return Ok(if (0..=255).contains(&code) { code } else { 1 }),
        Stop::Interrupted => return Err(SgleamError::Interrupted),
        Stop::StackOverflow(frames) => stack_overflow(&frames),
        Stop::OutOfMemory => "Out of memory".into(),
        Stop::Exception => "Uncaught WebAssembly exception".into(),
        Stop::Trap(trap) => format!("WebAssembly trap: {trap}"),
    };
    wasi.print(&message);
    Err(SgleamError::UserProgramFailed)
}

/// An import that sgleam does not provide comes from an `@external` of the
/// user, so it is an error of the user and not of sgleam.
fn check_import(module: &str, name: &str) -> Result<(), SgleamError> {
    if (module == WASI && WASI_FUNCTIONS.contains(&name)) || (module, name) == WASM_TRY {
        Ok(())
    } else {
        Err(SgleamError::UnknownImport {
            module: module.into(),
            name: name.into(),
        })
    }
}

/// How often the program checks for an interrupt.
const TICK: Duration = Duration::from_millis(10);

/// How long a program has to stop after an interrupt. A program that waits
/// in a call of WASI, such as a read of stdin, does not see the interrupt.
const GRACE: Duration = Duration::from_millis(200);

/// A thread that calls a function of the engine at each tick, while the
/// program runs, and ends the process when the program does not stop in
/// `GRACE` after an interrupt.
struct Ticker {
    done: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Ticker {
    fn start(on_tick: impl Fn() + Send + 'static) -> Ticker {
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

/// A call at `line` of `function`, as the JavaScript target shows it.
fn frame(function: &LinesFunction, line: u32) -> String {
    // The path of a module starts at the root of the package, and the user
    // gave the path from `src`.
    let file = function.file.strip_prefix("src/").unwrap_or(&function.file);
    format!("at {} ({file}:{line})", function.name)
}

/// "Stack overflow", followed by the calls that repeat, as on the
/// JavaScript target.
fn stack_overflow(frames: &[String]) -> String {
    let mut text = String::from("Stack overflow");
    if !frames.is_empty() {
        for frame in first_cycle(frames) {
            text.push_str("\n  ");
            text.push_str(&frame);
        }
        text.push_str("\n  ...");
    }
    text
}

/// One round of the cycle that repeats until the end of `frames`, at its
/// smallest rotation, or every frame when no cycle repeats twice. This is
/// `first_cycle` of `sgleam_ffi.mjs`.
fn first_cycle(frames: &[String]) -> Vec<String> {
    for start in 0..frames.len() {
        for period in 1..=(frames.len() - start) / 2 {
            let mut rest = frames.iter().skip(start);
            if rest
                .clone()
                .zip(rest.clone().skip(period))
                .all(|(a, b)| a == b)
            {
                let round: Vec<String> = rest.by_ref().take(period).cloned().collect();
                return smallest_rotation(&round);
            }
        }
    }
    frames.to_vec()
}

/// The rotation of `round` that comes first in the order of the text, so the
/// trace does not depend on the frame where the stack ran out.
fn smallest_rotation(round: &[String]) -> Vec<String> {
    (0..round.len())
        .map(|i| {
            round
                .iter()
                .cycle()
                .skip(i)
                .take(round.len())
                .cloned()
                .collect::<Vec<_>>()
        })
        .min_by_key(|rotation| rotation.join("\n"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::Write;
    use std::rc::Rc;

    use super::{Io, run_with};
    use crate::error::SgleamError;

    #[derive(Clone, Default)]
    struct Output(Rc<RefCell<Vec<u8>>>);

    impl Write for Output {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Output {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.borrow()).into_owned()
        }
    }

    /// Runs the module of `wat` with `args` and `stdin`, and returns the result
    /// with what it wrote to stdout.
    fn run(wat: &str, args: &[&str], stdin: &str) -> (Result<i32, SgleamError>, String) {
        let program = wat::parse_str(wat).expect("a valid module");
        let stdout = Output::default();
        let io = Io {
            stdin: Box::new(std::io::Cursor::new(stdin.as_bytes().to_vec())),
            stdout: Box::new(stdout.clone()),
            stderr: Box::new(std::io::sink()),
        };
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let result = run_with(&program, &args, io);
        (result, stdout.text())
    }

    const FD_WRITE: &str = r#"(import "wasi_snapshot_preview1" "fd_write"
        (func $fd_write (param i32 i32 i32 i32) (result i32)))"#;

    /// Calls `fd_write` on fd 1 with the `size` bytes at `address`. The iovec
    /// goes at 0, and the size written at 8.
    const PRINT: &str = r#"(func $print (param $address i32) (param $size i32)
        (i32.store (i32.const 0) (local.get $address))
        (i32.store (i32.const 4) (local.get $size))
        (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8))))"#;

    #[test]
    fn a_program_that_returns_exits_with_0() {
        let (result, out) = run(
            &format!(
                r#"(module {FD_WRITE}
                    (memory (export "memory") 1)
                    (data (i32.const 16) "hello\n")
                    {PRINT}
                    (func (export "_start") (call $print (i32.const 16) (i32.const 6))))"#
            ),
            &[],
            "",
        );
        assert_eq!(result.ok(), Some(0));
        assert_eq!(out, "hello\n");
    }

    #[test]
    fn proc_exit_gives_its_code() {
        let (result, _) = run(
            r#"(module
                (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
                (func (export "_start") (call $exit (i32.const 3)) (unreachable)))"#,
            &[],
            "",
        );
        assert_eq!(result.ok(), Some(3));
    }

    #[test]
    fn a_trap_says_what_happened() {
        let (result, out) = run(
            r#"(module (func (export "_start") (unreachable)))"#,
            &[],
            "",
        );
        assert!(matches!(result, Err(SgleamError::UserProgramFailed)));
        assert!(out.starts_with("WebAssembly trap: "), "{out}");
    }

    #[test]
    fn an_import_that_sgleam_does_not_provide_names_itself() {
        let (result, _) = run(
            r#"(module (import "foo" "bar" (func)) (func (export "_start")))"#,
            &[],
            "",
        );
        match result {
            Err(SgleamError::UnknownImport { module, name }) => {
                assert_eq!((module.as_str(), name.as_str()), ("foo", "bar"));
            }
            other => panic!("{other:?}"),
        }
    }

    /// More than the 88_000 calls of the JavaScript target.
    #[test]
    fn four_hundred_thousand_nested_calls_fit_in_the_stack() {
        let (result, _) = run(
            r#"(module
                (func $down (param $n i32) (result i32)
                  (if (result i32) (i32.eqz (local.get $n))
                    (then (i32.const 0))
                    (else (i32.add (i32.const 1)
                      (call $down (i32.sub (local.get $n) (i32.const 1)))))))
                (func (export "_start") (drop (call $down (i32.const 400000)))))"#,
            &[],
            "",
        );
        assert_eq!(result.ok(), Some(0));
    }

    #[test]
    fn a_recursion_without_end_overflows_the_stack() {
        let (result, out) = run(
            r#"(module
                (func $forever (param $n i32) (result i32)
                  (i32.add (i32.const 1) (call $forever (local.get $n))))
                (func (export "_start") (drop (call $forever (i32.const 0)))))"#,
            &[],
            "",
        );
        assert!(matches!(result, Err(SgleamError::UserProgramFailed)));
        assert_eq!(out, "Stack overflow\n");
    }

    /// The calls of `$f` and `$g` are at the offset 5 of their bodies, after
    /// the declarations of the locals, `i32.const 1` and `local.get 0`, and
    /// `gleam.lines` gives them the lines 6 and 10 of `src/m.gleam`.
    #[test]
    fn a_stack_overflow_shows_the_calls_that_repeat() {
        let (result, out) = run(
            r#"(module
                (func $f (param $n i32) (result i32)
                  (i32.add (i32.const 1) (call $g (local.get $n))))
                (func $g (param $n i32) (result i32)
                  (i32.add (i32.const 1) (call $f (local.get $n))))
                (func (export "_start") (drop (call $f (i32.const 0))))
                (@custom "gleam.lines"
                  "\03\01f\01g\0bsrc/m.gleam"
                  "\02\00\00\02\01\01\02"
                  "\02\00\05\06\01\05\0a"))"#,
            &[],
            "",
        );
        assert!(matches!(result, Err(SgleamError::UserProgramFailed)));
        assert_eq!(
            out,
            "Stack overflow\n  at f (m.gleam:6)\n  at g (m.gleam:10)\n  ...\n"
        );
    }

    /// A module that calls `env.wasm_try` with `$f` twice, and exits with
    /// the sum of the results, or with the code that `$f` exits with.
    fn wasm_try_module(f: &str) -> String {
        format!(
            r#"(module
                (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
                (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
                (func $forever (param $n i32) (result i32)
                  (i32.add (i32.const 1) (call $forever (local.get $n))))
                (func $f (param anyref) {f})
                (elem declare func $f)
                (memory (export "memory") 1)
                (func (export "_start")
                  (call $exit (i32.add
                    (call $try (ref.func $f) (ref.null any))
                    (call $try (ref.func $f) (ref.null any))))))"#
        )
    }

    #[test]
    fn wasm_try_returns_0_when_the_call_returns() {
        let (result, _) = run(&wasm_try_module(""), &[], "");
        assert_eq!(result.ok(), Some(0));
    }

    /// The program goes on after each stack overflow.
    #[test]
    fn wasm_try_returns_1_after_a_stack_overflow() {
        let (result, _) = run(
            &wasm_try_module("(drop (call $forever (i32.const 0)))"),
            &[],
            "",
        );
        assert_eq!(result.ok(), Some(2));
    }

    #[test]
    fn an_exit_goes_through_wasm_try() {
        let (result, _) = run(&wasm_try_module("(call $exit (i32.const 7))"), &[], "");
        assert_eq!(result.ok(), Some(7));
    }

    #[test]
    fn another_trap_goes_through_wasm_try() {
        let (result, out) = run(&wasm_try_module("(unreachable)"), &[], "");
        assert!(matches!(result, Err(SgleamError::UserProgramFailed)));
        assert!(out.starts_with("WebAssembly trap: "), "{out}");
    }

    #[test]
    fn args_get_gives_the_name_of_the_program_and_the_args() {
        let (result, out) = run(
            &format!(
                r#"(module {FD_WRITE}
                    (import "wasi_snapshot_preview1" "args_sizes_get"
                      (func $sizes (param i32 i32) (result i32)))
                    (import "wasi_snapshot_preview1" "args_get"
                      (func $args (param i32 i32) (result i32)))
                    (memory (export "memory") 1)
                    {PRINT}
                    (func (export "_start")
                      (drop (call $sizes (i32.const 16) (i32.const 20)))
                      (drop (call $args (i32.const 32) (i32.const 64)))
                      (call $print (i32.const 64) (i32.load (i32.const 20)))
                      (call $print (i32.const 16) (i32.const 1))))"#
            ),
            &["a", "bc"],
            "",
        );
        assert_eq!(result.ok(), Some(0));
        assert_eq!(out, "program.wasm\0a\0bc\0\u{3}");
    }

    #[test]
    fn fd_read_reads_stdin() {
        let (result, out) = run(
            &format!(
                r#"(module {FD_WRITE}
                    (import "wasi_snapshot_preview1" "fd_read"
                      (func $fd_read (param i32 i32 i32 i32) (result i32)))
                    (memory (export "memory") 1)
                    {PRINT}
                    (func (export "_start")
                      (i32.store (i32.const 16) (i32.const 64))
                      (i32.store (i32.const 20) (i32.const 100))
                      (drop (call $fd_read (i32.const 0) (i32.const 16) (i32.const 1) (i32.const 24)))
                      (call $print (i32.const 64) (i32.load (i32.const 24)))))"#
            ),
            &[],
            "a line\n",
        );
        assert_eq!(result.ok(), Some(0));
        assert_eq!(out, "a line\n");
    }
}
