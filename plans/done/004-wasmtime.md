# Embed wasmtime in the native sgleam

Status: done, 2026-11-14, 5e2110519

Answer to Q1 of `plans/done/003-wasm-sgleam.md`. This plan replaces the `wasmtime`
executable with the `wasmtime` crate in `sgleam wasm` and `sgleam wasm-test`. The
compiled program stays the same. The `sgleam` environment module (images, worlds)
comes later, in a plan of its own, but the choices made here have to serve it.

Nothing here changes the compiler or the stdlib.

Three reviewers read the first version on 2026-11-14 and tested the API of
wasmtime 48.0.3 in a separate project. Their fixes are already in the text.

## Today

- `run_wasmtime` (`cli/src/main.rs`) writes `program.wasm` to a temporary
  directory and runs the `wasmtime` executable with
  `-W gc,function-references,tail-call,exceptions` and
  `-W max-wasm-stack=1073741824`.
- The CLI installs a Ctrl-C handler that sends SIGINT to the child. wasmtime
  dies, even when blocked reading stdin, and sgleam exits with 1 with no message. The
  wasm path does not call `host::init`.
- The child's exit code becomes sgleam's. A `Trap` exits with 134, with
  wasmtime's message and backtrace on stderr. Running out of GC memory is not
  a `Trap` and exits with 1.
- Every runtime error that the package formats (panic, `let assert`, `Int`
  overflow, the "Stack overflow" of `_stack_limit`) goes to stdout, as in
  QuickJS (R5).
- The `wasmtime` feature of the `sgleam` crate turns on the tests that need the
  executable. CI installs the latest wasmtime for `make test-wasmtime`.
- The program imports only seven functions from `wasi_snapshot_preview1`
  (`lib/sgleam/wasi.gleam`): `args_sizes_get`, `args_get`, `random_get`,
  `clock_time_get`, `fd_read`, `fd_write` and `proc_exit`.
- Time of a hello world on today's wasmtime: 0.01 s with the compilation
  cache in `~/.cache/wasmtime`, and 0.07 to 0.14 s without it.

## Proposal

### Where it goes

A new module, `engine/src/wasmtime.rs`, only outside `wasm32`. It goes in the
engine because the `sgleam` module of the next plan needs `Host`, which is
`pub(crate)`. The name does not clash with the crate: in the 2024 edition, `use wasmtime::`
inside the module resolves to the external crate, and `quickjs.rs` already follows the
same pattern. The dependency is only under `cfg(not(target_arch = "wasm32"))`, so
the `wasm32` clippy run in `make check` does not see it.

The CLI calls `engine::wasmtime::run(program: &[u8], args: &[String])`, which
returns `Result<i32, SgleamError>`. The `i32` is the `proc_exit` code, or 0.
The CLI exits with it.

### Dependencies

- `wasmtime` 48 with `default-features = false` and the features `cranelift`,
  `gc`, `gc-drc` and `runtime`. `cranelift` turns on `std`. Exceptions only
  need `gc`.
- No `wasmtime-wasi`. Its `p1` feature turns on `component-model`, `async`
  and a tokio runtime, adds about 2.2 MB, and `add_to_linker_sync` requires
  the `Store` data to be `Send`, which `Host` is not. sgleam writes the
  seven functions with `Linker::func_wrap`. It is only a few lines, and the next plan
  will already write the functions of the `sgleam` module the same way.
- The `parallel-compilation` feature goes in if the measurement in step 1 shows
  a gain. On today's wasmtime it cuts the compilation time in half.
- Measured in a separate project (x86_64, release, lto, no symbols):
  wasmtime with these features adds 8.7 MB to the binary. A clean release
  build takes almost 4 minutes longer.

### The WASI functions

- `args_sizes_get` and `args_get` give `program.wasm` as `argv[0]`, followed
  by the user's arguments, as today.
- `random_get` uses the same source of randomness that the native host already uses
  for the seed.
- `clock_time_get` serves the realtime and the monotonic clocks.
- `fd_read` reads only fd 0, and `fd_write` writes only to fds 1 and 2. Any other fd
  returns `EBADF`. `fd_write` writes directly, with no buffer, as today.
- `proc_exit(n)` ends the call with an error of the runner's own, which carries
  `n`. `run` returns `Ok(n)`. An `n` outside `0..=255` becomes 1. The launcher
  only uses 0 and 1.
- The program's memory is the exported `memory`, as for today's wasmtime.

### The stack

- `max_wasm_stack` of 1 GiB, as today, and `async_stack_size` a little
  above it. `Engine::new` rejects a `max_wasm_stack` larger than
  `async_stack_size` even without `async`. The value is only reserved in an
  async call, which sgleam does not make.
- In sync mode wasm uses the stack of the calling thread. The program runs
  on the main thread, because macOS only opens windows there (comment in
  `main()`), and the worlds of the next plan will open windows from wasm.
  The call goes inside `stacker::grow(1 GiB + margin, ...)`, as
  QuickJS already does in `quickjs.rs`.
- A reviewer advised against calling wasm inside `stacker::grow`, because the
  wasm stack limit comes from the thread's stack. wasmtime computes the
  limit from the stack pointer at entry, and inside `stacker::grow` that
  pointer is in the new segment, of more than 1 GiB. Step 1 tests this with
  1,000,000 calls and with an infinite recursion, which has to give
  `Trap::StackOverflow`, and not a crash. If it fails, the alternative is a
  fiber of wasmtime's own (`call_async` with a trivial executor), also on the
  main thread.
- On Windows `stacker` uses a fiber. It is a risk to check in CI.

### The interrupt

- The runner calls `host::init()`, as QuickJS does, and the engine's Ctrl-C
  handler starts to apply to wasm. The CLI's handler goes away.
- `host` does not know wasmtime's `Engine`. While the program runs, a
  runner thread checks `check_interrupt()` every 10 ms and calls
  `Engine::increment_epoch`. The `Store` has a deadline of 1 *epoch*, and the
  deadline callback returns `UpdateDeadline::Interrupt` when `check_interrupt()` is
  true, or `Continue(1)` otherwise. Since the callback runs every
  10 ms, a Ctrl-C that arrives during compilation also stops the program at the
  first check.
- The *epoch* is only seen inside wasm code. A program blocked in
  `fd_read` does not return without a line or an EOF. Today SIGINT kills
  wasmtime, so this would be a regression. The same thread solves it: if the
  program has not stopped 200 ms after the Ctrl-C, the thread shows the error
  `SgleamError::Interrupted` with the usual `show_error` and calls
  `std::process::exit(1)`.
- sgleam starts to show "Interrupted." on a wasm Ctrl-C, as in
  QuickJS. Today wasm shows nothing. This is a deliberate change.
- QuickJS's `sgleam run` has the same problem with stdin (a Ctrl-C
  during a read does not stop the program). That stays outside this plan and goes
  into `TODO.md` as a pending item.

### The result

The runner tells the errors of the call apart by their type:

- **The `proc_exit` error:** `Ok(n)`.
- **`Trap::Interrupt`:** `Err(SgleamError::Interrupted)`.
- **`Trap::StackOverflow`:** "Stack overflow". `_stack_limit` catches almost
  every case first, and then the message is the package's.
- **`GcHeapOutOfMemory` and `Trap::AllocationTooLarge`:** "Out of memory".
  There is no `Trap::OutOfMemory`.
- **The other `Trap`s** (`NullReference`, `ArrayOutOfBounds`, `CastFailure`,
  `UnreachableCodeReached` and the rest): "WebAssembly trap: " followed by
  wasmtime's description. They point to a defect in the compiler or the stdlib,
  such as the `ArrayOutOfBounds` of a string doubled 40 times.
- **`ThrownException`**, an exception that no `catch` caught: "Uncaught
  WebAssembly exception". `sgleam/run.start` catches the program's
  failures, so this also points to a defect.

These messages go to stdout, like the other runtime errors (R5). The
colour goes through `color_stdout`. After the message `run` returns
`Err(SgleamError::UserProgramFailed)`, which exits with 1 without showing anything else,
as QuickJS does.

The message does not carry the call stack. wasmtime's backtrace sometimes
has the names of the student's functions, but the *name section* also gives wrong
names (`float`, R12). Showing `  at f (arquivo.gleam)` from the
`WasmBacktrace` is left for a commit of its own, after the names are
right.

At compilation and instantiation:

- **An import that sgleam does not provide** is a user error. A student's
  `@external(webassembly, "foo", "bar")` ends up here. The message gives
  the module and the name of the import.
- **Any other failure** is a defect of sgleam and comes out as
  `SgleamError::Other`.

### The CLI

`run_wasmtime`, `WASMTIME`, `INTERRUPTED`,
`stop_wasmtime_on_interrupt`, the temporary directory and the message
"wasmtime was not found" go away. `ctrlc` and `tempfile` leave the CLI's
dependencies (`tempfile` stays in the dev dependencies), and the imports of `AtomicBool`
and `AtomicU32` go away too.

### The tests

- **In the engine:** tests of the runner on hand-written modules, with the
  `wat` crate only as a dev dependency. They cover `proc_exit`, a
  trap, a missing import and the stack overflow. The runner's stdout is
  injectable, so the test can see what was written.
- **In the CLI switch:** `wasm_without_wasmtime` goes away.
  `wasmtime_interrupt_removes_the_program` becomes
  `wasm_interrupt_stops_the_program`. The program writes a line, the test
  reads it and sends SIGINT, and then checks for code 1 and "Interrupted.". A second
  test does the same with the program reading stdin.
- **The `run_wasm` and `test_wasm` snapshots** start to run on every
  `cargo test`. They are about 45 programs, and cranelift without optimization took
  2 to 12 s per program. So `[profile.dev.package]` turns on `opt-level =
  3` for `cranelift-codegen`, `regalloc2`, `wasmtime` and
  `wasmtime-internal-*`, before the tests become the default.
- **The exit code in the snapshots** (R17) is a change to every
  snapshot and is left for a commit of its own, outside this plan.

## Costs and risks

- **The binary:** 8.7 MB more. A feature of the `sgleam` crate, on by
  default, can allow a build without the backend if this weighs too much.
- **The time per run:** without a cache, between 0.1 and 0.25 s more in a
  release build, against 0.01 s for today's wasmtime with a cache. If it bothers, an
  on-disk cache of the compiled module comes later.
- **The build time:** almost 4 minutes more in a clean release
  build, and the relink with lto also gets slower.
- **The targets:** cranelift has a native backend for the five release
  targets. musl is not on wasmtime's tier 1 list, and a
  1 GiB stack fails with `vm.overcommit_memory=2`. Both get checked in
  CI.
- **`make release` and `release-small`** strip `.eh_frame` with
  `objcopy` and use `-no-pie`. Step 1 checks a trap and an interrupt
  in these binaries, and not only in `cargo build --release`.
- **The signals:** wasmtime installs handlers for SIGSEGV, SIGILL, SIGFPE and
  SIGBUS and passes on to the previous handlers what does not come from wasm. `ctrlc` uses
  SIGINT and `stacker` installs no handler. The reviewers found no
  conflict.

## Order of the commits

1. `engine: add a wasmtime runner for the webassembly backend`, with the
   module, the seven WASI functions, the stack, the error separation and the engine
   tests. The message gives the binary size and the measured times, in
   debug and in release.
2. `engine: stop the wasmtime runner on an interrupt`, with the
   *epoch* thread, the exit after 200 ms and an engine test.
3. `all: build cranelift with optimizations in the dev profile`.
4. `cli: run wasm and wasm-test on the embedded wasmtime`, which replaces
   `run_wasmtime`, deletes the code of the external process and its
   dependencies, deletes `wasm_without_wasmtime` and rewrites the interrupt test.
5. `all: remove the wasmtime feature of the sgleam crate`, which also deletes
   `test-wasmtime` from the `Makefile`, the wasmtime install in CI, the
   `#[cfg(feature = "wasmtime")]` in `cli/build.rs` and the mentions in
   `AGENTS.md`, in `WASM.md` and in the comment of `cli/tests/integration.rs`.
6. `docs: note in TODO.md that Ctrl-C does not stop a read of stdin`, the
   QuickJS pending item.

Each commit builds and passes `make check` and `make test-rs` on its own. The
commits 1 and 2 change nothing the user sees, and 4 only goes in with the
interrupt ready.

## Outside this plan

- The `sgleam` environment module (R13, R15, R16), Q2 and C3.
- fd 1 through `Host` for the worlds (R15).
- `--players`, `-d` and `sgleam server` in `sgleam wasm` (R18).
- The call stack in the message of a trap.
- The exit code in the snapshots (R17).
- Ctrl-C during a read of stdin in QuickJS.
- Leftovers 12 and 15 of the review, which belong to the compiler and the stdlib.

## What landed

The six commits of the plan, from `f21fd9f9a` to `5e2110519` on the
`wasm-gleam` branch. `sgleam wasm` and `sgleam wasm-test` run on the crate, and
the tests of the backend run on every `cargo test`.

- `parallel-compilation` is in.
- The binary grew about 9 MB. Cranelift takes 0.1 s for a hello world and 0.5
  to 0.9 s for a program of 200 KB (`f21fd9f9a`).
- `plans/done/006-wasm-stack.md` lowered the stack from 1 GiB to 16 MiB,
  removed the call counter that "The result" names, and added the import
  `env.wasm_try`.
- `plans/done/005-wasm-lines.md` added the calls to the message of a stack
  overflow. The other traps still show no calls.
- The note on Ctrl-C during a read of stdin in QuickJS is now in `PENDING.md`.

Left out, and listed in `PENDING.md`: the exit code in the snapshots (R17), and
a trap and an interrupt in the stripped binaries of `make release` and
`make release-min`, which no commit says were checked. The `sgleam` environment
module, the worlds and their options stay in `plans/done/003-wasm-sgleam.md`.
