//! The prompt of sgleam: the shell of srepl, with its `:` commands, over a repl
//! that knows none of them.

use std::io;
use std::time::Duration;

use srepl::shell::{self, Refused, format_duration};
pub use srepl::shell::{Arg, Command, Completion, Enter, Outcome, Status};

use crate::{
    engine::Engine,
    error::SgleamError,
    input,
    repl::{Failed, Repl},
};

pub type Shell<E> = shell::Shell<Repl<E>>;

pub fn welcome_message() -> String {
    format!(
        "Welcome to {}.\nType ctrl-d or \":quit\" to exit.\n",
        crate::version()
    )
}

/// A shell with the commands that every prompt has. A prompt adds its own.
pub fn new_shell<E: Engine>(repl: Repl<E>) -> Shell<E> {
    let mut shell = Shell::new(repl);
    shell.add(time());
    shell
}

/// Runs an input, which is Gleam or a command. What a command says goes to
/// stdout, also when it is refused, as what the repl says of the Gleam does.
pub fn run<E: Engine>(shell: &mut Shell<E>, input: &str) -> Result<Status, SgleamError> {
    shell
        .run(input, &mut io::stdout(), &mut io::stdout())
        .map_err(SgleamError::OutputNotWritten)
}

/// What an input that failed does to the session. One whose output no one can
/// see ends it.
fn failed<E: Engine>(repl: &Repl<E>) -> Outcome {
    if repl.output_failed() {
        Outcome::Exit(1)
    } else {
        Outcome::Failed
    }
}

/// In the place of the `:time` of srepl, which also runs a definition: it takes
/// no time, so this one refuses it.
fn time<E: Engine>() -> Command<Repl<E>> {
    Command {
        name: ":time",
        arg: Arg::Code,
        help: "Run one or more expressions and show how long they took",
        action: Box::new(|repl, code, out| {
            crate::host::clear_interrupt();
            Ok(match repl.run_timed(code) {
                Ok(elapsed) => {
                    *out += &format!("Time: {}\n", format_duration(elapsed));
                    Outcome::Ran(elapsed)
                }
                Err(Failed) => failed(repl),
            })
        }),
    }
}

/// `:debug`, which shows the code that an input becomes.
pub fn debug<E: Engine>() -> Command<Repl<E>> {
    Command {
        name: ":debug",
        arg: Arg::None,
        help: "Toggle debug mode",
        action: Box::new(|repl, _, out| {
            let on = repl.toggle_debug();
            *out += &format!("Debug mode {}.\n", if on { "on" } else { "off" });
            Ok(Outcome::Ran(Duration::ZERO))
        }),
    }
}

/// The keywords that are the whole of what they say: `todo` on its own, `Ok`
/// with what it wraps stuck to it.
const KEYWORDS: &[&str] = &["Error", "False", "Nil", "Ok", "True", "fn", "panic", "todo"];

/// The keywords that never end an input, and so the ones the completion hands
/// back with the space already typed, as it does for `:type`.
const KEYWORDS_OPEN: &[&str] = &[
    "as", "assert", "case", "const", "echo", "import", "let", "opaque", "pub", "type", "use",
];

impl<E: Engine> shell::Repl for Repl<E> {
    fn run(&mut self, input: &str) -> Outcome {
        crate::host::clear_interrupt();
        match Repl::run(self, input) {
            // Only the `:time` of srepl reads the time, and sgleam has its own.
            Ok(()) => Outcome::Ran(Duration::ZERO),
            Err(Failed) => failed(self),
        }
    }

    fn type_of(&mut self, expression: &str) -> Result<String, Refused> {
        crate::host::clear_interrupt();
        Repl::type_of(self, expression).map_err(|Failed| Refused)
    }

    fn enter(&mut self, input: &str, cursor: usize) -> Enter {
        input::ready_state(input, cursor)
    }

    /// The names of the repl and the keywords. A keyword that opens something
    /// comes with the space that goes after it.
    fn complete(&mut self, input: &str, cursor: usize) -> Completion {
        let mut names = self.completions();
        names.extend(KEYWORDS.iter().map(|s| s.to_string()));
        names.extend(KEYWORDS_OPEN.iter().map(|s| format!("{s} ")));
        names.sort();
        names.dedup();
        let (start, candidates) = input::complete(&names, input, cursor);
        if candidates.is_empty() {
            return Completion::Nothing;
        }
        Completion::Candidates {
            start,
            names: candidates.into_iter().map(String::from).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gleam::WebAssemblyBuild;
    use crate::host::HostOptions;
    use crate::webassembly::{Io, WebAssemblyEngine, new_repl};

    fn new_shell() -> Shell<WebAssemblyEngine> {
        let build = WebAssemblyBuild::empty().expect("compile the library");
        let repl = new_repl(build, HostOptions::default(), Io::std()).expect("start the engine");
        let mut shell = super::new_shell(repl);
        shell.add(debug());
        shell
    }

    /// What Enter does at the `|` of `marked`.
    fn enter(shell: &mut Shell<WebAssemblyEngine>, marked: &str) -> Enter {
        let (above, below) = marked.split_once('|').expect("the cursor is a `|`");
        shell.enter(&format!("{above}{below}"), above.len())
    }

    /// What Tab offers at the end of `input`.
    fn tab(shell: &mut Shell<WebAssemblyEngine>, input: &str) -> Completion {
        shell.complete(input, input.len())
    }

    fn candidates(start: usize, names: &[&str]) -> Completion {
        Completion::Candidates {
            start,
            names: names.iter().map(|name| name.to_string()).collect(),
        }
    }

    #[test]
    fn a_command_that_carries_no_gleam_is_run_as_it_stands() {
        let mut shell = new_shell();
        for input in [
            ":quit|",
            ":typ x|",
            ":type|",
            ":quit now|",
            ":debug off|",
            ":theme {|",
        ] {
            assert_eq!(enter(&mut shell, input), Enter::Run, "{input:?}");
        }
    }

    #[test]
    fn a_command_that_carries_gleam_is_answered_for_what_it_carries() {
        let mut shell = new_shell();
        assert_eq!(enter(&mut shell, ":type case x {|"), Enter::Open(2));
        assert_eq!(enter(&mut shell, ":time case x {|"), Enter::Open(2));
        assert_eq!(enter(&mut shell, ":type 1 +\n|"), Enter::Run);
        // The cursor is in `:type`, not in the Gleam, so there is no line
        // being opened inside the expression: it answers the way it does from
        // the end.
        assert_eq!(enter(&mut shell, ":ty|pe case x {"), Enter::Open(2));
        assert_eq!(enter(&mut shell, "|:type 1 + 1"), Enter::Run);
    }

    #[test]
    fn a_command_is_offered_only_at_the_start_of_the_input() {
        let mut shell = new_shell();
        assert_eq!(tab(&mut shell, ":t"), candidates(0, &[":time ", ":type "]));
        assert_eq!(tab(&mut shell, " :de"), candidates(1, &[":debug"]));
        assert_eq!(tab(&mut shell, "1 + :ty"), Completion::Nothing);
    }

    #[test]
    fn a_keyword_that_cannot_stand_alone_comes_with_a_space() {
        let mut shell = new_shell();
        assert_eq!(tab(&mut shell, "imp"), candidates(0, &["import "]));
        assert_eq!(tab(&mut shell, ":type cas"), candidates(6, &["case "]));
        // After `Ok` comes a `(`, and after `todo` comes nothing.
        assert_eq!(tab(&mut shell, "Ok"), candidates(0, &["Ok"]));
        assert_eq!(tab(&mut shell, "x = tod"), candidates(4, &["todo"]));
    }
}
