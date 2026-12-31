# Proposal: stack overflow without the counter (2026-11-14)

Status: done, 2026-11-14, 3d31ead77

Done on 2026-11-14: `gleam` fork up to `eccea31c0`, `gleam-stdlib` `665358d`,
sgleam `ccb72e9f4` to `3d31ead77` and simplecode `5ffdd6e` to `edaddc2`.
`_try` receives continuations (`run`, `ok`, `overflow`), like `_catch`,
instead of returning a `Result`. An overflow outside an `assert` shows `Stack
overflow` under the name of the test. In `main`, three of the five snapshots
came out the same as the JS ones. `_fold` lacks the frame of `f`, which calls
`list.fold` in tail position, and `_wide` shows the line where the call starts.

Today sgleam turns on `stack_overflow = "fail"`, with `stack_limit = 100_000`.
Each function of the program adds 1 to a global on entry and subtracts 1 on
exit. Past the limit, the call becomes an ordinary failure (`StackOverflow`),
which `failure.catch` captures. That way `check` counts an overflow as an
error of an `assert`, and the test goes on, as in JS.

This proposal removes the counter. The overflow is always the engine's trap
from now on. Inside a test, the host captures it in a nested call. In `main`,
the trap reaches the host, which shows the cycle through `gleam.lines`
(`plans/done/005-wasm-lines.md`), which resolves pending item B of `WASM.md`.

Two reviewers checked the first version, one on the compiler side and the
other on the hosts side, with experiments. Their corrections are
incorporated, and the "Review" section at the end says what changed.

## Why the counter is not enough

- In the browser, the stack cannot be configured. In V8, a recursion with
  cold code overflows between 5,000 and 15,000 calls, well before the 100,000
  of the counter. In Firefox and JavaScriptCore the stack is larger (108
  thousand and 319 thousand frames of a small function in a worker), but a
  function with large frames still overflows before the limit. In the
  browser, the overflow is already a trap, with or without the counter.
- Lowering the limit does not solve it. The counter counts calls and the
  engine counts bytes. A safe limit has to fit with the largest frame, and the
  frame of a function with many arguments goes past a few KB. The limit would
  drop to hundreds of calls.
- So the trap path has to work anyway. With it working, the counter in
  wasmtime only costs: `fib(35)` gets 30% slower in wasmtime and 65% to 130%
  slower in V8 (`plans/done/003-wasm-sgleam.md`, "Cost measured").

## Experiments

The module `m.wat` (session scratchpad, `so/` and `review-stack-hosts/`) has
an infinite recursion, a `try_table (catch_all)` around it and a loop that
calls the import `env.wasm_try(f: funcref, x: anyref) -> i32`. The host calls
`f(x)`, captures the error and returns 1. At the end, a normal call writes 42
into a GC struct passed as `x`.

| Engine | wasm `catch_all` | Host, nested call | Frames | Per overflow |
|---|---|---|---|---|
| V8 (node 24, deno 2.9) | does not catch | yes, the wasm goes on | index and offset in the module | 0.8 to 1.3 ms |
| SpiderMonkey (Firefox) | does not catch | yes | index and offset in the module, 128 frames | 11 ms in the worker |
| JavaScriptCore (WebKitGTK 2.52) | does not catch | yes | only the name and the index | 75 to 83 ms |
| wasmtime 48, release | does not catch | yes | index and offset in the body | 6.6 ms with 16 MiB |

- No engine lets the wasm capture a trap. The host captures it in a nested
  call, the outer wasm goes on, and a normal call afterwards works.
  A wasm exception also crosses `wasm_try` in all four and reaches the
  outer `try_table`.
- The caller's offset is that of the `call` instruction in V8, Firefox and
  wasmtime. V8 and Firefox give the offset in the module, and wasmtime gives
  the offset in the body: 0x9a − 0x8d (start of the body) = 13. The top frame
  is the start of the body in V8 and Firefox, and `None` in wasmtime.
  `gleam.lines` serves all three.
- The function index in V8 is not reliable. deno 2.9 (V8 15.0) gives
  `wasm-function[0]` for all of them. The engine finds the function by the
  offset, reading the code section.
- The Firefox format is `nome@url line 25 > WebAssembly.Module:wasm-function[3]:0xbe`,
  with spaces in the url. It ignores `Error.stackTraceLimit`. JavaScriptCore
  gives `nome@wasm-function[3]`, without an offset, also through
  `Error.captureStackTrace`. Safari was not tested.
- The cost in the browser comes from the depth: JavaScriptCore goes down 319
  thousand frames before overflowing.
- wasmtime 48 keeps all the frames of the backtrace and only then cuts at
  `wasm_backtrace_max_frames` (`runtime/vm/traphandlers/backtrace.rs:89`,
  `runtime/trap.rs:331`). The cost, in ms per overflow of a small function:

  | Stack | With backtrace | Without backtrace |
  |---|---|---|
  | 1 MiB | 0.49 | 0.09 |
  | 16 MiB | 6.6 | 1.5 |
  | 64 MiB | 54 | 11 |
  | 1 GiB | 890 | 320 |

  Today's counter costs the same as 16 MiB: a `throw` that crosses 100
  thousand frames takes 6.4 ms. A patch to wasmtime that stopped the walk at
  `max_frames` would remove this cost, but it is not necessary.

## Proposal

### In the compiler and in the fork's stdlib (changes the compiler)

1. sgleam stops turning on `stack_overflow = "fail"`. The mode stays in the
   compiler for whoever wants it.
2. A new, generic builtin that only handles the trap:

   ```gleam
   @external(webassembly, "builtins", "_try")
   fn try_(run: fn() -> a) -> Result(a, Nil)
   ```

   The compiler treats it like `_catch` (`BuiltinFunction::Catch`,
   `panic.rs:556`), with one branch in `validate_externals` and another in
   `function_external`. It adds the raw import
   `env.wasm_try(f: funcref, x: anyref) -> i32` (`host_import`,
   `host.rs:1120`), just as `gleam:js.function` already passes a `ref.func`
   (`host.rs:1147`). An ordinary `"env"` external does not work, because it
   does not accept a closure (`analyse.rs:938`). `"env"` does not count in
   `imports_host()`, so the program stays in WASI mode and `_panic` keeps
   printing.
3. The code of `_try` marks the arena, calls the import with a function `f` of
   the module and the closure. `f` does a `ref.cast` of the closure, calls it
   and writes the result into a cell, a struct with one mutable field. If the
   import returns 1, `_try` resets the arena to the mark and Rust's
   `__stack_pointer` to its initial value, and returns `Error(Nil)`.
4. `__stack_pointer` only exists after `link.rs`, and only if some reachable
   builtin uses it (`link.rs:288`, `509-532`). The builtins never call the
   generated code, so, while Gleam code runs, the pointer is always at its
   initial value (1 MiB). A function that `link.rs` fills with `i32.const`
   and `global.set`, or leaves empty when the global does not exist, is
   enough. A pointer that does not come back does not corrupt data, because
   Rust's stack sits before the data. After many traps, however, Rust's stack
   would run out in a memory trap.
5. In `gleam/wasm/failure`, in Gleam:

   ```gleam
   pub fn isolate(run: fn() -> a) -> Result(a, Failure) {
     case try_(fn() { catch(run) }) {
       Ok(result) -> result
       Error(Nil) -> Error(stack_overflow())
     }
   }
   ```

   No wasm exception crosses the host, because the inner `catch` takes it.
   The compiler knows nothing about failures. `failure.catch` does not change.
6. The rewriting of `assert` (`asserts.rs`) now gives `check.run` the
   file, the function and the line of the `assert`, which are compile-time
   constants. The checked signature changes from `fn(fn() -> Nil) -> Nil`
   (`asserts.rs:47`) to
   `fn(String, String, Int, fn() -> Nil) -> Nil`, and `wrap_asserts` now
   receives the `LineNumbers`. It is the same location JS shows
   (`Error at line 19`), and it works on any host, even without offsets.
7. The text in `failure.gleam` that mentions `stack_overflow = "fail"` changes.

### In sgleam

8. `check.run` and `check.run_tests` use `failure.isolate`. An overflow in an
   `assert` says `Maximum call stack size exceeded`, as JS does, at the
   location the rewriting gave. An overflow in a test outside an `assert` has
   no location, and `run_tests` shows the error under the name of the test,
   without `at`. We need to check what JS shows in that case.
9. `run.start` keeps `failure.catch`. An overflow in `main` reaches the
   host as a trap, and the host already shows the cycle (C of `WASM.md`). The
   `StackOverflow` branch of `run.gleam` goes away.
10. Every `assert` of the user's package goes through `check.run`, and dead
    code elimination is static. So every program with an `assert`, even one
    with only `main`, imports `env.wasm_try`. It runs in sgleam and in
    simplecode, and does not run on a plain wasmtime.
11. The wasmtime host provides `env.wasm_try` as a host function, which calls
    `f(x)` with `Func::call` on the `Caller`. On a `Trap::StackOverflow` it
    returns 1. Any other error comes back as is: `proc_exit` (`Exit`), the
    interrupt (`Trap::Interrupt`), another trap, a wasm exception. The
    `max_wasm_stack` budget is the same as the outer call's. The frames
    are not kept. `check_imports` accepts `env.wasm_try`.
12. `MAX_WASM_STACK` drops from 1 GiB to 16 MiB. A recursion of 32-byte
    frames reaches about 500 thousand calls, against 88 thousand in native
    sgleam, and an overflow costs 6.6 ms, the same as the counter. The test
    `a_million_nested_calls_fit_in_the_stack` (`wasmtime.rs:622`) and the
    comment on `MAX_WASM_STACK` change.
13. A new input in `cli/tests/inputs`, with an overflow inside an
    `assert` and an `assert` after it. `check_todo_panic_stackoverflow`
    uses `check.eq`, which only exists in JS, and does not run in wasm.

### In simplecode (`ENGINE.md`, `src/wasm_host.ts`, `src/worker_channel.ts`)

14. A new, generic pattern: `env.wasm_try(f: funcref, x: anyref) -> i32`.
    It calls `f(x)` and returns 0. On a stack overflow it returns 1. In order:
    - if `exit !== null`, rethrow without clearing `exit`. `proc_exit`
      compiles a module for the `unreachable`, and near the limit that
      compilation overflows with `exit` already set (from 1 to 46 frames
      before the limit, depending on the engine). The `unreachable` module is
      now compiled only once;
    - a `RangeError` or `InternalError` from an overflow returns 1;
    - anything else (the Stop, which is a `RuntimeError` from
      `unreachable`, another trap, a wasm exception) is rethrown.
15. The `flush()` of `worker_channel.ts:353` clears `outText` and adds 1 to
    `outSent` before the `workerPost`. An overflow inside `postMessage`, which
    `check_interrupt` calls on function entries, loses the output and leaves
    `outSent` ahead forever. Today the overflow ends the call, and with
    `wasm_try` the program goes on. `flush()` now changes the state only
    after the `workerPost`.
16. `wasmFrames`, which serves the trap in `main`, now reads the Firefox
    format, with a regex like
    `^(.*?)@.*:wasm-function\[\d+\]:0x([0-9a-f]+)$`, and the JavaScriptCore
    one, without an offset. The engine finds the function by the offset, and
    not by the index.
17. Without an offset, the engine shows only the function. A line could come
    from the map when a function calls the next one through a single direct
    `call`, if `gleam.lines` stored the called function. A closure
    (`call_ref`) leaves no such clue. This is left for later.

## What a trap leaves behind

A stack trap only happens on entry to a function, in Cranelift and in V8
(400 traps in an experiment with large GC allocations before the call, all
at the start of the function). A stretch without calls finishes completely.

- The top of the arena (`arena.rs`, `TOP`) goes back to the mark of `_try`,
  which covers the inner `_catch`es that the trap discarded.
- Rust's `__stack_pointer` goes back to its initial value (item 4).
- The `RNG` is only written after the call to `random_get`, and `next_f64`
  calls nothing. `INT32` and `FLOAT32` only change in `_config`.
- The strings, the bit arrays and the constants are created at the start. The
  globals of the closures are immutable. The stdlib's `Dynamic` changes in a
  single `global.set`.
- A JS import that overflows midway leaves its own state half done
  (item 15). This holds with or without the counter, but with `wasm_try` the
  program goes on afterwards.
- The persistent allocator of step 5 of `WASM.md` (world, bitmaps) has to
  stay consistent if a trap falls in the middle of a call.

## Costs and losses

- One round trip to the host per `assert` and per test.
- The depth now depends on the size of the frames, as in QuickJS.
- In JavaScriptCore the stack of `main` comes out without the lines.
- A program with an `assert` imports `env.wasm_try` (item 10).
- It changes the compiler (items 2 to 4 and 6), the fork's stdlib (items 5 and
  7) and simplecode (items 14 to 16).

## Review

The compiler reviewer showed that an `"env"` external does not accept a
closure, and proposed the `_try` builtin, which only handles the trap, with
the failure in Gleam. The reviewer showed that every program with an `assert` now
imports `env.wasm_try`, that Rust's pointer only needs to go back to its
initial value and that a lost pointer does not corrupt data. The reviewer also showed
that the line alone is not enough for the location of an `assert`, and that
the cited input does not run in wasm. The reviewer confirmed that no other state is
left half done and that nothing else depends on the counter.

The hosts reviewer corrected the offsets in the table, the top frame, the
function index in deno, the Firefox format and the wasmtime costs.
The reviewer found the `proc_exit` that a naive `wasm_try` would swallow and the
`flush()` of simplecode that is left half done. The reviewer showed that the generic
host has no way to hand frames to the module, so the line of an `assert`
comes from the rewriting. The reviewer confirmed in wasmtime the nested call with GC
references, `proc_exit`, the interrupt, the shared stack budget and the store
being usable after the trap.
