# Run everything on WebAssembly and remove QuickJS

Status: draft

sgleam runs on QuickJS the JavaScript that Gleam generates. The WebAssembly
backend already runs programs, tests and the REPL, behind the hidden commands
`wasm`, `wasm-test` and `wasm-repl` and the key `target=webassembly` of the page.
This plan makes WebAssembly the only target, in the terminal and on the page:
natively on swasm, in place of WAMR and wasmtime, and with an `Int` of any size,
as on JavaScript. Then QuickJS and the JavaScript FFI go away.

It ends step 9 of `plans/009-wasm-browser-repl.md`, and goes past it, as that
plan keeps QuickJS in the native binary. It also ends R8, R11 and R14 of
`plans/003-wasm-sgleam.md`.

## What was tried

On 2026-12-30, in a copy of `3e61395d8`, on x86_64 Linux with glibc, with the
fork of Gleam at `9a38557a1`, `gleam-stdlib` at `f4bfe9b` and srepl at `2ce5c8c`,
which has swasm at `e1487bb`:

- `engine/src/webassembly/wamr.rs` compiles on swasm with the names changed, and
  the feature `srepl/wamr` with `srepl/swasm`. All the native tests passed, with
  each session of the REPL also on `sgleam wasm-repl`, and so did the ignored
  ones, of images. The tests of the page did not run.
- With `int: WasmInt::Big` in `webassembly_config`, five tests failed. Four expect
  the limit of 64 bits: `run_wasm_main_int_overflow`,
  `run_wasm_main_int_overflow_bit_array`,
  `an_input_that_the_target_does_not_have_leaves_the_session` and
  `wasm_repl_places_an_error_of_an_earlier_input`. The fifth,
  `test_wasm_check_assert_overflow`, has one error less for the same reason.
  A sixth, `the_program_of_an_input_is_small`, refuses the 11,482 bytes of
  `list.map([1, 2], fn(x) { x + 1 })`. The images did not run with `big`.

The CPU time of the whole command, compile included, the median of 5 runs of a
release build. The machine was loaded (19 to 29, with 20 threads), so read only
the large differences:

| Program | QuickJS | swasm, `i64` | swasm, `big` |
|---|---:|---:|---:|
| `"hello"` | 130 ms | 160 ms | 170 ms |
| `fib(30)` | 290 ms | 200 ms | 220 ms |
| `list.sort` of 200,000 ints | 2,410 ms | 450 ms | 890 ms |
| Counting 60,000 words in a `Dict` | 750 ms | 280 ms | 290 ms |
| `fact(1500)` | 130 ms | overflow | 130 ms |
| An image of 3^8 triangles | 130 ms | 150 ms | 170 ms |

So no program got much slower, and the start may cost some tens of ms.

## What is missing

| Missing | Today |
|---|---|
| `eq`, `approx`, `same`, `true` and `false` of `sgleam/check` | Only on JavaScript, where the compiler treats the module as special |
| The coverage of `sgleam test` and of the page | `run_marked` of `engine/src/run.rs` reads the marks from QuickJS |
| `sgleam test` with many files | `tests_program` takes only the first |
| `sgleam server` on WebAssembly | `Command::Server` runs on JavaScript. Not tried on WebAssembly |
| `run`, `repl` and `test` | On QuickJS |
| The page | JavaScript without `target=webassembly` |

## Wave 1: swasm and `big`

1. Update srepl, gleam-core and the hash of `gleam-stdlib` in `engine/build.rs`,
   and the revision of srepl in `wasm/tests/deno.json`, in one commit, as srepl
   no longer has WAMR. `webassembly/wamr/` becomes `webassembly/swasm/`, and
   the feature `wamr` goes away: swasm is always in the native build.
2. Remove `webassembly/wasmtime.rs`, the features `wasmtime` and `wasm-repl`, and
   the targets `check-wamr` and `test-wamr`: `cargo test` compares each session of
   the REPL on the two targets until wave 3.
3. Put the notices of swasm (`ATTRIBUTIONS.md`) in every archive of
   `release.yaml`, as its licence asks, and what swasm needs to build, clang-cl on
   Windows, in the workflows.
4. `int: WasmInt::Big`, on the terminal and on the page. The snapshots of the
   overflow become those of JavaScript. The limit of
   `the_program_of_an_input_is_small` goes up to what is measured, with the reason
   in the commit.

The wave ends with the CI green on its five targets. Until it does, nothing
says that swasm works in sgleam outside Linux on x86_64.

## Wave 2: what only JavaScript has

5. **In the fork, the calls of a check.** An option of `[webassembly]`, beside
   `assert`:

   ```toml
   [webassembly]
   check = { module = "sgleam/check", run = "sgleam/internal/check" }
   ```

   In the package of the program, a call of a public function `f` of `module`
   becomes a call of the function `f` of `run`, with the file, the function and
   the line, and each argument in an anonymous function. A function of `module`
   used as a value, also in a constant, becomes an anonymous function that makes
   that call, with the place where the name is written. The compiler checks that
   `run.f` has the type of `f` with these changes. The names of sgleam stay out of
   the compiler. It is the rewrite that `asserts.rs` does to `assert`, in the same
   copy of the module.
6. **`sgleam/internal/check`**, in Gleam. Each function runs its arguments and its
   comparison in `failure.isolate`, counts in the counters of `internal/tests`,
   and prints as `show_check_failure` of `sgleam_ffi.mjs` does. An image of a
   failure draws under its label. The counters and `location` of
   `internal/tests.gleam` are shared, and not written again.
   The result has to be the snapshots `run_tests` of the 12 inputs that use
   `sgleam/check`.
7. **The tests of many files**: `tests_launcher` takes the modules, and lists the
   examples of each, in the order of `run_modules_tests`.
8. **Coverage.** `hit` of `internal/coverage.gleam` gets a function of the host,
   `sgleam.coverage_hit`, that keeps the marks in the state of the program, so
   they stay after a panic or a trap. `hit_true` and `hit_false` become Gleam
   that calls it. `run_modules_coverage` gives the marks to the regions as today.
   `rewrite` asks if a function runs on WebAssembly. The rewrite and the report do
   not change. On the page, `repl_coverage` answers with them.
9. **`sgleam server`**: run `cli/tests/server.rs` also on WebAssembly, and fix what
   it finds.

The wave ends when each test of `sgleam test`, `run`, `server` and the REPL passes
on WebAssembly, or is in "What changes for the user".

## Wave 3: the switch

10. `run`, `test`, `repl` and `server` run on WebAssembly. `wasm`, `wasm-test` and
    `wasm-repl` go away. The snapshots `run_wasm` and `test_wasm` replace
    `run_file` and `run_tests`. Read the diff of each one that changes.
11. The page: WebAssembly without the key `target`. `target=javascript` is an
    error that says so. It needs a page of simplecode at `0b227d1` or later
    published first.
12. Remove `quickjs.rs`, `scene/javascript.rs`, `run.rs` but for the coverage, the
    JavaScript half of `engine.rs`, `repl.rs` and `gleam.rs`, `sgleam_ffi.mjs`, each
    `@external(javascript, ...)`, and `rquickjs`, `sourcemap` and `stacker` from the
    manifests, where nothing else uses them. `PageEngine` goes with them.
    `wasm/sgleam.ts` and the feature `wasm-backend` stay, on WebAssembly, as they
    compare the terminal and the page.
13. In the fork, remove the special case of `sgleam/check` from the JavaScript
    backend, which goes back to the code of the upstream.
14. The README, `docs/en/`, `docs/pt-br/`, `AGENTS.md` and `CHANGELOG.md`. Close
    the plans 003 and 009, and the items of `PENDING.md` that this ends.

Each step of wave 3 is a commit that can be reverted. Step 12 comes only after the
page of step 11 ran in simplecode.

## What changes for the user

- `-n` goes away, as there is no `Number`. `sgleam -n` is an unknown option.
- `:debug` shows the Gleam code of an input, and no JavaScript.
- An `assert` that is false in an example counts as a failure and the next one
  runs. On JavaScript it is an error that ends the example.
- `NaN` and the infinities show as `NaN.0` and `Infinity.0`, and not as
  `//js(NaN)`. Accepted in 009.
- An `Int` of more than 4,194,240 bits fails.
- A stack overflow lists fewer lines in some programs, as
  `main_stackoverflow_fold` has.
- The page needs a browser with WasmGC and exceptions. An older one, which runs
  JavaScript today, stops working. srepl never ran in Safari.
- A program with its own `@external(javascript, ...)` does not run.

## Options

- **The checks by a rewrite of the source in sgleam**, as the coverage does. It
  needs no change in the compiler, but an error of the user would name a source
  they did not write, and it does not know the types, so `use`, a pipe and an
  alias of the module would each be a case. The compiler already does it for
  `assert`.
- **The checks as plain functions, with their arguments computed before.** No
  compiler work, but a `panic` in an argument would end the example, and a failure
  would have no line.
- **To keep wasmtime** as an option. It is faster in a long program, but compiles
  before it starts, and two engines are two sets of tests. swasm is what the REPL
  needs anyway.
- **`int = "i64"`**. Faster in the sort, but it breaks programs that run today,
  such as a factorial.
- **To keep QuickJS in the native binary**, as 009 says. It keeps two versions of
  each function of `lib/sgleam/`, which this plan exists to end.

## Risks

- **A Stop on the page, with a number near the limit**, waits for the runtime, up
  to some seconds. The functions of the runtime do not ask for it.
- **swasm is new.** It passes its suites on three systems, but sgleam ran on it
  only on Linux with glibc. The wave 1 finds what it does on the others.
- **swasm has a heap of at most 1 GiB**, and QuickJS had no such limit.

## Decisions for the user

1. The option `check` in the compiler (step 5).
2. To remove `-n`.
3. To remove wasmtime too.
4. To stop serving browsers without WasmGC.
