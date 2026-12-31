use camino::{Utf8Component, Utf8Path, Utf8PathBuf};
use ecow::EcoString;
use flate2::read::GzDecoder;
use gleam_core::{
    Error, Warning,
    ast::{Definition, TypedFunction, UntypedDefinition},
    build::{
        Mode, Module, NullTelemetry, PackageCompiler, StaleTracker, Target,
        TargetCodegenConfiguration, module_erlang_name,
    },
    codegen::WebAssembly,
    config::{
        PackageConfig, WasmCheck, WasmFailure, WasmFloat, WasmFunction, WasmInt, WebAssemblyConfig,
    },
    diagnostic::Diagnostic,
    error::{DefinedModuleOrigin, FileIoAction, FileIoCause, FileKind},
    io::{FileSystemReader, FileSystemWriter, Stdio, memory::InMemoryFileSystem},
    parse::{Parsed, parse_module},
    paths::ARTEFACT_DIRECTORY_NAME,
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
    collections::{HashSet, VecDeque},
    io::Read,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::SystemTime,
};
use tar::Archive;

use crate::{
    GLEAM_STDLIB,
    error::{SgleamError, show_diagnostics},
};

#[derive(Clone)]
pub struct Project {
    pub fs: InMemoryFileSystem,
    backend: Backend,
    /// The interfaces of the modules that are compiled and have no source in
    /// `source`: the ones of the stdlib, at least.
    compiled: imbl::HashMap<EcoString, ModuleInterface>,
    /// One generator for every package, as an interface keeps the ids of its
    /// type variables and the next package must not reuse them.
    ids: UniqueIdGenerator,
}

/// What a project compiles to.
#[derive(Clone, Copy)]
enum Backend {
    JavaScript,
    WebAssembly,
}

impl Backend {
    fn target(self) -> Target {
        match self {
            Backend::JavaScript => Target::JavaScript,
            Backend::WebAssembly => Target::WebAssembly,
        }
    }

    fn codegen(self) -> TargetCodegenConfiguration {
        match self {
            Backend::JavaScript => TargetCodegenConfiguration::JavaScript {
                emit_typescript_definitions: false,
                emit_source_maps: true,
                prelude_location: Project::prelude().into(),
            },
            // With `programs`, the compiler would give a program for each
            // module, also those of the library of sgleam, and only one runs.
            // `WebAssemblyBuild` asks for that one.
            Backend::WebAssembly => TargetCodegenConfiguration::WebAssembly {
                config: WebAssemblyConfig::default(),
                programs: false,
            },
        }
    }
}

/// The JavaScript target.
impl Default for Project {
    fn default() -> Project {
        Project::new(Backend::JavaScript).0
    }
}

impl Project {
    /// A project with the library of sgleam, and the modules of the stdlib.
    fn new(backend: Backend) -> (Project, Vec<Module>) {
        let mut project = Project {
            fs: InMemoryFileSystem::new(),
            backend,
            compiled: imbl::HashMap::new(),
            ids: UniqueIdGenerator::new(),
        };

        extract_tar(
            &mut project.fs,
            GLEAM_STDLIB,
            format!("{}/src", Project::stdlib_root()).as_ref(),
        )
        .expect("Extract stdlib");

        for path in crate::SgleamLib::iter() {
            let file = crate::SgleamLib::get(&path).expect("Read an embedded sgleam file");
            let content = std::str::from_utf8(&file.data).expect("An embedded sgleam file is utf8");
            project.write_source(&path, content);
        }

        project
            .fs
            .write(Project::prelude(), gleam_core::javascript::PRELUDE)
            .expect("Write a file in memory");
        let mut interfaces = imbl::HashMap::new();
        let stdlib = project.compile_stdlib(&mut interfaces);
        project.compiled = interfaces;
        (project, stdlib)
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

    /// The JavaScript of the user's modules imports the stdlib from
    /// `../gleam_stdlib`, next to their output root.
    fn stdlib_out() -> &'static Utf8Path {
        "/gleam_stdlib".into()
    }

    /// The module that the JavaScript file at `path` holds, or `None` if the
    /// file is not the output of a module.
    pub fn out_module(path: &Utf8Path) -> Option<&str> {
        [Project::out(), Project::stdlib_out()]
            .iter()
            .find_map(|out| path.strip_prefix(out).ok())?
            .as_str()
            .strip_suffix(".mjs")
    }

    /// The interfaces of the stdlib modules, and of the others that have no
    /// source to compile, which a compilation of the user's package starts from.
    pub fn compiled_modules(&self) -> imbl::HashMap<EcoString, ModuleInterface> {
        self.compiled.clone()
    }

    /// The path the compiled JavaScript uses for a source file: relative to the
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

    /// The path of the file `name` under the output root, separated with `/`
    /// as `source_file` is.
    pub fn out_file(name: &str) -> Utf8PathBuf {
        format!("{}/{name}", Project::out()).into()
    }

    /// Beside the output roots, as in a build of `gleam`: a module of the
    /// user may be named `prelude`, and its output would take this path.
    fn prelude() -> &'static Utf8Path {
        "/prelude.mjs".into()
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

    /// Writes the source of `module` after a build has compiled it. The build
    /// keeps a hard link to the source next to the JavaScript, and on a second
    /// build it asks whether the link is the same file, which the file system
    /// in memory does not implement, so the link goes. The cache files go too,
    /// so the module compiles again, whatever the resolution of the clock.
    pub fn rewrite_source(&mut self, module: &EcoString, content: &str) -> Result<(), Error> {
        self.write_source(&format!("{module}.gleam"), content);
        self.fs
            .delete_file(&Project::out_file(&format!("{module}.gleam")))?;
        let cache = module_erlang_name(module);
        for extension in ["cache", "cache_meta"] {
            self.fs.delete_file(&Project::out_file(&format!(
                "{ARTEFACT_DIRECTORY_NAME}/{cache}.{extension}"
            )))?;
        }
        Ok(())
    }

    /// Returns the name of the module the file becomes: its path, minus the
    /// `.gleam`.
    pub fn copy_file_to_source(&mut self, input: &Utf8Path) -> Result<EcoString, Error> {
        let content =
            std::fs::read_to_string(input).map_err(|err| read_error(input.into(), err))?;
        // A module name always separates with `/`, and on Windows a path does
        // not.
        let path = input.as_str().replace('\\', "/");
        self.write_source(&path, &content);
        Ok(path.strip_suffix(".gleam").unwrap_or(&path).into())
    }

    pub fn compile(&mut self, repl: bool) -> Result<Vec<Module>, Error> {
        self.compile_with_modules(
            Rc::new(ConsoleWarningEmitter::with_repl(repl)),
            &mut self.compiled_modules(),
            &mut imbl::HashMap::new(),
        )
    }

    /// Compiles as `compile` does, and drops the warnings.
    pub fn compile_quietly(&mut self) -> Result<Vec<Module>, Error> {
        self.compile_with_modules(
            Rc::new(VectorWarningEmitterIO::new()),
            &mut self.compiled_modules(),
            &mut imbl::HashMap::new(),
        )
    }

    /// The stdlib is its own package, as only `gleam_stdlib` can call the
    /// builtins of the webassembly backend. Its warnings are not the user's.
    fn compile_stdlib(
        &self,
        interfaces: &mut imbl::HashMap<EcoString, ModuleInterface>,
    ) -> Vec<Module> {
        self.compile_package(
            &PackageConfig {
                name: "gleam_stdlib".into(),
                target: self.backend.target(),
                ..Default::default()
            },
            Project::stdlib_root(),
            Project::stdlib_out(),
            Rc::new(NullWarningEmitterIO),
            interfaces,
            &mut imbl::HashMap::new(),
        )
        .expect("Compile the stdlib")
    }

    pub fn compile_with_modules(
        &mut self,
        warnings: Rc<dyn WarningEmitterIO>,
        existing_modules: &mut imbl::HashMap<EcoString, ModuleInterface>,
        defined_modules: &mut imbl::HashMap<EcoString, DefinedModuleOrigin>,
    ) -> Result<Vec<Module>, Error> {
        self.compile_package(
            &self.user_config(),
            Project::root(),
            Project::out(),
            warnings,
            existing_modules,
            defined_modules,
        )
    }

    fn user_config(&self) -> PackageConfig {
        // echo shows a dict only when gleam_stdlib is a dependency.
        PackageConfig {
            target: self.backend.target(),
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
        defined_modules: &mut imbl::HashMap<EcoString, DefinedModuleOrigin>,
    ) -> Result<Vec<Module>, Error> {
        let codegen = self.backend.codegen();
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

        // On WebAssembly nothing reads what the compiler writes: it takes no
        // module from its cache, and `WebAssemblyBuild` makes the program.
        let writes = match self.backend {
            Backend::JavaScript => true,
            Backend::WebAssembly => false,
        };
        compiler.write_metadata = writes;
        compiler.perform_codegen = writes;

        compiler
            .compile(
                &WarningEmitter::new(warnings),
                existing_modules,
                defined_modules,
                &mut StaleTracker::default(),
                &mut HashSet::new(),
                &NullTelemetry,
            )
            .map(|out| out.modules)
            .into_result()
    }
}

/// How a program behaves on WebAssembly, with the functions of the library of
/// sgleam that it calls.
pub(crate) fn webassembly_config() -> WebAssemblyConfig {
    let function = |module: &str, function: &str| {
        Some(WasmFunction {
            module: module.into(),
            function: function.into(),
        })
    };
    WebAssemblyConfig {
        int: WasmInt::Big,
        float: WasmFloat::F64,
        failure: WasmFailure::Exception,
        call_lines: true,
        // Each `assert` of the user's code is a check of its own, which a
        // test counts and goes on from.
        assert: function("sgleam/internal/tests", "run_assert"),
        check: Some(WasmCheck {
            module: "sgleam/check".into(),
            run: "sgleam/internal/check".into(),
        }),
        echo: function("sgleam/internal/inspect", "print"),
        inspect: function("sgleam/internal/inspect", "show"),
        start: function("sgleam/internal/start", "start"),
        // A browser stops no code by itself.
        check_interrupt: cfg!(target_arch = "wasm32"),
        ..Default::default()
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

/// The files of `paths` and of every module they import, directly or not.
pub fn find_imports(paths: Vec<Utf8PathBuf>) -> Result<Vec<Utf8PathBuf>, gleam_core::Error> {
    let mut files: Vec<Utf8PathBuf> = vec![];
    // A path an import led to is only a guess at where the module sits, so it
    // may be missing. The path the caller gave may not be missing.
    let mut pending: VecDeque<_> = paths.into_iter().map(|path| (path, true)).collect();
    while let Some((path, given)) = pending.pop_front() {
        if files.contains(&path) {
            continue;
        }

        let src = match std::fs::read_to_string(&path) {
            Ok(src) => src,
            // Nothing here can compile the import, and the compiler says so
            // at the line that wrote it.
            Err(err) if !given && err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(read_error(path, err)),
        };

        files.push(path.clone());

        let parsed = parse(path, &src)?;

        for definition in &parsed.module.definitions {
            let gleam_core::ast::Definition::Import(import) = &definition.definition else {
                continue;
            };
            if is_builtin_module(import.module.as_str()) {
                continue;
            }
            // A module name separates with `/`, and so does a path here.
            let mut path = Utf8PathBuf::from(import.module.as_str());
            path.set_extension("gleam");
            pending.push_back((path, false));
        }
    }
    Ok(files)
}

/// Parses `src` and drops its warnings.
pub fn parse(path: Utf8PathBuf, src: &str) -> Result<Parsed, Error> {
    let warnings = WarningEmitter::new(Rc::new(VectorWarningEmitterIO::new()));
    parse_module(path.clone(), src, &warnings).map_err(|error| Error::Parse {
        path,
        src: src.into(),
        error: error.into(),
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

pub fn copy_files_and_build(
    project: &mut Project,
    paths: &[Utf8PathBuf],
) -> Result<Built, gleam_core::Error> {
    let files = copy_files(project, paths)?;
    let mut modules = project.compile(false)?;
    modules.retain(|module| !is_builtin_module(&module.name));
    Ok(Built { modules, files })
}

/// Compiles `paths`, and shows the warnings, without running anything. A path
/// that is not a module is an error.
pub fn check(paths: &[Utf8PathBuf]) -> Result<(), SgleamError> {
    let build = WebAssemblyBuild::new(paths)?;
    crate::program::user_modules(paths, build.built())?;
    Ok(())
}

/// Copies each file of `paths` to `project`.
fn copy_files(project: &mut Project, paths: &[Utf8PathBuf]) -> Result<Vec<File>, Error> {
    paths
        .iter()
        .map(|path| {
            let module = validate_path(path)
                .then(|| project.copy_file_to_source(path))
                .transpose()?;
            Ok(File {
                path: path.clone(),
                module,
            })
        })
        .collect()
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
    pub fn new(paths: &[Utf8PathBuf]) -> Result<WebAssemblyBuild, Error> {
        let (mut project, modules) = Project::new(Backend::WebAssembly);
        let files = copy_files(&mut project, paths)?;
        WebAssemblyBuild::build(project, modules, files, false)
    }

    /// The build of no file. The page calls it and not `new`, as the code that reads
    /// a file makes the libc look for the directories of the host, which the page
    /// does not have.
    pub fn empty() -> Result<WebAssemblyBuild, Error> {
        let (project, modules) = Project::new(Backend::WebAssembly);
        WebAssemblyBuild::build(project, modules, vec![], false)
    }

    /// The build of `source` as the file `path`. If `repl`, it hides the warnings
    /// that the REPL hides.
    pub fn of_source(path: &str, source: &str, repl: bool) -> Result<WebAssemblyBuild, Error> {
        let (mut project, modules) = Project::new(Backend::WebAssembly);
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
    ) -> Result<WebAssemblyBuild, Error> {
        let mut interfaces = project.compiled_modules();
        modules.extend(project.compile_with_modules(
            Rc::new(ConsoleWarningEmitter::with_repl(repl)),
            &mut interfaces,
            &mut imbl::HashMap::new(),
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
        // For this target the compiler takes no module from its cache, so it
        // would compile again all the ones whose source it finds.
        project
            .fs
            .delete_directory(Project::source())
            .expect("Delete a directory in memory");
        project.compiled = self.interfaces;
        (project, self.built.modules)
    }

    /// The program that runs the `main` of `module`.
    pub fn program(&self, module: &Module) -> Result<Vec<u8>, Error> {
        self.program_with(module, self.built.modules.iter())
    }

    /// As `program`, where the program can reach `modules`. The last one of two
    /// with the same name is the one that it has.
    fn program_with<'a>(
        &self,
        module: &'a Module,
        modules: impl Iterator<Item = &'a Module> + Clone,
    ) -> Result<Vec<u8>, Error> {
        let out = Project::out();
        let fs = &self.project.fs;
        // The executor runs `wasm-opt`, which the configuration does not ask
        // for, so the one of the file system in memory, which runs nothing,
        // is enough.
        WebAssembly::new(out, webassembly_config(), fs, Stdio::Null).programs(
            fs,
            std::slice::from_ref(module),
            modules,
        )?;
        fs.read_bytes(&out.join(format!("{}.wasm", module.name)))
    }

    /// The program that runs the `main` of a launcher with `source`, which
    /// can import every module of the build.
    pub fn launcher_program(&self, source: &str) -> Result<Vec<u8>, Error> {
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
    ) -> Result<Vec<u8>, Error> {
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
    ) -> Result<Module, Error> {
        let sources = [(LAUNCHER.into(), source.into())];
        let modules = self.compile_over("/launcher".into(), &sources, interfaces)?;
        Ok(modules
            .into_iter()
            .next()
            .expect("the module of the launcher"))
    }

    /// Compiles `sources`, each with the name of its module, in the directory
    /// `root` over `interfaces`, which ends with the new ones. It drops the
    /// warnings, as the user wrote none of the sources.
    fn compile_over(
        &self,
        root: &Utf8Path,
        sources: &[(EcoString, String)],
        interfaces: &mut imbl::HashMap<EcoString, ModuleInterface>,
    ) -> Result<Vec<Module>, Error> {
        for (name, source) in sources {
            let path = root.join("src").join(format!("{name}.gleam"));
            self.project.fs.write(&path, source)?;
        }
        // They have the name of the user's package, as the compiler gives to
        // `tests.run_assert` only the `assert`s of the package of the program.
        // No code of the user can import a launcher, so the build does not keep
        // it.
        self.project.compile_package(
            &self.project.user_config(),
            root,
            &root.join("build"),
            Rc::new(NullWarningEmitterIO),
            interfaces,
            &mut imbl::HashMap::new(),
        )
    }
}

/// The module whose `main` calls the `smain` or the tests of a program on the
/// WebAssembly target.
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

fn extract_tar(fs: &mut InMemoryFileSystem, data: &[u8], dir: &Utf8Path) -> Result<(), Error> {
    let decoder = GzDecoder::new(data);
    let mut arch = Archive::new(decoder);
    let mut buf = vec![];
    for entry in arch.entries().map_err(to_error_stdio)? {
        let mut entry = entry.map_err(to_error_stdio)?;
        let is_dir = entry.header().entry_type().is_dir();
        let entry_path = entry.path().map_err(to_error_stdio)?.into_owned();
        let entry_path = Utf8PathBuf::from_path_buf(entry_path).map_err(to_error_nonutf8_path)?;
        let path = Utf8PathBuf::from(format!("{dir}/{entry_path}"));
        if is_dir {
            fs.mkdir(&path)?;
        } else {
            buf.clear();
            entry.read_to_end(&mut buf).map_err(to_error_stdio)?;
            fs.write_bytes(&path, &buf)?;
        }
    }
    Ok(())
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
}
