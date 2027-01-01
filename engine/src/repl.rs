use std::{collections::HashSet, fmt::Write, rc::Rc, sync::Arc, time::Duration};

use camino::Utf8PathBuf;
use ecow::EcoString;
use gleam_core::{
    Error,
    ast::{
        AssignName, BitArrayOption, BitArraySize, Constant, Definition, Pattern, Statement,
        TypedAssignment, UntypedAssignment, UntypedExpr, UntypedPattern, UntypedStatement,
    },
    build::Module,
    diagnostic::Diagnostic,
    io::FileSystemWriter as _,
    type_::{self, ModuleInterface, Type, TypeVar, printer::Names},
    warning::VectorWarningEmitterIO,
    webassembly::{Once, OnceValue},
};
use src_span::SrcSpan;

use crate::{
    engine::{Engine, ReplFile, ReplRun},
    error::SgleamError,
    gleam::{
        Project, get_definition_span, get_function, is_private, is_repl_noise, type_to_string,
    },
    parser::{self, ReplItem},
    scope::{Defined, NameEntry, Origin, OwnImport, Scope},
    source::Source,
    swrite, swriteln,
    webassembly_program::Display,
};

/// The path that a diagnostic and a runtime error give for an input.
pub const REPL_PATH: &str = "<repl>";

/// The module of the library that a program of the REPL calls, with its hooks.
pub(crate) const HOOKS: &str = "sgleam/internal/repl";

/// The function that a program runs.
/// The function of a module of the repl that the engine runs.
pub(crate) const MAIN: &str = "main";

/// Why the repl compiled a module. Only a module compiled to run reaches the
/// runtime. A module that answers `:type` never runs, and nothing even names
/// the module that only declares the scope to check an import. That last one
/// uses nothing of the scope either, so an unused-import warning there says
/// nothing and the repl drops it.
#[derive(PartialEq, Eq, Clone, Copy)]
enum Purpose {
    Run,
    Type,
    DeclareScope,
}

/// Which diagnostics reach the screen, after the repl has moved each one back
/// onto the input.
#[derive(PartialEq, Eq)]
enum Show {
    /// Only the ones that landed on the input. One that landed elsewhere is
    /// about text the repl wrote, and the user can do nothing about it.
    OnInputOnly,
    /// The rest as well, but only when none landed on the input. An error
    /// with no place still says something.
    PreferOnInput,
}

/// Why an input did not run.
enum InputError {
    Compile(Error),
    /// The input broke a rule of the repl, in words for a student.
    Repl(String),
}

impl From<Error> for InputError {
    fn from(error: Error) -> InputError {
        InputError::Compile(error)
    }
}

/// The input did not run, and why is already on the screen.
#[derive(Debug)]
pub struct Failed;

/// A definition of the input being run that goes to a module of its own,
/// instead of into every module the repl generates later.
struct Def {
    type_name: Option<String>,
    /// A function, a const, or the constructors of a type.
    value_names: Vec<String>,
    /// What it takes of the input, the attributes above it included.
    span: SrcSpan,
    /// Where `pub` goes. It comes after the attributes, and nothing may come
    /// between the two.
    keyword: u32,
    /// Whether the input left it private, which is what asks for the `pub`.
    /// The definition says so. The text before the keyword is either `pub`,
    /// spaced however the lexer allows, or nothing at all.
    private: bool,
    /// The body of a function, which is where the repl writes its bindings.
    body: Option<Body>,
}

/// Where the repl writes the bindings that a function body reads, and the
/// names already in the body.
struct Body {
    start: u32,
    params: Vec<String>,
}

/// The type of what `function` of `module` gives.
fn return_type(module: &Module, function: &str) -> Arc<Type> {
    get_function(module, function)
        .expect("a function that the repl wrote")
        .return_type
        .clone()
}

/// The type of the first element of a tuple.
fn first_type(tuple: &Type) -> Arc<Type> {
    tuple
        .tuple_types()
        .and_then(|types| types.first().cloned())
        .expect("a tuple that the repl wrote")
}

/// The names the definitions bring in. Their own module must not import
/// them.
fn defined_by(defs: &[Def]) -> Defined {
    Defined {
        types: defs
            .iter()
            .filter_map(|def| def.type_name.clone())
            .collect(),
        values: defs
            .iter()
            .flat_map(|def| def.value_names.clone())
            .collect(),
    }
}

#[derive(Clone)]
pub struct Repl<E: Engine> {
    /// The names the session has in scope, and the modules that hold them.
    scope: Scope,
    project: Project,
    existing_modules: imbl::HashMap<EcoString, ModuleInterface>,
    engine: E,
    // The input and the item being run. Their numbers name the module that
    // holds the compiled code.
    input_number: usize,
    item_number: usize,
    debug: bool,
    had_runtime_error: bool,
    /// Whether a write to stdout failed, so no one sees what the session shows.
    output_failed: bool,
    /// What `:time` reports.
    elapsed: Duration,
    /// Every module that the repl wrote, by path, each one keeping which of its
    /// bytes are a copy of the input. The generation of a program can
    /// fail in one of an earlier input.
    written: imbl::HashMap<Utf8PathBuf, Rc<Source>>,
    /// Every module the repl wrote to run and has not yet handed to the
    /// runtime. A module that ran nothing can still raise later, from one of
    /// its functions.
    pending_files: Vec<ReplFile>,
    // A random suffix on each name, so no name of the user's can collide with
    // them.
    repl_main: String,
    repl_vals: String,
    repl_value: String,
}

impl<E: Engine> Repl<E> {
    pub fn new(project: Project, user_module: Option<&Module>, engine: E) -> Repl<E> {
        let suffix = format!(
            "{:08x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_nanos()
        );
        let mut repl = Repl {
            scope: Scope::default(),
            existing_modules: project.compiled_modules(),
            project,
            engine,
            input_number: 0,
            item_number: 0,
            debug: false,
            had_runtime_error: false,
            output_failed: false,
            elapsed: Duration::ZERO,
            written: imbl::HashMap::new(),
            pending_files: Vec::new(),
            repl_main: format!("repl_main_{suffix}"),
            repl_vals: format!("repl_vals_{suffix}"),
            repl_value: format!("repl_value_{suffix}"),
        };
        if let Some(module) = user_module {
            repl.scope.seed_module(module);
        }
        // One compilation here, so completion has the module interfaces to
        // read.
        repl.skip_taken_names();
        if let Err(error) = repl.run_check(None) {
            repl.show_gleam_error(&error);
        }
        repl
    }

    /// The runtime that runs what the repl writes.
    pub fn engine(&self) -> &E {
        &self.engine
    }

    /// Returns `true` if a write to stdout failed, `false` otherwise.
    pub fn output_failed(&self) -> bool {
        self.output_failed
    }

    /// The completion candidates, in no order: every name in scope, and the
    /// public members of the imported modules, qualified. The shell adds its
    /// own and sorts what comes out.
    pub fn completions(&self) -> Vec<String> {
        let mut result: Vec<String> = self.scope.names().map(String::from).collect();
        for (alias, path) in &self.scope.modules {
            let Some(iface) = self.existing_modules.get(path.as_str()) else {
                continue;
            };
            let values = iface.values.iter().map(|(name, v)| (name, v.publicity));
            let types = iface.types.iter().map(|(name, t)| (name, t.publicity));
            for (member, publicity) in values.chain(types) {
                if publicity.is_importable() {
                    result.push(format!("{alias}.{member}"));
                }
            }
        }
        result
    }

    pub fn run(&mut self, src: &str) -> Result<(), Failed> {
        self.input(|repl| repl.run_source(src))
    }

    /// The expressions of an input, and how long the engine took on them
    /// together. A definition does not run, so there would be nothing to time.
    pub fn run_timed(&mut self, src: &str) -> Result<Duration, Failed> {
        self.input(|repl| {
            let input: Rc<str> = src.into();
            let items = parse(&input).map_err(|error| repl.report(error.into()))?;
            let statements = only_statements(items).map_err(|error| repl.report(error))?;
            repl.run_statements(&input, statements)
        })
    }

    /// The type of one expression, without running it.
    pub fn type_of(&mut self, expr: &str) -> Result<String, Failed> {
        self.input(|repl| {
            repl.guarded(|repl| {
                // A command is an item of the input, not one of its
                // definitions. Item 0 names the module that reads back a
                // `let` of an input with no definitions.
                repl.item_number += 1;
                Self::one_statement(expr)?;
                let input: Rc<str> = expr.into();
                let body = repl.expr_body(&input, SrcSpan::new(0, expr.len() as u32));
                let module = repl.compile_main(&body, Purpose::Type)?;
                let main = get_function(&module, &repl.repl_main).expect("repl main function");
                Ok(type_to_string(&repl.type_names(&module), &main.return_type))
            })
        })
    }

    pub fn toggle_debug(&mut self) -> bool {
        self.debug = !self.debug;
        self.debug
    }

    fn input<T>(&mut self, run: impl FnOnce(&mut Self) -> Result<T, Failed>) -> Result<T, Failed> {
        self.had_runtime_error = false;
        // A failed input still spends its number. The repl never reuses a
        // module name, as the engine still holds the module it loaded under
        // that name.
        self.input_number += 1;
        self.item_number = 0;
        self.skip_taken_names();

        let result = run(self)?;
        if self.had_runtime_error {
            Err(Failed)
        } else {
            Ok(result)
        }
    }

    /// Runs one unit of the input — its definitions, or one of its items —
    /// undoing it if it does not go in. Only a unit that never ran leaves
    /// nothing behind.
    fn guarded<T>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<T, InputError>,
    ) -> Result<T, Failed> {
        // The snapshot copies the names of the session and the text of the
        // modules just written. Engine and project count references internally
        // (Rc), so the clone leaves those shared, which also means it does not
        // roll them back. A module the engine loaded stays loaded, which is
        // fine, as nothing of the session names it anymore.
        let snapshot = (*self).clone();
        let error = match run(self) {
            Ok(result) => return Ok(result),
            Err(error) => error,
        };
        // This prints before the state goes back, as placing a diagnostic on
        // the input needs the modules the repl generated for it.
        let failed = self.report(error);
        *self = snapshot;
        Err(failed)
    }

    /// Says why an input did not run, and hands back the failure that says it
    /// already has.
    fn report(&self, error: InputError) -> Failed {
        match &error {
            InputError::Compile(error) => self.show_gleam_error(error),
            InputError::Repl(message) => println!("{message}"),
        }
        Failed
    }

    /// The definitions and the statements of an input, in the order it writes
    /// them. It stops at the first failure, as the user wrote what comes below
    /// expecting what comes above to have worked.
    fn run_source(&mut self, src: &str) -> Result<(), Failed> {
        // Reading the input changes nothing of the session, so there is
        // nothing to undo when it does not read.
        let input: Rc<str> = src.into();
        let items = parse(&input).map_err(|error| self.report(error.into()))?;
        if let Some(reason) = self.const_refusal(&items) {
            return Err(self.report(InputError::Repl(reason)));
        }

        // The imports go in ahead of everything else, as the compiler checks
        // a definition against the scope, and what its own input imported is
        // part of that scope.
        for (import, span) in imports(&items) {
            self.item_number += 1;
            self.guarded(|repl| repl.run_import(import, &input, span))?;
        }

        // The definitions go in next, in a module of their own, so they can
        // reference each other. All or nothing, which costs nothing, as no
        // item has run yet.
        let defs = defs(&items);
        if !defs.is_empty() {
            self.guarded(|repl| repl.run_defs(&input, &defs))?;
        }

        // Everything but a statement is already in by now.
        let statements = items
            .into_iter()
            .filter_map(|item| match item {
                ReplItem::ReplStatement(statement) => Some(statement),
                ReplItem::ReplDefinition(..) => None,
            })
            .collect();
        self.run_statements(&input, statements)?;

        Ok(())
    }

    /// Runs the statements of an input, one at a time, and adds up what the
    /// engine took on them.
    fn run_statements(
        &mut self,
        input: &Rc<str>,
        statements: Vec<UntypedStatement>,
    ) -> Result<Duration, Failed> {
        let mut elapsed = Duration::ZERO;
        for statement in statements {
            self.item_number += 1;
            self.guarded(|repl| repl.run_statement(input, statement))?;
            elapsed += self.elapsed;
            // Whatever the item did before it raised stays, and its output
            // is already on the screen. `input` turns the flag into the
            // failure.
            if self.had_runtime_error {
                break;
            }
        }
        Ok(elapsed)
    }

    // --- Source generation ---

    /// What the input has in scope, as source: the imports that the scope writes
    /// for the names `code` mentions.
    fn build_source(&self, code: Option<&str>, skip: &Defined, own: Option<&OwnImport>) -> Source {
        let mut src = Source::new();
        self.scope.write_imports(&mut src, code, skip, own);
        src
    }

    // --- Compilation helpers ---

    /// The module of the input itself. The user reads this name back in the
    /// type of a value a later redefinition left behind, so it stays plain.
    fn input_module(&self) -> String {
        format!("repl{}", self.input_number)
    }

    fn module_name(&self) -> String {
        match self.item_number {
            0 => self.input_module(),
            item => format!("{}_{item}", self.input_module()),
        }
    }

    fn write_source(&mut self, module_name: &str, code: &str) -> String {
        let file = format!("{module_name}.gleam");
        if self.debug {
            match crate::format::format_source(code) {
                Ok(formatted) => println!("--- {file} ---\n{formatted}---"),
                Err(_) => println!("--- {file} ---\n{code}\n---"),
            }
        }
        self.project.write_source(&file, code);
        file
    }

    /// Skips a number that a module of the user's already carries.
    /// `repl1.gleam` is a plausible file name, and the repl would write its own
    /// module over it.
    fn skip_taken_names(&mut self) {
        while self.name_taken() {
            self.input_number += 1;
        }
    }

    fn name_taken(&self) -> bool {
        let name = self.input_module();
        let prefix = format!("{name}_");
        let taken = |module: &str| module == name || module.starts_with(prefix.as_str());
        let source = |path: &Utf8PathBuf| {
            path.parent() == Some(Project::source()) && path.file_stem().is_some_and(taken)
        };
        self.project.fs.files().iter().any(source)
            || self
                .project
                .compiled_modules()
                .keys()
                .any(|name| taken(name))
    }

    fn compile(
        &mut self,
        module_name: &str,
        src: Source,
        purpose: Purpose,
    ) -> Result<Module, Error> {
        self.compile_with(vec![], module_name, src, purpose)
    }

    /// Compiles the item's module and the ones in `with`, written ahead of it.
    /// One pass, as a module of `with` names the item's: a `let` and the module
    /// that reads its values.
    fn compile_with(
        &mut self,
        with: Vec<(String, Source)>,
        module_name: &str,
        src: Source,
        purpose: Purpose,
    ) -> Result<Module, Error> {
        let mut paths = Vec::new();
        for (name, src) in with {
            paths.push(self.emit(&name, src, purpose));
        }
        paths.push(self.emit(module_name, src, purpose));

        // The repl collects the warnings instead of printing each one as it
        // comes, so it can move them onto the input like errors.
        let warnings = VectorWarningEmitterIO::new();
        let result = self
            .project
            .compile_with_modules(Rc::new(warnings.clone()), &mut self.existing_modules);

        // The files go as soon as the compiler has them. The next input needs
        // the interface and the module, not the source.
        for path in &paths {
            self.project
                .fs
                .delete_file(path)
                .expect("To delete repl file");
        }

        self.show_diagnostics(
            warnings
                .take()
                .iter()
                .filter(|warning| !(purpose == Purpose::DeclareScope && is_repl_noise(warning)))
                .map(|warning| warning.to_diagnostic())
                .collect(),
            Show::OnInputOnly,
        );

        let mut modules = result?;

        let pos = modules
            .iter()
            .position(|module| module.name == module_name)
            .expect("The repl module");

        let module = modules.swap_remove(pos);
        self.engine.add_modules(modules);
        Ok(module)
    }

    /// Writes one generated module out and keeps what the repl needs of it:
    /// which of its bytes are a copy of the input, so a diagnostic can go back
    /// onto it, and — for a module that will run — the input line behind each
    /// of its lines, which is all the runtime has to name a place with. Only a
    /// module compiled to run, as nothing ever reaches a place in the others,
    /// and loading them would cost the next run a module apiece.
    fn emit(&mut self, module_name: &str, src: Source, purpose: Purpose) -> Utf8PathBuf {
        let file = self.write_source(module_name, src.as_str());
        let path = Project::source_file(&file);
        if purpose == Purpose::Run {
            self.pending_files.push(ReplFile {
                path: Project::source_path(&file).into_string(),
                lines: src.input_lines(),
            });
        }
        self.written.insert(path.clone(), Rc::new(src));
        path
    }

    /// `code` with what it reads of the session written in front of it.
    fn module_source(&self, code: &Source, skip: &Defined) -> Source {
        let mut src = self.build_source(Some(code.as_str()), skip, None);
        src.append(code);
        src
    }

    fn compile_code(
        &mut self,
        module_name: &str,
        code: &Source,
        skip: &Defined,
        purpose: Purpose,
    ) -> Result<Module, Error> {
        let src = self.module_source(code, skip);
        self.compile(module_name, src, purpose)
    }

    fn compile_main(&mut self, body: &Source, purpose: Purpose) -> Result<Module, Error> {
        let mut code = Source::new();
        swrite!(code, "pub fn {}() {{\n", self.repl_main);
        code.write(&self.scope.injections(body.as_str(), &[], &[]));
        code.append(body);
        code.write("\n}\n");
        let module = self.module_name();
        self.compile_code(&module, &code, &Defined::default(), purpose)
    }

    fn show_gleam_error(&self, err: &Error) {
        let mut err = err.clone();
        // The message prints a type in the names of the module that failed,
        // and those names need the scope over them, just as `type_names` adds
        // it.
        if let Error::Type { failed_modules, .. } = &mut err {
            for module in failed_modules.values_mut() {
                self.scope.register_types(&mut module.names);
            }
        }
        self.show_diagnostics(err.to_diagnostics(), Show::PreferOnInput);
    }

    /// The names for printing a type: the names of the module that compiled
    /// it, plus the scope over them. Registering takes the plain name away from
    /// whatever held it, so the plain name lands on the newest definition,
    /// which is where the user expects it.
    fn type_names(&self, module: &Module) -> Names {
        let mut names = module.ast.names.clone();
        self.scope.register_types(&mut names);
        names
    }

    fn show_diagnostics(&self, diags: Vec<Diagnostic>, show: Show) {
        if diags.is_empty() {
            return;
        }

        let mut diags: Vec<_> = diags
            .into_iter()
            .map(|mut diag| {
                let moved = self.move_onto_input(&mut diag);
                (diag, moved)
            })
            .collect();

        // A diagnostic that stayed put is about text the repl wrote. A
        // warning there goes outright, and an error there goes only when
        // another error lands on the input, as an error with no place still
        // says something.
        if show == Show::OnInputOnly || diags.iter().any(|(_, moved)| *moved) {
            diags.retain(|(_, moved)| *moved);
        }
        if diags.is_empty() {
            return;
        }

        // One that stayed put is about a module the user loaded, and the user
        // knows that module by the path they gave for it, which is what
        // printing puts back.
        let mut diags: Vec<Diagnostic> = diags.into_iter().map(|(diag, _)| diag).collect();
        crate::error::show_diagnostics(&mut diags);
    }

    /// Moves `diag` onto the input behind the generated module it points into,
    /// and returns `true` if it pointed into one. Anything else stays where it
    /// is.
    fn move_onto_input(&self, diag: &mut Diagnostic) -> bool {
        let Some(loc) = &mut diag.location else {
            return false;
        };
        let Some(src) = self.written.get(&loc.path) else {
            return false;
        };
        let Some(located) = src.locate(loc.label.span) else {
            return false;
        };

        loc.src = located.input.as_ref().into();
        loc.path = REPL_PATH.into();
        loc.label.span = located.span;
        // An extra label that points at another file stays as it is. One that
        // points at this file stays only while it still says something about
        // the input.
        loc.extra_labels.retain_mut(|extra| {
            if extra.src_info.is_some() {
                return true;
            }
            let Some(extra_located) = src.locate(extra.label.span) else {
                return false;
            };
            // A generated module copies from one input only, and `loc.src`
            // now holds it.
            debug_assert!(Rc::ptr_eq(extra_located.input, located.input));
            extra.label.span = extra_located.span;
            true
        });
        true
    }

    /// One expression, in a block of its own, which keeps a `-` at its start away
    /// from the line before. `run_value` prints its value.
    fn expr_body(&self, input: &Rc<str>, expr: SrcSpan) -> Source {
        let mut body = Source::new();
        body.write("{\n");
        body.copy(input, expr);
        body.write("\n}");
        body
    }

    /// The names the session gives the modules whose values print as a call,
    /// as a Gleam list of `#(short name, name)`. A module keeps its short name
    /// when the short name still means it, and when no name means it.
    fn module_names(&self) -> String {
        let mut names = Vec::new();
        for short in ["color", "fill", "stroke", "style"] {
            let path = format!("sgleam/{short}");
            if self.scope.modules.get(short) == Some(&path) {
                continue;
            }
            if let Some((name, _)) = self.scope.modules.iter().find(|(_, p)| **p == path) {
                names.push(format!("#(\"{short}\", \"{name}\")"));
            }
        }
        format!("[{}]", names.join(", "))
    }

    /// Compiles and runs the module whose `main` is `show`, an
    /// expression that calls `function` of `module`, with the import that it
    /// needs. It has nothing else of the session, so no name in it can clash
    /// with a name the input took.
    fn run_value(
        &mut self,
        module: Module,
        function: &str,
        (import, show): (&str, String),
        computes: Option<Once>,
    ) -> Result<(), InputError> {
        let mut src = Source::new();
        swrite!(
            src,
            "import {from}.{{{function}}} as _\n{import}\n\
             pub fn {MAIN}() {{\n  {show}\n}}\n",
            from = module.name,
        );
        self.engine.add_modules(vec![module]);
        let name = format!("{}_main", self.module_name());
        let module = self.compile(&name, src, Purpose::Run)?;
        self.engine.add_modules(vec![module]);
        self.run_module(&name, computes);
        Ok(())
    }

    /// The import and the expression that show `value`: by `display`, or as text
    /// with the names of the session.
    fn show_value(&self, display: Option<Display>, value: &str) -> (&'static str, String) {
        match display {
            Some(display) => (display.import(), display.show(value)),
            None => (
                "import sgleam/internal/repl\n",
                format!("repl.print_value({value}, {})", self.module_names()),
            ),
        }
    }

    fn run_module(&mut self, module: &str, computes: Option<Once>) {
        let result = self.engine.run(
            module,
            ReplRun {
                files: std::mem::take(&mut self.pending_files),
                computes,
            },
        );
        match result {
            Ok(elapsed) => self.elapsed = elapsed,
            Err(err) => {
                match &err {
                    SgleamError::Gleam(err) => self.show_gleam_error(err),
                    err => crate::error::show_error(err),
                }
                self.had_runtime_error = true;
                self.output_failed = matches!(err, SgleamError::OutputNotWritten(_));
            }
        }
    }

    /// Compiles without a `repl_main`, over the whole scope, which is how the
    /// repl checks an import together with the names it brought.
    fn run_check(&mut self, own: Option<&OwnImport>) -> Result<(), Error> {
        let (module, src) = (
            self.module_name(),
            self.build_source(None, &Defined::default(), own),
        );
        self.compile(&module, src, Purpose::DeclareScope)
            .map(|_| ())
    }

    /// The module that reads back the values that a `let` binds: a function for
    /// each name of `pattern`, which matches it against the value that the run
    /// remembers.
    fn vals_module(&self, from: &str, names: &[String], pattern: &str) -> (String, Source) {
        // The plain name when the input has no definitions to hold it, so the
        // user reaches a value the way they reach a type or a function:
        // `repl1.x()`.
        let plain = self.input_module();
        let module = if self.existing_modules.contains_key(plain.as_str()) {
            format!("{}_vals", self.module_name())
        } else {
            plain
        };
        let vals = &self.repl_vals;
        let reads = self.scope.injections(pattern, names, &[]);
        let mut code = Source::new();
        swriteln!(code, "import {from}.{{{vals}}} as _");
        for name in names {
            swriteln!(
                code,
                "pub fn {name}() {{\n{reads}let assert {pattern} = {vals}().0\n{name}\n}}"
            );
        }
        let defined = Defined {
            values: names.to_vec(),
            ..Defined::default()
        };
        (module, self.module_source(&code, &defined))
    }

    // --- Item handlers ---

    fn run_statement(
        &mut self,
        input: &Rc<str>,
        statement: UntypedStatement,
    ) -> Result<(), InputError> {
        let location = statement.location();

        match statement {
            Statement::Use(_) => Err(InputError::Repl(
                "use statements are not supported outside blocks.".into(),
            )),
            Statement::Expression(_) => self.run_expr(input, location),
            Statement::Assignment(a) => {
                let mut names = vec![];
                assignment_find_names(&a.pattern, &mut names);
                if names.is_empty() {
                    self.run_expr(input, location)
                } else {
                    self.run_assignment(input, &a, &names)
                }
            }
            Statement::Assert(_) => self.run_assert(input, location),
        }
    }

    fn run_expr(&mut self, input: &Rc<str>, expr: SrcSpan) -> Result<(), InputError> {
        let body = self.expr_body(input, expr);
        self.run_body(&body, |repl, type_, value| {
            repl.show_value(Display::of(type_), value)
        })
    }

    fn run_assert(&mut self, input: &Rc<str>, code: SrcSpan) -> Result<(), InputError> {
        let mut body = Source::new();
        body.copy(input, code);
        self.run_body(&body, |_, _, value| ("", value.into()))
    }

    /// Runs `body`. `show` gives the import and the expression that show its value,
    /// from the type of the body and the call that has the value.
    fn run_body(
        &mut self,
        body: &Source,
        show: impl FnOnce(&Self, &Type, &str) -> (&'static str, String),
    ) -> Result<(), InputError> {
        let module = self.compile_main(body, Purpose::Run)?;
        let main = self.repl_main.clone();
        let show = show(self, &return_type(&module, &main), &format!("{main}()"));
        self.run_value(module, &main, show, None)
    }

    /// Binds what the pattern of `assignment` binds. Gleam has no value at module
    /// level, so the session keeps a function that runs the input once and
    /// remembers the value. The input goes in as the user wrote it, but for a name
    /// of the whole value, so it is checked as in a program. The value is read only
    /// once: each use of a value with a type variable of an annotation has a type of
    /// its own, and the compiler generates it at one type.
    fn run_assignment(
        &mut self,
        input: &Rc<str>,
        assignment: &UntypedAssignment,
        names: &[String],
    ) -> Result<(), InputError> {
        let location = assignment.location;
        let pattern = assignment.pattern.location();
        let value = assignment.value.location();
        let vals = &self.repl_vals;

        let mut bind = Source::new();
        // The size of a part of a bit array reads a name too, so the pattern
        // counts.
        let text = &input[location.start as usize..location.end as usize];
        bind.write(&self.scope.injections(text, &[], &[]));
        bind.copy(input, SrcSpan::new(location.start, pattern.end));
        let whole = match &assignment.pattern {
            Pattern::Variable { name, .. } | Pattern::Assign { name, .. } => name.as_str(),
            _ => {
                swrite!(bind, " as {}", self.repl_value);
                &self.repl_value
            }
        };
        if let Some(annotation) = &assignment.annotation {
            bind.write(": ");
            bind.copy(input, annotation.location());
        }
        bind.write(" = ");
        bind.copy(input, value);
        // What a `let assert` writes after the value: `as "message"`.
        if value.end < location.end {
            bind.copy(input, SrcSpan::new(value.end, location.end));
        }
        // The names are for the next inputs, so none of them is unused.
        swrite!(bind, "\nlet _ = #({})\n#({whole})", names.join(", "));

        // The engine remembers what the function gives, under the module's own
        // name. Nothing reuses that name, so no other input can fill it or read
        // it.
        let module = self.module_name();
        let mut code = Source::new();
        swrite!(code, "pub fn {vals}() {{\n");
        code.append(&bind);
        code.write("\n}\n");

        let function: EcoString = vals.into();
        let pattern = &input[pattern.start as usize..pattern.end as usize];
        let (vals_module, vals) = self.vals_module(&module, names, pattern);
        let src = self.module_source(&code, &Defined::default());
        let module = self.compile_with(
            vec![(vals_module.clone(), vals)],
            &module,
            src,
            Purpose::Run,
        )?;
        let typed = user_let(&module, &function);
        let value = Once {
            module: module.name.clone(),
            function: function.clone(),
            value: if is_function(&assignment.value) {
                OnceValue::Function
            } else {
                OnceValue::Computed {
                    location: typed.value.location(),
                }
            },
        };
        let types = bound_types(typed, names);
        // A world takes the screen until it ends, so a `let` only prints its
        // text.
        let display = Display::of(&first_type(&return_type(&module, &function)))
            .filter(|display| !display.takes_screen());
        let show = self.show_value(display, &format!("{function}().0"));
        self.run_value(module, &function, show, Some(value.clone()))?;

        if !self.engine.has_value(&value) {
            // The value raised before the run could remember it, so nothing
            // binds.
            return Ok(());
        }

        self.keep_types(&vals_module, types);
        for name in names {
            self.scope.values.insert(
                name.clone(),
                NameEntry::new(&vals_module, name, Origin::Binding),
            );
        }
        self.scope.own_modules.push(vals_module);

        Ok(())
    }

    /// Gives the function of each name in `module` the type that the name has in
    /// its `let`. The compiler drops the variant of the value from the type that a
    /// function returns, and a program knows it.
    fn keep_types(&mut self, module: &str, types: Vec<(EcoString, Arc<Type>)>) {
        let interface = self
            .existing_modules
            .get_mut(module)
            .expect("the module of the names of a let");
        for (name, type_) in types {
            let value = interface
                .values
                .get_mut(&name)
                .expect("the function of a name of a let");
            value.type_ = type_::fn_(vec![], open_type(&type_));
        }
    }

    fn one_statement(src: &str) -> Result<UntypedStatement, InputError> {
        let mut statements = only_statements(parse(src)?)?;
        if statements.len() != 1 {
            return Err(InputError::Repl("Expected exactly one expression.".into()));
        }
        Ok(statements.swap_remove(0))
    }

    fn run_import(
        &mut self,
        import: &gleam_core::ast::Import<()>,
        input: &Rc<str>,
        span: SrcSpan,
    ) -> Result<(), InputError> {
        let own = self.scope.register_import(import, input, span);
        self.run_check(Some(&own))?;
        Ok(())
    }

    /// Why the repl cannot take a const of the input, when it cannot. The
    /// parser accepts only a constant expression, and the one thing it cannot
    /// know is that a name it reads is a `let`, out of reach from module
    /// level.
    fn const_refusal(&self, items: &[ReplItem]) -> Option<String> {
        let mut read = vec![];
        for item in items {
            if let ReplItem::ReplDefinition(targeted, _) = item
                && let Definition::ModuleConstant(c) = &targeted.definition
            {
                constant_find_names(&c.value, &mut read);
            }
        }
        // A name the input defines or imports shadows an earlier `let`, and
        // the check runs before the input brings it in.
        let mut own: HashSet<String> = defined_by(&defs(items)).values.into_iter().collect();
        own.extend(imports(items).iter().flat_map(|(import, _)| {
            import
                .unqualified_values
                .iter()
                .map(|value| value.used_name().to_string())
        }));
        let var = read.iter().find(|name| {
            !own.contains(*name)
                && self
                    .scope
                    .values
                    .get(*name)
                    .is_some_and(NameEntry::is_binding)
        })?;
        Some(format!(
            "`{var}` is a variable, not a constant. A constant can only use \
             literals, other constants and functions."
        ))
    }

    /// Compiles the definitions of the input into a module of its own, kept for
    /// the rest of the session, and binds each name to it. A later input
    /// imports the name instead, so a redefinition leaves the old one working.
    fn run_defs(&mut self, input: &Rc<str>, defs: &[Def]) -> Result<(), InputError> {
        let defined = defined_by(defs);

        let mut code = Source::new();
        for def in defs {
            let text = &input[def.keyword as usize..def.span.end as usize];
            code.copy(input, SrcSpan::new(def.span.start, def.keyword));
            // Auto-pub, as the module that reads the definition is not the
            // module that holds it.
            if def.private {
                code.write("pub ");
            }
            match &def.body {
                // The bindings go in ahead of the user's text, splitting the
                // definition in two copies of the input.
                Some(body) => {
                    code.copy(input, SrcSpan::new(def.keyword, body.start));
                    code.write(&self.scope.injections(text, &defined.values, &body.params));
                    code.copy(input, SrcSpan::new(body.start, def.span.end));
                }
                None => code.copy(input, SrcSpan::new(def.keyword, def.span.end)),
            }
            code.write("\n");
        }
        // Not `module_name`, as the imports are items and they went first.
        let module = self.input_module();
        let compiled = self.compile_code(&module, &code, &defined, Purpose::Run)?;
        self.engine.add_modules(vec![compiled]);

        for def in defs {
            if let Some(name) = &def.type_name {
                self.scope
                    .types
                    .insert(name.clone(), NameEntry::new(&module, name, Origin::Module));
            }
            for name in &def.value_names {
                self.scope
                    .values
                    .insert(name.clone(), NameEntry::new(&module, name, Origin::Module));
            }
        }
        self.scope.own_modules.push(module);
        Ok(())
    }
}

/// Whether `value` is only a function, written there or by its name. It can have
/// several types, as making it again runs nothing.
fn is_function(value: &UntypedExpr) -> bool {
    match value {
        UntypedExpr::Fn { .. } | UntypedExpr::Var { .. } => true,
        UntypedExpr::FieldAccess { container, .. } => {
            matches!(container.as_ref(), UntypedExpr::Var { .. })
        }
        _ => false,
    }
}

/// The `let` of the user in `function`, which `run_assignment` wrote.
fn user_let<'a>(module: &'a Module, function: &str) -> &'a TypedAssignment {
    // The names that the input reads are bound before it.
    get_function(module, function)
        .expect("the function of a let")
        .body
        .iter()
        .rev()
        .find_map(|statement| match statement {
            Statement::Assignment(assignment)
                if !assignment.pattern.bound_variables().is_empty() =>
            {
                Some(assignment)
            }
            _ => None,
        })
        .expect("a let that binds names")
}

/// The types of `names`, which `assignment` binds.
fn bound_types(assignment: &TypedAssignment, names: &[String]) -> Vec<(EcoString, Arc<Type>)> {
    assignment
        .pattern
        .bound_variables()
        .into_iter()
        .map(|variable| (variable.name(), variable.type_))
        .filter(|(name, _)| names.iter().any(|bound| name == bound))
        .collect()
}

/// `type_` with its open variables generic, as in the type of a function.
/// Unlike `type_::generalise`, it keeps the variant that the compiler inferred.
fn open_type(type_: &Arc<Type>) -> Arc<Type> {
    match &**type_ {
        Type::Var { type_: variable } => match &*variable.borrow() {
            TypeVar::Link { type_ } => open_type(type_),
            TypeVar::Unbound { .. } | TypeVar::Generic { .. } => type_::generalise(type_.clone()),
        },
        Type::Tuple { elements } => type_::tuple(elements.iter().map(open_type).collect()),
        Type::Named { .. } => {
            let mut type_ = type_.clone();
            if let Type::Named { arguments, .. } = Arc::make_mut(&mut type_) {
                for argument in arguments {
                    *argument = open_type(argument);
                }
            }
            type_
        }
        Type::Fn { .. } => type_::generalise(type_.clone()),
    }
}

/// The items of an input. The parser reads the input on its own, so an error
/// already points at it.
fn parse(input: &str) -> Result<Vec<ReplItem>, Error> {
    parser::parse_repl(input).map_err(|error| Error::Parse {
        path: REPL_PATH.into(),
        src: input.into(),
        error: error.into(),
    })
}

/// The statements of the input, or why it has none to give: a definition does
/// not run, so a command that runs the input has nothing to do with one.
fn only_statements(items: Vec<ReplItem>) -> Result<Vec<UntypedStatement>, InputError> {
    items
        .into_iter()
        .map(|item| match item {
            ReplItem::ReplStatement(statement) => Ok(statement),
            ReplItem::ReplDefinition(..) => Err(InputError::Repl(
                "Expected an expression, not a definition.".into(),
            )),
        })
        .collect()
}

/// The imports of the input, in the order it writes them, with what each
/// takes of it.
fn imports(items: &[ReplItem]) -> Vec<(&gleam_core::ast::Import<()>, SrcSpan)> {
    items
        .iter()
        .filter_map(|item| match item {
            ReplItem::ReplDefinition(targeted, start) => match &targeted.definition {
                Definition::Import(import) => {
                    Some((import, get_definition_span(&targeted.definition, *start)))
                }
                _ => None,
            },
            ReplItem::ReplStatement(_) => None,
        })
        .collect()
}

/// The definitions of the input, in the order it writes them.
fn defs(items: &[ReplItem]) -> Vec<Def> {
    let mut defs = vec![];
    for item in items {
        let ReplItem::ReplDefinition(targeted, start) = item else {
            continue;
        };
        let mut body = None;
        let (type_name, value_names) = match &targeted.definition {
            // The constructors of an opaque type stay in the module that
            // defines it, and the next input no longer reads that module.
            Definition::CustomType(t) if t.opaque => (Some(t.name.to_string()), vec![]),
            Definition::CustomType(t) => (
                Some(t.name.to_string()),
                t.constructors.iter().map(|c| c.name.to_string()).collect(),
            ),
            Definition::TypeAlias(t) => (Some(t.alias.to_string()), vec![]),
            Definition::Function(f) => {
                let name = f.name.clone().expect("A function must have a name").1;
                // An external function has no body, so nothing there reads
                // the session.
                body = f.body_start.map(|brace| Body {
                    start: brace + 1,
                    params: f
                        .arguments
                        .iter()
                        .filter_map(|argument| argument.names.get_variable_name())
                        .map(EcoString::to_string)
                        .collect(),
                });
                (None, vec![name.to_string()])
            }
            Definition::ModuleConstant(c) => (None, vec![c.name.to_string()]),
            Definition::Import(_) => continue,
        };
        defs.push(Def {
            type_name,
            value_names,
            span: get_definition_span(&targeted.definition, *start),
            keyword: targeted.definition.location().start,
            private: is_private(&targeted.definition),
            body,
        });
    }
    defs
}

fn assignment_find_names(pattern: &UntypedPattern, names: &mut Vec<String>) {
    match pattern {
        Pattern::Int { .. }
        | Pattern::Float { .. }
        | Pattern::String { .. }
        | Pattern::Discard { .. }
        | Pattern::Invalid { .. } => {}
        Pattern::Variable { name, .. } => names.push(name.into()),
        Pattern::StringPrefix {
            left_side_assignment,
            right_side_assignment,
            ..
        } => {
            if let Some(left_side_assignment) = left_side_assignment {
                names.push(left_side_assignment.name.as_str().into());
            }
            if let AssignName::Variable(name) = right_side_assignment {
                names.push(name.into());
            }
        }
        Pattern::Assign { name, pattern, .. } => {
            names.push(name.into());
            assignment_find_names(pattern, names);
        }
        Pattern::List { elements, tail, .. } => {
            for element in elements {
                assignment_find_names(element, names);
            }
            if let Some(tail) = tail {
                assignment_find_names(&tail.pattern, names);
            }
        }
        Pattern::Constructor { arguments, .. } => {
            for argument in arguments {
                assignment_find_names(&argument.value, names);
            }
        }
        Pattern::Tuple { elements, .. } => {
            for element in elements {
                assignment_find_names(element, names);
            }
        }
        Pattern::BitArray { segments, .. } => {
            for segment in segments {
                assignment_find_names(&segment.value, names);
            }
        }
        Pattern::BitArraySize(bit_array_size) => bit_array_size_find_names(bit_array_size, names),
    }
}

/// Collects the plain module level names a constant reads, a constructor
/// included. A qualified name is skipped, as only a plain name can be a `let`,
/// which is the one thing a const may not read.
fn constant_find_names<T>(constant: &Constant<T>, names: &mut Vec<String>) {
    match constant {
        Constant::Int { .. }
        | Constant::Float { .. }
        | Constant::String { .. }
        | Constant::Invalid { .. } => {}
        Constant::Var { module, name, .. } => {
            if module.is_none() {
                names.push(name.into());
            }
        }
        Constant::Tuple { elements, .. } | Constant::List { elements, .. } => {
            for element in elements {
                constant_find_names(element, names);
            }
        }
        Constant::Record {
            module,
            name,
            arguments,
            ..
        } => {
            if module.is_none() {
                names.push(name.into());
            }
            for argument in arguments.iter().flatten() {
                constant_find_names(&argument.value, names);
            }
        }
        // The compiler expands this into a `Record`, so the generated code
        // names the constructor.
        Constant::RecordUpdate {
            module,
            name,
            record,
            arguments,
            ..
        } => {
            if module.is_none() {
                names.push(name.into());
            }
            constant_find_names(&record.base, names);
            for argument in arguments {
                constant_find_names(&argument.value, names);
            }
        }
        Constant::BitArray { segments, .. } => {
            for segment in segments {
                constant_find_names(&segment.value, names);
                for option in &segment.options {
                    if let BitArrayOption::Size { value, .. } = option {
                        constant_find_names(value, names);
                    }
                }
            }
        }
        Constant::BinaryOperator { left, right, .. } => {
            constant_find_names(left, names);
            constant_find_names(right, names);
        }
        Constant::Todo { message, .. } => {
            if let Some(message) = message {
                constant_find_names(message, names);
            }
        }
    }
}

fn bit_array_size_find_names(bit_array_size: &BitArraySize<()>, names: &mut Vec<String>) {
    match bit_array_size {
        BitArraySize::Int { .. } => {}
        BitArraySize::Variable { name, .. } => names.push(name.into()),
        BitArraySize::Block { inner, .. } => bit_array_size_find_names(inner, names),
        BitArraySize::BinaryOperator { left, right, .. } => {
            bit_array_size_find_names(left, names);
            bit_array_size_find_names(right, names);
        }
    }
}
