//! The engine of a REPL on WebAssembly. Each run is a program of its own, with
//! the code of every module that it reaches, except the functions of `SHARED`,
//! which it calls in the first program. It reads the values of the earlier
//! inputs from the programs that computed them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use ecow::EcoString;
use gleam_core::ast::TypedModule;
use gleam_core::build::Module;
use gleam_core::config::{WasmFunction, WebAssemblyConfig};
use gleam_core::webassembly::{self, Once, Place, RuntimeModule, Session as Link, runtime_modules};

use src_span::LineNumbers;

use super::{Io, Program, Session, run_tests};
use crate::coverage::Coverage;
use crate::engine::{Engine, ReplRun};
use crate::error::SgleamError;
use crate::error::show_error;
use crate::gleam::{TARGET, WebAssemblyBuild, get_function, get_module, webassembly_config};
use crate::host::HostOptions;
use crate::repl::{HOOKS, Repl};
use crate::target_support::missing_function;
use crate::{
    program::examples,
    webassembly_program::{Tests, tests_program},
};

/// The functions that only the first program has, each with its module. They call
/// all that prints a value, an `echo`, a failure or a check, which is nearly all
/// of a program that has it.
const SHARED: [(&str, &str); 5] = [
    (HOOKS, "print"),
    (HOOKS, "print_text"),
    (HOOKS, "run"),
    (HOOKS, "show"),
    ("sgleam/internal/check", "run"),
];

/// A REPL that runs on WebAssembly, with the first file of `build`, if any, in
/// its scope.
pub fn new_repl(
    build: WebAssemblyBuild,
    options: HostOptions,
    io: Io,
) -> Result<Repl<WebAssemblyEngine>, SgleamError> {
    open(build, options, io)
}

/// The REPL of the page, with `source` in its scope as the file `path`, after
/// the examples of it run. An example that fails, or a Stop, does not keep the
/// REPL from opening. The coverage of the examples comes with it, empty if
/// `coverage` does not ask for it or if there is nothing to measure.
pub fn new_page_repl(
    path: &str,
    source: &str,
    options: HostOptions,
    coverage: bool,
) -> Result<(Repl<WebAssemblyEngine>, Coverage), SgleamError> {
    let build = if source.trim().is_empty() {
        WebAssemblyBuild::empty()?
    } else {
        WebAssemblyBuild::of_source(path, source, true)?
    };
    let tests = tests_of(&build, coverage);
    // A Stop stays until the next input, so the first program of the session
    // runs before the examples.
    let repl = open(build, options, Io::std())?;
    let (coverage, ran) = match tests {
        Ok(Some(tests)) => run_tests(tests, options),
        Ok(None) => (Ok(vec![]), Ok(0)),
        Err(err) => (Ok(vec![]), Err(err)),
    };
    if let Err(err) = ran {
        show_error(&err);
    }
    Ok((repl, coverage))
}

/// The program of the examples of the file of `build`, or `None` when it has
/// none.
fn tests_of(build: &WebAssemblyBuild, coverage: bool) -> Result<Option<Tests>, SgleamError> {
    let Some((path, module)) = build.built().with_paths().into_iter().next() else {
        return Ok(None);
    };
    if examples(module, path)?.is_empty() {
        return Ok(None);
    }
    let user_files = [path.to_path_buf()];
    tests_program(build, &user_files, coverage).map(Some)
}

/// A REPL with the first file of `build` in its scope.
fn open(
    build: WebAssemblyBuild,
    options: HostOptions,
    io: Io,
) -> Result<Repl<WebAssemblyEngine>, SgleamError> {
    let user_module = build
        .built()
        .first_module()?
        .map(|module| module.name.clone());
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
    /// The functions of `SHARED`.
    shared: Vec<WasmFunction>,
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
        let generator = Generator::new(modules);
        let mut session = Session::new(options, io)?;
        // The `main` of the hooks does nothing. This program has what the ones
        // of the inputs share, so these are all linked in the same way.
        session.load(generator.program(HOOKS, None, Place::First)?)?;
        Ok(WebAssemblyEngine(Rc::new(RefCell::new(State {
            session,
            generator,
        }))))
    }
}

impl Engine for WebAssemblyEngine {
    fn add_modules(&self, modules: Vec<Module>) {
        self.0.borrow_mut().generator.add_modules(modules);
    }

    fn run(&self, module: &str, run: ReplRun) -> Result<Duration, SgleamError> {
        self.0.borrow_mut().run(module, run)
    }

    fn has_value(&self, value: &Once) -> bool {
        self.0.borrow().generator.computed.contains(value)
    }
}

impl State {
    fn run(&mut self, module: &str, run: ReplRun) -> Result<Duration, SgleamError> {
        let ReplRun {
            main,
            files,
            computes,
        } = run;
        let State { session, generator } = self;
        // The files stay with the session also when the program does not run.
        session.add_files(files);
        generator.check_target(module, &main)?;
        let place = Place::Later {
            computed: &generator.computed,
        };
        let program = generator.program(module, computes.as_ref(), place)?;
        // Nothing imports the module of a `main`.
        generator.remove_module(module);
        let elapsed = session.run(program)?;
        generator.computed.extend(computes);
        Ok(elapsed)
    }
}

impl Generator {
    fn new(modules: Vec<Module>) -> Generator {
        let mut generator = Generator {
            config: repl_config(),
            shared: SHARED.map(|(module, name)| function(module, name)).into(),
            runtime: runtime_modules(),
            modules: vec![],
            lines: HashMap::new(),
            computed: vec![],
        };
        generator.add_modules(modules);
        generator
    }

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

    /// Refuses the module `name` when its function `main` reaches a function that the
    /// target does not have, which the generation would only find in the code
    /// that the REPL wrote.
    fn check_target(&self, name: &str, main: &str) -> Result<(), SgleamError> {
        let module = self.module(name);
        let main = get_function(module, main).expect("the main of a program");
        if main.implementations.supports(TARGET) {
            return Ok(());
        }
        Err(SgleamError::InputNotSupported {
            missing: missing_function(&self.modules, module, main),
        })
    }

    /// The program that runs the `main` of the module `name`.
    fn program(
        &self,
        name: &str,
        computes: Option<&Once>,
        place: Place<'_>,
    ) -> Result<Program, SgleamError> {
        let modules: HashMap<EcoString, &TypedModule> = self
            .modules
            .iter()
            .map(|module| (module.name.clone(), &module.ast))
            .collect();
        let module = self.module(name);
        let link = Link {
            place,
            shared: &self.shared,
            computes,
        };
        let wasm = webassembly::module(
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
        })?;
        Ok(Program {
            wasm,
            exports: link.exports().into_iter().map(Into::into).collect(),
        })
    }
}

/// The function `name` of `module`.
fn function(module: &str, name: &str) -> WasmFunction {
    WasmFunction {
        module: module.into(),
        function: name.into(),
    }
}

/// How a program of the REPL behaves: as the one of `sgleam run`, with the
/// places and the names of the session in what it prints. It runs no test, so an
/// `assert` calls nothing.
fn repl_config() -> WebAssemblyConfig {
    WebAssemblyConfig {
        assert: None,
        echo: Some(function(HOOKS, "print")),
        inspect: Some(function(HOOKS, "show")),
        start: Some(function(HOOKS, "start")),
        ..webassembly_config()
    }
}

#[cfg(test)]
mod tests {
    use gleam_core::warning::NullWarningEmitterIO;

    use super::*;
    use crate::gleam::Project;

    /// A program has none of the code that prints, which has about 300 kB.
    #[test]
    fn the_program_of_an_input_is_small() {
        let build = WebAssemblyBuild::empty().expect("a build");
        let (mut project, modules) = build.into_parts();
        let mut generator = Generator::new(modules);
        let inputs = [
            ("", "1 + 2"),
            ("", "[1, 2, 3]"),
            ("import gleam/list", "list.map([1, 2], fn(x) { x + 1 })"),
            // The text of an `Int` needs none of the data of the runtime.
            ("pub type Point { Point(x: Int, y: Int) }", "Point(1, 2)"),
            ("import gleam/int", "int.to_string(10)"),
            ("import sgleam/check", "check.eq(1, 1)"),
        ];
        for (number, (definitions, value)) in inputs.iter().enumerate() {
            let name = format!("input{number}");
            project.write_source(
                &format!("{name}.gleam"),
                &format!(
                    "import sgleam/internal/repl\n{definitions}\n\
                     pub fn main() {{ repl.print_value({value}, []) }}\n"
                ),
            );
            generator.add_modules(compile(&mut project));
            let place = Place::Later { computed: &[] };
            let program = generator.program(&name, None, place).expect("a program");
            let size = program.wasm.len();
            assert!(size <= 14_000, "{value}: {size} bytes");
        }
    }

    fn compile(project: &mut Project) -> Vec<Module> {
        project
            .compile_with_modules(
                Rc::new(NullWarningEmitterIO),
                &mut project.compiled_modules(),
                &mut imbl::HashMap::new(),
            )
            .expect("compiled modules")
    }
}
