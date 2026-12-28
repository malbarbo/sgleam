#![allow(clippy::missing_safety_doc)]

use camino::Utf8Path;
use engine::{
    coverage,
    error::{self, show_error},
    format,
    gleam::{Project, get_module},
    host::HostOptions,
    panic,
    program::examples,
    quickjs::QuickJsEngine,
    repl::Repl,
    run::{run_modules_coverage, run_modules_tests},
    shell::{self, Completion, Enter, Shell, Status},
};
use gleam_core::build::Module;
use std::{
    alloc,
    ffi::CString,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};

/// The module that holds the code of the page.
const USER: &str = "user";
const USER_FILE: &str = "user.gleam";

static INIT: AtomicBool = AtomicBool::new(false);

fn init() {
    if !INIT.swap(true, Ordering::Relaxed) {
        panic::add_handler();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn string_allocate(size: usize) -> *mut u8 {
    init();
    if size == 0 {
        return ptr::NonNull::dangling().as_ptr();
    }
    let layout = string_layout(size);
    let ptr = unsafe { alloc::alloc(layout) };
    if ptr.is_null() {
        alloc::handle_alloc_error(layout);
    }
    ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn string_deallocate(ptr: *mut u8, size: usize) {
    init();
    assert!(!ptr.is_null());
    if size == 0 {
        return;
    }
    assert_ne!(ptr, ptr::NonNull::dangling().as_ptr());
    unsafe { alloc::dealloc(ptr, string_layout(size)) };
}

fn string_layout(size: usize) -> std::alloc::Layout {
    alloc::Layout::from_size_align(size, 1).expect("more bytes than a layout holds")
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn cstr_deallocate(ptr: *mut std::ffi::c_char) {
    init();
    assert!(!ptr.is_null());
    unsafe {
        let _ = CString::from_raw(ptr);
    }
}

fn new_string(ptr: *mut u8, len: usize) -> String {
    assert!(!ptr.is_null());
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf8_lossy(slice).into()
}

fn to_cstr(s: String) -> *mut std::ffi::c_char {
    match CString::new(s) {
        Ok(cstr) => cstr.into_raw(),
        Err(_) => {
            show_error(&error::SgleamError::Other(
                "the text holds a NUL byte, which the page cannot read".into(),
            ));
            std::ptr::null_mut()
        }
    }
}

/// Applies the config the page passed, where `bigint=true` turns the bigints
/// on. Returns `true` if the config has `coverage=true`, `false` otherwise.
fn configure(ptr: *mut u8, len: usize) -> bool {
    let config = new_string(ptr, len);
    let has = |key| config.split_whitespace().any(|entry| entry == key);
    gleam_core::javascript::set_bigint_enabled(has("bigint=true"));
    has("coverage=true")
}

/// What `repl_new` gives the page.
pub struct Session {
    shell: Shell<QuickJsEngine>,
    /// The answer of `repl_coverage`.
    coverage: Option<String>,
}

fn new_repl(
    project: Project,
    module: Option<&Module>,
) -> Result<Repl<QuickJsEngine>, error::SgleamError> {
    let engine = QuickJsEngine::new(project.fs.clone(), HostOptions)?;
    Ok(Repl::new(project, module, engine))
}

fn leak_session(
    repl: Result<Repl<QuickJsEngine>, error::SgleamError>,
    coverage: Option<String>,
) -> *mut Session {
    match repl {
        Ok(repl) => Box::leak(Box::new(Session {
            shell: shell::new_shell(repl),
            coverage,
        })),
        Err(err) => {
            show_error(&err);
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn repl_new(
    code_ptr: *mut u8,
    code_len: usize,
    config_ptr: *mut u8,
    config_len: usize,
) -> *mut Session {
    init();

    let source = new_string(code_ptr, code_len);
    let coverage = configure(config_ptr, config_len);

    if source.trim().is_empty() {
        return leak_session(new_repl(Project::default(), None), None);
    }

    let mut project = Project::default();
    project.write_source(USER_FILE, &source);
    let modules = match project.compile(true) {
        Err(err) => {
            show_error(&error::SgleamError::Gleam(err));
            return ptr::null_mut();
        }
        Ok(modules) => modules,
    };
    let module = get_module(&modules, USER);
    let not_run = match module {
        Some(module) if has_examples(module) => {
            if coverage {
                run_examples_with_coverage(&mut project, module)
            } else {
                if let Err(err) =
                    run_modules_tests(&project, &[(Utf8Path::new(USER_FILE), module)], HostOptions)
                {
                    show_error(&err);
                }
                None
            }
        }
        _ => None,
    };
    leak_session(new_repl(project, module), not_run)
}

/// Runs the examples of `module` with the coverage marks, and returns the
/// regions that did not run, as `repl_coverage` gives them. Returns `None`
/// if it measured nothing.
fn run_examples_with_coverage(project: &mut Project, module: &Module) -> Option<String> {
    let (coverage, result) =
        run_modules_coverage(project, &[(Utf8Path::new(USER_FILE), module)], HostOptions);
    if let Err(err) = &result {
        show_error(err);
    }
    let files = coverage.inspect_err(show_error).ok()?;
    if files.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (_, regions) in coverage::not_run(&files) {
        for region in regions {
            out.push_str(&format!(
                "{} {} {}\n",
                region.shown.start,
                region.shown.end,
                region.kind.name()
            ));
        }
    }
    Some(out)
}

/// Returns `true` if `module` has examples to run, `false` otherwise. Shows
/// the error of an example that cannot run.
fn has_examples(module: &Module) -> bool {
    match examples(module, Utf8Path::new(USER_FILE)) {
        Ok(examples) => !examples.is_empty(),
        Err(err) => {
            show_error(&err);
            false
        }
    }
}

/// Compiles `code` as `user.gleam`, as the commands of the CLI compile a
/// file, and gives the project with its modules.
#[cfg(feature = "wasm-backend")]
fn compile_user(
    code_ptr: *mut u8,
    code_len: usize,
    config_ptr: *mut u8,
    config_len: usize,
) -> Result<(Project, Vec<Module>), error::SgleamError> {
    let source = new_string(code_ptr, code_len);
    configure(config_ptr, config_len);

    let mut project = Project::default();
    project.write_source(USER_FILE, &source);
    let modules = project.compile(false).map_err(error::SgleamError::Gleam)?;
    Ok((project, modules))
}

/// The exit code of a command: 0 if `result` is `Ok`, 1 after showing the
/// error otherwise.
#[cfg(feature = "wasm-backend")]
fn exit_code(result: Result<(), error::SgleamError>) -> u32 {
    match result {
        Ok(()) => 0,
        Err(err) => {
            show_error(&err);
            1
        }
    }
}

/// Runs the `main` or the `smain` of `code`, as `sgleam run` does. Returns 0
/// if the program ran to the end, 1 otherwise. Only the `wasm/sgleam.ts`
/// wrapper calls it. The page never does.
#[cfg(feature = "wasm-backend")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn run(
    code_ptr: *mut u8,
    code_len: usize,
    config_ptr: *mut u8,
    config_len: usize,
) -> u32 {
    init();
    exit_code(
        compile_user(code_ptr, code_len, config_ptr, config_len).and_then(|(project, modules)| {
            let module = get_module(&modules, USER).expect("the module of the page");
            let program = engine::program::Program {
                modules: &modules,
                module,
                path: USER_FILE.into(),
            };
            engine::run::run_module(&project, program, HostOptions, vec![])
        }),
    )
}

/// Runs the examples of `code`, as `sgleam test --no-coverage` does. Returns
/// 0 if every example passed, 1 otherwise. Only the `wasm/sgleam.ts` wrapper
/// calls it. The page runs the examples through `repl_new`.
#[cfg(feature = "wasm-backend")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn test(
    code_ptr: *mut u8,
    code_len: usize,
    config_ptr: *mut u8,
    config_len: usize,
) -> u32 {
    init();
    exit_code(
        compile_user(code_ptr, code_len, config_ptr, config_len).and_then(|(project, modules)| {
            let module = get_module(&modules, USER).expect("the module of the page");
            run_modules_tests(&project, &[(Utf8Path::new(USER_FILE), module)], HostOptions)
        }),
    )
}

/// Compiles `code` and shows its warnings, as `sgleam check` does, without
/// running the examples. Returns 0 if it compiled, 1 otherwise. The file is
/// always `user.gleam`, so the refusal of a path that is not a module, the
/// rest of `sgleam check`, has nothing to refuse. Only the `wasm/sgleam.ts`
/// wrapper calls it. The page compiles through `repl_new`, which hides the
/// warnings the REPL treats as noise.
#[cfg(feature = "wasm-backend")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn check(
    code_ptr: *mut u8,
    code_len: usize,
    config_ptr: *mut u8,
    config_len: usize,
) -> u32 {
    init();
    exit_code(compile_user(code_ptr, code_len, config_ptr, config_len).map(|_| ()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn repl_run(repl: *mut Session, ptr: *mut u8, len: usize) -> u32 {
    init();
    assert!(!repl.is_null());
    let repl = unsafe { &mut *repl };
    match shell::run(&mut repl.shell, &new_string(ptr, len)) {
        Status::Ok => 0,
        Status::Error => 1,
        Status::Quit(_) => 2,
    }
}

/// `repl_ready` (see SimpleCode's ENGINE.md). `cursor` is a byte offset into
/// the text, as `repl_complete` takes one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn repl_ready(
    repl: *mut Session,
    ptr: *mut u8,
    len: usize,
    cursor: usize,
) -> i32 {
    init();
    assert!(!repl.is_null());
    let repl = unsafe { &mut *repl };
    match repl.shell.enter(&new_string(ptr, len), cursor) {
        Enter::Run => -1,
        Enter::Open(indent) => indent as i32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn repl_destroy(repl: *mut Session) {
    init();
    // `repl_new` answers with null when it has no session to give, and the host
    // hands that null back here, taking it for a session.
    if repl.is_null() {
        return;
    }
    unsafe {
        let _ = Box::from_raw(repl);
    };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn repl_complete(
    repl: *mut Session,
    text_ptr: *mut u8,
    text_len: usize,
    cursor_pos: usize,
) -> *mut std::ffi::c_char {
    init();
    assert!(!repl.is_null());
    let repl = unsafe { &mut *repl };
    let text = new_string(text_ptr, text_len);
    let (start, candidates) = match repl.shell.complete(&text, cursor_pos) {
        Completion::Candidates { start, names } => (start, names),
        Completion::Indent(spaces) => return to_cstr(format!("i {spaces}")),
        Completion::Nothing => return ptr::null_mut(),
    };

    // The offset, then one candidate per line, so that a candidate can carry
    // the space that follows it -- `import ` leaves the caret past it.
    let mut result = format!("c {start}");
    for c in &candidates {
        result.push('\n');
        result.push_str(c);
    }

    to_cstr(result)
}

/// `repl_coverage` (see SimpleCode's ENGINE.md). The code that the examples
/// of `repl_new` did not run, one `<start> <end> <kind>` per line, or null if
/// `repl_new` measured nothing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn repl_coverage(repl: *mut Session) -> *mut std::ffi::c_char {
    init();
    assert!(!repl.is_null());
    let repl = unsafe { &*repl };
    repl.coverage.clone().map_or(ptr::null_mut(), to_cstr)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn format(ptr: *mut u8, len: usize) -> *mut std::ffi::c_char {
    init();

    match format::format_source(&new_string(ptr, len)) {
        Ok(out) => to_cstr(out),
        Err(err) => {
            show_error(&error::SgleamError::Gleam(err));
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn version() -> *mut std::ffi::c_char {
    init();
    to_cstr(engine::version())
}

/// Face `i` of the fonts that the frames of a world draw with, for the canvas
/// of the page. It gives the pointer and the length of the bytes, the pointer
/// and the length of the family name, the weight, and 1 for italic. Past the
/// last face it gives null. See ENGINE.md in simplecode.
// The records hold 32-bit pointers, which only wasm32 has.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn font_face(i: u32) -> *const [u32; 6] {
    sinteract::text::face_record(i).map_or(ptr::null(), |face| face as *const [u32; 6])
}
