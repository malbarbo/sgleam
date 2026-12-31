# The sgleam package on the WebAssembly target

Status: done on 2026-12-31, from 975ed79fe. The last part landed in
`plans/done/014-remove-quickjs.md`.

Reviewed by three subagents (compiler, needs, simplicity). "Where it stands"
says what existed on 2026-12-11, and "What landed" what came after. The sections
between them keep the text of the proposal, so "Today" there is the day it was
written.

The `sgleam` package (`lib/sgleam/*.gleam`) keeps the JavaScript
implementation and gains a WebAssembly implementation. Each JavaScript
`@external` gets an `@external(webassembly, ...)` or a Gleam body next to
it. The document lists what the package needs on WebAssembly and, for each
need, the layer that solves it.

## Where it stands

Checked against the code on 2026-12-11. The commits of the compiler are in the
`sgleam-wasm` branch of the Gleam fork.

| Item | State |
|---|---|
| C1, catch a failure | Done (`c1100347b`), with the details of the failure (`a6fd3c307`) |
| C2, `echo` and `inspect` | Done (`9fada6ff6`, `f3a45dd8f`), with `sgleam/internal/inspect` |
| C3, equality and hash per type | Open. A type without constructors is still a JS value |
| C4, each `assert` in a function | Done (`60bf33ddf`). `check.run` also takes the file, the function and the line (`eccea31c0`) |
| C5, `libm` functions | Done (`7c1ca8787`), in `gleam/wasm/math` |
| C6, global mutable state | Done (`2e2f9fe8a`), in `gleam/wasm/global` |
| C7, trap inside a test | Done another way. The compiler has `stack_overflow = "fail"` (`8fface4a6`), but sgleam does not use it: `failure.isolate` catches the trap through `env.wasm_try` (`faae6a8cd`, `plans/done/006-wasm-stack.md`) |
| C8, lazy `Dynamic` and reflection | Partly done. `reflect.view` exists (`24efceeb8`), but a list, a tuple or a dict still converts whole |
| C9, checked `Int` operations | Done (`c502c605e`, `b1cb19643`, `3f26cc42d`) |
| Start of a program | The `start` option (`cbc728e66`) calls `sgleam/internal/start`, in place of a launcher for each `main`. An `smain` and the tests have a launcher |
| stdin, arguments, seed and time | Done, in `sgleam/internal/wasi` |
| The host | The wasmtime crate in the native binary (`plans/done/004-wasmtime.md`) |

Still open in the package: `eq`, `approx`, `same`, `true` and `false` of
`sgleam/check`, and the functions of `sgleam/image`,
`sgleam/internal/system`, `sgleam/world` and `sgleam/mworld` that call the
host, exist only on JavaScript. Step 6 needs the answer to Q2.

## Principle

Each item is marked with the layer that changes:

- **[compiler]**: the Gleam fork, including `builtins-wasm` and the Gleam
  runtime that ship inside it;
- **[stdlib]**: the stdlib fork;
- **[package]**: `lib/sgleam/*.gleam`;
- **[CLI]**: sgleam in Rust (`engine/`, `cli/`), which generates the
  launcher and runs the program;
- **[host]**: whoever instantiates the `.wasm` and provides the `sgleam`
  environment module.

Rules for the compiler:

1. Only generic features. Nothing in the compiler mentions `sgleam`.
2. Only Gleam values cross the feature. Addresses, sizes, buffers and
   encodings stay in the package, with `gleam/wasm/memory`.
3. Without configuration, the program compiles, runs and behaves as it does
   today.
4. The configuration lives in the `[webassembly]` section of the root
   package's `gleam.toml`, which is the only one the program generation sees
   (`build/project_compiler.rs:655`). sgleam writes `lib/sgleam` inside the
   user's package (`engine/src/lib.rs:36`) and builds this configuration in
   `engine/src/gleam.rs`. The compiler validates the configuration once, at
   the start of generation, with an error that points to the `gleam.toml`.

## What already exists

- **[compiler, done]** Environment imports: numbers, `Bool`, `String`
  as a parameter, `Nil` as a result.
- **[stdlib, done]** `gleam/wasm` and `gleam/wasm/memory`.
- **[compiler, already existing]** Per-type hooks in the wasm backend:
  `Hooks { equal, hash, inspect }` (`webassembly/runtime.rs:64`),
  `type_hooks` (`webassembly.rs:1561`) and `code_repr_hook`. Today only the
  runtime uses them.
- **[compiler, already existing]** The JS host path (the `.mjs` and `.js`
  externals, `gleam:js`). It serves those who run the wasm in a JS host and
  call JS APIs passing Gleam values. It stays in the compiler, and sgleam
  does not use it. Its problem is one of design: every type without
  constructors outside the stdlib becomes `externref` (`webassembly.rs:1400`),
  and `type_hooks` sends `==`, `hash` and `inspect` for that type to the
  `JsValue` hooks, which import `gleam:js`. In other words, "external type"
  and "JS value" became the same thing. Today this does not affect a WASI
  program, because the environment imports reject that type, and a value of
  it only comes from a `.mjs` (tested). C3 separates the two things.
- **[compiler, JS only, specific to sgleam]**
  - `sgleam/check` receives the arguments as thunks and the call location,
    and a reference without a call receives the location of the reference;
  - the `gleam_echo_location` hook changes the path that `echo` shows;
  - the `gleam_inspect` hook changes the text of a type.
- **[CLI, already existing]**
  - `sgleam wasm` generates the `sgleam/launcher` launcher only for an
    `smain`. A `main` runs without it.
  - The stdin, the arguments, the seed and the time are embedded in the
    launcher's code.
  - The program runs with the `wasmtime` executable, without the program's
    arguments.

## The needs

| # | Need | In JS today | In wasm | Layer |
|---|---|---|---|---|
| R1 | `math` | `Math.*` | stdlib `Float -> Float` functions over `libm` | C5 [compiler], [stdlib] |
| R2 | `random_step` | FFI | the Gleam body that already exists | nothing |
| R3 | Call `main` or `smain` and show the result | `try_main` | the launcher for every entry point; picks how to show it by the static type | [CLI] |
| R4 | stdin, arguments, seed, time | `sgleam.*` | WASI (`fd_read`, `args_get`, `random_get`, `clock_time_get`) with `gleam/wasm/memory` | [package], [CLI] passes the arguments |
| R5 | Errors in sgleam's format, **on stdout**; continue after an error in a test or a check | `try`/`catch`, `show_error` | `failure.catch`, formatting in Gleam | C1, [package] |
| R6 | `echo` with the user's path, without color, on stdout | hook; QuickJS uses `console.log` | configured function | C2 |
| R7 | Custom text: `color.red`, `//world` | `gleam_inspect` hook | the package's printer, with `view` | C2, C8 |
| R8 | `check.eq`, `same`, `true`, `false`, `approx`: location and delayed arguments, also as a value | special case in the JS backend | calls with location | C4 |
| R9 | Run the `_examples` in alphabetical order, with the `module.gleam` label, the 4-space indent on failures, the summary line, and nothing when there are no examples | the engine lists the exports | the launcher lists them statically; runner in Gleam | [CLI], [package] |
| R10 | Test counters and the current test | `globalThis.successes`, `running` | global mutable state | C6 |
| R11 | Big `Int`: JS uses `BigInt`, except with `-n` | `__sgleam_bigint` | wasm only has `I32` and `I64`; `fact(25)` overflows | C9 |
| R12 | Stack overflow: inside a check it counts as an error and the test goes on; the trace shows name and line | QuickJS and source maps | a trap brings down the instance; the *name section* names are wrong (`float`, `__float128`) | C7, [host] |
| R13 | Images: `image_to_svg`, `same_pixels`, `text_metrics`, `load_image`, `path_box`, `show_image`, `print_image`, `prints_images`, `draw_svg` | Rust via `sgleam.*` | `sgleam` environment module | [host], [package] |
| R14 | Image in a check failure: JS draws it (`is_image` at run time) | FFI | the package, when formatting the `Failure`, recognizes the image by the type that `view` gives | C1, C8 |
| R15 | Worlds: `wait_event`, `sleep`, `elapsed_ms`, `open_mworld`, `show_player_image`, `close_display`; stdout goes through the `Host` so it does not spoil the terminal frame | Rust via `sgleam.*` | `sgleam` module; the embedded host intercepts fd 1 | [host], [package] |
| R16 | A host function that fails (`show_image`, `same_pixels`, ...) becomes a program error | JS exception | the import returns a status, and the package does `panic` | [package] |
| R17 | Exit codes: 1 for an error and failing tests; "Interrupted." on Ctrl-C | `error.rs` | a trap exits with 134 in wasmtime | [host]; the integration tests start checking the code |
| R18 | Commands and options: test mode, `-d`, `--players`, `-n`, `sgleam server` (session on fd 3 and 4) | CLI | `sgleam wasm` has none of them | [CLI], [host] |
| R19 | REPL | QuickJS | out of scope | — |

## Changes in the compiler

### C1. Catch a failure

A failure is a `panic`, a `todo`, a `let assert` that does not match or a
false `assert`. All four call the generated function `_panic`. With C7 and
C9, a stack overflow or an `Int` overflow is also a failure.

**Today.** On WASI, `_panic` prints to stderr and calls `proc_exit(1)`. In a
JS host, it throws the JS target's `Error`. No Gleam code continues after
a failure, and the details (values, operands) are only built for the JS
host.

**Proposal [compiler].** An explicit option:

```toml
[webassembly]
failure = "exception"   # the default is "exit", today's behavior
```

- With `"exception"`, the compiler declares a wasm exception tag, and
  `_panic` always throws the tag. There is no global state to know whether
  someone will catch it.
- The generated `_start` calls `main` inside a `catch` that does what
  `_panic` does today: it prints and exits with 1. A program that only uses
  `main` shows the same message as today.
- An uncaught failure that leaves through another exported function reaches
  the host as a wasm exception, without the Gleam message (wasmtime shows
  "thrown Wasm exception"). Whoever turns the option on and exports other
  functions puts their own `catch` in them. sgleam puts the `catch` in the
  launcher, and formats the failure in its own format.
- After a failure that escapes without a `catch`, the instance is no longer
  usable: the C7 depth and the arena do not go back to their previous value.
  The host should discard it. The compiler does not wrap the exports.
- `catch` saves the arena mark (`_arena_mark`) on entry
  and releases it (`_arena_release`) when it catches. Several runtime
  functions and `memory.scope` use the arena between the mark and the
  release, and a failure in between would leave the memory held.
- With the C7 depth counter, `catch` also saves the depth on entry and
  restores it when it catches, because the exception skips the
  subtractions of the functions it goes through.
- `catch` catches only the compiler's tag. An exception with another tag
  goes on (`catch_all_ref` and `throw_ref`), also releasing the arena.
- A failure inside a `catch` inside another `catch` goes to the innermost
  one. A failure in a function called by `run`, at any depth, goes to the
  nearest active `catch` on the stack.
- The details are now built with `"exception"` on any host (today only on
  the JS host, `panic.rs:146`). Each expression also carries its source code
  and whether it is a literal. Today the generator only receives the line
  numbers of each module, and it starts receiving the source as well.
- `wasm-opt` receives `--enable-exception-handling` (`codegen.rs:484`).
- **The frames.** With `"exception"`, each function that can fail updates a
  local with the line before each call, and the body sits in a `try_table`.
  When the exception passes through, the function appends a
  `{function, line}` frame to the `Failure` and rethrows with `throw_ref`,
  as in spython (`plano-backend-wasmgc.md`). `throw_ref` rethrows the same
  exception, so the list of frames lives in a mutable field of the payload
  (tested in wasmtime and node). The frame is built right there, with
  `struct.new`, without calling another function. A tail call leaves no
  frame, just as it leaves none on the stack: a `return_call` inside a
  `try_table` is valid and discards the `try_table` (tested in wasmtime, in
  V8 and after `wasm-opt -O2`). On a stack overflow
  (C7), the frames are the whole chain, and the package extracts from it the
  recursion cycle that sgleam shows today in JS. Without `"exception"`,
  none of this is generated.
- **Cost measured** on a hand-written `.wasm`, recursive `fib(35)`, in ns
  per call:

  | | base | counter (C7) | frames | both |
  |---|---|---|---|---|
  | node 24 | 2.01 | 3.31 | 1.87 | 3.28 |
  | deno 2.9 | 1.35 | 3.16 | 1.54 | 3.37 |
  | wasmtime 48 | 3.52 | 4.59 | 4.35 | 5.83 |

  In V8 the `try_table` is almost free. The biggest cost is the C7 counter.
  `fib` is the worst case, because it does almost nothing besides calling.
- Using `failure.catch` without `failure = "exception"` is a compile error:
  "`gleam/wasm/failure.catch` needs `failure = "exception"` in
  `[webassembly]`". The check is by reachability, because the stdlib module
  always refers to the internal function. Pointing the error at the user's
  call, and not at the stdlib, takes extra work.
- A trap (stack overflow, out of memory) is not an exception, and `catch`
  does not catch it. See C7.
- The engines need exception handling with `exnref`: wasmtime 48 (sgleam
  already turns on `exceptions`), recent V8, Firefox 131 and Safari 18.4.
  The fork's tests start turning on `-W exceptions=y`.

**Proposal [stdlib], besides the new module.** The documentation of
`memory.scope` says that a panic inside `f` keeps the memory taken. With
`catch`, the memory goes back to the point of entry into `catch`. An address
taken inside `run` and kept outside it (in the C6 global state, for example)
becomes invalid after a caught failure.

**Proposal [stdlib].** The `gleam/wasm/failure` module. The `catch` function
is written in Gleam on top of an internal runtime function, which returns
the raw fields. The format of these fields is an internal agreement between
the compiler and the stdlib, and the package only sees the types below.

```gleam
pub type Failure {
  Failure(
    kind: Kind,
    file: String,
    module: String,
    function: String,
    line: Int,
    message: Option(String),
    frames: List(Frame),
  )
}

/// A call that the failure went through, the innermost first.
pub type Frame {
  Frame(file: String, module: String, function: String, line: Int)
}

pub type Kind {
  Panic
  Todo
  LetAssert(pattern: String, value: Evaluated(Dynamic))
  Assert(code: String, assertion: Assertion)
  /// With `int_overflow = "fail"` (C9).
  IntOverflow
  /// With `stack_overflow = "fail"` (C7).
  StackOverflow
}

pub type Assertion {
  Equal(left: Evaluated(Dynamic), right: Evaluated(Dynamic))
  NotEqual(left: Evaluated(Dynamic), right: Evaluated(Dynamic))
  IntComparison(
    operator: Comparison,
    left: Evaluated(Int),
    right: Evaluated(Int),
  )
  FloatComparison(
    operator: Comparison,
    left: Evaluated(Float),
    right: Evaluated(Float),
  )
  And(left: Code, right: Code, false_side: Side)
  Or(left: Code, right: Code)
  FunctionCall(arguments: List(Evaluated(Dynamic)))
  Expression
}

pub type Code {
  Code(text: String, literal: Bool)
}

pub type Evaluated(a) {
  Evaluated(code: Code, value: a)
}

pub type Comparison {
  LessThan
  LessThanOrEqual
  GreaterThan
  GreaterThanOrEqual
}

pub type Side {
  Left
  Right
}

/// The message of the JavaScript target for a failure without one.
pub fn default_message(kind: Kind) -> String

pub fn catch(run: fn() -> a) -> Result(a, Failure)
```

- `message` is `None` when the program gave no message. `default_message`
  gives the default text of the JS target, so that every package shows the
  same one. For `IntOverflow` and `StackOverflow`, which JS does not have,
  the text is "Integer overflow." and "Stack overflow.".
- `file` is relative to the package root (`src/a.gleam`), with nothing from
  the machine that compiled it.
- `function` is the top-level function that contains the failure. A failure
  inside an anonymous `fn` in `f` says `f`, as in JS.
- `line` is the line where the expression starts. In a multi-line `assert`,
  it is the line of the `assert`.
- `Assert.code` is the whole expression, without the `assert` and without
  the `as`.
- `LetAssert.pattern` is the code of the pattern, and `value` is the
  right-hand side expression with the value that did not match.
- `And` and `Or` only keep the code of the sides (with `literal`, for
  `assert True && f(x)`), because the values follow from the failure. `a || b` fails only with both `False`. `a && b` fails with `a`
  `False` and `b` not evaluated (`Left`), or with `a` `True` and `b` `False`
  (`Right`).
- `Expression` has no value, because it is always `False`. `assert False`
  also falls here.
- The wasm `Dynamic` stores a `UtfCodepoint` as `Int` and a `StringTree`
  as `String`, so the text differs for these two types.

**Messages that sgleam would build.** The format is left for later. These
examples show that the information is enough.

```
assert soma(1, 2) == 4            Error at a.gleam (soma_examples:7)
                                    Assertion failed.
                                    assert soma(1, 2) == 4
                                      soma(1, 2) = 3

assert par(n) && n > 0  (n = 3)   Error at a.gleam (f:2)
                                    Assertion failed.
                                    assert par(n) && n > 0
                                      par(n) = False
                                      n > 0 was not evaluated

assert list.contains(nomes, "ana")
                                  Error at a.gleam (f:8)
                                    Assertion failed.
                                    assert list.contains(nomes, "ana")
                                      nomes = ["bia", "caio"]

let assert Ok(n) = int.parse(texto)
                                  Error at a.gleam (f:4)
                                    Pattern match failed, no pattern matched the value.
                                    let assert Ok(n) = int.parse(texto)
                                      int.parse(texto) = Error(Nil)
```

**Limitation.** As in JS, only the sides of the top operator have a value.
In `assert vazia(l) || tamanho(l) > 10`, the value of `tamanho(l)` does not
appear.

**Out of scope for now (Q4).** The same `catch` on the JS target.

### C2. `echo` calls a package function

**Today.** The compiler writes `\e[90msrc/a.gleam:6\e[39m` and the value to
stderr, always with color. sgleam with JS writes `a.gleam:6` and the value
to stdout, without color (snapshots of `echo_float.gleam`). The package
changes none of this, because the code for `echo` is generated in full.

**Proposal [compiler].** `echo` hands the value, as `Dynamic`, to a
package function. The notation imitates that of `@external`, which
identifies a function by its module and name:

```toml
[webassembly]
echo = { module = "sgleam/debug", function = "print_echo" }
```

```gleam
pub fn print_echo(
  file: String,
  line: Int,
  message: Option(String),
  value: Dynamic,
) -> Nil
```

- The compiler checks the signature and gives a compile error if it does
  not match.
- `echo` is a reserved word and cannot be a module or function name
  (tested: "This is a reserved word").
- With the value as `Dynamic` and the C8 reflection, the package's printer
  also decides the text of each type, at any depth.
- Without the configuration, nothing changes.

**`string.inspect` too [compiler].** With the same notation:

```toml
[webassembly]
inspect = { module = "sgleam/debug", function = "inspect" }
```

```gleam
pub fn inspect(value: Dynamic) -> String
```

- `string.inspect(x)`, in any package of the program, now calls
  `inspect(dynamic(x))`. With C8, creating the `Dynamic` costs O(1).
- Without `echo` configured, the default `echo` uses this `inspect` for the
  text of the value.
- The runtime keeps using its own `inspect` internally, for example for the
  keys of a dict. Whoever wants recursion with the special cases uses
  `view`.
- [stdlib] A default printer that never calls the configured function, for
  the package's printer to use in the cases it does not handle. Without it,
  a printer that called `string.inspect` as the last case would recurse
  forever.

**Use in sgleam [package].** The function replaces `src/a.gleam` with the
user's path, which the launcher knows, decides the color and writes to
stdout.

### C3. Equality and hash per type

**Today.** The `equal`, `hash` and `inspect` hooks exist, but only the
runtime defines them. The text of a type is no longer a matter for this
item, because the C2 printer with the C8 `view` already decides it.

**Proposal [compiler].** A per-type table, read by `type_hooks`, only for
`equal` and `hash`. The generic hook is already monomorphized by
`function_hook`. The functions live in the type's module, so as not to
create an import cycle.

```toml
[[webassembly.types]]
module = "sgleam/image"
type = "Image"
equal = "equal"
hash = "hash"
```

```gleam
pub fn equal(a: Image, b: Image) -> Bool
pub fn hash(image: Image) -> Int
```

The compiler checks the signatures. The two have to be consistent with each
other, and that is up to the package. Like all configuration, the table
applies to all packages and lives in the root package's `gleam.toml`, which
sgleam [CLI] generates.

**The type without constructors [compiler].** Today it is always a JS value:
the hooks come from `JsValue` and import `gleam:js`. Proposal: it is an
opaque host reference, from any host, and the hooks come from the table
above. The detour to `JsValue` remains only for the types used in the
signatures of `.mjs` externals. The criterion has to be by type, because
`type_hooks` picks the hooks by the static type, and nothing in the value
says where it came from. Without a hook, `==` or
`hash` gives a panic that names the type. The other option is a compile
error, but it would point inside the stdlib (`dict.insert`,
`list.contains`). The C8 `view` gives `External(type_)`, and the printer
decides the text. The runtime's `inspect`, without a printer, shows
`//external(module.Type)`.

**The imports [compiler].** `is_environment_param` and
`is_environment_result` start accepting a type without constructors, which
becomes `externref`. There is no new attribute on the type.

**Use in sgleam [package].** Only if images are host values (Q2 with
`plans/done/001-image.md`), and then for `Image` and `Loaded`: `equal` and
`hash` are package functions that call the host.

### C4. Each `assert` in a function

**The need.** In a test with several `assert`s, the first one that fails
stops the others. A `panic` while computing the expression of an `assert`
(in `soma(1, 2)`) also stops the whole test. The lib cannot continue on its
own.

**Today, JS only.** The compiler recognizes `sgleam/check` by name, passes
the arguments as thunks and adds the location. This proposal does not use
that.

**Proposal [compiler].** An option:

```toml
[webassembly]
assert = { module = "sgleam/check", function = "run" }
```

```gleam
pub fn run(assertion: fn() -> Nil) -> Nil
```

With it, the compiler replaces each `assert soma(1, 2) == 3` with
`check.run(fn() { assert soma(1, 2) == 3 })`. Inside the function, the
`assert` behaves as always and throws the C1 `Failure` if it fails. The
compiler checks the signature. Without the option, nothing changes.

- **Which `assert`s.** Only those in the modules of the root package,
  except the module of the configured function. An `assert` in that module,
  or in something that `run` calls, would call `run` again forever. The
  `assert`s of the stdlib and of the dependencies are not user tests.
- **Where a test goes on.** Only an `assert` of the `_examples` function that
  is running lets the test go on. A false `assert` of any other function
  stops that function, as on JavaScript, and is an error of the `assert` that
  called it, or ends the test when no `assert` did. `check.run` tells them
  apart by the file and the function.
- **Requires C1.** `assert = ...` without `failure = "exception"` is a
  compile error, with a message that states the cause.
- **Where the replacement happens.** In a copy of the `TypedModule`,
  rewritten before `Generator::new` (`webassembly.rs:346`). The copy needs
  to live as long as the generator, which borrows it. Each module compiles
  from its imports, so the rewrite adds the import of the configured module,
  and that module enters the build even if the user does not import it. The
  new `fn` needs a unique `SrcSpan`, because the closure's name comes from
  the position. The inner `assert` keeps the original positions, so the
  line, the code and the `function` field of the `Failure` (the top-level
  function) do not change.
- **`assert` only appears as a statement** (`Statement::Assert`), never
  inside an expression, a constant or a guard. The replacement with a call
  is always well defined. The `as` message is still computed only on
  failure.
- **Only `assert`.** A `let assert`, `panic` or `todo` outside an `assert`
  ends only that examples function, caught by the launcher's `catch`, and
  the others run. Inside an `assert`, it counts only for that one. This is
  what sgleam does today with checks (`check_todo_panic_stackoverflow.gleam`,
  `check_error_in_examples.gleam`). Wrapping the others is not possible:
  `let assert` defines variables for the following lines, and `panic` and
  `todo` have no value.
- **Cost.** An `fn` without captures is a global. With captures, it
  allocates a closure per executed `assert`, plus the `catch` block. Only
  with the option on.
- **It is sugar.** With C1 alone, the user could write
  `check.run(fn() { assert ... })`. C4 exists so that the student writes
  only `assert`.

**The rest stays in the lib [package].**

```gleam
pub fn run(assertion: fn() -> Nil) -> Nil {
  case failure.catch(assertion) {
    Ok(Nil) -> count_passed()
    Error(failure) -> record(failure)
  }
}
```

- Continue after a false `assert`: `run` catches and returns `Nil`.
- A `panic` in the `assert` expression counts only for that `assert`.
- Count the ones that passed: `run` sees the `Ok`. The counter uses the C6
  global state.
- The location, the code and the values come in the `Failure`.
- Outside a test, `run` only calls `assertion()`. Knowing whether a test is
  running is global state that the launcher turns on (C6).
- Which test an `assert` belongs to also comes from that state, because
  `Failure.function` names the helper function when the `assert` is in one.

**Collect the tests [CLI].** The generated launcher lists the `_examples`
functions of each module and calls each one inside `catch`.

**In sgleam [package].** The examples are now written with `assert`:
`assert soma(1, 2) == 3`, `assert check.approx(media(xs), 7.5)`.

### C5. `libm` functions

**Proposal [compiler and stdlib].**

- `builtins-wasm` gains `sin`, `cos`, `atan2` and `hypot` from `libm`.
- The stdlib exposes `Float -> Float` functions, with `sqrt`. Only the
  stdlib can declare `"builtins"` (`webassembly.rs:1714`). The module is
  still to be decided: `gleam/wasm/math`, wasm only, or a module for all
  targets.

**Caveat.** The `libm` crate brings the fdlibm functions, and native
QuickJS uses glibc's `libm`. They differ in the last bit in some cases, as
already happened with `pow` (`builtins-wasm/src/pow.rs:5`). It
needs to be measured on the image snapshots. A host import would be worse,
because a program that only does arithmetic would start needing the host.

### C6. Global mutable state

**Today.** It does not exist. JS uses `globalThis`.

**Why it is needed.** The checks add up successes, failures and errors, and
know which test is running. The `_examples` functions discard the `Bool` of
each check, and the student's code passes nothing to `eq_at`.

**Options.**

- **(a) [compiler and stdlib].** Global keyed cells:

  ```gleam
  pub fn set(key: String, value: Dynamic) -> Nil
  pub fn get(key: String) -> Result(Dynamic, Nil)
  ```

  They live in a `Dict` kept in a wasm global. It is the most generic.
- **(b) [stdlib].** Fixed positions reserved in `gleam/wasm/memory`, only
  for numbers.
- **(c) [host].** `sgleam.count_*` imports. They require the `sgleam`
  module even for text-only tests.

**Recommendation.** (a).

### C7. Trap inside a test

**Today.** A trap brings down the instance. In JS, a stack overflow inside
a check counts as an error, and the following checks of the test still run
(`check_todo_panic_stackoverflow`).

**Proposal [compiler].** An option, following the pattern of
`int_overflow`:

```toml
[webassembly]
stack_overflow = "fail"   # the default is "trap", today's behavior
stack_limit = 100000      # optional, the initial value
```

- Each function compiled from Gleam source adds 1 to a depth global on
  entry and subtracts 1 on exit. Past the limit, the call is an ordinary
  failure, with the call's location, before the real stack runs out.
- The runtime functions, `_panic` and the ones that build the details do not
  count. If they did, the failure at the limit would overflow again while
  being built. The real stack needs headroom for this work.
- The failure produces the C1 `StackOverflow` `Kind`. `catch` catches it,
  and the C4 `assert` isolates it, as the checks do in JS.
- `catch` saves the depth on entry and restores it when it catches (C1).
- A function subtracts 1 before a `return_call`, and the called function
  adds 1 on entry. This way a tail call does not increase the depth, just as
  it does not grow the stack.
- The option does not depend on C1. Without `failure = "exception"`, the
  overflow exits the program like a `panic` today, with the message instead
  of the trap.
- The cost is an addition, a comparison and a subtraction per call, only
  with the option on.
- The limit counts calls, not bytes, and needs to stay below the engine's
  real stack, which varies. It is an approximation.
- **Measurement.** Gleam programs compiled by today's `sgleam wasm`, on
  wasmtime 48, with `--invoke` and varying `max-wasm-stack`. The bytes per
  frame do not change with the stack size.

  | function | bytes per frame |
  |---|---|
  | `len(rest)` over a list | 16 |
  | `n + sum(n - 1)` | 32 |
  | `[n, ..build(n - 1)]` | 32 |
  | `insert` into a tree | 48 |
  | `s <> words(n - 1)` | 48 |
  | `f(n) + apply(f, n - 1)`, with a closure | 64 |
  | 10 `let`s alive after the call | 112 |

  With the default 512 KiB, `sum` fails at 16375 calls and the big function
  at about 4600. Today's sgleam (QuickJS, release) handles 88479
  calls of `sum`.
- **The limit is an exported global.** The compiler exports a mutable
  global `_stack_limit`, with the value of `stack_limit` as its initial
  value. Whoever instantiates can change it before calling the program,
  because the available stack depends on the engine and the host. The
  `wasmtime` executable changes nothing and uses the initial value.
- **In wasmtime [CLI].** `stack_limit = 100000`, close to today's JS, and
  sgleam passes `-W max-wasm-stack=67108864` (64 MiB) to wasmtime. That gives
  671 bytes per frame, six times the largest measured. With 64 MiB,
  `sum(1000000)` runs on wasmtime 48 (tested).
- **In the page [host].** The stack is the JS engine's, which the page does
  not configure. Measured on Chrome 150, in calls until overflow (cold is the
  first run, with Liftoff; hot is after TurboFan):

  | | `sum` cold | `sum` hot | big cold | big hot |
  |---|---|---|---|---|
  | main thread | 13892 | 69464 | 4311 | 10870 |
  | Web Worker | 35464 | 35464 | 5548 | 5548 |
  | JSPI | 67119 | 67119 | 10503 | 10503 |

  A student program runs once, so the cold numbers count. The page sets
  about 10000 with JSPI (`WebAssembly.promising`) and 4000 without. JSPI
  costs about 1 µs per entry into the wasm, makes the entry asynchronous
  and does not change the compiler. It also lets `wait_event` and `sleep`
  suspend the wasm (`WebAssembly.Suspending`). Chrome and Edge have had it
  since 137. Firefox and Safari do not have it by default yet. The choice is
  left for the host step.

**Discarded alternative [host].** The host calls each test separately and
continues after the trap. It only works in a host of our own, and the
instance's state becomes inconsistent.

**Separate bug [compiler].** The *name section* names are wrong (`f`
appears as `float`), and there is no line table. Fixing the names is
small. The lines in the trace are another change.

### C8. Lazy `Dynamic` and reflection

**Today.** Creating a `Dynamic` converts whole lists, tuples and dicts on
the spot (`dynamic_list_with`, `dynamic_dict_with`): a list of a thousand
records becomes a thousand `DOther` and a new list, and a dict is rebuilt. A
record becomes `DOther(valor, tabela)`, which is lazy, but the table is
allocated on every conversion. The table only gives the finished text:
there is no way to read the constructor and the fields of a record, and a
`UtfCodepoint` becomes `Int`.

**Proposal [compiler].**

- Every typed value becomes `DOther(valor, tabela)` at constant cost,
  including lists, tuples and dicts. The table is a global per type.
- The table gains a function that opens one level of the value. For a
  record, it gives the type, the constructor and the fields, each field as a
  `Dynamic`, also lazy. For a list, one cell at a time. For a dict, one pair
  at a time, with a cursor over the CHAMP (a stack of node/index frames,
  without copying the tree). The order of the dict is the hash order.
- `UtfCodepoint` gains a variant of its own.
- `DInt`, `DList`, `DDict` etc. remain for values built by hand with
  `dynamic.list`, `dynamic.int` etc.

**Proposal [stdlib].** `view` opens one level. The names are provisional.

```gleam
pub type Value {
  Int(Int)
  Float(Float)
  String(String)
  Bool(Bool)
  Nil
  BitArray(BitArray)
  Codepoint(UtfCodepoint)
  Tuple(List(Dynamic))
  Empty
  Cons(first: Dynamic, rest: Dynamic)
  EmptyDict
  Entry(key: Dynamic, value: Dynamic, rest: Dynamic)
  Record(type_: Type, constructor: String, fields: List(Field), opaque: Bool)
  Function(arity: Int)
  External(type_: Type)
}

pub type Type {
  Type(module: String, name: String)
}

pub type Field {
  Field(label: Option(String), value: Dynamic)
}

pub fn view(value: Dynamic) -> Value
```

- `view` also opens opaque types and marks `opaque: True`.
  `string.inspect` and `echo` already show their inside on Erlang, JS and
  wasm (tested), so a printer built with `view` can reproduce them.
- `decode` starts using `view`. The cost is today's, but at read time.
- The equality and hash of `Dynamic` compare via `view` when a converted
  value meets one built by hand.
- A printer that wants the dict sorted, like `inspect`, reads all the pairs
  before sorting.

### C9. Checked `Int` operations

**Today.** With `int = "I64"`, an overflow goes past the limit without
warning and gives a wrong value. sgleam already compiles with `I64`
(`engine/src/gleam.rs:227`).

**Proposal [compiler].** An option that applies to `I32` and `I64`:

```toml
[webassembly]
int = "I64"
int_overflow = "fail"   # the default is "wrap", today's behavior
```

- With `"fail"`, an `Int` operation whose result does not fit in the type is
  a failure, with the location of the operation, like a `panic`. With C1, it
  can be caught.
- The checked operations are `+`, `-`, `*`, negation, and `/` in the case
  `min / -1`. The remainder (`%`) does not overflow. The bitwise operations
  (`int.bitwise_*`) stay modular, because that is what they ask for.
- The failure produces the C1 `IntOverflow` `Kind`.
- wasm has no checked operations. Addition and subtraction check the sign
  of the result. Multiplication checks right there: with `I32`, it computes
  in 64 bits and compares; with `I64`, it divides the result back.
- The checked variants are called only in the places that compile an
  operation of the program: the binary operators, negation, the arithmetic
  in guards, the sizes of bit array segments, division and the conversions
  from `Float`. The helpers `int_add`, `int_sub` and `int_mul`
  (`instructions.rs:1016`) also compute internal values, such as offsets,
  and stay as they are.
- The conversions from `Float` to `Int` (`float.round` and `float.truncate`)
  are internal compiler functions and today they saturate
  (`I64TruncSSatF64`, `instructions.rs:966`). With `"fail"`, they fail
  outside the limit.
- The option does not depend on C1. Without `failure = "exception"`, the
  overflow exits the program like a `panic` today.

**In sgleam [CLI].** `int = "I64"` with `int_overflow = "fail"`. `-n` has
no effect on wasm.

## The host and the `sgleam` module

**Today.**

- The `wasmtime` executable only provides WASI and rejects a `sgleam.*`
  import.
- The generated imports are the ones reachable from the public functions of
  the root module. For the launcher, which only has `main`, that is what the
  program uses (tested).
- A program without images and without worlds imports nothing from
  `sgleam`.

**The contract of the `sgleam` module [package and host].** It is today's
`sgleam.*` functions, with numbers and `String` as parameters:

- **A record or a list as a parameter** (the `Font` of `text_metrics`,
  the `List(PathCmd)` of `path_box`) becomes separate fields or bytes
  encoded by the package. `path_box` can also be ported to Gleam.
- **A variable-size result** (`wait_event`, `open_mworld`,
  `image_to_svg`) comes in two calls. The first returns the size, the
  package reserves a buffer with `memory.alloc`, and the second fills it.
- **A host failure** comes as a status, and the package does `panic` (R16).
- **Images** are left for Q2:
  - **(a)** with `plans/done/001-image.md`, the image belongs to the host
    (`externref`) and uses the C3 hooks;
  - **(b)** without `plans/done/001-image.md`, the package encodes the Gleam tree
    in bytes, and the host decodes it into a `Scene`. For `Loaded`, an `Int`
    that the host interns by content is enough, and then `==` works.

**Who provides it.**

- **Native sgleam, if it embeds wasmtime (Q1).** It provides WASI, the
  `sgleam` module, interruption by *epoch*, fd 1 through the `Host` (R15),
  the trap in sgleam's format and exit code 1 (R17), and fd 3 and 4 of
  `sgleam server`.
- **The page.** It provides the same module, with the engine's Rust.

## Suggested order

1. **[CLI] and [package].**
   - The launcher for every entry point.
   - The CLI passes the arguments.
   - The package's WASI layer (stdin, arguments, time, seed).

   No compiler.
2. **C1, C6 and C4.** With them come, in the [package], the error
   formatting in Gleam, the runner and the checks. A family of `test_wasm`
   snapshots and the exit code check also come in.
3. **C7 and C9**, which produce `StackOverflow` and `IntOverflow`.
4. **C8 and then C2**, because the C2 printer uses the C8 `view`. After
   them, the differences that remain in the text snapshots need to be
   listed and explained:
   - `float_infinity` shows `//js(Infinity)` in JS and `Infinity.0` in wasm;
   - a NaN appears as `//js(NaN)` in JS and `NaN.0` in wasm;
   - `main_erlang` mentions the target;
   - the big `Int`, which in JS is `BigInt` and in wasm is a failure (C9).
5. **C5**, measuring the snapshots.
6. **[host], C3, images and worlds**, after Q1 and Q2. What `smain` returns
   has to show as in the REPL: an image appears in the terminal, and a world
   or an animation runs. Until then `sgleam wasm` prints `Image` for an
   image, and refuses a world or an animation (`smain_launcher` in
   `engine/src/webassembly_program.rs`).

## Questions

1. Embed wasmtime in native sgleam, or keep the `wasmtime` executable and
   reject images and worlds in `sgleam wasm`? **Embed (2026-11-14). The
   plan is in `plans/done/004-wasmtime.md`.**
2. Do images on wasm wait for `plans/done/001-image.md` (host values), or become
   bytes encoded by the package? **Not host values: plan 001 was dropped on
   2026-12-27, and `plans/done/010-images-on-wasm.md` chooses how images cross.**
3. Does the JS host path (`.mjs`, `gleam:js`) stay in the compiler, or go?
   **It stays. sgleam does not use it, and C3 separates the type without
   constructors from the JS value.**
4. One mechanism per feature in both backends? That is, `failure.catch` on
   all targets, and JS replacing the fixed case of `sgleam/check` and the
   `globalThis` hooks with the same tables. In that case the configuration
   would not be called `[webassembly]`. **Out of scope for now.**
5. The `Int`: wasm has no big integer. **`I64` with the checked operations
   (C9). `-n` has no effect on wasm.**
6. C7: depth counter, one export per test, or accept the difference?
   **Depth counter, with `stack_overflow = "fail"`. Replaced on 2026-11-14 by
   the trap and `env.wasm_try` (`plans/done/006-wasm-stack.md`).**

## What landed

Steps 1 to 5 are in the table of "Where it stands". The rest came in other plans:

- The images and the worlds, step 6: `plans/done/010-images-on-wasm.md`, where the
  package writes an image in bytes that the host reads.
- The checks of `sgleam/check` (R8 and R14), with the option `check` of the
  compiler, and an `Int` of any size (R11), with `int = "big"`, in place of the 64
  bits of question 5: `plans/done/014-remove-quickjs.md`.
- The host is swasm, in place of wasmtime, and the package has no JavaScript
  implementation any more: `plans/done/014-remove-quickjs.md`.

Left out: C3 and the rest of C8. What they still cause is in `PENDING.md` of the
fork of Gleam: a type without constructors in a list, and the cost of the decoders.
