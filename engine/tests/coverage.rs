//! The paths are relative to `engine/`, where cargo runs the tests, since a
//! path names the module the compiler makes of it.

use camino::Utf8PathBuf;
use src_span::SrcSpan;

use engine::{
    coverage::{self, RegionKind},
    error::SgleamError,
    gleam::{Project, copy_files_and_build, find_imports},
    host::HostOptions,
    quickjs::QuickJsEngine,
    run::{run_modules_coverage, run_test_coverage},
    webassembly,
};

/// Runs the examples of `user_files` on the two targets, and checks that they
/// agree on the regions. Returns the regions, and if the examples pass.
fn run_with_coverage(user_files: &[Utf8PathBuf]) -> (Vec<(RegionKind, String, bool)>, bool) {
    let paths = find_imports(user_files.to_vec()).expect("find the imports");
    let options = HostOptions::default();
    let (coverage, result) = run_test_coverage(user_files, &paths, options);
    let javascript = (
        ran(&coverage.expect("measure the coverage")),
        result.is_ok(),
    );
    let (coverage, result) = webassembly::run_test(user_files, &paths, options, true);
    let webassembly = (
        ran(&coverage.expect("measure the coverage")),
        result.expect("run the examples") == 0,
    );
    assert_eq!(javascript, webassembly);
    webassembly
}

#[test]
fn the_second_compile_runs_the_marks() {
    let paths = find_imports(vec!["tests/coverage/sign.gleam".into()]).expect("find the imports");
    let mut project = Project::default();
    let built = copy_files_and_build(&mut project, &paths).expect("compile");
    let files = coverage::compile(&mut project, &built.with_paths()).expect("compile the marks");

    let counts: Vec<_> = files
        .iter()
        .map(|file| (file.path.as_str(), file.regions.len()))
        .collect();
    assert_eq!(
        counts,
        [
            ("tests/coverage/sign.gleam", 3),
            ("tests/coverage/words.gleam", 2)
        ]
    );
    let regions: Vec<_> = ran(&files)
        .into_iter()
        .map(|(kind, line, _)| (kind, line))
        .collect();
    let region = |kind, line: &str| (kind, line.to_string());
    assert_eq!(
        regions,
        vec![
            region(RegionKind::Function, "pub fn sign(n: Int) -> String {"),
            region(RegionKind::Clause, "True -> words.negative()"),
            region(RegionKind::Clause, "False -> \"positive\""),
            region(RegionKind::Function, "pub fn negative() -> String {"),
            region(RegionKind::Function, "pub fn zero() -> String {"),
        ]
    );

    let engine =
        QuickJsEngine::new(project.fs.clone(), HostOptions::default()).expect("start the engine");
    // Only the file under test, and not `words.gleam`, which it imports.
    let mut modules = built.with_paths();
    modules.truncate(1);
    engine.run_tests(&modules).expect("run the examples");
    assert_eq!(engine.coverage().expect("read the marks"), vec![0, 1, 3]);
}

/// Each region as its kind, its first line and whether it ran.
fn ran(files: &[coverage::File]) -> Vec<(RegionKind, String, bool)> {
    files
        .iter()
        .flat_map(|file| {
            file.regions.iter().map(|region| {
                let text = &file.source[region.span.start as usize..region.span.end as usize];
                let line = text.lines().next().unwrap_or_default().to_string();
                (region.kind, line, region.ran)
            })
        })
        .collect()
}

/// The run rewrites only the file under test, and not `words.gleam`, which
/// it imports.
#[test]
fn a_test_run_says_which_regions_ran() {
    let user_files = vec![Utf8PathBuf::from("tests/coverage/sign.gleam")];
    let (regions, passed) = run_with_coverage(&user_files);
    assert!(passed);
    assert_eq!(
        regions,
        vec![
            (
                RegionKind::Function,
                "pub fn sign(n: Int) -> String {".into(),
                true
            ),
            (RegionKind::Clause, "True -> words.negative()".into(), true),
            (RegionKind::Clause, "False -> \"positive\"".into(), false),
        ]
    );
}

/// The repl of the page compiles the project again after the run, and has
/// to build the code the user wrote.
#[test]
fn the_run_writes_back_the_sources() {
    let paths = find_imports(vec!["tests/coverage/sign.gleam".into()]).expect("find the imports");
    let mut project = Project::default();
    let built = copy_files_and_build(&mut project, &paths).expect("compile");
    let mut modules = built.with_paths();
    // Only the file under test, and not `words.gleam`, which it imports.
    modules.truncate(1);
    let (coverage, result) = run_modules_coverage(&mut project, &modules, HostOptions::default());
    coverage.expect("measure the coverage");
    result.expect("run the examples");

    project.compile_quietly().expect("compile the sources");
    let engine =
        QuickJsEngine::new(project.fs.clone(), HostOptions::default()).expect("start the engine");
    engine.run_tests(&modules).expect("run the examples");
    assert!(engine.coverage().expect("read the marks").is_empty());
}

#[test]
fn a_failed_example_and_a_panic_keep_the_regions() {
    let user_files = vec![Utf8PathBuf::from("tests/coverage/half.gleam")];
    let (regions, passed) = run_with_coverage(&user_files);
    assert!(!passed);
    assert_eq!(
        regions,
        vec![
            (
                RegionKind::Function,
                "pub fn half(n: Int) -> Int {".into(),
                true
            ),
            (RegionKind::Clause, "True -> n / 2".into(), true),
            (RegionKind::Clause, "False -> panic as \"odd\"".into(), true),
        ]
    );
}

#[test]
fn a_program_that_does_not_compile_has_no_regions() {
    let user_files = vec![Utf8PathBuf::from("tests/coverage/broken.gleam")];
    let (coverage, result) = run_test_coverage(&user_files, &user_files, HostOptions::default());
    assert!(matches!(result, Err(SgleamError::Gleam(_))));
    assert!(coverage.expect("measure the coverage").is_empty());
    let (coverage, result) =
        webassembly::run_test(&user_files, &user_files, HostOptions::default(), true);
    assert!(matches!(result, Err(SgleamError::Gleam(_))));
    assert!(coverage.expect("measure the coverage").is_empty());
}

#[test]
fn an_operand_that_panics_ran() {
    let path = Utf8PathBuf::from("tests/coverage/operand.gleam");
    // Git on Windows can check the file out with CRLF, which moves the offsets.
    let source = std::fs::read_to_string(&path).expect("read the source");
    let user_files = vec![path];
    let start = source.find("n > 0").expect("the left operand") as u32;
    let (regions, passed) = run_with_coverage(&user_files);
    assert!(!passed);
    assert_eq!(
        regions,
        vec![
            (
                RegionKind::Function,
                "pub fn positive(n: Int) -> Bool {".into(),
                true
            ),
            (
                RegionKind::And {
                    left: SrcSpan::new(start, start + 5)
                },
                "panic as \"positive\"".into(),
                true
            ),
        ]
    );
}

/// `top.gleam` calls `words.gleam` through `sign.gleam`, which has no marks.
/// Only on WebAssembly, as QuickJS does not run it (`PENDING.md`).
#[test]
fn a_file_without_marks_calls_the_one_that_has() {
    let user_files = ["top", "words"].map(|name| format!("tests/coverage/{name}.gleam").into());
    let paths = find_imports(user_files.to_vec()).expect("find the imports");
    let (coverage, result) =
        webassembly::run_test(&user_files, &paths, HostOptions::default(), true);
    assert_eq!(result.expect("run the examples"), 0);
    assert_eq!(
        ran(&coverage.expect("measure the coverage")),
        vec![
            (
                RegionKind::Function,
                "pub fn negative() -> String {".into(),
                true
            ),
            (
                RegionKind::Function,
                "pub fn zero() -> String {".into(),
                false
            ),
        ]
    );
}
