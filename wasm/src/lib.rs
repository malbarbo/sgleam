//! The exports of sgleam that a page calls, over the ones of srepl.

use camino::Utf8Path;
use engine::{
    coverage,
    engine::{Engine, ReplRun},
    error::{SgleamError, show_error},
    format,
    gleam::{Project, get_module},
    host::HostOptions,
    panic,
    program::examples,
    quickjs::QuickJsEngine,
    repl::Repl,
    run::{run_modules_coverage, run_modules_tests},
    shell::{self, Shell},
    webassembly::{WebAssemblyEngine, new_page_repl},
};
use gleam_core::{
    build::{Module, Target},
    webassembly::Once,
};
use srepl::page::{Config, Coverage, Fonts, Page, Version};
#[cfg(feature = "wasm-backend")]
use srepl::page::{init, text};
use std::{
    io::{self, Write},
    time::Duration,
};

/// The module that holds the code of the page.
const USER: &str = "user";
const USER_FILE: &str = "user.gleam";

srepl::page!(Session: version, repl_ready, repl_complete, repl_coverage, font_face);

/// What `repl_new` gives the page.
struct Session {
    shell: Shell<PageEngine>,
    /// The answer of `repl_coverage`.
    coverage: Option<String>,
}

/// The engine that the page chooses with `target`: WebAssembly with
/// `webassembly`, and JavaScript without the key.
#[derive(Clone)]
enum PageEngine {
    JavaScript(QuickJsEngine),
    WebAssembly(WebAssemblyEngine),
}

impl Engine for PageEngine {
    fn target(&self) -> Target {
        match self {
            PageEngine::JavaScript(engine) => engine.target(),
            PageEngine::WebAssembly(engine) => engine.target(),
        }
    }

    fn add_modules(&self, modules: Vec<Module>) {
        match self {
            PageEngine::JavaScript(engine) => engine.add_modules(modules),
            PageEngine::WebAssembly(engine) => engine.add_modules(modules),
        }
    }

    fn run(&self, module: &str, run: ReplRun) -> Result<Duration, SgleamError> {
        match self {
            PageEngine::JavaScript(engine) => engine.run(module, run),
            PageEngine::WebAssembly(engine) => engine.run(module, run),
        }
    }

    fn has_value(&self, value: &Once) -> bool {
        match self {
            PageEngine::JavaScript(engine) => engine.has_value(value),
            PageEngine::WebAssembly(engine) => engine.has_value(value),
        }
    }
}

impl Page for Session {
    type Repl = Repl<PageEngine>;

    fn init() {
        panic::add_handler();
    }

    fn open(code: &str, config: Config<'_>) -> Option<Session> {
        configure(config);
        let session = match config.get("target") {
            None | Some("javascript") => open_javascript(code, config),
            Some("webassembly") => open_webassembly(code, config),
            Some(target) => Err(SgleamError::Other(
                format!("sgleam has no target `{target}`").into(),
            )),
        };
        session.inspect_err(show_error).ok()
    }

    fn shell(&mut self) -> &mut Shell<PageEngine> {
        &mut self.shell
    }

    fn format(code: &str) -> Option<String> {
        format::format_source(code)
            .map_err(SgleamError::Gleam)
            .inspect_err(show_error)
            .ok()
    }

    fn errors() -> impl Write {
        io::stdout()
    }
}

impl Version for Session {
    fn version() -> String {
        engine::version()
    }
}

impl Coverage for Session {
    fn coverage(&self) -> Option<String> {
        self.coverage.clone()
    }
}

impl Fonts for Session {
    /// The fonts that the frames of a world draw with, for the canvas of the
    /// page.
    fn face(i: u32) -> Option<&'static [u32; 6]> {
        sinteract::text::face_record(i)
    }
}

/// Applies `bigint=true`, which only the JavaScript target reads.
fn configure(config: Config<'_>) {
    gleam_core::javascript::set_bigint_enabled(config.get("bigint") == Some("true"));
}

/// Returns `true` if the page asks for the coverage of the examples, `false`
/// otherwise.
fn asks_coverage(config: Config<'_>) -> bool {
    config.get("coverage") == Some("true")
}

fn open_webassembly(source: &str, config: Config<'_>) -> Result<Session, SgleamError> {
    let (repl, coverage) = new_page_repl(
        USER_FILE,
        source,
        HostOptions,
        asks_coverage(config),
        PageEngine::WebAssembly,
    )?;
    Ok(Session {
        shell: shell::new_shell(repl),
        coverage: not_run(coverage),
    })
}

fn open_javascript(source: &str, config: Config<'_>) -> Result<Session, SgleamError> {
    let mut project = Project::default();
    if source.trim().is_empty() {
        return javascript_session(project, None, None);
    }
    project.write_source(USER_FILE, source);
    let modules = project.compile(true).map_err(SgleamError::Gleam)?;
    let module = get_module(&modules, USER);
    let coverage = match module {
        Some(module) if has_examples(module) => {
            if asks_coverage(config) {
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
    javascript_session(project, module, coverage)
}

fn javascript_session(
    project: Project,
    module: Option<&Module>,
    coverage: Option<String>,
) -> Result<Session, SgleamError> {
    let engine = QuickJsEngine::new(project.fs.clone(), HostOptions)?;
    let repl = Repl::new(project, module, PageEngine::JavaScript(engine));
    let mut shell = shell::new_shell(repl);
    shell.add(shell::debug());
    Ok(Session { shell, coverage })
}

/// Runs the examples of `module` with the coverage marks, and returns what
/// `not_run` gives.
fn run_examples_with_coverage(project: &mut Project, module: &Module) -> Option<String> {
    let (coverage, result) =
        run_modules_coverage(project, &[(Utf8Path::new(USER_FILE), module)], HostOptions);
    if let Err(err) = &result {
        show_error(err);
    }
    not_run(coverage)
}

/// The regions of `coverage` that did not run, as `repl_coverage` gives them,
/// or `None` if it measured nothing.
fn not_run(coverage: coverage::Coverage) -> Option<String> {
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
unsafe fn compile_user(
    code_ptr: *mut u8,
    code_len: usize,
    config_ptr: *mut u8,
    config_len: usize,
) -> Result<(Project, Vec<Module>), SgleamError> {
    // SAFETY: the caller has the two texts.
    let (source, config) = unsafe { (text(code_ptr, code_len), text(config_ptr, config_len)) };
    configure(Config::new(&config));

    let mut project = Project::default();
    project.write_source(USER_FILE, &source);
    let modules = project.compile(false).map_err(SgleamError::Gleam)?;
    Ok((project, modules))
}

/// The exit code of a command: 0 if `result` is `Ok`, 1 after showing the
/// error otherwise.
#[cfg(feature = "wasm-backend")]
fn exit_code(result: Result<(), SgleamError>) -> u32 {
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
unsafe extern "C" fn run(
    code_ptr: *mut u8,
    code_len: usize,
    config_ptr: *mut u8,
    config_len: usize,
) -> u32 {
    init::<Session>();
    exit_code(
        unsafe { compile_user(code_ptr, code_len, config_ptr, config_len) }.and_then(
            |(project, modules)| {
                let module = get_module(&modules, USER).expect("the module of the page");
                let program = engine::program::Program {
                    modules: &modules,
                    module,
                    path: USER_FILE.into(),
                };
                engine::run::run_module(&project, program, HostOptions, vec![])
            },
        ),
    )
}

/// Runs the examples of `code`, as `sgleam test --no-coverage` does. Returns
/// 0 if every example passed, 1 otherwise. Only the `wasm/sgleam.ts` wrapper
/// calls it. The page runs the examples through `repl_new`.
#[cfg(feature = "wasm-backend")]
#[unsafe(no_mangle)]
unsafe extern "C" fn test(
    code_ptr: *mut u8,
    code_len: usize,
    config_ptr: *mut u8,
    config_len: usize,
) -> u32 {
    init::<Session>();
    exit_code(
        unsafe { compile_user(code_ptr, code_len, config_ptr, config_len) }.and_then(
            |(project, modules)| {
                let module = get_module(&modules, USER).expect("the module of the page");
                run_modules_tests(&project, &[(Utf8Path::new(USER_FILE), module)], HostOptions)
            },
        ),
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
unsafe extern "C" fn check(
    code_ptr: *mut u8,
    code_len: usize,
    config_ptr: *mut u8,
    config_len: usize,
) -> u32 {
    init::<Session>();
    exit_code(unsafe { compile_user(code_ptr, code_len, config_ptr, config_len) }.map(|_| ()))
}
