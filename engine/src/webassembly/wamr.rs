//! Runs a program on the fast interpreter of WAMR, which has nothing to
//! compile before the program starts. srepl builds WAMR and has the code that
//! calls it. The program of `sgleam wasm` is the only one of its runtime, and
//! `Session` runs one after another in the same runtime.

mod call_sites;
mod programs;
mod session;

use srepl::runtime::wamr::{Exit, HostFunction, Options, StartError, Wamr};
use srepl::runtime::{Import, Runtime, Trap, TrapKind, Why};
use wasmparser::{BinaryReaderError, Parser, Payload};

use super::finish;
use super::imports::{self, ProgramState, SGLEAM, Status, WASI, memory_functions, unknown_import};
use super::stack_overflow::StackOverflow;
use super::stack_overflow::invalid_lines;
use super::ticker::{Ticker, end_if_stuck};
use super::{Ending, Failure};
use crate::error::SgleamError;
use crate::host::check_interrupt;
use programs::Programs;
pub use session::{Program, Session};

/// The stack of a program, which fits more than 400_000 calls of a small
/// function. Only the part that the calls touch takes memory.
const WASM_STACK: u32 = 64 * 1024 * 1024;

/// What the functions that a program calls know of the ones of its runtime.
struct State {
    program: ProgramState,
    programs: Programs,
    /// Why a function of ours ended the program, when the fault was not the
    /// program's, such as a `gleam.lines` that the compiler wrote wrong.
    failure: Option<String>,
}

impl State {
    fn new(program: ProgramState) -> State {
        State {
            program,
            programs: Programs::default(),
            failure: None,
        }
    }

    /// Keeps the stack overflow of `trap`, which `env.wasm_try` caught, or ends
    /// the program if its lines can not be read.
    fn caught(&mut self, trap: &Trap) -> Result<(), Exit> {
        match self.overflow(trap) {
            Ok(overflow) => {
                self.program.caught(&overflow);
                Ok(())
            }
            Err(failure) => {
                self.failure = Some(failure);
                Err(Exit(1))
            }
        }
    }

    /// The stack overflow of `trap`, or why its lines can not be read.
    fn overflow(&self, trap: &Trap) -> Result<StackOverflow, String> {
        self.programs
            .overflow(trap, &self.program.repl_files)
            .map_err(invalid_lines)
    }

    /// How the call that gave `result` ended.
    fn ending(&mut self, result: Result<(), Why>) -> Result<Ending, SgleamError> {
        if let Some(failure) = self.failure.take() {
            return Err(cannot_run(&failure));
        }
        Ok(match result {
            Err(Why::Exit(code)) => Ending::Exit(code),
            Err(Why::NoImport { module, name }) => return Err(unknown_import(&module, &name)),
            Err(why @ (Why::Broken(_) | Why::Full(_))) => return Err(cannot_run(&why.to_string())),
            // An exception of the program can take the place of the one of an
            // interrupt.
            Ok(()) | Err(Why::Trap(_)) if check_interrupt() => Ending::Interrupted,
            Ok(()) => Ending::Returned,
            Err(Why::Trap(trap)) => match trap.kind {
                TrapKind::Interrupt => Ending::Interrupted,
                TrapKind::StackOverflow => {
                    let overflow = self.overflow(&trap).map_err(|err| cannot_run(&err))?;
                    Ending::Failed(Failure::StackOverflow(overflow))
                }
                TrapKind::FullHeap => Ending::Failed(Failure::OutOfMemory),
                TrapKind::UncaughtException => Ending::Failed(Failure::UncaughtException),
                _ => Ending::Failed(Failure::Trap(trap.message)),
            },
        })
    }
}

/// Runs `program` over `state`, and returns the code that it exits with.
pub(super) fn run(program: &[u8], state: ProgramState) -> Result<u8, SgleamError> {
    let displaying = state.host.displaying();
    let mut state = State::new(state);
    state.programs.add(program)?;
    let mut runtime = runtime(state)?;
    let mut stop_if_interrupted = stop_if_interrupted(&runtime);
    let mut end_if_stuck = end_if_stuck(displaying);
    let ticker = Ticker::start(move || {
        stop_if_interrupted();
        end_if_stuck();
    });
    let result = call_start(&mut runtime, program);
    drop(ticker);
    let mut state = runtime.state_mut();
    let ending = state.ending(result)?;
    finish(ending, &mut state.program)
}

/// A runtime whose programs have the functions of `imports.rs`, over `state`.
fn runtime(state: State) -> Result<Wamr<State>, SgleamError> {
    let options = Options {
        max_wasm_stack: WASM_STACK,
        // The start of a program makes its constants.
        start_stack: WASM_STACK,
        // `imports.rs` has what a program can import.
        wasi: None,
    };
    Wamr::with_host(state, options, functions(), State::caught)
        .map_err(|err: StartError| cannot_run(&err.to_string()))
}

/// Returns the function that a tick calls to stop the code of `runtime` after
/// an interrupt. It stops the code at each tick, as a program can clear an
/// exception at the moment that this one comes.
fn stop_if_interrupted(runtime: &Wamr<State>) -> impl FnMut() + Send + 'static {
    let stop = runtime.stopper();
    move || {
        if check_interrupt() {
            stop();
        }
    }
}

/// Calls `_start` of `program`. A program can import a name twice, so it does
/// not run as a cell of a `Session`, which refuses it.
fn call_start(runtime: &mut Wamr<State>, program: &[u8]) -> Result<(), Why> {
    let count = import_count(program).map_err(|err| Why::Broken(err.to_string()))?;
    let imports: Vec<_> = (0..count).map(|_| Import::Host).collect();
    runtime.start();
    let instance = runtime.instantiate(program, &imports)?;
    let start = runtime
        .export(&instance, "_start")
        .ok_or_else(|| Why::Broken("the program has no _start".into()))?;
    runtime.call(&start)
}

fn import_count(program: &[u8]) -> Result<usize, BinaryReaderError> {
    let mut count = 0;
    for payload in Parser::new(0).parse_all(program) {
        match payload? {
            Payload::ImportSection(imports) => {
                for import in imports.into_imports() {
                    import?;
                    count += 1;
                }
            }
            // The imports come before the code, which is long.
            Payload::CodeSectionStart { .. } => break,
            _ => {}
        }
    }
    Ok(count)
}

/// The functions that a program can import, but for `env.wasm_try`, which srepl
/// has.
fn functions() -> Vec<HostFunction<State>> {
    macro_rules! functions {
        ($($module:ident $name:ident($($param:ident: $type:ty),*);)*) => {
            vec![$(HostFunction::new(
                $module,
                stringify!($name),
                |memory, state: &mut State, ($($param,)*): ($($type,)*)| {
                    let state = &mut state.program;
                    Ok(imports::$name(memory, state, $($param),*).status(state))
                },
            )),*]
        };
    }
    let mut functions = memory_functions!(functions);
    functions.push(HostFunction::new(
        WASI,
        "proc_exit",
        |_, _: &mut State, (code,): (i32,)| Err::<(), _>(Exit(code)),
    ));
    functions
}

/// The error for a program that can not run, with the reason.
fn cannot_run(message: &str) -> SgleamError {
    SgleamError::Other(message.into())
}

#[cfg(test)]
mod tests {
    use super::super::tests::run;

    /// The start of a program makes its constants, with all the parts of one on
    /// the stack. wasmtime takes more than a minute to compile this one.
    #[test]
    fn a_constant_with_ten_thousand_parts_fits_in_the_stack() {
        let parts = "struct.new_default $t\n".repeat(10_000);
        let (result, _) = run(&format!(
            r#"(module (type $t (struct)) (type $list (array (ref $t)))
                (global $constant (mut (ref null $list)) (ref.null $list))
                (func $start {parts} array.new_fixed $list 10000 global.set $constant)
                (start $start)
                (func (export "_start")))"#
        ));
        assert_eq!(result.ok(), Some(0));
    }
}
