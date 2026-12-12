use std::{env, fmt::Write, fs, path::Path};

/// One test per input file, so they run in parallel: a single test walking the
/// directory is as slow as the sum of its files.
fn main() {
    println!("cargo:rerun-if-changed=tests/inputs");
    println!("cargo:rerun-if-changed=tests/images");

    let mut src = String::new();
    let all: fn(&Path) -> bool = |_| true;
    let checks: fn(&Path) -> bool = |path| file_name(path).starts_with("check");
    // Most of the library of sgleam calls a JavaScript host, which the
    // webassembly backend has not. Only env, random, and the colors and
    // styles do without one.
    let wasm_checks: fn(&Path) -> bool =
        |path| file_name(path).starts_with("check") && without_host(path);
    // Each row is the directory, the snapshot, the arguments before the file,
    // the function of `integration.rs` that runs the test, and the files to
    // keep. With `-d none` a world opens no display, and prints the word
    // `Image` for each frame. The webassembly backend opens no display and
    // takes no `-d`. An image is a whole snapshot of its own: the svg, and
    // nothing around it.
    #[rustfmt::skip]
    let rows = [
        ("tests/inputs", "run_file", "run -d none", "check", all),
        ("tests/inputs", "run_tests", "test -d none", "check_test", checks),
        ("tests/images", "run_images", "run -d none", "check_image", all),
        ("tests/inputs", "run_wasm", "wasm", "check", without_host),
        ("tests/inputs", "test_wasm", "wasm-test", "check", wasm_checks),
    ];
    for (dir, snapshot, args, check, keep) in rows {
        tests(&mut src, dir, snapshot, args, check, keep);
    }

    let out = env::var("OUT_DIR").expect("OUT_DIR");
    fs::write(Path::new(&out).join("file_tests.rs"), src).expect("write the generated tests");

    static_libs();
}

/// Links the archives of `SGLEAM_STATIC_LIBS` into a static musl binary,
/// which has no dlopen. The forks of dlib, x11-dl and x11rb refer to their
/// functions under `cfg(no_dlopen)`, and static/flake.nix decides the
/// archives. Only the binary links them, so `cargo test` does not link under
/// the cfg.
fn static_libs() {
    if env::var_os("CARGO_CFG_NO_DLOPEN").is_none() {
        return;
    }
    assert_eq!(
        env::var("CARGO_CFG_TARGET_ENV").as_deref(),
        Ok("musl"),
        "cfg(no_dlopen) links the musl libraries of SGLEAM_STATIC_LIBS"
    );
    println!("cargo:rerun-if-env-changed=SGLEAM_STATIC_LIBS");
    let dir = env::var("SGLEAM_STATIC_LIBS").expect("cfg(no_dlopen) needs SGLEAM_STATIC_LIBS");
    // The build script runs in cli/ and the linker in the workspace, so a
    // relative path would name two directories.
    assert!(
        Path::new(&dir).is_absolute(),
        "SGLEAM_STATIC_LIBS is not absolute: {dir}"
    );
    println!("cargo:rerun-if-changed={dir}");
    // The -lxcb of x11rb looks in this directory.
    println!("cargo:rustc-link-search=native={dir}");
    let mut archives: Vec<_> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {dir}: {e}"))
        .map(|entry| entry.expect("an entry of SGLEAM_STATIC_LIBS").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "a"))
        .collect();
    archives.sort();
    // The link arguments come after the libc of the target, so the group
    // names libc again for the libraries. The libgcc of the directory comes
    // from the compiler of the libraries and has their builtins, such as
    // __popcountdi2.
    println!("cargo:rustc-link-arg-bins=-Wl,--start-group");
    for path in &archives {
        println!("cargo:rerun-if-changed={}", path.display());
        println!("cargo:rustc-link-arg-bins={}", path.display());
    }
    println!("cargo:rustc-link-arg-bins=-lc");
    println!("cargo:rustc-link-arg-bins=-Wl,--end-group");
}

fn tests(
    src: &mut String,
    dir: &str,
    snapshot: &str,
    args: &str,
    check: &str,
    keep: fn(&Path) -> bool,
) {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read {dir}: {e}"))
        .map(|entry| entry.expect("a directory entry").path())
        .filter(|path| file_name(path).ends_with(".gleam") && keep(path))
        .map(|path| file_name(&path).to_string())
        .collect();
    names.sort();

    for name in names {
        let ident = format!("{snapshot}_{}", sanitize(&name));
        // `.invalid.gleam` is a file name, and the test is named after it.
        if ident.contains("__") {
            let _ = writeln!(src, "#[allow(non_snake_case)]");
        }
        // The deep recursion needs a stack the other platforms do not give it.
        if name.contains("stackoverflow") {
            let _ = writeln!(src, r#"#[cfg(target_os = "linux")]"#);
        }
        // The image snapshots are long and many; CI runs them with --ignored.
        if snapshot == "run_images" {
            let _ = writeln!(src, "#[ignore]");
        }
        let _ = writeln!(
            src,
            "#[test]\nfn {ident}() {{ {check}(\"{snapshot}\", \"{args}\", \"{dir}/{name}\"); }}"
        );
    }
}

/// Returns `true` if the file at `path` imports only the modules of sgleam
/// that do without a host, `false` otherwise.
fn without_host(path: &Path) -> bool {
    fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
        .lines()
        .filter_map(|line| line.strip_prefix("import sgleam/"))
        .all(|module| {
            matches!(
                module.split(['.', ' ']).next(),
                Some("env" | "random" | "color" | "fill" | "stroke" | "style")
            )
        })
}

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .expect("a utf8 file name")
}

/// A file name is not an identifier: `.invalid.gleam` and `Invalid.gleam` are
/// both valid inputs, and have to end up with different names.
fn sanitize(name: &str) -> String {
    let stem = name.strip_suffix(".gleam").unwrap_or(name);
    stem.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}
