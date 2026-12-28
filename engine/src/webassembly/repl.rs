//! The engine of a REPL on WebAssembly. Each run is a program of its own, with
//! the code of every module that it reaches, and reads the values of the
//! earlier inputs from the programs that computed them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use camino::Utf8PathBuf;
use ecow::EcoString;
use gleam_core::ast::TypedModule;
use gleam_core::build::{Module, Target};
use gleam_core::config::{WasmFunction, WebAssemblyConfig};
use gleam_core::webassembly::{
    self, FailureTag, Once, RuntimeModule, Session as Link, runtime_modules,
};

use src_span::LineNumbers;

use super::{Io, Program, Session};
use crate::engine::{Engine, MainFunction, ReplFile};
use crate::error::SgleamError;
use crate::gleam::{WebAssemblyBuild, get_function, get_module, webassembly_config};
use crate::host::HostOptions;
use crate::repl::{HOOKS, Repl};
use crate::target_support::missing_function;

/// The name of the tag of a failure, among the exports of a session.
const FAILURE_TAG: &str = "failure";

/// A REPL that runs on WebAssembly, with the first of `paths`, which imports
/// the rest, in its scope.
pub fn new_repl(
    paths: &[Utf8PathBuf],
    options: HostOptions,
    io: Io,
) -> Result<Repl<WebAssemblyEngine>, SgleamError> {
    let build = WebAssemblyBuild::new(paths)?;
    let user_module = match build.built().files().next() {
        Some((path, None)) => return Err(SgleamError::NotAModule { path: path.into() }),
        first => first.and_then(|(_, module)| module.map(|module| module.name.clone())),
    };
    let (project, mut modules) = build.into_parts();
    let position = modules
        .iter()
        .position(|module| Some(&module.name) == user_module.as_ref());
    let user_module = position.map(|position| modules.swap_remove(position));
    let engine = WebAssemblyEngine::new(modules, options, io)?;
    let repl = Repl::new(project, user_module.as_ref(), engine.clone());
    engine.add_modules(user_module.into_iter().collect());
    Ok(repl)
}

/// Runs what a REPL compiles for the WebAssembly target. A clone is the same
/// engine.
#[derive(Clone)]
pub struct WebAssemblyEngine(Rc<RefCell<State>>);

struct State {
    session: Session,
    generator: Generator,
}

/// What the generation of a program needs.
struct Generator {
    config: WebAssemblyConfig,
    runtime: Vec<RuntimeModule>,
    /// Every module that a program can reach, of the stdlib and of the library
    /// of sgleam too.
    modules: Vec<Module>,
    /// The lines of each of `modules`, by its name.
    lines: HashMap<EcoString, LineNumbers>,
    /// The functions whose value a program computed.
    computed: Vec<Once>,
}

impl WebAssemblyEngine {
    /// An engine where a program can reach `modules`, which have the stdlib and
    /// the library of sgleam.
    pub fn new(
        modules: Vec<Module>,
        options: HostOptions,
        io: Io,
    ) -> Result<WebAssemblyEngine, SgleamError> {
        let mut generator = Generator {
            config: repl_config(),
            runtime: runtime_modules(),
            modules: vec![],
            lines: HashMap::new(),
            computed: vec![],
        };
        generator.add_modules(modules);
        let mut session = Session::new(options, io)?;
        // The `main` of the hooks does nothing. This program has the tag, so the ones of the inputs are all
        // linked in the same way.
        session.run(Program {
            wasm: generator.program(HOOKS, None, FailureTag::Defined)?,
            exports: vec![FAILURE_TAG.into()],
        })?;
        Ok(WebAssemblyEngine(Rc::new(RefCell::new(State {
            session,
            generator,
        }))))
    }
}

impl Engine for WebAssemblyEngine {
    fn target(&self) -> Target {
        Target::WebAssembly
    }

    fn add_modules(&self, modules: Vec<Module>) {
        self.0.borrow_mut().generator.add_modules(modules);
    }

    fn run_main(&self, module: &str, main: MainFunction) -> Result<Duration, SgleamError> {
        let (files, computes) = match main {
            MainFunction::Repl {
                files, computes, ..
            } => (files, computes),
            MainFunction::Program(_) => (vec![], None),
        };
        self.0.borrow_mut().run(module, files, computes)
    }

    fn has_value(&self, value: &Once) -> bool {
        self.0.borrow().generator.computed.contains(value)
    }
}

impl State {
    fn run(
        &mut self,
        module: &str,
        files: Vec<ReplFile>,
        computes: Option<Once>,
    ) -> Result<Duration, SgleamError> {
        let State { session, generator } = self;
        // The files stay with the session also when the program does not run.
        session.add_files(files);
        generator.check_target(module)?;
        let wasm = generator.program(module, computes.as_ref(), FailureTag::Imported)?;
        // Nothing imports the module of a `main`.
        generator.remove_module(module);
        let elapsed = session.run(Program {
            wasm,
            exports: computes.iter().map(|once| once.name().into()).collect(),
        })?;
        generator.computed.extend(computes);
        Ok(elapsed)
    }
}

impl Generator {
    fn add_modules(&mut self, modules: Vec<Module>) {
        for module in modules {
            self.lines
                .insert(module.name.clone(), LineNumbers::new(&module.code));
            match self.modules.iter_mut().find(|m| m.name == module.name) {
                Some(old) => *old = module,
                None => self.modules.push(module),
            }
        }
    }

    fn remove_module(&mut self, name: &str) {
        self.modules.retain(|module| module.name != name);
        self.lines.remove(name);
    }

    fn module(&self, name: &str) -> &Module {
        get_module(&self.modules, name).expect("a module of the engine")
    }

    /// Refuses the module `name` when its `main` reaches a function that the
    /// target does not have, which the generation would only find in the code
    /// that the REPL wrote.
    fn check_target(&self, name: &str) -> Result<(), SgleamError> {
        let module = self.module(name);
        let main = get_function(module, "main").expect("the main of a program");
        if main.implementations.supports(Target::WebAssembly) {
            return Ok(());
        }
        Err(SgleamError::InputNotSupported {
            missing: missing_function(&self.modules, module, main, Target::WebAssembly),
        })
    }

    /// The program that runs the `main` of the module `name`.
    fn program(
        &self,
        name: &str,
        computes: Option<&Once>,
        tag: FailureTag,
    ) -> Result<Vec<u8>, SgleamError> {
        let modules: HashMap<EcoString, &TypedModule> = self
            .modules
            .iter()
            .map(|module| (module.name.clone(), &module.ast))
            .collect();
        let module = self.module(name);
        let link = Link {
            computes,
            computed: &self.computed,
            tag,
        };
        webassembly::module(
            &module.ast,
            &modules,
            &self.lines,
            &self.runtime,
            &self.config,
            Some(&link),
        )
        .map_err(|error| {
            // The location of the error may be in another module.
            let module = error.module().map_or(module, |name| self.module(name));
            SgleamError::Gleam(gleam_core::Error::WebAssembly {
                path: module.input_path.clone(),
                src: module.code.clone(),
                error,
            })
        })
    }
}

/// How a program of the REPL behaves: as the one of `sgleam wasm`, with the
/// places and the names of the session in what it prints.
fn repl_config() -> WebAssemblyConfig {
    let hook = |function: &str| {
        Some(WasmFunction {
            module: HOOKS.into(),
            function: function.into(),
        })
    };
    WebAssemblyConfig {
        echo: hook("print"),
        inspect: hook("show"),
        start: hook("start"),
        ..webassembly_config()
    }
}
