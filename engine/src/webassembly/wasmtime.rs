//! Runs a program on wasmtime, which compiles it first.

use std::num::NonZeroUsize;
use std::sync::LazyLock;

use gleam_core::webassembly::{Lines, LinesError};
use wasmtime::{
    AnyRef, Caller, Collector, Config, Engine, Extern, Func, GcHeapOutOfMemory, Linker, Module,
    Rooted, Store, ThrownException, Trap, UnknownImportError, UpdateDeadline, Val, WasmBacktrace,
};

use super::imports::{
    self, Errno, ProgramState, SGLEAM, Status, WASI, errno, memory_functions, unknown_import,
};
use super::stack_overflow::{Call, MAX_FRAMES, StackOverflow, invalid_lines};
use super::ticker::{Ticker, end_if_stuck};
use super::{Ending, Failure};
use crate::error::SgleamError;
use crate::host::check_interrupt;

/// The stack of a program, which fits about 500_000 calls of a small
/// function. wasmtime walks the whole stack for the backtrace of a stack
/// overflow, so a larger stack makes each overflow slower, and a test can
/// have many of them. Only the part that the calls touch takes memory.
const MAX_WASM_STACK: usize = 16 * 1024 * 1024;

/// The stack of the host under the program, for the compile and the calls of
/// WASI.
const HOST_STACK: usize = 16 * 1024 * 1024;

/// The import of `failure.isolate`, which calls a function of the program
/// and returns 1 when a stack overflow ended the call.
const WASM_TRY: (&str, &str) = ("env", "wasm_try");

/// The error that `proc_exit` ends the program with.
#[derive(Debug)]
struct Exit(i32);

impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "exit with {}", self.0)
    }
}

impl std::error::Error for Exit {}

/// Runs `program`, and calls `finish` with how it ended and its state.
pub(super) fn run<R>(
    program: &[u8],
    state: ProgramState,
    finish: impl FnOnce(Ending, &mut ProgramState) -> R,
) -> Result<R, SgleamError> {
    stacker::grow(MAX_WASM_STACK + HOST_STACK, || {
        run_here(program, state, finish)
    })
}

fn run_here<R>(
    program: &[u8],
    state: ProgramState,
    finish: impl FnOnce(Ending, &mut ProgramState) -> R,
) -> Result<R, SgleamError> {
    let engine = Engine::new(&config()).map_err(cannot_run)?;
    let ticker = Ticker::start({
        let engine = engine.clone();
        let mut end_if_stuck = end_if_stuck(state.host.displaying());
        move || {
            engine.increment_epoch();
            end_if_stuck();
        }
    });
    let module = Module::new(&engine, program).map_err(cannot_run)?;
    let mut linker = Linker::new(&engine);
    add_functions(&mut linker, program).map_err(cannot_run)?;
    let instance = linker.instantiate_pre(&module).map_err(|err| {
        match err.downcast_ref::<UnknownImportError>() {
            Some(import) => unknown_import(import.module(), import.name()),
            None => cannot_run(err),
        }
    })?;
    let mut store = Store::new(&engine, state);
    // The callback runs at each tick, so an interrupt that came before the
    // store also stops the program.
    store.set_epoch_deadline(1);
    store.epoch_deadline_callback(|_| {
        Ok(if check_interrupt() {
            UpdateDeadline::Interrupt
        } else {
            UpdateDeadline::Continue(1)
        })
    });
    let result = instance
        .instantiate(&mut store)
        .and_then(|instance| instance.get_typed_func::<(), ()>(&mut store, "_start"))
        .and_then(|start| start.call(&mut store, ()));
    let ending = match result {
        Ok(()) => Ending::Returned,
        Err(err) => ending(err, program)?,
    };
    drop(ticker);
    Ok(finish(ending, store.data_mut()))
}

fn config() -> Config {
    let mut config = Config::new();
    config
        .wasm_gc(true)
        .wasm_function_references(true)
        .wasm_tail_call(true)
        .wasm_exceptions(true)
        .epoch_interruption(true)
        .max_wasm_stack(MAX_WASM_STACK)
        .wasm_backtrace_max_frames(NonZeroUsize::new(MAX_FRAMES))
        // `Engine::new` turns down a wasm stack larger than this one, which
        // only a call with `async` takes.
        .async_stack_size(MAX_WASM_STACK + HOST_STACK)
        // A program that allocates, such as a sort of a list, runs several
        // times faster than with deferred reference counting, whose free list
        // and roots take most of its time.
        .collector(Collector::Copying)
        // wasmtime grows a copying heap only when the live data fill half of
        // it, so a program whose data grow collects over and over in a small
        // heap. The pages are taken from the system only when touched.
        .gc_heap_initial_size(32 << 20);
    config
}

/// The error for a program that can not run, with the reason.
fn cannot_run(err: wasmtime::Error) -> SgleamError {
    SgleamError::Other(err.into())
}

/// How the program that `err` stopped ended.
fn ending(err: wasmtime::Error, program: &[u8]) -> Result<Ending, SgleamError> {
    Ok(if let Some(Exit(code)) = err.downcast_ref::<Exit>() {
        Ending::Exit(*code)
    } else if let Some(trap) = err.downcast_ref::<Trap>() {
        match trap {
            Trap::Interrupt => Ending::Interrupted,
            Trap::StackOverflow => {
                let lines = Lines::of(program)
                    .map_err(|lines_err| SgleamError::Other(invalid_lines(&lines_err).into()))?;
                Ending::Failed(Failure::StackOverflow(overflow(&err, lines.as_ref())))
            }
            Trap::AllocationTooLarge => Ending::Failed(Failure::OutOfMemory),
            trap => Ending::Failed(Failure::Trap(trap.to_string())),
        }
    } else if err.is::<GcHeapOutOfMemory<()>>() {
        Ending::Failed(Failure::OutOfMemory)
    } else if err.is::<ThrownException>() {
        Ending::Failed(Failure::UncaughtException)
    } else {
        return Err(cannot_run(err));
    })
}

/// The stack overflow of `err`, with no calls without the `lines` of the calls
/// of the program.
fn overflow(err: &wasmtime::Error, lines: Option<&Lines>) -> StackOverflow {
    let (Some(backtrace), Some(lines)) = (err.downcast_ref::<WasmBacktrace>(), lines) else {
        return StackOverflow(Vec::new());
    };
    let calls = backtrace
        .frames()
        .iter()
        .filter_map(|call| {
            // The frame where the stack ran out has no offset, and a function
            // of the runtime has no lines.
            let index = call.func_index();
            let offset = u32::try_from(call.func_offset()?).ok()?;
            let function = lines.functions.get(&index)?;
            let line = lines.calls.get(&(index, offset))?;
            Some(Call::new(function, Some(*line)))
        })
        .collect();
    StackOverflow(calls)
}

/// Adds every function that `program` can import.
fn add_functions(linker: &mut Linker<ProgramState>, program: &[u8]) -> wasmtime::Result<()> {
    macro_rules! add {
        ($($module:ident $name:ident($($param:ident: $type:ty),*);)*) => {
            $(linker.func_wrap(
                $module,
                stringify!($name),
                |caller: Caller<'_, ProgramState>, $($param: $type),*| {
                    call_with_memory(caller, |memory, state| {
                        imports::$name(memory, state, $($param),*).status(state)
                    })
                },
            )?;)*
        };
    }
    memory_functions!(add);
    linker.func_wrap(WASI, "proc_exit", |code: i32| -> wasmtime::Result<()> {
        Err(wasmtime::Error::new(Exit(code)))
    })?;
    let (module, name) = WASM_TRY;
    let program = program.to_vec();
    let lines = LazyLock::new(move || Lines::of(&program));
    linker.func_wrap(
        module,
        name,
        move |caller: Caller<'_, ProgramState>, f: Option<Func>, x: Option<Rooted<AnyRef>>| {
            wasm_try(caller, f, x, &lines)
        },
    )?;
    Ok(())
}

/// Calls `f` with `x`, and returns 0, or 1 when a stack overflow ended the
/// call, whose calls `sgleam.stack_overflow` gives. Every other error goes on,
/// as an exit, an interrupt or an exception has to end the call of the program
/// too. A `gleam.lines` that can not be read ends the program.
fn wasm_try(
    mut caller: Caller<'_, ProgramState>,
    f: Option<Func>,
    x: Option<Rooted<AnyRef>>,
    lines: &LazyLock<
        Result<Option<Lines>, LinesError>,
        impl FnOnce() -> Result<Option<Lines>, LinesError>,
    >,
) -> wasmtime::Result<i32> {
    let f = f.ok_or_else(|| wasmtime::Error::new(Trap::NullReference))?;
    match f.call(&mut caller, &[Val::AnyRef(x)], &mut []) {
        Ok(()) => Ok(0),
        Err(err) if err.downcast_ref::<Trap>() == Some(&Trap::StackOverflow) => {
            let lines = lines
                .as_ref()
                .map_err(|lines_err| wasmtime::Error::msg(invalid_lines(lines_err)))?;
            let overflow = overflow(&err, lines.as_ref());
            caller.data_mut().caught(&overflow);
            Ok(1)
        }
        Err(err) => Err(err),
    }
}

/// Calls a function of `imports.rs` with the memory and the state of the
/// program.
fn call_with_memory(
    mut caller: Caller<'_, ProgramState>,
    f: impl FnOnce(&mut [u8], &mut ProgramState) -> i32,
) -> i32 {
    let Some(memory) = caller.get_export("memory").and_then(Extern::into_memory) else {
        return errno(Err(Errno::Fault));
    };
    let (memory, state) = memory.data_and_store_mut(&mut caller);
    f(memory, state)
}
