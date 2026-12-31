# Pending

What is open, one line each, with where its detail lives.

## Next

- **Step-by-step evaluation**: show, one reduction at a time, how an
  expression reaches its value. No plan yet.
- **images, `load_image` of a known file**: each call of `bitmap_data_uri`
  decodes the data URI again, on both targets, so a world that calls it in
  `to_image` pays for it at each frame. A cache by the URI in the host avoids
  it. Not measured.
- **wasm, simplecode before the new engine**: the engine of the page imports
  `env.wasm_trace`, also on JavaScript, so the page of simplecode has to be
  published at `0b227d1` or later before this `sgleam.wasm` goes there. It was
  tested in Chromium and Firefox on a page of its own, and not in simplecode.
- **wasm, images in a check failure**: on JavaScript a failure of
  `sgleam/check` draws an image under its label. `sgleam/check` has no
  WebAssembly version, which needs the compiler (C4 and R14 of
  `plans/003-wasm-sgleam.md`).
- **wasm, a faster encoder of images**: the encoding of a large image takes
  longer than its rendering. Calls to the host with `Float` parameters, or a
  store of a float in the compiler ("Measurements before the work" of
  `plans/done/010-images-on-wasm.md`).
- **wasm, step 9 and the default of the page**: the page runs WebAssembly only
  with `target=webassembly`. To make it the default, it needs `sgleam/check`, the
  coverage and `:debug`, and then `rquickjs` leaves the browser ("Steps" of
  `plans/009-wasm-browser-repl.md`).
- **wasm-repl, two changes in swasm for a long session**: an input takes a
  stack of 1 MiB that nothing uses, as a call between instances makes one, and on
  Windows it is memory that no other program can have. A program
  that publishes nothing stays loaded, as swasm ends no linked instance before
  the first one ("The address space" and "Options" of
  `plans/done/012-shared-functions-in-a-session.md`).
- **Flaky tests of a world with `on_tick`**: a machine that is late makes a world
  run two ticks with no view between them (`turn` of `lib/sgleam/mworld.gleam`),
  so the output loses an `Image` that the snapshot has. In the CI of `4aeb89943`,
  `run_wasm_world_on_tick` failed on `macos-15-intel`, and in other attempts
  `run_file_mworld_on_tick`, which runs on QuickJS, and
  `run_wasm_world_create_from` failed on `macos-15`. They did not fail here, with
  60 runs at once, 40 on one CPU, or with pauses. The fix is a clock that the test
  moves, as the one of `wasm/tests`.
- **wasm-repl, a line that a stack overflow leaves out**: a call of any import
  counts as a call of another program (`reaches` in
  `engine/src/webassembly/swasm/call_sites.rs`), so a function with an `echo` in
  one line and a closure of another input in the next shows no line. The name of
  the import would tell the two apart. The page has the offset of each call, and
  does not have this.
- **wasm, the data of `builtins-wasm`**: a program with the text of a `Float` or
  `string.length` still has the 67 kB, and so has the first program of a session,
  but no other input. To take out a part, `link.rs` needs the
  symbols of the object files, as the code has the address of a table and not
  its size.
- **wasm, small changes in the compiler and in srepl for the REPL**: the
  compiler copies each module to look for an `assert` in it, also one that has
  none (`asserts::clone_module`). srepl reads the name of a module and counts
  its imports, and `engine/src/webassembly/session.rs` does it again.
- **wasm, the time to open a session on the page**: `repl_new` compiles the
  library again, about 60 ms of the 105 ms of a blank one, and generates the
  first program again, up to 40 ms. Both are the same in every session, so the
  engine could keep them. The examples take about 47 ms more, as they are a
  program of their own and not a later one of the session.
- **wasm-repl, the memory of a long session**: `State::run` of
  `engine/src/webassembly/repl.rs` keeps the module of every expression, about
  27 kB for `1 + 2`. One that computes no value could go after its run.
- **repl, what differs between the targets**: `engine/src/repl.rs` asks for the
  target in seven functions. One type could have the code that the REPL writes
  for each target.
- **wasm-repl, a hint that can be wrong**: an input with a function that has no
  WebAssembly version is told to run in `sgleam repl`, also when the function
  has no JavaScript version (`InputNotSupported` in `engine/src/error.rs`).
- **wasm, coverage**: the page shows the coverage of the examples, which only
  QuickJS measures (`run_modules_coverage` in `engine/src/run.rs`). No plan
  says how to measure it on wasm, and step 9 takes QuickJS out of the browser.
- **wasm, documents**: bring the top of `plans/done/002-wasm-review.md` up to
  date, and the decision about the native build in
  `plans/009-wasm-browser-repl.md`.

## Bugs

- **Stack overflow in the browser**: a recursion that is not a tail call and
  goes past about 1,500 to 2,000 levels exhausts the V8 stack, which throws
  `RangeError` from inside the wasm. QuickJS compiled for WASI does not check
  the stack (`quickjs.c:2761`), so the engine's `JS_SetMaxStackSize` does not
  hold there. simplecode recreates the instance and the student loses the
  REPL entries. Step 9 of the wasm work takes QuickJS out of the browser.
- **Ctrl-C while writing to a full stdout** does not stop `sgleam run`: the
  write waits for a reader, and the handler only raises a flag. A `smain`
  that returns a string of 200,000 characters, with nobody reading stdout,
  shows it. `sgleam wasm` ends the process 200 ms after the Ctrl-C
  (`engine/src/webassembly/ticker.rs`). One fix moves that thread out of
  `webassembly/` for `sgleam run` too, but the exit skips `close_frames`,
  which gives the terminal back after a world. Another writes stdout from a
  thread, and the program waits in slices, as `read_lines` in
  `engine/src/quickjs.rs` does for stdin.
- **`sgleam server` on Windows** fails with `StageError::NoSession`:
  sinteract opens the session only on fd 3 and fd 4, which exist on Unix and
  WASI but not on Windows.

## Waiting for a decision

- **Live programming**, as in <https://nullprogram.com/blog/2014/12/23/>.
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
- **swasm, the line of each call in a stack overflow**: the fast interpreter
  has no map from its code to the offsets of the module, so a function with
  calls on two lines shows no line. The map is a change in swasm ("Options
  weighed" of `plans/done/008-wamr.md`).

## Upstream bugs

- Reproducers that wait for a fix in Gleam or in `gleam_stdlib`, each with
  the workaround sgleam uses (`bugs/README.md`).

## Outside `main`

- The `wasm-gleam` branch has work that `main` does not have.

## Checks

- **wasm, the embedded engine**: the exit code in the `run_wasm` and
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
