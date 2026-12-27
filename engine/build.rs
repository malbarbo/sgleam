// What fails here fails the build, in front of whoever ran it, and not in front
// of a user with a crash report to fill in.
#![allow(clippy::unwrap_used)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

use flate2::{Compression, write::GzEncoder};

pub fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=../lib/sgleam");

    let git_hash = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    println!("cargo::rustc-env=GIT_HASH={git_hash}");

    let build_date = {
        let secs = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("system clock before UNIX epoch")
            .as_secs();
        let (y, m, d) = civil_from_days((secs / 86400) as i64);
        format!("{y:04}-{m:02}-{d:02}")
    };
    println!("cargo::rustc-env=BUILD_DATE={build_date}");
    // Cargo takes a missing file for changed and would run this script at
    // every build, so it watches only the files git names. In a worktree
    // `.git` is a file, HEAD is under the worktree and the refs are not.
    for path in git_paths() {
        if Path::new(&path).exists() {
            println!("cargo::rerun-if-changed={path}");
        }
    }

    let outdir = PathBuf::from(env::var("OUT_DIR").unwrap());

    if env::var_os("CARGO_FEATURE_WAMR").is_some() {
        build_wamr(&outdir.join("wamr"));
    }

    create_tar(
        &outdir,
        "gleam-stdlib.tar",
        "f2c737f78b88c8be790268dd4e405fa7df534458",
    );
}

/// Builds WAMR from the source in `WAMR_DIR`, in `outdir`, and links it. The
/// commits that sgleam needs are not published, so there is nothing to fetch.
fn build_wamr(outdir: &Path) {
    println!("cargo::rerun-if-env-changed=WAMR_DIR");
    let var = |name: &str| env::var(name).unwrap_or_default();
    assert_eq!(
        [
            var("CARGO_CFG_TARGET_ARCH"),
            var("CARGO_CFG_TARGET_OS"),
            var("CARGO_CFG_TARGET_ENV")
        ],
        ["x86_64", "linux", "gnu"],
        "the feature wamr only supports x86_64 Linux with glibc"
    );
    let wamr = env::var("WAMR_DIR")
        .expect("the feature wamr needs WAMR_DIR, the root of the source of WAMR");
    // This script runs in engine/, where a path relative to the workspace
    // names another directory.
    assert!(
        Path::new(&wamr).is_absolute(),
        "WAMR_DIR is not absolute: {wamr}"
    );
    for path in [
        "build-scripts",
        "core/config.h",
        "core/iwasm",
        "core/shared",
    ] {
        let path = Path::new(&wamr).join(path);
        assert!(path.exists(), "WAMR_DIR has no {}", path.display());
        println!("cargo::rerun-if-changed={}", path.display());
    }
    println!("cargo::rerun-if-changed=wamr");

    run(Command::new("cmake")
        .args(["-S", "wamr", "-B"])
        .arg(outdir)
        .arg(format!("-DWAMR_ROOT_DIR={wamr}"))
        // Also under `cargo test`: a debug interpreter is too slow.
        .arg("-DCMAKE_BUILD_TYPE=Release")
        .arg("-DCMAKE_POSITION_INDEPENDENT_CODE=ON"));
    run(Command::new("cmake")
        .arg("--build")
        .arg(outdir)
        .args(["--parallel", &var("NUM_JOBS")]));
    println!("cargo::rustc-link-search=native={}", outdir.display());
    println!("cargo::rustc-link-lib=static=wamr");
}

fn run(command: &mut Command) {
    let status = command
        .status()
        .unwrap_or_else(|err| panic!("run {command:?}: {err}"));
    assert!(status.success(), "{command:?} failed");
}

/// A `git` command that works on the repository at `repo`.
fn git(repo: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(repo);
    command
}

/// Returns `true` if the clone at `repo` already has `revision`, `false`
/// otherwise. A clone that has it needs no pull, and so no network.
fn has_revision(repo: &Path, revision: &str) -> bool {
    git(repo)
        .args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("{revision}^{{commit}}"))
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Convert days since 1970-01-01 to (year, month, day).
/// Algorithm from Howard Hinnant.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// The files that change when HEAD moves: HEAD itself, the refs, and the
/// refs packed by a gc. None outside a git repository.
fn git_paths() -> Vec<String> {
    let Some(output) = Command::new("git")
        .args([
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "HEAD",
            "--git-common-dir",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())
    else {
        return Vec::new();
    };
    let output = String::from_utf8_lossy(&output.stdout);
    let mut lines = output.lines();
    let (Some(head), Some(common)) = (lines.next(), lines.next()) else {
        return Vec::new();
    };
    vec![
        head.to_owned(),
        format!("{common}/refs"),
        format!("{common}/packed-refs"),
    ]
}

fn create_tar(outdir: &Path, name: &str, hash: &str) {
    let stdlib = &outdir.join("gleam-stdlib");
    let tar = outdir.join(name);

    if !stdlib.exists() {
        run(Command::new("git")
            .args(["clone", "https://github.com/malbarbo/gleam-stdlib"])
            .arg(stdlib));
    } else if !has_revision(stdlib, hash) {
        run(git(stdlib).args(["checkout", "main"]));
        run(git(stdlib).args(["pull", "--all"]));
    }

    run(git(stdlib).args(["checkout", hash]));
    let version = stdlib_version(&stdlib.join("gleam.toml"));
    println!("cargo::rustc-env=GLEAM_STDLIB_VERSION={version}");

    let stdlib_src = stdlib.join("src");
    let tar_file = fs::File::create(&tar).expect("create tar file");
    let encoder = GzEncoder::new(tar_file, Compression::best());
    let mut archive = tar::Builder::new(encoder);
    append_dir(&mut archive, &stdlib_src, Path::new("."));
    archive
        .into_inner()
        .expect("finish tar")
        .finish()
        .expect("finish gzip");
}

/// The `version` of the package in `gleam_toml`, the manifest of the stdlib.
fn stdlib_version(gleam_toml: &Path) -> String {
    let manifest = fs::read_to_string(gleam_toml)
        .unwrap_or_else(|err| panic!("read {}: {err}", gleam_toml.display()));
    manifest
        .lines()
        .find_map(|line| line.strip_prefix("version = "))
        .map(|version| version.trim().trim_matches('"').to_owned())
        .unwrap_or_else(|| panic!("{} has no line `version = `", gleam_toml.display()))
}

/// Students print with `echo`, so gleam/io stays out of the stdlib.
const LEFT_OUT: &[&str] = &["./gleam/io.gleam"];

/// Appends the files under `dir` to `archive` at `name`, except the ones in
/// [`LEFT_OUT`].
fn append_dir<W: std::io::Write>(archive: &mut tar::Builder<W>, dir: &Path, name: &Path) {
    for entry in fs::read_dir(dir).expect("read stdlib dir") {
        let entry = entry.expect("read stdlib entry");
        let path = entry.path();
        let name = name.join(entry.file_name());
        if path.is_dir() {
            archive
                .append_dir(&name, &path)
                .expect("append stdlib dir to tar");
            append_dir(archive, &path, &name);
        } else if !LEFT_OUT.iter().any(|left_out| name == Path::new(left_out)) {
            archive
                .append_path_with_name(&path, &name)
                .expect("append stdlib file to tar");
        }
    }
}
