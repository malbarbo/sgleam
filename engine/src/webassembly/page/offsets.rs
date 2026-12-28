//! Finds the line of a call on the stack from its offset in the module, which
//! the browser gives.

use std::collections::HashMap;

use gleam_core::webassembly::{Lines, LinesError};
use srepl::runtime::Frame;
use wasmparser::{Parser, Payload, TypeRef};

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
            starts: starts(program)?,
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

/// Where the body of each function of `program` starts, by the index of the
/// function.
fn starts(program: &[u8]) -> wasmparser::Result<HashMap<u32, usize>> {
    let mut starts = HashMap::new();
    let mut index = 0;
    for payload in Parser::new(0).parse_all(program) {
        match payload? {
            Payload::ImportSection(imports) => {
                for import in imports.into_imports() {
                    if let TypeRef::Func(_) | TypeRef::FuncExact(_) = import?.ty {
                        index += 1;
                    }
                }
            }
            Payload::CodeSectionEntry(code) => {
                starts.insert(index, code.range().start);
                index += 1;
            }
            _ => {}
        }
    }
    Ok(starts)
}
