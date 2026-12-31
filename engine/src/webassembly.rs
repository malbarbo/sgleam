//! Runs the files of the user, and their examples, on WebAssembly. The program
//! that gleam generates calls the functions that `sgleam/internal/wasi`
//! imports, and `env.wasm_try`, which `failure.isolate` imports. swasm answers
//! them, and in the browser the page does.

mod images;
mod imports;
mod repl_files;
mod stack_overflow;
#[cfg(not(target_arch = "wasm32"))]
mod ticker;
#[cfg(not(target_arch = "wasm32"))]
mod wasi;

#[cfg(target_arch = "wasm32")]
mod page;
#[cfg(target_arch = "wasm32")]
use page as engine;

#[cfg(not(target_arch = "wasm32"))]
mod swasm;
#[cfg(not(target_arch = "wasm32"))]
use swasm as engine;

mod programs;
mod repl;
mod session;
pub use repl::{WebAssemblyEngine, new_page_repl, new_repl};
pub use session::{Program, Session};

use std::fmt::{self, Display, Formatter};
use std::io::{Read, Write};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

use camino::Utf8PathBuf;

use crate::coverage::{self, Coverage};
use crate::error::SgleamError;
use crate::gleam::WebAssemblyBuild;
use crate::host::{self, HostOptions};
use crate::webassembly_program::{Tests, main_program, tests_program};
use imports::ProgramState;
use stack_overflow::StackOverflow;
#[cfg(not(target_arch = "wasm32"))]
use ticker::{Ticker, end_if_stuck};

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
enum Ending {
    Returned,
    /// `proc_exit` with its code. The program printed its own failure.
    Exit(i32),
    Interrupted,
    Failed(Failure),
}

/// What a program that ended leaves.
struct Ran {
    /// The code that it exits with.
    code: u8,
    /// If each of its coverage marks ran.
    marks: Vec<bool>,
}

/// A failure that the program did not print.
enum Failure {
    StackOverflow(StackOverflow),
    OutOfMemory,
    UncaughtException,
    Trap(String),
}

impl Display for Failure {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Failure::StackOverflow(overflow) => overflow.fmt(f),
            Failure::OutOfMemory => f.write_str("Out of memory"),
            Failure::UncaughtException => f.write_str("Uncaught WebAssembly exception"),
            Failure::Trap(trap) => write!(f, "WebAssembly trap: {trap}"),
        }
    }
}

/// The code of a program that fails, or that exits with a code that does not
/// fit in a byte.
const FAILURE: u8 = 1;

/// Runs the `main` or the `smain` of the first file of `build`, and returns the
/// code that the program exits with. `args` are what `smain` finds in its env.
pub fn run_main(
    build: &WebAssemblyBuild,
    options: HostOptions,
    args: &[String],
) -> Result<u8, SgleamError> {
    run_with(&main_program(build, args)?, options, args, Io::std())
}

/// Runs the examples of each of `user_files`, which are in `build`, and returns 0
/// if they all pass. The coverage is empty if `coverage` does not ask for it, or
/// if there is no program to run.
pub fn run_test(
    build: &WebAssemblyBuild,
    user_files: &[Utf8PathBuf],
    options: HostOptions,
    coverage: bool,
) -> (Coverage, Result<u8, SgleamError>) {
    match tests_program(build, user_files, coverage) {
        Ok(tests) => run_tests(tests, options),
        Err(err) => (Ok(vec![]), Err(err)),
    }
}

/// Runs `tests`, and returns its coverage, with the regions that ran, and 0 if
/// all the examples pass. The regions keep what ran also when an example fails
/// or a failure stops the run, but not when Ctrl-C does.
fn run_tests(tests: Tests, options: HostOptions) -> (Coverage, Result<u8, SgleamError>) {
    let Tests { program, coverage } = tests;
    let marks = coverage
        .iter()
        .flatten()
        .map(|file| file.regions.len())
        .sum();
    match run_marked(&program, options, &[], Io::std(), marks) {
        Ok(Ran { code, marks }) => {
            let coverage = coverage.map(|mut files| {
                coverage::set_ran(&mut files, |n| marks.get(n) == Some(&true));
                files
            });
            (coverage, Ok(code))
        }
        Err(err) => (coverage.map(|_| vec![]), Err(err)),
    }
}

/// Runs `program` with `args` on `io`. A failure of the program goes to the
/// stdout of `io`, as on the JavaScript target, and the code is 1. An error is
/// only for a program that could not run, that Ctrl-C stopped, or whose output
/// could not be written.
pub fn run_with(
    program: &[u8],
    options: HostOptions,
    args: &[String],
    io: Io,
) -> Result<u8, SgleamError> {
    run_marked(program, options, args, io, 0).map(|ran| ran.code)
}

/// As `run_with`, for a program that has as many coverage marks as `marks`.
fn run_marked(
    program: &[u8],
    options: HostOptions,
    args: &[String],
    io: Io,
    marks: usize,
) -> Result<Ran, SgleamError> {
    host::init()?;
    let mut state = ProgramState::new(args, io, options);
    state.marks = vec![false; marks];
    engine::run(program, state)
}

/// Prints how the program that has `state` failed, if it did, and returns the
/// code that it exits with.
fn finish(ending: Ending, state: &mut ProgramState) -> Result<u8, SgleamError> {
    // The footer of a display in the terminal has no room for a failure.
    state.close_display();
    match ending {
        Ending::Returned => Ok(0),
        Ending::Exit(code) => Ok(u8::try_from(code).unwrap_or(FAILURE)),
        Ending::Interrupted => Err(SgleamError::Interrupted),
        Ending::Failed(failure) => {
            // No one may be reading the stdout, and then an interrupt ends
            // the wait.
            #[cfg(not(target_arch = "wasm32"))]
            let _ticker = Ticker::start(end_if_stuck(Arc::default()));
            state.print(&failure.to_string());
            Ok(FAILURE)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::Write;
    use std::rc::Rc;

    use super::{Io, run_with};
    use crate::error::SgleamError;
    use crate::host::HostOptions;

    #[derive(Clone, Default)]
    pub(super) struct Output(Rc<RefCell<Vec<u8>>>);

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
        pub(super) fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.borrow()).into_owned()
        }
    }

    /// Runs the module of `wat` without args and with an empty stdin, and
    /// returns the result with what it wrote to stdout.
    pub(super) fn run(wat: &str) -> (Result<u8, SgleamError>, String) {
        run_with_input(wat, &[], "")
    }

    /// As `run`, with `args` and `stdin`.
    fn run_with_input(wat: &str, args: &[&str], stdin: &str) -> (Result<u8, SgleamError>, String) {
        let program = wat::parse_str(wat).expect("a valid module");
        let stdout = Output::default();
        let io = Io {
            stdin: Box::new(std::io::Cursor::new(stdin.as_bytes().to_vec())),
            stdout: Box::new(stdout.clone()),
            stderr: Box::new(std::io::sink()),
        };
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let result = run_with(&program, HostOptions::default(), &args, io);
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
        let (result, out) = run(&format!(
            r#"(module {FD_WRITE}
                    (memory (export "memory") 1)
                    (data (i32.const 16) "hello\n")
                    {PRINT}
                    (func (export "_start") (call $print (i32.const 16) (i32.const 6))))"#
        ));
        assert_eq!(result.ok(), Some(0));
        assert_eq!(out, "hello\n");
    }

    #[test]
    fn proc_exit_gives_its_code() {
        let (result, _) = run(r#"(module
                (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
                (func (export "_start") (call $exit (i32.const 3)) (unreachable)))"#);
        assert_eq!(result.ok(), Some(3));
    }

    #[test]
    fn a_code_that_does_not_fit_in_a_byte_is_1() {
        for (code, expected) in [("255", 255), ("256", 1), ("-1", 1)] {
            let (result, _) = run(&format!(
                r#"(module
                        (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
                        (func (export "_start") (call $exit (i32.const {code}))))"#
            ));
            assert_eq!(result.ok(), Some(expected), "{code}");
        }
    }

    #[test]
    fn a_trap_says_what_happened() {
        let (result, out) = run(r#"(module (func (export "_start") (unreachable)))"#);
        assert_eq!(result.ok(), Some(1));
        assert!(out.starts_with("WebAssembly trap: "), "{out}");
    }

    #[test]
    fn an_exception_that_no_one_catches_says_so() {
        let (result, out) =
            run(r#"(module (tag $failure) (func (export "_start") (throw $failure)))"#);
        assert_eq!(result.ok(), Some(1));
        assert_eq!(out, "Uncaught WebAssembly exception\n");
    }

    #[test]
    fn an_import_that_sgleam_does_not_provide_names_itself() {
        let (result, _) = run(r#"(module (import "foo" "bar" (func)) (func (export "_start")))"#);
        match result {
            Err(SgleamError::UnknownImport { module, name }) => {
                assert_eq!((module.as_str(), name.as_str()), ("foo", "bar"));
            }
            other => panic!("{other:?}"),
        }
    }

    /// The program writes before the call that has the wrong type, so a
    /// check made only at the call fails here.
    #[test]
    fn an_import_with_another_type_does_not_run() {
        for import in [
            r#"(import "wasi_snapshot_preview1" "random_get" (func (param i64 i32) (result i32)))"#,
            r#"(import "wasi_snapshot_preview1" "random_get" (func (param i32 i32)))"#,
            r#"(import "env" "wasm_try" (func (param externref externref) (result i32)))"#,
            r#"(import "env" "wasm_try" (global i32))"#,
        ] {
            let (result, out) = run(&format!(
                r#"(module {FD_WRITE}
                        {import}
                        (memory (export "memory") 1)
                        {PRINT}
                        (func (export "_start") (call $print (i32.const 16) (i32.const 1))))"#
            ));
            assert!(matches!(result, Err(SgleamError::Other(_))), "{import}");
            assert_eq!(out, "", "{import}");
        }
    }

    #[test]
    fn a_start_with_another_type_does_not_run() {
        for start in [
            r#"(func (export "_start") (result i32) (i32.const 0))"#,
            r#"(func (export "_start") (param i32))"#,
        ] {
            let (result, _) = run(&format!("(module {start})"));
            assert!(matches!(result, Err(SgleamError::Other(_))), "{start}");
        }
    }

    /// More than the 88_000 calls of the JavaScript target.
    #[test]
    fn four_hundred_thousand_nested_calls_fit_in_the_stack() {
        let (result, _) = run(r#"(module
                (func $down (param $n i32) (result i32)
                  (if (result i32) (i32.eqz (local.get $n))
                    (then (i32.const 0))
                    (else (i32.add (i32.const 1)
                      (call $down (i32.sub (local.get $n) (i32.const 1)))))))
                (func (export "_start") (drop (call $down (i32.const 400000)))))"#);
        assert_eq!(result.ok(), Some(0));
    }

    #[test]
    fn a_recursion_without_end_overflows_the_stack() {
        let (result, out) = run(r#"(module
                (func $forever (param $n i32) (result i32)
                  (i32.add (i32.const 1) (call $forever (local.get $n))))
                (func (export "_start") (drop (call $forever (i32.const 0)))))"#);
        assert_eq!(result.ok(), Some(1));
        assert_eq!(out, "Stack overflow\n");
    }

    /// The calls of `$f` and `$g` are at the offset 5 of their bodies, after
    /// the declarations of the locals, `i32.const 1` and `local.get 0`, and
    /// `gleam.lines` gives them the lines 6 and 10 of `src/m.gleam`.
    #[test]
    fn a_stack_overflow_shows_the_calls_that_repeat() {
        let (result, out) = run(r#"(module
                (func $f (param $n i32) (result i32)
                  (i32.add (i32.const 1) (call $g (local.get $n))))
                (func $g (param $n i32) (result i32)
                  (i32.add (i32.const 1) (call $f (local.get $n))))
                (func (export "_start") (drop (call $f (i32.const 0))))
                (@custom "gleam.lines"
                  "\03\01f\01g\0bsrc/m.gleam"
                  "\02\00\00\02\01\01\02"
                  "\02\00\05\06\01\05\0a"))"#);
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
        let (result, _) = run(&wasm_try_module(""));
        assert_eq!(result.ok(), Some(0));
    }

    /// The program goes on after each stack overflow.
    #[test]
    fn wasm_try_returns_1_after_a_stack_overflow() {
        let (result, _) = run(&wasm_try_module("(drop (call $forever (i32.const 0)))"));
        assert_eq!(result.ok(), Some(2));
    }

    /// `$print_overflow` asks for the size of the text before the text. The
    /// second overflow takes the place of the first.
    #[test]
    fn stack_overflow_gives_the_calls_that_wasm_try_caught() {
        let (result, out) = run(&format!(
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
        ));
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
        let (result, _) = run(&wasm_try_module("(call $exit (i32.const 7))"));
        assert_eq!(result.ok(), Some(7));
    }

    #[test]
    fn another_trap_goes_through_wasm_try() {
        let (result, out) = run(&wasm_try_module("(unreachable)"));
        assert_eq!(result.ok(), Some(1));
        assert!(out.starts_with("WebAssembly trap: "), "{out}");
    }

    /// Each call of `$f` writes a byte and calls `wasm_try` with `$f`, until
    /// the stack of the host ends.
    #[test]
    fn nested_calls_of_wasm_try_overflow_the_stack() {
        let (result, out) = run(&format!(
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
        ));
        assert_eq!(result.ok(), Some(0));
        assert!(out.len() > 500, "{} calls", out.len());
        assert!(out.bytes().all(|byte| byte == b'.'));
    }

    #[test]
    fn an_array_that_does_not_fit_is_out_of_memory() {
        let (result, out) = run(r#"(module
                (type $a (array i64))
                (func (export "_start")
                  (drop (array.new_default $a (i32.const 0x7fffffff)))))"#);
        assert_eq!(result.ok(), Some(1));
        assert_eq!(out, "Out of memory\n");
    }

    /// The start section runs before `_start`, and it has the constants of a
    /// program.
    #[test]
    fn the_start_section_can_write_and_exit() {
        let (result, out) = run(&format!(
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
        ));
        assert_eq!(result.ok(), Some(3));
        assert_eq!(out, "hello\n");
    }

    #[test]
    fn a_recursion_without_end_in_the_start_section_overflows_the_stack() {
        let (result, out) = run(r#"(module
                (func $forever (param $n i32) (result i32)
                  (i32.add (i32.const 1) (call $forever (local.get $n))))
                (func $start (drop (call $forever (i32.const 0))))
                (start $start)
                (func (export "_start")))"#);
        assert_eq!(result.ok(), Some(1));
        assert_eq!(out, "Stack overflow\n");
    }

    #[test]
    fn args_get_gives_the_name_of_the_program_and_the_args() {
        let (result, out) = run_with_input(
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
        let (result, out) = run_with_input(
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
