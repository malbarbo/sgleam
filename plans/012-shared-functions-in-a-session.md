# The programs of a session share the functions that print

Status: draft

A session of `sgleam wasm-repl` keeps about 1 MiB for each input and spends
about 30 ms of CPU on it. `plans/009-wasm-browser-repl.md` has step 2 for the
memory: a mode where a program imports the Rust of the runtime
(`builtins-wasm`) and its linear memory. This plan measured where the memory
goes, and takes the place of that step.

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

"No hooks" is the limit of what sharing them can give: the programs of this plan
have a few imports more.

## Options

- **Import the Rust and the memory**, as step 2 of 009 says. It takes the data
  and few functions out of each program, and leaves the 819 functions of Gleam,
  so the CPU stays nearly the same. It also makes `link.rs` import, and the
  programs share one memory. Not chosen.
- **Import the functions that print.** A program of a session imports from the
  first one the functions of a list, and does not generate them. Chosen: it is
  the largest cut of the CPU and as large as any single one of the memory, and
  each program keeps its own memory, as the functions that it imports run in the
  instance that has them.
- **Import every function of the libraries that an earlier program has.** It
  would share `list.map` at `Int` too. The programs would have to export
  everything, and the specializations of a function by the code of its arguments
  have names that depend on the order of the generation. Not chosen: a list gives
  nearly all, by the measurement.
- **Unload a program that publishes nothing.** No later program can reach it. It
  halves what is left, but WAMR refuses to end an instance that is linked to
  others before the first one (`wasm_runtime_deinstantiate`). The prototype
  called an internal function. It needs a function in the WAMR fork, and a proof
  that no live object of the heap has a type of the module. Left to a decision
  of the user, after this plan.
- **Compute a `let` in one program and print it in another**, so that the one
  that stays is small. It gives nothing alone, as the program whose `main` does
  nothing already has nearly everything, and with the functions shared there is
  little to split. Not chosen.

## The change in the compiler

**This changes the Gleam compiler**, in the fork, branch `sgleam-wasm`. It names
nothing of sgleam. Today `Session` has `tag: FailureTag`, `Defined` in the first
program and `Imported` in the others. It becomes one type that says the place of
the program, as the tag and the functions always go together:

```rust
/// What the programs of a session share. The first one has it and exports it,
/// and the others import it from the module `repl`.
pub struct Session<'a> {
    pub place: Place,
    /// Public functions, of modules that do not change in the session.
    pub shared: &'a [WasmFunction],
    pub computes: Option<&'a Once>,
    pub computed: &'a [Once],
}

pub enum Place {
    First,
    Later,
}
```

- A shared function has no type variables, and an implementation in Gleam or in
  `builtins`. Another one is an error that names it, as for the other hooks. The
  function of `start` is `fn(fn() -> a) -> Nil`, so it is shared at the type
  that the `main` of the session has, `Nil`: a variable of a shared function is
  bound to `Nil`, and a use at another type generates the function as today.
- The first program generates and exports every shared function, also those that
  it does not call, with the name `module.function`, as `Once::name` has it.
- In the others, `function_named` and what `static_callee` and
  `specialized_callee` reach give the import in the place of the code. A shared
  function is not specialized by the code of its arguments, or the program would
  have a copy of it.
- The types agree because equal recursive groups are the same type (fork
  `eaf36dc6a`), which the values of `Once` count on already. The types of the
  shared functions are `String`, `Int`, `Option(String)`, `Dynamic`, `Nil`, the
  names of `print_value` and closures.

## The change in sgleam

- `engine/src/webassembly/repl.rs` gives the list: `print`, `show`, `start` and
  what `print_value` calls, of `sgleam/internal/repl`. The program of `HOOKS`
  exports them, and the session publishes them.
- `print_value` is generic. It keeps only `string.inspect(value)`, and the rest
  goes to functions with no type variables, which are shared. `set_names` has to
  be one of them: it writes to `gleam/wasm/global`, which is of each program,
  and `show`, which reads the names, runs in the first one.
- The first program stays for the whole session, as today, and its lines and
  names serve the frames of a stack overflow in a shared function.
- `srepl` reads the names of the exports as it does those of `Once`. No change.

## The data of `builtins-wasm`

A program that writes an `Int` still has the 67 kB. Step 4 takes them out, by the
first of these that works:

1. `_i64_to_str` without the table: a loop that divides by 10. It changes only
   `builtins-wasm`, and the time of `int.to_string` is measured before and after.
2. `link.rs` keeps only the part of the data that the functions reach. The code
   has the address of a table and not its size, so it needs the symbols of the
   object files.

## The copies of the module

- srepl gives `relink` the capacity of the module at the start.
- `Programs` of sgleam keeps the module to read the calls at the first stack
  overflow, and srepl keeps nearly the same bytes for WAMR. With programs of a
  tenth of the size the copies weigh a tenth, so step 5 measures again, and
  changes only what is still over 10% of an input.

## Steps

1. In the fork, `Place` and `shared`, with tests in `tests/session.rs`: a
   function shared by two programs, one that prints from the memory of the first,
   one with a closure of the later program as its argument, one whose failure the
   later program catches, a use at another type, and each error.
2. In sgleam, `print_value` in two parts, with no change in what it prints.
3. In sgleam, the list of functions. The CLI tests compare each session with
   QuickJS already (`make test-wamr`), and the new tests are a stack overflow
   inside `show`, the names of `import sgleam/color as c`, and a test that fails
   when a program of `1 + 2` passes 60 kB.
4. The data of `builtins-wasm`. The limit of the test goes down to what the
   programs then have.
5. The copies of the module, after a new measurement of the heap.
6. The table of "A long session of the REPL" again, with 1,000 inputs. Step 2 of
   009 says that this plan took its place, and `PENDING.md` keeps what is left.

The aim is at most 0.4 MiB and 15 ms of CPU for each input at the same load.

## Left out

- The unload of a program that publishes nothing, with the change in WAMR.
- The page: it uses the same programs, and gets the change with step 7 of 009.
