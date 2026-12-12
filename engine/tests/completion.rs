//! What the repl offers to complete, which is the scope it holds, read from
//! the outside. These drive the repl in the test's own process; what it prints
//! goes to the test log, which libtest only shows for a test that failed.

use engine::{
    gleam::{Project, get_module},
    host::HostOptions,
    quickjs::QuickJsEngine,
    repl::Repl,
    shell::Shell,
};
use indoc::indoc;

fn new_repl() -> Repl<QuickJsEngine> {
    let project = Project::default();
    let engine =
        QuickJsEngine::new(project.fs.clone(), HostOptions::default()).expect("start the engine");
    Repl::new(project, None, engine)
}

fn new_repl_with_source(source: &str) -> Repl<QuickJsEngine> {
    let mut project = Project::default();
    project.write_source("user.gleam", source);
    let modules = project.compile(true).expect("compile user module");
    let module = get_module(&modules, "user");
    let engine =
        QuickJsEngine::new(project.fs.clone(), HostOptions::default()).expect("start the engine");
    Repl::new(project, module, engine)
}

/// An input of a setup has to work, or what it was setting up is not what the
/// test goes on to read.
fn run(repl: &mut Repl<QuickJsEngine>, input: &str) {
    assert!(repl.run(input).is_ok(), "{input:?} did not run");
}

fn completions_matching(repl: &Repl<QuickJsEngine>, prefix: &str) -> Vec<String> {
    repl.completions()
        .into_iter()
        .filter(|c| c.starts_with(prefix))
        .collect()
}

#[test]
fn completion_no_module_before_import() {
    let repl = new_repl();
    let c = repl.completions();
    assert!(!c.contains(&"int".to_string()));
    assert!(completions_matching(&repl, "int.").is_empty());
}

#[test]
fn completion_qualified_names() {
    let mut repl = new_repl();
    run(&mut repl, "import gleam/int");
    run(&mut repl, "import gleam/option");
    let c = completions_matching(&repl, "int.");
    assert!(c.contains(&"int.to_string".to_string()));
    assert!(c.contains(&"int.add".to_string()));
    let c = completions_matching(&repl, "option.");
    assert!(c.contains(&"option.Some".to_string()));
    assert!(c.contains(&"option.None".to_string()));
}

#[test]
fn completion_after_let() {
    let mut repl = new_repl();
    run(&mut repl, "let my_var = 42");
    let c = completions_matching(&repl, "my_");
    assert_eq!(c, vec!["my_var"]);
}

#[test]
fn completion_after_fn() {
    let mut repl = new_repl();
    run(&mut repl, "fn my_func(x) { x + 1 }");
    let c = completions_matching(&repl, "my_");
    assert_eq!(c, vec!["my_func"]);
}

#[test]
fn completion_after_import_alias() {
    let mut repl = new_repl();
    run(&mut repl, "import gleam/int as i");
    let c = completions_matching(&repl, "i.");
    assert!(c.contains(&"i.to_string".to_string()));
    assert!(c.contains(&"i.add".to_string()));
    assert!(completions_matching(&repl, "int.").is_empty());
}

#[test]
fn completion_after_import_new_module() {
    let mut repl = new_repl();
    assert!(completions_matching(&repl, "system.unix_time_ms").is_empty());
    run(&mut repl, "import sgleam/internal/system");
    let c = completions_matching(&repl, "system.unix_time_ms");
    assert!(
        c.contains(&"system.unix_time_ms".to_string()),
        "expected system.unix_time_ms after importing sgleam/internal/system, got: {c:?}"
    );
}

#[test]
fn completion_after_import_unqualified() {
    let mut repl = new_repl();
    run(&mut repl, "import gleam/int.{to_string}");
    let c = completions_matching(&repl, "to_string");
    assert_eq!(c, vec!["to_string"]);
}

#[test]
fn completion_fn_with_module_name() {
    let mut repl = new_repl();
    run(&mut repl, "import gleam/int");
    run(&mut repl, "fn int() { 1 }");
    let c = completions_matching(&repl, "int.");
    assert!(
        c.contains(&"int.to_string".to_string()),
        "expected int.* completions after fn int(), got: {c:?}"
    );
    assert!(repl.completions().contains(&"int".to_string()));
}

#[test]
fn completion_user_module_names() {
    let repl = new_repl_with_source(indoc! {"
        pub const one = 1

        pub type Three {
          Num3
        }
    "});
    let c = repl.completions();
    assert!(c.contains(&"one".to_string()));
    assert!(c.contains(&"Three".to_string()));
    assert!(c.contains(&"Num3".to_string()));
    assert!(c.contains(&"user.one".to_string()));
}

#[test]
fn completion_of_what_cannot_stand_alone_carries_a_space() {
    let shell = Shell::new(new_repl());
    let c = shell.completions();
    // The completion hands over a keyword that opens something ready for what
    // follows, exactly as it hands over a command that takes an argument.
    for name in ["import ", "let ", "case ", "pub ", ":type "] {
        assert!(c.contains(&name.to_string()), "expected {name:?}");
    }
    // The completion hands over a keyword that stands on its own as it is:
    // after `Ok` comes a `(`, and after `todo` comes nothing.
    for name in ["Ok", "todo", "fn", ":quit"] {
        assert!(c.contains(&name.to_string()), "expected {name:?}");
    }
}
