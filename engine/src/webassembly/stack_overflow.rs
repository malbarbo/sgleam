//! What a stack overflow shows.

use std::collections::BTreeSet;
use std::fmt::{self, Display, Formatter};

use gleam_core::webassembly::{LinesError, LinesFunction};

use super::repl_files::{Place, ReplFiles};
use crate::gleam::Project;
use crate::repl::REPL_PATH;

/// The message of a `gleam.lines` section that the compiler wrote wrong.
pub(super) fn invalid_lines(err: &LinesError) -> String {
    format!("invalid gleam.lines section: {err}")
}

/// The name that the compiler gives to each function with no name.
const ANONYMOUS: &str = "<anonymous>";

/// A call on the stack.
#[derive(Clone, Debug)]
pub(super) struct Call {
    function: LinesFunction,
    /// The file, as the user reads it.
    file: String,
    /// The line, when the engine can tell it and the user wrote it.
    line: Option<u32>,
}

impl Call {
    /// A call at `line` of `function`, in `files` or in a file of the user. The
    /// line is `None` when the engine can't tell it.
    pub(super) fn new(function: &LinesFunction, line: Option<u32>, files: &ReplFiles) -> Call {
        let (file, line) = match files.place(&function.file, line.map(|line| line as usize)) {
            Place::Input(line) => (REPL_PATH, Some(line)),
            Place::Written(file) => (file, None),
            Place::File => (Project::user_source_path(&function.file).as_str(), line),
        };
        Call {
            function: function.clone(),
            file: file.to_string(),
            line,
        }
    }

    /// Returns `true` if `other` is a call of the same function, `false`
    /// otherwise. The compiler can write a function many times, so its index does
    /// not tell. The name does, and the line too if the function has no name, as
    /// then all the ones of a file have the same.
    fn same_function(&self, other: &Call) -> bool {
        self.function == other.function
            && (self.function.name != ANONYMOUS || self.line == other.line)
    }
}

impl Display for Call {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write_call(f, self, self.line)
    }
}

/// Writes `call` with `lines` in the place of its line.
fn write_call(
    f: &mut Formatter<'_>,
    call: &Call,
    lines: impl IntoIterator<Item = u32>,
) -> fmt::Result {
    write!(f, "at {} ({}", call.function.name, call.file)?;
    let mut separator = ":";
    for line in lines {
        write!(f, "{separator}{line}")?;
        separator = ", ";
    }
    f.write_str(")")
}

/// The calls on the stack when it ran out, the last one first. There are none
/// when the program does not have their lines.
#[derive(Debug)]
pub(super) struct StackOverflow(pub(super) Vec<Call>);

/// "Stack overflow", followed by the functions of the recursion, each one with
/// the lines of its calls, or by every call when no function repeats.
impl Display for StackOverflow {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("Stack overflow")?;
        if self.0.is_empty() {
            return Ok(());
        }
        match recursion(&self.0) {
            Some(calls) => {
                for function in functions(calls) {
                    write!(f, "\n  {function}")?;
                }
            }
            None => {
                for call in &self.0 {
                    write!(f, "\n  {call}")?;
                }
            }
        }
        f.write_str("\n  ...")
    }
}

/// The calls of the recursion that filled the stack, or `None` when no function
/// repeats. What is between two calls of one function is in a recursion with
/// it. The stack can run out inside a recursion that the one that filled it
/// calls, and that comes first here, so it is the last one.
fn recursion(calls: &[Call]) -> Option<&[Call]> {
    let mut recursion = None;
    let mut rest = calls;
    while !rest.is_empty() {
        let mut last = 0;
        for (at, call) in rest.iter().enumerate() {
            if at > last {
                break;
            }
            let repeated = rest.iter().rposition(|other| other.same_function(call));
            last = last.max(repeated.unwrap_or(at));
        }
        let (group, after) = rest.split_at(last + 1);
        if group.len() > 1 {
            recursion = Some(group);
        }
        rest = after;
    }
    recursion
}

/// A function of the recursion, with the lines of its calls.
struct Recursive<'a> {
    call: &'a Call,
    lines: BTreeSet<u32>,
}

impl Display for Recursive<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write_call(f, self.call, self.lines.iter().copied())
    }
}

/// The functions of the recursion `calls`, in their order, from the one with the
/// smallest text, so what shows does not depend on the call where the stack ran
/// out. The first call is the one that left the recursion, and its function
/// comes again.
fn functions(calls: &[Call]) -> Vec<Recursive<'_>> {
    let mut functions: Vec<Recursive<'_>> = vec![];
    for call in calls.iter().skip(1) {
        match functions
            .iter_mut()
            .find(|function| function.call.same_function(call))
        {
            Some(function) => function.lines.extend(call.line),
            None => functions.push(Recursive {
                call,
                lines: call.line.into_iter().collect(),
            }),
        }
    }
    let first = functions
        .iter()
        .enumerate()
        .min_by_key(|(_, function)| function.to_string())
        .map_or(0, |(first, _)| first);
    functions.rotate_left(first);
    functions
}

#[cfg(test)]
mod tests {
    use super::{Call, LinesFunction, ReplFiles, StackOverflow};

    /// The text of a stack overflow with `calls`, each one a function and a
    /// line, without its first line.
    fn text(calls: &[(&str, u32)]) -> String {
        let calls = calls.iter().map(|&(name, line)| {
            let function = LinesFunction {
                name: name.into(),
                file: "src/m.gleam".into(),
            };
            Call::new(&function, Some(line), &ReplFiles::default())
        });
        let text = StackOverflow(calls.collect()).to_string();
        text.strip_prefix("Stack overflow")
            .expect("the message")
            .into()
    }

    #[test]
    fn no_calls_show_only_the_message() {
        assert_eq!(text(&[]), "");
    }

    #[test]
    fn calls_that_do_not_repeat_all_show() {
        assert_eq!(
            text(&[("h", 3), ("f", 1), ("g", 2)]),
            "\n  at h (m.gleam:3)\n  at f (m.gleam:1)\n  at g (m.gleam:2)\n  ..."
        );
    }

    #[test]
    fn the_calls_before_the_recursion_do_not_show() {
        assert_eq!(
            text(&[("a", 7), ("b", 8), ("f", 1), ("g", 2), ("f", 1), ("g", 2)]),
            "\n  at f (m.gleam:1)\n  at g (m.gleam:2)\n  ..."
        );
    }

    /// The stack can run out deep in a recursion that the other one calls.
    #[test]
    fn a_recursion_that_another_one_calls_does_not_show() {
        let (sum, f) = (("sum", 6), ("f", 12));
        assert_eq!(
            text(&[sum, sum, sum, sum, ("f", 11), f, f]),
            "\n  at f (m.gleam:12)\n  ..."
        );
    }

    #[test]
    fn the_call_that_left_the_recursion_has_no_line() {
        assert_eq!(
            text(&[("to_string", 7), ("f", 3), ("f", 4), ("f", 4)]),
            "\n  at f (m.gleam:4)\n  ..."
        );
    }

    #[test]
    fn a_function_with_no_name_shows_for_each_line() {
        let (a, b, f) = (("<anonymous>", 2), ("<anonymous>", 12), ("f", 5));
        assert_eq!(
            text(&[("<anonymous>", 20), ("g", 30), f, a, f, b, f, a, f, b]),
            "\n  at <anonymous> (m.gleam:12)\n  at <anonymous> (m.gleam:2)\n  at f (m.gleam:5)\n  ..."
        );
    }

    #[test]
    fn a_function_shows_once_with_the_lines_of_its_calls() {
        assert_eq!(
            text(&[("f", 12), ("f", 9), ("f", 12), ("f", 12)]),
            "\n  at f (m.gleam:9, 12)\n  ..."
        );
    }

    /// The last two calls are equal, and say nothing of the others.
    #[test]
    fn a_recursion_with_no_order_shows_each_function() {
        assert_eq!(
            text(&[
                ("f", 1),
                ("g", 5),
                ("f", 2),
                ("f", 1),
                ("g", 5),
                ("f", 1),
                ("f", 1)
            ]),
            "\n  at f (m.gleam:1, 2)\n  at g (m.gleam:5)\n  ..."
        );
    }

    /// In the order of the text, 10 comes before 9.
    #[test]
    fn the_recursion_starts_at_the_function_with_the_smallest_text() {
        let expected = "\n  at f (m.gleam:10)\n  at g (m.gleam:9)\n  ...";
        let (f, g) = (("f", 10), ("g", 9));
        assert_eq!(text(&[f, g, f, g]), expected);
        assert_eq!(text(&[g, f, g, f]), expected);
    }
}
