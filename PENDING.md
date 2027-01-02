# Pending

What is open, one line each, with where its detail lives.

## Next

- **Step-by-step evaluation**: show, one reduction at a time, how an
  expression reaches its value. No plan yet.
- **A system of effects**: with it a program can handle a failure, such as a
  stdin that cannot be read, which today ends the program with an error. The
  user wants it in the future. No plan yet.
- **Live programming**, as in <https://nullprogram.com/blog/2014/12/23/>: change
  the code of a program that runs and keep its state. After the two above. No
  plan yet.
- **Coverage, `:coverage` in the terminal REPL**: show what the inputs of the
  session ran. No plan yet ("What landed" of `plans/done/007-coverage.md`).
- **Coverage, the marks in the replay** of a simplecode recording. It goes with
  the work on the page. No plan yet.
- **cli, a test that fails some of the times in the CI of macOS on x86_64**:
  `repl_keeps_the_value_of_a_let_after_an_interrupt_of_its_print` ended with
  `sgleam did not print "[1, 1, "` at `043faa5c8` and at `072d1dc38`, and passed
  at `7b80a47f8`. It waits 30 s for the print of 3 million numbers, which takes
  about 6 s alone on a faster machine, so the time is the likely cause.
- **engine, a wrong line in some stack overflows**: only the last 100 calls
  are kept, so a correct recursion that the wrong one calls shows in its place
  if it has more calls than that, as `sum` of a list of 200 items. And a
  function that calls a helper of the recursion also outside of it can show that
  line too (`recursion` in `engine/src/webassembly/stack_overflow.rs`).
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
- **repl, the memory of a long session**: `State::run` of
  `engine/src/webassembly/repl.rs` keeps the module of every expression, about
  27 kB for `1 + 2`. One that computes no value could go after its run.
- **engine, the cost of an error**: a file that does not compile is compiled again
  with every module of the libraries, for the modules that the error suggests. Only
  an unknown module seems to need it, and not a wrong type, for example. In `sgleam
  check` an error takes 72 ms, and a program without one 2 to 50 ("What landed" of
  `plans/done/017-analyse-only-the-modules-used.md`).
- **engine, the libraries analysed in the build of sgleam**: the REPL, the page and every
  program would load them and not analyse them. The typed bodies of the functions
  have no serialization in the compiler, and the time to load them is not known
  ("Options" of `plans/done/017-analyse-only-the-modules-used.md`).
- **engine, what the compiler repeats in each program**: it analyses its runtime written
  in Gleam, 17% of the instructions of a small program, and copies the value of a
  constant at each use, as of the colors. Both are in the fork, and the second one is in
  code of the upstream.

## Bugs

- **`sgleam server` on Windows** fails with `StageError::NoSession`:
  sinteract opens the session only on fd 3 and fd 4, which exist on Unix and
  WASI but not on Windows.

## Upstream bugs

- Reproducers that wait for a fix in Gleam or in `gleam_stdlib`, each with
  the workaround sgleam uses (`bugs/README.md`).
