//! A REPL over the engine of WebAssembly. What each input prints is what
//! `sgleam repl` prints.

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

use engine::gleam::WebAssemblyBuild;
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
        let build = WebAssemblyBuild::empty().expect("a build");
        let repl = new_repl(build, HostOptions::default(), io).expect("a REPL");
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

/// The printer takes no stack for the depth of a value, and does not copy the
/// text of what is inside at each level.
#[test]
fn a_value_with_many_levels_prints() {
    let mut session = Session::new();
    session.run("import gleam/string");
    session.run("type Deep { E N(Deep) T(#(Int, Deep)) L(List(Deep)) }");
    session.run(
        "fn nest(n: Int, deep: Deep) -> Deep {
           case n {
             0 -> deep
             _ -> nest(n - 1, N(T(#(1, L([deep])))))
           }
         }",
    );
    assert_eq!(session.run("nest(1, E)"), "N(T(#(1, L([E]))))\n");
    // Each turn of `nest` adds 17 bytes and five levels.
    assert_eq!(
        session.run("string.length(string.inspect(nest(50_000, E)))"),
        "850001\n"
    );
}

/// Two functions print the same text, so a mock that compared the text of the
/// items would take one for the other.
#[test]
fn a_random_mock_compares_functions() {
    let mut session = Session::new();
    session.run("import gleam/list");
    session.run("import sgleam/random");
    session.run("type Op { Op(name: String, run: fn(Int, Int) -> Int) }");
    session.run("fn add(a: Int, b: Int) { a + b }\nfn sub(a: Int, b: Int) { a - b }");
    session.run(
        "fn picks(expected, items) {
           let assert [first, ..] = expected
           let gen = random.mock([random.pick_returns(expected, Ok(first))])
           random.pick(gen, items).0 == Ok(first)
         }
         fn shuffles(expected, items) {
           let gen = random.mock([random.shuffle_returns(expected, expected)])
           random.shuffle(gen, items).0 == expected
         }",
    );
    for draw in ["picks", "shuffles"] {
        for same in [
            "[add, sub], [add, sub]",
            "[Op(\"f\", add)], [Op(\"f\", add)]",
            "[#(1, 2.5)], [#(1, 2.5)]",
        ] {
            assert_eq!(session.run(&format!("{draw}({same})")), "True\n", "{same}");
        }
        for other in ["[add], [sub]", "[Op(\"f\", add)], [Op(\"f\", sub)]"] {
            let printed = session.fail(&format!("{draw}({other})"));
            assert!(
                printed.contains("random.mock: expected random."),
                "{printed}"
            );
        }
    }

    // The mock and the draw are of two programs.
    session.run("let functions = [add, sub]");
    session.run("let gen = random.mock([random.pick_returns(functions, list.last(functions))])");
    assert_eq!(
        session.run("random.pick(gen, functions).0 == list.last(functions)"),
        "True\n"
    );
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
    session.run("@external(javascript, \"./a.mjs\", \"g\")\nfn g() -> Int");
    session.run("fn f() { g() }\nlet x = 1");
    assert_eq!(session.fail("f()"), "");
    assert_eq!(session.fail("let y = f()"), "");
    session.run("type T(a) { T(a, T(#(a, a))) E }\nfn g() { T(1, E) }");
    assert_eq!(session.fail("g()"), "");
    assert_eq!(session.run("x"), "1\n");
}

/// A check in an input, in a function, in a value, and one that fails with a
/// panic or a stack overflow. Each shows the input and the line of the user.
#[test]
fn a_check_shows_its_place_in_the_input() {
    let mut session = Session::new();
    session.run("import sgleam/check\nfn boom() -> Int { panic as \"boom\" }");
    assert_eq!(session.run("check.eq(1, 1)"), "True\n");
    assert_eq!(
        session.run("check.eq(1, 2)"),
        "Failure at <repl>:1\n  Actual  : 1\n  Expected: 2\nFalse\n"
    );
    session.run("fn f(x) {\n  check.true(x)\n}\nlet g = check.false");
    assert_eq!(
        session.run("f(False)"),
        "Failure at <repl>:2\n  Actual  : False\n  Expected: True\nFalse\n"
    );
    assert_eq!(
        session.run("g(True)"),
        "Failure at <repl>:4\n  Actual  : True\n  Expected: False\nFalse\n"
    );
    assert_eq!(
        session.run("check.eq(boom(), 1)"),
        "Error at <repl>:2\n  boom\nFalse\n"
    );
    session.run("fn down(n) -> Int { 1 + down(n + 1) }");
    assert_eq!(
        session.run("check.eq(down(1), 1)"),
        "Error at <repl>:1\n  Maximum call stack size exceeded\nFalse\n"
    );
}

#[test]
fn a_shadowed_type_keeps_its_values() {
    let mut session = Session::new();
    session.run("type A { A(Int) }\nlet a = A(1)\nfn n(a: A) { a }");
    session.run("type A { B A(String) }");
    assert_eq!(session.run("#(a, B, A(\"x\"))"), "#(A(1), B, A(\"x\"))\n");
    assert_eq!(session.run("n(a) == a"), "True\n");
}

#[test]
fn a_value_with_an_open_type_works_at_each_type() {
    let mut session = Session::new();
    assert_eq!(session.run("let xs = []"), "[]\n");
    assert_eq!(session.run("[1, ..xs] [\"a\", ..xs]"), "[1]\n[\"a\"]\n");
    assert_eq!(session.run("[2, ..xs]"), "[2]\n");
    assert_eq!(session.run("[\"b\", ..xs]"), "[\"b\"]\n");
    assert_eq!(session.run("xs"), "[]\n");

    session.run("let id = fn(x) { x }");
    assert_eq!(session.run("id(1) id(\"a\")"), "1\n\"a\"\n");

    session.run("fn put(x) { [x, ..xs] }");
    assert_eq!(session.run("#(put(1), put(\"a\"))"), "#([1], [\"a\"])\n");
}

#[test]
fn an_echo_in_an_open_let_prints_once() {
    let mut session = Session::new();
    session.run("fn say(x) { echo x }");
    assert_eq!(
        session.run("let #(n, xs) = #(say(1), { echo 2 [] })"),
        "<repl>:1\n1\n<repl>:1\n2\n#(1, [])\n"
    );
    assert_eq!(session.run("n"), "1\n");
    assert_eq!(session.run("[3, ..xs]"), "[3]\n");
    session.run("let ys = xs");
    assert_eq!(session.run("[4, ..ys]"), "[4]\n");
    session.run("let f = fn(x: Int) { say(x) }");
    assert_eq!(session.run("let zs = { f(5) [] }"), "<repl>:1\n5\n[]\n");
    assert_eq!(session.run("[6, ..zs]"), "[6]\n");
    // A function that the `let` bound prints when it is called.
    assert_eq!(
        session.run("let g = fn(x) { echo x }\ng(7)"),
        "//fn(a) { ... }\n<repl>:1\n7\n7\n"
    );
}

/// A random number shows that a use does not compute the value again.
#[test]
fn an_open_let_is_computed_once() {
    let mut session = Session::new();
    session.run(
        "import gleam/int\nimport gleam/dict.{type Dict}\nimport gleam/option.{type Option, None}",
    );
    session.run("fn make() { #(Ok(int.random(1_000_000_000)), [], None, dict.new()) }");
    session.run("let value = make()");
    let number = session.run("value.0");
    for type_ in ["Int", "String", "Nil", "List(Float)", "fn(Int) -> Int"] {
        session.run(&format!(
            "fn number(v: #(Result(Int, {type_}), List({type_}), Option({type_}), \
             Dict({type_}, {type_}))) {{ v.0 }}"
        ));
        assert_eq!(session.run("number(value)"), number, "{type_}");
    }
}

/// The first program prints the values, in the memory that all the programs
/// share, and the text makes it grow while another program runs.
#[test]
fn a_text_grows_the_memory_of_the_session() {
    let mut session = Session::new();
    session.run("import gleam/string\nlet name = \"é\"\nlet number = 1.5");
    for size in [3_000_000, 9_000_000] {
        let printed = session.run(&format!("string.repeat(\"a\", {size})"));
        assert_eq!(printed.len(), size + "\"\"\n".len());
        assert_eq!(session.run("#(name, number)"), "#(\"é\", 1.5)\n");
        assert_eq!(
            session.run("string.length(string.repeat(name, 1_000_000))"),
            "1000000\n"
        );
    }
}

/// The limit of an `Int` of any size, of 4194240 bits.
#[test]
fn an_int_that_is_too_large_fails() {
    let mut session = Session::new();
    session.run("import gleam/int\nfn f(n) { int.bitwise_shift_left(1, n) }");
    assert_eq!(session.run("f(4_194_239) > 0"), "True\n");
    assert_eq!(
        session.fail("f(4_194_240)"),
        "Error at gleam/int.gleam (bitwise_shift_left:781)\n  Int overflow.\n"
    );
    assert_eq!(session.run("f(64)"), "18446744073709551616\n");
}

/// A function with a name is the same in every input, and each evaluation of an
/// `fn` makes another one.
#[test]
fn a_function_is_equal_to_itself_in_a_later_input() {
    let mut session = Session::new();
    session.run("import gleam/dict\nimport gleam/int\nimport gleam/set");
    session.run("fn add(a, b) { a + b }\nfn id(x) { x }\nfn p() { fn(x: Int) { x } }");
    session.run("type W { W(Int) }\nconst constant = add");
    session.run("let f = add");
    session.run("let g = int.add");
    session.run("let w = W");
    session.run("let i: fn(Int) -> Int = id");
    session.run("let d = dict.from_list([#(add, 1)])");
    session.run("let s = set.from_list([add])");
    session.run("let q = p()");
    session.run("let k = fn(x) { x }");
    for input in [
        "f == add",
        "f == constant",
        "g == int.add",
        "w == W",
        "i == id",
        "dict.get(d, add) == Ok(1)",
        "set.contains(s, add)",
        "q == q",
        "k == k",
        "{ let a: fn(Int) -> Int = k a == k }",
    ] {
        assert_eq!(session.run(input), "True\n", "{input}");
    }
    session.run("let at_int: fn(Int) -> Int = k");
    assert_eq!(session.run("at_int == k"), "True\n");
    assert_eq!(session.run("q == p()"), "False\n");
    // Another function with the name of the first one.
    session.run("fn add(a, b) { a + b }");
    assert_eq!(session.run("f == add"), "False\n");
    assert_eq!(session.run("f(1, 2) + add(1, 2)"), "6\n");
}

/// Both take an `Int` and give a `String`, and the REPL has its own
/// `string.inspect`.
#[test]
fn two_functions_of_the_library_are_different() {
    let mut session = Session::new();
    session.run("import gleam/int\nimport gleam/string");
    session.run("let f: fn(Int) -> String = string.inspect");
    assert_eq!(session.run("f == string.inspect"), "True\n");
    assert_eq!(session.run("f == int.to_string"), "False\n");
}

/// An input that fails gives no function to the next ones.
#[test]
fn a_function_that_an_input_that_fails_uses() {
    let mut session = Session::new();
    session.run("fn add(a, b) { a + b }");
    session.fail("let f = { let g = add echo g == add panic as \"no\" add }");
    session.run("let f = add");
    assert_eq!(session.run("f == add"), "True\n");
}

#[test]
fn the_state_goes_from_an_input_to_the_next() {
    let mut session = Session::new();
    session.run("import gleam/dynamic\nimport gleam/wasm/global");
    session.run("global.set(\"test\", dynamic.int(1))");
    assert_eq!(
        session.run("global.get(\"test\") == Ok(dynamic.int(1))"),
        "True\n"
    );
}

/// The function of a value at one type can be of an input that exports nothing,
/// as an earlier one had the place for it and did not compute it.
#[test]
fn a_function_of_an_input_that_exports_nothing_has_its_place() {
    let mut session = Session::new();
    session.run("fn deep(n) -> Int {\n  1 + deep(n)\n}");
    session.run("let k = fn(x) { #(deep(1), x) }");
    session.run(
        "fn kept() -> List(fn(Int) -> #(Int, Int)) { [k] }\nfn keep(b) { case b { True -> kept() False -> [] } }",
    );
    assert_eq!(session.run("keep(False)"), "[]\n");
    assert_eq!(session.run("keep(True) == keep(True)"), "True\n");
    assert_eq!(
        session.fail("case keep(True) { [f] -> f(1) _ -> #(0, 0) }"),
        "Stack overflow\n  at deep (<repl>:2)\n  ...\n"
    );
}
