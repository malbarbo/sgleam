//! Runs the programs of a session, where a program reads the values that the
//! earlier ones computed.

use std::time::Duration;

use ecow::EcoString;
use srepl::runtime::{Frame, Import, Runtime as _, TrapKind, Why};
use srepl::session::{Cell, Ended, Published, Session as Cells};
use wasmparser::{BinaryReaderError, Parser, Payload};

use super::engine::{Runtime, runtime, watch};
use super::imports::{ProgramState, unknown_import};
use super::programs::Programs;
use super::stack_overflow::{StackOverflow, invalid_lines};
use super::{Ending, Failure, Io, Ran, finish};
use crate::engine::ReplFile;
use crate::error::SgleamError;
use crate::host::{self, HostOptions, check_interrupt};

/// A program that `gleam_core::webassembly::module` generated for a session.
/// The name of its module is of no other program of the session.
pub struct Program {
    pub wasm: Vec<u8>,
    /// The names of the exports that a later program imports from the module
    /// `repl`, when this one returns.
    pub exports: Vec<EcoString>,
    /// Whether a later program can call the code of this one without an export
    /// of it, or after it fails, by a function that it kept.
    pub leaves_values: bool,
}

/// What the functions that a program calls know of the ones of its runtime.
pub(super) struct State {
    pub(super) program: ProgramState,
    pub(super) programs: Programs,
    /// Why a function of ours ended the program, when the fault was not the
    /// program's, such as a `gleam.lines` that the compiler wrote wrong.
    failure: Option<String>,
}

impl State {
    pub(super) fn new(program: ProgramState) -> State {
        State {
            program,
            programs: Programs::default(),
            failure: None,
        }
    }

    /// Keeps the stack overflow with `frames`, which `env.wasm_try` caught. If
    /// its lines can not be read, `ending` says so.
    pub(super) fn caught(&mut self, frames: &[Frame]) -> Result<(), InvalidLines> {
        match self.overflow(frames) {
            Ok(overflow) => {
                self.program.caught(&overflow);
                Ok(())
            }
            Err(failure) => {
                self.failure = Some(failure);
                Err(InvalidLines)
            }
        }
    }

    /// The stack overflow with `frames`, or why its lines can not be read.
    fn overflow(&self, frames: &[Frame]) -> Result<StackOverflow, String> {
        self.programs
            .overflow(frames, &self.program.repl_files)
            .map_err(invalid_lines)
    }

    /// How the call that gave `result` ended.
    pub(super) fn ending(&mut self, result: Result<(), Why>) -> Result<Ending, SgleamError> {
        if let Some(failure) = self.failure.take() {
            return Err(cannot_run(&failure));
        }
        Ok(match result {
            Err(Why::Exit(code)) => Ending::Exit(code),
            Err(Why::NoImport { module, name }) => return Err(unknown_import(&module, &name)),
            Err(why @ (Why::Broken(_) | Why::Full(_))) => return Err(cannot_run(&why.to_string())),
            Ok(()) => Ending::Returned,
            // An exception of the program can take the place of the one of an
            // interrupt.
            Err(Why::Trap(_)) if check_interrupt() => Ending::Interrupted,
            Err(Why::Trap(trap)) => match trap.kind {
                TrapKind::Interrupt => Ending::Interrupted,
                TrapKind::StackOverflow => {
                    let overflow = self
                        .overflow(&trap.frames)
                        .map_err(|err| cannot_run(&err))?;
                    Ending::Failed(Failure::StackOverflow(overflow))
                }
                TrapKind::FullHeap => Ending::Failed(Failure::OutOfMemory),
                TrapKind::UncaughtException => Ending::Failed(Failure::UncaughtException),
                _ => Ending::Failed(Failure::Trap(trap.message)),
            },
        })
    }
}

impl Ending {
    /// An interrupt also ends a program that returned meanwhile, as one can
    /// catch the exception that stops it.
    fn or_interrupted(self) -> Ending {
        match self {
            Ending::Returned if check_interrupt() => Ending::Interrupted,
            ending => ending,
        }
    }
}

/// The lines of a program can not be read, which is a bug of the compiler.
pub(super) struct InvalidLines;

/// Runs `program` alone in its runtime, over `state`. `watch` gives what stays alive while the program runs.
pub(super) fn run_alone<W>(
    program: &[u8],
    state: ProgramState,
    watch: impl FnOnce(&Runtime) -> W,
) -> Result<Ran, SgleamError> {
    let mut state = State::new(state);
    state.programs.add(program)?;
    let mut runtime = runtime(state)?;
    let result = {
        let _watch = watch(&runtime);
        call_start(&mut runtime, program)
    };
    let mut state = runtime.state_mut();
    let ending = state.ending(result)?.or_interrupted();
    let code = finish(ending, &mut state.program)?;
    state.program.written()?;
    Ok(Ran {
        code,
        marks: std::mem::take(&mut state.program.marks),
    })
}

/// Calls `_start` of `program`. A program can import a name twice, so it does
/// not run as a cell of a `Session`, which refuses it.
fn call_start(runtime: &mut Runtime, program: &[u8]) -> Result<(), Why> {
    let imports = imports(program).map_err(|err| Why::Broken(err.to_string()))?;
    let imports: Vec<_> = imports.iter().map(|_| Import::Host).collect();
    runtime.start();
    let instance = runtime.instantiate(program, &imports)?;
    let start = runtime
        .export(&instance, "_start")
        .ok_or_else(|| Why::Broken("the program has no _start".into()))?;
    runtime.call(&start)
}

/// The module and the name of each import of `program`.
pub(super) fn imports(program: &[u8]) -> Result<Vec<(&str, &str)>, BinaryReaderError> {
    let mut names = vec![];
    for payload in Parser::new(0).parse_all(program) {
        match payload? {
            Payload::ImportSection(imports) => {
                for import in imports.into_imports() {
                    let import = import?;
                    names.push((import.module, import.name));
                }
            }
            // The imports come before the code, which is long.
            Payload::CodeSectionStart { .. } => break,
            _ => {}
        }
    }
    Ok(names)
}

/// The programs that ran, with the values that they computed.
pub struct Session(Cells<Runtime>);

impl Session {
    pub fn new(options: HostOptions, io: Io) -> Result<Session, SgleamError> {
        host::init()?;
        let state = State::new(ProgramState::new(&[], io, options));
        Ok(Session(Cells::new(runtime(state)?)))
    }

    /// Adds modules that the REPL wrote, for the places in what the programs
    /// print. They stay, as a closure of one can fail in a later program.
    pub fn add_files(&mut self, files: Vec<ReplFile>) {
        let mut state = self.0.runtime_mut().state_mut();
        state.program.repl_files.extend(files);
    }

    /// Runs the `run` of `program`, and returns the time that it took. Its
    /// failure is printed, and comes back as `UserProgramFailed`. The session
    /// goes on after any error. An interrupt stops every program until
    /// `clear_interrupt`.
    pub fn run(&mut self, program: Program) -> Result<Duration, SgleamError> {
        let (ending, elapsed) = self.end(program)?;
        self.answer(ending.or_interrupted(), elapsed)
    }

    /// As `run`, for a program so short that an interrupt that waits since
    /// before it does not count.
    pub fn load(&mut self, program: Program) -> Result<Duration, SgleamError> {
        let (ending, elapsed) = self.end(program)?;
        self.answer(ending, elapsed)
    }

    /// Runs `program`, and returns how it ended and the time that it took.
    fn end(&mut self, program: Program) -> Result<(Ending, Duration), SgleamError> {
        let Program {
            wasm,
            exports,
            leaves_values,
        } = program;
        let name = {
            let mut state = self.0.runtime_mut().state_mut();
            // The last program can have failed inside a quiet call.
            state.program.quiet = 0;
            state.programs.add(&wasm)?
        };
        let has_exports = !exports.is_empty();
        let publishes = exports
            .into_iter()
            .map(|name| Published {
                name: name.to_string(),
                export: name.into(),
            })
            .collect();
        let mut elapsed = Duration::ZERO;
        let ended = {
            let _watch = watch(self.0.runtime_mut());
            self.0.run(&[Cell { wasm, publishes }])
        };
        let result: Result<(), Why> = match ended {
            Ended::Returned(time) => {
                elapsed = time;
                Ok(())
            }
            Ended::Stopped { why, .. } => Err(why),
        };
        let mut state = self.0.runtime_mut().state_mut();
        // The footer of a display in the terminal has no room for a failure.
        state.program.close_display();
        let published = has_exports && result.is_ok();
        let ending = state.ending(result);
        if !published && !leaves_values {
            // A later program has no way to reach this one.
            state.programs.remove(&name);
        }
        Ok((ending?, elapsed))
    }

    fn answer(&mut self, ending: Ending, elapsed: Duration) -> Result<Duration, SgleamError> {
        let mut state = self.0.runtime_mut().state_mut();
        let answer = match ending {
            Ending::Returned => Ok(elapsed),
            Ending::Exit(_) => Err(SgleamError::UserProgramFailed),
            Ending::Interrupted => return Err(SgleamError::Interrupted),
            Ending::Failed(failure) => {
                state.program.print(&failure.to_string());
                Err(SgleamError::UserProgramFailed)
            }
        };
        state.program.written()?;
        answer
    }
}

/// The error for a program that can not run, with the reason.
pub(super) fn cannot_run(message: &str) -> SgleamError {
    SgleamError::Other(message.into())
}

#[cfg(test)]
mod tests {
    use super::super::tests::Output;
    use super::{Io, Program, Session};
    use crate::error::SgleamError;
    use crate::host::HostOptions;

    fn session() -> (Session, Output) {
        let stdout = Output::default();
        let io = Io {
            stdin: Box::new(std::io::empty()),
            stdout: Box::new(stdout.clone()),
            stderr: Box::new(std::io::sink()),
        };
        let session = Session::new(HostOptions::default(), io).expect("a session");
        (session, stdout)
    }

    fn program(wat: &str, exports: &[&str]) -> Program {
        Program {
            wasm: wat::parse_str(wat).expect("a valid module"),
            exports: exports.iter().map(|&name| name.into()).collect(),
            leaves_values: false,
        }
    }

    /// Runs the module `$module` with `fields` after a first program that
    /// computed the number 42, which it checks.
    fn check_value(session: &mut Session, module: &str) {
        let wat = format!(
            r#"(module ${module}
                (import "repl" "value" (global $value i32))
                (func (export "run")
                  (if (i32.ne (global.get $value) (i32.const 42)) (then (unreachable)))))"#
        );
        session
            .run(program(&wat, &[]))
            .unwrap_or_else(|err| panic!("{module}: {err:?}"));
    }

    const VALUE: &str = r#"(module $value
        (global (export "value") i32 (i32.const 42))
        (func (export "run")))"#;

    #[test]
    fn the_session_goes_on_after_each_failure() {
        let (mut session, out) = session();
        session.run(program(VALUE, &["value"])).expect("the value");
        let failures = [
            ("(unreachable)", "WebAssembly trap: unreachable\n"),
            ("(throw $failure)", "Uncaught WebAssembly exception\n"),
            ("(call $exit (i32.const 1))", ""),
            ("(call $exit (i32.const 0))", ""),
            ("(call $forever)", "Stack overflow\n"),
            (
                "(drop (array.new_default $bytes (i32.const 0x7fffffff)))",
                "Out of memory\n",
            ),
        ];
        let mut printed = String::new();
        for (number, (body, message)) in failures.iter().enumerate() {
            let wat = format!(
                r#"(module $failure{number}
                    (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
                    (type $bytes (array (mut i8)))
                    (tag $failure)
                    (memory (export "memory") 1)
                    (func $forever (call $forever) (drop (i32.const 0)))
                    (func (export "run") {body}))"#
            );
            let result = session.run(program(&wat, &[]));
            assert!(
                matches!(result, Err(SgleamError::UserProgramFailed)),
                "{result:?} from {body}"
            );
            printed.push_str(message);
            assert_eq!(out.text(), printed, "{body}");
            check_value(&mut session, &format!("after{number}"));
        }
    }

    #[test]
    fn a_program_that_does_not_link_leaves_the_session() {
        let (mut session, _) = session();
        session.run(program(VALUE, &["value"])).expect("the value");
        let result = session.run(program(
            r#"(module $a (import "foo" "bar" (func)) (func (export "run")))"#,
            &[],
        ));
        assert!(
            matches!(result, Err(SgleamError::UnknownImport { .. })),
            "{result:?}"
        );
        let result = session.run(program(
            r#"(module $b (import "repl" "missing" (global i32)) (func (export "run")))"#,
            &[],
        ));
        assert!(matches!(result, Err(SgleamError::Other(_))), "{result:?}");
        check_value(&mut session, "after");
    }

    #[test]
    fn a_program_that_fails_does_not_give_its_exports() {
        let (mut session, _) = session();
        session.run(program(VALUE, &["value"])).expect("the value");
        let result = session.run(program(
            r#"(module $a (global (export "value") i32 (i32.const 7))
                (func (export "run") (unreachable)))"#,
            &["value"],
        ));
        assert!(result.is_err());
        check_value(&mut session, "after");
    }

    #[test]
    fn two_programs_with_one_module_name_do_not_run() {
        let (mut session, _) = session();
        session.run(program(VALUE, &["value"])).expect("the value");
        let result = session.run(program(VALUE, &["value"]));
        assert!(matches!(result, Err(SgleamError::Other(_))), "{result:?}");
    }

    /// The type of `$f` and `$g`, which receive a function of this type and call
    /// it with themselves.
    const TYPE: &str = "(rec (type $t (func (param (ref null $t)) (result i32))))";

    /// Runs a program with `$f` and another with `$g`, whose body is `body`
    /// with their name in the place of `$self`, and then calls `$f` with `$g`.
    /// `gleam.lines` gives the line 6 of `a.gleam` and the line 10 of `b.gleam`
    /// to the call at the offset 7 of the bodies.
    fn call_between_programs(session: &mut Session, body: &str) -> Result<(), SgleamError> {
        for (module, name, line) in [("a", "f", "06"), ("b", "g", "0a")] {
            let body = body.replace("$self", &format!("${name}"));
            let wat = format!(
                r#"(module ${module} {TYPE}
                    (func ${name} (type $t) {body})
                    (elem declare func ${name})
                    (global (export "{name}") (ref null $t) (ref.func ${name}))
                    (func (export "run"))
                    (@custom "gleam.lines"
                      "\02\01{name}\0bsrc/{module}.gleam"
                      "\01\00\00\01"
                      "\01\00\07\{line}"))"#
            );
            session.run(program(&wat, &[name])).expect("a function");
        }
        let wat = format!(
            r#"(module $c {TYPE}
                (import "repl" "f" (global $f (ref null $t)))
                (import "repl" "g" (global $g (ref null $t)))
                (func (export "run")
                  (drop (call_ref $t (global.get $g) (global.get $f)))))"#
        );
        session.run(program(&wat, &[])).map(|_| ())
    }

    #[test]
    fn a_stack_overflow_shows_the_calls_of_two_programs() {
        let (mut session, out) = session();
        session.run(program(VALUE, &["value"])).expect("the value");
        let result = call_between_programs(
            &mut session,
            "(i32.add (i32.const 1)
              (call_ref $t (ref.func $self) (local.get 0)))",
        );
        assert!(
            matches!(result, Err(SgleamError::UserProgramFailed)),
            "{result:?}"
        );
        assert_eq!(
            out.text(),
            "Stack overflow\n  at f (a.gleam:6)\n  at g (b.gleam:10)\n  ...\n"
        );
        check_value(&mut session, "after");
    }

    /// swasm takes stack for a tail call to another program.
    #[test]
    fn tail_calls_between_two_programs_overflow_the_stack() {
        let (mut session, out) = session();
        session.run(program(VALUE, &["value"])).expect("the value");
        let result = call_between_programs(
            &mut session,
            "(return_call_ref $t (ref.func $self) (local.get 0))",
        );
        assert!(
            matches!(result, Err(SgleamError::UserProgramFailed)),
            "{result:?}"
        );
        assert!(out.text().starts_with("Stack overflow\n"), "{}", out.text());
        check_value(&mut session, "after");
    }

    /// A list of a million numbers, which the start of a program makes. The
    /// next program allocates 400 MB that nothing keeps, so the heap collects,
    /// and then counts the list.
    #[test]
    fn a_deep_value_of_an_earlier_program_survives_a_collection() {
        const LIST: &str = "(rec (type $list (struct (field i32) (field (ref null $list)))))";
        let (mut session, out) = session();
        let wat = format!(
            r#"(module $list {LIST}
                (global $value (export "list") (mut (ref null $list)) (ref.null $list))
                (func $start (local $n i32)
                  (loop $again
                    (global.set $value
                      (struct.new $list (local.get $n) (global.get $value)))
                    (br_if $again (i32.lt_u
                      (local.tee $n (i32.add (local.get $n) (i32.const 1)))
                      (i32.const 1000000)))))
                (start $start)
                (func (export "run")))"#
        );
        session.run(program(&wat, &["list"])).expect("the list");
        let wat = format!(
            r#"(module $count {LIST}
                (type $bytes (array (mut i8)))
                (import "repl" "list" (global $value (mut (ref null $list))))
                (func (export "run") (local $n i32) (local $list (ref null $list))
                  (loop $again
                    (drop (array.new_default $bytes (i32.const 1000000)))
                    (br_if $again (i32.lt_u
                      (local.tee $n (i32.add (local.get $n) (i32.const 1)))
                      (i32.const 400))))
                  (local.set $n (i32.const 0))
                  (local.set $list (global.get $value))
                  (block $end
                    (loop $again
                      (br_if $end (ref.is_null (local.get $list)))
                      (local.set $list (struct.get $list 1 (local.get $list)))
                      (local.set $n (i32.add (local.get $n) (i32.const 1)))
                      (br $again)))
                  (if (i32.ne (local.get $n) (i32.const 1000000)) (then (unreachable)))))"#
        );
        let result = session.run(program(&wat, &[]));
        assert!(result.is_ok(), "{result:?} {}", out.text());
    }
}
