# The WebAssembly REPL in the browser, on srepl

Status: done, on 2026-12-28, from baf5b196a to a49b6c88c, and in the fork from
1b0eb2d9c to 3c8f80926.

Reviewed twice, on 2026-12-28. After the first review the user asked for no
generated code in srepl, and for a second review. The first had two subagents,
with prototypes in copies of the repositories:

- One checked the compiler, with programs on node that share one memory and that
  ask for a Stop. Because of it there are the rules of the memory, the cost and
  the limits of the Stop, and other tests in the steps of the compiler.
- One checked srepl, sgleam and the page, with this REPL inside `sgleam.wasm` in
  Deno, Chromium and Firefox. Because of it there are "What was measured", the
  guard of the functions of a language, the frames of each
  browser, `sgleam/check` in what the page would lose, and what `repl_new` does.

The second had two others:

- One checked the functions of a language, with the exports of the real engine in
  `sgleam.wasm`, on node, Deno, Chromium and Firefox. Because of it there are the
  size of the guard and how it is written, the mark of a function that did not
  end, the need of one memory, and a smaller part in srepl.
- One checked the whole text, and a memory that two cells share on WAMR. Because
  of it `wasm_frames` keeps its format, there are the three waves, what changes
  in the Tab, what `page` needs, and the decisions 1 to 3.

The author read in the code that `sgleam/check` has no WebAssembly version, that
simplecode always sends `coverage=true` and never `bigint`, and that only
`wasm_stack` raises `stackTraceLimit`, how sc reads `wasm_frames`, how the Tab
of srepl works, and which tests of the page the CI runs.

After the reviews the user moved the host of the modules from simplecode to
srepl (decision 3). That part, step 3 and "The host" below, was not reviewed: the
author read the files, their imports and who uses them.

On the page, sgleam runs on QuickJS the JavaScript that Gleam generates. In the
terminal, `sgleam wasm-repl` already runs each input as a WebAssembly program,
on srepl and WAMR (`plans/done/011-wasm-repl-on-srepl.md`). This plan brings
that REPL to the page. It covers steps 5 to 8 of
`plans/done/009-wasm-browser-repl.md`, and what is left of step 2.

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
| The lines of a stack overflow: the browser gives the module and the offset of a call, and `wasmFrames` of simplecode drops the module of V8 | srepl, sgleam |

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
- The guard, on 2026-12-28, by the third reviewer, with the functions of images
  of sgleam. Without it, the overflow broke the engine every time. 200 calls
  were too few: for `same_pixels` in Firefox, and in V8 for the first call of a
  function of JavaScript, such as `draw_svg`. 1,200 passed the 66 trials in Deno
  and in Chromium, and those that finished in Firefox, where the longest lists
  took too long. 200 calls cost about 0.35 us in V8. Images nested 3,000 deep
  needed no more than small ones.
- Chromium stopped at input 119, with "Cannot allocate Wasm memory". 200
  sessions, one after the other, passed in both browsers.

## What goes to srepl

Today sgleam, spython, `engines/expr` and sc each write the exports that
`ENGINE.md` asks for (`repl_new`, `repl_run`, `repl_ready`, `repl_complete`, the
strings), over a shell of their own. srepl gets these three, and the host below:

1. **The functions of a language on the page.** A cell can call only an export of
   a module, so the functions are exports of the engine in plain Rust, such as
   `sgleam_text_metrics`. sgleam writes them from `memory_functions!`, the list
   that already declares them for WAMR and wasmtime. `Host` gets a table with the
   module, the name and the export of each import, asks `wasm_export(0, name)`
   for it, and gives it to the cells. WASI stays with the host, which does not
   change for any of this. `HostFunction` stays as it is, for WAMR.

   srepl has four things for them:

   - The memory, to `read` and `write`, as the page can only copy. An export does
     not know which cell called it, and `print` of the first program is called by
     all, so the session needs one memory.
   - The guard. A stack overflow inside the engine leaves its state broken. So
     each export first makes nested calls that do nothing, and an overflow comes
     there, before the engine changes anything. Plan 004 of srepl says how it is
     written: 64 calls that take 1 KB each, since the browsers put many of 1,200
     small calls inside others once the code is hot.
   - The mark. An export marks that it started, and that it ended. If a cell ends,
     or another function starts, with the first mark only, the Rust panicked or
     overflowed, and its state is broken: the engine traps out of `repl_run`, and
     the page replaces it, as it does today after a panic.
   - The frames of the last trap, for the lines of an overflow.
2. **The exports of `ENGINE.md`**, in a module `page`: a trait that the language
   implements, and a macro that writes the exports in its crate, as an export can
   not be generic. The trait has the session, which owns a `srepl::shell::Shell`
   and what the language keeps with it, such as the coverage; how to make one from
   the code and the configuration; the stream of the errors of the commands; what
   to do before the first call, such as the handler of a panic; and a `format`
   that can refuse. The page asks which of `version`, `repl_ready`,
   `repl_complete`, `repl_coverage` and `font_face` exist, so the language chooses
   these. The functions that pass strings are public, as sgleam has exports of its
   own.
3. **The shell.** sgleam replaces `engine/src/shell.rs` with `srepl::shell`, in
   the terminal and on the page. Plan 011 left this out, as it touches the default
   REPL. sgleam gives its stdout for the errors of the commands, and registers a
   `:time` of its own, for which srepl makes `format_duration` public. Two things
   change for the user:
   - an input that starts with `::` is code, and no unknown command;
   - the Tab offers a command only at the start of the input, and nothing in the
     word after `:theme`. Today `1 + :ty` offers `:type`, and `:theme l` offers
     `let`.

**The host**, in TypeScript, comes from simplecode, whose repository is private,
to srepl, which is public: `src/wasm_host.ts`, `src/wasi.ts`, `src/wasm_memory.ts`,
their three tests, and the section "Modules" of `ENGINE.md`. They import nothing
else of simplecode, and only its `worker.ts` and its tests import them. simplecode
then imports them from srepl at a fixed commit, as it does with sinteract.
`env.ts` stays, as `draw_svg` belongs to the page. sc imports none of them.

sgleam keeps `wasm/tests/wasi.ts`, which looks like a copy and is not one: it has
a clock that the tests move, and another `SessionPipe`. `makeWasmHost` takes the
WASI as an argument, so the tests give it theirs.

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
  the docs of `session.rs` say so. The session has one
  random generator, whose state is in the memory. The start of a module runs
  before `run`, so it uses neither the Rust stack nor the arena.

  On WAMR, cells written by hand share a memory that grows in the middle of a
  call from one to the other, and so do the functions of the language (the fourth
  reviewer, on srepl `cd99703`).

  Only the first program has the data of `builtins-wasm`, 65 kB, and always has it.
  The others find it at the same addresses, so the text of a float or
  `string.length` no longer brings it to an input.
- **A Stop.** An option of `WebAssemblyConfig` makes each function count its
  entry in a global. When the count ends, the function sets it back, calls
  `env.check_interrupt`, and executes `unreachable` when the answer is 1. A
  function of Gleam has no loops, and a tail call enters the function again. The
  modules of the runtime do not count, nor do the functions that the compiler
  writes, such as equality, or the ones in Rust. A long one of these does not
  stop, and then the page ends the worker after one second, as it does today. The
  terminal leaves the option off, as WAMR stops the code by itself.

  It has a cost, more than the 18% and 41% of the prototype. On Chromium 156, under
  load, `fib(35)` goes from 17 to 35 ms, a loop of 100 million calls from 19 to
  28 ms, and a sort of a list takes about 10% more. Deno is alike, and node 24 is
  worse, 93% and 165%. The count alone costs 13%: the rest is that a function
  that called nothing now has a call. Five other ways to write it changed little.

## Options

- **One memory for each program, dropped when the program ends.** Not possible:
  a program that computed a `let`, or whose closure is alive, stays.
- **One memory only on the page.** Not chosen: two ways to link a session would
  need two sets of tests, and the terminal gains from it too.
- **A module that srepl generates between the cells and the engine**, with a
  typed function for each one of the language and the guard. It was in the plan
  after the first review. Not chosen: the user found it strange that srepl
  generates code, and the exports of the engine do the same with no module and no
  `wasm-encoder`.
- **srepl and sinteract as one library.** Not chosen: `sgleam run`, spython and
  `engines/expr` use sinteract without srepl, and sc is to use srepl without
  sinteract. If spython on WebAssembly needs the functions of images of sgleam,
  these can move to a place for both.
- **The functions of `sgleam` as defaults of `wasm_host.ts`.** Not chosen: the
  host would know a language.
- **The host stays in simplecode**, and the tests on WebAssembly run only on the
  machine of the user, or the CI has a key. Not chosen: nobody else could run
  them, or there would be a key to look after.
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
  An `assert` works (R8 and R14 of `plans/done/003-wasm-sgleam.md`).

Each of the two needs a plan, and `rquickjs` leaves the page after them, in step
9 of plan 009. Two changes come with WebAssembly, and plan 009 decided both: an
`Int` has 64 bits and an overflow is an error, where the page of today has the
numbers of JavaScript, and the page has no `:debug`.

## Steps

Three waves, each with its review at the end. Each step ends with its checks
passing. Step 8 needs steps 1 and 2, and steps 3 to 7 need no other wave.

### Wave 1, the compiler

Done on 2026-12-28, in the fork from `f9c6aff4e` to `3c8f80926`, with its review.

1. The memory of a session. Tests in the fork, on node: a later program defines
   no memory; one program reads what another wrote; the arena starts at the same
   place after a leak; the stack pointer is back after a trap in Rust; the first
   program has an empty `main`; the memory grows in one program and another uses
   it. Then in sgleam, on WAMR: the last one, and 1,000 inputs measured before
   and after. It closes "the memory of a print that stops" of `PENDING.md`.
2. The option of the Stop. Tests: a call to itself and between two functions,
   inside `failure.catch` and `stack_overflow_try`, in a closure of an earlier
   program, and an input after a Stop. Measure it again on an idle machine.

The memory, measured on WAMR with sessions of 1,000 inputs, each followed by a
text, in release builds, before and after at the same time, under load:

| | Lists, before | After | Records and images, before | After |
|---|---:|---:|---:|---:|
| Resident, after 1,000 | 270 MiB | 237 MiB | 516 MiB | 327 MiB |
| CPU of an input, 100 to 960 | 6.9 ms | 6.8 ms | 11.5 ms | 10.3 ms |

### Wave 2, srepl and simplecode

Done on 2026-12-28, by the plan `plans/done/004-the-page.md` of srepl, from
`188af2c` to `0bfe7aa` there, with its review. simplecode uses it since `0b227d1`,
and the user still has to publish it, before step 10 at the latest. Two things for
the third wave: the `dev` profile of the workspace of sgleam needs `opt-level = 1`
for srepl and for the crate with the exports, and a cell needs a name without a
`.`, which `repl1` has.

3. srepl: the host. Before the push, read the files and the tests whole for
   anything private, as it can not be taken back. The toy uses it, so `make
   test-web` and the flake need no simplecode, and the CI of srepl runs the tests
   of the host and of the toy in Deno. Then simplecode imports it from srepl and
   deletes its own, with its tests and its page as before. The user approves each
   push.
4. srepl: in the host, a new import gives the frames of the last trap with the module and
   the index of each. `wasm_frames` keeps its format, which sc and srepl read.
   `wasm_call` and `env.wasm_try` raise `stackTraceLimit`, as Chromium keeps 10
   frames, and `wasm_try` keeps the frames of what it caught. Firefox gives the
   module as the start of the name. Safari gives no offset, by its code, and shows
   only the message. simplecode gets the new commit of srepl before any engine
   imports it.
5. srepl: the functions of a language on the page. Tests, in Deno and in Chromium:
   60 overflows in a recursion that calls a function, 1,000 caught by `wasm_try`
   in one run, a panic, and the guard still in the binary after `wasm-opt`.
6. srepl: the module `page`, used by the toy, which gets a `cdylib`.

### Wave 3, sgleam

7. `srepl::shell` in the place of `engine/src/shell.rs`. The editor of the
   terminal shares the shell, as `enter` and `complete` take `&mut self`. `run`,
   `type_of` and `:time` clear the interrupt, as the shell of srepl does not.
8. What `wamr/session.rs` has and does not need WAMR moves out, and
   `WebAssemblyEngine` gets the runtime of the page. The functions of `imports.rs`
   and `images.rs` take a small trait of sgleam with `read` and `write`, for the
   slice of WAMR and wasmtime and for the memory of the page, and
   `scene/encoded.rs` builds for the page. Their state lives outside the engine,
   which is borrowed for the whole run. `print_image` draws with `draw_svg`. The
   lines of an overflow come from the offsets. A run that returns after a Stop is
   interrupted, as in the terminal. Tests: `same_pixels` and the first
   `print_image` at the end of the stack, in Chromium and Firefox.
9. `wasm/` with `target=webassembly`, over `srepl::page`. One build, from the text
   of the page, gives the examples and the session, with the warnings that the
   page shows today. The session opens also when an example fails or a Stop ends
   them. `InputNotSupported` does not tell the page to use `sgleam repl`. The Deno
   tests run each session on both targets, also in the CI, with the host of srepl
   at the commit of `Cargo.lock`, which a test checks.
10. A real page, in Chromium and Firefox: images, a world, a Stop in a loop, in a
   world and in a `sleep`, an overflow in a cycle of six functions and in one
   `assert` before another, stdin, and 1,000 inputs. If the median of a small
   input passes 100 ms, stop and ask the user.

## Decisions for the user

1. New places for `unsafe`, in the "Exceptions" of the two `AGENTS.md`. In srepl,
   `src/page.rs` and the toy, for the pointers of the page and the names of the
   exports, and the guard. In sgleam, the exports of the functions, in `engine`.
   `wasm/src/lib.rs` has it already. Accepted by the user on 2026-12-28.
2. srepl as a dependency of every build of sgleam, without default features. Today
   only the feature `wamr` brings it. The shell and the page need it. Accepted by
   the user on 2026-12-28.
3. The host moves from simplecode to srepl, which makes it public, so that the
   tests of step 9 run in the CI of sgleam. Accepted by the user on 2026-12-28.

## What landed

- In the fork, the memory that the programs of a session share and the option
  `check_interrupt`. **They change the Gleam compiler**, for any session of
  programs and any host.
- In srepl, the host of the modules, the functions of a language on the page, and
  the module `page`.
- In sgleam, the commands and the keys of the REPL come from `srepl::shell`, so an
  input that starts with `::` is code, and the Tab offers a command only at the
  start of the input. `wasm/` exports `srepl::page`, and `target=webassembly` runs
  the examples and the session on `engine/src/webassembly/page.rs`. Without the
  key, the page stays on JavaScript.
- A function of the host returns 2 when it fails after a Stop, and the program
  runs until the Stop ends it, as a function of the engine can not end a program.
- The host of srepl says that it does not have an import only in the text of an
  error, which `page.rs` reads.

Each session of the Deno tests runs on both targets, but for what only one has.
The CI runs them, with the host of srepl at the commit of `Cargo.lock`.

On 2026-12-28 a script ran the binary of `make wasm` in a worker of a page, in
Chromium and in Firefox, on the host of srepl and the WASI of `wasm/tests/`. All
of step 10 passed in both. The machine had other builds running:

| | Chromium | Firefox |
|---|---:|---:|
| An input, median of 1,000, in three runs | 3.2, 4.8 and 3.8 ms | 4.1, 5.3 and 11.3 ms |
| `repl_new` | 150 to 265 ms | 229 to 420 ms |
| A Stop pressed after 500 ms, in a loop and in a `sleep` | 501 to 521 ms | 501 to 521 ms |

The script gave the wait of `poll_oneoff` that a Stop ends, as the page does. The
binary has 8.13 MB, and 3.60 MB with gzip.

Left out, and in `PENDING.md`: the test in simplecode, which has to be published
first, the time to open a session, the memory of a long one, and what the page
needs to make WebAssembly its default.
