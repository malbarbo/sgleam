//! Finds the line of a call on the stack from its offset in the module, which
//! swasm and the browser give.

use std::collections::HashMap;

use gleam_core::webassembly::{Lines, LinesError};
use srepl::runtime::Frame;

use super::programs::bodies;
use super::repl_files::ReplFiles;
use super::stack_overflow::Call;

/// The calls in the code of a program, with their lines.
pub(super) struct CallSites {
    /// Where the body of each function starts in the program.
    starts: HashMap<u32, usize>,
    lines: Lines,
}

impl CallSites {
    /// The calls of `program`, or `None` when it does not have their lines.
    pub(super) fn of(program: &[u8]) -> Result<Option<CallSites>, LinesError> {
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
    pub(super) fn call(&self, caller: &Frame, files: &ReplFiles) -> Option<Call> {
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

#[cfg(test)]
mod tests {
    use super::{CallSites, Frame, LinesError, ReplFiles};

    /// The call of the function 0 of `program` at `offset`.
    fn call(program: &[u8], offset: Option<usize>) -> Option<String> {
        let sites = CallSites::of(program)
            .expect("a valid section")
            .expect("a module with lines");
        let frame = Frame {
            module: None,
            func: None,
            index: Some(0),
            offset,
        };
        sites
            .call(&frame, &ReplFiles::default())
            .map(|call| call.to_string())
    }

    /// `f` calls the function 1 on the line 5, on the line 6, and where no line
    /// is known.
    #[test]
    fn each_call_has_its_line() {
        let program = wat::parse_str(
            r#"(module (func (call 1) (call 1) (call 1)) (func)
                (@custom "gleam.lines"
                  "\02\01f\0bsrc/m.gleam" "\01\00\00\01" "\02\00\01\05\00\03\06"))"#,
        )
        .expect("a valid module");
        let calls = [0x10, 1, 0x10, 1, 0x10, 1];
        let first = program
            .windows(calls.len())
            .position(|bytes| bytes == calls)
            .expect("the calls");
        let text = |offset| call(&program, offset);
        assert_eq!(text(Some(first)).as_deref(), Some("at f (m.gleam:5)"));
        assert_eq!(text(Some(first + 2)).as_deref(), Some("at f (m.gleam:6)"));
        assert_eq!(text(Some(first + 4)).as_deref(), Some("at f (m.gleam)"));
        assert_eq!(text(None).as_deref(), Some("at f (m.gleam)"));
    }

    #[test]
    fn a_section_with_a_string_index_past_its_strings_is_an_error() {
        let program = wat::parse_str(
            r#"(module (func)
                (@custom "gleam.lines" "\02\01f\0bsrc/m.gleam" "\01\00\05\01" "\00"))"#,
        )
        .expect("a valid module");
        assert!(matches!(
            CallSites::of(&program),
            Err(LinesError::StringIndex(5))
        ));
    }

    #[test]
    fn a_module_without_the_section_has_no_calls() {
        let program = wat::parse_str("(module (func))").expect("a valid module");
        assert!(matches!(CallSites::of(&program), Ok(None)));
    }
}
