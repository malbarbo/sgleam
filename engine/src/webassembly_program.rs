//! Builds the WebAssembly program of a file of the user, with the launcher
//! that calls its `smain` or its examples. It works on every target, and
//! `webassembly`, which runs the program, only in the native binary.

use std::fmt::Write;

use camino::Utf8PathBuf;

use gleam_core::build::Target;

use crate::{
    error::SgleamError,
    gleam::{WebAssemblyBuild, get_function},
    program::{EntryPoint, Program, SMAIN, SmainKind, entry_point, examples, not_supported},
    swriteln,
};

/// The WebAssembly program of the first of `paths`, which imports the rest.
/// The program reads its arguments when it runs, and `args` only tell if it
/// takes them.
pub fn main_program(paths: &[Utf8PathBuf], args: &[String]) -> Result<Vec<u8>, SgleamError> {
    let mut build = WebAssemblyBuild::new(paths)?;
    let program = Program::first(build.built())?;
    Ok(match entry_point(program, Target::WebAssembly, args)? {
        EntryPoint::Smain(kind, _) => {
            let launcher = smain_launcher(program, smain_argument(kind))?;
            build.launcher_program(&launcher)?
        }
        EntryPoint::Main => build.program(program.module)?,
    })
}

/// The WebAssembly program that runs the `_examples` functions of the first
/// of `paths`, as `run_test` runs them on JavaScript.
pub fn tests_program(paths: &[Utf8PathBuf]) -> Result<Vec<u8>, SgleamError> {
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
