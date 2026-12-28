# The WebAssembly REPL in the browser, on srepl

Status: draft

On the page, sgleam runs on QuickJS the JavaScript that Gleam generates. In the
terminal, `sgleam wasm-repl` already runs each input as a WebAssembly program,
on srepl and WAMR (`plans/done/011-wasm-repl-on-srepl.md`). This plan brings
that REPL to the page. It covers steps 5 to 8 of
`plans/009-wasm-browser-repl.md`, and what is left of step 2.

The user decided on 2026-12-28 that the page uses the infrastructure that
already runs sc there, and that srepl is the place of what the languages have in
common.

## What exists

- simplecode gives an engine the functions `env.wasm_*` (`ENGINE.md`,
  "Modules"; `src/wasm_host.ts`), which instantiate and call modules with the
  WebAssembly of the browser. sc runs on them.
- srepl has a `Runtime` on these functions, `src/runtime/host.rs`, which came
  from `src/loader/host.rs` of sc. The toy runs on it in Deno and Chromium
  (`toy/web/`).
- `engine/src/webassembly/repl.rs` generates each program, and
  `wamr/session.rs` runs it with the `Session` of srepl.

So the page needs no new way to run a module. What is missing:

| Missing | Where |
|---|---|
| One memory for the session. Chromium 156 holds 124 instances with a memory in a page (`plans/done/001-first-version.md` of srepl), and each input has its own | compiler |
| A program that stops. In a browser only code that calls `env.check_interrupt` does, and the compiler never generates the call | compiler |
| The functions of the module `sgleam`, such as `text_metrics` and `show_image`. `wasm_instantiate` gives only WASI and `env` by default | srepl, sgleam |
| The engine without WAMR: `engine/src/webassembly` is only in native builds | sgleam |
| The lines of a stack overflow: the page gives the offset and the name of a function, and neither its module nor its index | sgleam, simplecode |

## What goes to srepl

Today sgleam, spython, `engines/expr` and sc each write the exports that
`ENGINE.md` asks for (`repl_new`, `repl_run`, `repl_ready`, `repl_complete`, the
strings), over a shell of their own. srepl gets:

1. **The functions of a language on every runtime.** `HostFunction` moves out of
   `runtime/wamr`. A function receives the memory of the cell as a value with
   `read` and `write`, and not as a `&mut [u8]`, since the page can only copy
   (`wasm_memory_read` and `wasm_memory_write`). On the page a function is an
   export of the engine, which `wasm_export(0, name)` gives as a handle, so
   simplecode does not change for it.
2. **The exports of `ENGINE.md`**, in a module `page`, over `srepl::shell`. The
   language gives how to start a session from the code and the configuration, and
   what is only its own (`format`, `version`, `repl_coverage`, `font_face`).
3. **The shell.** sgleam replaces `engine/src/shell.rs` with `srepl::shell`, in
   the terminal and on the page.

sgleam and the toy use the three in this plan. spython, `engines/expr` and sc
move later, each with its own plan, as decision 3 of plan 001 of srepl says for
sc. sc also needs calls with arguments, globals made by the host and the
stacks of `env.wasm_stack`. These are not added before sc uses them.

## The changes in the compiler

**This changes the Gleam compiler**, in the fork, branch `sgleam-wasm`. Nothing
in it names sgleam.

- **The memory of a session.** The first program defines the memory and the
  stack pointer of `builtins-wasm` and exports both, and the others import them.
  They need the same stack pointer, as a program calls the shared functions of
  the first one and the closures of any other in the middle of its own work.
  The arena keeps its top in the memory, so it is shared too. Each program still
  has a copy of the Rust functions that it uses, and writes the same data at the
  same addresses. `run` puts the stack pointer and the arena back to their
  start, which also frees what an input that stopped left there.
- **A Stop.** An option of `WebAssemblyConfig` makes each function count its
  entry in a global, call `env.check_interrupt` when the count ends, and execute
  `unreachable` when the answer is 1. The code of Gleam has no loops. The
  terminal leaves it off, as WAMR stops the code by itself.

## Options

- **One memory for each program, dropped when the program ends.** Not possible:
  a program that computed a `let`, or whose closure is alive, stays.
- **One memory only on the page.** Not chosen: two ways to link a session would
  need two sets of tests, and the terminal gains from it too.
- **The functions of `sgleam` as defaults of `wasm_host.ts`.** Not chosen:
  simplecode would know a language.
- **A new kind of import in `wasm_instantiate`, which tells the engine the
  memory of the caller.** Not needed with one memory for the session.
- **The binary of the page only with WebAssembly at once.** Not chosen: see
  "The change on the page".

## The change on the page

`sgleam.wasm` has both targets for a while. `repl_new` runs on WebAssembly with
`target=webassembly` in its configuration, and on JavaScript without it, so the
page of today does not change until simplecode sends the key. An engine that
does not know a key ignores it.

What the page would lose, and blocks the change of the default:

- the coverage of the examples, which only QuickJS measures;
- the image in the failure of a check, which needs the compiler (C4 and R14 of
  `plans/003-wasm-sgleam.md`).

`rquickjs` leaves the page after these, in step 9 of plan 009.

## Steps

Each step ends with its checks passing.

1. **Measure first**, with a prototype outside the repository: the time of an
   input and the memory of a session of 1,000 inputs in Chromium, with the
   compiler inside `sgleam.wasm`; the size of `sgleam.wasm`, 8.0 MB today; and
   the depth of a recursion in the worker. If an input takes more than 100 ms,
   stop and ask the user.
2. Compiler: the memory of a session. Test: two programs that call each other
   while both have text in the arena.
3. Compiler: the option of the Stop. Measure its cost on `benchmark/webassembly`.
4. srepl: `HostFunction` on every runtime. Test: the list of `tests/runtimes/`,
   and the toy in Deno.
5. srepl: the module `page`, used by the toy.
6. sgleam: `srepl::shell` in the place of `engine/src/shell.rs`.
7. sgleam: what `wamr/session.rs` has and does not need WAMR moves out, and
   `WebAssemblyEngine` gets the runtime of the page. The functions of
   `imports.rs` and `images.rs` use the memory of step 4.
8. simplecode: `wasm_frames` says the module of each frame, when the browser
   does, and `env.wasm_try` keeps the frames of the overflow that it caught.
   sgleam reads the lines from the offsets. A browser that does not say them
   shows only the message.
9. sgleam: `wasm/` with `target=webassembly`, over `srepl::page`. The Deno tests
   run each session on both targets, on the host of simplecode, and the
   differences that plan 009 accepted are listed in the tests.
10. A real page, in Chromium and Firefox: images, a world, a Stop, a stack
    overflow, 1,000 inputs, and 200 runs of the editor, since each one starts a
    session with a new memory.

## Decisions for the user

1. Whether the page keeps QuickJS only for the coverage, or waits for coverage
   on WebAssembly, before the default changes.
