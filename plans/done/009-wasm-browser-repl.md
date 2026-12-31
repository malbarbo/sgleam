# sgleam in the browser on the WebAssembly backend of Gleam

Status: done on 2026-12-31, from c1ab31b37. The last part landed in
`plans/done/014-remove-quickjs.md`.

Three subagents checked the first version on 2026-11-05, against the code and
with experiments, and this text has what they found. Until 2026-12-12 it was
`WASM.md`, at the root of the repository and in Portuguese, and the plans that
are closed call it by that name.

In the browser, sgleam stops running on QuickJS the JavaScript that Gleam
generates, and runs the WebAssembly that the backend of the fork
`malbarbo/gleam` generates (branch `sgleam-wasm`). The `wasm/` of today, which
is the whole sgleam with QuickJS compiled to `wasm32-wasip1`, goes away. The
native binary stays on QuickJS for now.

## Where it stands

Checked against the code on 2026-12-12, and steps 2 and 5 to 8 on 2026-12-28,
after `plans/done/013-wasm-repl-in-the-browser.md`. The commits of the compiler are in the
`sgleam-wasm` branch of the Gleam fork.

| Step | State |
|---|---|
| 1, `env.draw_svg` for a module | Done, in `src/wasm_host.ts` of simplecode, with the rest of the API of `env` |
| 2, a program that imports the runtime | Done in another way: the programs of a session import from the first one the functions that print and the memory (012 and 013) |
| 3, a file without the libraries runs on wasmtime | Done. The stdlib is the package `gleam_stdlib`, and `sgleam wasm` and `sgleam wasm-test` run on the wasmtime inside the binary (`plans/done/004-wasmtime.md`) |
| 4, errors, `echo`, `inspect`, `check` and `Int` | Done, most of it by functions of the package that the compiler calls, as "Where it stands" of `plans/done/003-wasm-sgleam.md` says |
| 5, the functions of `lib/sgleam/` that call the host | Done, but for `sgleam/check` (`plans/done/010-images-on-wasm.md`, and 013 for the page) |
| 6, the imports between entries, the order of the recursive groups and Stop | Done. Stop is the option `check_interrupt` of the compiler (013) |
| 7, the REPL | Done, in the terminal on WAMR (`plans/done/011-wasm-repl-on-srepl.md`) and in the browser with `target=webassembly` (013) |
| 8, `wasm/` on top of `env` | Done, over `srepl::page` (013). JavaScript is still the default |
| 9, `rquickjs` out of `wasm/` | Open |

The Rust of sgleam runs in the host, behind the environment module `sgleam`,
as `plans/done/003-wasm-sgleam.md` has it (decided on 2026-12-27, in
`plans/done/010-images-on-wasm.md`), so step 2 keeps only the mode in which the
module imports one shared runtime, which saves memory between the entries of
the REPL.

What step 4 and the review of `plans/done/002-wasm-review.md` left was closed
on 2026-11-14:

- A `let assert` that does not match shows the value, and an `assert` shows
  the operator and the two sides (sgleam `dbb5ab847`).
- A stack overflow is always the trap of the engine, and no counter of calls
  exists. In `main`, the host shows the cycle through the section
  `gleam.lines`. In a test, `failure.isolate` asks the host, through
  `env.wasm_try`, to catch the trap, and the next `assert` runs
  (`plans/done/005-wasm-lines.md`, `plans/done/006-wasm-stack.md`).
- A `<<x:64-unsigned>>` with every bit set fails with "Int overflow.", where
  it read -1 (fork `3f26cc42d`, sgleam `1e56bfbb1`).
- `float.to_string(-0.0)` gives `"0.0"`, as on JavaScript (fork `722afe7e9`,
  sgleam `86364a79b` and `fb92c1bad`). One difference is accepted: NaN and
  Infinity show as `NaN.0` and `Infinity.0`, and JavaScript shows `//js(NaN)`
  and `//js(Infinity)`.

Plan 011 measured on WAMR, on 2026-12-27, a session of 1,000 entries: 30 ms of
CPU for each one, nearly all to generate the program, and 1.2 MiB of memory that
stays. `plans/done/012-shared-functions-in-a-session.md` lowered them to 5 ms
and 0.09 MiB, with programs that import from the first one the functions that
print. The programs of the page get the same, so of step 2 only the linear memory
that they would share is left, as a browser takes few memories.

The sections from here to "Steps" keep the text of the proposal, so "today"
there is 2026-11-05.

## How it is today

- `engine` compiles Gleam to JavaScript and runs the result on QuickJS
  (`rquickjs`). The REPL compiles each entry as a module and loads it on top
  of the earlier ones.
- The libraries of `lib/sgleam/` call Rust through 32
  `@external(javascript, ...)` in `sgleam_ffi.mjs`, which calls the functions
  that `add_sgleam` (`engine/src/quickjs.rs`) registers on the global object
  `sgleam`.
- `sgleam_ffi.mjs` does more than the externals. It has the glue of the REPL
  (`try_main`, `repl_memo`, `has_var`, `repl_print`), the hook `gleam_inspect`
  of the fork of the stdlib (commit `67cf194`), which writes `//world` and the
  colors and styles, the paths of the user in `echo` and in the errors, the
  trace of a stack overflow through the source maps, and `check` and the
  tests, which catch a `panic` with try/catch and go on.
- `check` uses a rewrite in the JavaScript generator that only the fork of
  sgleam has (`compiler-core/src/javascript/expression.rs`), and the
  `*_examples` are found by reflection in JavaScript.
- `wasm/` exports the engine to the browser in the API of the `ENGINE.md` of
  simplecode, with the `font_face` of the fonts of sinteract.

## What the backend of Gleam generates

- One module per program, with the whole program. The compiler monomorphizes
  the code, copies into the module the functions of `builtins-wasm` that the
  program uses, and gives the module its own linear memory, of 17 pages.
- The values of Gleam are values of WasmGC. The linear memory is scratch space
  for the Rust of `builtins-wasm`, which uses it as an arena. Each glue call
  marks the arena before and releases it after.
- `link.rs` is not a linker. It reads one binary, that of `builtins-wasm`,
  through `include_bytes`, and counts on one memory, one global (the stack
  pointer) and data at fixed addresses, without relocation.
- Only the packages `gleam_stdlib` and `gleam_wasm_runtime` can use the module
  `"builtins"` (`reaches_builtins`, in `webassembly.rs`). An external with
  another module name becomes a JavaScript function, with conversions of
  `externref`, and the module then needs a JavaScript host.
- A module with only WASI imports `fd_write` and `proc_exit`, and what else the
  program uses. A `panic`, a `todo` or a `let assert` write
  `let_assert at src/a.gleam:4` and the message to fd 2, and call
  `proc_exit(1)`. None of this traps.
- `echo` writes to fd 2, always with color, and with the path relative to the
  package.
- The host needs WasmGC and tail calls. The generated code uses no exceptions,
  but the design of `check` below may start to.
- sgleam uses the `UTF8` strings, which are the default. The `JSString` ones
  ask for the builtins `wasm:js-string`, which the host of simplecode does not
  give.
- The start function only sets up the builtins and creates the strings and the
  constants, without WASI. `main` runs through the export `_start`.
- `gleam-core` with the backend compiles to `wasm32-wasip1` without a change
  (`cargo build -p gleam-core --target wasm32-wasip1`), as long as the binary
  of `builtins-wasm` is already built.

## The proposal

### One runtime instance and one instance per entry

`sgleam.wasm` has the compiler, the fonts of `font_face` and an embedded
runtime binary. The runtime is `builtins-wasm` together with the Rust of
sgleam, in a single cdylib, with the linear memory and the state that lasts
between calls. The engine instantiates the runtime once per session.

Each program and each REPL entry become a module without memory of its own. The
module imports from the runtime the memory and the Rust functions, through kind
1 of `wasm_instantiate`. The WASI of the host already reads the imported memory.
So an entry does not cost 1.1 MB of memory, and two hundred entries do not cost
two hundred memories.

This asks the fork for a mode in which `link.rs` imports the functions of the
runtime instead of copying them into the module.

### The Rust of sgleam

The Rust of sgleam runs in the host, behind the environment module `sgleam`
(decided on 2026-12-27; `plans/done/010-images-on-wasm.md` has the comparison).
The native binary gives the module from its wasmtime and WAMR, through the
`memory_functions!` of `engine/src/webassembly/imports.rs`, and the page gives
it from the engine `sgleam.wasm`, which exports the functions to the program.
The state that lasts between calls, such as the session of the world, the
clock and the bitmaps of a `Loaded`, lives in the host, so sinteract needs no
new target and an entry of the REPL sees the bitmaps of the one before.

An `Image` stays a Gleam tree, and `==` stays structural (`check_image_trees`).
Gleam writes the tree in a flat format into its memory, and the host reads it.
`plans/done/001-image.md`, which changed the tree to an opaque class of
rquickjs, was dropped.

`random.coerce` is the identity on JavaScript. With monomorphization it has no
equivalent, and the mock of `random.gleam` needs another design.

### The REPL

The backend monomorphizes, so entry N+1 cannot call a generic function of entry
N at a new type. Each entry compiles again, as source, all the definitions of
the REPL (`fn`, `type`, `const`), as `build_source` already does. Only the
values of the `let`s pass from one instance to another.

The fork gains a new kind of import, with a module name such as `repl:N`, which
imports a value with its GC type, without conversion and without making the
module one of a JavaScript host. It is about 100 to 200 lines in `host.rs` and
in the validation.

WasmGC identifies two equal recursive groups by their structure. What the
backend emits works, but `rec_group_from` (in `webassembly.rs`) orders the
members of a group by the order in which they were created. With
`type A { A(fn() -> B) }` and `type B { B(fn() -> A) }`, the `A` of one program
becomes the `B` of the other. The fork then orders the members of each group by
the qualified name.

An unbound type variable becomes `Never`. A `let id = fn(a) { a }` comes out as
`fn(Never) -> Never` and cannot be imported later at a concrete type. Such a
`let` is generated with each use (see "Decisions").

Today sgleam compiles the code of the user, the stdlib and `lib/sgleam` as a
single package, with the name `""` (`engine/src/gleam.rs`). With the backend,
the stdlib becomes the package `gleam_stdlib`, and the REPL keeps the typed
`Module`s of all the dependencies, not only the `ModuleInterface`s.

A `panic` in an entry comes back as `EXIT` with code 1. The REPL treats it as an
error of that entry, and the session goes on.

### `check` and the tests

Today a `panic` inside a `check` does not end the program. On wasm, `panic`
calls `proc_exit`. The fork gains three things:

- the rewrite of `check`, which today exists only in the JavaScript generator;
- a list of the `*_examples` exported by the module, in place of the
  reflection;
- a `panic` that `check` can catch. The proposal is that `panic` throws a wasm
  exception with a tag, and `check` catches it with `try_table`. The host then
  needs exceptions. The alternative is one `wasm_call` per test, which does not
  work for several `check`s inside one function.

### What the student sees

- `echo` and the errors say the path that the student gave. The fork receives
  the paths as an option, and the REPL receives the line of the entry.
- The color of `echo` and of the errors follows `color_stdout` and
  `color_stderr`. The fork receives the decision as an option, and `echo` goes
  back to stdout.
- The header of the error keeps the form of sgleam (`Error at a.gleam (f:3)`),
  and not `let_assert at`. `assert` shows the operator and the two sides, and
  `let assert` shows the value, as today. The fork has to keep these values.
- `inspect` writes the labels of the fields, and the hook of `inspect` writes
  `//world`, the colors and the styles as today.
- The stack overflow becomes the message of sgleam (`Stack overflow` and the
  functions), taken from the name section, without the 20 addresses of the
  trap. Wasm has no lines, so the message says only the function.
- Wasm is 10 to 30 times faster. `fib(30)` takes 0.02 s on wasmtime, against
  0.55 s on native sgleam.

### The stack

On Node and on Deno, a recursion that is not a tail call goes past 5,000 levels
and fails before 10,000 with cold code. After V8 optimizes the function, it
reaches 70,000. A REPL entry is always a new module, so the student always sees
the cold case. The browser of today fails earlier, between 2,000 and 4,000, and
native sgleam reaches 88,000. The stack of a browser worker cannot be
configured. The limit has to be measured in the real worker of simplecode, on
Chrome and on Firefox, and documented.

### The API of `env` in simplecode

Agreed with the agent of `sc` on 2026-11-05. `ENGINE.md` of simplecode describes
it, and `src/wasm_host.ts` implements it.

- `wasm_instantiate(bytes, len, slots, n, out) -> status`. Each import has a
  slot `{u32 kind, i32 value}`, in the order of the imports. Kind 0 is the
  default of the host, 1 is the handle in `value`, 2 is a constant i32 global
  and 3 is a new mutable i32 global. The detail of a failure is in `*out`.
- `wasm_export(inst, name, len) -> handle`, with 0 if the name does not exist.
  Instance 0 is the engine itself. Each answer is a new handle, so the engine
  keeps one handle per export.
- `wasm_call(func, sig, sig_len, vals) -> status`. The signature is
  `params:results` with `i j f d r`.
- `wasm_error`, `wasm_drop`, and `wasm_frames`, `wasm_memory_read` and
  `wasm_memory_write`, which sgleam does not use.
- The status is `OK`, `TRAP` (with the kind in `vals[0]`), `EXIT` (with the code
  of `proc_exit`), `STOP` and `ERROR`.
- Kind 0 works for WASI, for `env.check_interrupt` and for `env.wasm_stack`. A
  WASI function that the host does not have answers `ENOSYS`.

One thing is missing for sgleam. An entry that shows an image calls
`env.draw_svg`, which today belongs only to the engine and reads its memory.
Kind 0 on `env.draw_svg` then reads the memory of the module that calls, as WASI
does.

### Stop

A global counts the function entries, and when it reaches zero the code calls
`env.check_interrupt` and counts again. The generated Gleam code has no loops,
and a tail call (`return_call`) goes through the entry of the called function,
so the function entry is enough. Loops are only in the builtins, such as
`_i64_to_str`, and a long call of a builtin does not stop in the middle. The
fork gains an option to emit the count.

With 1, the code executes `unreachable`, and the engine calls `check_interrupt`
to tell Stop from a stack overflow or from another trap. If Stop has no answer
in one second, the host ends the worker and opens another, and the REPL says
that the entries were lost.

## Steps

1. The host of simplecode gives `env.draw_svg` in kind 0, reading the memory of
   the module that calls.
2. In the fork, the mode in which the module imports the runtime. The runtime
   through `WebAssemblyConfig` and the list of packages that can use
   `"builtins"` are no longer needed, as the Rust of sgleam runs in the host.
3. In sgleam, the stdlib as the package `gleam_stdlib`, and a file without the
   libraries of sgleam runs on `wasmtime`. The tests of `cli/tests/inputs` that
   do not use them pass, with the snapshots reviewed.
4. In the fork, the paths, the color, the header and the values of the errors,
   the labels and the hook of `inspect`, the rewrite of `check`, the list of the
   `*_examples`, the `panic` that can be caught and the option of the overflow
   checks of `Int`.
5. The externals of `lib/sgleam/` in the host, as the steps of
   `plans/done/010-images-on-wasm.md` say.
6. In the fork, the import `repl:N`, the order of the recursive groups and the
   option of Stop. Before the REPL, measure in the browser the time to compile
   an entry, as the compiler runs inside `sgleam.wasm`, and the memory of a long
   session.
7. The REPL with one instance per entry.
8. `wasm/` on top of the primitives of `env`, with `font_face`, and the Deno
   tests with a host that implements them. Measure the stack in the real worker.
9. Remove `rquickjs` from `wasm/`. The native binary keeps it.

## Decisions

- The native binary waits until the time to compile an entry on wasmtime is
  measured (decided on 2026-11-05). The browser changes first.
- `Float` has 64 bits (decided on 2026-11-05).
- `Int` has 64 bits, and an overflow is an error with the file and the line,
  like a `panic` (decided on 2026-11-05). On QuickJS sgleam uses BigInt by
  default, which is exact, so `fat(30)`, which works there, stops with the
  error. The checks are an option of the backend, off by default, and sgleam
  turns it on. With it, the code checks the addition, the subtraction, the
  multiplication, `MIN / -1`, `absolute_value` and the shifts, and
  `float.truncate` and `float.round` of a value out of range. `int.parse` of a
  large number is still `Error(Nil)`.
- A `let` of the REPL whose type is still generic, such as `let xs = []`, is
  generated with each use, so `[1, ..xs]` and then `["a", ..xs]` both work, as
  today (decided on 2026-12-27, in `plans/done/011-wasm-repl-on-srepl.md`). It takes
  the place of the decision of 2026-11-05, where the first use fixed the type.
- The order of a `dict` may differ between the terminal and the page while the
  native binary uses QuickJS (decided on 2026-11-05). It already differs between
  the backends of Gleam, and sgleam does nothing about it.
- The REPL, `echo` and `string.inspect` write the labels of the fields, as in
  `Ponto(x: 1, y: 2.0)` (decided on 2026-11-05).
- `:debug` leaves the REPL of the browser (decided on 2026-11-05). The native
  one still shows the `.mjs`.
- `:time` measures only the call that runs the entry, without the compilation
  and the instantiation, as today it measures only the run on QuickJS (decided
  on 2026-11-05).

## What landed

Steps 1 to 8 are in the table of "Where it stands". `plans/done/014-remove-quickjs.md` did
step 9, and changed three decisions:

- The native binary runs on WebAssembly too, on swasm, and JavaScript and QuickJS
  are gone from sgleam.
- An `Int` has any size, and not 64 bits.
- `:debug` of the native REPL shows only the Gleam code of an input.

Left out, and in `PENDING.md`: simplecode has to be published before this engine
goes there, and the REPL never ran in Safari.
