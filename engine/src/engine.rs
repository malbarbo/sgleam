use std::time::Duration;

use gleam_core::build::{Module, Target};
use gleam_core::webassembly::Once;

use crate::error::SgleamError;
use crate::program::{EntryPoint, SmainKind, SmainResult};

/// A module written by the repl.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplFile {
    /// The path of the module as the compiled JavaScript names it, such as
    /// `src/repl1.gleam`. The runtime uses this path to find `lines`.
    pub path: String,
    /// Where each line of the module came from. `lines[n]` is the input line
    /// behind line `n` of the module, or 0 for a line the repl wrote itself.
    /// The count starts at 1, so `lines[0]` is unused.
    ///
    /// It is how the runtime turns a line of this module back into a line of
    /// the input. For the input `fn f(x) {\n  echo x\n}` written as
    ///
    /// ```text
    /// 1  import gleam/int   the repl
    /// 2  pub fn f(x) {      input line 1
    /// 3  let a = a()        the repl
    /// 4    echo x           input line 2
    /// 5  }                  input line 3
    /// ```
    ///
    /// `lines` is `[0, 0, 1, 0, 2, 3]`.
    pub lines: Vec<u32>,
}

/// The JavaScript the generated code calls into: the `@external` of a
/// generated module names it, and the launcher imports from it.
pub const SGLEAM_FFI: &str = "./sgleam/sgleam_ffi.mjs";

/// The function that an engine calls.
#[derive(Debug, Clone, PartialEq)]
pub enum MainFunction {
    Program(EntryPoint),
    /// The repl's entry point, and the new files it wrote.
    Repl {
        name: String,
        files: Vec<ReplFile>,
        /// The function that this run computes, whose value a later run reads.
        computes: Option<Once>,
    },
}

impl MainFunction {
    pub fn name(&self) -> &str {
        match self {
            MainFunction::Program(entry_point) => entry_point.name(),
            MainFunction::Repl { name, .. } => name,
        }
    }

    /// The name that `try_main` knows this entry point by. It says what the
    /// program is handed, and `try_main` hands it.
    pub fn kind(&self) -> &'static str {
        match self {
            MainFunction::Program(EntryPoint::Main) => "Main",
            MainFunction::Program(EntryPoint::Smain(kind, _)) => match kind {
                SmainKind::NoArgument => "Smain",
                SmainKind::Stdin => "SmainStdin",
                SmainKind::StdinLines => "SmainStdinLines",
                SmainKind::Env => "SmainEnv",
            },
            MainFunction::Repl { .. } => "ReplMain",
        }
    }

    /// How `try_main` prints what the entry point gives back. Only an
    /// `smain` is written to be read that way; the repl prints its own.
    pub fn output(&self) -> &'static str {
        match self {
            MainFunction::Program(EntryPoint::Smain(_, SmainResult::String)) => "AsIs",
            MainFunction::Program(EntryPoint::Smain(_, SmainResult::Other)) => "Value",
            MainFunction::Program(EntryPoint::Main | EntryPoint::Smain(_, SmainResult::Nil))
            | MainFunction::Repl { .. } => "Nothing",
        }
    }
}

pub trait Engine: Clone {
    /// The target of the modules that the engine runs.
    fn target(&self) -> Target;

    /// Gives the engine modules that a later run can reach.
    fn add_modules(&self, modules: Vec<Module>);

    /// Runs `main` of `module`, and returns how long it took.
    fn run_main(&self, module: &str, main: MainFunction) -> Result<Duration, SgleamError>;

    /// Returns `true` if a run computed `value`, `false` otherwise.
    fn has_value(&self, value: &Once) -> bool;
}
