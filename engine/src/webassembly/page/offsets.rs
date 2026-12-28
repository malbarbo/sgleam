//! Finds the line of a call on the stack from its offset in the module, which
//! the browser gives.

use std::collections::HashMap;

use gleam_core::webassembly::{Lines, LinesError};
use srepl::runtime::Frame;

use super::super::programs::bodies;
use super::super::repl_files::ReplFiles;
use super::super::stack_overflow::Call;

/// The calls in the code of a program, with their lines.
pub(in crate::webassembly) struct CallSites {
    /// Where the body of each function starts in the program.
    starts: HashMap<u32, usize>,
    lines: Lines,
}

impl CallSites {
    /// The calls of `program`, or `None` when it does not have their lines.
    pub(in crate::webassembly) fn of(program: &[u8]) -> Result<Option<CallSites>, LinesError> {
        let Some(lines) = Lines::of(program)? else {
            return Ok(None);
        };
        Ok(Some(CallSites {
            starts: bodies(program)?
                .into_iter()
                .map(|(index, body)| (index, body.range().start))
                .collect(),
            lines,
        }))
    }

    /// The call that `caller` made, or `None` when `caller` is of the runtime,
    /// which has no lines.
    pub(in crate::webassembly) fn call(
        &self,
        caller: &Frame,
        _callee: &Frame,
        files: &ReplFiles,
    ) -> Option<Call> {
        let index = caller.index?;
        let function = self.lines.functions.get(&index)?;
        Some(Call::new(function, self.line(index, caller.offset), files))
    }

    fn line(&self, index: u32, offset: Option<usize>) -> Option<u32> {
        let offset = offset?.checked_sub(*self.starts.get(&index)?)?;
        let call = (index, u32::try_from(offset).ok()?);
        self.lines.calls.get(&call).copied()
    }
}
