//! What the repl hands the runtime to place a line of a module it wrote. A map
//! is as long as its module and stays for the rest of the session, so only a
//! module with places to reach goes over. These drive the repl in the test's
//! own process, over an engine that runs nothing and remembers what the repl
//! told it.

use std::{cell::RefCell, rc::Rc, time::Duration};

use gleam_core::{build::Module, webassembly::Once};

use engine::{
    engine::{Engine, ReplFile, ReplRun},
    error::SgleamError,
    gleam::WebAssemblyBuild,
    repl::Repl,
};

/// `run` takes `&self`, and the repl clones the engine to snapshot itself,
/// so an `Rc` holds what the repl told it — which is also what keeps a rollback
/// from taking it back, as a rollback does not take back a real run either.
#[derive(Clone)]
struct Recorder {
    handed: Rc<RefCell<Vec<ReplFile>>>,
}

impl Engine for Recorder {
    fn add_modules(&self, _modules: Vec<Module>) {}

    fn run(&self, _module: &str, run: ReplRun) -> Result<Duration, SgleamError> {
        self.handed.borrow_mut().extend(run.files);
        Ok(Duration::ZERO)
    }

    // Nothing ran, so nothing raised before the run could remember the value.
    fn has_value(&self, _value: &Once) -> bool {
        true
    }
}

fn run(repl: &mut Repl<Recorder>, input: &str) {
    assert!(repl.run(input).is_ok(), "{input:?} did not run");
}

fn handed_over_paths(repl: &Repl<Recorder>) -> Vec<String> {
    repl.engine()
        .handed
        .borrow()
        .iter()
        .map(|file| file.path.clone())
        .collect()
}

#[test]
fn the_runtime_is_told_of_the_modules_it_can_reach() {
    let recorder = Recorder {
        handed: Rc::default(),
    };
    let build = WebAssemblyBuild::empty().expect("compile the library");
    let (project, _) = build.into_parts();
    let mut repl = Repl::new(project, None, recorder);
    run(&mut repl, "fn f() { 1 }");
    run(&mut repl, "import gleam/int");
    run(&mut repl, "import gleam/float");
    run(&mut repl, "let x = f()");
    run(&mut repl, "x");

    // `repl2_1` and `repl3_1` are what checked the two imports.
    assert_eq!(
        handed_over_paths(&repl),
        [
            "src/repl1.gleam",
            "src/repl4.gleam",
            "src/repl4_1.gleam",
            "src/repl4_1_value.gleam",
            "src/repl4_1_main.gleam",
            "src/repl5_1.gleam",
            "src/repl5_1_main.gleam"
        ]
    );
}
