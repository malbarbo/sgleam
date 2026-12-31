use std::time::Duration;

use gleam_core::build::Module;
use gleam_core::webassembly::Once;

use crate::error::SgleamError;

/// A module written by the repl.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplFile {
    /// The path of the module as the compiled code names it, such as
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

/// What the repl runs of a module that it wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplRun {
    /// The function that the engine calls.
    pub main: String,
    /// The files that the repl wrote since the last run.
    pub files: Vec<ReplFile>,
    /// The function that this run computes, whose value a later run reads.
    pub computes: Option<Once>,
}

/// What a repl runs on.
pub trait Engine: Clone {
    /// Gives the engine modules that a later run can reach.
    fn add_modules(&self, modules: Vec<Module>);

    /// Runs `module`, which the repl wrote, and returns how long it took.
    fn run(&self, module: &str, run: ReplRun) -> Result<Duration, SgleamError>;

    /// Returns `true` if a run computed `value`, `false` otherwise.
    fn has_value(&self, value: &Once) -> bool;
}
