//! Builds the WebAssembly program of a file of the user, with the launcher
//! that calls its `smain` or its examples. `webassembly` runs it.

use std::fmt::Write;

use camino::{Utf8Path, Utf8PathBuf};

use gleam_core::{build::Module, type_::Type};

use crate::{
    coverage::{self, Coverage},
    error::SgleamError,
    gleam::{Built, TARGET, WebAssemblyBuild, get_function},
    program::{
        EntryPoint, Program, SMAIN, SmainKind, entry_point, examples, not_supported, user_modules,
    },
    swriteln,
};

/// The program that runs the first file of `build`. It reads its arguments when
/// it runs, and `args` only tell if it takes them.
pub(crate) fn main_program(
    build: &WebAssemblyBuild,
    args: &[String],
) -> Result<Vec<u8>, SgleamError> {
    let program = Program::first(build.built())?;
    Ok(match entry_point(program, args)? {
        EntryPoint::Smain(kind) => {
            let launcher = smain_launcher(program, smain_argument(kind));
            build.launcher_program(&launcher)?
        }
        EntryPoint::Main => build.program(program.module)?,
    })
}

/// The program that runs the examples of files of the user.
pub(crate) struct Tests {
    pub(crate) program: Vec<u8>,
    /// The regions of the files, whose marks the program has, before it runs.
    /// They are empty if the coverage was not asked for.
    pub(crate) coverage: Coverage,
}

/// The program that runs the `_examples` functions of each of `user_files`,
/// which are in `build`, with the coverage marks if `coverage`. When the marks do
/// not compile, the program has none, and the coverage says why.
pub(crate) fn tests_program(
    build: &WebAssemblyBuild,
    user_files: &[Utf8PathBuf],
    coverage: bool,
) -> Result<Tests, SgleamError> {
    let modules = user_modules(user_files, build.built())?;
    let launcher = tests_launcher(build.built(), &modules)?;
    if !coverage {
        return Ok(Tests {
            program: build.launcher_program(&launcher)?,
            coverage: Ok(vec![]),
        });
    }
    let (sources, files): (Vec<_>, Vec<_>) = coverage::mark_modules(&modules)?
        .into_iter()
        .map(|(name, source, file)| ((name, source), file))
        .unzip();
    match build.marked_program(&launcher, &sources) {
        Ok(program) => Ok(Tests {
            program,
            coverage: Ok(files),
        }),
        Err(err) => {
            // The error names the rewritten source, which the user never
            // wrote, so only the log has it.
            tracing::debug!("coverage compile: {err:?}");
            Ok(Tests {
                program: build.launcher_program(&launcher)?,
                coverage: Err(SgleamError::CoverageCompile),
            })
        }
    }
}

/// What `tests_launcher` imports of the library.
pub(crate) const TESTS_IMPORTS: &str = "import sgleam/internal/tests
import sgleam/internal/wasi
";

/// What `smain_launcher` imports of the libraries for any `smain`. See also
/// `Display::import`.
pub(crate) const SMAIN_IMPORTS: &str = "import gleam/string
import sgleam/env
import sgleam/internal/wasi
";

/// The source of the launcher that runs the `examples` of `modules`, which are of
/// `built`, with `tests.run`, and exits with 1 when one does not pass.
fn tests_launcher(built: &Built, modules: &[(&Utf8Path, &Module)]) -> Result<String, SgleamError> {
    let mut imports = String::new();
    let mut tests = String::new();
    // Numbered, as two modules in different directories can have one name.
    for (n, (path, module)) in modules.iter().enumerate() {
        swriteln!(&mut imports, "import {} as m{n}", module.name);
        for (name, function) in examples(module, path)? {
            // The launcher calls every one of them, so it would not support the
            // target either, and the program would have no `main` to run.
            if !function.implementations.supports(TARGET) {
                let program = Program {
                    modules: built.modules(),
                    module,
                    path,
                };
                return Err(not_supported(program, function));
            }
            // A test gives back what its last check gave, which `tests.run` does
            // not take.
            swriteln!(
                &mut tests,
                "    #(\"{module}.gleam\", \"{name}\", fn() {{\n      let _ = m{n}.{name}()\n      Nil\n    }}),",
                module = module.name
            );
        }
    }
    Ok(format!(
        "{TESTS_IMPORTS}{imports}\n\
         pub fn main() {{\n  case tests.run([\n{tests}  ]) {{\n    \
         True -> Nil\n    False -> wasi.exit(1)\n  }}\n}}\n"
    ))
}

/// The argument, as a Gleam expression, that the launcher passes to an
/// `smain` of `kind`. The program reads stdin and the env from WASI when it
/// starts.
fn smain_argument(kind: SmainKind) -> &'static str {
    match kind {
        SmainKind::NoArgument => "",
        SmainKind::Stdin => "string.join(wasi.stdin_lines(), \"\\n\")",
        SmainKind::StdinLines => "wasi.stdin_lines()",
        SmainKind::Env => "env.from_host()",
    }
}

/// The source of the launcher for `program`, which passes `argument` to its
/// `smain`. The type of the result picks how it shows, and a world or an
/// animation runs.
fn smain_launcher(program: Program, argument: &str) -> String {
    let module = program.module;
    let smain = get_function(module, SMAIN).expect("a module with smain");
    let call = format!("program.smain({argument})");
    let type_ = &smain.return_type;
    let mut import = "";
    let show = if type_.is_string() {
        format!("wasi.println({call})")
    } else if type_.is_nil() {
        call
    } else if let Some(display) = Display::of(type_) {
        import = display.import();
        display.show(&call)
    } else {
        format!("wasi.println(string.inspect({call}))")
    };
    // The alias keeps a module of the user's named `string` or `env` apart from
    // the modules of the launcher.
    format!(
        "{SMAIN_IMPORTS}{import}\
         import {} as program\n\npub fn main() {{\n  {show}\n}}\n",
        module.name
    )
}

/// A type whose values show other than as their text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Display {
    Image,
    World,
    Animation,
    MultiWorld,
}

impl Display {
    pub(crate) fn of(type_: &Type) -> Option<Display> {
        let (module, name) = type_.named_type_name()?;
        match (module.as_str(), name.as_str()) {
            ("sgleam/image", "Image") => Some(Display::Image),
            ("sgleam/world", "World") => Some(Display::World),
            ("sgleam/world", "Animation") => Some(Display::Animation),
            ("sgleam/mworld", "MultiWorld") => Some(Display::MultiWorld),
            _ => None,
        }
    }

    /// The expression that shows the value of `call`, or runs it.
    pub(crate) fn show(self, call: &str) -> String {
        let function = match self {
            Display::Image => "display.print_image",
            Display::World => "world.run",
            Display::Animation => "world.run_animation",
            Display::MultiWorld => "mworld.run",
        };
        format!("{function}({call})")
    }

    /// Returns `true` if the value has the screen until the user ends it,
    /// `false` otherwise.
    pub(crate) fn takes_screen(self) -> bool {
        match self {
            Display::Image => false,
            Display::World | Display::Animation | Display::MultiWorld => true,
        }
    }

    /// The line that imports what `show` calls.
    pub(crate) fn import(self) -> &'static str {
        match self {
            Display::Image => "import sgleam/internal/display\n",
            Display::World | Display::Animation => "import sgleam/world\n",
            Display::MultiWorld => "import sgleam/mworld\n",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// If `program` calls the function of the host that keeps a mark.
    fn has_marks(program: &[u8]) -> bool {
        let name = b"coverage_hit";
        program.windows(name.len()).any(|window| window == name)
    }

    #[test]
    fn only_a_program_with_coverage_has_marks() {
        let source = "pub fn a_examples() { assert f() == 1 }\nfn f() { 1 }";
        let build = WebAssemblyBuild::of_source("a.gleam", source, true).expect("compile");
        let user_files = ["a.gleam".into()];
        for coverage in [true, false] {
            let tests = tests_program(&build, &user_files, coverage).expect("the program");
            assert_eq!(has_marks(&tests.program), coverage);
            let files = tests.coverage.expect("the marks compile");
            assert_eq!(!files.is_empty(), coverage);
        }
    }
}
