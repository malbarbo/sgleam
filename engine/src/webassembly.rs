//! Runs a program that gleam compiled to WebAssembly. The program calls the
//! functions that `sgleam/wasi` imports, and `env.wasm_try`, which
//! `failure.isolate` imports. The engine that answers them is wasmtime, or
//! WAMR with the feature `wamr`.

mod wasi;

#[cfg(feature = "wamr")]
mod wamr;
#[cfg(feature = "wamr")]
use wamr as engine;

#[cfg(all(feature = "wasmtime", not(feature = "wamr")))]
mod wasmtime;
#[cfg(all(feature = "wasmtime", not(feature = "wamr")))]
use wasmtime as engine;

// With both features on, WAMR runs the programs and wasmtime is not used,
// which cargo warns about.
#[cfg(all(feature = "wasmtime", feature = "wamr"))]
use ::wasmtime as _;

#[cfg(not(any(feature = "wasmtime", feature = "wamr")))]
compile_error!("a native sgleam needs the feature `wasmtime` or `wamr`");

use std::io::{Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gleam_core::webassembly::LinesFunction;

use crate::error::{SgleamError, show_error};
use crate::host::{self, check_interrupt};
use wasi::Wasi;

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

/// How a program ended.
#[derive(Debug)]
enum Ending {
    /// `proc_exit` with its code, or a return from `_start`, which is 0.
    Exit(i32),
    Interrupted,
    /// The calls on the stack, the last one first, each as [`frame`] gives it.
    StackOverflow(Vec<String>),
    OutOfMemory,
    UncaughtException,
    Trap(String),
}

/// The code of a program that fails, or that exits with a code that does not
/// fit in a byte.
const FAILURE: u8 = 1;

/// Runs `program` with `args` on the streams of the process, and returns the
/// code that the program exits with.
pub fn run(program: &[u8], args: &[String]) -> Result<u8, SgleamError> {
    run_with(program, args, Io::std())
}

/// Runs `program` with `args` on `io`. A failure of the program goes to the
/// stdout of `io`, as on the JavaScript target, and the code is 1. An error is
/// only for a program that could not run, or that Ctrl-C stopped.
pub fn run_with(program: &[u8], args: &[String], io: Io) -> Result<u8, SgleamError> {
    host::init()?;
    let (ending, mut wasi) = engine::run(program, Wasi::new(args, io))?;
    let failure = match ending {
        Ending::Exit(code) => return Ok(u8::try_from(code).unwrap_or(FAILURE)),
        Ending::Interrupted => return Err(SgleamError::Interrupted),
        Ending::StackOverflow(frames) => stack_overflow(&frames),
        Ending::OutOfMemory => "Out of memory".into(),
        Ending::UncaughtException => "Uncaught WebAssembly exception".into(),
        Ending::Trap(trap) => format!("WebAssembly trap: {trap}"),
    };
    // No one may be reading the stdout, and then an interrupt ends the wait.
    let _ticker = Ticker::start(|| ());
    wasi.print(&failure);
    Ok(FAILURE)
}

/// An import that sgleam does not provide comes from an `@external` of the
/// user, so it is an error of the user and not of sgleam.
fn unknown_import(module: &str, name: &str) -> SgleamError {
    SgleamError::UnknownImport {
        module: module.into(),
        name: name.into(),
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

/// A call at `line` of `function`, as the JavaScript target shows it. An
/// engine that can't tell the line gives `None`.
fn frame(function: &LinesFunction, line: Option<u32>) -> String {
    // The path of a module starts at the root of the package, and the user
    // gave the path from `src`.
    let file = function.file.strip_prefix("src/").unwrap_or(&function.file);
    match line {
        Some(line) => format!("at {} ({file}:{line})", function.name),
        None => format!("at {} ({file})", function.name),
    }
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

/// How many frames of a stack overflow an engine keeps. A cycle of n calls
/// shows in 2n of them.
const MAX_FRAMES: usize = 100;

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
    fn run(wat: &str, args: &[&str], stdin: &str) -> (Result<u8, SgleamError>, String) {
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
    fn a_code_that_does_not_fit_in_a_byte_is_1() {
        for (code, expected) in [("255", 255), ("256", 1), ("-1", 1)] {
            let (result, _) = run(
                &format!(
                    r#"(module
                        (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
                        (func (export "_start") (call $exit (i32.const {code}))))"#
                ),
                &[],
                "",
            );
            assert_eq!(result.ok(), Some(expected), "{code}");
        }
    }

    #[test]
    fn a_trap_says_what_happened() {
        let (result, out) = run(
            r#"(module (func (export "_start") (unreachable)))"#,
            &[],
            "",
        );
        assert_eq!(result.ok(), Some(1));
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

    /// The program writes before the call that has the wrong type, so an
    /// engine that only looks at the call fails here.
    #[test]
    fn an_import_with_another_type_does_not_run() {
        for import in [
            r#"(import "wasi_snapshot_preview1" "random_get" (func (param i64 i32) (result i32)))"#,
            r#"(import "wasi_snapshot_preview1" "random_get" (func (param i32 i32)))"#,
            r#"(import "env" "wasm_try" (func (param externref externref) (result i32)))"#,
            r#"(import "env" "wasm_try" (global i32))"#,
        ] {
            let (result, out) = run(
                &format!(
                    r#"(module {FD_WRITE}
                        {import}
                        (memory (export "memory") 1)
                        {PRINT}
                        (func (export "_start") (call $print (i32.const 16) (i32.const 1))))"#
                ),
                &[],
                "",
            );
            assert!(matches!(result, Err(SgleamError::Other(_))), "{import}");
            assert_eq!(out, "", "{import}");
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
        assert_eq!(result.ok(), Some(1));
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
        assert_eq!(result.ok(), Some(1));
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

    /// `$print_overflow` asks for the size of the text before the text. The
    /// second overflow takes the place of the first.
    #[test]
    fn stack_overflow_gives_the_calls_that_wasm_try_caught() {
        let (result, out) = run(
            &format!(
                r#"(module {FD_WRITE}
                    (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
                    (import "sgleam" "stack_overflow"
                      (func $stack_overflow (param i32 i32 i32) (result i32)))
                    (memory (export "memory") 1)
                    (data (i32.const 16) "-\n")
                    {PRINT}
                    (func $f (param $n i32) (result i32)
                      (i32.add (i32.const 1) (call $f (local.get $n))))
                    (func $g (param $n i32) (result i32)
                      (i32.add (i32.const 1) (call $g (local.get $n))))
                    (func $call_f (param anyref) (drop (call $f (i32.const 0))))
                    (func $call_g (param anyref) (drop (call $g (i32.const 0))))
                    (elem declare func $call_f $call_g)
                    (func $print_overflow
                      (drop (call $stack_overflow (i32.const 64) (i32.const 0) (i32.const 32)))
                      (drop (call $stack_overflow
                        (i32.const 64) (i32.load (i32.const 32)) (i32.const 32)))
                      (call $print (i32.const 64) (i32.load (i32.const 32)))
                      (call $print (i32.const 16) (i32.const 2)))
                    (func (export "_start")
                      (call $print_overflow)
                      (drop (call $try (ref.func $call_f) (ref.null any)))
                      (call $print_overflow)
                      (drop (call $try (ref.func $call_g) (ref.null any)))
                      (call $print_overflow))
                    (@custom "gleam.lines"
                      "\03\01f\01g\0bsrc/m.gleam"
                      "\02\04\00\02\05\01\02"
                      "\02\04\05\06\05\05\0a"))"#
            ),
            &[],
            "",
        );
        assert_eq!(result.ok(), Some(0));
        assert_eq!(
            out,
            "-\n\
             Stack overflow\n  at f (m.gleam:6)\n  ...-\n\
             Stack overflow\n  at g (m.gleam:10)\n  ...-\n"
        );
    }

    #[test]
    fn an_exit_goes_through_wasm_try() {
        let (result, _) = run(&wasm_try_module("(call $exit (i32.const 7))"), &[], "");
        assert_eq!(result.ok(), Some(7));
    }

    #[test]
    fn another_trap_goes_through_wasm_try() {
        let (result, out) = run(&wasm_try_module("(unreachable)"), &[], "");
        assert_eq!(result.ok(), Some(1));
        assert!(out.starts_with("WebAssembly trap: "), "{out}");
    }

    /// Each call of `$f` writes a byte and calls `wasm_try` with `$f`, until
    /// the stack of the host ends.
    #[test]
    fn nested_calls_of_wasm_try_overflow_the_stack() {
        let (result, out) = run(
            &format!(
                r#"(module {FD_WRITE}
                    (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
                    (memory (export "memory") 1)
                    (data (i32.const 16) ".")
                    {PRINT}
                    (func $f (param anyref)
                      (call $print (i32.const 16) (i32.const 1))
                      (drop (call $try (ref.func $f) (local.get 0))))
                    (elem declare func $f)
                    (func (export "_start") (call $f (ref.null any))))"#
            ),
            &[],
            "",
        );
        assert_eq!(result.ok(), Some(0));
        assert!(out.len() > 500, "{} calls", out.len());
        assert!(out.bytes().all(|byte| byte == b'.'));
    }

    #[test]
    fn an_array_that_does_not_fit_is_out_of_memory() {
        let (result, out) = run(
            r#"(module
                (type $a (array i64))
                (func (export "_start")
                  (drop (array.new_default $a (i32.const 0x7fffffff)))))"#,
            &[],
            "",
        );
        assert_eq!(result.ok(), Some(1));
        assert_eq!(out, "Out of memory\n");
    }

    /// The start section runs before `_start`, and it has the constants of a
    /// program.
    #[test]
    fn the_start_section_can_write_and_exit() {
        let (result, out) = run(
            &format!(
                r#"(module {FD_WRITE}
                    (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
                    (memory (export "memory") 1)
                    (data (i32.const 16) "hello\n")
                    {PRINT}
                    (func $start
                      (call $print (i32.const 16) (i32.const 6))
                      (call $exit (i32.const 3)))
                    (start $start)
                    (func (export "_start") (unreachable)))"#
            ),
            &[],
            "",
        );
        assert_eq!(result.ok(), Some(3));
        assert_eq!(out, "hello\n");
    }

    #[test]
    fn a_recursion_without_end_in_the_start_section_overflows_the_stack() {
        let (result, out) = run(
            r#"(module
                (func $forever (param $n i32) (result i32)
                  (i32.add (i32.const 1) (call $forever (local.get $n))))
                (func $start (drop (call $forever (i32.const 0))))
                (start $start)
                (func (export "_start")))"#,
            &[],
            "",
        );
        assert_eq!(result.ok(), Some(1));
        assert_eq!(out, "Stack overflow\n");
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
