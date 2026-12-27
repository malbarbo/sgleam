//! Runs a program on the fast interpreter of WAMR, which has nothing to
//! compile before the program starts. `engine/wamr/CMakeLists.txt` says how
//! WAMR is built, and `wasm_export.h` and `gc_export.h` of WAMR describe the
//! functions called here.

mod call_sites;

use std::cell::{LazyCell, RefCell};
use std::ffi::{CString, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

use gleam_core::webassembly::LinesError;
use wasmparser::{
    CompositeInnerType, ExternalKind, Parser, Payload, RefType, SubType, TypeRef, ValType,
};

use super::Ending;
use super::imports::{
    self, Errno, ProgramState, SGLEAM, Status, WASI, WASM_TRY, errno, memory_functions,
    unknown_import,
};
use super::stack_overflow::{MAX_FRAMES, StackOverflow, invalid_lines};
use super::ticker::Ticker;
use crate::error::SgleamError;
use crate::host::check_interrupt;
use call_sites::CallSites;

/// The stack of a program, which fits more than 400_000 calls of a small
/// function. Only the part that the calls touch takes memory.
const WASM_STACK: u32 = 64 * 1024 * 1024;

#[repr(C)]
struct Module {
    _opaque: [u8; 0],
}

#[repr(C)]
struct Instance {
    _opaque: [u8; 0],
}

#[repr(C)]
struct ExecEnv {
    _opaque: [u8; 0],
}

#[repr(C)]
struct Function {
    _opaque: [u8; 0],
}

#[repr(C)]
struct Memory {
    _opaque: [u8; 0],
}

/// `NativeSymbol` of `lib_export.h`.
#[repr(C)]
struct NativeSymbol {
    symbol: *const c_char,
    func_ptr: *mut c_void,
    signature: *const c_char,
    attachment: *mut c_void,
}

/// `wasm_frame_t` of `wasm_export.h`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Frame {
    instance: *mut c_void,
    module_offset: u32,
    func_index: u32,
    func_offset: u32,
    func_name: *const c_char,
    sp: *mut u32,
    frame_ref: *mut u8,
    lp: *mut u32,
}

/// `WASM_LOG_LEVEL_FATAL`.
const LOG_LEVEL_FATAL: u32 = 0;

/// The size of the buffer that `wasm_runtime_copy_exception` fills.
const EXCEPTION_SIZE: usize = 128;

unsafe extern "C" {
    fn wasm_runtime_init() -> bool;
    fn wasm_runtime_set_log_level(level: u32);
    fn wasm_runtime_register_natives(
        module_name: *const c_char,
        symbols: *mut NativeSymbol,
        count: u32,
    ) -> bool;
    fn wasm_runtime_load(
        bytes: *mut u8,
        size: u32,
        error: *mut c_char,
        error_size: u32,
    ) -> *mut Module;
    fn wasm_runtime_unload(module: *mut Module);
    fn wasm_runtime_instantiate(
        module: *mut Module,
        stack_size: u32,
        heap_size: u32,
        error: *mut c_char,
        error_size: u32,
    ) -> *mut Instance;
    fn wasm_runtime_deinstantiate(instance: *mut Instance);
    fn wasm_runtime_create_exec_env(instance: *mut Instance, stack_size: u32) -> *mut ExecEnv;
    fn wasm_runtime_destroy_exec_env(exec_env: *mut ExecEnv);
    fn wasm_runtime_get_module_inst(exec_env: *mut ExecEnv) -> *mut Instance;
    fn wasm_runtime_lookup_function(instance: *mut Instance, name: *const c_char) -> *mut Function;
    fn wasm_runtime_lookup_memory(instance: *mut Instance, name: *const c_char) -> *mut Memory;
    fn wasm_memory_get_base_address(memory: *mut Memory) -> *mut u8;
    fn wasm_memory_get_cur_page_count(memory: *mut Memory) -> u64;
    fn wasm_memory_get_bytes_per_page(memory: *mut Memory) -> u64;
    fn wasm_runtime_call_wasm(
        exec_env: *mut ExecEnv,
        function: *mut Function,
        argc: u32,
        argv: *mut u32,
    ) -> bool;
    fn wasm_runtime_call_func_ref(
        exec_env: *mut ExecEnv,
        function: *mut c_void,
        argc: u32,
        argv: *mut u32,
    ) -> bool;
    fn wasm_runtime_set_exception(instance: *mut Instance, exception: *const c_char);
    fn wasm_runtime_clear_exception(instance: *mut Instance);
    /// Not in `wasm_export.h`, whose `wasm_runtime_get_exception` gives the
    /// buffer that `wasm_runtime_terminate` writes to from another thread.
    fn wasm_runtime_copy_exception(instance: *mut Instance, exception: *mut c_char) -> bool;
    fn wasm_runtime_terminate(instance: *mut Instance);
    fn wasm_copy_callstack(
        exec_env: *mut ExecEnv,
        frames: *mut Frame,
        length: u32,
        skip: u32,
        error: *mut c_char,
        error_size: u32,
    ) -> u32;
}

/// What the functions that the program calls know of it.
struct State {
    program: ProgramState,
    /// The code that the program gave to `proc_exit`.
    exit: Option<i32>,
    /// The functions on the stack when a call last failed, the last one
    /// called first.
    stack: Vec<u32>,
    /// The calls in the code of the program, read at the first stack overflow.
    call_sites: LazyCell<CallSitesResult, Box<dyn FnOnce() -> CallSitesResult>>,
    /// Why a function of ours ended the program, when the fault was not the
    /// program's, such as a `gleam.lines` that the compiler wrote wrong.
    failure: Option<String>,
}

type CallSitesResult = Result<Option<CallSites>, LinesError>;

impl State {
    /// The stack overflow that made a call last fail.
    fn overflow(&self) -> Result<StackOverflow, &LinesError> {
        Ok(StackOverflow(match &*self.call_sites {
            Ok(Some(call_sites)) => call_sites.calls(&self.stack),
            Ok(None) => Vec::new(),
            Err(err) => return Err(err),
        }))
    }
}

thread_local! {
    /// The state of the program that runs on this thread. The start section
    /// runs before there is an `ExecEnv` of ours to keep it.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Calls `f` with the state of the program. Only a function that the program
/// calls calls this one, so there is a state.
fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(|state| f(state.as_mut().expect("a program that runs")))
}

/// Runs `program`, and returns how it ended, with `state` back.
pub(super) fn run(
    program: &[u8],
    state: ProgramState,
) -> Result<(Ending, ProgramState), SgleamError> {
    init()?;
    check_program(program)?;
    let bytes = program.to_vec();
    let displaying = state.host.displaying();
    STATE.set(Some(State {
        program: state,
        exit: None,
        stack: Vec::new(),
        call_sites: LazyCell::new(Box::new(move || CallSites::of(&bytes))),
        failure: None,
    }));
    let result = call_start(program, displaying);
    let state = STATE.take().expect("the state of this call");
    if let Some(failure) = state.failure {
        return Err(cannot_run(&failure));
    }
    // An exception of the program can take the place of the one of an exit or
    // of an interrupt, and a call that an interrupt ended can return as if it
    // had not failed. So the result counts only without the two.
    let ending = if let Some(code) = state.exit {
        Ending::Exit(code)
    } else if check_interrupt() {
        Ending::Interrupted
    } else {
        match result? {
            None => Ending::Exit(0),
            Some(exception) => ending(&exception, || state.overflow())
                .map_err(|err| cannot_run(&invalid_lines(err)))?,
        }
    };
    Ok((ending, state.program))
}

/// A function that a program can import.
struct Import {
    module: &'static str,
    name: &'static str,
    function: *mut c_void,
    params: &'static [ValType],
    results: &'static [ValType],
}

impl Import {
    /// The signature as `wasm_runtime_register_natives` takes it, such as
    /// "(iI)i".
    fn signature(&self) -> String {
        let letters = |types: &[ValType]| -> String {
            types
                .iter()
                .map(|ty| match ty {
                    ValType::I32 => 'i',
                    ValType::I64 => 'I',
                    ValType::F32 => 'f',
                    ValType::F64 => 'F',
                    ValType::V128 => 'V',
                    ValType::Ref(_) => 'r',
                })
                .collect()
        };
        format!("({}){}", letters(self.params), letters(self.results))
    }
}

/// The type of a program that a type of Rust stands for.
trait WasmType {
    const TYPE: ValType;
}

impl WasmType for i32 {
    const TYPE: ValType = ValType::I32;
}

impl WasmType for i64 {
    const TYPE: ValType = ValType::I64;
}

impl WasmType for f64 {
    const TYPE: ValType = ValType::F64;
}

/// The functions that answer the imports of a program.
fn provided_imports() -> Vec<Import> {
    macro_rules! imports {
        ($($module:ident $name:ident($($param:ident: $type:ty),*);)*) => {
            vec![$({
                extern "C" fn $name(exec_env: *mut ExecEnv, $($param: $type),*) -> i32 {
                    call_with_memory(exec_env, |memory, state| {
                        imports::$name(memory, state, $($param),*).status(state)
                    })
                }
                Import {
                    module: $module,
                    name: stringify!($name),
                    function: $name as *mut c_void,
                    params: &[$(<$type>::TYPE),*],
                    results: &[ValType::I32],
                }
            }),*]
        };
    }
    let mut imports = memory_functions!(imports);
    imports.extend([
        Import {
            module: WASI,
            name: "proc_exit",
            function: proc_exit as *mut c_void,
            params: &[ValType::I32],
            results: &[],
        },
        Import {
            module: WASM_TRY.0,
            name: WASM_TRY.1,
            function: wasm_try as *mut c_void,
            params: &[ValType::FUNCREF, ValType::Ref(RefType::ANYREF)],
            results: &[ValType::I32],
        },
    ]);
    imports
}

/// Starts WAMR, once for the process.
fn init() -> Result<(), SgleamError> {
    static INIT: OnceLock<bool> = OnceLock::new();
    let started = *INIT.get_or_init(|| {
        // SAFETY: no other function of WAMR runs before this one ends.
        if !unsafe { wasm_runtime_init() } {
            return false;
        }
        // SAFETY: WAMR has started. Its log goes to stdout, with the output
        // of the program.
        unsafe { wasm_runtime_set_log_level(LOG_LEVEL_FATAL) };
        provided_imports().into_iter().all(register)
    });
    if started {
        Ok(())
    } else {
        Err(cannot_run("WAMR did not start"))
    }
}

/// Makes WAMR, which has started, answer `import`. WAMR keeps the symbol and
/// the texts, so they are leaked.
fn register(import: Import) -> bool {
    let leak = |text: String| CString::new(text).expect("a text with no 0").into_raw();
    let symbol = Box::leak(Box::new(NativeSymbol {
        symbol: leak(import.name.into()),
        func_ptr: import.function,
        signature: leak(import.signature()),
        attachment: null_mut(),
    }));
    // SAFETY: there is one symbol, whose signature is the one of its function,
    // and it lives as long as the process.
    unsafe { wasm_runtime_register_natives(leak(import.module.into()), symbol, 1) }
}

/// The error for a program that can not run, with the reason.
fn cannot_run(message: &str) -> SgleamError {
    SgleamError::Other(message.into())
}

/// WAMR runs a program with an import that no one answers, or that has
/// another type, until it calls the import. It also takes any two references
/// for the ones of `wasm_try`. It calls `_start` with no arguments and no
/// room for results, whatever its type.
fn check_program(program: &[u8]) -> Result<(), SgleamError> {
    let invalid = |err: wasmparser::BinaryReaderError| cannot_run(&err.to_string());
    let provided = provided_imports();
    let mut types = Vec::new();
    // The type index of each function, in the order of the function indices:
    // the imported ones, then the defined ones.
    let mut func_types = Vec::new();
    let mut start = None;
    for payload in Parser::new(0).parse_all(program) {
        match payload.map_err(invalid)? {
            Payload::TypeSection(groups) => {
                for group in groups {
                    types.extend(group.map_err(invalid)?.into_types());
                }
            }
            Payload::ImportSection(imports) => {
                for import in imports.into_imports() {
                    let import = import.map_err(invalid)?;
                    let provided = provided
                        .iter()
                        .find(|provided| {
                            (provided.module, provided.name) == (import.module, import.name)
                        })
                        .ok_or_else(|| unknown_import(import.module, import.name))?;
                    let ty: Option<&SubType> = match import.ty {
                        TypeRef::Func(index) => {
                            func_types.push(index);
                            types.get(index as usize)
                        }
                        _ => None,
                    };
                    let same_type = ty.is_some_and(|ty| {
                        matches!(&ty.composite_type.inner, CompositeInnerType::Func(ty)
                            if ty.params() == provided.params
                                && ty.results() == provided.results)
                    });
                    if !same_type {
                        return Err(cannot_run(&format!(
                            "the import `{}` of `{}` has another type",
                            import.name, import.module
                        )));
                    }
                }
            }
            Payload::FunctionSection(functions) => {
                for ty in functions {
                    func_types.push(ty.map_err(invalid)?);
                }
            }
            Payload::ExportSection(exports) => {
                for export in exports {
                    let export = export.map_err(invalid)?;
                    if export.name == "_start" && export.kind == ExternalKind::Func {
                        start = Some(export.index);
                    }
                }
            }
            _ => {}
        }
    }
    // A missing `_start` is left to the lookup of the instance.
    if let Some(start) = start {
        let ty = func_types
            .get(start as usize)
            .and_then(|&ty| types.get(ty as usize));
        let no_params_no_results = ty.is_some_and(|ty| {
            matches!(&ty.composite_type.inner, CompositeInnerType::Func(ty)
                if ty.params().is_empty() && ty.results().is_empty())
        });
        if !no_params_no_results {
            return Err(cannot_run("the export `_start` has another type"));
        }
    }
    Ok(())
}

/// A module that WAMR loaded, with the bytes, which WAMR writes to and reads
/// until it unloads the module.
struct LoadedModule {
    module: *mut Module,
    _bytes: Vec<u8>,
}

impl Drop for LoadedModule {
    fn drop(&mut self) {
        // SAFETY: the module is loaded, and its instance is gone.
        unsafe { wasm_runtime_unload(self.module) };
    }
}

struct ModuleInstance(*mut Instance);

impl Drop for ModuleInstance {
    fn drop(&mut self) {
        // SAFETY: the instance is alive, and its `ExecEnv` is gone.
        unsafe { wasm_runtime_deinstantiate(self.0) };
    }
}

struct InstanceEnv(*mut ExecEnv);

impl Drop for InstanceEnv {
    fn drop(&mut self) {
        // SAFETY: the `ExecEnv` is alive, and no call runs on it.
        unsafe { wasm_runtime_destroy_exec_env(self.0) };
    }
}

/// Calls `_start` of `program`, and returns the text of the exception that
/// ended it, or `None` when it returned.
fn call_start(program: &[u8], displaying: Arc<AtomicBool>) -> Result<Option<String>, SgleamError> {
    // The instance that an interrupt ends. There is none while the start
    // section runs, and then only the ticker ends the process.
    let running: Arc<AtomicPtr<Instance>> = Arc::new(AtomicPtr::new(null_mut()));
    let ticker = Ticker::start(displaying, {
        let running = running.clone();
        move || {
            let instance = running.load(Ordering::Acquire);
            // At each tick, as the program can clear an exception at the
            // moment that this one comes.
            if !instance.is_null() && check_interrupt() {
                // SAFETY: the instance lives until this thread ends.
                unsafe { wasm_runtime_terminate(instance) };
            }
        }
    });

    let mut bytes = program.to_vec();
    let size = u32::try_from(bytes.len()).map_err(|_| cannot_run("the program is too large"))?;
    let mut error = [0; EXCEPTION_SIZE];
    // SAFETY: `bytes` and `error` have the sizes given, and `bytes` lives in
    // `LoadedModule` until the module is unloaded.
    let module = unsafe {
        wasm_runtime_load(
            bytes.as_mut_ptr(),
            size,
            error.as_mut_ptr(),
            error.len() as u32,
        )
    };
    if module.is_null() {
        return Err(cannot_run(&text(&error)));
    }
    let module = LoadedModule {
        module,
        _bytes: bytes,
    };
    // SAFETY: the module is loaded, and `error` has the size given.
    let instance = unsafe {
        wasm_runtime_instantiate(
            module.module,
            WASM_STACK,
            0,
            error.as_mut_ptr(),
            error.len() as u32,
        )
    };
    if instance.is_null() {
        // The start section failed, or there was no start.
        let error = text(&error);
        return match error.split_once(EXCEPTION) {
            Some((_, exception)) => Ok(Some(exception.into())),
            None => Err(cannot_run(&error)),
        };
    }
    let instance = ModuleInstance(instance);
    // SAFETY: the instance is alive, and the name ends in a 0.
    let start = unsafe { wasm_runtime_lookup_function(instance.0, c"_start".as_ptr()) };
    if start.is_null() {
        return Err(cannot_run("the program has no _start"));
    }
    // SAFETY: the instance is alive.
    let env = InstanceEnv(unsafe { wasm_runtime_create_exec_env(instance.0, WASM_STACK) });
    if env.0.is_null() {
        return Err(cannot_run("no memory for the stack of the program"));
    }
    running.store(instance.0, Ordering::Release);
    // SAFETY: `start` is a function of the instance of `env`, and
    // `check_program` checked that it takes and returns nothing.
    let returned = unsafe { wasm_runtime_call_wasm(env.0, start, 0, null_mut()) };
    // Before the instance goes.
    drop(ticker);
    Ok(if returned {
        None
    } else {
        exception(instance.0)
    })
}

/// What WAMR writes before the text of an exception.
const EXCEPTION: &str = "Exception: ";

/// The text of the exception of `instance`, if it has one.
fn exception(instance: *mut Instance) -> Option<String> {
    let mut buffer = [0; EXCEPTION_SIZE];
    // SAFETY: the instance is alive, and the buffer has the size that WAMR
    // fills.
    unsafe { wasm_runtime_copy_exception(instance, buffer.as_mut_ptr()) }.then(|| {
        let text = text(&buffer);
        text.strip_prefix(EXCEPTION).unwrap_or(&text).into()
    })
}

/// The text of `buffer` before its first 0.
fn text(buffer: &[c_char]) -> String {
    let bytes: Vec<u8> = buffer
        .iter()
        .take_while(|&&byte| byte != 0)
        .map(|&byte| byte as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn is_stack_overflow(exception: &str) -> bool {
    // "wasm operand stack overflow" or "native stack overflow".
    exception.ends_with("stack overflow")
}

/// How the program that `exception` stopped ended, with `overflow` if it is a
/// stack overflow. WAMR has only the text of an exception.
fn ending<E>(
    exception: &str,
    overflow: impl FnOnce() -> Result<StackOverflow, E>,
) -> Result<Ending, E> {
    if is_stack_overflow(exception) {
        return overflow().map(Ending::StackOverflow);
    }
    // Such as "create struct object failed".
    if exception.starts_with("create ") && exception.ends_with(" failed") {
        return Ok(Ending::OutOfMemory);
    }
    Ok(match exception {
        "out of memory" | "allocate memory failed" => Ending::OutOfMemory,
        "uncaught wasm exception" => Ending::UncaughtException,
        trap => Ending::Trap(trap.into()),
    })
}

/// `wasm_interp_fast.c` calls this function when a call ends with an
/// exception, with the frames still there. `false` says that there is no
/// stack for WAMR to print.
#[unsafe(no_mangle)]
extern "C" fn sgleam_wamr_record_calls(exec_env: *mut ExecEnv) -> bool {
    let mut frames = vec![
        Frame {
            instance: null_mut(),
            module_offset: 0,
            func_index: 0,
            func_offset: 0,
            func_name: null(),
            sp: null_mut(),
            frame_ref: null_mut(),
            lp: null_mut(),
        };
        MAX_FRAMES
    ];
    let mut error = [0; EXCEPTION_SIZE];
    // SAFETY: WAMR gives the `ExecEnv` of the call that failed, and the
    // buffers have the sizes given.
    let count = unsafe {
        wasm_copy_callstack(
            exec_env,
            frames.as_mut_ptr(),
            MAX_FRAMES as u32,
            0,
            error.as_mut_ptr(),
            error.len() as u32,
        )
    };
    with_state(|state| {
        state.stack.clear();
        let frames = frames.iter().take(count as usize);
        state.stack.extend(frames.map(|frame| frame.func_index));
    });
    false
}

/// `thread_manager.c` calls this function when it sets an exception, also on
/// the thread of an interrupt, which can't read the frames.
#[unsafe(no_mangle)]
extern "C" fn sgleam_wamr_record_nothing(_exec_env: *mut ExecEnv) -> bool {
    false
}

/// Calls a function of `imports.rs` with the memory and the state of the
/// program.
fn call_with_memory(
    exec_env: *mut ExecEnv,
    f: impl FnOnce(&mut [u8], &mut ProgramState) -> i32,
) -> i32 {
    // SAFETY: WAMR gives the `ExecEnv` of the call, whose instance is alive.
    // The memory does not move or grow before the function returns, as only
    // the program grows it, and nothing else refers to it.
    let memory = unsafe {
        let instance = wasm_runtime_get_module_inst(exec_env);
        let memory = wasm_runtime_lookup_memory(instance, c"memory".as_ptr());
        if memory.is_null() {
            return errno(Err(Errno::Fault));
        }
        let size = wasm_memory_get_cur_page_count(memory) * wasm_memory_get_bytes_per_page(memory);
        let base = wasm_memory_get_base_address(memory);
        if base.is_null() {
            return errno(Err(Errno::Fault));
        }
        std::slice::from_raw_parts_mut(base, size as usize)
    };
    with_state(|state| f(memory, &mut state.program))
}

/// Keeps the code and ends the program with an exception, which no `catch`
/// of the program sees.
extern "C" fn proc_exit(exec_env: *mut ExecEnv, code: i32) {
    with_state(|state| state.exit = Some(code));
    // SAFETY: WAMR gives the `ExecEnv` of the call, whose instance is alive.
    unsafe { wasm_runtime_set_exception(wasm_runtime_get_module_inst(exec_env), c"exit".as_ptr()) };
}

/// Calls `f` with `x`, and returns 0, or 1 when a stack overflow ended the
/// call, whose calls `sgleam.stack_overflow` gives. Every other exception
/// stays, as it has to end the call of the program too, and then WAMR does not
/// read the result. A `gleam.lines` that can not be read ends the program.
extern "C" fn wasm_try(exec_env: *mut ExecEnv, f: *mut c_void, x: *mut c_void) -> i32 {
    // SAFETY: WAMR gives the `ExecEnv` of the call, whose instance is alive,
    // and keeps `f` and `x` alive as parameters of a native function. `f` is
    // a function that takes one reference and returns nothing, as
    // `failure.isolate` declares it. A reference takes two cells.
    unsafe {
        let instance = wasm_runtime_get_module_inst(exec_env);
        if f.is_null() {
            wasm_runtime_set_exception(instance, c"null function reference".as_ptr());
            return 0;
        }
        let x = x as u64;
        let mut cells = [x as u32, (x >> 32) as u32];
        if wasm_runtime_call_func_ref(exec_env, f, cells.len() as u32, cells.as_mut_ptr()) {
            return 0;
        }
        if exception(instance).is_some_and(|exception| is_stack_overflow(&exception)) {
            wasm_runtime_clear_exception(instance);
            let caught = with_state(|state| match state.overflow() {
                Ok(overflow) => {
                    state.program.caught(&overflow);
                    true
                }
                Err(err) => {
                    state.failure = Some(invalid_lines(err));
                    false
                }
            });
            if caught {
                return 1;
            }
            // Ends the program, as `proc_exit` does: `run` reads the failure
            // from the state, as the text of an exception can change on its
            // way out.
            wasm_runtime_set_exception(instance, c"invalid gleam.lines section".as_ptr());
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::{Ending, StackOverflow, ending};

    #[test]
    fn a_failure_to_allocate_is_out_of_memory() {
        for exception in [
            "allocate memory failed",
            "create array object failed",
            "create exception object failed",
            "create externref object failed",
            "create rtt type failed",
            "create struct object failed",
            "out of memory",
        ] {
            let ending = ending(exception, || Ok::<_, ()>(StackOverflow(Vec::new())))
                .expect("not a stack overflow");
            assert!(
                matches!(ending, Ending::OutOfMemory),
                "{exception}: {ending:?}"
            );
        }
    }
}
