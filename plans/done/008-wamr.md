# Run the WebAssembly backend on WAMR

Status: done, 2026-12-12, 28719c0c5

Reviewed on 2026-12-11 by two subagents. One checked the sgleam side, with a
clone that has the features and a simulation of the line algorithm over the
frames of wasmtime: it corrected the candidates of an indirect tail call, the
dependency of `cli` on `engine`, and the case of no memory, and it dropped a
list of known differences in the snapshots. The other checked the WAMR side,
with a prototype in Rust: it found the interrupt that ended as success, the
abort in nested `wasm_try`, the start section that runs with no state, and the
module that WAMR writes to. The user asked on 2026-12-11 for the work to start
once the reviewers were done.

`sgleam wasm` and `sgleam wasm-test` run the program on the embedded wasmtime
(`plans/done/004-wasmtime.md`). This plan adds a second engine, the fast
interpreter of WAMR, behind a Cargo feature that is off by default. The
compiler, the stdlib and WAMR do not change, and neither does a build without
the feature.

## Why

An interpreter has no code to compile before the program starts. Measured on
2026-12-11 on x86_64 Linux, on a machine with other work, the least of 8 runs,
with the modules that `sgleam wasm` makes (235 to 260 KB). `iwasm` is WAMR at
`607975eb`, fast interpreter, with the thread manager and no hardware bound
check. The wasmtime column is the `wasmtime` executable with no cache and the
`drc` collector.

| Program | wasmtime | WAMR fast | WAMR classic |
|---|---|---|---|
| hello world | 77 ms | 1.5 ms | 1.5 ms |
| `fib(32)` | 126 ms | 187 ms | 590 ms |
| sort, dict and join of 200,000 numbers | 1965 ms | 435 ms | 1029 ms |

The 80 programs of `cli/tests/inputs` that the acceptance test of WAMR takes
give the output and the exit code of wasmtime on that build. A REPL that
compiles one module per entry (steps 6 and 7 of `WASM.md`) pays the first row
at each entry.

## Where it goes

The boundary that exists stays: the bytes of the module, the arguments and the
streams go in, and an exit code or a `SgleamError` comes out. The CLI calls
`engine::webassembly::run`, and the features choose what is behind it.

- `engine/src/webassembly.rs`: `Io`, `run`, `run_with`, the list of imports,
  the interrupt thread, the text of a stack overflow, and the tests, which any
  engine has to pass.
- `engine/src/webassembly/wasi.rs`: the seven WASI functions over
  `(&mut [u8], &mut Wasi)`, with no type of an engine.
- `engine/src/webassembly/wasmtime.rs`: what is left of `engine/src/wasmtime.rs`.
- `engine/src/webassembly/wamr.rs`: the FFI and the runner of WAMR.

Each engine module has the same function, so there is no trait.

## Features

`engine` and `cli` get `default = ["wasmtime"]` and `wamr`. The crate
`wasmtime` becomes optional. With both features on, WAMR runs the programs, so
that features stay additive. With neither, on a native target, the build fails
with a message that names the two. The module `wasmtime` is compiled only
without `wamr`, or it would be dead code.

`cli` depends on `engine` with `default-features = false`, and its features are
`wasmtime = ["engine/wasmtime"]` and `wamr = ["engine/wamr"]`. Then
`--no-default-features --features wamr` leaves wasmtime and Cranelift out of
the binary. `wasm` keeps the defaults of `engine`, as the dependency is only
for native targets. `--workspace` turns both on, so the WAMR targets of the
Makefile never use it.

## The source of WAMR

The feature needs the variable `WAMR_DIR`, the root of a WAMR source tree. The
fork has commits that are not published, so sgleam has no URL to fetch and no
copy of the source. `build.rs` fails with a message when the variable is
missing or is not an absolute path (`build.rs` changes its directory), or when the target is not x86_64 Linux with glibc, the only one
tested. The build script runs again when `WAMR_DIR`, the sources there or
`engine/wamr/` change. The commit tested goes in "What landed".

`build.rs` runs `cmake` on `engine/wamr/CMakeLists.txt`, which includes
`build-scripts/runtime_lib.cmake` of WAMR and makes a static library. Options:
fast interpreter, GC, exception handling, tail calls, thread manager (it is
what makes a loop see `wasm_runtime_terminate`), `DUMP_CALL_STACK` and
`COPY_CALL_STACK`. Off: AOT, SIMD, libc-builtin, libc-wasi, and the hardware
bound check and `WAKEUP_BLOCKING_OP`, which take signals. The build type is
always `Release`, also under `cargo test`.

New dependency: `wasmparser`, optional and only for `wamr`, at the version that
`gleam-core` uses. It reads the imports and the calls of a module.

## The runner

- `wasm_runtime_init` and the native functions are set once per process. The
  log is turned off with `wasm_runtime_set_log_level`, because WAMR writes it
  to stdout, where the output of the program goes. WAMR sorts the array of
  native functions and keeps its address, so the array is leaked.
- The runner copies the module to a buffer of its own, which WAMR writes to
  and reads until `wasm_runtime_unload`. The imports, `gleam.lines` and the
  calls are read from the original.
- The seven WASI functions and `env.wasm_try` are `extern "C"` functions. They
  find the state of the program in a thread local, set before
  `wasm_runtime_instantiate`. That call runs the start section of the module,
  on an `exec_env` of its own.
- `proc_exit` keeps the code in that state and raises an exception, which ends
  the program. `wasm_try` calls the function with
  `wasm_runtime_call_func_ref`, and clears the exception only when it is a
  stack overflow.
- The stack of wasm is memory of the `exec_env`, 64 MiB, also for the start
  section. The native stack only grows with nested `wasm_try`. WAMR checks it
  against the stack of the thread, so the runner can't use `stacker`. The
  3 KiB that WAMR leaves free are too few for native functions in Rust: a
  prototype aborted in 19 of 61 runs. The CMake file sets
  `WASM_STACK_GUARD_SIZE` to 64 KiB, and then none did.
- The depth that a program reaches differs: a Gleam `sum` reached 400,000
  calls on `iwasm` and overflowed at 200,000 on wasmtime.
- WAMR says what a trap was only in text, read with
  `wasm_runtime_copy_exception`, which takes the lock. One function turns it
  into an enum: stack overflow, out of memory, uncaught exception, or other
  trap. Every failure to allocate is out of memory. The GC heap grows up to
  1 GiB, the limit of WAMR.
- The interrupt thread is the one of wasmtime, with a function to call on each
  tick. For WAMR, that function calls `wasm_runtime_terminate` on each tick
  after a Ctrl-C. An exception of the program can replace the one of
  `terminate`, and then the call returns with success: 29 of 60 runs of a
  prototype did. So the runner looks first at the code of `proc_exit`, then at
  `check_interrupt`, and only then at the result and the text.
- An interrupt in the start section has no instance to terminate, and ends in
  `GRACE`, as a read of stdin does.
- The interrupt thread ends before the `exec_env`, the instance and the module
  are freed, in that order.

## The lines of a stack overflow

wasmtime gives the offset of each call in the module, and `gleam.lines` turns
it into a line. The fast interpreter gives an offset in its own code, which
has no map back.

1. The frames are recorded before WAMR drops them. `wasm_interp_fast.c` calls
   `wasm_interp_create_call_stack` at that point, and the CMake file renames
   that call, in that file only, to a function of sgleam, which copies the
   first 100 frames with `wasm_copy_callstack`. Each recording replaces the
   last one, as an overflow that `wasm_try` catches records too, and it is read
   only when the program ends in an overflow. The same call in
   `thread_manager.c` runs on the thread that interrupts, so it is renamed to a
   function that does nothing.
2. Each frame has its function and the function it called. They are paired
   before the frames with no name in `gleam.lines` go, as a function of the
   runtime can be the callee. The top frame goes, as its callee is not known.
   The candidates are every `call_ref` and `call_indirect` of the caller, and
   every direct call to a function that is the callee or reaches it by tail
   calls. A function with a `return_call_ref` or `return_call_indirect`, itself
   or through its tail calls, reaches every function. A candidate with no line
   in `gleam.lines` counts as a different line.
3. When every candidate has the same line, that is the line. Otherwise the
   frame shows `at f (m.gleam)`, with no line. A line shown is always right.

What is lost: a `fib` with its two calls on two lines, or the `size` of a tree,
shows the file with no line. A recursion that alternates between two lines
shows one frame, where wasmtime shows two. On the five
`run_wasm@main_stackoverflow*` inputs the result is the one of wasmtime, which
a reviewer checked with a simulation over the frames of wasmtime.

## Options weighed

- **The classic interpreter** gives exact lines, and is about 3 times slower
  than the fast one.
- **A map in the fast interpreter** gives exact lines too, but it changes WAMR,
  which has another session at work and its own rules. It goes to `PENDING.md`.
- **The C API** (`wasm_c_api.h`), shared with wasmtime, has no GC references in
  the arguments of a host function, which `wasm_try` needs.
- **A choice at run time**, such as `--engine`, puts both engines in the binary
  and a new option in front of students. A feature is enough to compare them.

## `unsafe`

`engine/src/webassembly/wamr.rs` is the only new place, for direct calls to the
C API of WAMR. It goes in "Exceptions" of `AGENTS.md`.

## Checks

- The tests of `engine/src/wasmtime.rs` and `engine/tests/wasmtime.rs` run on
  the engine of the build. Those of the CLI do too, and the snapshots are the
  same with both engines. One that differs is fixed, not listed.
- New tests: a Ctrl-C in a loop of tail calls, a caller with two candidate
  lines, a callee reached by a tail call, direct and indirect, and a program
  that runs out of memory and writes only "Out of memory", an exit and an
  overflow in the start section, a Ctrl-C while the program throws and catches
  exceptions without end, and nested `wasm_try` up to the limit of the native
  stack, with a write at each level.
- `make check-wamr` and `make test-wamr`, which need `WAMR_DIR`. CI does not
  run them.
- Measured at the end: hello, `fib` and lists through `sgleam wasm`, and the
  size of the release binary, with each engine.

## Commits

1. `engine: split the wasm runner from wasmtime`, no change of behavior, with
   the references to `engine/src/wasmtime.rs` in `cli` and `PENDING.md`.
2. `engine: run wasm programs on WAMR behind a feature`, with the tests, the
   exception and the layout in `AGENTS.md`, and the map of offsets in
   `PENDING.md`.
3. `cli: pass the wamr feature on`, with the targets of the Makefile and
   their lines in `AGENTS.md`.
4. `plans: close the WAMR plan`.

Nothing is pushed.

## Out of scope

Other targets, CI, the browser, the REPL, and WAMR as the default.

## What landed

`sgleam wasm` and `sgleam wasm-test` run on the fast interpreter of WAMR in a
build with the feature `wamr`, and on wasmtime in any other. WAMR was the
snapshot of its commit `607975eb`, of which nothing changed.

- With both engines, the tests of the engine and of the CLI pass, with the same
  snapshots. A stack overflow and a Ctrl-C also work in release binaries
  without `.eh_frame`, which `make release` removes.
- Differences from the plan: the types of the imports are checked before WAMR
  runs, which `/code-review` asked for, `calls.rs` is in `webassembly/wamr/`,
  and a C-level test of nested `wasm_try` on the main thread stayed in the
  prototype of the reviewer. The test of the repository runs on a test thread.
- The interrupt test of 2026-11-14 failed when the binary was not in the file
  cache. The signal now comes when the program writes.

Measured on 2026-12-12, release builds of `41e1da4e9`, x86_64 Linux, a machine
with other work, the least of 10 runs of `sgleam wasm`:

| Program | wasmtime | WAMR |
|---|---|---|
| hello world | 373 ms | 319 ms |
| `fib(32)` | 434 ms | 481 ms |
| sort, dict and join of 200,000 numbers | 2113 ms | 794 ms |
| size of the binary | 24.1 MB | 15.7 MB |

Most of the 319 ms of a hello world is the compile from Gleam to WebAssembly,
which no engine changes. The REPL gains from a fast start only if an entry does
not compile the libraries again.

Left out, in `PENDING.md`: the exact line of each call, a published source of
WAMR, CI, other targets, and the choice of the default.
