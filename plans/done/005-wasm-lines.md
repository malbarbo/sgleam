# Proposal: line map of the calls in wasm (2026-11-14)

Status: done, 2026-11-14, fork commit 1dc6620a5

Done on 2026-11-14 (fork `1dc6620a5`), with two changes from the text
below. With `opt_level`, the compiler leaves the section out instead of
rejecting the option. The section stores the file, as `_panic` does, and not
the module, because the host already strips `src/` from the path, as
`sgleam/run` does. The section costs about 7 KB in a 242 KB program with the
stdlib (3%).

Items B and C pending in `WASM.md`. The goal is for the stack of a "Stack
overflow" in wasm to show what JS shows: the function and the line of the
call of each frame.

```
Stack overflow
  at f (main_stackoverflow_mutual.gleam:6)
  at g (main_stackoverflow_mutual.gleam:10)
  ...
```

This proposal covers the map and its use in a stack trap (C). B uses the
same map, but it depends on how the host captures the stack of a counter
failure, which is left for later.

Two reviewers checked the first version against the code, one on the
compiler side and the other on the wasmtime side, with experiments. Their
corrections are incorporated below, and the "Review" section at the end says
what changed.

## What exists today

- On a trap, the wasmtime error carries a `WasmBacktrace`
  (`err.downcast_ref::<WasmBacktrace>()`), with sgleam's `config()` as it
  is. Each frame has `func_index()`, which counts the imported functions,
  `func_name()`, a mangled name from the name section, and `func_offset()`,
  which counts from the start of the body after the LEB size, including the
  local declarations. There is no file or line, because the compiler does not
  generate DWARF.
- The offset of a calling frame is that of the start of the `call`
  instruction. The top frame of a stack trap is in the function prologue and
  has no offset (`None`). In other traps the offset of the top is imprecise.
- wasmtime keeps only the 20 newest frames (`Config::
  wasm_backtrace_max_frames`, which can be changed). The whole stack is walked
  anyway, so more frames cost little.
- A function entered through `return_call` has no frame. wasmtime inlining
  is off by default, so no frame disappears. If sgleam ever turns inlining
  on, the map stops being valid.
- The compiler builds the module with walrus. Each instruction is a pair
  `(Instr, InstrLocId)`. With `ModuleConfig::preserve_code_transform(true)`,
  walrus keeps the offset of each instruction with a non-default `InstrLocId`
  (`CodeTransform::instruction_map`) and the range of each function
  (`function_ranges`), and calls `apply_code_transform` of each custom
  section before `data`.
- `link::emit` emits the walrus module and rewrites it with `wasm_encoder`,
  replacing the builtins-wasm stubs with their bodies. The other bodies
  are copied byte by byte, the index of each function does not change and the
  other custom sections are copied. The offset inside the body survives.
- JS shows one turn of the cycle that repeats until the end of the stack, in
  the smallest rotation, and then `...` (`first_cycle` and `smallest_rotation`
  in `lib/sgleam/sgleam_ffi.mjs`). That is 1, 2 or 3 frames in the snapshots,
  and not a fixed number. The wasm `sgleam/run` today shows a single frame.

## Proposal

### In the compiler

1. A new option in `[webassembly]`, `call_lines = true`, off by default.
   sgleam turns it on. Without it nothing changes. With `opt_level` on, the
   compiler rejects the option, because `wasm-opt` renumbers the functions and
   moves the code.
2. The walrus module is created with `Module::with_config`, with
   `preserve_code_transform` on when the option is on.
3. Inside a function of the program or of the stdlib (not of the runtime,
   checked by `current_module_name` against `self.runtime`), every `call`,
   `call_ref` and `call_indirect` gets an `InstrLocId` with a unique
   sequential number in the `Generator`. This includes the calls to runtime
   functions, such as hash, equality and `<>`, because the stack can run out
   inside them, and the caller's frame needs the line. A `return_call` does
   not get a number, because it leaves no frame.
4. The number points to an entry of a call table: the line of the
   expression that generated the call. For that, `expression_call` and
   `function_literal_call` receive the position of the `TypedExpr::Call`, and
   the line comes from `source_location`. A call that does not come from a
   `TypedExpr::Call` (an operator, for example) uses the position of the
   expression the compiler is generating.
5. `Instructions` gets `call_at` and `call_ref_at`, which push the
   instruction and then replace its `InstrLocId`
   (`instrs_mut().last_mut()`).
6. A function table, by `FunctionId`, stores the name the user sees
   (the Gleam name, or `<anonymous>` for an anonymous function, as in JS) and
   the module. It is filled where each copy is generated, because a
   specialization, a `@direct` copy and a generic instance are different
   functions in wasm.
7. A custom section `gleam.lines`, registered like the `IndexesSection` of
   `link.rs`. In `apply_code_transform` it stores the `instruction_map` and
   the `function_ranges`. In `data` it walks what walrus emitted, and
   not the `Generator` tables, because the linker's `gc` removes functions,
   and `get_func_index` of a removed function panics. For each call:
   - find the function by its range (the `function_ranges` are in
     `FunctionId` order, not offset order);
   - compute the start of the body as `range.start + leb_len`, because the
     range starts at the LEB size; `leb_len` is the `n` for which
     `uleb_size(range.end - range.start - n) == n`;
   - write `(function index, offset in the body, line)`.
   And for each function with an entry: `(index, name, module)`. Strings in a
   table, numbers in LEB128.

### In sgleam

8. `failure` in `engine/src/wasmtime.rs` also receives the `program`. Only on a
   `Trap::StackOverflow` does it look for `gleam.lines`, with `wasmparser`,
   which is already in the dependency graph and goes into `engine/Cargo.toml`
   without a new crate. A normal run pays nothing.
9. `config()` raises `wasm_backtrace_max_frames` to 100, because finding a
   cycle of period p needs 2p frames.
10. For each frame: a frame without an offset is skipped, because the top of
    a stack trap has no offset and the top of other traps is imprecise. A
    frame of a function without an entry (runtime, closure adapters) is
    skipped. The others become `at name (file:line)`, with the file the user
    gave, as `echo` does, derived from the module.
11. `first_cycle` and `smallest_rotation` are ported to Rust, and the host
    writes the turn of the cycle and then `...`, as JS does.
12. A new snapshot with the many-argument recursion, which reaches the trap
    before the counter, and which should come out the same as the JS one.

### Later (B)

The same map serves the stack of a counter failure, if the host captures the
`WasmBacktrace` in `_panic`, through an import called before throwing the
exception. Then the stackoverflow `run_wasm` snapshots become the same as
the JS ones. That decision is outside this proposal. In the browser, the JS
host would read `new Error().stack`, which gives offsets in the module, and
add the start of the body of each function, which it finds by reading the
code section.

## Costs

- No extra instruction when the program runs.
- The module grows by the section, about 4 to 6 bytes per call. This needs
  to be measured on a program with the stdlib.
- Compilation makes walrus build the `instruction_map`, with one entry per
  marked call.

## Review

The compiler reviewer confirmed that walrus calls
`apply_code_transform` before `data`, that the passes after generation
(`liveness.rs`, the linker's `gc`) keep the `InstrLocId` of each `call`, and
that `link.rs` preserves the offset in the body and the function indices. The
reviewer corrected the computation of the start of the body, the `data` that would
panic after `gc`, the missing call in `function_literal_call`, the function
table per copy and the conflict with `wasm-opt`. The reviewer also asked that the
section store the module, and not the file.

The wasmtime reviewer confirmed with an experiment that `func_offset()` and
the walrus offset count from the same point, that `func_index()` counts the
imported functions and that the caller's offset is that of the `call`
instruction. The reviewer corrected the output format, which is the JS cycle and not
two fixed frames, the handling of the top frame, the limit of 20 frames, the
reading of the section only on a trap, and the rule that left the calls to
the runtime without a number. sgleam uses wasmtime 48.0.8, and the backtrace
code is the same as in 49.
