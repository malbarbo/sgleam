//! Runs a program on the fast interpreter of WAMR, which has nothing to
//! compile before the program starts. srepl builds WAMR and has the code that
//! calls it. The program of `sgleam wasm` is the only one of its runtime, and a
//! `Session` runs one after another in the same runtime.

mod call_sites;

use srepl::runtime::Trap;
use srepl::runtime::wamr::{Exit, HostFunction, Options, StartError, Wamr};

use super::finish;
use super::imports::{
    self, ProgramState, SGLEAM, Status, WASI, native_functions, sgleam_functions,
};
use super::session::{InvalidLines, State, call_start, cannot_run};
use super::ticker::{Ticker, end_if_stuck};
use crate::error::SgleamError;
use crate::host::check_interrupt;
pub(super) use call_sites::CallSites;

/// What runs the programs.
pub(super) type Runtime = Wamr<State>;

/// The stack of a program, which fits more than 400_000 calls of a small
/// function. Only the part that the calls touch takes memory.
const WASM_STACK: u32 = 64 * 1024 * 1024;

/// Keeps the stack overflow of `trap`, which `env.wasm_try` caught, or ends the
/// program if its lines can not be read.
fn caught(state: &mut State, trap: &Trap) -> Result<(), Exit> {
    state.caught(&trap.frames).map_err(|InvalidLines| Exit(1))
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
pub(super) fn runtime(state: State) -> Result<Runtime, SgleamError> {
    let options = Options {
        max_wasm_stack: WASM_STACK,
        // The start of a program makes its constants.
        start_stack: WASM_STACK,
        // `imports.rs` has what a program can import.
        wasi: None,
    };
    Wamr::with_host(state, options, functions(), caught)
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
    functions.extend(native_functions!(functions));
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
