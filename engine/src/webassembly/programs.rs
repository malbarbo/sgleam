//! The programs of a runtime, which a stack overflow names by their modules.

use std::cell::LazyCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

use gleam_core::webassembly::LinesError;
use srepl::runtime::Frame;
use wasmparser::{BinaryReader, FunctionBody, Name, NameSectionReader, Parser, Payload, TypeRef};

use super::engine::CallSites;
use super::repl_files::ReplFiles;
use super::session::cannot_run;
use super::stack_overflow::{Call, StackOverflow};
use crate::error::SgleamError;

/// How many calls of a stack overflow it keeps. A cycle of n calls shows in 2n
/// of them.
const MAX_CALLS: usize = 100;

type CallSitesResult = Result<Option<CallSites>, LinesError>;

/// The calls in the code of a program, read when they are first asked for.
type LazyCallSites = LazyCell<CallSitesResult, Box<dyn FnOnce() -> CallSitesResult>>;

/// The calls in the code of each program, by the name of its module. They are
/// read at the first stack overflow that has a call of the program.
#[derive(Default)]
pub(super) struct Programs(HashMap<Option<String>, LazyCallSites>);

impl Programs {
    /// Adds `program`, whose module has a name that no other has, and returns
    /// the name.
    pub(super) fn add(&mut self, program: &[u8]) -> Result<Option<String>, SgleamError> {
        let name = module_name(program);
        match self.0.entry(name.clone()) {
            Entry::Occupied(entry) => Err(cannot_run(&match entry.key() {
                Some(name) => format!("two programs have the module `{name}`"),
                None => "two programs have a module without a name".into(),
            })),
            Entry::Vacant(entry) => {
                let program = program.to_vec();
                entry.insert(LazyCell::new(Box::new(move || CallSites::of(&program))));
                Ok(name)
            }
        }
    }

    /// Forgets the program whose module has `name`, which no later one can
    /// call.
    pub(super) fn remove(&mut self, name: &Option<String>) {
        self.0.remove(name);
    }

    /// The stack overflow with `frames`, the last call first, and with `files`
    /// as the ones of the REPL. The function called last made no call that is
    /// known.
    pub(super) fn overflow(
        &self,
        frames: &[Frame],
        files: &ReplFiles,
    ) -> Result<StackOverflow, &LinesError> {
        let mut calls = Vec::new();
        for (callee, caller) in frames.iter().zip(frames.iter().skip(1)) {
            // On the page, calls of the engine can come before the ones of the
            // program.
            if calls.len() == MAX_CALLS {
                break;
            }
            calls.extend(self.call(caller, callee, files)?);
        }
        Ok(StackOverflow(calls))
    }

    fn call(
        &self,
        caller: &Frame,
        callee: &Frame,
        files: &ReplFiles,
    ) -> Result<Option<Call>, &LinesError> {
        let Some(program) = self.0.get(&caller.module) else {
            return Ok(None);
        };
        let Some(call_sites) = program.as_ref()? else {
            return Ok(None);
        };
        Ok(call_sites.call(caller, callee, files))
    }
}

/// The name of the module of `program`, or `None` when it does not have one. A
/// program that can not be read does not run, and the runtime says why.
fn module_name(program: &[u8]) -> Option<String> {
    Parser::new(0)
        .parse_all(program)
        .map_while(Result::ok)
        .filter_map(|payload| match payload {
            Payload::CustomSection(section) if section.name() == "name" => {
                let reader = BinaryReader::new(section.data(), section.data_offset());
                NameSectionReader::new(reader)
                    .map_while(Result::ok)
                    .find_map(|name| match name {
                        Name::Module { name, .. } => Some(name.to_string()),
                        _ => None,
                    })
            }
            _ => None,
        })
        .next()
}

/// The body of each function of `program`, with the index of the function. The
/// imported ones, which have no body, come first in the count.
pub(super) fn bodies(program: &[u8]) -> wasmparser::Result<Vec<(u32, FunctionBody<'_>)>> {
    let mut bodies = vec![];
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
                bodies.push((index, code));
                index += 1;
            }
            _ => {}
        }
    }
    Ok(bodies)
}
