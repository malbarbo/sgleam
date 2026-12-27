# Pending

What is open, one line each, with where its detail lives.

## Next

- **Step-by-step evaluation**: show, one reduction at a time, how an
  expression reaches its value. No plan yet.
- **wasm, step 5**: `sgleam-builtins`, the externals of `lib/sgleam/`, and
  `plans/001-image.md` rewritten, with the decision to write `image_to_svg`
  in Gleam or in the host (`plans/009-wasm-browser-repl.md`,
  `plans/003-wasm-sgleam.md`).
- **wasm, steps 2 and 6 to 9**: a program that imports the runtime, the REPL
  with one instance per entry, `wasm/` on top of `env`, and `rquickjs` out of
  the browser ("Steps" of `plans/009-wasm-browser-repl.md`).
- **wasm, coverage**: the page shows the coverage of the examples, which only
  QuickJS measures (`run_modules_coverage` in `engine/src/run.rs`). No plan
  says how to measure it on wasm, and step 9 takes QuickJS out of the browser.
- **wasm, documents**: bring the top of `plans/done/002-wasm-review.md` up to
  date, and the decision about the native build in
  `plans/009-wasm-browser-repl.md`.
- **`sgleam wasm` compiles the whole module with cranelift on each run**:
  an empty program takes about 0.3 s, of which cranelift has about 44% of the
  samples of `perf record`, and `list.sort` of 200000 ints runs in about 50 ms
  of the 0.4 s of the command. A cache of the compiled code, or of the
  standard library, would shorten each run; measure first. The profile also
  shows cranelift compiling for Pulley, about 2.5% of the samples (check why).

## Bugs

- **A list of numbers shows as a charlist on JavaScript**: `[70, 85, 90]`
  prints `charlist.from_string("FUZ")` in the REPL, `smain` and
  `string.inspect`. `sgleam wasm` prints the list.
- **Labels with a `$` on JavaScript**: the labels `constructor`, `then` and
  `prototype` print as `constructor$`, `then$` and `prototype$`. `sgleam wasm`
  prints them right.
- **A file named `prelude.gleam`** fails in `sgleam run` with "Could not find
  export 'isEqual'". `sgleam wasm` runs it.
- **A constant named as an example**: `pub const c_examples = 1` makes
  `sgleam test` report "TypeError: not a function".
- **A `Dynamic` string has no quotes in `sgleam run`**: an `smain` that returns
  `dynamic.string("a")` prints `a`. The REPL and `sgleam wasm` print `"a"`.
- **Stack overflow in the browser**: a recursion that is not a tail call and
  goes past about 1,500 to 2,000 levels exhausts the V8 stack, which throws
  `RangeError` from inside the wasm. QuickJS compiled for WASI does not check
  the stack (`quickjs.c:2761`), so the engine's `JS_SetMaxStackSize` does not
  hold there. simplecode recreates the instance and the student loses the
  REPL entries. Step 9 of the wasm work takes QuickJS out of the browser.
- **Ctrl-C while reading stdin** does not stop `sgleam run`. The handler only
  raises a flag, and QuickJS sees it only when it runs code again, which waits
  for a line or the EOF. `sgleam wasm` solves it with a thread that ends the
  process 200 ms after the Ctrl-C (`engine/src/webassembly/ticker.rs`).
- **`sgleam server` on Windows** fails with `StageError::NoSession`:
  sinteract opens the session only on fd 3 and fd 4, which exist on Unix and
  WASI but not on Windows.
- **WAMR, the funcref of `wasm_try`**: `wasm_try` calls any funcref as
  `(ref) -> ()` without checking its type, and `check_program` in
  `engine/src/webassembly/wamr.rs` can not see the type of the funcref that
  the program passes at run time.

## Waiting for a decision

- **Live programming**, as in <https://nullprogram.com/blog/2014/12/23/>.
- **Migration to `sinteract::image`**: only the plan exists, and it depends
  on its own open questions (`plans/001-image.md`).
- **Coverage, what was left out**: a `:coverage` command in the terminal REPL,
  the export to LCOV, and the marks in the replay of a simplecode recording
  ("What landed" of `plans/done/007-coverage.md`).
- **Errors that a program can not handle**: a program of sgleam should never
  fail, except when memory runs out, and every error should be a value that
  the program can handle. A stdin that is not UTF-8 or that fails to read
  cuts the input of `smain`, with a message on stderr in `sgleam run` and
  none in `sgleam wasm`, and a failed write to stdout exits with 1 in
  `sgleam run` and with 0 in `sgleam wasm`. One option is `\u{FFFD}` in the
  place of invalid bytes, and a new signature of `smain` that receives a
  `Result` for an error of reading (`lib/sgleam/internal/wasi.gleam`,
  `getline` in `engine/src/quickjs.rs`).
- **WAMR, the line of each call in a stack overflow**: the fast interpreter
  has no map from its code to the offsets of the module, so a function with
  calls on two lines shows no line. The map is a change in WAMR ("Options
  weighed" of `plans/done/008-wamr.md`).
- **WAMR, what was left out**: a published source to build from, CI, targets
  other than x86_64 Linux with glibc, and whether WAMR becomes the default
  ("What landed" of `plans/done/008-wamr.md`).

## Upstream bugs

- Reproducers that wait for a fix in Gleam or in `gleam_stdlib`, each with
  the workaround sgleam uses (`bugs/README.md`).

## Outside `main`

- The `wasm-gleam` branch has work that `main` does not have.

## Checks

- **wasm, the embedded wasmtime**: the exit code in the `run_wasm` and
  `test_wasm` snapshots, and a trap and an interrupt in the binary of
  `make release-min` ("What landed" of `plans/done/004-wasmtime.md`).
- Crate-wide `#![allow]` in `engine/src/lib.rs`, `engine/build.rs`,
  `cli/src/main.rs` and `wasm/src/lib.rs`: move each to the items that need
  it, with a reason.
- `make check` does not run `deno lint` or `deno check`.
- The default features of the dependencies of `engine/Cargo.toml`, such as
  those of `thiserror`, `flate2`, `imbl` and `tar`: turn off the ones sgleam
  does not use.
- `wasm_interrupt_stops_the_message_of_a_failure` in `cli/tests/cli.rs`
  sleeps 1 s and passes too when the Ctrl-C comes before the program blocks
  on the message of the failure, so it may not test what its name says.
- `interrupt_wasm` in `cli/tests/cli.rs` reads the first line with no
  deadline, so a program that never prints it hangs the test.
