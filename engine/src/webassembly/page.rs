//! Runs the programs on the WebAssembly of the browser, in the engine that is
//! itself a wasm module. The page gives WASI, `env.wasm_try` and
//! `env.check_interrupt` to a program, and the functions of the module `sgleam`
//! are exports of the engine, as a program can only import from a module.

mod offsets;

use std::borrow::Cow;
use std::cell::{RefCell, RefMut};
use std::rc::Rc;

use srepl::runtime::host::{self, Handle, Host};
use srepl::runtime::{Import, Why};

use super::finish;
use super::imports::{self, Errno, Memory, ProgramState, Status, sgleam_functions};
use super::session::{State, call_start};
use crate::error::SgleamError;
pub(super) use offsets::CallSites;

thread_local! {
    /// The state of the program that runs. The page calls the functions of the
    /// program with no session, and the engine that runs it is borrowed.
    static RUNNING: RefCell<Option<Rc<RefCell<State>>>> = const { RefCell::new(None) };
}

/// Calls `f` with the state of the program that runs.
fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    RUNNING.with_borrow(|state| {
        let state = state
            .as_ref()
            .expect("only a program calls these functions");
        f(&mut state.borrow_mut())
    })
}

/// The memory of the program that runs, which the page can only copy.
struct PageMemory<'a>(&'a host::Memory);

impl Memory for PageMemory<'_> {
    fn read(&self, address: i32, size: usize) -> Result<Cow<'_, [u8]>, Errno> {
        let size = u32::try_from(size).map_err(|_| Errno::Fault)?;
        let bytes = self.0.read(address as u32, size).ok_or(Errno::Fault)?;
        Ok(Cow::Owned(bytes))
    }

    fn write(&mut self, address: i32, bytes: &[u8]) -> Result<(), Errno> {
        self.0.write(address as u32, bytes).ok_or(Errno::Fault)
    }
}

/// Writes the exports of the engine, and the functions that they call.
macro_rules! exports {
    ($($module:ident $import:literal $name:ident as $export:ident($($param:ident: $type:ident),*);)*) => {
        srepl::cell_functions! {
            /// The functions that a program can import from `sgleam`.
            static FUNCTIONS;
            "sgleam" "stack_overflow" =>
                fn sgleam_stack_overflow(buffer: i32, capacity: i32, size: i32) -> i32
                = functions::stack_overflow;
            $("sgleam" $import => fn $export($($param: $type),*) -> i32 = functions::$name;)*
        }

        mod functions {
            use super::*;

            $(
                #[allow(
                    clippy::too_many_arguments,
                    reason = "the program passes each one, and only some functions have many"
                )]
                pub(super) fn $name(memory: &host::Memory, $($param: $type),*) -> i32 {
                    with_state(|state| {
                        let state = &mut state.program;
                        imports::$name(&mut PageMemory(memory), state, $($param),*).status(state)
                    })
                }
            )*

            /// The browser keeps the calls of the overflow that `env.wasm_try`
            /// caught, which was the last trap.
            pub(super) fn stack_overflow(
                memory: &host::Memory,
                buffer: i32,
                capacity: i32,
                size: i32,
            ) -> i32 {
                with_state(|state| {
                    // A failure ends the program when it returns.
                    let _ = state.caught(&host::frames());
                    let state = &mut state.program;
                    imports::stack_overflow(&mut PageMemory(memory), state, buffer, capacity, size)
                        .status(state)
                })
            }
        }
    };
}
sgleam_functions!(exports);

/// What runs the programs. The functions that they call find `state` in
/// `RUNNING`.
pub(super) struct Runtime {
    host: Host,
    state: Rc<RefCell<State>>,
}

impl Runtime {
    /// What the functions know of the programs. No program runs meanwhile.
    pub(super) fn state_mut(&mut self) -> RefMut<'_, State> {
        self.state.borrow_mut()
    }

    /// Runs code of a program with `run`.
    fn run<T>(&mut self, run: impl FnOnce(&mut Host) -> T) -> T {
        RUNNING.set(Some(self.state.clone()));
        let result = run(&mut self.host);
        RUNNING.set(None);
        result
    }
}

impl srepl::runtime::Runtime for Runtime {
    type Instance = Handle;
    type Export = Handle;

    fn start(&mut self) {
        self.host.start();
    }

    fn instantiate(&mut self, wasm: &[u8], imports: &[Import<'_, Handle>]) -> Result<Handle, Why> {
        self.run(|host| host.instantiate(wasm, imports))
    }

    fn export(&mut self, instance: &Handle, name: &str) -> Option<Handle> {
        self.host.export(instance, name)
    }

    fn call(&mut self, func: &Handle) -> Result<(), Why> {
        self.run(|host| host.call(func))
    }
}

/// A runtime whose programs have the functions of `imports.rs`, over `state`.
pub(super) fn runtime(state: State) -> Result<Runtime, SgleamError> {
    Ok(Runtime {
        host: Host::new(FUNCTIONS),
        state: Rc::new(RefCell::new(state)),
    })
}

/// A program asks the page if the user pressed Stop, so nothing watches it.
pub(super) struct Watch;

impl Watch {
    pub(super) fn stop(self) {}
}

pub(super) fn watch(_runtime: &Runtime) -> Watch {
    Watch
}

/// Runs `program` over `state`, and returns the code that it exits with.
pub(super) fn run(program: &[u8], state: ProgramState) -> Result<u8, SgleamError> {
    let mut state = State::new(state);
    state.programs.add(program)?;
    let mut runtime = runtime(state)?;
    let result = call_start(&mut runtime, program);
    let mut state = runtime.state_mut();
    let ending = state.ending(result)?;
    finish(ending, &mut state.program)
}
