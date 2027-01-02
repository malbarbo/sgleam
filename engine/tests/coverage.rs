//! The paths are relative to `engine/`, where cargo runs the tests, since a
//! path names the module the compiler makes of it.

use camino::Utf8PathBuf;
use src_span::SrcSpan;

use engine::{
    coverage::{self, RegionKind},
    gleam::{WebAssemblyBuild, find_imports},
    host::HostOptions,
    webassembly,
};

/// Runs the examples of `user_files`. Returns the regions, and if the examples
/// pass.
fn run_with_coverage(user_files: &[Utf8PathBuf]) -> (Vec<(RegionKind, String, bool)>, bool) {
    let files = find_imports(user_files.to_vec()).expect("find the imports");
    let build = WebAssemblyBuild::for_program(&files).expect("compile");
    let (coverage, result) =
        webassembly::run_test(&build, user_files, HostOptions::default(), true);
    (
        ran(&coverage.expect("measure the coverage")),
        result.expect("run the examples") == 0,
    )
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
#[test]
fn a_file_without_marks_calls_the_one_that_has() {
    let user_files = ["top", "words"].map(|name| format!("tests/coverage/{name}.gleam").into());
    let (regions, passed) = run_with_coverage(&user_files);
    assert!(passed);
    assert_eq!(
        regions,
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
