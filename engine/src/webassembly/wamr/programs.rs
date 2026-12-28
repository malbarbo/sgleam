//! The programs of a runtime, which a stack overflow names by their modules.

use std::cell::LazyCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

use gleam_core::webassembly::LinesError;
use srepl::runtime::{Frame, Trap};
use wasmparser::{BinaryReader, Name, NameSectionReader, Parser, Payload};

use super::super::repl_files::ReplFiles;
use super::super::stack_overflow::{Call, MAX_FRAMES, StackOverflow};
use super::call_sites::{CallSites, Callee};
use super::cannot_run;
use crate::error::SgleamError;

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

    /// The stack overflow of `trap`, with `files` as the ones of the REPL. The
    /// function called last made no call that is known.
    pub(super) fn overflow(
        &self,
        trap: &Trap,
        files: &ReplFiles,
    ) -> Result<StackOverflow, &LinesError> {
        let frames = trap.frames.iter().take(MAX_FRAMES);
        let mut calls = Vec::new();
        for (callee, caller) in frames.clone().zip(frames.skip(1)) {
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
        let (Some(program), Some(index)) = (self.0.get(&caller.module), caller.index) else {
            return Ok(None);
        };
        let Some(call_sites) = program.as_ref()? else {
            return Ok(None);
        };
        let callee = match callee.index {
            Some(index) if callee.module == caller.module => Callee::Function(index),
            _ => Callee::Foreign,
        };
        Ok(call_sites.call(index, callee, files))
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
