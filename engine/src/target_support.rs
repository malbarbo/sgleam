//! Finds what keeps a program from running on a target. The compiler only
//! knows that a function does not support the target, and not which of the
//! functions that it uses is missing there.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use ecow::EcoString;
use gleam_core::ast::TypedFunction;
use gleam_core::ast::visit::Visit;
use gleam_core::build::{Module, Target};
use gleam_core::type_::{ModuleValueConstructor, Type, ValueConstructor, ValueConstructorVariant};
use src_span::SrcSpan;

use crate::gleam::{get_function, get_module, is_builtin_module};

/// The name of a function or of a constant, with its module.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct QualifiedName {
    pub module: EcoString,
    pub name: EcoString,
}

impl QualifiedName {
    pub fn of(module: &Module, function: &TypedFunction) -> QualifiedName {
        let (_, name) = function.name.as_ref().expect("a function of a module");
        QualifiedName {
            module: module.name.clone(),
            name: name.clone(),
        }
    }
}

/// The function that `target` does not have and that `function` of `module`,
/// which does not support `target`, uses, directly or through the modules of
/// the user in `modules`. It is the one the fewest uses away, and `function`
/// itself when it has no code for `target`. A function of the library of
/// sgleam or of the stdlib is the answer even when it only uses the one that
/// is missing, as the user knows it and not what is in it.
pub fn missing_function(
    modules: &[Module],
    module: &Module,
    function: &TypedFunction,
    target: Target,
) -> QualifiedName {
    let start = QualifiedName::of(module, function);
    let mut seen = HashSet::from([start.clone()]);
    let mut pending = VecDeque::from([start.clone()]);
    while let Some(user) = pending.pop_front() {
        let mut uses = uses(modules, &user);
        uses.retain(|used| !supports(modules, used, target));
        if uses.is_empty() {
            return user;
        }
        pending.extend(uses.into_iter().filter(|used| seen.insert(used.clone())));
    }
    start
}

/// What the definition of `user` uses, in the order of the code, or nothing
/// when the definition is not of the user.
fn uses(modules: &[Module], user: &QualifiedName) -> Vec<QualifiedName> {
    let mut uses = Uses::default();
    if is_builtin_module(&user.module) {
        return uses.0;
    }
    let Some(module) = get_module(modules, &user.module) else {
        return uses.0;
    };
    let constants = &module.ast.definitions.constants;
    if let Some(function) = get_function(module, &user.name) {
        uses.visit_typed_function(function);
    } else if let Some(constant) = constants.iter().find(|c| c.name == user.name) {
        uses.visit_typed_module_constant(constant);
    }
    uses.0
}

/// Returns `true` if `used` supports `target`, `false` otherwise. A module
/// that is not in `modules` is of the stdlib, which supports the target that
/// it was built for.
fn supports(modules: &[Module], used: &QualifiedName, target: Target) -> bool {
    let value = get_module(modules, &used.module)
        .and_then(|module| module.ast.type_info.values.get(&used.name));
    match value.map(|value| &value.variant) {
        Some(
            ValueConstructorVariant::ModuleFn {
                implementations, ..
            }
            | ValueConstructorVariant::ModuleConstant {
                implementations, ..
            },
        ) => implementations.supports(target),
        _ => true,
    }
}

/// The functions and the constants of modules that a definition uses.
#[derive(Default)]
struct Uses(Vec<QualifiedName>);

impl Uses {
    fn push(&mut self, constructor: &ValueConstructor) {
        if let ValueConstructorVariant::ModuleFn { module, name, .. }
        | ValueConstructorVariant::ModuleConstant { module, name, .. } = &constructor.variant
        {
            self.0.push(QualifiedName {
                module: module.clone(),
                name: name.clone(),
            });
        }
    }
}

impl<'ast> Visit<'ast> for Uses {
    fn visit_typed_expr_var(
        &mut self,
        _location: &'ast SrcSpan,
        constructor: &'ast ValueConstructor,
        _name: &'ast EcoString,
    ) {
        self.push(constructor);
    }

    fn visit_typed_expr_module_select(
        &mut self,
        _location: &'ast SrcSpan,
        _field_start: &'ast u32,
        _type_: &'ast Arc<Type>,
        label: &'ast EcoString,
        module_name: &'ast EcoString,
        _module_alias: &'ast EcoString,
        _constructor: &'ast ModuleValueConstructor,
    ) {
        self.0.push(QualifiedName {
            module: module_name.clone(),
            name: label.clone(),
        });
    }

    fn visit_typed_constant_var(
        &mut self,
        _location: &'ast SrcSpan,
        _module: &'ast Option<(EcoString, SrcSpan)>,
        _name: &'ast EcoString,
        constructor: &'ast Option<Box<ValueConstructor>>,
        _type_: &'ast Arc<Type>,
    ) {
        if let Some(constructor) = constructor {
            self.push(constructor);
        }
    }
}
