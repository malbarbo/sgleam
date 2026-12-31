//! The exports of sgleam that a page calls, over the ones of srepl.

use engine::{
    coverage,
    error::{SgleamError, show_error},
    format,
    host::HostOptions,
    panic,
    repl::Repl,
    shell::{self, Shell},
    webassembly::{WebAssemblyEngine, new_page_repl},
};
#[cfg(feature = "wasm-backend")]
use engine::{gleam::WebAssemblyBuild, webassembly};
use srepl::page::{Config, Coverage, Fonts, Page, Version};
#[cfg(feature = "wasm-backend")]
use srepl::page::{init, text};
use std::io::{self, Write};

/// The file that holds the code of the page.
const USER_FILE: &str = "user.gleam";

srepl::page!(Session: version, repl_ready, repl_complete, repl_coverage, font_face);

/// What `repl_new` gives the page.
struct Session {
    shell: Shell<WebAssemblyEngine>,
    /// The answer of `repl_coverage`.
    coverage: Option<String>,
}

impl Page for Session {
    type Repl = Repl<WebAssemblyEngine>;

    fn init() {
        panic::add_handler();
    }

    fn open(code: &str, config: Config<'_>) -> Option<Session> {
        let session = match config.get("target") {
            None | Some("webassembly") => open(code, config),
            Some("javascript") => Err(SgleamError::Other(
                "sgleam no longer has the target `javascript`, and runs on WebAssembly".into(),
            )),
            Some(target) => Err(SgleamError::Other(
                format!("sgleam has no target `{target}`").into(),
            )),
        };
        session.inspect_err(show_error).ok()
    }

    fn shell(&mut self) -> &mut Shell<WebAssemblyEngine> {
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

fn open(source: &str, config: Config<'_>) -> Result<Session, SgleamError> {
    let coverage = config.get("coverage") == Some("true");
    let (repl, coverage) = new_page_repl(USER_FILE, source, HostOptions, coverage)?;
    Ok(Session {
        shell: shell::new_shell(repl),
        coverage: not_run(coverage),
    })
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

/// Compiles the `code_len` bytes at `code_ptr` as `user.gleam`, as the commands of
/// the CLI compile a file, and shows the warnings.
#[cfg(feature = "wasm-backend")]
unsafe fn compile_user(
    code_ptr: *mut u8,
    code_len: usize,
) -> Result<WebAssemblyBuild, SgleamError> {
    // SAFETY: the caller has the text.
    let source = unsafe { text(code_ptr, code_len) };
    Ok(WebAssemblyBuild::of_source(USER_FILE, &source, false)?)
}

/// The exit code of a command, after showing the error of `result`.
#[cfg(feature = "wasm-backend")]
fn exit_code(result: Result<u8, SgleamError>) -> u32 {
    match result {
        Ok(code) => code.into(),
        Err(err) => {
            show_error(&err);
            1
        }
    }
}

/// Runs the `main` or the `smain` of `code`, as `sgleam run` does, and returns
/// its exit code. Only the `wasm/sgleam.ts` wrapper calls it. The page never does.
#[cfg(feature = "wasm-backend")]
#[unsafe(no_mangle)]
unsafe extern "C" fn run(code_ptr: *mut u8, code_len: usize) -> u32 {
    init::<Session>();
    exit_code(
        unsafe { compile_user(code_ptr, code_len) }
            .and_then(|build| webassembly::run_main(&build, HostOptions, &[])),
    )
}

/// Runs the examples of `code`, as `sgleam test --no-coverage` does, and returns
/// its exit code. Only the `wasm/sgleam.ts` wrapper calls it. The page runs the
/// examples through `repl_new`.
#[cfg(feature = "wasm-backend")]
#[unsafe(no_mangle)]
unsafe extern "C" fn test(code_ptr: *mut u8, code_len: usize) -> u32 {
    init::<Session>();
    exit_code(
        unsafe { compile_user(code_ptr, code_len) }.and_then(|build| {
            webassembly::run_test(&build, &[USER_FILE.into()], HostOptions, false).1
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
unsafe extern "C" fn check(code_ptr: *mut u8, code_len: usize) -> u32 {
    init::<Session>();
    exit_code(unsafe { compile_user(code_ptr, code_len) }.map(|_| 0))
}
