# Run the WebAssembly backend on WAMR

Status: draft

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
with a message that names the two. `--no-default-features --features wamr`
leaves wasmtime and Cranelift out of the binary.

## The source of WAMR

The feature needs the variable `WAMR_DIR`, the root of a WAMR source tree. The
fork has commits that are not published, so sgleam has no URL to fetch and no
copy of the source. `build.rs` fails with a message when the variable is
missing, or when the target is not x86_64 Linux with glibc, the only one
tested. The commit tested goes in "What landed".

`build.rs` runs `cmake` on `engine/wamr/CMakeLists.txt`, which includes
`build-scripts/runtime_lib.cmake` of WAMR and makes a static library. Options:
fast interpreter, GC, exception handling, tail calls, thread manager (it is
what makes a loop see `wasm_runtime_terminate`), `DUMP_CALL_STACK` and
`COPY_CALL_STACK`. Off: AOT, SIMD, libc-builtin, libc-wasi, and the hardware
bound check, which needs signal handlers of its own.

New dependency: `wasmparser`, optional and only for `wamr`, at the version that
`gleam-core` uses. It reads the imports and the calls of a module.

## The runner

- `wasm_runtime_init` and the native functions are set once per process.
- The seven WASI functions and `env.wasm_try` are `extern "C"` functions. They
  find the state of the program in the user data of the `exec_env`.
- `proc_exit` keeps the code in that state and raises an exception, which ends
  the program. `wasm_try` calls the function with
  `wasm_runtime_call_func_ref`, and clears the exception only when it is a
  stack overflow.
- The stack of wasm is memory of the `exec_env`, 64 MiB. The native stack only
  grows with nested `wasm_try`, and WAMR checks it against the stack of the
  thread, so this runner does not use `stacker`.
- WAMR says what a trap was only in text. One function turns that text into an
  enum: interrupted, stack overflow, out of memory, uncaught exception, or
  other trap.
- The interrupt thread is the one of wasmtime, with a function to call on each
  tick. For WAMR, the function calls `wasm_runtime_terminate` on each tick
  after a Ctrl-C, so that a `wasm_try` that clears an exception at that moment
  does not lose it. The thread ends before the instance is freed.

## The lines of a stack overflow

wasmtime gives the offset of each call in the module, and `gleam.lines` turns
it into a line. The fast interpreter gives an offset in its own code, which
has no map back.

1. The frames are recorded before WAMR drops them. `wasm_interp_fast.c` calls
   `wasm_interp_create_call_stack` at that point, and the CMake file renames
   that call, in that file only, to a function of sgleam, which copies the
   first 100 frames with `wasm_copy_callstack`. The same call in
   `thread_manager.c` runs on the thread that interrupts, so it is renamed to a
   function that does nothing.
2. Each frame has its function and the function it called. The candidates are
   the calls of the caller that can lead to the callee: a direct call to it, a
   call to a function that reaches it by tail calls, and an indirect call.
3. When every candidate has the same line, that is the line. Otherwise the
   frame shows `at f (m.gleam)`, with no line. A line shown is always right.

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
  the engine of the build. Those of the CLI do too: with `wamr`, a snapshot
  with a line that the fast interpreter does not know is a known difference,
  listed by name, and a listed test that starts to match fails.
- New tests: a Ctrl-C in a loop of tail calls, a caller with two candidate
  lines, a callee reached by a tail call.
- `make check-wamr` and `make test-wamr`, which need `WAMR_DIR`. CI does not
  run them.
- Measured at the end: hello, `fib` and lists through `sgleam wasm`, and the
  size of the release binary, with each engine.

## Commits

1. `engine: split the wasm runner from wasmtime`, no change of behavior.
2. `engine: run wasm programs on WAMR behind a feature`, with the tests.
3. `cli: pass the wamr feature on`, with the Makefile, `AGENTS.md` and the
   differences of the snapshots.
4. `plans: close the WAMR plan`.

Nothing is pushed.

## Out of scope

Other targets, CI, the browser, the REPL, and WAMR as the default.
