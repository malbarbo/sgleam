//! Runs the files of the user, and their examples, on JavaScript.

use camino::{Utf8Path, Utf8PathBuf};

use gleam_core::build::{Module, Target};

use crate::{
    coverage,
    engine::{Engine, MainFunction},
    error::SgleamError,
    gleam::{Project, copy_files_and_build},
    host::HostOptions,
    program::{Program, check_examples, entry_point, user_modules},
    quickjs::QuickJsEngine,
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
