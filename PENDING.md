# Pending

What is open, one line each, with where its detail lives.

## Next

- **Step-by-step evaluation**: show, one reduction at a time, how an
  expression reaches its value. No plan yet.
- **images, `load_image` of a known file**: each call of `bitmap_data_uri`
  decodes the data URI again, so a world that calls it in `to_image` pays for
  it at each frame. A cache by the URI in the host avoids it. Not measured.
- **wasm, simplecode before the new engine**: the engine of the page imports
  `env.wasm_trace`, so the page of simplecode has to be published at `0b227d1`
  or later before this `sgleam.wasm` goes there. It was tested in Chromium and
  Firefox on a page of its own, and not in simplecode. The user tests the REPL in
  Safari before that, where it never ran.
- **wasm, a faster encoder of images**: the encoding of a large image takes
  longer than its rendering. Calls to the host with `Float` parameters, or a
  store of a float in the compiler ("Measurements before the work" of
  `plans/done/010-images-on-wasm.md`).
- **repl, two changes in swasm for a long session**: an input takes a
  stack of 1 MiB that nothing uses, as a call between instances makes one, and on
  Windows it is memory that no other program can have. A program
  that publishes nothing stays loaded, as swasm ends no linked instance before
  the first one ("The address space" and "Options" of
  `plans/done/012-shared-functions-in-a-session.md`).
- **repl, a line that a stack overflow leaves out**: a call of any import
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
- **repl, a pattern that reads a name and binds it again**: after `let n = 8`,
  `let assert <<a:size(n), n:size(a)>> = <<4, 2:4>>` fails with a type error that
  shows a name of the REPL, as the function of the new `n` hides the one that the
  pattern reads (`vals_module` of `engine/src/repl.rs`).
- **repl, a `Dynamic` made in a `let` with an open type**: it keeps the open type,
  so after `let o = Error(Nil)`, `random.shuffle_returns([o], [o])` is not equal to
  the same call at `List(Result(Int, Nil))`. Found by a reviewer of
  `plans/done/015-let-in-the-repl.md`.
- **repl, a `let` whose print does not end**: a Ctrl-C while the value prints
  leaves the name unbound, or with its earlier value, as `run_assignment` of
  `engine/src/repl.rs` computes and prints in one program and the session keeps
  the value only if that program ends. A second program for the print would
  solve it, and each `let` would pay for it.
- **repl, the memory of a long session**: `State::run` of
  `engine/src/webassembly/repl.rs` keeps the module of every expression, about
  27 kB for `1 + 2`. One that computes no value could go after its run.
- **engine, the build reads files**: `WebAssemblyBuild::new` reads again each file
  that `find_imports` read, and only a comment keeps it out of the page, which
  calls `empty`. `find_imports` could return the sources, and the build take
  them, so that it reads no file.
- **stdlib, `list.fold_right` overflows the stack**: it does with 400,000 items
  in the terminal, as each item takes a call. A `fold` over the reversed list
  takes no stack. The page was not measured.
- **wasm, text added at the start**: `"a" <> text` copies `text`, so a loop that
  does it is quadratic in the terminal, 2 s for 100,000 steps. Only the end of a
  string has room to grow.
- **wasm, `==` and the hash of a deep value**: only the last field of the type of
  the value is a tail call. As the key of a dict, a tree that grows to the left
  overflows the stack with 400,000 levels, and a type nested through a list with
  200,000. `==` of both does with 1,000,000.
- **wasm, documents**: bring the top of `plans/done/002-wasm-review.md` up to
  date.

## Bugs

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
  the program can handle. A stdin that fails to read cuts the input of
  `smain`, with no message. One option is a new signature of `smain` that
  receives a `Result` for an error of reading
  (`lib/sgleam/internal/wasi.gleam`).
- **swasm, the line of each call in a stack overflow**: the fast interpreter
  has no map from its code to the offsets of the module, so a function with
  calls on two lines shows no line. The map is a change in swasm ("Options
  weighed" of `plans/done/008-wamr.md`).

## Upstream bugs

- Reproducers that wait for a fix in Gleam or in `gleam_stdlib`, each with
  the workaround sgleam uses (`bugs/README.md`).

## Checks

- **wasm, the embedded engine**: the exit code in the `run_file` and
  `run_tests` snapshots, and a trap and an interrupt in the binary of
  `make release-min` ("What landed" of `plans/done/004-wasmtime.md`).
- Crate-wide `#![allow]` in `engine/src/lib.rs`, `engine/build.rs`,
  `cli/src/main.rs` and `wasm/src/lib.rs`: move each to the items that need
  it, with a reason.
- `make check` does not run `deno lint` or `deno check`.
- The default features of the dependencies of `engine/Cargo.toml`, such as
  those of `thiserror`, `flate2`, `imbl` and `tar`: turn off the ones sgleam
  does not use.
- `run_interrupt_stops_the_message_of_a_failure` in `cli/tests/cli.rs`
  sleeps 1 s and passes too when the Ctrl-C comes before the program blocks
  on the message of the failure, so it may not test what its name says.
- `interrupt_run` in `cli/tests/cli.rs` reads the first line with no
  deadline, so a program that never prints it hangs the test.
