//! Runs a program on the fast interpreter of WAMR, which has nothing to
//! compile before the program starts. `engine/wamr/CMakeLists.txt` says how
//! WAMR is built, and `wasm_export.h` and `gc_export.h` of WAMR describe the
//! functions called here.

mod calls;

use std::cell::RefCell;
use std::ffi::{CString, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicPtr, Ordering};

use wasmparser::{CompositeInnerType, Parser, Payload, RefType, SubType, TypeRef, ValType};

use super::wasi::{self, EFAULT, WASI, WASI_FUNCTIONS, Wasi, errno};
use super::{MAX_FRAMES, Stop, Ticker, WASM_TRY, check_import, stopped};
use crate::error::SgleamError;
use crate::host::check_interrupt;
use calls::Calls;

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
    wasi: Wasi,
    /// The code that the program gave to `proc_exit`.
    exit: Option<i32>,
    /// The functions on the stack when a call last failed, the last one
    /// called first.
    stack: Vec<u32>,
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

/// Runs `program`, and returns the code that it exits with.
pub(super) fn run(program: &[u8], wasi: Wasi) -> Result<i32, SgleamError> {
    init()?;
    check_imports(program)?;
    STATE.set(Some(State {
        wasi,
        exit: None,
        stack: Vec::new(),
    }));
    let result = call_start(program);
    let mut state = STATE.take().expect("the state of this call");
    // An exception of the program can take the place of the one of an exit or
    // of an interrupt, and a call that an interrupt ended can return as if it
    // had not failed. So the result counts only without the two.
    let stop = if let Some(code) = state.exit {
        Stop::Exit(code)
    } else if check_interrupt() {
        Stop::Interrupted
    } else {
        match result? {
            None => return Ok(0),
            Some(exception) => stop(&exception, program, &state.stack),
        }
    };
    stopped(stop, &mut state.wasi)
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

/// The functions that answer the imports of a program.
fn imports() -> [Import; WASI_FUNCTIONS.len() + 1] {
    use ValType::{I32, I64};
    let import = |module, name, function, params, results| Import {
        module,
        name,
        function,
        params,
        results,
    };
    #[rustfmt::skip]
    let imports = [
        import(WASI, "args_sizes_get", args_sizes_get as *mut c_void, &[I32, I32], &[I32]),
        import(WASI, "args_get", args_get as *mut c_void, &[I32, I32], &[I32]),
        import(WASI, "random_get", random_get as *mut c_void, &[I32, I32], &[I32]),
        import(WASI, "clock_time_get", clock_time_get as *mut c_void, &[I32, I64, I32], &[I32]),
        import(WASI, "fd_read", fd_read as *mut c_void, &[I32, I32, I32, I32], &[I32]),
        import(WASI, "fd_write", fd_write as *mut c_void, &[I32, I32, I32, I32], &[I32]),
        import(WASI, "proc_exit", proc_exit as *mut c_void, &[I32], &[]),
        import(
            WASM_TRY.0, WASM_TRY.1, wasm_try as *mut c_void,
            &[ValType::FUNCREF, ValType::Ref(RefType::ANYREF)], &[I32],
        ),
    ];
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
        imports().into_iter().all(register)
    });
    if started {
        Ok(())
    } else {
        Err(failed("WAMR did not start"))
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

fn failed(message: &str) -> SgleamError {
    SgleamError::Other(message.into())
}

/// WAMR runs a program with an import that no one answers, or that has
/// another type, until it calls the import. It also takes any two references
/// for the ones of `wasm_try`.
fn check_imports(program: &[u8]) -> Result<(), SgleamError> {
    let invalid = |err: wasmparser::BinaryReaderError| failed(&err.to_string());
    let provided = imports();
    let mut types = Vec::new();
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
                    check_import(import.module, import.name)?;
                    let ty = match import.ty {
                        TypeRef::Func(index) => types.get(index as usize),
                        _ => None,
                    };
                    let same_type = provided
                        .iter()
                        .find(|provided| {
                            (provided.module, provided.name) == (import.module, import.name)
                        })
                        .zip(ty)
                        .is_some_and(|(provided, ty): (&Import, &SubType)| {
                            matches!(&ty.composite_type.inner, CompositeInnerType::Func(ty)
                                if ty.params() == provided.params
                                    && ty.results() == provided.results)
                        });
                    if !same_type {
                        return Err(failed(&format!(
                            "the import `{}` of `{}` has another type",
                            import.name, import.module
                        )));
                    }
                }
            }
            _ => {}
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
fn call_start(program: &[u8]) -> Result<Option<String>, SgleamError> {
    // The instance that an interrupt ends. There is none while the start
    // section runs, and then only the ticker ends the process.
    let running: Arc<AtomicPtr<Instance>> = Arc::new(AtomicPtr::new(null_mut()));
    let ticker = Ticker::start({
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
    let size = u32::try_from(bytes.len()).map_err(|_| failed("the program is too large"))?;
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
        return Err(failed(&text(&error)));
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
            None => Err(failed(&error)),
        };
    }
    let instance = ModuleInstance(instance);
    // SAFETY: the instance is alive, and the name ends in a 0.
    let start = unsafe { wasm_runtime_lookup_function(instance.0, c"_start".as_ptr()) };
    if start.is_null() {
        return Err(failed("the program has no _start"));
    }
    // SAFETY: the instance is alive.
    let env = InstanceEnv(unsafe { wasm_runtime_create_exec_env(instance.0, WASM_STACK) });
    if env.0.is_null() {
        return Err(failed("no memory for the stack of the program"));
    }
    running.store(instance.0, Ordering::Release);
    // SAFETY: `start` is a function of the instance of `env`, with no
    // parameters and no results, as the launcher declares it.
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

/// What `exception` says of `program`, which had the functions of `stack` on
/// the stack. WAMR has only the text of an exception.
fn stop(exception: &str, program: &[u8], stack: &[u32]) -> Stop {
    if is_stack_overflow(exception) {
        let calls = Calls::of(program);
        return Stop::StackOverflow(calls.map_or_else(Vec::new, |calls| calls.frames(stack)));
    }
    // Such as "create struct object failed".
    if exception.starts_with("create ") && exception.ends_with(" failed") {
        return Stop::OutOfMemory;
    }
    match exception {
        "out of memory" | "allocate memory failed" => Stop::OutOfMemory,
        "uncaught wasm exception" => Stop::Exception,
        trap => Stop::Trap(trap.into()),
    }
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

/// Calls a function of WASI with the memory and the state of the program.
fn call(exec_env: *mut ExecEnv, f: impl FnOnce(&mut [u8], &mut Wasi) -> Result<(), i32>) -> i32 {
    // SAFETY: WAMR gives the `ExecEnv` of the call, whose instance is alive.
    // The memory does not move or grow before the function of WASI returns,
    // as only the program grows it, and nothing else refers to it.
    let memory = unsafe {
        let instance = wasm_runtime_get_module_inst(exec_env);
        let memory = wasm_runtime_lookup_memory(instance, c"memory".as_ptr());
        if memory.is_null() {
            return EFAULT;
        }
        let size = wasm_memory_get_cur_page_count(memory) * wasm_memory_get_bytes_per_page(memory);
        let base = wasm_memory_get_base_address(memory);
        if base.is_null() {
            return EFAULT;
        }
        std::slice::from_raw_parts_mut(base, size as usize)
    };
    with_state(|state| errno(f(memory, &mut state.wasi)))
}

extern "C" fn args_sizes_get(exec_env: *mut ExecEnv, count: i32, size: i32) -> i32 {
    call(exec_env, |memory, wasi| {
        wasi::args_sizes_get(memory, wasi, count, size)
    })
}

extern "C" fn args_get(exec_env: *mut ExecEnv, pointers: i32, buffer: i32) -> i32 {
    call(exec_env, |memory, wasi| {
        wasi::args_get(memory, wasi, pointers, buffer)
    })
}

extern "C" fn random_get(exec_env: *mut ExecEnv, buffer: i32, size: i32) -> i32 {
    call(exec_env, |memory, _| wasi::random_get(memory, buffer, size))
}

extern "C" fn clock_time_get(
    exec_env: *mut ExecEnv,
    clock: i32,
    _precision: i64,
    time: i32,
) -> i32 {
    call(exec_env, |memory, wasi| {
        wasi::clock_time_get(memory, wasi, clock, time)
    })
}

extern "C" fn fd_read(exec_env: *mut ExecEnv, fd: i32, iovecs: i32, count: i32, size: i32) -> i32 {
    call(exec_env, |memory, wasi| {
        wasi::fd_read(memory, wasi, fd, iovecs, count, size)
    })
}

extern "C" fn fd_write(exec_env: *mut ExecEnv, fd: i32, iovecs: i32, count: i32, size: i32) -> i32 {
    call(exec_env, |memory, wasi| {
        wasi::fd_write(memory, wasi, fd, iovecs, count, size)
    })
}

/// Keeps the code and ends the program with an exception, which no `catch`
/// of the program sees.
extern "C" fn proc_exit(exec_env: *mut ExecEnv, code: i32) {
    with_state(|state| state.exit = Some(code));
    // SAFETY: WAMR gives the `ExecEnv` of the call, whose instance is alive.
    unsafe { wasm_runtime_set_exception(wasm_runtime_get_module_inst(exec_env), c"exit".as_ptr()) };
}

/// Calls `f` with `x`, and returns 0, or 1 when a stack overflow ended the
/// call. Every other exception stays, as it has to end the call of the
/// program too, and then WAMR does not read the result.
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
            return 1;
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::{Stop, stop};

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
            let stop = stop(exception, &[], &[]);
            assert!(matches!(stop, Stop::OutOfMemory), "{exception}: {stop:?}");
        }
    }
}
