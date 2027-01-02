use camino::{Utf8Component, Utf8Path, Utf8PathBuf};
use ecow::EcoString;
use flate2::read::GzDecoder;
use gleam_core::{
    Error, Warning,
    ast::{Definition, TypedFunction, UntypedDefinition},
    build::{
        Mode, Module, NullTelemetry, PackageCompiler, StaleTracker, Target,
        TargetCodegenConfiguration,
    },
    codegen::WebAssembly,
    config::{
        PackageConfig, WasmCheck, WasmFailure, WasmFloat, WasmFunction, WasmInt, WebAssemblyConfig,
    },
    diagnostic::Diagnostic,
    error::{FileIoAction, FileIoCause, FileKind},
    io::{FileSystemReader, FileSystemWriter, Stdio, memory::InMemoryFileSystem},
    parse::{Parsed, parse_module},
    requirement::Requirement,
    type_::{
        ModuleInterface, Type,
        printer::{Names, Printer},
    },
    uid::UniqueIdGenerator,
    warning::{NullWarningEmitterIO, VectorWarningEmitterIO, WarningEmitter, WarningEmitterIO},
};
use src_span::SrcSpan;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    io::Read,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::SystemTime,
};
use tar::Archive;

use crate::{
    GLEAM_STDLIB, coverage,
    error::{SgleamError, show_diagnostics},
    webassembly_program::{Display, SMAIN_IMPORTS, TESTS_IMPORTS},
};

#[derive(Clone)]
pub struct Project {
    pub fs: InMemoryFileSystem,
    /// The interfaces of the modules that are compiled and have no source in
    /// `source`: the ones of the two libraries, at least.
    compiled: imbl::HashMap<EcoString, ModuleInterface>,
    /// One generator for every package, as an interface keeps the ids of its
    /// type variables and the next package must not reuse them.
    ids: UniqueIdGenerator,
}

/// The sources of the two libraries, by the name of the module.
struct Libraries {
    stdlib: BTreeMap<EcoString, String>,
    sgleam: BTreeMap<EcoString, String>,
}

impl Libraries {
    fn read() -> Libraries {
        let sgleam = crate::SgleamLib::iter().map(|path| {
            let file = crate::SgleamLib::get(&path).expect("Read an embedded sgleam file");
            let source = std::str::from_utf8(&file.data).expect("An embedded sgleam file is utf8");
            (module_name(&path), source.to_string())
        });
        Libraries {
            stdlib: read_tar(GLEAM_STDLIB).expect("Extract stdlib"),
            sgleam: sgleam.collect(),
        }
    }

    fn get(&self, module: &str) -> Option<&str> {
        self.stdlib
            .get(module)
            .or_else(|| self.sgleam.get(module))
            .map(String::as_str)
    }

    /// The modules of the libraries that the ones of `start` reach by imports,
    /// with themselves. A name that no library has is left for the compiler to
    /// refuse.
    fn reached(&self, start: impl IntoIterator<Item = EcoString>) -> HashSet<EcoString> {
        let mut pending: Vec<EcoString> = start.into_iter().collect();
        let mut reached = HashSet::new();
        while let Some(module) = pending.pop() {
            let Some(source) = self.get(&module) else {
                continue;
            };
            if reached.contains(&module) {
                continue;
            }
            pending.extend(scan_imports(source));
            reached.insert(module);
        }
        reached
    }
}

/// The modules that `source`, of a library, imports. To parse it would take
/// longer, as the compiler parses it again. It is right only for a source that is
/// formatted, as the ones of the libraries are.
fn scan_imports(source: &str) -> impl Iterator<Item = EcoString> {
    source
        .lines()
        .filter_map(|line| line.strip_prefix("import "))
        .filter_map(|import| import.split(['.', ' ']).next())
        .map(EcoString::from)
}

/// The modules of the libraries that a program of `files` has, besides the ones
/// that they import: the ones of the functions of `webassembly_config`, which the
/// compiler refuses a program without, and the ones that the launchers and the
/// coverage marks import.
fn program_modules(files: &UserFiles) -> impl Iterator<Item = EcoString> {
    let config = webassembly_config();
    // The modules that give an `Image` without `sgleam/image` import the one that
    // shows it. The ones of the other types show them too.
    let image = files
        .library_imports
        .contains("sgleam/image")
        .then(|| Display::Image.import());
    [config.assert, config.echo, config.inspect, config.start]
        .into_iter()
        .flatten()
        .map(|function| function.module)
        .chain(
            [SMAIN_IMPORTS, TESTS_IMPORTS]
                .into_iter()
                .chain(image)
                .flat_map(scan_imports),
        )
        .chain([coverage::MODULE.into()])
}

/// The name of the module of the file `path` of a library.
fn module_name(path: &str) -> EcoString {
    path.strip_suffix(".gleam")
        .expect("A library has only gleam files")
        .into()
}

/// The target of every program.
pub(crate) const TARGET: Target = Target::WebAssembly;

impl Project {
    /// A project with the modules of `libraries` that `wanted` takes compiled, and
    /// these modules.
    fn new(libraries: &Libraries, wanted: impl Fn(&EcoString) -> bool) -> (Project, Vec<Module>) {
        let mut project = Project {
            fs: InMemoryFileSystem::new(),
            compiled: imbl::HashMap::new(),
            ids: UniqueIdGenerator::new(),
        };
        let modules = project.compile_libraries(libraries, wanted);
        (project, modules)
    }

    /// Compiles the modules of `libraries` that `wanted` takes and that are not
    /// compiled, and returns them. `wanted` takes each module that one of them
    /// imports too. Their warnings are not the user's.
    fn compile_libraries(
        &mut self,
        libraries: &Libraries,
        wanted: impl Fn(&EcoString) -> bool,
    ) -> Vec<Module> {
        // The stdlib is its own package, as only `gleam_stdlib` can call the
        // builtins of the webassembly backend.
        let stdlib = PackageConfig {
            name: "gleam_stdlib".into(),
            target: TARGET,
            ..Default::default()
        };
        // The library of sgleam has the name of the user's package. It compiles
        // before the files of the user, so that an error in them can suggest any
        // module of it.
        let packages = [
            (stdlib, Project::stdlib_root(), &libraries.stdlib),
            (
                self.user_config(),
                Project::library_root(),
                &libraries.sgleam,
            ),
        ];
        let mut modules = vec![];
        for (config, root, sources) in packages {
            let sources = sources
                .iter()
                .filter(|(name, _)| wanted(name) && !self.compiled.contains_key(*name));
            let mut interfaces = self.compiled_modules();
            let compiled = self
                .compile_sources(&config, root, sources, &mut interfaces)
                .expect("Compile a library");
            // The compiler takes no module from its cache, so the next
            // compilation of the package would compile again the ones whose source
            // it finds.
            self.fs
                .delete_directory(&root.join("src"))
                .expect("Delete a directory in memory");
            self.compiled = interfaces;
            modules.extend(compiled);
        }
        modules
    }

    /// Compiles `sources`, each with the name of its module, in the directory
    /// `root` over `interfaces`, which ends with the new ones. It drops the
    /// warnings, as the user wrote none of the sources.
    fn compile_sources<'a>(
        &self,
        config: &PackageConfig,
        root: &Utf8Path,
        sources: impl Iterator<Item = (&'a EcoString, &'a String)>,
        interfaces: &mut imbl::HashMap<EcoString, ModuleInterface>,
    ) -> Result<Vec<Module>, Box<Error>> {
        for (name, source) in sources {
            let path = root.join("src").join(format!("{name}.gleam"));
            self.fs.write(&path, source)?;
        }
        self.compile_package(
            config,
            root,
            &root.join("build"),
            Rc::new(NullWarningEmitterIO),
            interfaces,
        )
    }

    fn root() -> &'static Utf8Path {
        "/".into()
    }

    pub fn source() -> &'static Utf8Path {
        "/src".into()
    }

    pub fn out() -> &'static Utf8Path {
        "/build".into()
    }

    fn stdlib_root() -> &'static Utf8Path {
        "/stdlib".into()
    }

    fn library_root() -> &'static Utf8Path {
        "/library".into()
    }

    /// The interfaces of the library modules, and of the others that have no
    /// source to compile, which a compilation of the user's package starts from.
    pub fn compiled_modules(&self) -> imbl::HashMap<EcoString, ModuleInterface> {
        self.compiled.clone()
    }

    /// The path the compiled code uses for a source file: relative to the
    /// project root, so `repl1.gleam` is `src/repl1.gleam`.
    pub fn source_path(name: &str) -> Utf8PathBuf {
        Project::source_file(name)
            .strip_prefix(Project::root())
            .expect("The source root is under the project root")
            .to_path_buf()
    }

    /// The path the user gave to a source file, from the one that the compiled
    /// code uses, which `source_path` gives.
    pub fn user_source_path(path: &str) -> &Utf8Path {
        let path = Utf8Path::new(path);
        path.strip_prefix(Project::source_path("")).unwrap_or(path)
    }

    /// The path of the file `name` under the source root. It separates with
    /// `/`, as `echo` and the runtime expect, and `join` gives `\` on Windows.
    pub fn source_file(name: &str) -> Utf8PathBuf {
        format!("{}/{name}", Project::source()).into()
    }

    /// `name` is the path that gives the module its name, so it has to stay
    /// under the source root. An absolute name replaces the root outright, and
    /// a name with `..` lands outside, where nothing compiles it.
    pub fn write_source(&mut self, name: &str, content: &str) {
        assert!(
            is_module_path(name),
            "`{name}` is not under the source root"
        );
        let path = Project::source_file(name);
        self.fs
            .write(&path, content)
            .expect("Write a file in memory");
        self.fs
            .try_set_modification_time(&path, SystemTime::now())
            .expect("Set modification time of a file in memory")
    }

    /// Writes each of `files`, and prints why one cannot be a module.
    fn write_user_files(&mut self, files: &UserFiles) -> Vec<File> {
        files
            .files
            .iter()
            .map(|(path, source)| {
                let module = validate_path(path).then(|| {
                    // A module name always separates with `/`, and on Windows
                    // a path does not.
                    let name = path.as_str().replace('\\', "/");
                    self.write_source(&name, source);
                    name.strip_suffix(".gleam").unwrap_or(&name).into()
                });
                File {
                    path: path.clone(),
                    module,
                }
            })
            .collect()
    }

    pub fn compile_with_modules(
        &mut self,
        warnings: Rc<dyn WarningEmitterIO>,
        existing_modules: &mut imbl::HashMap<EcoString, ModuleInterface>,
    ) -> Result<Vec<Module>, Box<Error>> {
        self.compile_package(
            &self.user_config(),
            Project::root(),
            Project::out(),
            warnings,
            existing_modules,
        )
    }

    fn user_config(&self) -> PackageConfig {
        // echo shows a dict only when gleam_stdlib is a dependency.
        PackageConfig {
            target: TARGET,
            dependencies: [(
                "gleam_stdlib".into(),
                Requirement::Path {
                    path: Project::stdlib_root().into(),
                },
            )]
            .into(),
            ..Default::default()
        }
    }

    fn compile_package(
        &self,
        config: &PackageConfig,
        root: &Utf8Path,
        out: &Utf8Path,
        warnings: Rc<dyn WarningEmitterIO>,
        existing_modules: &mut imbl::HashMap<EcoString, ModuleInterface>,
    ) -> Result<Vec<Module>, Box<Error>> {
        // With `programs`, the compiler would give a program for each module,
        // also those of the library of sgleam, and only one runs.
        // `WebAssemblyBuild` asks for that one.
        let codegen = TargetCodegenConfiguration::WebAssembly {
            config: WebAssemblyConfig::default(),
            programs: false,
        };
        let mut compiler = PackageCompiler::new(
            config,
            Mode::Dev,
            root,
            out,
            out,
            &codegen,
            self.ids.clone(),
            self.fs.clone(),
        );

        // Nothing reads what the compiler writes: it takes no module from its
        // cache, and `WebAssemblyBuild` makes the program.
        compiler.write_metadata = false;
        compiler.perform_codegen = false;

        compiler
            .compile(
                &WarningEmitter::new(warnings),
                existing_modules,
                &mut imbl::HashMap::new(),
                &mut StaleTracker::default(),
                &mut HashSet::new(),
                &NullTelemetry,
            )
            .map(|out| out.modules)
            .into_result()
            .map_err(Box::new)
    }
}

/// How a program behaves on WebAssembly, with the functions of the library of
/// sgleam that it calls.
pub(crate) fn webassembly_config() -> WebAssemblyConfig {
    WebAssemblyConfig {
        int: WasmInt::Big,
        float: WasmFloat::F64,
        failure: WasmFailure::Exception,
        call_lines: true,
        // Each `assert` of the user's code is a check of its own, which a
        // test counts and goes on from.
        assert: Some(wasm_function("sgleam/internal/tests", "run_assert")),
        check: Some(WasmCheck {
            module: "sgleam/check".into(),
            run: "sgleam/internal/check".into(),
        }),
        echo: Some(wasm_function("sgleam/internal/inspect", "print")),
        inspect: Some(wasm_function("sgleam/internal/inspect", "show")),
        start: Some(wasm_function("sgleam/internal/start", "start")),
        // A browser stops no code by itself.
        check_interrupt: cfg!(target_arch = "wasm32"),
        ..Default::default()
    }
}

/// The function `name` of `module`.
pub(crate) fn wasm_function(module: &str, name: &str) -> WasmFunction {
    WasmFunction {
        module: module.into(),
        function: name.into(),
    }
}

/// A path as the user gave it. The source root is where sgleam put the file,
/// not where the user wrote it.
fn user_path(path: &Utf8Path) -> Utf8PathBuf {
    path.strip_prefix(Project::source())
        .unwrap_or(path)
        .to_path_buf()
}

pub fn relocate_to_user_paths(diagnostic: &mut Diagnostic) {
    let Some(location) = &mut diagnostic.location else {
        return;
    };
    location.path = user_path(&location.path);
    for extra in &mut location.extra_labels {
        if let Some((_, path)) = &mut extra.src_info {
            *path = user_path(path);
        }
    }
}

/// Why a file could not be read, in the shape the compiler reports its own.
fn read_error(path: Utf8PathBuf, err: std::io::Error) -> Error {
    Error::FileIo {
        kind: FileKind::File,
        action: FileIoAction::Read,
        path,
        cause: FileIoCause::std_io(err),
    }
}

/// Returns `true` if the path can name a module, `false` otherwise. A module
/// takes its name from its path, so the path has to be relative and made of
/// plain names.
pub fn is_module_path(path: &str) -> bool {
    !path.is_empty()
        && Utf8Path::new(path)
            .components()
            .all(|component| matches!(component, Utf8Component::Normal(_)))
}

pub fn get_module<'a>(modules: &'a [Module], name: &str) -> Option<&'a Module> {
    modules.iter().find(|m| m.name == name)
}

pub fn get_function<'a>(module: &'a Module, name: &str) -> Option<&'a TypedFunction> {
    module
        .ast
        .definitions
        .functions
        .iter()
        .find(|f| f.name.as_ref().map(|s| s.1.as_str()) == Some(name))
}

pub fn type_to_string(names: &Names, type_: &Type) -> String {
    Printer::new(names).print_type(type_).into()
}

pub fn fn_type_to_string(module: &Module, args: &[Arc<Type>], return_: Arc<Type>) -> String {
    type_to_string(
        &module.ast.names,
        &Type::Fn {
            arguments: args.into(),
            return_,
        },
    )
}

pub fn is_private(def: &UntypedDefinition) -> bool {
    match def {
        Definition::Function(f) => f.publicity.is_private(),
        Definition::TypeAlias(t) => t.publicity.is_private(),
        Definition::CustomType(t) => t.publicity.is_private(),
        Definition::ModuleConstant(c) => c.publicity.is_private(),
        Definition::Import(_) => false,
    }
}

/// How much of the input the definition covers, from `start`, where the item
/// began. `location` stops at the head of a definition that has a body.
pub fn get_definition_span(def: &UntypedDefinition, start: u32) -> SrcSpan {
    let end = match def {
        Definition::TypeAlias(_) | Definition::Import(_) => def.location().end,
        Definition::CustomType(type_) => type_.end_position,
        Definition::ModuleConstant(const_) => const_.value.location().end,
        // `end_position` is the closing brace, and a function with no body has
        // no brace. There it stops at the parameters, before the return
        // annotation an external function must write.
        Definition::Function(f) => f.end_position.max(
            f.return_annotation
                .as_ref()
                .map_or(0, |annotation| annotation.location().end),
        ),
    };

    SrcSpan::new(start, end)
}

/// The namespaces sgleam brings itself. A user file cannot name a module
/// under one of them.
const RESERVED: [&str; 2] = ["gleam", "sgleam"];

/// Returns `true` if sgleam brings the module itself — the prelude, the
/// standard library, the sgleam library — and `false` if a file has to supply
/// it.
pub(crate) fn is_builtin_module(module: &str) -> bool {
    let (head, _) = module.split_once('/').unwrap_or((module, ""));
    RESERVED.contains(&head)
}

/// The files of the user.
#[derive(Default)]
pub struct UserFiles {
    /// The path of each one, and the source that it had when it was read.
    files: Vec<(Utf8PathBuf, String)>,
    /// The modules of the libraries that they import, as they name them.
    library_imports: BTreeSet<EcoString>,
}

/// The files of `paths` and of every module they import, directly or not.
pub fn find_imports(paths: Vec<Utf8PathBuf>) -> Result<UserFiles, Box<gleam_core::Error>> {
    let mut user = UserFiles::default();
    // A path an import led to is only a guess at where the module sits, so it
    // may be missing. The path the caller gave may not be missing.
    let mut pending: VecDeque<_> = paths.into_iter().map(|path| (path, true)).collect();
    while let Some((path, given)) = pending.pop_front() {
        if user.files.iter().any(|(seen, _)| *seen == path) {
            continue;
        }

        let src = match std::fs::read_to_string(&path) {
            Ok(src) => src,
            // Nothing here can compile the import, and the compiler says so
            // at the line that wrote it.
            Err(err) if !given && err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(read_error(path, err).into()),
        };

        let parsed = parse(path.clone(), &src)?;
        user.files.push((path, src));

        for definition in &parsed.module.definitions {
            let gleam_core::ast::Definition::Import(import) = &definition.definition else {
                continue;
            };
            if is_builtin_module(import.module.as_str()) {
                user.library_imports.insert(import.module.clone());
                continue;
            }
            // A module name separates with `/`, and so does a path here.
            let mut path = Utf8PathBuf::from(import.module.as_str());
            path.set_extension("gleam");
            pending.push_back((path, false));
        }
    }
    Ok(user)
}

/// Parses `src` and drops its warnings.
pub fn parse(path: Utf8PathBuf, src: &str) -> Result<Parsed, Box<Error>> {
    let warnings = WarningEmitter::new(Rc::new(VectorWarningEmitterIO::new()));
    parse_module(path.clone(), src, &warnings).map_err(|error| {
        Box::new(Error::Parse {
            path,
            src: src.into(),
            error: error.into(),
        })
    })
}

/// What a build knows and no one can work out from the paths alone: the module
/// each path became.
pub struct Built {
    modules: Vec<Module>,
    files: Vec<File>,
}

/// A path that a build received.
struct File {
    path: Utf8PathBuf,
    /// The name that the copy gave to the module, or `None` if the path can
    /// not name one, as the build does not copy it.
    module: Option<EcoString>,
}

impl Built {
    /// The paths of the build, in the order the caller gave, each one with the
    /// module that it became.
    pub fn files(&self) -> impl Iterator<Item = (&Utf8Path, Option<&Module>)> {
        self.files.iter().map(|file| {
            let module = file.module.as_ref();
            (
                file.path.as_path(),
                module.and_then(|name| get_module(&self.modules, name)),
            )
        })
    }

    /// The module of the first path, or `None` if the build has no path. A
    /// first path that is not a module is an error.
    pub fn first_module(&self) -> Result<Option<&Module>, SgleamError> {
        match self.files().next() {
            Some((path, None)) => Err(SgleamError::NotAModule { path: path.into() }),
            first => Ok(first.and_then(|(_, module)| module)),
        }
    }

    pub fn modules(&self) -> &[Module] {
        &self.modules
    }

    /// Each path that became a module, with the module.
    pub fn with_paths(&self) -> Vec<(&Utf8Path, &Module)> {
        self.files()
            .filter_map(|(path, module)| Some((path, module?)))
            .collect()
    }
}

/// Compiles `files`, and shows the warnings, without running anything. A path
/// that is not a module is an error.
pub fn check(files: &UserFiles) -> Result<(), SgleamError> {
    let build = WebAssemblyBuild::for_check(files)?;
    match build.built().files().find(|(_, module)| module.is_none()) {
        Some((path, _)) => Err(SgleamError::NotAModule { path: path.into() }),
        None => Ok(()),
    }
}

/// The user's files compiled for WebAssembly, from which a program is made.
pub struct WebAssemblyBuild {
    project: Project,
    /// The interface of every module, the stdlib too.
    interfaces: imbl::HashMap<EcoString, ModuleInterface>,
    /// Every module, the ones of the stdlib and of the library of sgleam too,
    /// as a program has inside it the modules that it imports.
    built: Built,
}

impl WebAssemblyBuild {
    /// The build of `files` with every module of the libraries, which the inputs
    /// of a REPL can import.
    pub fn new(files: &UserFiles) -> Result<WebAssemblyBuild, Box<Error>> {
        let (mut project, modules) = Project::new(&Libraries::read(), |_| true);
        let files = project.write_user_files(files);
        WebAssemblyBuild::build(project, modules, files, false)
    }

    /// The build of `files` from which a program can be made, with only the
    /// modules of the libraries that it can reach.
    pub fn for_program(files: &UserFiles) -> Result<WebAssemblyBuild, Box<Error>> {
        WebAssemblyBuild::with_reached(files, program_modules(files))
    }

    /// The build of `files` from which no program is made, with only the modules of
    /// the libraries that they reach.
    fn for_check(files: &UserFiles) -> Result<WebAssemblyBuild, Box<Error>> {
        WebAssemblyBuild::with_reached(files, std::iter::empty())
    }

    /// The build of `files` with the modules of the libraries that they and the
    /// ones of `extra` reach.
    fn with_reached(
        files: &UserFiles,
        extra: impl Iterator<Item = EcoString>,
    ) -> Result<WebAssemblyBuild, Box<Error>> {
        let libraries = Libraries::read();
        let reached = libraries.reached(files.library_imports.iter().cloned().chain(extra));
        let (mut project, mut modules) =
            Project::new(&libraries, |module| reached.contains(module));
        let written = project.write_user_files(files);
        let warnings = VectorWarningEmitterIO::new();
        let console = ConsoleWarningEmitter::with_repl(false);
        let mut interfaces = project.compiled_modules();
        let Ok(compiled) = project.compile_with_modules(Rc::new(warnings.clone()), &mut interfaces)
        else {
            // The compiler looks for what to suggest in the modules that it has,
            // so the error comes from a compilation with all of them.
            drop(modules);
            project.compile_libraries(&libraries, |_| true);
            let mut interfaces = project.compiled_modules();
            let Err(error) = project.compile_with_modules(Rc::new(console), &mut interfaces) else {
                let paths: Vec<_> = files.files.iter().map(|(path, _)| path).collect();
                panic!(
                    "{paths:?} compile only with all the modules of the libraries, \
                     and not with {reached:?}"
                );
            };
            return Err(error);
        };
        for warning in warnings.take() {
            console.emit_warning(warning);
        }
        modules.extend(compiled);
        Ok(WebAssemblyBuild {
            project,
            interfaces,
            built: Built {
                modules,
                files: written,
            },
        })
    }

    /// The build of no file.
    pub fn empty() -> Result<WebAssemblyBuild, Box<Error>> {
        WebAssemblyBuild::new(&UserFiles::default())
    }

    /// The build of `source` as the file `path`. If `repl`, it hides the warnings
    /// that the REPL hides.
    pub fn of_source(path: &str, source: &str, repl: bool) -> Result<WebAssemblyBuild, Box<Error>> {
        let (mut project, modules) = Project::new(&Libraries::read(), |_| true);
        project.write_source(path, source);
        let file = File {
            path: path.into(),
            module: path.strip_suffix(".gleam").map(EcoString::from),
        };
        WebAssemblyBuild::build(project, modules, vec![file], repl)
    }

    /// Compiles `project`, which has `files`, over its compiled `modules`.
    fn build(
        mut project: Project,
        mut modules: Vec<Module>,
        files: Vec<File>,
        repl: bool,
    ) -> Result<WebAssemblyBuild, Box<Error>> {
        let mut interfaces = project.compiled_modules();
        modules.extend(project.compile_with_modules(
            Rc::new(ConsoleWarningEmitter::with_repl(repl)),
            &mut interfaces,
        )?);
        Ok(WebAssemblyBuild {
            project,
            interfaces,
            built: Built { modules, files },
        })
    }

    pub fn built(&self) -> &Built {
        &self.built
    }

    /// The project, whose compilations start from the interfaces of the build,
    /// and every module that a program can reach.
    pub fn into_parts(self) -> (Project, Vec<Module>) {
        let mut project = self.project;
        // The compiler takes no module from its cache, so it would compile again all the ones whose source it finds.
        project
            .fs
            .delete_directory(Project::source())
            .expect("Delete a directory in memory");
        project.compiled = self.interfaces;
        (project, self.built.modules)
    }

    /// The program that runs the `main` of `module`.
    pub fn program(&self, module: &Module) -> Result<Vec<u8>, Box<Error>> {
        self.program_with(module, self.built.modules.iter())
    }

    /// As `program`, where the program can reach `modules`. The last one of two
    /// with the same name is the one that it has.
    fn program_with<'a>(
        &self,
        module: &'a Module,
        modules: impl Iterator<Item = &'a Module> + Clone,
    ) -> Result<Vec<u8>, Box<Error>> {
        let out = Project::out();
        let fs = &self.project.fs;
        let mut config = webassembly_config();
        // The compiler refuses a `check` with a module that the program does not
        // have.
        config
            .check
            .take_if(|check| !self.interfaces.contains_key(&check.module));
        // The executor runs `wasm-opt`, which the configuration does not ask
        // for, so the one of the file system in memory, which runs nothing,
        // is enough.
        WebAssembly::new(out, config, fs, Stdio::Null).programs(
            fs,
            std::slice::from_ref(module),
            modules,
        )?;
        Ok(fs.read_bytes(&out.join(format!("{}.wasm", module.name)))?)
    }

    /// The program that runs the `main` of a launcher with `source`, which
    /// can import every module of the build.
    pub fn launcher_program(&self, source: &str) -> Result<Vec<u8>, Box<Error>> {
        let launcher = self.compile_launcher(source, &mut self.interfaces.clone())?;
        self.program(&launcher)
    }

    /// As `launcher_program`, but the module of each name in `marked` has the
    /// source that comes with it, with the coverage marks.
    ///
    /// The rest of the program stays as it is: the compiler puts only the values
    /// of the constants of a module inside another, and the marks do not change
    /// them.
    pub fn marked_program(
        &self,
        launcher: &str,
        marked: &[(EcoString, String)],
    ) -> Result<Vec<u8>, Box<Error>> {
        let mut interfaces = self.interfaces.clone();
        for (name, _) in marked {
            interfaces.remove(name);
        }
        let modules = self.compile_over("/marked".into(), marked, &mut interfaces)?;
        let launcher = self.compile_launcher(launcher, &mut interfaces)?;
        self.program_with(&launcher, self.built.modules.iter().chain(&modules))
    }

    /// The module of a launcher with `source`, which can import `interfaces`.
    fn compile_launcher(
        &self,
        source: &str,
        interfaces: &mut imbl::HashMap<EcoString, ModuleInterface>,
    ) -> Result<Module, Box<Error>> {
        let sources = [(LAUNCHER.into(), source.into())];
        let modules = self.compile_over("/launcher".into(), &sources, interfaces)?;
        Ok(modules
            .into_iter()
            .next()
            .expect("the module of the launcher"))
    }

    /// `compile_sources` with the name of the user's package, as the compiler gives
    /// to `tests.run_assert` only the `assert`s of the package of the program. No
    /// code of the user can import a launcher, so the build does not keep it.
    fn compile_over(
        &self,
        root: &Utf8Path,
        sources: &[(EcoString, String)],
        interfaces: &mut imbl::HashMap<EcoString, ModuleInterface>,
    ) -> Result<Vec<Module>, Box<Error>> {
        self.project.compile_sources(
            &self.project.user_config(),
            root,
            sources.iter().map(|(name, source)| (name, source)),
            interfaces,
        )
    }
}

/// The module whose `main` calls the `smain` or the tests of a program.
const LAUNCHER: &str = "sgleam/launcher";

fn validate_path(path: &Utf8Path) -> bool {
    // The path is the module name, so it cannot leave the current directory.
    if !is_module_path(path.as_str()) {
        eprintln!("Ignoring `{path}`: is not a path within the current directory.");
        return false;
    }

    let stem = path.file_stem().unwrap_or("");
    if path.extension() != Some("gleam") || stem.is_empty() {
        eprintln!("Ignoring `{path}`: is not a valid gleam file.");
        return false;
    }

    // Only the first segment of the module name is reserved, so
    // `util/gleam.gleam` is a module of its own.
    let module = path.with_extension("");
    let module = module.iter().collect::<Vec<_>>().join("/");
    if is_builtin_module(&module) {
        let head = module.split('/').next().unwrap_or("");
        eprintln!("Ignoring `{path}`: `{head}` is a reserved module name.");
        return false;
    }

    true
}

/// The source of each module in the compressed tar `data`.
fn read_tar(data: &[u8]) -> Result<BTreeMap<EcoString, String>, Box<Error>> {
    let mut arch = Archive::new(GzDecoder::new(data));
    let mut sources = BTreeMap::new();
    for entry in arch.entries().map_err(to_error_stdio)? {
        let mut entry = entry.map_err(to_error_stdio)?;
        if entry.header().entry_type().is_dir() {
            continue;
        }
        let path = entry.path().map_err(to_error_stdio)?.into_owned();
        let path = Utf8PathBuf::from_path_buf(path).map_err(to_error_nonutf8_path)?;
        let mut source = String::new();
        entry.read_to_string(&mut source).map_err(to_error_stdio)?;
        let _ = sources.insert(module_name(path.as_str()), source);
    }
    Ok(sources)
}

fn to_error_stdio(err: std::io::Error) -> Error {
    Error::StandardIo {
        action: gleam_core::error::StandardIoAction::Read,
        err: Some(err.kind()),
    }
}

fn to_error_nonutf8_path(path: PathBuf) -> Error {
    Error::NonUtf8Path { path }
}

#[derive(Debug, Clone, Copy)]
pub struct ConsoleWarningEmitter {
    repl: bool,
}

impl ConsoleWarningEmitter {
    pub fn with_repl(repl: bool) -> ConsoleWarningEmitter {
        ConsoleWarningEmitter { repl }
    }
}

/// Returns `true` if the warning is about the scaffolding the repl writes,
/// `false` if it is about what the user wrote. The repl imports every name in
/// scope into each module it generates, so an unused import is the rule there,
/// and a module already in scope comes in twice when the input imports it
/// under a new name.
///
/// Everything else stays: a `todo`, an unreachable line, a variable a function
/// never reads — the compiler teaches with those.
pub fn is_repl_noise(warning: &Warning) -> bool {
    match warning {
        Warning::Type { warning, .. } => matches!(
            **warning,
            gleam_core::type_::Warning::ModuleImportedTwice { .. }
                | gleam_core::type_::Warning::UnusedImportedModule { .. }
                | gleam_core::type_::Warning::UnusedImportedModuleAlias { .. }
                | gleam_core::type_::Warning::UnusedImportedValue { .. }
                | gleam_core::type_::Warning::UnusedConstructor { imported: true, .. }
                | gleam_core::type_::Warning::UnusedType { imported: true, .. }
        ),
        _ => false,
    }
}

impl WarningEmitterIO for ConsoleWarningEmitter {
    fn emit_warning(&self, warning: Warning) {
        if self.repl && is_repl_noise(&warning) {
            return;
        }
        // This one writes the path into its hint, leaving no location to move.
        let warning = match warning {
            Warning::InvalidSource { path } => Warning::InvalidSource {
                path: user_path(&path),
            },
            warning => warning,
        };
        show_diagnostics(&mut [warning.to_diagnostic()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_path_refuses_only_a_reserved_namespace() {
        for path in ["util/gleam.gleam", "util/sgleam.gleam"] {
            assert!(validate_path(Utf8Path::new(path)), "{path}");
        }
        for path in [
            "gleam.gleam",
            "sgleam.gleam",
            "gleam/x.gleam",
            "sgleam/x.gleam",
        ] {
            assert!(!validate_path(Utf8Path::new(path)), "{path}");
        }
    }

    #[test]
    fn scan_imports_finds_what_the_parser_finds() {
        let Libraries { stdlib, sgleam } = Libraries::read();
        for (name, source) in stdlib.iter().chain(&sgleam) {
            let parsed = parse("a.gleam".into(), source).expect("a module of a library");
            let definitions = parsed.module.definitions.iter();
            let imports: Vec<_> = definitions
                .filter_map(|definition| match &definition.definition {
                    Definition::Import(import) => Some(import.module.clone()),
                    _ => None,
                })
                .collect();
            assert_eq!(scan_imports(source).collect::<Vec<_>>(), imports, "{name}");
        }
    }

    #[test]
    fn the_libraries_have_the_modules_that_sgleam_names() {
        let libraries = Libraries::read();
        let check = webassembly_config().check.expect("the checks");
        let files = user_files("", &["sgleam/image"]);
        for module in program_modules(&files).chain([check.module, check.run]) {
            assert!(libraries.get(&module).is_some(), "{module}");
        }
    }

    /// The names of the modules of `build`.
    fn names(build: &WebAssemblyBuild) -> Vec<&str> {
        let modules = build.built().modules().iter();
        modules.map(|module| module.name.as_str()).collect()
    }

    fn user_files(source: &str, library_imports: &[&str]) -> UserFiles {
        UserFiles {
            files: vec![("a.gleam".into(), source.into())],
            library_imports: library_imports
                .iter()
                .copied()
                .map(EcoString::from)
                .collect(),
        }
    }

    #[test]
    fn a_program_has_only_the_modules_that_it_reaches() {
        let files = user_files("pub fn main() { 1 }", &[]);
        let program = WebAssemblyBuild::for_program(&files).expect("compile");
        let program = names(&program);
        assert!(program.contains(&"gleam/string"), "{program:?}");
        for module in ["gleam/set", "sgleam/check", "sgleam/image", "sgleam/world"] {
            assert!(!program.contains(&module), "{module} in {program:?}");
        }
        let check = WebAssemblyBuild::for_check(&files).expect("compile");
        assert_eq!(names(&check), ["a"]);

        let image = user_files("pub fn main() { 1 }", &["sgleam/image"]);
        let check = WebAssemblyBuild::for_check(&image).expect("compile");
        assert!(!names(&check).contains(&"sgleam/internal/display"));
    }

    #[test]
    #[should_panic(expected = "compile only with all the modules of the libraries")]
    fn a_module_that_the_build_lacks_is_a_bug() {
        let files = user_files("import gleam/set\npub fn main() { set.new() }", &[]);
        let _ = WebAssemblyBuild::for_program(&files);
    }

    /// The `smain` is in a file that does not import the module of the type.
    #[test]
    fn a_smain_can_return_a_value_of_a_type_of_another_file() {
        let draw = "fn(_) { image.empty }";
        for (module, value) in [
            ("sgleam/image", "image.empty".to_string()),
            ("sgleam/world", format!("world.create(0, {draw})")),
            ("sgleam/world", format!("world.animation({draw})")),
            (
                "sgleam/mworld",
                "mworld.create(0, min: 1, max: 1, to_image: fn(_, _) { image.empty })".into(),
            ),
        ] {
            let image = "import sgleam/image\n";
            let import = format!("import {module}\n");
            let imports = if import == image { "" } else { &import };
            let value = format!("{image}{imports}pub fn value() {{ {value} }}\n");
            let files = UserFiles {
                files: vec![
                    (
                        "a.gleam".into(),
                        "import b\npub fn smain() { b.value() }".into(),
                    ),
                    ("b.gleam".into(), value.clone()),
                ],
                library_imports: ["sgleam/image".into(), module.into()].into(),
            };
            let build = WebAssemblyBuild::for_program(&files).expect("compile");
            if let Err(error) = crate::webassembly_program::main_program(&build, &[]) {
                panic!("{value}: {error}");
            }
        }
    }

    #[test]
    #[ignore = "compiles a program for each module of the libraries"]
    fn a_program_can_import_each_module_of_the_libraries() {
        let Libraries { stdlib, sgleam } = Libraries::read();
        for module in stdlib.keys().chain(sgleam.keys()) {
            let source = format!("import {module}\npub fn main() {{ 1 }}");
            let files = user_files(&source, &[module]);
            let program = WebAssemblyBuild::for_program(&files)
                .map_err(SgleamError::from)
                .and_then(|build| crate::webassembly_program::main_program(&build, &[]));
            if let Err(error) = program {
                panic!("{module}: {error}");
            }
        }
    }
}
