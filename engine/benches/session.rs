//! Runs a session of the REPL with many inputs of one kind, and prints the
//! memory that the process keeps after it. `cargo bench --bench session -- let
//! 320` runs 320 inputs of the kind `let`; with `perf stat -e instructions:u` on
//! the binary, it gives the instructions too.

use engine::{
    gleam::WebAssemblyBuild,
    host::HostOptions,
    webassembly::{Io, new_repl},
};

const DEFINITIONS: &str = "fn add(a, b) { a + b }
fn sub(a, b) { a - b }
fn call(f: fn(Int, Int) -> Int, a) { let fs = [f] case fs { [f] -> f(a, 1) _ -> 0 } }";

/// The input `number` of the kind `kind`.
fn input(kind: &str, number: usize) -> String {
    match kind {
        "none" => format!("{number} + 1"),
        "named" => format!("call(add, {number}) + call(sub, {number})"),
        "expression" => format!("call(fn(a, b) {{ a * b + {number} }}, {number})"),
        "let" => format!("let f{number} = fn(a, b) {{ a * b + {number} }}"),
        "let_named" => format!("let f{number} = #(add, sub)"),
        _ => panic!("no kind of input named {kind}"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .collect();
    let [kind, count] = args.as_slice() else {
        panic!("the arguments are the kind of the inputs and how many they are");
    };
    let count: usize = count.parse().expect("the number of inputs");
    let io = Io {
        stdin: Box::new(std::io::empty()),
        stdout: Box::new(std::io::sink()),
        stderr: Box::new(std::io::stderr()),
    };
    let build = WebAssemblyBuild::empty().expect("a build");
    let mut repl = new_repl(build, HostOptions::default(), io).expect("a REPL");
    repl.run(DEFINITIONS).expect("the definitions");
    for number in 0..count {
        repl.run(&input(kind, number)).expect("an input that runs");
    }
    let status = std::fs::read_to_string("/proc/self/status").expect("the status of a process");
    let memory = status.lines().find(|line| line.starts_with("VmRSS"));
    println!("{kind} {count}: {}", memory.expect("the resident memory"));
}
