//! What a file of the user has to run: its `main` or `smain`, and its
//! examples. Nothing here depends on what runs it.

use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};

use gleam_core::{
    ast::TypedFunction,
    build::{Module, Origin, Target},
    type_::{self, Type},
};

use crate::{
    error::SgleamError,
    gleam::{Built, fn_type_to_string, get_function},
    target_support::{QualifiedName, missing_function},
};

/// A module to run.
#[derive(Clone, Copy)]
pub struct Program<'a> {
    /// The modules of the user that `module` can import, and `module` too.
    /// The ones of the library can also be here.
    pub modules: &'a [Module],
    pub module: &'a Module,
    /// The path that the user gave, which names the module in an error.
    pub path: &'a Utf8Path,
}

impl<'a> Program<'a> {
    /// The first file of `built`. The rest are what it imports.
    pub(crate) fn first(built: &'a Built) -> Result<Program<'a>, SgleamError> {
        let (path, module) = built.files().next().expect("a path to run");
        match module {
            Some(module) => Ok(Program {
                modules: built.modules(),
                module,
                path,
            }),
            None => Err(SgleamError::NotAModule { path: path.into() }),
        }
    }
}

/// The entry point sgleam adds to gleam's `main`, which a launcher
/// imports by this name.
pub const SMAIN: &str = "smain";

/// What an `smain` receives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmainKind {
    NoArgument,
    /// The whole stdin.
    Stdin,
    StdinLines,
    /// The env, which has the command-line arguments.
    Env,
}

/// The function that a run of a file calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryPoint {
    Main,
    Smain(SmainKind),
}

impl EntryPoint {
    pub fn name(self) -> &'static str {
        match self {
            EntryPoint::Main => "main",
            EntryPoint::Smain(_) => SMAIN,
        }
    }
}

/// A signature of `smain` that a run accepts.
pub struct SmainSignature {
    /// Returns `true` if `smain` with these argument types has this
    /// signature, `false` otherwise.
    accepts: fn(&[Arc<Type>]) -> bool,
    kind: SmainKind,
    /// How the error for an invalid `smain` shows the signature.
    pub text: &'static str,
}

pub const SMAIN_SIGNATURES: &[SmainSignature] = &[
    SmainSignature {
        accepts: |args| args.is_empty(),
        kind: SmainKind::NoArgument,
        text: "fn() -> a",
    },
    SmainSignature {
        accepts: |args| matches!(args, [arg] if arg.same_as(&type_::string())),
        kind: SmainKind::Stdin,
        text: "fn(String) -> a",
    },
    SmainSignature {
        accepts: |args| matches!(args, [arg] if arg.same_as(&type_::list(type_::string()))),
        kind: SmainKind::StdinLines,
        text: "fn(List(String)) -> a",
    },
    SmainSignature {
        accepts: |args| {
            matches!(args, [arg] if arg.named_type_name()
                .is_some_and(|(module, name)| module == "sgleam/env" && name == "Env"))
        },
        kind: SmainKind::Env,
        text: "fn(Env) -> a",
    },
];

/// The `main` or the `smain` of `program` on `target`, which receives `args`.
pub(crate) fn entry_point(
    program: Program,
    target: Target,
    args: &[String],
) -> Result<EntryPoint, SgleamError> {
    let Program { module, path, .. } = program;
    let main = get_main(program, target).map_err(|err| match err {
        SgleamError::Gleam(gleam_core::Error::ModuleDoesNotHaveMainFunction { module, .. }) => {
            SgleamError::NoMainFunction {
                module,
                path: path.into(),
            }
        }
        SgleamError::Gleam(gleam_core::Error::MainFunctionDoesNotSupportTarget { .. }) => {
            let main = get_function(module, EntryPoint::Main.name()).expect("a main function");
            not_supported(program, main, target, "sgleam run")
        }
        err => err,
    })?;
    if !args.is_empty() && main != EntryPoint::Smain(SmainKind::Env) {
        return Err(SgleamError::ArgsWithoutEnv {
            path: path.into(),
            has_smain: main != EntryPoint::Main,
        });
    }
    Ok(main)
}

fn get_main(program: Program, target: Target) -> Result<EntryPoint, SgleamError> {
    let smain = match get_smain(program, target) {
        r @ Ok(_) | r @ Err(SgleamError::InvalidSMain { .. }) => return r,
        smain => smain,
    };
    match program.module.ast.type_info.get_main_function(target) {
        Ok(_) => Ok(EntryPoint::Main),
        // Without a `main` to run, the error says what is wrong with the
        // `smain`, when there is one.
        Err(
            gleam_core::Error::ModuleDoesNotHaveMainFunction { .. }
            | gleam_core::Error::MainFunctionIsPrivate { .. },
        ) if matches!(
            smain,
            Err(SgleamError::PrivateSmain { .. } | SgleamError::TargetNotSupported { .. })
        ) =>
        {
            smain
        }
        Err(err) => Err(err.into()),
    }
}

fn get_smain(program: Program, target: Target) -> Result<EntryPoint, SgleamError> {
    let module = program.module;
    let smain = get_function(module, SMAIN).ok_or_else(|| {
        gleam_core::Error::ModuleDoesNotHaveMainFunction {
            module: module.name.clone(),
            origin: Origin::Src,
        }
    })?;

    if !smain.publicity.is_importable() {
        return Err(SgleamError::PrivateSmain {
            module: module.name.clone(),
        });
    }

    if !smain.implementations.supports(target) {
        return Err(not_supported(program, smain, target, "sgleam run"));
    }

    let types = smain
        .arguments
        .iter()
        .map(|arg| arg.type_.clone())
        .collect::<Vec<_>>();
    match SMAIN_SIGNATURES
        .iter()
        .find(|signature| (signature.accepts)(&types))
    {
        Some(signature) => Ok(EntryPoint::Smain(signature.kind)),
        None => Err(SgleamError::InvalidSMain {
            module: module.name.clone(),
            signature: fn_type_to_string(module, &types[..], smain.return_type.clone()).into(),
        }),
    }
}

/// The error of a `function` of `program` that does not support `target`.
/// `command` runs the function on the JavaScript target.
pub(crate) fn not_supported(
    program: Program,
    function: &TypedFunction,
    target: Target,
    command: &'static str,
) -> SgleamError {
    let Program {
        modules,
        module,
        path,
    } = program;
    let on_javascript = function.implementations.supports(Target::JavaScript);
    SgleamError::TargetNotSupported {
        path: path.into(),
        function: QualifiedName::of(module, function),
        missing: missing_function(modules, module, function, target),
        target,
        command: on_javascript.then_some(command),
    }
}

/// The `_examples` functions of `module` that a program can import, in the
/// order of their names. One that takes arguments is an error, since nothing
/// gives them to it. The error names the module by `path`.
pub fn examples<'a>(
    module: &'a Module,
    path: &Utf8Path,
) -> Result<Vec<(&'a str, &'a TypedFunction)>, SgleamError> {
    let mut examples: Vec<_> = module
        .ast
        .definitions
        .functions
        .iter()
        .filter(|f| f.publicity.is_importable())
        .filter_map(|f| Some((f.name.as_ref()?.1.as_str(), f)))
        .filter(|(name, _)| name.ends_with("_examples"))
        .collect();
    examples.sort_unstable_by_key(|(name, _)| *name);
    match examples.iter().find(|(_, f)| !f.arguments.is_empty()) {
        Some((name, _)) => Err(SgleamError::ExamplesWithArguments {
            path: path.into(),
            name: (*name).into(),
        }),
        None => Ok(examples),
    }
}

/// Finds an invalid example before the first one runs.
pub(crate) fn check_examples(modules: &[(&Utf8Path, &Module)]) -> Result<(), SgleamError> {
    for (path, module) in modules {
        examples(module, path)?;
    }
    Ok(())
}

/// The modules that `user_files` became, with their paths, in the order of
/// `built`. A file that did not become a module is an error, since a run
/// that skips it would pass without running its examples.
pub(crate) fn user_modules<'a>(
    user_files: &[Utf8PathBuf],
    built: &'a Built,
) -> Result<Vec<(&'a Utf8Path, &'a Module)>, SgleamError> {
    let mut modules = built.with_paths();
    modules.retain(|(path, _)| user_files.iter().any(|file| file == path));
    match user_files
        .iter()
        .find(|file| !modules.iter().any(|(path, _)| path == file))
    {
        Some(file) => Err(SgleamError::NotAModule { path: file.clone() }),
        None => Ok(modules),
    }
}
