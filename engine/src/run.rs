use std::fmt::Write;

use camino::{Utf8Path, Utf8PathBuf};

use gleam_core::build::{Module, Target};

use crate::{
    coverage,
    engine::{Engine, MainFunction},
    error::SgleamError,
    gleam::{Project, WebAssemblyBuild, copy_files_and_build, get_function},
    host::HostOptions,
    program::{
        EntryPoint, Program, SMAIN, SmainKind, check_examples, entry_point, examples,
        not_supported, user_modules,
    },
    quickjs::QuickJsEngine,
    swriteln,
};

/// `args` are what `smain` finds in its env.
pub fn run_main(
    paths: &[Utf8PathBuf],
    options: HostOptions,
    args: Vec<String>,
) -> Result<(), SgleamError> {
    let mut project = Project::default();
    let built = copy_files_and_build(&mut project, paths)?;
    run_module(&project, Program::first(&built)?, options, args)
}

/// Runs the `main` or the `smain` of `program`, which `project` built.
pub fn run_module(
    project: &Project,
    program: Program,
    options: HostOptions,
    args: Vec<String>,
) -> Result<(), SgleamError> {
    let main = entry_point(program, Target::JavaScript, &args)?;
    let engine = QuickJsEngine::new(project.fs.clone(), options)?;
    engine.set_args(args)?;
    engine.run_main(&program.module.name, MainFunction::Program(main))?;

    Ok(())
}

/// The WebAssembly program of the first of `paths`, which imports the rest.
/// The program reads its arguments when it runs, and `args` only tell if it
/// takes them.
pub fn build_webassembly(paths: &[Utf8PathBuf], args: &[String]) -> Result<Vec<u8>, SgleamError> {
    let mut build = WebAssemblyBuild::new(paths)?;
    let program = Program::first(build.built())?;
    Ok(match entry_point(program, Target::WebAssembly, args)? {
        EntryPoint::Smain(kind) => {
            let launcher = smain_launcher(program, smain_argument(kind))?;
            build.launcher_program(&launcher)?
        }
        EntryPoint::Main => build.program(program.module)?,
    })
}

/// The WebAssembly program that runs the `_examples` functions of the first
/// of `paths`, as `run_test` runs them on JavaScript.
pub fn build_webassembly_tests(paths: &[Utf8PathBuf]) -> Result<Vec<u8>, SgleamError> {
    let mut build = WebAssemblyBuild::new(paths)?;
    let launcher = tests_launcher(Program::first(build.built())?)?;
    Ok(build.launcher_program(&launcher)?)
}

/// The source of the launcher that runs the `examples` of `program` with
/// `tests.run`, and exits with 1 when one does not pass.
fn tests_launcher(program: Program) -> Result<String, SgleamError> {
    let module = program.module;
    let mut tests = String::new();
    for (name, function) in examples(module, program.path)? {
        // The launcher calls every one of them, so it would not support the
        // target either, and the program would have no `main` to run.
        if !function.implementations.supports(Target::WebAssembly) {
            return Err(not_supported(
                program,
                function,
                Target::WebAssembly,
                "sgleam test",
            ));
        }
        // A test gives back what its last check gave, which `tests.run` does
        // not take.
        swriteln!(
            &mut tests,
            "    #(\"{module}.gleam\", \"{name}\", fn() {{\n      let _ = program.{name}()\n      Nil\n    }}),",
            module = module.name
        );
    }
    Ok(format!(
        "import sgleam/internal/tests\nimport sgleam/internal/wasi\nimport {} as program\n\n\
         pub fn main() {{\n  case tests.run([\n{tests}  ]) {{\n    \
         True -> Nil\n    False -> wasi.exit(1)\n  }}\n}}\n",
        module.name
    ))
}

/// The argument, as a Gleam expression, that `try_main` passes to an `smain`
/// of `kind`. The program reads stdin and the env from WASI when it starts,
/// as `try_main` reads them.
fn smain_argument(kind: SmainKind) -> &'static str {
    match kind {
        SmainKind::NoArgument => "",
        SmainKind::Stdin => "string.join(wasi.stdin_lines(), \"\\n\")",
        SmainKind::StdinLines => "wasi.stdin_lines()",
        SmainKind::Env => "env.from_host()",
    }
}

/// The source of the launcher for `program`, which passes `argument` to its
/// `smain`. It prints the result of `smain` as `try_main` does, with the
/// printer that the type of the result picks. A world or an animation, which
/// it can not run, is an error.
fn smain_launcher(program: Program, argument: &str) -> Result<String, SgleamError> {
    let module = program.module;
    let smain = get_function(module, SMAIN).expect("a module with smain");
    let call = format!("program.smain({argument})");
    let type_name = smain.return_type.named_type_name();
    let type_name = type_name
        .as_ref()
        .map(|(module, name)| (module.as_str(), name.as_str()));
    let show = match type_name {
        Some(("gleam", "String")) => format!("wasi.println({call})"),
        Some(("gleam", "Nil")) => call,
        // As the repl does when it has nowhere to show an image.
        Some(("sgleam/image", "Image")) => {
            format!("let _ = {call}\n  wasi.println(\"Image\")")
        }
        Some(("sgleam/world" | "sgleam/mworld", name @ ("World" | "Animation" | "MultiWorld"))) => {
            return Err(SgleamError::ResultNotSupported {
                path: program.path.into(),
                type_name: name.into(),
            });
        }
        _ => format!("wasi.println(string.inspect({call}))"),
    };
    // The alias keeps a module of the user's named `string` or `env` apart from
    // the modules of the launcher.
    Ok(format!(
        "import gleam/string\nimport sgleam/env\nimport sgleam/internal/wasi\n\
         import {} as program\n\npub fn main() {{\n  {show}\n}}\n",
        module.name
    ))
}

pub fn run_check(paths: &[Utf8PathBuf]) -> Result<(), SgleamError> {
    let mut project = Project::default();
    copy_files_and_build(&mut project, paths)?;
    Ok(())
}

pub fn run_test(
    user_files: &[Utf8PathBuf],
    paths: &[Utf8PathBuf],
    options: HostOptions,
) -> Result<(), SgleamError> {
    let mut project = Project::default();
    let built = copy_files_and_build(&mut project, paths)?;
    run_modules_tests(&project, &user_modules(user_files, &built)?, options)
}

/// Runs the examples of `modules`, which `project` built.
pub fn run_modules_tests(
    project: &Project,
    modules: &[(&Utf8Path, &Module)],
    options: HostOptions,
) -> Result<(), SgleamError> {
    check_examples(modules)?;
    QuickJsEngine::new(project.fs.clone(), options)?.run_tests(&names(modules))
}

/// The files of a run with coverage, with the regions that ran. They are
/// empty when the run does not start or Ctrl-C stops it. The error says why
/// the run measured nothing, as when the marks do not compile and the
/// examples run without them.
pub type Coverage = Result<Vec<coverage::File>, SgleamError>;

/// Runs the examples as `run_test` does, with the coverage marks in every
/// file of `user_files`. The coverage comes back as `run_modules_coverage`
/// gives it, and empty when the program does not compile.
pub fn run_test_coverage(
    user_files: &[Utf8PathBuf],
    paths: &[Utf8PathBuf],
    options: HostOptions,
) -> (Coverage, Result<(), SgleamError>) {
    let mut project = Project::default();
    let built = match copy_files_and_build(&mut project, paths) {
        Ok(built) => built,
        Err(err) => return (Ok(vec![]), Err(SgleamError::Gleam(err))),
    };
    let user_modules = match user_modules(user_files, &built) {
        Ok(user_modules) => user_modules,
        Err(err) => return (Ok(vec![]), Err(err)),
    };
    run_modules_coverage(&mut project, &user_modules, options)
}

/// Runs the examples of `modules`, which `project` built, with the coverage
/// marks. The regions keep what ran also when an example fails or a panic
/// stops the run. When the marks do not compile, the examples run without
/// them. `project` ends with the sources the user wrote, but the code that
/// it built still has the marks until the next compile.
pub fn run_modules_coverage(
    project: &mut Project,
    modules: &[(&Utf8Path, &Module)],
    options: HostOptions,
) -> (Coverage, Result<(), SgleamError>) {
    if let Err(err) = check_examples(modules) {
        return (Ok(vec![]), Err(err));
    }
    let compiled = match coverage::compile(project, modules) {
        Ok(compiled) => compiled,
        Err(err) => return (Err(err), run_modules_tests(project, modules, options)),
    };
    let (coverage, result) = run_marked(project, modules, options, compiled);
    let restored = coverage::restore(project, modules);
    (coverage.and_then(|files| restored.map(|()| files)), result)
}

fn run_marked(
    project: &Project,
    modules: &[(&Utf8Path, &Module)],
    options: HostOptions,
    mut files: Vec<coverage::File>,
) -> (Coverage, Result<(), SgleamError>) {
    let engine = match QuickJsEngine::new(project.fs.clone(), options) {
        Ok(engine) => engine,
        Err(err) => return (Ok(vec![]), Err(err)),
    };
    let result = engine.run_tests(&names(modules));
    if matches!(result, Err(SgleamError::Interrupted)) {
        return (Ok(vec![]), result);
    }
    // The context outlives a failed example and a panic, so the marks are
    // still there to read.
    let hits = match engine.coverage() {
        Ok(hits) => hits,
        Err(err) => return (Err(err), result),
    };
    let regions = files.iter_mut().flat_map(|file| file.regions.iter_mut());
    for (n, region) in regions.enumerate() {
        region.ran = hits.binary_search(&n).is_ok();
    }
    (Ok(files), result)
}

fn names<'a>(modules: &[(&Utf8Path, &'a Module)]) -> Vec<&'a str> {
    modules
        .iter()
        .map(|(_, module)| module.name.as_str())
        .collect()
}
