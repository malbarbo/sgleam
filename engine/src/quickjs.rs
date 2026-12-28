use camino::Utf8Path;
use gleam_core::build::{self, Target};
use gleam_core::io::{FileSystemReader, memory::InMemoryFileSystem};
use gleam_core::webassembly::Once;
use indoc::formatdoc;
use sourcemap::SourceMap;

use std::fmt::Write as _;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{
    CatchResultExt, CaughtError, Coerced, Context, Ctx, Error, Exception, Function, Module, Object,
    Promise, Result, Runtime, Value,
    context::EvalOptions,
    convert::List,
    function::IntoJsFunc,
    loader::{ImportAttributes, Loader, Resolver},
    module::Declared,
    qjs::{
        JS_GetRuntime, JS_IsUncatchableError, JS_SetMaxStackSize, JS_SetUncatchableError,
        JS_UpdateStackTop,
    },
};

use crate::{
    STACK_SIZE,
    engine::{Engine, MainFunction, ReplRun, SGLEAM_FFI},
    error::SgleamError,
    gleam::Project,
    host::{self, Host, HostOptions, check_interrupt, init, unix_time_ms},
    program::examples,
    scene::javascript,
    swriteln,
};

/// The engine answers this itself, instead of a number written down beside it.
/// A number kept by hand goes on standing long after the build it named is
/// gone.
pub fn version() -> &'static str {
    // SAFETY: quickjs hands back a pointer to a string constant of its own,
    // which is there before any runtime is and outlives everything reading it.
    let version = unsafe { std::ffi::CStr::from_ptr(rquickjs::qjs::JS_GetVersion()) };
    version.to_str().unwrap_or("unknown")
}

/// A JavaScript context together with its runtime and its displays. A clone
/// shares all three, because each one counts its references.
#[derive(Clone)]
pub struct QuickJsEngine {
    context: Context,
    host: Rc<Host>,
}

impl QuickJsEngine {
    pub fn new(
        fs: InMemoryFileSystem,
        options: HostOptions,
    ) -> std::result::Result<Self, SgleamError> {
        init()?;
        let host = Rc::new(Host::new(options));
        Ok(QuickJsEngine {
            context: create_context(fs, &host)?,
            host,
        })
    }

    /// Gives the command-line arguments to `env.args`.
    pub fn set_args(&self, args: Vec<String>) -> std::result::Result<(), SgleamError> {
        self.context
            .with(|ctx| ctx.globals().get::<_, Object>("sgleam")?.set("args", args))?;
        Ok(())
    }

    /// The numbers of the coverage marks that ran, in increasing order.
    pub fn coverage(&self) -> std::result::Result<Vec<usize>, SgleamError> {
        Ok(self.context.with(|ctx| {
            update_stack_top(&ctx);
            ctx.eval::<Vec<usize>, _>(
                "(globalThis.__sgleam_coverage ?? []).flatMap((ran, n) => (ran ? [n] : []))",
            )
        })?)
    }

    /// Runs the `_examples` functions of `modules`, which `examples` gives,
    /// and names each module by its path in an error.
    pub fn run_tests(
        &self,
        modules: &[(&Utf8Path, &build::Module)],
    ) -> std::result::Result<(), SgleamError> {
        run_tests(&self.context, &self.host, modules)
    }
}

impl QuickJsEngine {
    /// Runs `main` of `module`.
    pub fn run_main(
        &self,
        module: &str,
        main: MainFunction,
    ) -> std::result::Result<(), SgleamError> {
        run_main(&self.context, &self.host, module, main)
    }
}

impl Engine for QuickJsEngine {
    fn target(&self) -> Target {
        Target::JavaScript
    }

    /// A run finds the JavaScript of a module in the file system.
    fn add_modules(&self, _modules: Vec<build::Module>) {}

    fn run(&self, module: &str, run: ReplRun) -> std::result::Result<Duration, SgleamError> {
        let start = Instant::now();
        self.run_main(module, MainFunction::Repl(run))?;
        Ok(start.elapsed())
    }

    /// `repl_memo` keeps a value under the name of the module of its function.
    fn has_value(&self, value: &Once) -> bool {
        self.context.with(|ctx| {
            ctx.globals()
                .get::<_, Object>("repl_vars")
                .and_then(|vars| vars.contains_key(value.module.as_str()))
                .unwrap_or(false)
        })
    }
}

fn create_context(fs: InMemoryFileSystem, host: &Rc<Host>) -> Result<Context> {
    let runtime = Runtime::new()?;
    runtime.set_interrupt_handler(Some(Box::new(check_interrupt)));
    let context = Context::full(&runtime)?;
    // `Runtime::set_max_stack_size` would not do. Since rquickjs 0.12 it
    // disables the check above 16 MiB, and student recursion needs the whole
    // stack of `eval_script`.
    context.with(|ctx| unsafe {
        JS_SetMaxStackSize(
            JS_GetRuntime(ctx.as_raw().as_ptr()),
            (STACK_SIZE - 1024 * 1024) as _,
        );
    });
    runtime.set_loader(FileResolver, ScriptLoader { fs: fs.clone() });
    context
        .with(|ctx| {
            seed_bigint_flag(&ctx)?;
            turn_off_charlist(&ctx)?;
            raise_stack_trace_limit(&ctx)?;
            add_console(&ctx, host)?;
            add_sgleam(&ctx, fs, host)
        })
        .map(|_| context)
}

fn seed_bigint_flag(ctx: &Ctx) -> Result<()> {
    let flag = gleam_core::javascript::is_bigint_enabled();
    ctx.globals().set("__sgleam_bigint", flag)
}

/// Students never write a charlist, so inspect and echo print a list of
/// printable codes as the list, as the WebAssembly target does.
fn turn_off_charlist(ctx: &Ctx) -> Result<()> {
    ctx.globals().set("gleam_inspect_charlist", false)
}

/// A stack overflow shows the cycle of the recursion, and the 10 frames of
/// the default hold only a short one. QuickJS keeps 64 frames at most.
fn raise_stack_trace_limit(ctx: &Ctx) -> Result<()> {
    ctx.globals()
        .get::<_, Object>("Error")?
        .set("stackTraceLimit", 64)
}

fn run_main(
    context: &Context,
    host: &Host,
    module: &str,
    main: MainFunction,
) -> std::result::Result<(), SgleamError> {
    let name = main.name();
    let kind = main.kind();
    let output = main.output();
    // The runtime turns a place in a generated module back into a place in
    // the input, and the lines of each file tell it how. Every file goes in on
    // every run, and not one file as the compiler makes it, so an input that
    // reaches into a module that ran nothing still finds the lines.
    let repl_files = match &main {
        MainFunction::Repl(ReplRun { files, .. }) => files
            .iter()
            .map(|file| {
                let lines = file
                    .lines
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                format!(r#"["{}", [{lines}]]"#, file.path)
            })
            .collect::<Vec<_>>()
            .join(", "),
        MainFunction::Program(_) => String::new(),
    };
    let code = formatdoc! {r#"
        import {{ try_main }} from "{SGLEAM_FFI}";
        import {{ {name} }} from "./{module}.mjs";
        try_main({name}, "{kind}", "{output}", [{repl_files}]);
        "#
    };
    run_script(context, host, code)
}

fn run_tests(
    context: &Context,
    host: &Host,
    modules: &[(&Utf8Path, &build::Module)],
) -> std::result::Result<(), SgleamError> {
    let mut src = String::new();
    swriteln!(&mut src, r#"import {{ run_tests }} from "{SGLEAM_FFI}";"#);
    let mut tests = vec![];
    // Numbered, as a module name holds what a JavaScript name cannot.
    for (n, (path, module)) in modules.iter().enumerate() {
        let name = &module.name;
        swriteln!(&mut src, r#"import * as m{n} from "./{name}.mjs";"#);
        // The module's exports also hold its constants, so the list comes
        // from the compiler, as it does for the WebAssembly backend.
        for (function, _) in examples(module, path)? {
            // The runtime cannot ask for the file name; the module name is it.
            tests.push(format!(
                r#"{{ file: "{name}.gleam", fn: "{function}", run: m{n}.{function} }}"#
            ));
        }
    }
    let tests = tests.join(", ");
    swriteln!(&mut src, "globalThis.tests_passed = run_tests([{tests}]);");
    run_script(context, host, src)?;
    // The script ran without raising, so it set this.
    let passed = context.with(|ctx| ctx.globals().get("tests_passed").unwrap_or(false));
    if passed {
        Ok(())
    } else {
        Err(SgleamError::TestsFailed)
    }
}

fn run_script(
    context: &Context,
    host: &Host,
    source: String,
) -> std::result::Result<(), SgleamError> {
    let result = eval_script(context, source);
    // A world that ended, or that Ctrl-C stopped, leaves its display open.
    close_frames(host);
    result
}

/// Student recursion needs a stack larger than the one the thread has. Only
/// the JavaScript gets it, so the compiler overflows on the stack of the
/// thread, where std reports the overflow.
#[cfg(not(target_arch = "wasm32"))]
fn eval_script(context: &Context, source: String) -> std::result::Result<(), SgleamError> {
    stacker::grow(STACK_SIZE, || eval_script_here(context, source))
}

#[cfg(target_arch = "wasm32")]
fn eval_script(context: &Context, source: String) -> std::result::Result<(), SgleamError> {
    eval_script_here(context, source)
}

/// The runtime measures its stack limit from the stack of the last call
/// that set the top. A script runs on the stack of `eval_script`, so code
/// that runs JavaScript after it, on the stack of the thread, has to set the
/// top again, or the runtime sees a stack overflow.
fn update_stack_top(ctx: &Ctx) {
    // SAFETY: the runtime is alive while `ctx` is.
    unsafe { JS_UpdateStackTop(JS_GetRuntime(ctx.as_raw().as_ptr())) };
}

fn eval_script_here(context: &Context, source: String) -> std::result::Result<(), SgleamError> {
    context.with(|ctx| {
        update_stack_top(&ctx);
        let mut options = EvalOptions::default();
        options.global = false;
        // The script imports its neighbors, so it takes the name of one of
        // them, minus the extension. Only a loadable module carries that
        // extension, and without it no import can ever find the script.
        options.filename = Some(Project::out_file("eval_script").into_string());
        // The error rquickjs leaves from an exception only says that there
        // was one, so this catches the exception here. The top level of every
        // module the script imports runs inside this call and never reaches
        // `try_main`, so nothing else is going to say what failed.
        let promise = ctx
            .eval_with_options::<Promise, _>(source, options)
            .catch(&ctx)
            .map_err(script_error)?;
        match promise.finish::<Value>().catch(&ctx) {
            Err(CaughtError::Exception(value)) if is_interrupt(&value) => {
                Err(SgleamError::Interrupted)
            }
            Err(CaughtError::Error(err)) => Err(err.into()),
            Err(_) => Err(SgleamError::UserProgramFailed),
            Ok(_) => Ok(()),
        }
    })
}

/// Says what the error is here and not later. The message of a caught
/// exception comes from the context that caught it, and nothing outside this
/// call can read it.
fn script_error(err: CaughtError<'_>) -> SgleamError {
    match &err {
        CaughtError::Exception(exception) if is_interrupt(exception) => SgleamError::Interrupted,
        // Its `Display` ends in a newline, which the one printing it adds.
        _ => SgleamError::LauncherScript(err.to_string().trim_end().to_string()),
    }
}

/// Returns `true` if the exception is the one QuickJS throws for an
/// interruption, `false` otherwise. That one is the only one it marks
/// uncatchable, which is also what carries it out through the `catch` of a
/// test that fails.
fn is_interrupt(exception: &Exception) -> bool {
    // SAFETY: the exception owns the value for the whole of the call.
    unsafe { JS_IsUncatchableError(exception.as_value().as_raw()) }
}

fn add_console(ctx: &Ctx, host: &Rc<Host>) -> Result<()> {
    let console = Object::new(ctx.clone())?;
    let host = host.clone();
    set_fn(&console, "log", move |value: Coerced<String>| {
        host.print_line(&value.0)
    })?;
    ctx.globals().set("console", console)
}

fn add_sgleam<'js>(ctx: &Ctx<'js>, fs: InMemoryFileSystem, host: &Rc<Host>) -> Result<()> {
    let sgleam = Object::new(ctx.clone())?;
    // A run replaces it with the command-line arguments. The repl has none.
    sgleam.set("args", Vec::<String>::new())?;
    set_fn(&sgleam, "read_lines", read_lines)?;
    set_fn(&sgleam, "sleep", sleep)?;
    set_fn(&sgleam, "unix_time_ms", unix_time_ms)?;
    let h = host.clone();
    set_fn(&sgleam, "elapsed_ms", move || h.elapsed_ms())?;
    let h = host.clone();
    set_fn(&sgleam, "wait_event", move |ctx, ms| {
        wait_event(&h, ctx, ms)
    })?;
    let h = host.clone();
    set_fn(
        &sgleam,
        "open_mworld",
        move |ctx, min_players, max_players| open_mworld(&h, ctx, min_players, max_players),
    )?;
    // Only the browser draws an svg in the repl. The library asks whether the
    // property is there, so a native run simply has none.
    #[cfg(target_arch = "wasm32")]
    set_fn(&sgleam, "draw_svg", crate::host::draw_svg)?;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let h = host.clone();
        set_fn(
            &sgleam,
            "print_image",
            move |image: Object<'js>, width, height| {
                javascript::print_image(&h, image, width, height)
            },
        )?;
        let h = host.clone();
        set_fn(&sgleam, "prints_images", move || h.prints_images())?;
    }
    let h = host.clone();
    set_fn(
        &sgleam,
        "show_image",
        move |image: Object<'js>, width, height| javascript::show_image(&h, image, width, height),
    )?;
    let h = host.clone();
    set_fn(
        &sgleam,
        "show_player_image",
        move |player, image: Object<'js>, width, height| {
            javascript::show_player_image(&h, player, image, width, height)
        },
    )?;
    let h = host.clone();
    set_fn(&sgleam, "close_display", move || close_frames(&h))?;
    set_fn(&sgleam, "text_metrics", javascript::text_metrics)?;
    set_fn(&sgleam, "load_image", javascript::load_image)?;
    set_fn(&sgleam, "image_to_svg", javascript::to_svg)?;
    set_fn(&sgleam, "path_box", javascript::path_box)?;
    set_fn(&sgleam, "same_pixels", javascript::same_pixels)?;
    set_fn(&sgleam, "source_location", move |path, line, column| {
        source_location(&fs, path, line, column).map(List)
    })?;
    // The compiled JavaScript names a source file by its path from the project
    // root, and the library takes this prefix off to show the path the user
    // gave.
    sgleam.set("source_prefix", format!("{}/", Project::source_path("")))?;
    sgleam.set("repl_path", crate::repl::REPL_PATH)?;
    ctx.globals().set("sgleam", sgleam)
}

/// `sgleam.source_location` gives the Gleam file and line of a position in a
/// generated module. The line and the column count from 1, as in a frame of
/// a stack trace. The file is under the source root, as the file of a runtime
/// error is. A module without a map, such as the prelude, gives nothing.
fn source_location(
    fs: &InMemoryFileSystem,
    path: String,
    line: u32,
    column: u32,
) -> Option<(String, u32)> {
    let module = Project::out_module(Utf8Path::new(&path))?;
    let map = fs.read(format!("{path}.map").as_str().into()).ok()?;
    let map = SourceMap::from_slice(map.as_bytes()).ok()?;
    let token = map.lookup_token(line.checked_sub(1)?, column.checked_sub(1)?)?;
    let file = Project::source_path(&format!("{module}.gleam"));
    Some((file.into_string(), token.get_src_line() + 1))
}

/// Sets `name` on `object` to `f`, and names the function `name` as well. A
/// stack trace shows the name of a function, not the name of the property.
fn set_fn<'js, F, P>(object: &Object<'js>, name: &str, f: F) -> Result<()>
where
    F: IntoJsFunc<'js, P> + 'js,
{
    object.set(
        name,
        Function::new(object.ctx().clone(), f)?.with_name(name)?,
    )
}

/// `system.sleep`, which stops the program when an interruption arrives. The
/// interrupt handler runs only after many operations, and a loop that mostly
/// sleeps runs few of them.
fn sleep(ctx: Ctx<'_>, ms: u64) -> Result<()> {
    host::sleep(ms);
    stop_on_interrupt(&ctx)
}

/// `system.wait_event`, which stops the program on an interruption, as `sleep`
/// does.
fn wait_event(host: &Host, ctx: Ctx<'_>, ms: u64) -> Result<Vec<String>> {
    let event = host.wait_event(ms);
    stop_on_interrupt(&ctx)?;
    Ok(event)
}

/// Closes the display of a world, and prints the lines that were under its
/// frame.
fn close_frames(host: &Host) {
    for line in host.close_frames() {
        println!("{line}");
    }
}

fn open_mworld(
    host: &Host,
    ctx: Ctx<'_>,
    min_players: u32,
    max_players: u32,
) -> Result<Vec<String>> {
    host.open_mworld(min_players, max_players)
        .map_err(|error| throw_host_error(&ctx, &error))
}

/// Throws `message`, or stops the program if an interruption arrived. A Stop
/// makes the session fail to open, and that error is not the program's.
pub(crate) fn throw_host_error(ctx: &Ctx<'_>, message: &str) -> rquickjs::Error {
    match stop_on_interrupt(ctx) {
        Err(error) => error,
        Ok(()) => Exception::throw_message(ctx, message),
    }
}

fn stop_on_interrupt(ctx: &Ctx<'_>) -> Result<()> {
    if !check_interrupt() {
        return Ok(());
    }
    // The handler stops a program with an error that no catch takes, and
    // is_interrupt looks for that mark.
    let error = Exception::from_message(ctx.clone(), "interrupted")?;
    // SAFETY: the error is a live object of this context.
    unsafe { JS_SetUncatchableError(ctx.as_raw().as_ptr(), error.as_value().as_raw()) };
    Err(ctx.throw(error.into_value()))
}

/// The lines of stdin, read to its end, which the kinds of `smain` that take
/// stdin receive. A thread reads them, as a read that waits does not return on
/// a Ctrl-C, and the program stops on one while it waits.
#[cfg(not(target_arch = "wasm32"))]
fn read_lines(ctx: Ctx<'_>) -> Result<Vec<String>> {
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        // After an interrupt nothing receives the lines, and the process
        // ends with the thread still waiting on stdin.
        let _ = send.send(stdin_lines());
    });
    loop {
        match receive.recv_timeout(Duration::from_millis(10)) {
            Ok(lines) => return Ok(lines),
            Err(RecvTimeoutError::Timeout) => stop_on_interrupt(&ctx)?,
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Exception::throw_message(&ctx, "The read of stdin stopped"));
            }
        }
    }
}

/// The lines of stdin, read to its end, which the kinds of `smain` that take
/// stdin receive.
#[cfg(target_arch = "wasm32")]
fn read_lines() -> Vec<String> {
    stdin_lines()
}

fn stdin_lines() -> Vec<String> {
    std::iter::from_fn(getline).collect()
}

/// The next line of stdin, without its end, or `None` at the end of stdin.
fn getline() -> Option<String> {
    let mut buffer = String::new();
    let stdin = std::io::stdin();
    match stdin.read_line(&mut buffer) {
        Ok(0) => None,
        Ok(_) => {
            if buffer.ends_with('\n') {
                buffer.pop();
                if buffer.ends_with('\r') {
                    buffer.pop();
                }
            }
            Some(buffer)
        }
        Err(err) => {
            eprintln!("{err}");
            None
        }
    }
}

#[derive(Debug)]
struct FileResolver;

impl Resolver for FileResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> Result<String> {
        resolve_path(base, name).ok_or_else(|| {
            Error::new_resolving_message(base, name, format!("no parent for {base}"))
        })
    }
}

/// The path that `name`, imported from the module at `base`, names, or `None`
/// if `base` has no directory. The generated modules import each other through
/// `..`, and the file system does not resolve that. It looks a path up
/// component by component, exactly as the import writes the path. The path
/// separates with `/` on every system, as a stack trace shows it to the user.
fn resolve_path(base: &str, name: &str) -> Option<String> {
    let (dir, _) = base.rsplit_once('/')?;
    // An absolute name stands on its own, as the prelude is imported.
    let dir = if name.starts_with('/') { "" } else { dir };
    let mut parts: Vec<&str> = dir.split('/').collect();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

struct ScriptLoader {
    fs: InMemoryFileSystem,
}

impl Loader for ScriptLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        path: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> Result<Module<'js, Declared>> {
        tracing::debug!("Loading {path}");
        let src = self
            .fs
            .read(path.into())
            .map_err(|err| Error::new_loading_message(path, err.to_string()))?;
        Module::declare(ctx.clone(), path, src)
    }
}

#[cfg(test)]
mod tests {
    use camino::Utf8Path;

    use super::{QuickJsEngine, resolve_path, source_location};
    use crate::{gleam::Project, host::HostOptions};

    #[test]
    fn an_import_resolves_to_a_path_separated_with_slashes() {
        let resolve = |base, name| resolve_path(base, name).expect("a path");
        assert_eq!(resolve("/build/eval_script", "./b.mjs"), "/build/b.mjs");
        assert_eq!(
            resolve("/build/sub/d.mjs", "../gleam/list.mjs"),
            "/build/gleam/list.mjs"
        );
        assert_eq!(resolve("/build/b.mjs", "/prelude.mjs"), "/prelude.mjs");
        // A `..` does not climb above the root.
        assert_eq!(resolve("/build/b.mjs", "../../x.mjs"), "/x.mjs");
        assert_eq!(resolve_path("eval_script", "./b.mjs"), None);
        assert_eq!(
            resolve("/build/b.mjs", "../gleam_stdlib/gleam/dict.mjs"),
            "/gleam_stdlib/gleam/dict.mjs"
        );
    }

    #[test]
    fn a_frame_gives_the_gleam_file_and_line() {
        let mut project = Project::default();
        project.write_source(
            "sub/a.gleam",
            "pub fn main() {\n  f()\n}\n\nfn f() {\n  1 + f()\n}\n",
        );
        project.compile(false).expect("compile");
        let at = |path: &str, line, column| source_location(&project.fs, path.into(), line, column);
        // The `f()` in `return 1 + f();`, under the line of the map.
        assert_eq!(
            at("/build/sub/a.mjs", 3, 15),
            Some(("src/sub/a.gleam".into(), 6))
        );
        assert_eq!(at("/prelude.mjs", 1, 1), None);
    }

    #[test]
    fn coverage_has_the_marks_that_ran() {
        let mut project = Project::default();
        project.write_source(
            "a.gleam",
            "import sgleam/internal/coverage\n\n\
             pub fn a_examples() {\n  coverage.hit(3.0)\n  \
             let _ = False && coverage.hit_true(1.0) && True\n  \
             let _ = True && coverage.hit_true(2.0) && True\n  coverage.hit(2.0)\n}\n",
        );
        let modules = project.compile(false).expect("compile");
        let a = modules.iter().find(|module| module.name == "a").expect("a");
        let engine = QuickJsEngine::new(project.fs.clone(), HostOptions::default())
            .expect("start the engine");
        assert!(engine.coverage().expect("read the marks").is_empty());
        engine
            .run_tests(&[(Utf8Path::new("a.gleam"), a)])
            .expect("run the examples");
        assert_eq!(engine.coverage().expect("read the marks"), vec![2, 3]);
    }
}
