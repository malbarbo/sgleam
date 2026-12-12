//! Runs a program on wasmtime, which compiles it first.

use std::num::NonZeroUsize;

use gleam_core::webassembly::Lines;
use wasmtime::{
    AnyRef, Caller, Config, Engine, Extern, Func, GcHeapOutOfMemory, Linker, Module, Rooted, Store,
    ThrownException, Trap, UpdateDeadline, Val, WasmBacktrace,
};

use super::wasi::{self, EFAULT, WASI, Wasi, errno};
use super::{Stop, Ticker, WASM_TRY, check_import, frame, stopped};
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

/// The error that `proc_exit` ends the program with.
#[derive(Debug)]
struct Exit(i32);

impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "exit with {}", self.0)
    }
}

impl std::error::Error for Exit {}

/// Runs `program`, and returns the code that it exits with.
pub(super) fn run(program: &[u8], wasi: Wasi) -> Result<i32, SgleamError> {
    stacker::grow(MAX_WASM_STACK + HOST_STACK, || run_here(program, wasi))
}

fn run_here(program: &[u8], wasi: Wasi) -> Result<i32, SgleamError> {
    let engine = Engine::new(&config()).map_err(other)?;
    let _ticker = Ticker::start({
        let engine = engine.clone();
        move || engine.increment_epoch()
    });
    let module = Module::new(&engine, program).map_err(other)?;
    for import in module.imports() {
        check_import(import.module(), import.name())?;
    }
    let mut linker = Linker::new(&engine);
    add_wasi(&mut linker).map_err(other)?;
    let mut store = Store::new(&engine, wasi);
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
    let result = linker
        .instantiate(&mut store, &module)
        .and_then(|instance| instance.get_typed_func::<(), ()>(&mut store, "_start"))
        .and_then(|start| start.call(&mut store, ()));
    match result {
        Ok(()) => Ok(0),
        Err(err) => stopped(stop(err, program)?, store.data_mut()),
    }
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
        // A cycle of n calls shows in 2n frames.
        .wasm_backtrace_max_frames(NonZeroUsize::new(100))
        // `Engine::new` turns down a wasm stack larger than this one, which
        // only a call with `async` takes.
        .async_stack_size(MAX_WASM_STACK + HOST_STACK);
    config
}

fn other(err: wasmtime::Error) -> SgleamError {
    SgleamError::Other(err.into())
}

/// What `err` says of the program that it stopped.
fn stop(err: wasmtime::Error, program: &[u8]) -> Result<Stop, SgleamError> {
    Ok(if let Some(Exit(code)) = err.downcast_ref::<Exit>() {
        Stop::Exit(*code)
    } else if let Some(trap) = err.downcast_ref::<Trap>() {
        match trap {
            Trap::Interrupt => Stop::Interrupted,
            Trap::StackOverflow => Stop::StackOverflow(frames(&err, program)),
            Trap::AllocationTooLarge => Stop::OutOfMemory,
            trap => Stop::Trap(trap.to_string()),
        }
    } else if err.is::<GcHeapOutOfMemory<()>>() {
        Stop::OutOfMemory
    } else if err.is::<ThrownException>() {
        Stop::Exception
    } else {
        return Err(other(err));
    })
}

/// The calls on the stack of `err`, or none when `program` does not have the
/// lines of its calls.
fn frames(err: &wasmtime::Error, program: &[u8]) -> Vec<String> {
    let (Some(backtrace), Some(lines)) = (err.downcast_ref::<WasmBacktrace>(), Lines::of(program))
    else {
        return Vec::new();
    };
    backtrace
        .frames()
        .iter()
        .filter_map(|call| {
            // The frame where the stack ran out has no offset, and a function
            // of the runtime has no lines.
            let index = call.func_index();
            let offset = u32::try_from(call.func_offset()?).ok()?;
            let function = lines.functions.get(&index)?;
            let line = lines.calls.get(&(index, offset))?;
            Some(frame(function, Some(*line)))
        })
        .collect()
}

fn add_wasi(linker: &mut Linker<Wasi>) -> wasmtime::Result<()> {
    linker.func_wrap(
        WASI,
        "args_sizes_get",
        |caller: Caller<'_, Wasi>, count: i32, size: i32| {
            call(caller, |memory, wasi| {
                wasi::args_sizes_get(memory, wasi, count, size)
            })
        },
    )?;
    linker.func_wrap(
        WASI,
        "args_get",
        |caller: Caller<'_, Wasi>, pointers: i32, buffer: i32| {
            call(caller, |memory, wasi| {
                wasi::args_get(memory, wasi, pointers, buffer)
            })
        },
    )?;
    linker.func_wrap(
        WASI,
        "random_get",
        |caller: Caller<'_, Wasi>, buffer: i32, size: i32| {
            call(caller, |memory, _| wasi::random_get(memory, buffer, size))
        },
    )?;
    linker.func_wrap(
        WASI,
        "clock_time_get",
        |caller: Caller<'_, Wasi>, clock: i32, _precision: i64, time: i32| {
            call(caller, |memory, wasi| {
                wasi::clock_time_get(memory, wasi, clock, time)
            })
        },
    )?;
    linker.func_wrap(
        WASI,
        "fd_read",
        |caller: Caller<'_, Wasi>, fd: i32, iovecs: i32, count: i32, size: i32| {
            call(caller, |memory, wasi| {
                wasi::fd_read(memory, wasi, fd, iovecs, count, size)
            })
        },
    )?;
    linker.func_wrap(
        WASI,
        "fd_write",
        |caller: Caller<'_, Wasi>, fd: i32, iovecs: i32, count: i32, size: i32| {
            call(caller, |memory, wasi| {
                wasi::fd_write(memory, wasi, fd, iovecs, count, size)
            })
        },
    )?;
    linker.func_wrap(WASI, "proc_exit", |code: i32| -> wasmtime::Result<()> {
        Err(wasmtime::Error::new(Exit(code)))
    })?;
    let (module, name) = WASM_TRY;
    linker.func_wrap(module, name, wasm_try)?;
    Ok(())
}

/// Calls `f` with `x`, and returns 0, or 1 when a stack overflow ended the
/// call. Every other error goes on, as an exit, an interrupt or an exception
/// has to end the call of the program too.
fn wasm_try(
    mut caller: Caller<'_, Wasi>,
    f: Option<Func>,
    x: Option<Rooted<AnyRef>>,
) -> wasmtime::Result<i32> {
    let f = f.ok_or_else(|| wasmtime::Error::new(Trap::NullReference))?;
    match f.call(&mut caller, &[Val::AnyRef(x)], &mut []) {
        Ok(()) => Ok(0),
        Err(err) if err.downcast_ref::<Trap>() == Some(&Trap::StackOverflow) => Ok(1),
        Err(err) => Err(err),
    }
}

/// The memory of the program, with the state of the store beside it.
fn memory<'a>(caller: &'a mut Caller<'_, Wasi>) -> Result<(&'a mut [u8], &'a mut Wasi), i32> {
    let memory = caller
        .get_export("memory")
        .and_then(Extern::into_memory)
        .ok_or(EFAULT)?;
    Ok(memory.data_and_store_mut(caller))
}

/// Calls a function of WASI with the memory and the state of the program.
fn call(
    mut caller: Caller<'_, Wasi>,
    f: impl FnOnce(&mut [u8], &mut Wasi) -> Result<(), i32>,
) -> i32 {
    errno(memory(&mut caller).and_then(|(memory, wasi)| f(memory, wasi)))
}
