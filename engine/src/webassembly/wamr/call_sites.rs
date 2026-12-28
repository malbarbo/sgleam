//! Finds the line of a call on the stack from the functions alone. The fast
//! interpreter of WAMR runs a code of its own, and its offsets there have no
//! way back to the ones of the module, which `gleam.lines` has.

use std::collections::{HashMap, HashSet};

use gleam_core::webassembly::{Lines, LinesError};
use wasmparser::{Operator, Parser, Payload, TypeRef};

use super::super::repl_files::{Place, ReplFiles};
use super::super::stack_overflow::Call;

/// What a call instruction calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Function(u32),
    /// A function that the program computes.
    Unknown,
}

/// The function that a call put on the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Callee {
    /// A function of the program that made the call.
    Function(u32),
    /// A function of another program, which the program imports or computes.
    Foreign,
}

/// The calls in the body of a function.
#[derive(Default)]
struct Body {
    /// The calls that keep the function on the stack, with their offsets.
    calls: Vec<(u32, Target)>,
    /// The calls that take the function off the stack.
    tail_calls: Vec<Target>,
}

/// The calls in the code of a program, with their lines.
pub(super) struct CallSites {
    bodies: HashMap<u32, Body>,
    /// How many functions the program imports, which are the first ones.
    imports: u32,
    lines: Lines,
}

impl CallSites {
    /// The calls of `program`, or `None` when it does not have their lines.
    pub(super) fn of(program: &[u8]) -> Result<Option<CallSites>, LinesError> {
        let Some(lines) = Lines::of(program)? else {
            return Ok(None);
        };
        let (imports, bodies) = bodies(program)?;
        Ok(Some(CallSites {
            bodies,
            imports,
            lines,
        }))
    }

    /// The call that `caller` made, in `files` or in a file of the user, with `callee` on the stack over it, or
    /// `None` when `caller` is of the runtime, which has no lines.
    pub(super) fn call(&self, caller: u32, callee: Callee, files: &ReplFiles) -> Option<Call> {
        let function = self.lines.functions.get(&caller)?;
        let line = self.line(caller, callee);
        let place = match files.place(&function.file, line.map(|line| line as usize)) {
            Place::File => return Some(Call::new(function, line)),
            Place::Input(place) => place,
            Place::Written(place) => place.into(),
        };
        Some(Call {
            function: function.name.clone(),
            place,
        })
    }

    /// The line where `caller` made the call that has `callee` on the stack
    /// over it, or `None` when more than one line could have made it.
    fn line(&self, caller: u32, callee: Callee) -> Option<u32> {
        let mut lines = self
            .bodies
            .get(&caller)?
            .calls
            .iter()
            .filter(|(_, target)| self.reaches(*target, callee))
            .map(|(offset, _)| self.lines.calls.get(&(caller, *offset)).copied());
        let line = lines.next()??;
        lines.all(|other| other == Some(line)).then_some(line)
    }

    /// Returns `true` if a call of `target` can put `callee` on the stack in
    /// the place of `target`, `false` otherwise. A function leaves its place
    /// to the one that it tail calls.
    fn reaches(&self, target: Target, callee: Callee) -> bool {
        let mut seen = HashSet::new();
        let mut pending = vec![target];
        while let Some(target) = pending.pop() {
            let Target::Function(function) = target else {
                return true;
            };
            let reached = match callee {
                Callee::Function(callee) => callee == function,
                Callee::Foreign => function < self.imports,
            };
            if reached {
                return true;
            }
            if seen.insert(function)
                && let Some(body) = self.bodies.get(&function)
            {
                pending.extend(&body.tail_calls);
            }
        }
        false
    }
}

/// How many functions `program` imports, and the calls of each one that it has,
/// by the index of the function.
fn bodies(program: &[u8]) -> wasmparser::Result<(u32, HashMap<u32, Body>)> {
    let mut bodies = HashMap::new();
    let mut imported = 0;
    let mut index = 0;
    for payload in Parser::new(0).parse_all(program) {
        match payload? {
            Payload::ImportSection(imports) => {
                for import in imports.into_imports() {
                    if let TypeRef::Func(_) | TypeRef::FuncExact(_) = import?.ty {
                        imported += 1;
                    }
                }
                index = imported;
            }
            Payload::CodeSectionEntry(code) => {
                let start = code.range().start;
                let mut body = Body::default();
                let mut operators = code.get_operators_reader()?;
                while !operators.eof() {
                    let (operator, offset) = operators.read_with_offset()?;
                    let offset = (offset - start) as u32;
                    match operator {
                        Operator::Call { function_index } => {
                            body.calls.push((offset, Target::Function(function_index)))
                        }
                        Operator::CallRef { .. } | Operator::CallIndirect { .. } => {
                            body.calls.push((offset, Target::Unknown));
                        }
                        Operator::ReturnCall { function_index } => {
                            body.tail_calls.push(Target::Function(function_index));
                        }
                        Operator::ReturnCallRef { .. } | Operator::ReturnCallIndirect { .. } => {
                            body.tail_calls.push(Target::Unknown);
                        }
                        _ => {}
                    }
                }
                bodies.insert(index, body);
                index += 1;
            }
            _ => {}
        }
    }
    Ok((imported, bodies))
}

#[cfg(test)]
mod tests {
    use super::{CallSites, Callee, LinesError, ReplFiles};

    /// The text of the calls of `stack` in a module with `functions`, whose section
    /// `gleam.lines` gives the name `f` to the function 0 and the line of
    /// each `(offset, line)` of `lines` to its calls.
    fn calls(functions: &str, lines: &[(u8, u8)], stack: &[u32]) -> Vec<String> {
        let sites = sites(functions, lines);
        stack
            .iter()
            .zip(stack.iter().skip(1))
            .filter_map(|(&callee, &caller)| {
                sites.call(caller, Callee::Function(callee), &ReplFiles::default())
            })
            .map(|call| call.to_string())
            .collect()
    }

    /// The calls in a module as the one of `calls`.
    fn sites(functions: &str, lines: &[(u8, u8)]) -> CallSites {
        sites_of(0, functions, lines)
    }

    /// As `sites`, where the function with the lines is `function`.
    fn sites_of(function: u8, functions: &str, lines: &[(u8, u8)]) -> CallSites {
        let lines: String = std::iter::once(format!("\\{:02x}", lines.len()))
            .chain(
                lines
                    .iter()
                    .map(|(offset, line)| format!("\\{function:02x}\\{offset:02x}\\{line:02x}")),
            )
            .collect();
        let program = wat::parse_str(format!(
            r#"(module {functions}
                (@custom "gleam.lines" "\02\01f\0bsrc/m.gleam" "\01\{function:02x}\00\01" "{lines}"))"#
        ))
        .expect("a valid module");
        CallSites::of(&program)
            .expect("a valid section")
            .expect("a module with lines")
    }

    #[test]
    fn the_only_call_of_the_callee_gives_the_line() {
        let functions = "(func (call 1) (call 2)) (func) (func)";
        assert_eq!(
            calls(functions, &[(1, 5), (3, 6)], &[2, 0]),
            ["at f (m.gleam:6)"]
        );
    }

    #[test]
    fn two_calls_on_one_line_give_the_line() {
        let functions = "(func (call 1) (call 1)) (func)";
        assert_eq!(
            calls(functions, &[(1, 5), (3, 5)], &[1, 0]),
            ["at f (m.gleam:5)"]
        );
    }

    #[test]
    fn two_calls_on_two_lines_give_no_line() {
        let functions = "(func (call 1) (call 1)) (func)";
        assert_eq!(
            calls(functions, &[(1, 5), (3, 6)], &[1, 0]),
            ["at f (m.gleam)"]
        );
    }

    #[test]
    fn a_call_with_no_line_gives_no_line() {
        let functions = "(func (call 1) (call 1)) (func)";
        assert_eq!(calls(functions, &[(1, 5)], &[1, 0]), ["at f (m.gleam)"]);
    }

    /// The function 1 tail calls the function 2, through the function 3.
    #[test]
    fn a_call_that_reaches_the_callee_by_tail_calls_counts() {
        let functions = "(func (call 1) (call 2)) (func (return_call 3)) (func)
            (func (return_call 2))";
        assert_eq!(
            calls(functions, &[(1, 5), (3, 6)], &[2, 0]),
            ["at f (m.gleam)"]
        );
        assert_eq!(
            calls(functions, &[(1, 5), (3, 6)], &[3, 0]),
            ["at f (m.gleam:5)"]
        );
    }

    #[test]
    fn an_indirect_tail_call_reaches_every_function() {
        let functions = "(type $t (func)) (func (call 1) (call 2))
            (func (return_call_ref $t (ref.null $t))) (func)";
        assert_eq!(
            calls(functions, &[(1, 5), (3, 6)], &[2, 0]),
            ["at f (m.gleam)"]
        );
    }

    #[test]
    fn an_indirect_call_reaches_every_function() {
        let functions = "(type $t (func)) (func (call_ref $t (ref.null $t)) (call 1)) (func)";
        assert_eq!(
            calls(functions, &[(3, 5), (5, 6)], &[1, 0]),
            ["at f (m.gleam)"]
        );
    }

    #[test]
    fn only_an_indirect_call_reaches_a_function_of_another_program() {
        let functions = "(type $t (func)) (func (call 1) (call_ref $t (ref.null $t))) (func)";
        let call =
            sites(functions, &[(1, 5), (5, 6)]).call(0, Callee::Foreign, &ReplFiles::default());
        assert_eq!(
            call.map(|call| call.to_string()).as_deref(),
            Some("at f (m.gleam:6)")
        );
    }

    #[test]
    fn a_call_of_an_import_reaches_a_function_of_another_program() {
        let functions = r#"(import "repl" "g" (func))
            (func (call 0) (call 2) (call 3)) (func) (func (return_call 0))"#;
        let line = |lines: &[(u8, u8)]| {
            sites_of(1, functions, lines)
                .call(1, Callee::Foreign, &ReplFiles::default())
                .map(|call| call.to_string())
        };
        // The second call reaches only a function of the program.
        assert_eq!(
            line(&[(1, 5), (3, 6), (5, 5)]).as_deref(),
            Some("at f (m.gleam:5)")
        );
        assert_eq!(
            line(&[(1, 5), (3, 6), (5, 7)]).as_deref(),
            Some("at f (m.gleam)")
        );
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
