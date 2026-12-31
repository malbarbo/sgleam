//! Runs a program on the interpreter of swasm, which has nothing to
//! compile before the program starts. srepl builds swasm and has the code that
//! calls it. The program of `sgleam wasm` is the only one of its runtime, and a
//! `Session` runs one after another in the same runtime.

mod call_sites;

use srepl::runtime::Trap;
use srepl::runtime::swasm::{Exit, HostFunction, Options, StartError, Swasm};

use super::imports::{self, ProgramState, SGLEAM, Status, WASI, sgleam_functions};
use super::session::{InvalidLines, State, cannot_run, run_alone};
use super::ticker::{Ticker, end_if_stuck};
use crate::error::SgleamError;
use crate::host::check_interrupt;
pub(super) use call_sites::CallSites;

/// What runs the programs.
pub(super) type Runtime = Swasm<State>;

/// The stack of a program, which fits more than 400_000 calls of a small
/// function. Only the part that the calls touch takes memory.
const WASM_STACK: u32 = 64 * 1024 * 1024;

/// The stack of the start of a program, which makes its constants. A list of
/// 100_000 numbers fits. A program that another one calls keeps a stack of this
/// size that nothing uses, which on Windows takes memory, so each input of a
/// session of the REPL does.
const START_STACK: u32 = 1024 * 1024;

/// Keeps the stack overflow of `trap`, which `env.wasm_try` caught, or ends the
/// program if its lines can not be read.
fn caught(state: &mut State, trap: &Trap) -> Result<(), Exit> {
    state.caught(&trap.frames).map_err(|InvalidLines| Exit(1))
}

/// Runs `program` over `state`, and returns the code that it exits with.
pub(super) fn run(program: &[u8], state: ProgramState) -> Result<u8, SgleamError> {
    let mut end_if_stuck = end_if_stuck(state.host.displaying());
    run_alone(program, state, |runtime| {
        let mut stop_if_interrupted = stop_if_interrupted(runtime);
        Ticker::start(move || {
            stop_if_interrupted();
            end_if_stuck();
        })
    })
}

/// A runtime whose programs have the functions of `imports.rs`, over `state`.
pub(super) fn runtime(state: State) -> Result<Runtime, SgleamError> {
    let options = Options {
        max_wasm_stack: WASM_STACK,
        start_stack: START_STACK,
        // `imports.rs` has what a program can import.
        wasi: None,
    };
    Swasm::with_host(state, options, functions(), caught)
        .map_err(|err: StartError| cannot_run(&err.to_string()))
}

/// Returns the function that a tick calls to stop the code of `runtime` after
/// an interrupt. It stops the code at each tick, as a program can clear an
/// exception at the moment that this one comes.
fn stop_if_interrupted(runtime: &Runtime) -> impl FnMut() + Send + 'static {
    let stop = runtime.stopper();
    move || {
        if check_interrupt() {
            stop();
        }
    }
}

/// Stops the code of `runtime` after an interrupt, until the drop of what it
/// returns.
pub(super) fn watch(runtime: &Runtime) -> Ticker {
    Ticker::start(stop_if_interrupted(runtime))
}

/// The functions that a program can import, but for `env.wasm_try`, which srepl
/// has.
fn functions() -> Vec<HostFunction<State>> {
    macro_rules! functions {
        ($($module:ident $import:literal $name:ident $(as $export:ident)? ($($param:ident: $type:ty),*);)*) => {
            vec![$(HostFunction::new(
                $module,
                $import,
                |memory, state: &mut State, ($($param,)*): ($($type,)*)| {
                    let state = &mut state.program;
                    Ok(imports::$name(memory, state, $($param),*).status(state))
                },
            )),*]
        };
    }
    let mut functions = sgleam_functions!(functions);
    // The page has these in another way: it gives the WASI, and the calls of a
    // stack overflow come from the browser.
    functions.extend(functions! {
        WASI "args_sizes_get" args_sizes_get(count: i32, size: i32);
        WASI "args_get" args_get(pointers: i32, buffer: i32);
        WASI "random_get" random_get(buffer: i32, size: i32);
        WASI "clock_time_get" clock_time_get(clock: i32, precision: i64, time: i32);
        WASI "fd_read" fd_read(fd: i32, iovecs: i32, count: i32, size: i32);
        WASI "fd_write" fd_write(fd: i32, iovecs: i32, count: i32, size: i32);
        SGLEAM "stack_overflow" stack_overflow(buffer: i32, capacity: i32, size: i32);
    });
    functions.push(HostFunction::new(
        WASI,
        "proc_exit",
        |_, _: &mut State, (code,): (i32,)| Err::<(), _>(Exit(code)),
    ));
    functions
}

#[cfg(test)]
mod tests {
    use super::super::tests::run;

    /// The start of a program makes its constants, with all the parts of one on
    /// the stack.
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
