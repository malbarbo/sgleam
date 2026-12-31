# The programs of a session share the functions that print

Status: done on 2026-12-28, from `c67d7ccc4` to `eeeb1cfb7`. Two subagents checked the draft on 2026-12-27, against the
code and with experiments:

- One checked the compiler, with a prototype of the shared functions in a copy
  of the fork, which node linked and ran. Because of it there are the table of
  the shared programs, `run` in the place of `start`, the modules of the shared
  functions in the first program, `computed` inside `Later`, the two places of
  the import, and what step 4 takes out.
- One checked the REPL, srepl and WAMR, with programs on WAMR and with stubs in
  the place of the shared functions. Because of it there are the names that
  outlive a program, the REPL without the function of `assert`, the address
  space, the calls of an imported function in a stack overflow, and the page,
  which still needs step 2 of 009.

The author read again in the code the `ExecEnv` of a call between instances and
`run_assert`.

A session of `sgleam wasm-repl` keeps about 1 MiB for each input and spends
about 30 ms of CPU on it. `plans/done/009-wasm-browser-repl.md` has step 2 for the
memory: a mode where a program imports the Rust of the runtime
(`builtins-wasm`) and its linear memory. This plan measured where the memory
goes, and takes the place of that step in the terminal. The page still needs one
linear memory for the session, as a browser takes few.

## What was measured

On 2026-12-27, on x86_64 Linux, at sgleam `c6faf2920`, with a load of about 35
on 20 cores. The session has a `let` of a list, a `list.map` over it, a function
and a call of it, in turns.

### The heap

`heaptrack` on a debug build, the difference between the peaks of sessions of 40
and 120 inputs. An input takes 809 KiB. Four inputs run three programs, as a
definition runs none.

| Who allocates | KiB for each input |
|---|---:|
| WAMR, the load of the module | 312 |
| srepl, the bytes of the module that `relink` writes | 160 |
| srepl, the copy of the name section | 81 |
| WAMR, the instance | 77 |
| sgleam, the copy of the module in `Programs`, for the lines of an overflow | 70 |
| WAMR, the functions that ran, translated | 46 |
| The compiler, the typed modules | 53 |

`relink` starts with a `Vec` of 8 bytes that grows by doubling, so part of its
160 KiB is capacity that nothing uses. The linear memories are outside the heap.

### The programs

A program has about 302 kB and 960 functions, whatever the input is:

| Part | kB |
|---|---:|
| The name section | 113 |
| The code | 97 |
| The data, nearly all of it the 67 kB of `builtins-wasm` | 71 |
| The lines, the types and the rest | 21 |

The first program of a session, whose `main` does nothing, has 259 kB and 819
functions. So nearly all of a program is the code that prints a value, an `echo`
or a failure, which `echo`, `inspect` and `start` of `WebAssemblyConfig` bring.
It is Gleam, not Rust, and it is the same in every program.

Without these three hooks and `assert`, the first program has 3.7 kB, and the
others 105 to 108 kB: 67 kB of data, 19 kB of names and 17 kB of code. Of
`builtins-wasm` they have eight small functions, and one of them,
`_i64_to_str`, reads a table of digits, which brings all the data.

### What each change would give

A release build, sessions of 100 and 300 inputs, two of each at the same time.
The columns are the growth for each input, from the resident memory at the
prompt and the CPU time of the process. The output was the same in the four.

| | Memory | CPU |
|---|---:|---:|
| Today | 0.94 MiB | 34 ms |
| A program that publishes nothing is unloaded | 0.39 MiB | 38 ms |
| No hooks | 0.36 MiB | 11 ms |
| Both | 0.17 MiB | 12 ms |

"No hooks" is not the limit of what sharing them gives: without its hook,
`string.inspect` brings the text functions of the compiler, with the data of
`builtins-wasm`. With the functions shared, a program has only the conversion of
its types to `Dynamic`. The prototype of the review, in bytes, with the time of
the generation in a debug build:

| Program | Today | Shared | Time |
|---|---:|---:|---:|
| `1 + 2` | 301,121 | 4,968 | 177 to 8 ms |
| `[1, 2, 3]` | 301,676 | 5,750 | 179 to 9 ms |
| `list.map` | 302,422 | 7,071 | 181 to 10 ms |
| `echo 1` | 260,056 | 4,354 | 145 to 7 ms |
| A dict | 310,561 | 34,436 | 184 to 35 ms |
| A record with an `Int` | 303,205 | 77,371 | 179 to 12 ms |
| `int.to_string(10)` | 300,951 | 73,556 | 178 to 8 ms |

The first program grows once, from 259 to 302 kB. With stubs in the place of the
shared functions, which print nothing, an input took 0.12 MiB on WAMR.

## Options

- **Import the Rust and the memory**, as step 2 of 009 says. It takes the data
  and few functions out of each program, and leaves the 819 functions of Gleam,
  so the CPU stays nearly the same. Not chosen for the terminal.
- **Import the functions that print.** A program of a session imports from the
  first one the functions of a list, and does not generate them. Chosen: it cuts
  both the CPU and the memory, and each program keeps its own linear memory, as
  a shared function runs in the instance that has it.
- **Import every function of the libraries that an earlier program has.** It
  would share `list.map` at `Int` too. The programs would have to export
  everything, and the specializations of a function by the code of its arguments
  have names that depend on the order of the generation. Not chosen: the list
  gives nearly all.
- **Unload a program that publishes nothing.** No later program can reach it. It
  halved the memory of today, but WAMR refuses to end an instance that is linked
  to others before the first one (`wasm_runtime_deinstantiate`), and the
  prototype called an internal function. It needs a function in the WAMR fork,
  and a proof that no live object of the heap has a type of the module. Left to a
  decision of the user, after this plan.
- **Compute a `let` in one program and print it in another**, so that the one
  that stays is small. Not chosen: with the functions shared there is little to
  split.

## The change in the compiler

**This changes the Gleam compiler**, in the fork, branch `sgleam-wasm`. It names
nothing of sgleam. Today `Session` has `tag: FailureTag`, `Defined` in the first
program and `Imported` in the others. The tag and the functions always go
together, and only a later program has computed values to read:

```rust
pub struct Session<'a> {
    pub place: Place<'a>,
    /// Public functions that the first program exports and the others import.
    /// The list and the config are the same in every program. A function runs
    /// in the first program, with its global, its arena and its random numbers,
    /// and takes no address of the linear memory.
    pub shared: &'a [WasmFunction],
    pub computes: Option<&'a Once>,
}

pub enum Place<'a> {
    /// It has the tag of a failure, and exports it.
    First,
    /// `computed` has the functions that earlier programs computed.
    Later { computed: &'a [Once] },
}
```

- A shared function has a body in Gleam and no type variables. Another one is an
  error that names it, and so is a function that is twice in `shared`, or in
  `shared` and in `computes`.
- The modules of the shared functions are part of the program, as those of the
  hooks are, also when `main` does not import them.
- The first program generates and exports every shared function before the
  function of the constants, beside `generate_computed_value`. The export is
  `module.function`, as in `Once::name`. The name in the wasm can not be used, as
  it has no module for a function of the main one.
- The import goes in `Generator::function`, beside `function_computed_once`,
  which the names, the hooks, the closures and the constants reach. And
  `specialized_callee` leaves a shared function alone, or the program would have
  a copy specialized by the code of its argument.
- A session with `stack_overflow = "fail"` is an error, as each program counts
  its own depth and a catch in one does not restore that of another.
- The types agree because equal recursive groups are the same type (fork
  `eaf36dc6a`), which the values of `Once` count on already.

## The change in sgleam

- `engine/src/webassembly/repl.rs` gives the list, all of
  `sgleam/internal/repl`: `print`, `show`, `run`, and what `print_value` calls,
  `print_text`.
  `HOOKS` is the main module of the first program, and the session publishes its
  exports.
- `start` receives `fn() -> a`, so it stays in each program and only calls the new
  `run(main: fn() -> Nil) -> Nil`, which has the catch and the report.
- `print_value` keeps only `string.inspect(value)`, in a closure that it gives to
  `print_text`, which has no type variables and is `@internal`.
- **The names outlive a program.** They are in `gleam/wasm/global`, which is of
  an instance, and the first one lives as long as the session. A print that
  overflows or that a Ctrl-C stops would leave them to the next input, so `run`
  clears them before it calls `main`.
- **`repl_config` has no function for `assert`.** No test runs in the REPL, so
  `run_assert` only calls the assertion, and it brings the report to each program
  with an `assert`, of 288 kB with the other functions shared. Without it nine
  inputs with asserts printed what `sgleam repl` prints.
- **`call_sites.rs`** takes a call of another program for one that the program
  computes. A direct call of an imported function reaches `Callee::Foreign` too.
- srepl links and checks the type of an exported function already, and its
  functions of the host read the memory of the instance that calls them.

A trap in a shared function, by an overflow or a Ctrl-C, leaves a little of the
arena and of the Rust stack of the first program taken, as nothing resets them.
Today they go with the program. The first program exports nothing to reset them,
and a test runs 1,000 overflows in `show` to see that the session goes on. If it
does not, `run` resets them as `stack_overflow_try` does.

## The address space

When a program calls a function of another, WAMR gives the instance of the
callee an `ExecEnv` of its own, with a stack of the size of `start_stack`, 64 MiB
in sgleam, and uses only two fields of it
(`wasm_runtime_get_exec_env_singleton`, in `wasm_interp_fast.c`). Today it happens
to a program whose closure a later input calls. With `run` shared it happens to
every program, as `run` calls its `main`. In 300 programs the address space went
from 1.3 to 20.5 GiB, and the resident memory grew 1 MiB in all. So 1,000 inputs
reserve 64 GiB that nothing touches, which only a limit such as `ulimit -v`, or a
kernel with strict overcommit, refuses.

The plan accepts it, and step 6 records it. The fix is in WAMR, as is the unload,
and the two can go together: a call between instances that takes the two fields
without the stack.

## The data of `builtins-wasm`

A program that shows a record with a number, or that calls `int.to_string`,
`float.to_string` or `string.length`, still has the 67 kB. Step 4 takes them out
of the programs that only use an `Int`:

- `_i64_to_str` reads a table of 200 bytes with the digits. A loop that divides
  by 10 needs no data, and is smaller.
- `int_to_string` is another function, which allocates, and the path of a failed
  allocation brings the panic of Rust with its data. It is made from
  `_i64_to_str`, without the allocator. The time of `int.to_string` is measured
  before and after.

The floats and the graphemes keep the data. To take out only a part, `link.rs`
would need the symbols of the object files, as the code has the address of a
table and not its size. It goes to `PENDING.md`.

## The copies of the module

- The `Vec` of `relink` grows by doubling: 222 kB of capacity for 189 kB. srepl
  gives back what it does not use.
- `Programs` of sgleam keeps the module to read the calls at the first stack
  overflow, and srepl keeps nearly the same bytes for WAMR, and the names. With
  programs of a fiftieth of the size these copies weigh little, so step 5
  measures again, and changes only what is still over 10% of an input.

## Steps

1. In the fork, `Place` and `shared`, with the header of `session.rs` and tests in
   `tests/session.rs`: a function shared by two programs, one that prints from
   the memory of the first, one with a closure of the later program as its
   argument, one used as a value, a failure that crosses in each direction, a
   first `main` that does not import the module, and each error.
2. In sgleam, `run`, `print_value` in two parts, and no function for `assert`,
   with no change in what the REPL prints.
3. In sgleam, the list of functions and `call_sites.rs`. The CLI tests compare
   each session with QuickJS already (`make test-wamr`). The new ones run on
   `wasm-repl` alone where the two print another trace: a stack overflow inside
   `show`, and then `string.inspect(c.red)` after `import sgleam/color as c`,
   which gives `"color.red"`; a Ctrl-C while a shared function prints, and
   another input; a failure in a closure of an earlier input; 1,000 overflows;
   and a program of `1 + 2` with at most 10 kB.
4. The data of `builtins-wasm`, with a limit for a record with an `Int`.
5. The copies of the module, after a new measurement of the heap.
6. The table of "A long session of the REPL" again, with 1,000 inputs, some with
   an image and a record, and with the address space. `PENDING.md` and step 2 of
   009 say what is left of it for the page.

The aim is at most 0.2 MiB and 12 ms of CPU for each input of the session above,
at the same load.

## Left out

- The unload of a program that publishes nothing, and a call between instances
  without a stack, with the changes in WAMR.
- The page: it uses the same programs, and gets the change with step 7 of 009. The
  linear memory that they would share stays in step 2 of 009.

## What landed

- In the fork, `Place`, `Session::shared` and `Session::exports`, and the text of
  an `Int` without the data of `builtins-wasm` (`d1ac412e2` to `1b0eb2d9c`). **They
  change the Gleam compiler**, for any session of programs.
- In sgleam, the first program of a session has the functions of `SHARED`
  (`engine/src/webassembly/repl.rs`), and the others import them.
- The 1,000 overflows run in a test behind `--ignored`, as they take about
  3 minutes in a debug build.
- Nothing changed in srepl. After step 4 an input takes 58 kB of the heap, where
  it took 809 KiB, without the stacks of the calls between instances. A copy of the
  module has about 5 kB, under the 10% of step 5.

The programs, in bytes:

| Program | Before | After |
|---|---:|---:|
| `1 + 2` | 301,121 | 4,958 |
| `[1, 2, 3]` | 301,676 | 5,737 |
| `list.map` | 302,422 | 7,054 |
| A record with an `Int` | 303,205 | 8,240 |
| `int.to_string(10)` | 300,951 | 5,660 |

Sessions of 1,000 inputs on 2026-12-28, in release builds, before and after at
the same time with a load of about 45. The first has a `let` of a list, a use of it, a
function and a call, and the second a record, `int.to_string`, an image and an
update of the record. The CPU is of the process, for each input:

| | Lists, before | Lists, after | Records and images, before | After |
|---|---:|---:|---:|---:|
| Resident, after 10 | 88 MiB | 79 MiB | 91 MiB | 77 MiB |
| Resident, after 1,000 | 1,037 MiB | 167 MiB | 1,311 MiB | 255 MiB |
| CPU, inputs 11 to 100 | 32 ms | 4 ms | 41 ms | 7 ms |
| CPU, inputs 961 to 1,000 | 25 ms | 5 ms | 32 ms | 8 ms |
| Address space, after 1,000 | 2.8 GiB | 49.5 GiB | 3.4 GiB | 65.4 GiB |

An input leaves 0.09 MiB in the first and 0.18 MiB in the second.

Left out, and in `PENDING.md`: the two changes in WAMR, the arena after a print
that stops, the line that a stack overflow can leave out, which the review found,
and the data of `builtins-wasm` for the floats and the graphemes.
