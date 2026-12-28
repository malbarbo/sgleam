//! What a stack overflow shows, as on the JavaScript target.

use std::fmt::{self, Display, Formatter};

use gleam_core::webassembly::{LinesError, LinesFunction};

use super::repl_files::{Place, ReplFiles};
use crate::gleam::Project;

/// How many frames of a stack overflow an engine keeps. A cycle of n calls
/// shows in 2n of them.
pub(super) const MAX_FRAMES: usize = 100;

/// The message of a `gleam.lines` section that the compiler wrote wrong.
pub(super) fn invalid_lines(err: &LinesError) -> String {
    format!("invalid gleam.lines section: {err}")
}

/// A call on the stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Call {
    pub(super) function: String,
    /// The file and the line, as the user reads them.
    pub(super) place: String,
}

impl Call {
    /// A call at `line` of `function`, in `files` or in a file of the user. The
    /// line is `None` when the engine can't tell it.
    pub(super) fn new(function: &LinesFunction, line: Option<u32>, files: &ReplFiles) -> Call {
        let place = match files.place(&function.file, line.map(|line| line as usize)) {
            Place::Input(place) => place,
            Place::Written(place) => place.into(),
            Place::File => {
                let file = Project::user_source_path(&function.file);
                match line {
                    Some(line) => format!("{file}:{line}"),
                    None => file.to_string(),
                }
            }
        };
        Call {
            function: function.name.clone(),
            place,
        }
    }
}

impl Display for Call {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "at {} ({})", self.function, self.place)
    }
}

/// The calls on the stack when it ran out, the last one first. There are none
/// when the program does not have their lines.
#[derive(Debug)]
pub(super) struct StackOverflow(pub(super) Vec<Call>);

/// "Stack overflow", followed by the calls that repeat.
impl Display for StackOverflow {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("Stack overflow")?;
        if !self.0.is_empty() {
            for call in first_cycle(&self.0) {
                write!(f, "\n  {call}")?;
            }
            f.write_str("\n  ...")?;
        }
        Ok(())
    }
}

/// One round of the cycle that repeats until the end of `calls`, at its
/// smallest rotation, or every call when no cycle repeats twice. This is
/// `first_cycle` of `sgleam_ffi.mjs`.
fn first_cycle(calls: &[Call]) -> Vec<&Call> {
    for start in 0..calls.len() {
        let rest = calls.iter().skip(start);
        for period in 1..=(calls.len() - start) / 2 {
            if rest
                .clone()
                .zip(rest.clone().skip(period))
                .all(|(a, b)| a == b)
            {
                return smallest_rotation(rest.take(period).collect());
            }
        }
    }
    calls.iter().collect()
}

/// The rotation of `round` that comes first in the order of the text, so what
/// shows does not depend on the call where the stack ran out.
fn smallest_rotation(round: Vec<&Call>) -> Vec<&Call> {
    (0..round.len())
        .map(|i| {
            let mut rotation = round.clone();
            rotation.rotate_left(i);
            rotation
        })
        .min_by_key(|rotation| {
            let lines: Vec<String> = rotation.iter().map(|call| call.to_string()).collect();
            lines.join("\n")
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{Call, StackOverflow};

    /// The text of a stack overflow with a call of `f` at each of `lines`.
    fn text(lines: &[u32]) -> String {
        let calls = lines.iter().map(|&line| Call {
            function: "f".into(),
            place: format!("m.gleam:{line}"),
        });
        StackOverflow(calls.collect()).to_string()
    }

    #[test]
    fn no_calls_show_only_the_message() {
        assert_eq!(text(&[]), "Stack overflow");
    }

    #[test]
    fn calls_that_do_not_repeat_all_show() {
        assert_eq!(
            text(&[3, 1, 2]),
            "Stack overflow\n  at f (m.gleam:3)\n  at f (m.gleam:1)\n  at f (m.gleam:2)\n  ..."
        );
    }

    #[test]
    fn the_calls_before_the_cycle_do_not_show() {
        assert_eq!(
            text(&[7, 8, 1, 2, 1, 2, 1]),
            "Stack overflow\n  at f (m.gleam:1)\n  at f (m.gleam:2)\n  ..."
        );
    }

    /// In the order of the text, 10 comes before 9.
    #[test]
    fn the_cycle_starts_at_the_call_with_the_smallest_text() {
        let expected = "Stack overflow\n  at f (m.gleam:10)\n  at f (m.gleam:9)\n  ...";
        assert_eq!(text(&[9, 10, 9, 10]), expected);
        assert_eq!(text(&[10, 9, 10, 9]), expected);
    }
}
