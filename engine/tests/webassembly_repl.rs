//! A REPL over the engine of WebAssembly. What each input prints is what
//! `sgleam repl` prints.

#![cfg(feature = "wamr")]

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

use engine::host::HostOptions;
use engine::repl::Repl;
use engine::webassembly::{Io, WebAssemblyEngine, new_repl};

/// What the programs print. The REPL prints its own errors on the stderr of
/// the test.
#[derive(Clone, Default)]
struct Output(Rc<RefCell<Vec<u8>>>);

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Session {
    repl: Repl<WebAssemblyEngine>,
    output: Output,
}

impl Session {
    fn new() -> Session {
        let output = Output::default();
        let io = Io {
            stdin: Box::new(std::io::empty()),
            stdout: Box::new(output.clone()),
            stderr: Box::new(std::io::sink()),
        };
        let repl = new_repl(&[], HostOptions::default(), io).expect("a REPL");
        Session { repl, output }
    }

    /// Runs `input`, and returns what it printed.
    #[track_caller]
    fn run(&mut self, input: &str) -> String {
        let result = self.repl.run(input);
        let printed = self.printed();
        assert!(result.is_ok(), "{input}: {printed}");
        printed
    }

    /// Runs `input`, which fails, and returns what it printed.
    #[track_caller]
    fn fail(&mut self, input: &str) -> String {
        let result = self.repl.run(input);
        let printed = self.printed();
        assert!(result.is_err(), "{input}: {printed}");
        printed
    }

    fn printed(&self) -> String {
        String::from_utf8(self.output.0.take()).expect("a text")
    }
}

#[test]
fn a_value_goes_from_an_input_to_the_next() {
    let mut session = Session::new();
    assert_eq!(session.run("1 + 2"), "3\n");
    assert_eq!(session.run("let #(a, b) = #(4, \"x\")"), "#(4, \"x\")\n");
    assert_eq!(session.run("a * 2"), "8\n");
    assert_eq!(session.run("let a = b <> \"y\""), "\"xy\"\n");
    assert_eq!(session.run("#(a, b)"), "#(\"xy\", \"x\")\n");
    assert_eq!(
        session.run("let add = fn(x) { x + 10 }"),
        "//fn(a) { ... }\n"
    );
    assert_eq!(session.run("add(5)"), "15\n");
    assert_eq!(session.run("Nil"), "Nil\n");
}

#[test]
fn a_definition_serves_the_next_inputs() {
    let mut session = Session::new();
    assert_eq!(
        session.run("type Tree {\n  Leaf\n  Node(Tree, Int, Tree)\n}\nfn sum(t) {\n  case t {\n    Leaf -> 0\n    Node(l, v, r) -> sum(l) + v + sum(r)\n  }\n}\nconst one = Node(Leaf, 1, Leaf)"),
        ""
    );
    assert_eq!(session.run("sum(Node(one, 2, one))"), "4\n");
    assert_eq!(
        session.run("let t = Node(one, 2, Leaf)"),
        "Node(Node(Leaf, 1, Leaf), 2, Leaf)\n"
    );
    assert_eq!(session.run("sum(t)"), "3\n");
}

#[test]
fn a_failure_has_its_place_in_the_input() {
    let mut session = Session::new();
    assert_eq!(
        session.fail("let x = 1\npanic as \"oops\""),
        "1\nError at <repl>:2\n  oops\n"
    );
    // The line of a function is the one of the input that defined it.
    session.run("fn f(x) {\n  let assert Ok(y) = x\n  y\n}");
    assert_eq!(
        session.fail("x + 1\nf(Error(2))"),
        "2\nError at <repl>:2\n  Pattern match failed, no pattern matched the value.\n  value: Error(2)\n"
    );
    assert_eq!(session.run("f(Ok(3))"), "3\n");
    assert_eq!(
        session.fail("assert x == 2"),
        "Error at <repl>:1\n  Assertion failed.\n  operator: ==\n  left: 1\n  right: 2\n"
    );
    assert_eq!(session.run("assert x == 1"), "");
}

#[test]
fn a_closure_of_an_earlier_input_fails_in_the_place_of_that_input() {
    let mut session = Session::new();
    session.run("let f = fn(x) {\n  case x {\n    0 -> panic as \"zero\"\n    _ -> x\n  }\n}");
    assert_eq!(session.run("f(1)"), "1\n");
    assert_eq!(session.fail("f(0)"), "Error at <repl>:3\n  zero\n");
    assert_eq!(session.run("f(2)"), "2\n");
}

#[test]
fn an_echo_has_its_place_in_the_input() {
    let mut session = Session::new();
    session.run("fn f(x) {\n  echo x as \"in f\"\n}");
    assert_eq!(session.run("f(1)"), "<repl>:2 in f\n1\n1\n");
    assert_eq!(session.run("let y = echo 2"), "<repl>:1\n2\n2\n");
    // The value is not computed again.
    assert_eq!(session.run("y"), "2\n");
}

#[test]
fn a_stack_overflow_has_its_place_in_the_input() {
    let mut session = Session::new();
    session.run("fn f(x) {\n  1 + f(x)\n}");
    assert_eq!(
        session.fail("f(1)"),
        "Stack overflow\n  at f (<repl>:2)\n  ...\n"
    );
    assert_eq!(session.run("1"), "1\n");
}

#[test]
fn a_color_shows_with_the_name_of_its_module_in_the_session() {
    let mut session = Session::new();
    session.run("import sgleam/color as fill\nimport sgleam/fill as f\nimport gleam/string");
    assert_eq!(session.run("fill.red"), "fill.red\n");
    assert_eq!(
        session.run("fill.rgba(1, 2, 3, 0.5)"),
        "fill.rgba(1, 2, 3, 0.5)\n"
    );
    assert_eq!(
        session.run("let c = #(fill.red, [f.blue])"),
        "#(fill.red, [f.blue])\n"
    );
    // Only the REPL knows the names of the session.
    assert_eq!(session.run("string.inspect(fill.red)"), "\"color.red\"\n");
    assert_eq!(
        session.run("echo fill.red"),
        "<repl>:1\ncolor.red\nfill.red\n"
    );
}

#[test]
fn a_let_that_fails_binds_nothing() {
    let mut session = Session::new();
    session.run("let x = 1");
    session.fail("let x = panic");
    assert_eq!(session.run("x"), "1\n");
    session.fail("let assert Ok(x) = Error(1)");
    assert_eq!(session.run("x"), "1\n");
}

#[test]
fn an_image_and_a_world_show_as_their_kind() {
    let mut session = Session::new();
    session.run("import sgleam/image\nimport sgleam/world");
    assert_eq!(session.run("image.empty"), "Image\n");
    assert_eq!(session.run("let i = image.empty"), "Image\n");
    assert_eq!(
        session.run("let w = world.create(0, fn(_) { image.empty })"),
        "//world\n"
    );
}

#[test]
fn an_input_that_the_target_does_not_have_leaves_the_session() {
    let mut session = Session::new();
    session.run("import sgleam/check");
    session.run("fn f() { check.eq(1, 1) }\nlet x = 1");
    assert_eq!(session.fail("f()"), "");
    assert_eq!(session.fail("let y = f()"), "");
    session.run("fn g() { 99999999999999999999 }");
    assert_eq!(session.fail("g()"), "");
    assert_eq!(session.run("x"), "1\n");
}

#[test]
fn a_shadowed_type_keeps_its_values() {
    let mut session = Session::new();
    session.run("type A { A(Int) }\nlet a = A(1)\nfn n(a: A) { a }");
    session.run("type A { B A(String) }");
    assert_eq!(session.run("#(a, B, A(\"x\"))"), "#(A(1), B, A(\"x\"))\n");
    assert_eq!(session.run("n(a) == a"), "True\n");
}
