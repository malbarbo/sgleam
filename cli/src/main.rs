#[cfg(target_arch = "wasm32")]
compile_error!(
    "The cli crate does not support wasm32. Use `cargo build -p wasm --target wasm32-wasip1` instead."
);

mod config;
mod repl_reader;

/// The name of the program in its help and in its directories for data and
/// config.
const NAME: &str = env!("CARGO_PKG_NAME");

use bpaf::{Bpaf, Parser};
use camino::Utf8PathBuf;
use engine::{
    coverage::{self, Coverage},
    engine::Engine,
    error::{SgleamError, color_stdout, show_error},
    format,
    gleam::{self, UserFiles, WebAssemblyBuild, find_imports},
    host::{DisplayMode, HostOptions, check_display},
    repl::Repl,
    shell::{self, Arg, Command as ShellCommand, Outcome, Status, welcome_message},
    webassembly,
};
use gleam_core::error::{FileIoAction, FileIoCause, FileKind};
use repl_reader::Theme;
use std::{
    cell::{Cell, RefCell},
    num::NonZeroU32,
    rc::Rc,
    time::Duration,
};

fn display_arg() -> impl bpaf::Parser<DisplayMode> {
    bpaf::short('d')
        .long("display")
        .help("Show images in window, kitty, sixel, blocks or none")
        .argument::<String>("MODE")
        .parse(|mode| match mode.as_str() {
            "window" => Ok(DisplayMode::Window),
            "kitty" => Ok(DisplayMode::Kitty),
            "sixel" => Ok(DisplayMode::Sixel),
            "blocks" => Ok(DisplayMode::Blocks),
            "none" => Ok(DisplayMode::None),
            _ => Err("expected window, kitty, sixel, blocks or none"),
        })
        .fallback(DisplayMode::Auto)
}

fn players_arg() -> impl bpaf::Parser<Option<NonZeroU32>> {
    bpaf::long("players")
        .help("Play a multiplayer world with N players")
        .argument::<NonZeroU32>("N")
        .optional()
}

#[derive(Debug, Clone, Bpaf)]
enum Command {
    /// Start interactive REPL (default).
    #[bpaf(command)]
    Repl {
        #[bpaf(external(display_arg))]
        display: DisplayMode,
        /// Suppress welcome message.
        #[bpaf(short)]
        quiet: bool,
        /// File to load before the REPL starts.
        #[bpaf(positional("FILE"))]
        file: Option<String>,
    },
    /// Execute a program.
    #[bpaf(command)]
    Run {
        #[bpaf(external(display_arg))]
        display: DisplayMode,
        #[bpaf(external(players_arg))]
        players: Option<NonZeroU32>,
        /// Gleam file to run.
        #[bpaf(positional("FILE"))]
        file: String,
        /// Arguments for the program.
        #[bpaf(positional("ARG"), many)]
        args: Vec<String>,
    },
    /// Run a program as the engine of a game server, on fd 3 and fd 4.
    #[bpaf(command, hide)]
    Server {
        /// Gleam file to run.
        #[bpaf(positional("FILE"))]
        file: String,
    },
    /// Run tests.
    #[bpaf(command)]
    Test {
        #[bpaf(external(display_arg))]
        display: DisplayMode,
        /// Do not show the code that no example ran.
        #[bpaf(long("no-coverage"))]
        no_coverage: bool,
        /// Gleam files to test.
        #[bpaf(positional("FILE"), some("expected a file to test"))]
        files: Vec<String>,
    },
    /// Format source code (reads stdin if no files given).
    #[bpaf(command)]
    Format {
        /// Check if files are formatted without modifying them.
        #[bpaf(long)]
        check: bool,
        /// Files to format.
        #[bpaf(positional("FILE"), many)]
        files: Vec<String>,
    },
    /// Check source code (compile only).
    #[bpaf(command)]
    Check {
        /// Gleam file to check.
        #[bpaf(positional("FILE"))]
        file: String,
    },
    /// Show help information.
    #[bpaf(command)]
    Help {
        /// Command to show the help of.
        #[bpaf(positional("COMMAND"), optional)]
        command: Option<String>,
    },
}

fn cli() -> bpaf::OptionParser<Option<Command>> {
    let display = display_arg();
    let players = players_arg();
    let file = bpaf::positional::<String>("FILE");
    let args = bpaf::positional::<String>("ARG").many();
    let file_as_run = bpaf::construct!(Command::Run {
        display,
        players,
        file,
        args
    });
    let cmd = bpaf::construct!([command(), file_as_run]).optional();
    bpaf::construct!(cmd)
        .to_options()
        .version(engine::version_short().as_str())
        .descr("The student version of gleam")
}

/// std ignores SIGPIPE before main, which turns a closed pipe into a panic.
#[cfg(unix)]
fn die_on_a_closed_pipe() {
    // SAFETY: SIG_DFL is no handler, so nothing of ours runs at signal time.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

#[cfg(not(unix))]
fn die_on_a_closed_pipe() {}

fn main() {
    die_on_a_closed_pipe();
    engine::panic::add_handler();
    engine::logger::initialise_logger();

    // The program runs on the main thread, where macOS lets a window open. A
    // panic unwinds only in a debug build, and the hook already reported it.
    let failed =
        std::panic::catch_unwind(|| run().inspect_err(show_error).is_err()).unwrap_or(true);

    if failed {
        std::process::exit(1)
    }
}

/// Print what `parser` answers to `args`, which ask it for its help.
fn show_help<T>(parser: bpaf::OptionParser<T>, args: &[&str]) {
    if let Err(err) = parser.run_inner(bpaf::Args::from(args).set_name(NAME)) {
        err.print_message(80);
    }
}

fn run() -> Result<(), SgleamError> {
    // The name of the executable ends in .exe on Windows.
    let args = bpaf::Args::current_args().set_name(NAME);
    let command = match cli().run_inner(args) {
        Ok(command) => command,
        Err(err) => {
            err.print_message(100);
            std::process::exit(err.exit_code())
        }
    };
    let command = command.unwrap_or(Command::Repl {
        display: DisplayMode::Auto,
        file: None,
        quiet: false,
    });

    // Only the tests set it, see `HostOptions::stepped_clock`.
    let stepped_clock = std::env::var_os("SGLEAM_STEPPED_CLOCK").is_some();
    let options = match &command {
        Command::Run {
            display, players, ..
        } => HostOptions {
            display: *display,
            players: *players,
            stepped_clock,
        },
        Command::Server { .. } => HostOptions {
            display: DisplayMode::Session,
            players: None,
            stepped_clock,
        },
        Command::Repl { display, .. } | Command::Test { display, .. } => HostOptions {
            display: *display,
            players: None,
            stepped_clock,
        },
        _ => HostOptions::default(),
    };
    check_display(options)?;

    match command {
        Command::Help { command: None } => {
            show_help(cli(), &["--help"]);
            Ok(())
        }
        // The commands alone, without the shorthand, so that a name that is
        // not a command lists the commands and does not run as a file.
        Command::Help {
            command: Some(name),
        } => {
            show_help(crate::command().to_options(), &[&name, "--help"]);
            Ok(())
        }
        Command::Repl { file, quiet, .. } => {
            let code = run_interactive(quiet, || {
                let build = WebAssemblyBuild::new(&file_to_load(file)?)?;
                webassembly::new_repl(build, options, webassembly::Io::std())
            })?;
            exit_on_failure(code);
            Ok(())
        }
        Command::Run { file, args, .. } => run_file(file, options, &args),
        Command::Server { file } => run_file(file, options, &[]),
        Command::Test {
            files, no_coverage, ..
        } => {
            let user_files = user_modules(files)?;
            let files = find_imports(user_files.clone())?;
            let build = WebAssemblyBuild::for_program(&files)?;
            let (coverage, result) =
                webassembly::run_test(&build, &user_files, options, !no_coverage);
            show_coverage(coverage);
            exit_on_failure(result?);
            Ok(())
        }
        Command::Format { check, files } => {
            let paths = files.into_iter().map(Utf8PathBuf::from).collect();
            Ok(format::run(check, paths)?)
        }
        Command::Check { file } => Ok(gleam::check(&with_imports(file)?)?),
    }
}

/// Exits with the `code` of a program or of a session if it is not 0.
fn exit_on_failure(code: impl Into<i32>) {
    let code = code.into();
    if code != 0 {
        std::process::exit(code);
    }
}

/// Shows the code that no example ran. A run with no files to show, as one that
/// does not compile or that Ctrl-C stops, shows nothing. A coverage that failed is
/// an error of its own, and the exit code comes from the examples alone.
fn show_coverage(coverage: Coverage) {
    match coverage {
        Ok(files) if !files.is_empty() => {
            let not_run = coverage::not_run(&files);
            print!("\n{}", coverage::report(&not_run, color_stdout()));
        }
        Ok(_) => {}
        Err(err) => show_error(&err),
    }
}

/// The file a command names, as a path the module name can come from.
fn user_module(file: String) -> Result<Utf8PathBuf, SgleamError> {
    let path = make_relative_to_current_dir(file.into())?;
    if path.is_dir() {
        return Err(SgleamError::PathIsADirectory { path });
    }
    Ok(path)
}

/// The files that a command names, each as `user_module` gives it.
fn user_modules(files: Vec<String>) -> Result<Vec<Utf8PathBuf>, SgleamError> {
    files.into_iter().map(user_module).collect()
}

/// The file that a command names, with the files that it imports.
fn with_imports(file: String) -> Result<UserFiles, SgleamError> {
    Ok(find_imports(vec![user_module(file)?])?)
}

/// The file that a REPL loads, if any, with the files that it imports.
fn file_to_load(file: Option<String>) -> Result<UserFiles, SgleamError> {
    file.map_or(Ok(UserFiles::default()), with_imports)
}

fn make_relative_to_current_dir(path: Utf8PathBuf) -> Result<Utf8PathBuf, SgleamError> {
    let current_dir = canonicalise(get_current_dir()?)?;
    canonicalise(path.clone())?
        .strip_prefix(&current_dir)
        // Stripping the current directory from itself leaves nothing, which
        // names no file.
        .map(|p| match p.as_str().replace('\\', "/") {
            relative if relative.is_empty() => Utf8PathBuf::from("."),
            relative => Utf8PathBuf::from(relative),
        })
        .map_err(|_| SgleamError::PathNotInCurrentDir { current_dir, path })
}

fn run_file(file: String, options: HostOptions, args: &[String]) -> Result<(), SgleamError> {
    let build = WebAssemblyBuild::for_program(&with_imports(file)?)?;
    exit_on_failure(webassembly::run_main(&build, options, args)?);
    Ok(())
}

fn canonicalise(path: Utf8PathBuf) -> Result<Utf8PathBuf, Box<gleam_core::Error>> {
    path.canonicalize_utf8().map_err(|e| {
        Box::new(gleam_core::Error::FileIo {
            kind: FileKind::File,
            action: FileIoAction::Canonicalise,
            path,
            cause: FileIoCause::std_io(e),
        })
    })
}

fn get_current_dir() -> Result<Utf8PathBuf, Box<gleam_core::Error>> {
    let curr_dir = std::env::current_dir().map_err(|e| gleam_core::Error::FileIo {
        kind: FileKind::Directory,
        action: FileIoAction::Open,
        path: ".".into(),
        cause: FileIoCause::std_io(e),
    })?;
    Utf8PathBuf::from_path_buf(curr_dir.clone())
        .map_err(|_| Box::new(gleam_core::Error::NonUtf8Path { path: curr_dir }))
}

/// Reads and runs the inputs of the user in the REPL that `repl` makes, and
/// returns the exit code.
fn run_interactive<E: Engine + 'static>(
    quiet: bool,
    repl: impl FnOnce() -> Result<Repl<E>, SgleamError>,
) -> Result<i32, SgleamError> {
    let theme = Rc::new(Cell::new(config::load().theme));

    if !quiet {
        print!("{}", welcome_message());
    }

    let mut shell = shell::new_shell(repl()?);
    shell.add(shell::debug());
    shell.add(theme_command(theme.clone()));
    let shell = Rc::new(RefCell::new(shell));

    let mut reader = repl_reader::ReplReader::new(shell.clone(), theme.get())
        .map_err(|e| SgleamError::Other(e.into()))?;
    while let Some(input) = reader.next() {
        let status = shell::run(&mut shell.borrow_mut(), &input)?;
        if let Status::Quit(code) = status {
            return Ok(code);
        }
        reader.set_theme(theme.get());
    }

    Ok(0)
}

/// `:theme`, which shows the theme of the prompt or switches it.
fn theme_command<E: Engine>(theme: Rc<Cell<Theme>>) -> ShellCommand<Repl<E>> {
    ShellCommand {
        name: ":theme",
        arg: Arg::Word("[light|dark]"),
        help: "Show or switch the theme",
        action: Box::new(move |_, name, out| {
            if name.is_empty() {
                *out += &format!("{}\n", theme.get().name());
            } else {
                let Some(chosen) = Theme::parse(name) else {
                    return Err(format!("Unknown theme: {name}. Use 'light' or 'dark'."));
                };
                theme.set(chosen);
                config::save(chosen).map_err(|e| format!("Could not save the theme: {e}"))?;
            }
            Ok(Outcome::Ran(Duration::ZERO))
        }),
    }
}
