//! What the binary prints for every file under `tests/inputs` and
//! `tests/images`, one test per file. The list is written by `build.rs`, which
//! reads the directories at build time: a single test walking them would run
//! them in series, and the files are what there is most of.

use insta::{Settings, assert_snapshot};

/// The binary under test. A FORCE_COLOR the machine running the tests set for
/// something else would put escape codes in every snapshot here, so it goes.
fn sgleam() -> assert_cmd::Command {
    let mut command = assert_cmd::cargo::cargo_bin_cmd!();
    command.env_remove("FORCE_COLOR");
    command
}

/// The binary is run from the directory of the file it is given, and given only
/// its name — so a path in a diagnostic is the one a user of that file sees,
/// and says nothing of where these tests keep it. With `-d none` a world opens
/// no display, and prints the word `Image` for each frame.
fn output_of(command: &str, file: &str) -> (String, String) {
    let (out, err, _) = run(&[command], file);
    (out, err)
}

/// The stdout, the stderr and the exit code of sgleam with `args` on `file`.
fn run(args: &[&str], file: &str) -> (String, String, Option<i32>) {
    let (dir, name) = file.rsplit_once('/').expect("a file in a directory");
    // The webassembly backend opens no display, so `wasm` and `wasm-test`
    // take no `-d`.
    let display: &[&str] = if args.first().is_some_and(|arg| arg.starts_with("wasm")) {
        &[]
    } else {
        &["-d", "none"]
    };
    let out = sgleam()
        .current_dir(format!("{}/{dir}", env!("CARGO_MANIFEST_DIR")))
        .args(args)
        .args(display)
        .arg(name)
        .output()
        .expect("run sgleam");
    let text = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .replace('\\', "/")
            .replace("\r\n", "\n")
    };
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

/// The snapshot is named after what the file is run for and the file it was run
/// on, as `glob!` named it: `run_file@hello_world.gleam`.
fn bind(file: &str) -> impl Drop {
    let mut settings = Settings::clone_current();
    settings.set_snapshot_suffix(file.rsplit('/').next().expect("a file name"));
    settings.set_omit_expression(true);
    settings.bind_to_scope()
}

fn check(snapshot: &str, command: &str, file: &str) {
    let _guard = bind(file);
    let (out, err) = output_of(command, file);
    assert_snapshot!(snapshot, format!("STDOUT\n{out}STDERR\n{err}"));
}

/// `test` prints what `test --no-coverage` prints, with the same exit code,
/// and then the coverage section.
fn check_test(snapshot: &str, command: &str, file: &str) {
    let _guard = bind(file);
    let (out, err, code) = run(&[command], file);
    let (plain_out, plain_err, plain_code) = run(&[command, "--no-coverage"], file);
    assert_eq!(err, plain_err);
    assert_eq!(code, plain_code);
    assert!(
        out.starts_with(&plain_out),
        "the output of test starts with\n{plain_out}\nbut is\n{out}"
    );
    assert_snapshot!(snapshot, format!("STDOUT\n{out}STDERR\n{err}"));
}

/// An image is the whole of what its file prints, and nothing around it.
fn check_image(snapshot: &str, command: &str, file: &str) {
    let _guard = bind(file);
    let (out, _) = output_of(command, file);
    assert_snapshot!(snapshot, out);
}

include!(concat!(env!("OUT_DIR"), "/file_tests.rs"));
