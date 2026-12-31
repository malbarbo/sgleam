# Run everything on WebAssembly and remove QuickJS

Status: done on 2026-12-31, from 7a58b43c8 to 717d5cd50, and in the fork of Gleam
to 4dd8bde75. The commits of steps 11 to 14 are local.

The user approved the plan on 2026-12-30, with the decisions at its end.

Two subagents reviewed the draft on 2026-12-30, against the code and with
prototypes in copies of the repositories:

- One checked wave 2, with a prototype of the option `check`, of the marks of the
  coverage and of `sgleam server`. Because of it there are what the rewrite has to do
  with a constant, a pipe and an `assert`, the bug of the compiler to fix before, how
  the marks come back, and the decision 7.
- One checked waves 1 and 3, with the tests of the page and the ignored ones on
  `big`. Because of it there are the cost of large numbers and of memory, the time of
  a Stop, what else step 12 removes, the runs of the CI, and the decisions 5 and 6.

The author read their changes, and ran again only the program that crashes the
compiler.

sgleam runs on QuickJS the JavaScript that Gleam generates. The WebAssembly
backend already runs programs, tests and the REPL, behind the hidden commands
`wasm`, `wasm-test` and `wasm-repl` and the key `target=webassembly` of the page.
This plan makes WebAssembly the only target, in the terminal and on the page:
natively on swasm, in place of WAMR and wasmtime, and with an `Int` of any size,
as JavaScript has in the terminal. Then QuickJS and the JavaScript FFI go away.

It ends step 9 of `plans/done/009-wasm-browser-repl.md`, and goes past it: that plan
keeps QuickJS in the native binary, and decided on an `Int` of 64 bits. It also
ends R8, R11 and R14 of `plans/done/003-wasm-sgleam.md`.

## What was tried

On 2026-12-30, in a copy of `3e61395d8`, on x86_64 Linux with glibc, with the
fork of Gleam at `9a38557a1`, `gleam-stdlib` at `f4bfe9b` and srepl at `2ce5c8c`,
which has swasm at `e1487bb`:

- `engine/src/webassembly/wamr.rs` compiles on swasm with the names changed, and
  the feature `srepl/wamr` with `srepl/swasm`. All the native tests passed, with
  each session of the REPL also on `sgleam wasm-repl`, and so did the ignored
  ones, of images.
- With `int: WasmInt::Big` in `webassembly_config`, six tests failed. Five expect
  the limit of 64 bits: `run_wasm_main_int_overflow`,
  `run_wasm_main_int_overflow_bit_array`, `test_wasm_check_assert_overflow`,
  `an_input_that_the_target_does_not_have_leaves_the_session` and
  `wasm_repl_places_an_error_of_an_earlier_input`. The sixth,
  `the_program_of_an_input_is_small`, refuses the 11,482 bytes of
  `list.map([1, 2], fn(x) { x + 1 })`, and stops there: `Point(1, 2)` has 12,758.
- With `big`, the ignored tests also passed, those of images included, and so did
  the 98 tests of `wasm/tests`, with the revision of srepl changed in `deno.json`.
- With `big` and `target=webassembly` in `wasm/sgleam.ts`, each session of
  `cli/tests/cli.rs` printed on the page, in Deno, what `sgleam repl` prints on
  QuickJS, but for eight tests: four use `:debug`, which that page does not have,
  three show type variables, which have other names, and one has an external
  function of JavaScript. `run` and `test` of the wrapper were still on JavaScript.
- On a main thread with a stack of 1 MiB, the one that Windows gives
  (`ulimit -s 1024`), each file of `cli/tests/inputs` printed on `big` what it
  prints with 8 MiB. swasm does not need `stacker`.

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

So none of these got much slower, and the start may cost some tens of ms. Large
numbers did, and a program has less memory. One run of each, with the CPU time or
the memory:

| Program | QuickJS | swasm, `big` |
|---|---:|---:|
| Squares up to a number of 832,000 bits | 0.18 s | 2.9 s |
| The same, and its text | 2.1 s | 6.1 s |
| Squares up to a number of 1,660,000 bits | "BigInt is too large" | 11.7 s |
| A list of 30,000,000 ints | 3.6 GB | 1.0 GB |
| A list of 20,000,000 tuples of two ints | 5.2 GB | "Out of memory" |

## What is missing

| Missing | Today |
|---|---|
| `eq`, `approx`, `same`, `true` and `false` of `sgleam/check` | Only on JavaScript, where the compiler treats the module as special |
| The coverage of `sgleam test` and of the page | `run_marked` of `engine/src/run.rs` reads the marks from QuickJS |
| `sgleam test` with many files | `tests_program` takes only the first |
| `sgleam server` on WebAssembly | `Command::Server` runs on JavaScript. In a copy that called `webassembly::run_main`, the three tests of `cli/tests/server.rs` passed |
| A constant with a function inside a list, a tuple or a record | A crash of the compiler when that function uses another constant (step 5) |
| `run`, `repl` and `test` | On QuickJS |
| The page | JavaScript without `target=webassembly` |

## Wave 1: swasm and `big`

1. Update srepl, gleam-core and the hash of `gleam-stdlib` in `engine/build.rs`,
   and the revision of srepl in `wasm/tests/deno.json`, in one commit, as srepl
   no longer has WAMR. `webassembly/wamr/` becomes `webassembly/swasm/`, and the
   feature `wamr` and the targets `check-wamr` and `test-wamr` get the name `swasm`,
   with no `WAMR_DIR`. The files of the page are the same in the two revisions of
   srepl, so simplecode does not have to change.
   A swasm at `0b353f2` or later runs a tail call to another program with no native
   stack. If srepl has it by then,
   `tail_calls_between_two_programs_overflow_the_stack` should fail and have to
   change. Not tried.
2. swasm is always in the native build. Remove `webassembly/wasmtime.rs`, the
   features `wasmtime`, `swasm` and `wasm-repl`, the two targets, and the `cranelift`
   and `wasmtime` entries of `[profile.dev.package]`. The feature `srepl/swasm` goes
   in the dependencies of `cfg(not(target_arch = "wasm32"))`, as the `build.rs` of
   swasm refuses wasm32. `cargo test` compares each session of the REPL on the two
   targets until wave 3. `stacker` stays for QuickJS.
3. Put `ATTRIBUTIONS.md` and `LICENSE` of swasm in every archive of `release.yaml`,
   as its licence asks, from the source that `cargo metadata` names, so they are of
   the version in `Cargo.lock`. The workflow runs a program of the archive on each
   target, with `sgleam wasm`, as `--version` does not start swasm. The README says
   that a build needs a C compiler, clang-cl on Windows. The workflows need nothing
   for that: the image `windows-2022` has it, and srepl passes there.
4. `int: WasmInt::Big`, on the terminal and on the page. Of the three snapshots of
   the overflow, `main_int_overflow` becomes that of JavaScript, and
   `main_int_overflow_bit_array` shows 18446744073709551615, which is right, where
   JavaScript shows one more. The two tests of the REPL need another input that
   fails. The limit of `the_program_of_an_input_is_small` goes up to what is
   measured, with the reason in the commit. `repl_bigint` runs on the two targets.
   The comment of `step` in `random.gleam` changes.

   **Before it, in the fork, the Stop with large numbers** (decision 6). With
   `check_interrupt`, an operation on a large `Int` counts as many calls, by its
   size, so the program asks sooner. Measure `fib`, the sort and the loop of squares
   of "Risks" before and after: small numbers must not get slower, and the loop has
   to stop within the 1 s of simplecode with 208,000 bits. There is no prototype.

   Done in `b2942228e` and `c26d1a770` of the fork. An operation counts the digits
   of its operands, of its result and of each of its passes, and not once, so one
   operation near the limit stops in the middle too. With 208,000 bits the loop of
   squares went from 27.6 s to less than 1 ms. With 4,000,000, the longest time
   between two questions was 7 ms, in 15 loops of operations.

The wave ends with `ci.yaml` and `release.yaml` green on the five targets, both
started by hand, as the branch is `wasm-gleam` and `ci.yaml` runs alone only on
`main`. Only `release.yaml` links the static libraries of musl. The user has to ask
for the push. swasm and srepl pass their own tests on the same five targets, and
until this run nothing says that sgleam does.

Done: `ci.yaml` at `18b2d9bfa` and `release.yaml` at `4aeb89943`.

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
   used as a value becomes an anonymous function that makes that call, with the
   place where the name is written. The compiler checks that `run` has each public
   function `f` of `module`, with the type of `f` with these changes. The names of
   sgleam stay out of the compiler, as 003 asks. It is a rewrite as the one that
   `asserts.rs` does to `assert`, in the same copy of the module, and before it. The
   module of `run` is one more of `hook_imports`. The type of `run.f` in a call is
   made from the type that `f` has in that call, so a generic check needs nothing more.

   A prototype of about 300 lines, on the 30th, gave the output of `sgleam test
   --no-coverage`, warnings too, for 11 of the 12 inputs of step 6, and for a file
   with pipes, `use`, aliases, generic functions and checks inside checks. It showed
   what the rewrite has to do:
   - **A constant has no anonymous function** (`Constant` of the AST). There the name
     becomes the one of a new private function of the module, which makes the call. A
     use of a constant has a copy of its value inside (`literal` of
     `ModuleConstant`), also in another module, and the rewrite changes it too. The
     name of the function goes empty, as on JavaScript, so a failure shows only the
     file.
   - **A pipe and a capture.** `1 |> check.eq(2)` and `check.eq(_, 2)` give the
     check a variable `_pipe` or `_capture`, and `captures.rs` skips any name with
     `_`, so the compiler crashes. The call goes in a block that first gives the
     value to another name.
   - **The place of each new function.** The name of an anonymous function is its
     start and its end, and an argument can be a function too. One that starts a byte
     before the argument has a place of its own.
   - **`assert check.eq(a, b)`.** The `assert` after the rewrite would show the file
     and the line as its values, and the prototype made a program that does not load.
     With the call in a block, the `assert` shows no value, and the check already
     printed them.

   **A bug to fix before**, in a commit of its own. The program
   `const three = [1]  const table = [g]`, where `g` uses `three`, crashes the
   compiler with "a constant created after the function of the constants"
   (`webassembly.rs`), with no check in it. It runs on JavaScript. A constant such as
   `[check.eq]` hits it, and so does a program of a user after step 10.
   Done in `1e8811092`, the bug, and `5824b8403`, the option, of the fork. The type of
   an anonymous function is in its name too, so two of them in one place already had
   different names. The rewrite still gives each one a place of its own.
6. **`sgleam/internal/check`**, in Gleam. Each function runs its arguments and its
   comparison in `failure.isolate`, counts in the counters of `internal/tests`,
   and prints as `show_check_failure` of `sgleam_ffi.mjs` does. An image of a
   failure of `same` draws under its label. The counters and `location` of
   `internal/tests.gleam` are shared, and not written again.
   - The functions of `sgleam/check` get a body in Gleam, or the analyser refuses
     them for this target. The body calls the one of `internal/check`. With one that
     only compares, such as `a == b`, the compiler takes the check for a pure
     function, and warns of an "Unused value" in each example.
   - A stack overflow shows as on JavaScript, "Error at line N" and "Maximum call
     stack size exceeded", with the line that the compiler gives.
   - Outside a test, as in the REPL, a check prints with no indentation. The REPL
     needs the option `check` too, and a failure there goes through
     `host.repl_place`, to say `<repl>:1`. JavaScript says `repl4_1.gleam
     (repl_main_18ad3f87:12)`, which names what the REPL wrote.
   - Only `same`, whose type is `Image`, draws the images of a failure. `eq` takes
     any type, and shows the text of an image (decision 7).
   - The result has to be the snapshots `run_tests` of the 12 inputs that use
     `sgleam/check`, but for `check_error_in_examples`, which has a false `assert`:
     1 failure and 2 errors, in place of 3 errors.
   - The tests that take `sgleam/check` for the function that WebAssembly does not
     have need another one: `wasm_names_the_missing_function_of_a_constant` and
     the ones near it in `cli.rs`, and one in `engine/tests/webassembly_repl.rs`.
     The hint "Use `assert`" goes away (`has_assert` in `error.rs`).
   - Done in `601875fb9`. The host has one more function, `sgleam.prints_images`, as a
     failure of `same` prints the label before the image.
7. **The tests of many files**: `tests_launcher` takes the modules that
   `program::user_modules` gives, with an alias for each, and lists the examples of
   each, in that order. `user_modules` already keeps out a file that is only
   imported, takes a file given twice once, and refuses one that is not a module.
   Done in `82a1f0172`.
8. **Coverage.** `hit` of `internal/coverage.gleam` gets a function of the host,
   `sgleam.coverage_hit`, that keeps the marks in the state of the program, so
   they stay after a panic or a trap. `hit_true` and `hit_false` become Gleam
   that calls it. `run_modules_coverage` gives the marks to the regions as today.
   `rewrite` asks if a function runs on WebAssembly. The rewrite and the report do
   not change. On the page, `repl_coverage` answers with them.
   - The run has to give the marks back with the exit code. Today `run_alone` drops
     the state, and `run_with` returns only the code. A run that Ctrl-C stops still
     has no coverage.
   - The marks compile only the files of the user, over the interfaces that
     `WebAssemblyBuild` has, as `launcher_program` does. `Project::compile_quietly`
     would compile the library again, about 60 ms on the page. The REPL of the page
     opens on the build without the marks.
   - A mark stays a `Float`, so it does not depend on `Int`.

   A prototype of the marks alone, without the report, on the 30th: each of the 20
   inputs `check_*` printed the same with and without them, and the marks before a
   stack overflow and a `panic` stayed. `fib(27)` took 0.19 s of CPU with them and
   0.12 s without, and 0.20 s and 0.13 s on QuickJS.

   Done in `c6f44920a`. Two of the inputs `check_*` show less code than on
   QuickJS, `check_assert` and `check_assert_in_function`, as an `assert` that
   fails does not stop the example.
9. **`sgleam server`**: run `cli/tests/server.rs` also on WebAssembly. It passed in a
   copy, with an `Int` of any size, by calling `webassembly::run_main` with
   `DisplayMode::Session`, so no change is expected. Done in `3dc000e9e`, with a
   hidden command `wasm-server`, which goes away in step 10 with the others.

The wave ends when each test of `sgleam test`, `run`, `server` and the REPL passes
on WebAssembly, or is in "What changes for the user".

On 2026-12-31, with `run`, `test`, `server` and `repl` on WebAssembly for one run, 728
of the 748 tests of `cli.rs` and `integration.rs` passed, two were ignored, and 18
failed, each for a reason of that section or of step 4: the names of the type
variables, `:debug`, an external function of JavaScript, the infinities, the stack
overflows, a number of 64 bits, the name of the target in an error, and how an
`assert` counts.

The review of the wave found three bugs, all with constants. A check in a constant
took the name of its function from its place in the source, which a record update
copies and the marks of the coverage move (`b2d0c4612` of the fork). The start read a
constant that a generic one uses before it had a value (`07a461e46`). The programs of
the REPL now share the code of the checks, so an input with one no longer takes about
45 ms more than another.

## Wave 3: the switch

10. `run`, `test`, `repl`, `server` and `check` run or compile for WebAssembly.
    `check` too, as it warns of what only JavaScript does, such as an `Int` that
    loses digits. `wasm`, `wasm-test`, `wasm-repl` and `-n` go away.
    - The rows `run_wasm`, `test_wasm` and `run_images_wasm` of `cli/build.rs` go
      away, and `run_file`, `run_tests` and `run_images` keep their names, so the
      diff of a snapshot is what changes for the user. Read each one.
    - The `run` and `test` that `wasm-backend` exports, and the REPL of
      `wasm/sgleam.ts`, go to WebAssembly in the same commit. If not,
      `make test-wasm-cli` compares two targets until step 11.
    - The errors that say to run in `sgleam repl`, `sgleam run` or `sgleam test`, for
      JavaScript, lose that hint (`TargetNotSupported` and `InputNotSupported`).
    - The tests of `cli.rs` that name `wasm`, those of `run_sgleam_cmd_on_quickjs`,
      and those of Ctrl-C take the new commands. The same Ctrl-C then ends a
      `sgleam run` that writes to a full stdout, an item of `PENDING.md`.
    - `cli/build.rs` keeps the files `stackoverflow` for Linux only, for the stack of
      QuickJS. Try them on the five targets.
    Done, on Linux. The new snapshots of `run` and `test` are the ones that `wasm`
    and `wasm-test` had. A Ctrl-C now ends a `sgleam run` that writes to a full
    stdout. The files `stackoverflow` run on every target, which only the CI can
    show. The code that the page reaches has to read no file: with it the libc looks
    for the directories of the host in each `close`
    (`WebAssemblyBuild::empty`).
11. The page: WebAssembly without the key `target`. `target=javascript` is an
    error that says so. The page ignores `bigint`, as `ENGINE.md` of simplecode asks
    of a key that an engine does not know, and simplecode never sent it. The user
    decided to do steps 11 to 14 without waiting for simplecode. It needs a page at
    `0b227d1` or later before this engine goes there. The commit of
    simplecode that takes this engine is there, and not in this plan. Before it, the
    page says so in a browser that can not run the programs, which is a change in
    simplecode, and the REPL runs in Safari, which needs a Mac or an iPhone of the
    user.
12. Remove `quickjs.rs`, `scene/javascript.rs`, `run.rs` but for the coverage, the
    JavaScript half of `engine.rs`, `repl.rs` and `gleam.rs`, `sgleam_ffi.mjs`, each
    `@external(javascript, ...)`, and `rquickjs`, `sourcemap` and `stacker` from the
    manifests. `PageEngine` goes with them. `wasm/sgleam.ts` and the feature
    `wasm-backend` stay, as they compare the terminal, on swasm, and the page, on V8.
    The same commit has to change:
    - the tests that make a `QuickJsEngine`: those of `shell.rs` and
      `repl_reader.rs`, and `engine/tests/completion.rs` and `coverage.rs`;
      `engine/tests/run.rs`; `engine/tests/repl_files.rs`, whose engine says that it
      is JavaScript; and the benches `engine/benches/image.rs` and
      `wasm/bench/image.ts`;
    - the version, which names QuickJS (`version_short`), and `STACK_SIZE`;
    - what only QuickJS called: `unix_time_ms`, `elapsed_ms` and `print_line` of
      `host.rs`, `SmainResult`, the errors `QuickJs` and
      `LauncherScript`, and `variants` of `image.gleam` with `system.no_image`;
    - `set_bigint_enabled` in `cli` and `wasm`, `deno fmt` of `sgleam_ffi.mjs` in the
      `Makefile`, and the exceptions of `AGENTS.md` for `quickjs.rs`, `scene.rs` and
      `sgleam_ffi.mjs`.
    Done.
13. In the fork, remove the special case of `sgleam/check` from the JavaScript
    backend (`8853c9936`, `1896da6ea`). With sgleam off JavaScript, nothing found in
    the fork, in gleam-stdlib or here uses `set_bigint_enabled` and the hooks of
    `echo` and `string.inspect` in `globalThis` (`gleam_echo_location`,
    `gleam_inspect`, `gleam_inspect_charlist`), so they can go too, in
    commits of their own, or stay as an item of `PENDING.md` of the fork. The
    fixes of constants in that backend stay, so it is not all the code of the
    upstream. It comes after the page and a release of sgleam are out, as an older
    sgleam that takes the branch, and not its `Cargo.lock`, would not build.
    Done in local commits, before a release, as the user decided to do it all
    locally. The hooks and the option of `BigInt` went too, in commits of their own.
14. The README, `docs/en/`, `docs/pt-br/` and `CHANGELOG.md`: QuickJS, `-n` and the
    `:debug` of JavaScript, and `check.same` for images. A commit that makes a line of `AGENTS.md` untrue changes
    it, also in waves 1 and 2. Close the plans 003 and 009, and the items of
    `PENDING.md` that this ends. The ones that name WAMR and are still true, such as
    the address space of a long session and the line of a call, name swasm.
    Done.

Each step of wave 3 is a commit that can be reverted, the later ones first.

## What changes for the user

- `-n` goes away, as there is no `Number`. `sgleam -n` is an unknown option.
- On the page an `Int` becomes exact. simplecode sends no `bigint`, so today the page
  uses `Number`: `fact(25)` shows `1.5511210043330986e25`, and `1.0` shows `1`.
- `:debug` shows the Gleam code of an input, and no JavaScript. The page loses
  `:debug`, as 009 decided.
- The type variables of `:type` and of an error have other names, `a` for `b`.
- An `assert` that is false in an example counts as a failure and the next one
  runs. On JavaScript it is an error that ends the example. One that is true counts
  as a success, and on JavaScript it is not counted: `check_image_assert` goes from 0
  tests to 14.
- A false `assert` inside an argument of a check of the example is a failure of its
  own, and the check goes on. On JavaScript it is an error of the check.
- A failure of `check.eq` shows an image as text, and only `check.same` draws it.
- `assert check.eq(1, 2)` shows no value under the `assert`, only under the check.
- A 64-bit unsigned segment of a bit array gives all its bits, where JavaScript cut
  it to 52 with a warning (`main_int_overflow_bit_array`).
- `smain` receives `\u{FFFD}` in the place of each byte of stdin that is not UTF-8,
  where JavaScript stopped with a message. Decided by the user.
- A failed write to stdout does not stop the program. The run ends with an error and
  the code 1, as on JavaScript. A stdout that the reader closed has no message.
- `NaN` and the infinities show as `NaN.0` and `Infinity.0`, and not as
  `//js(NaN)`. Accepted in 009.
- An `Int` of more than 4,194,240 bits fails. QuickJS fails sooner, between 832,000
  and 1,660,000 bits. An operation on numbers of hundreds of thousands of bits is
  slower in the terminal ("What was tried").
- A program that keeps more than 1 GiB alive ends with "Out of memory".
- A stack overflow lists fewer lines in some programs, as
  `main_stackoverflow_fold` has.
- The page needs a browser with WasmGC and exceptions. An older one, which runs
  JavaScript today, stops working. srepl never ran in Safari. The tests of a real
  page ran in Chromium and Firefox, in the plan 013, with an `Int` of 64 bits.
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
- **No `sgleam/check`, only `assert`**, as C4 of 003 wrote. The least work, but the
  guide teaches the checks, and the examples of the students use them. `approx` and
  `same` would become functions to `assert`, and the values of a failure would show as
  arguments.
- **To keep wasmtime** as an option. It is faster in a long program, but compiles
  before it starts, and two engines are two sets of tests. swasm is what the REPL
  needs anyway.
- **`int = "i64"`**, as 009 decided. Faster in the sort, but it breaks programs that
  run today in the terminal, such as a factorial.
- **To keep QuickJS in the native binary**, as 009 says. It keeps two versions of
  each function of `lib/sgleam/`, which this plan exists to end.

## Risks

- **A Stop on the page, with large numbers**, can wait for long. The program asks for
  it once in 1,000 calls (`CALLS_PER_CHECK` of the fork), and the runtime never asks.
  In Deno, a loop that squares a number took this long to stop: 0.2 s with 1,600
  bits, 5.4 s with 104,000 and 24 s with 208,000. simplecode ends the worker after
  1 s with no answer (`STOP_GRACE_MS`), so the student loses the inputs of the
  session, and not the page. In the terminal a Ctrl-C stops such code at once, as
  swasm looks for it in each loop.
- **The rewrite of the checks is code of the compiler that each merge of the upstream
  can break**, as it makes nodes of the typed AST by hand. The one of JavaScript goes
  away in step 13. The tests of step 5 have a pipe, a capture, `use`, a constant, a
  list of checks, and an `assert` of a check.
- **A check is slower.** 200,000 of `check.eq(3, 3)` took 0.86 s of CPU, and 0.30 s on
  QuickJS. An input of the REPL with a check took about 30 ms more
  than `1`, and no longer does.
- **swasm is new.** It and srepl pass their tests on the five targets, but sgleam ran
  on it only on Linux with glibc. The wave 1 finds what it does on the others.
- **swasm has a heap of at most 1 GiB**, and QuickJS had no such limit.
- **Nothing outside the project checks the output after step 12.** Until then QuickJS
  does. After it, swasm and V8 check each other, on the same code of the compiler,
  and the fuzzer of the fork compares the backend with Erlang and JavaScript.

## Decisions for the user

1. The option `check` in the compiler (step 5). Decided on 2026-12-30: yes.
2. To remove `-n`. Decided on 2026-12-30: yes.
3. To remove wasmtime too. Decided on 2026-12-30: yes.
4. To stop serving browsers without WasmGC and exceptions. Decided on 2026-12-30:
   yes, with a message on the page for a browser that does not serve, and a test in
   Safari before the switch (step 11).
5. An `Int` of any size, against the 64 bits that 009 decided. Decided on 2026-12-30:
   yes, in the terminal and on the page.
6. The Stop of the page with large numbers ("Risks"): to accept it, or to change the
   fork before step 4, so that an operation on a large `Int` counts as many calls, by
   its size. One operation near the limit would still not stop in the middle. Decided
   on 2026-12-30: to change the fork.
7. An image in a failure of `check.eq`, which JavaScript draws. (a) `eq` shows the text
   of the image, and only `same`, whose type is `Image`, draws: no more code, and the
   guide says to use `same` for images. (b) `eq` draws too: the values of a false
   `assert` give the type at run time (`reflect.view`), but `image.gleam` then needs a
   second encoder that reads each constructor from a `Dynamic`. Decided on 2026-12-30:
   (a).

## What landed

- `sgleam run`, `test`, `repl` and `server` run on WebAssembly, on swasm, and the
  page on the engine of the browser. QuickJS, the JavaScript of `lib/sgleam/`,
  wasmtime, WAMR, `-n` and the hidden commands are gone. The feature `wasm-backend`
  stays, as it compares the terminal with the page.
- The fork has the option `check`, an operation on a large `Int` that counts as many
  calls, and nothing of sgleam in its JavaScript backend.
- The review of wave 3 found that the REPL said nothing of a write to stdout that
  failed. It now ends there, with the message and the code 1. The review also made
  the reading of a UTF-8 stdin faster: with 3 MB, `smain(List(String))` went from 1.25
  to 0.69 s of CPU, in a debug build on a busy machine.
- The CI passed on the five targets at `8f6fa782b`, before steps 11 to 14. They ran
  only on Linux.

Left out, and in `PENDING.md`: simplecode and Safari before this engine goes to the
page, a program that prints for ever to a stdout that failed, and the reads of files
inside the build.
