use std::io::{IsTerminal as _, Write as _};

use camino::Utf8PathBuf;
use ecow::EcoString;
use gleam_core::build::{Origin, Target};
use gleam_core::diagnostic::{Diagnostic, Level};
use termcolor::{BufferWriter, ColorChoice};
use thiserror::Error;

use crate::gleam::{is_builtin_module, relocate_to_user_paths};
use crate::program::SMAIN_SIGNATURES;
use crate::target_support::QualifiedName;

#[derive(Debug, Error)]
pub enum SgleamError {
    #[error("invalid smain signature")]
    InvalidSMain {
        module: EcoString,
        signature: EcoString,
    },

    /// A path the user gave from outside the current directory. The path is
    /// what names the module, so a path from outside gives the module no
    /// name.
    #[error("path is not within the current directory")]
    PathNotInCurrentDir {
        current_dir: Utf8PathBuf,
        path: Utf8PathBuf,
    },

    /// A module to run that has neither `main` nor `smain`. The compiler
    /// reports this too, but its hint names the path inside the project.
    #[error("module does not have a main function")]
    NoMainFunction {
        module: EcoString,
        path: Utf8PathBuf,
    },

    /// A module to run whose `smain` is private, and that has no public
    /// `main`.
    #[error("smain function is private")]
    PrivateSmain { module: EcoString },

    /// A function to run that uses `missing`, which `target` does not have,
    /// or that is `missing` itself. `command` is the one that runs it on the
    /// JavaScript target, when that target has every function.
    #[error("target not supported")]
    TargetNotSupported {
        path: Utf8PathBuf,
        function: QualifiedName,
        missing: QualifiedName,
        target: Target,
        command: Option<&'static str>,
    },

    /// An input of the REPL that uses `missing`, which has no code for the
    /// WebAssembly target.
    #[error("the input does not support the target")]
    InputNotSupported { missing: QualifiedName },

    /// An `_examples` function that takes arguments, which nothing gives to it.
    #[error("examples take arguments")]
    ExamplesWithArguments { path: Utf8PathBuf, name: EcoString },

    /// Command-line arguments for an entry point that can not receive them.
    /// Only `smain(env: Env)` receives them.
    #[error("the entry point does not take arguments")]
    ArgsWithoutEnv { path: Utf8PathBuf, has_smain: bool },

    /// A directory in the place of a module.
    #[error("path is a directory")]
    PathIsADirectory { path: Utf8PathBuf },

    /// A path to run or to test did not become a module. The build turned it
    /// down and said why, or nothing compiled it.
    #[error("not a module")]
    NotAModule { path: Utf8PathBuf },

    /// A display that `-d` names and the terminal does not show, such as
    /// `kitty`.
    #[error("display not supported")]
    DisplayNotSupported { mode: &'static str },

    /// `-d window` in a session where no window opens. `cause` says why, such
    /// as a session with no graphical display. `several_players` is `true`
    /// when `--players` asks for more than one, and the terminal shows one
    /// player only.
    #[error("no window")]
    NoWindow {
        cause: String,
        several_players: bool,
    },

    /// A failure of the Gleam compiler, shown as the diagnostics it carries,
    /// over the paths the user gave and not the ones the project holds.
    #[error("gleam error")]
    Gleam(gleam_core::Error),

    /// A failure of the QuickJS API itself, such as creating the context or
    /// reading a global. An exception from the code it ran is not one of
    /// these. It arrives as `LauncherScript` or `UserProgramFailed`.
    #[error("quickjs error")]
    QuickJs(rquickjs::Error),

    /// An exception from the script that launches the program, raised before
    /// the program is there to report it. Text, and not the exception itself,
    /// as the JS context behind the message is gone by the time anything
    /// prints it.
    #[error("launcher script error")]
    LauncherScript(String),

    /// A JS runtime error, which the JS side already printed.
    #[error("runtime error")]
    UserProgramFailed,

    /// A check that failed, which said so as it ran.
    #[error("tests failed")]
    TestsFailed,

    /// An import of a program for the WebAssembly target that sgleam does not
    /// provide. An `@external` of the user names it.
    #[error("unknown import")]
    UnknownImport { module: String, name: String },

    /// A run stopped by Ctrl-C. The handler installed with the engine only
    /// raises a flag, which QuickJS turns into an exception at the next
    /// statement of whatever was running.
    #[error("interrupted")]
    Interrupted,

    /// A failure to compile the program with the coverage marks, which is a
    /// bug of sgleam, as the program compiled without them.
    #[error("coverage compile error")]
    CoverageCompile,

    /// A failure from outside the language: installing the Ctrl-C handler,
    /// starting the repl reader. Shown as it came, as each already names its
    /// own subject.
    #[error(transparent)]
    Other(Box<dyn std::error::Error>),
}

impl From<gleam_core::Error> for SgleamError {
    fn from(value: gleam_core::Error) -> Self {
        SgleamError::Gleam(value)
    }
}

impl From<rquickjs::Error> for SgleamError {
    fn from(value: rquickjs::Error) -> Self {
        SgleamError::QuickJs(value)
    }
}

/// What to do about `missing`, which the target does not have. `run` is how to
/// run the code on the JavaScript target, if it can. The page has no command.
fn without_target_hint(missing: &QualifiedName, run: Option<String>) -> Option<String> {
    let run = run.filter(|_| !cfg!(target_arch = "wasm32"));
    match (has_assert(missing), run) {
        (true, Some(run)) => Some(format!("Use `assert`, or run it {run}.")),
        (true, None) => Some("Use `assert`.".into()),
        (false, Some(run)) => Some(format!("Run it {run}.")),
        (false, None) => None,
    }
}

/// Returns `true` if an `assert` can take the place of the check `missing`,
/// `false` otherwise. It does not compare the pixels of images.
fn has_assert(missing: &QualifiedName) -> bool {
    missing.module == "sgleam/check" && missing.name != "same"
}

pub fn show_error(err: &SgleamError) {
    let buffer_writer = stderr_buffer_writer();
    let mut buffer = buffer_writer.buffer();

    match err {
        SgleamError::Gleam(err) => write_diagnostics(&mut buffer, &mut err.to_diagnostics()),
        SgleamError::InvalidSMain { module, signature } => error_diagnostic(
            "smain function has an invalid signature",
            format!("`{module}.smain` has the invalid signature `{signature}` and can not be run."),
            // TODO: add an url for more information
            SMAIN_SIGNATURES.iter().fold(
                "Use one of the valid signatures for `smain` function:\n".to_string(),
                |hint, signature| hint + "  " + signature.text + "\n",
            ),
        )
        .write(&mut buffer),

        SgleamError::PathNotInCurrentDir { current_dir, path } => error_diagnostic(
            "path is not within the current directory",
            format!("`{path}` is outside of the current directory `{current_dir}`"),
            "Change the current directory or specify another path.".into(),
        )
        .write(&mut buffer),

        SgleamError::NoMainFunction { module, path } => {
            let mut diags = gleam_core::Error::ModuleDoesNotHaveMainFunction {
                module: module.clone(),
                origin: Origin::Src,
            }
            .to_diagnostics();
            for diag in &mut diags {
                diag.hint = Some(format!("Add a public `main` function to `{path}`."));
            }
            write_diagnostics(&mut buffer, &mut diags);
        }

        SgleamError::PrivateSmain { module } => error_diagnostic(
            "Module does not have a public smain function",
            format!("`{module}` has an smain function, but it is private, so it cannot be run."),
            format!("Make the `smain` function in the `{module}` module public."),
        )
        .write(&mut buffer),

        SgleamError::TargetNotSupported {
            path,
            function,
            missing,
            target,
            command,
        } => {
            let target = target.as_presentable_str();
            let name = &function.name;
            let text = if missing == function {
                format!("`{name}` of `{path}` has no code for the {target} target.")
            } else {
                format!(
                    "`{name}` of `{path}` uses `{}.{}`, which the {target} target does not have.",
                    missing.module, missing.name
                )
            };
            let hint = without_target_hint(missing, command.map(|c| format!("with `{c}`")));
            Diagnostic {
                title: "Target not supported".into(),
                text,
                hint,
                level: Level::Error,
                location: None,
            }
            .write(&mut buffer)
        }

        SgleamError::InputNotSupported { missing } => {
            let function = if is_builtin_module(&missing.module) {
                format!("{}.{}", missing.module, missing.name)
            } else {
                missing.name.to_string()
            };
            Diagnostic {
                title: "Target not supported".into(),
                text: format!(
                    "This input uses `{function}`, which the WebAssembly target does not have."
                ),
                hint: without_target_hint(missing, Some("in `sgleam repl`".into())),
                level: Level::Error,
                location: None,
            }
            .write(&mut buffer)
        }

        SgleamError::ExamplesWithArguments { path, name } => error_diagnostic(
            "Examples take arguments",
            format!("`{name}` of `{path}` takes arguments, so it can not run as an example."),
            "Remove the arguments, or use a name that does not end with `_examples`.".into(),
        )
        .write(&mut buffer),

        SgleamError::ArgsWithoutEnv { path, has_smain } => {
            let (title, text) = if *has_smain {
                (
                    "smain does not take arguments",
                    format!(
                        "The `smain` of `{path}` takes no `Env`, so it can not receive arguments."
                    ),
                )
            } else {
                (
                    "main does not take arguments",
                    format!("`{path}` has `main` and no `smain`, so it can not receive arguments."),
                )
            };
            let hint = "Use `pub fn smain(env: Env)` and read the arguments with `env.args`.";
            error_diagnostic(title, text, hint.into()).write(&mut buffer)
        }

        SgleamError::PathIsADirectory { path } => error_diagnostic(
            "path is a directory",
            format!("`{path}` is a directory, and a module is a file."),
            "Give the path of a `.gleam` file.".into(),
        )
        .write(&mut buffer),

        SgleamError::NotAModule { path } => error_diagnostic(
            "not a module",
            format!("`{path}` was not compiled into a module."),
            "A module is named after the path of its file, which has to be a `.gleam` file \
             under the current directory."
                .into(),
        )
        .write(&mut buffer),

        SgleamError::DisplayNotSupported { mode } => error_diagnostic(
            "display not supported",
            format!("The terminal does not support the `{mode}` display."),
            "Use another value for `-d`, or leave `-d` out so sgleam picks one.".into(),
        )
        .write(&mut buffer),
        SgleamError::UnknownImport { module, name } => error_diagnostic(
            "unknown external function",
            format!(
                "The program imports `{name}` from the module `{module}`, and sgleam does \
                 not provide it."
            ),
            "On the WebAssembly target, an `@external` can only name the functions of \
             `wasi_snapshot_preview1` that sgleam provides."
                .into(),
        )
        .write(&mut buffer),
        SgleamError::NoWindow {
            cause,
            several_players,
        } => error_diagnostic(
            "no window",
            sentence(cause),
            if *several_players {
                "Each player needs a window, so run sgleam in a session with a graphical \
                 display."
            } else {
                "Leave out `-d window` to show the images in the terminal, if the terminal \
                 supports them."
            }
            .into(),
        )
        .write(&mut buffer),
        SgleamError::CoverageCompile => error_diagnostic(
            "coverage failed",
            "sgleam could not compile the program with the marks that measure coverage.".into(),
            "This is a bug in sgleam. Please report it together with the program.".into(),
        )
        .write(&mut buffer),
        SgleamError::Interrupted => {
            writeln!(buffer, "Interrupted.").expect("write to buffer");
        }
        SgleamError::QuickJs(err) => {
            writeln!(buffer, "{err}").expect("write to buffer");
        }
        SgleamError::LauncherScript(message) => {
            writeln!(buffer, "{message}").expect("write to buffer");
        }
        SgleamError::Other(err) => {
            writeln!(buffer, "{err}").expect("write to buffer");
        }
        // The JS runtime already printed it.
        SgleamError::UserProgramFailed | SgleamError::TestsFailed => (),
    };

    flush_buffer(&buffer_writer, &buffer);
}

/// An error of sgleam itself, in the shape the compiler reports its own.
/// Nothing here happened at a place in a file, so there is no location.
/// `text` with a capital letter and one period at the end, for a message
/// of another crate in the text of a diagnostic.
fn sentence(text: &str) -> String {
    let text = text.trim_end().trim_end_matches('.');
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn error_diagnostic(title: &str, text: String, hint: String) -> Diagnostic {
    Diagnostic {
        title: title.into(),
        text,
        hint: Some(hint),
        level: Level::Error,
        location: None,
    }
}

/// Writes the diagnostics to stderr, a blank line apart, each one back on the
/// path the user gave for it.
pub fn show_diagnostics(diags: &mut [Diagnostic]) {
    let buffer_writer = stderr_buffer_writer();
    let mut buffer = buffer_writer.buffer();
    write_diagnostics(&mut buffer, diags);
    flush_buffer(&buffer_writer, &buffer);
}

fn write_diagnostics(buffer: &mut termcolor::Buffer, diags: &mut [Diagnostic]) {
    for diagnostic in diags {
        relocate_to_user_paths(diagnostic);
        diagnostic.write(buffer);
        writeln!(buffer).expect("write newline after a diagnostic");
    }
}

fn flush_buffer(buffer_writer: &BufferWriter, buffer: &termcolor::Buffer) {
    buffer_writer.print(buffer).expect("Write to stderr");
}

pub fn stderr_buffer_writer() -> BufferWriter {
    BufferWriter::stderr(if color_stderr() {
        ColorChoice::Always
    } else {
        ColorChoice::Never
    })
}

/// Whether what goes to stderr takes colour, which a diagnostic asks before
/// it is written.
pub fn color_stderr() -> bool {
    use_color(std::io::stderr().is_terminal())
}

/// Whether what goes to stdout takes colour, which the reader asks before it
/// highlights what the student is typing.
pub fn color_stdout() -> bool {
    use_color(std::io::stdout().is_terminal())
}

/// The one rule, for a stream that is or is not a terminal. A terminal wants
/// colour, and a redirected stream keeps the codes out of the file it is
/// being read into.
///
/// `NO_COLOR` with anything in it keeps them out of every stream, as
/// <https://no-color.org> asks, and it wins over `FORCE_COLOR`: the spec
/// gives way to an option written on the command line, and neither of these
/// is one. `FORCE_COLOR` asks for colour where no terminal is watching, which
/// is how a test reads what a student sees.
fn use_color(is_terminal: bool) -> bool {
    !env_is_set("NO_COLOR") && (env_is_set("FORCE_COLOR") || is_terminal)
}

/// Whether the environment holds `name` with something in it. An empty value
/// is not an answer: no-color.org says so of `NO_COLOR`, and `FORCE_COLOR`
/// reads the same way here.
fn env_is_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}
