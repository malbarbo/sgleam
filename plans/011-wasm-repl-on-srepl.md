# The REPL on WebAssembly, on srepl, in the terminal

Status: draft

A REPL of sgleam that compiles each input to WebAssembly and runs it with
[srepl](https://github.com/malbarbo/srepl), in the native binary, on wasmtime.
It is a command of its own, `sgleam wasm-repl`, and the REPL on QuickJS stays
the default. The browser comes in a later plan, with the same compiler, the
same code of the REPL and the runtime `Host` of srepl.

## Why the terminal first

`plans/009-wasm-browser-repl.md` puts the browser first, and its steps 6 and 7
have the REPL there. The user chose on 2026-12-27 to start in the terminal. The
hard part, one module per input that reaches the values of the earlier ones, is
the same on both, and in the terminal the tests of the REPL that exist run it
without a page. The decision of 009 that the native binary waits still holds
for the default REPL: this plan measures an entry on wasmtime, which is what
that decision waits for, and does not change the default.

## Where it stands

Read in the code on 2026-12-27.

**srepl** has what runs the cells. `Session<R>` links a cell to the names that
the earlier ones published, runs its `run`, and publishes its names when `run`
returns. `Wasmtime` is its runtime, and gives a cell WASI (of `wasmtime-wasi`),
`env.check_interrupt` and `env.wasm_try`, and nothing else. An export that a
cell publishes can be a function, a global, a memory, a table or a tag.

**The REPL of sgleam** (`engine/src/repl.rs`) already gives each input a module
of its own, `replN`, which the later ones import
(`docs/repl-redefinition.md`). It writes no type as text. A `let` goes into a
function `repl_vals`, which computes a tuple once through `repl_memo` of the
JavaScript FFI, and a companion module has one function per name that reads the
tuple. `Repl<E: Engine>` asks two things of its engine to run an input:
`run_main` and `has_var`. It keeps the interfaces of the earlier modules, and
not the modules.

**The compiler** (the branch `sgleam-wasm` of the fork) generates a whole
program from a module and every module it imports, with the generic functions
at each type they are used. Between two programs of today nothing passes:

- No function or global of another instance can be imported with a GC type. A
  function of the environment takes and returns only numbers, `Bool`, `String`
  and `Nil` (`environment.rs`).
- The tag of the exception of a `panic` is of the module (`failure_tag`, in
  `panic.rs`). A closure of an earlier input that fails throws the tag of its
  own module, and the `failure.catch` of a later one lets it go by. The user
  would see an uncaught exception, and a failed `assert` would stop the tests.
- `rec_group_from` (`wasm_types.rs`) puts in a group the types that refer to
  one created after them, or to a type already moved, in the order of their
  creation. The members and the order depend on the program, and two groups
  that differ are other types to wasm.
- A function whose type still has a variable is compiled at the types of its
  uses, but a value exists once. `let xs = []` has no single type.

**The runner** (`engine/src/webassembly/`) gives a program its own WASI, which
knows the frames of a world and the streams, the functions of the module
`sgleam`, and a `wasm_try` that reads the section `gleam.lines` of the one
program it runs.

The cost of an entry is not known. `sgleam wasm` of a program of one line takes
0.29 s in all in the release build that was at hand, against 0.17 s of `sgleam
check`, on a machine with a load of about 50. The difference has the generation
of the program, the compilation by wasmtime and the run, and also what differs
in the start.

## The design

### What crosses between two inputs

Only the values of the `let`s cross. A function, a type or a constant of an
earlier input is compiled again, from its typed module, into the program of
each input that reaches it. That is the decision of 009, and it is what the
backend already does with every import. The result is the same as with one copy,
since a module of Gleam has no state, and a generic function works at a new
type.

The REPL keeps the typed `Module` of each input, since the program needs it, and
not only its interface.

### The function that is computed once

The source that the REPL writes for a `let` stays as it is, without the call of
`repl_memo`: `repl_vals` is a public function without arguments that returns the
tuple. The compiler gets, with the module, two lists of functions of this kind:

- the one that this program **computes**. The first call evaluates its body and
  keeps the value in a mutable global, which starts null and is exported. The
  next calls read the global.
- those that earlier programs computed. The program **reads** each from an
  imported global, with the module `repl` and the name `<module>.<function>`,
  and does not compile the body.

The type of the global is the one of the result of the function, so nothing has
to write a type as text, and `lib/sgleam` declares no external. An imported
global is declared only when the program reaches the function.

This is the interface that the fork gains, as a parameter of
`webassembly::module` and not of `gleam.toml`:

```rust
/// How a program is linked to the programs that ran before it in the same
/// session.
pub struct Session<'a> {
    /// The function that this program computes, if any, whose value it exports.
    pub computes: Option<Once>,
    /// The functions that earlier programs computed.
    pub computed: &'a [Once],
}

/// A function without arguments whose value is computed once in a session.
pub struct Once {
    pub module: EcoString,
    pub function: EcoString,
    /// The type of the value, for a function whose own type has a variable.
    pub type_: Option<Arc<Type>>,
}
```

It names no REPL of sgleam, so that another host can use it. A module without a
`Session` is generated as today, byte by byte.

### The entry point

With a `Session`, the program exports `run`, `[] -> []`, in the place of
`_start`, with the same content: it calls the function of `start` with `main`,
and so prints a failure as `sgleam wasm` does. A failure exits with 1, which
srepl gives back as `Why::Exit(1)`. The input failed, its names are not
published, and the session goes on.

The start section of the module creates the strings and the constants, as today.
It calls no WASI.

### The tag of a failure

The first program of a session that needs the tag defines and exports it, and
the later ones import it, as the name `failure` of the module `repl`. The REPL
runs a first cell that publishes it, compiled from an empty `main`, so that no
input has to know whether it is the first. `Session` gains a field that says if
the program defines the tag or imports it.

### The types

A recursive group is exactly a strongly connected component of the graph of the
types, and its members are in the order of their qualified names, with the
arguments. A type that only refers to a component stays out of it. This changes
the bytes of every program with a recursive type, and not what it does.

A test compiles two programs that create the same types in another order and
compares the groups, and the engine test links them.

### A value whose type has a variable

`let xs = []` has the type of its first use (decided by the user on 2026-11-05,
in 009). The `let` is compiled with its variable as `Never`, printed and kept
out of the published names, and marked as open in the scope. The first input
whose typed code uses it at a type without variables computes it again at that
type, in a cell of its own that runs before, and prints nothing of the REPL. The
name is then fixed at that type, and another type is a type error.

### Compile first, run later

An input is compiled whole before any of it runs (decided by the user on
2026-12-26, in decision 6 of `plans/done/001-first-version.md` of srepl).
Today `io.println("a")` followed by a type error in the same input prints `a`.
It will print only the error, on both REPLs, since the code is the same. The
REPL compiles each item to a module, and then runs them in order. When one
fails, the names of the items after it are not bound.

### What srepl gains

`Wasmtime` gives a cell only WASI and `env`, and its state is `WasiP1Ctx`. It
becomes generic over the state of the language, and takes a function that adds
the imports of the host to the `Linker`. The constructor of today, with
`wasmtime-wasi`, stays for the languages that need nothing else. `Options` gains
the initial size of the GC heap.

### The runner of sgleam

`webassembly/wasmtime.rs` is split in what configures the engine and adds the
functions, which the REPL also uses, and what runs one program. `ProgramState`
lives as long as the session, so a `Loaded` image of an earlier input is still
there. The lines of a stack overflow come from the `gleam.lines` of the cell of
each frame, found by the name of the module.

A Ctrl-C goes on through `host::check_interrupt` and `Ticker`, and not through
the handler of srepl, since the line editor and the displays depend on it. But
`Ticker` ends the process 200 ms after a Ctrl-C that the program does not see,
which would end the session: in the REPL it does not.

### The printer

`repl_print` and `repl_print_binding` of `sgleam_ffi.mjs` get a version in Gleam,
in `lib/sgleam/internal/`, over `inspect` and `display`: an image is drawn, a
world shows as `//world`, and the names of the modules of colors are those that
the session imported.

## Options

- **`srepl::Session` with a `Runtime` written in sgleam**, over
  `webassembly/wasmtime.rs`. It leaves srepl alone, but repeats the
  instantiation, the errors of the linking and the traps, and spython would
  write them again. The way chosen changes srepl once.
- **The `Shell` of srepl.** It replaces `engine/src/shell.rs`, with small
  differences in the help and in the stream of the errors. The REPL on QuickJS
  uses the shell of sgleam too, so the change would touch the default REPL. It
  stays out, and the line goes to `PENDING.md`.
- **Export every function of an input and import it later.** A program would be
  smaller, but a generic function can not cross, so the two ways would live
  together. The step that measures says if the size matters.
- **An external for each value, `@external(webassembly, "repl", "x")`.** The REPL
  would write the type of the value as text, which breaks with a shadowed type.
- **Run every input again.** It repeats the effects.
- **Replace the REPL on QuickJS at once.** It waits for the measurement.

## Steps

Each step ends with its tests and the checks of the project it changes.
"Fork" is `malbarbo/gleam`, and its changes are in the **Gleam compiler**.

1. **Measure an entry**, before the rest: the time to type check, to generate
   the program and to compile it on wasmtime, for an expression, an expression
   with `sgleam/image`, and an expression after 100 definitions, in a release
   build. If an entry takes more than 200 ms, stop and ask the user.
2. **Fork:** the recursive groups by component and by name.
3. **Fork:** `Session`, with the functions computed once, the export `run` and
   the tag.
4. **srepl:** the runtime over the state and the functions of the language.
5. **sgleam:** the REPL compiles an input whole and then runs it, on QuickJS.
6. **sgleam:** the split of `webassembly/wasmtime.rs`, and the engine that runs
   the cells with `srepl::Session`.
7. **sgleam:** the printer in Gleam.
8. **sgleam:** `sgleam wasm-repl [FILE]`, with `-d`, `--quiet`, `:type`, `:time`,
   `:debug` and `:theme`. The tests of the REPL in `cli/tests` run on both, and
   the ones that differ are listed with the reason.
9. **sgleam:** a value whose type has a variable.
10. Measure again, with a session of 1,000 inputs: the time of an entry and the
    memory. Close the plan, and bring 009 up to date.

## Dependencies

`srepl`, from its public repository, with its feature `native`, for `engine`. It
brings `wasmtime-wasi`, which sgleam does not use, unless step 4 puts it behind a
feature of its own.

## Out of this plan

- The browser: the memory that the programs share, since Chromium takes about
  124 instances with a memory, and the call of `env.check_interrupt` at the
  entry of a function, for Stop. In the terminal each program has its own
  memory, and the epoch of wasmtime stops the code.
- WAMR. `sgleam wasm-repl` in a binary with only the feature `wamr` says that it
  needs wasmtime.
- The REPL on QuickJS, which stays the default.
- The runtime imported by the programs (step 2 of 009).
