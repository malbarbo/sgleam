# The WebAssembly REPL in the browser, on srepl

Status: reviewed. Two subagents checked the draft on 2026-12-28, with prototypes in
copies of the repositories:

- One checked the compiler, with programs on node that share one memory and that
  ask for a Stop. Because of it there are the rules of the memory, the cost and
  the limits of the Stop, and other tests in steps 2 and 3.
- One checked srepl, sgleam and the page, with this REPL inside `sgleam.wasm` in
  Deno, Chromium and Firefox. Because of it there are "What was measured", the
  adapter and the guard of the functions of a language, the frames of each
  browser, `sgleam/check` in what the page would lose, and what `repl_new` does.

The author read in the code that `sgleam/check` has no WebAssembly version, that
simplecode always sends `coverage=true` and never `bigint`, and that only
`wasm_stack` raises `stackTraceLimit`.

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
| The lines of a stack overflow: the browser gives the module and the offset of a call, and `wasmFrames` of simplecode drops the module of V8 | simplecode, srepl, sgleam |

## What was measured

On 2026-12-28, by the second reviewer, with a load of 26 to 58. The prototype
gives each input a memory of its own, and does not have the changes in the
compiler.

| | Deno | Chromium 156 | Firefox 153 |
|---|---:|---:|---:|
| An input, median | 2.9 ms | 3.8 ms | 8.1 ms |
| Generation, instantiation and call, average | 1.9, 0.28, 0.11 | 2.5, 0.51, 0.14 | 6.7, 1.7, 0.15 |
| `repl_new`, after the first | 130 ms | 112 ms | 107 ms |
| Depth of `1 + d(n - 1)` in a worker | | 7,000 | 24,500 |

- JavaScript in the same binary took 9.5 ms for an input in Deno, and about
  130 ms for `repl_new`.
- In Deno an image took 14 ms, and the first world 142 ms.
- `sgleam.wasm` grows from 7.99 to 8.13 MB, and from 3.54 to 3.59 MB with gzip.
- Chromium stopped at input 119, with "Cannot allocate Wasm memory". 200
  sessions, one after the other, passed in both browsers.

## What goes to srepl

Today sgleam, spython, `engines/expr` and sc each write the exports that
`ENGINE.md` asks for (`repl_new`, `repl_run`, `repl_ready`, `repl_complete`, the
strings), over a shell of their own. srepl gets:

1. **The functions of a language on every runtime.** `HostFunction` moves out of
   `runtime/wamr`. A function receives the memory of the cell as a value with
   `read` and `write`, and not as a `&mut [u8]`, since the page can only copy
   (`wasm_memory_read` and `wasm_memory_write`).

   On the page, a cell can call only an export of a module, and a `HostFunction`
   is a closure. So srepl exports one function of the engine that calls any of
   them by number, and generates one small module, the adapter, with a typed
   function for each. This one puts the arguments in the memory of the engine,
   calls the export and gives the result back. When the function ends the cell,
   the engine keeps the code and the adapter executes `unreachable`. WASI stays
   with simplecode, which does not change for any of this.

   The adapter also guards the engine. A stack overflow inside it leaves its
   state broken: in the prototype the next input ended in a panic. So the adapter
   first makes 200 nested calls that do nothing, and an overflow comes there,
   before the engine changes anything. With it, 60 overflows in a row left the
   session whole.
2. **The exports of `ENGINE.md`**, in a module `page`, over `srepl::shell`: a
   trait that the language implements, and a macro that writes the exports in its
   crate, as an export can not be generic. The optional exports are chosen one by
   one, since the page asks which ones exist.
3. **The shell.** sgleam replaces `engine/src/shell.rs` with `srepl::shell`, in
   the terminal and on the page. The user sees the same: sgleam gives its stdout
   for the errors of the commands too, and registers a `:time` of its own. One
   thing changes: an input that starts with `::` is code, and no unknown command.

sgleam and the toy use the three in this plan. spython, `engines/expr` and sc
move later, each with its own plan, as decision 3 of plan 001 of srepl says for
sc. sc also needs calls with arguments, globals made by the host and the
stacks of `env.wasm_stack`. These are not added before sc uses them.

## The changes in the compiler

**This changes the Gleam compiler**, in the fork, branch `sgleam-wasm`. Nothing
in it names sgleam.

- **The memory of a session.** The first program defines the memory and the
  stack pointer of `builtins-wasm` and exports both, also when its `main` uses
  neither. The others import them, and export the memory again as `memory`, where
  srepl looks for it. `Session::exports` has the two names, in the first program.
  Each program still has a copy of the Rust functions that it uses.

  `run` puts the stack pointer and the top of the arena back to their start,
  which repairs what a trap left in the Rust of any program, and frees what an
  input that stopped left in the arena. So an address does not outlive a run, and
  the docs of `memory.alloc` and `Session::shared` say so. The session has one
  random generator, whose state is in the memory.

  A program that starts writes the data of `builtins-wasm` again. That is safe
  while all of it is constant, as today: the state (`TOP`, `RNG`, `FLOAT_WIDTH`)
  starts at zero and is in no segment. A test fails if that changes.
- **A Stop.** An option of `WebAssemblyConfig` makes each function count its
  entry in a global. When the count ends, the function sets it back, calls
  `env.check_interrupt`, and executes `unreachable` when the answer is 1. A
  function of Gleam has no loops, and a tail call enters the function again. The
  modules of the runtime do not count, nor do the functions that the compiler
  writes, such as equality, or the ones in Rust. A long one of these does not
  stop, and then the page ends the worker after one second, as it does today. The
  terminal leaves the option off, as WAMR stops the code by itself.

  It has a cost. In a prototype that counted the runtime too, on node under load:
  18% for `fib`, 41% for a loop that does nothing else, 15% for `list.sort`, and
  9.5% more bytes.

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

This plan does not change the default. What the page would lose with it today:

- the coverage of the examples, which only QuickJS measures. With
  `target=webassembly`, `repl_coverage` answers 0, that it measured nothing;
- the functions of `sgleam/check`, all of them, which exist only on JavaScript.
  An `assert` works (R8 and R14 of `plans/003-wasm-sgleam.md`).

Each of the two needs a plan, and `rquickjs` leaves the page after them, in step
9 of plan 009. Two changes come with WebAssembly, and plan 009 decided both: an
`Int` has 64 bits and an overflow is an error, where the page of today has the
numbers of JavaScript, and the page has no `:debug`.

## Steps

Each step ends with its checks passing.

1. srepl: the functions of a language on every runtime, with the adapter. Tests:
   the list of `tests/runtimes/`, the toy in Deno, and a recursion that calls a
   function of the language and overflows 60 times.
2. Compiler: the memory of a session. Tests: a later program defines no memory;
   one program reads what another wrote; the arena starts at the same place after
   a leak; the stack pointer is back after a trap in Rust; the first program has
   an empty `main`; the memory grows in one program and another uses it. The last
   one runs on WAMR too, where no one tried it. Measure 1,000 inputs on WAMR
   before and after.
3. Compiler: the option of the Stop. Tests: a call to itself and between two
   functions, inside `failure.catch` and `stack_overflow_try`, in a closure of an
   earlier program, and an input after a Stop. Measure it again on an idle
   machine.
4. simplecode: `wasm_frames` gives the module and the index of each frame,
   `wasm_call` and `env.wasm_try` raise `stackTraceLimit`, as Chromium keeps 10
   frames, and `wasm_try` keeps the frames of what it caught. srepl gives them to
   the language. Safari gives no offset, by its code, and shows only the message.
5. srepl: the module `page`, used by the toy.
6. sgleam: `srepl::shell` in the place of `engine/src/shell.rs`. The editor of
   the terminal shares the shell, as `enter` and `complete` take `&mut self`.
7. sgleam: what `wamr/session.rs` has and does not need WAMR moves out, and
   `WebAssemblyEngine` gets the runtime of the page. `imports.rs`, `images.rs`
   and `scene/encoded.rs` build for the page, with the memory of step 1.
   `print_image` draws with `draw_svg`. The lines of an overflow come from the
   offsets. A run that returns after a Stop is interrupted, as in the terminal.
8. sgleam: `wasm/` with `target=webassembly`, over `srepl::page`. One build, from
   the text of the page, gives the examples and the session, with the warnings
   that the page shows today. The session opens also when an example fails or a
   Stop ends them. The Deno tests run each session on both targets, on the host
   of simplecode, whose directory comes from `SIMPLECODE`, as in srepl.
9. A real page, in Chromium and Firefox: images, a world, a Stop in a loop, in a
   world and in a `sleep`, an overflow in a cycle of six functions and in one
   `assert` before another, stdin, and 1,000 inputs. If the median of a small
   input passes 100 ms, stop and ask the user.

Steps 1 and 4 to 7 do not need the compiler, as a short session works with a
memory for each input.

## Decisions for the user

1. srepl gets `wasm-encoder` as a dependency, which writes the adapter. It is in
   the `Cargo.lock` already, through wasmtime, but the page does not build
   wasmtime. Without it, each language would write its exports with a macro, and
   the guard of the stack would need another place.
