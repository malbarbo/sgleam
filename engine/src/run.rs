use std::{fmt::Write, sync::Arc};

use camino::{Utf8Path, Utf8PathBuf};

use gleam_core::{
    ast::TypedFunction,
    build::{Module, Origin, Target},
    type_::{self, Type},
};

use crate::{
    coverage,
    engine::{Engine, MainFunction, SMAIN},
    error::SgleamError,
    gleam::{
        Built, Project, WebAssemblyBuild, copy_files_and_build, fn_type_to_string, get_function,
    },
    host::HostOptions,
    swriteln,
};

// Running a program is what picks a runtime. Nothing above this module names
// one.
use crate::quickjs::QuickJsEngine as JsEngine;

/// `args` are what `smain` finds in its env.
pub fn run_main(
    paths: &[Utf8PathBuf],
    options: HostOptions,
    args: Vec<String>,
) -> Result<(), SgleamError> {
    // The first path is the program, and the rest are what it imports.
    let program = paths.first().expect("a path to run");
    let mut project = Project::default();
    let built = copy_files_and_build(&mut project, paths)?;
    let module = built.module(0).ok_or_else(|| SgleamError::NotAModule {
        path: program.clone(),
    })?;
    run_module(&project, module, program, options, args)
}

/// Runs the `main` or the `smain` of `module`, which `project` built. An
/// error names the module by `path`.
pub fn run_module(
    project: &Project,
    module: &Module,
    path: &Utf8Path,
    options: HostOptions,
    args: Vec<String>,
) -> Result<(), SgleamError> {
    let main = entry_point(module, path, Target::JavaScript, &args)?;
    let engine = JsEngine::new(project.fs.clone(), options)?;
    engine.set_args(args)?;
    engine.run_main(&module.name, main)?;

    Ok(())
}

/// The WebAssembly program of the first of `paths`, which imports the rest.
/// The program reads its arguments when it runs, and `args` only tell if it
/// takes them.
pub fn build_webassembly(paths: &[Utf8PathBuf], args: &[String]) -> Result<Vec<u8>, SgleamError> {
    let mut build = WebAssemblyBuild::new(paths)?;
    let (module, path) = webassembly_program(&build, paths)?;
    Ok(
        match entry_point(module, path, Target::WebAssembly, args)? {
            MainFunction::Smain { kind } => {
                let launcher = smain_launcher(module, smain_argument(kind));
                build.launcher_program(&launcher)?
            }
            _ => build.program(module)?,
        },
    )
}

/// The WebAssembly program that runs the `_examples` functions of the first
/// of `paths`, as `run_test` runs them on JavaScript.
pub fn build_webassembly_tests(paths: &[Utf8PathBuf]) -> Result<Vec<u8>, SgleamError> {
    let mut build = WebAssemblyBuild::new(paths)?;
    let (module, path) = webassembly_program(&build, paths)?;
    let launcher = tests_launcher(module, path)?;
    Ok(build.launcher_program(&launcher)?)
}

/// The module of the first of `paths`, the program, with its path.
fn webassembly_program<'a>(
    build: &'a WebAssemblyBuild,
    paths: &'a [Utf8PathBuf],
) -> Result<(&'a Module, &'a Utf8Path), SgleamError> {
    let path = paths.first().expect("a path to build");
    match build.module(0) {
        Some(module) => Ok((module, path)),
        None => Err(SgleamError::NotAModule { path: path.clone() }),
    }
}

/// The `_examples` functions of `module` that a program can import, in the
/// order of their names. One that takes arguments is an error, since nothing
/// gives them to it. The error names the module by `path`.
pub fn examples<'a>(
    module: &'a Module,
    path: &Utf8Path,
) -> Result<Vec<(&'a str, &'a TypedFunction)>, SgleamError> {
    let mut examples: Vec<_> = module
        .ast
        .definitions
        .functions
        .iter()
        .filter(|f| f.publicity.is_importable())
        .filter_map(|f| Some((f.name.as_ref()?.1.as_str(), f)))
        .filter(|(name, _)| name.ends_with("_examples"))
        .collect();
    examples.sort_unstable_by_key(|(name, _)| *name);
    match examples.iter().find(|(_, f)| !f.arguments.is_empty()) {
        Some((name, _)) => Err(SgleamError::ExamplesWithArguments {
            path: path.into(),
            name: (*name).into(),
        }),
        None => Ok(examples),
    }
}

/// The source of the launcher that runs the `examples` of `module` with
/// `check.run_tests`, and exits with 1 when one does not pass. An error names
/// the module by `path`.
fn tests_launcher(module: &Module, path: &Utf8Path) -> Result<String, SgleamError> {
    let mut tests = String::new();
    for (name, function) in examples(module, path)? {
        // The launcher calls every one of them, so it would not support the
        // target either, and the program would have no `main` to run.
        if !function.implementations.supports(Target::WebAssembly) {
            return Err(SgleamError::ExamplesNotSupported {
                path: path.into(),
                name: name.into(),
            });
        }
        // A test gives back what its last check gave, which `run_tests` does
        // not take.
        swriteln!(
            &mut tests,
            "    #(\"{module}.gleam\", \"{name}\", fn() {{\n      let _ = program.{name}()\n      Nil\n    }}),",
            module = module.name
        );
    }
    Ok(format!(
        "import sgleam/check\nimport sgleam/wasi\nimport {} as program\n\n\
         pub fn main() {{\n  case check.run_tests([\n{tests}  ]) {{\n    \
         True -> Nil\n    False -> wasi.exit(1)\n  }}\n}}\n",
        module.name
    ))
}

/// The argument, as a Gleam expression, that `try_main` passes to an `smain`
/// of `kind`. The program reads stdin and the env from WASI when it starts,
/// as `try_main` reads them.
fn smain_argument(kind: &str) -> &'static str {
    match kind {
        SMAIN_STDIN => "string.join(wasi.stdin_lines(), \"\\n\")",
        SMAIN_STDIN_LINES => "wasi.stdin_lines()",
        SMAIN_ENV => "env.from_host()",
        _ => "",
    }
}

/// The source of the launcher for `module`, which passes `argument` to
/// `smain`. It prints the result of `smain` as `try_main` does, with the
/// printer that the type of the result picks.
fn smain_launcher(module: &Module, argument: &str) -> String {
    let smain = get_function(module, SMAIN).expect("a module with smain");
    let call = format!("program.smain({argument})");
    let show = if smain.return_type.same_as(&type_::string()) {
        format!("wasi.println({call})")
    } else if smain.return_type.same_as(&type_::nil()) {
        call
    } else {
        format!("wasi.println(string.inspect({call}))")
    };
    // The alias keeps a module of the user's named `string` or `env` apart from
    // the modules of the launcher.
    format!(
        "import gleam/string\nimport sgleam/env\nimport sgleam/wasi\n\
         import {} as program\n\npub fn main() {{\n  {show}\n}}\n",
        module.name
    )
}

/// The `main` or the `smain` of `module` on `target`, which receives `args`.
/// An error names the module by `path`.
fn entry_point(
    module: &Module,
    path: &Utf8Path,
    target: Target,
    args: &[String],
) -> Result<MainFunction, SgleamError> {
    let main = get_main(module, target).map_err(|err| match err {
        SgleamError::Gleam(gleam_core::Error::ModuleDoesNotHaveMainFunction { module, .. }) => {
            SgleamError::NoMainFunction {
                module,
                path: path.into(),
            }
        }
        err => err,
    })?;
    if !args.is_empty() && main != (MainFunction::Smain { kind: SMAIN_ENV }) {
        return Err(SgleamError::ArgsWithoutEnv {
            path: path.into(),
            has_smain: main != MainFunction::Main,
        });
    }
    Ok(main)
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
    run_modules_tests(&project, &user_modules(user_files, paths, &built)?, options)
}

/// Runs the examples of `modules`, which `project` built.
pub fn run_modules_tests(
    project: &Project,
    modules: &[(&Utf8Path, &Module)],
    options: HostOptions,
) -> Result<(), SgleamError> {
    check_examples(modules)?;
    JsEngine::new(project.fs.clone(), options)?.run_tests(&names(modules))
}

/// Finds an invalid example before the first one runs.
fn check_examples(modules: &[(&Utf8Path, &Module)]) -> Result<(), SgleamError> {
    for (path, module) in modules {
        examples(module, path)?;
    }
    Ok(())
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
    let user_modules = match user_modules(user_files, paths, &built) {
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
    let engine = match JsEngine::new(project.fs.clone(), options) {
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

/// The modules that `user_files` became, with their paths, in the order of
/// `paths`. A file that did not become a module is an error, since a run
/// that skips it would pass without running its examples.
fn user_modules<'a>(
    user_files: &[Utf8PathBuf],
    paths: &'a [Utf8PathBuf],
    built: &'a Built,
) -> Result<Vec<(&'a Utf8Path, &'a Module)>, SgleamError> {
    let mut modules = built.with_paths(paths);
    modules.retain(|(path, _)| user_files.iter().any(|file| file == path));
    match user_files
        .iter()
        .find(|file| !modules.iter().any(|(path, _)| path == file))
    {
        Some(file) => Err(SgleamError::NotAModule { path: file.clone() }),
        None => Ok(modules),
    }
}

fn names<'a>(modules: &[(&Utf8Path, &'a Module)]) -> Vec<&'a str> {
    modules
        .iter()
        .map(|(_, module)| module.name.as_str())
        .collect()
}

/// The kind of `smain(env: Env)`, the only entry point that receives the
/// command-line arguments.
const SMAIN_ENV: &str = "SmainEnv";

const SMAIN_STDIN: &str = "SmainStdin";

const SMAIN_STDIN_LINES: &str = "SmainStdinLines";

/// A signature of `smain` that a run accepts.
pub struct SmainSignature {
    /// Returns `true` if `smain` with these argument types has this
    /// signature, `false` otherwise.
    accepts: fn(&[Arc<Type>]) -> bool,
    /// The name the launcher knows the signature by. `try_main` hands the
    /// arguments for it.
    kind: &'static str,
    /// How the error for an invalid `smain` shows the signature.
    pub text: &'static str,
}

pub const SMAIN_SIGNATURES: &[SmainSignature] = &[
    SmainSignature {
        accepts: |args| args.is_empty(),
        kind: "Smain",
        text: "fn() -> a",
    },
    SmainSignature {
        accepts: |args| matches!(args, [arg] if arg.same_as(&type_::string())),
        kind: SMAIN_STDIN,
        text: "fn(String) -> a",
    },
    SmainSignature {
        accepts: |args| matches!(args, [arg] if arg.same_as(&type_::list(type_::string()))),
        kind: SMAIN_STDIN_LINES,
        text: "fn(List(String)) -> a",
    },
    SmainSignature {
        accepts: |args| {
            matches!(args, [arg] if arg.named_type_name()
                .is_some_and(|(module, name)| module == "sgleam/env" && name == "Env"))
        },
        kind: SMAIN_ENV,
        text: "fn(Env) -> a",
    },
];

fn get_main(module: &Module, target: Target) -> Result<MainFunction, SgleamError> {
    let smain = match get_smain(module, target) {
        r @ Ok(_) | r @ Err(SgleamError::InvalidSMain { .. }) => return r,
        smain => smain,
    };
    match module.ast.type_info.get_main_function(target) {
        Ok(_) => Ok(MainFunction::Main),
        // Without a `main` to run, the error says what is wrong with the
        // `smain`, when there is one.
        Err(
            gleam_core::Error::ModuleDoesNotHaveMainFunction { .. }
            | gleam_core::Error::MainFunctionIsPrivate { .. },
        ) if matches!(
            smain,
            Err(SgleamError::PrivateSmain { .. }
                | SgleamError::Gleam(gleam_core::Error::MainFunctionDoesNotSupportTarget { .. }))
        ) =>
        {
            smain
        }
        Err(err) => Err(err.into()),
    }
}

fn get_smain(module: &Module, target: Target) -> Result<MainFunction, SgleamError> {
    let smain = get_function(module, SMAIN).ok_or_else(|| {
        gleam_core::Error::ModuleDoesNotHaveMainFunction {
            module: module.name.clone(),
            origin: Origin::Src,
        }
    })?;

    if !smain.publicity.is_importable() {
        return Err(SgleamError::PrivateSmain {
            module: module.name.clone(),
        });
    }

    if !smain.implementations.supports(target) {
        return Err(gleam_core::Error::MainFunctionDoesNotSupportTarget {
            module: module.name.clone(),
            target,
        }
        .into());
    }

    let types = smain
        .arguments
        .iter()
        .map(|arg| arg.type_.clone())
        .collect::<Vec<_>>();
    match SMAIN_SIGNATURES
        .iter()
        .find(|signature| (signature.accepts)(&types))
    {
        Some(signature) => Ok(MainFunction::Smain {
            kind: signature.kind,
        }),
        None => Err(SgleamError::InvalidSMain {
            module: module.name.clone(),
            signature: fn_type_to_string(module, &types[..], smain.return_type.clone()).into(),
        }),
    }
}
