# The REPL on WebAssembly, on srepl, in the terminal

Status: done on 2026-12-27, from c3320eef7 to c1db123fd. Three subagents checked the draft on 2026-12-27, against the
code and with experiments:

- One checked the compiler. Because of it every constructor counts as
  constructed in a session, a recursive group has one member for each type of
  Gleam, a program imports each name once, `run` always catches a failure, and
  the engine keeps the modules of the runtime between inputs.
- One checked srepl and wasmtime, with a copy of srepl that ran cells and real
  programs. Because of it there is an interface for the functions of the host,
  the sections on the collector and on a long session, and the lines of a stack
  overflow by the name of the module.
- One checked the REPL of sgleam and what the student sees. Because of it there
  are the printer chosen by the type, the place of an error, and the sections
  on the engine, the command and the tests.

The author read the result again, and ran or read again the unreachable
functions of a constructor, the output before a type error, and a generic `fn`
in a `let` that works at two types on QuickJS. After the review the
user kept the flow of one item at a time, and chose to generate a `let` of an
open type with each use. The user approved the plan on 2026-12-27.

On the same day, after steps 1 to 3, the user chose to have the REPL on WAMR
alone, with no version for wasmtime. The author then wrote again the runtime,
the runner, the collector, the long session, steps 4, 5, 8 and 10 and the
dependencies, after experiments in a copy of srepl. The reviews above are of the
version for wasmtime.

A subagent checked those sections on the same day, against the code of srepl,
sgleam and WAMR, with programs in copies of srepl and of sgleam. Because of it
there are the lock of the registration, the hook of the thread manager, the
clear of `env.wasm_try` by its `ExecEnv`, the option for the stack of an
instantiation, the one that leaves the WASI of WAMR out, and what `CallSites`
needs of the frames.

A REPL of sgleam that compiles each input to WebAssembly and runs it with
[srepl](https://github.com/malbarbo/srepl), in the native binary, on the
interpreter of WAMR.
It is a command of its own, `sgleam wasm-repl`, and the REPL on QuickJS stays
the default. The browser comes in a later plan, with the same compiler, the
same code of the REPL and the runtime `Host` of srepl.

## Why the terminal first

`plans/done/009-wasm-browser-repl.md` puts the browser first, and its steps 6 and 7
have the REPL there. The user chose on 2026-12-27 to start in the terminal. The
hard part, one module per input that reaches the values of the earlier ones, is
the same on both, and in the terminal the tests of the REPL that exist run it
without a page. The decision of 009 that the native binary waits still holds
for the default REPL: this plan measures an entry, which is what that decision
waits for, and does not change the default.

## Where it stands

Read in the code on 2026-12-27.

**srepl** has what runs the cells. `Session<R>` links a cell to the names that
the earlier ones published, runs its `run`, and publishes its names when `run`
returns. `Wamr` is its runtime on WAMR, and gives a cell the WASI of WAMR,
`env.check_interrupt` and `env.wasm_try`, and nothing else. An export that a
cell publishes can be a function, a global, a memory, a table or a tag. The
contract in `session.rs` has the cells share one linear memory, and nothing in
the code asks for it. A `Session` gives no access to its runtime.

**The REPL of sgleam** (`engine/src/repl.rs`) already gives each input a module
of its own, `replN`, which the later ones import
(`docs/repl-redefinition.md`). It writes no type as text. A `let` goes into a
function `repl_vals`, which computes a tuple once through `repl_memo` of the
JavaScript FFI, and a companion module has one function per name that reads the
tuple. `Repl<E: Engine>` asks two things of its engine to run an input:
`run_main` and `has_var`. It keeps the interfaces of the earlier modules, and
not the modules.

**The compiler** (the branch `sgleam-wasm` of the fork) generates a whole
program from a module and every module it imports, with the generic functions
at each type they are used. Between two programs of today nothing passes:

- No function or global of another instance can be imported with a GC type. A
  function of the environment takes and returns only numbers, `Bool`, `String`
  and `Nil` (`environment.rs`).
- The tag of the exception of a `panic` is of the module (`failure_tag`, in
  `panic.rs`). A closure of an earlier input that fails throws the tag of its
  own module, and the `failure.catch` of a later one lets it go by. The user
  would see an uncaught exception, and a failed `assert` would stop the tests.
- `rec_group_from` (`wasm_types.rs`) puts in a group the types that refer to
  one created after them, or to a type already moved, in the order of their
  creation. The members and the order depend on the program, and two groups
  that differ are other types to wasm.
- A function whose type still has a variable is compiled at the types of its
  uses, but a value exists once. `let xs = []` has no single type.
- The equality, the hash, the text and the `view` of a constructor have the
  body `unreachable` until the program constructs a value of it
  (`function_generated_when_constructed`, in `constructors.rs`). A value of
  another program breaks that: `==` of two values that another module made traps
  with `unreachable`, and so does a closure that compares a variant that only
  its caller makes.
- A program can import a function of WASI twice, one for the Gleam library and
  one for builtins-wasm: `sgleam wasm` of a small file imports `fd_write` and
  `proc_exit` twice. srepl refuses a cell that does it.

**The runner** (`engine/src/webassembly/`) gives a program its own WASI, which
knows the frames of a world and the streams, the functions of the module
`sgleam`, and a `wasm_try` that reads the section `gleam.lines` of the one
program it runs.

The cost of an entry is not known. `sgleam wasm` of a program of one line takes
0.29 s in all in the release build that was at hand, against 0.17 s of `sgleam
check`, on a machine with a load of about 50. The difference has the generation
of the program, the compilation by wasmtime and the run, and also what differs
in the start. The module of such a program has 239 kB and 756 functions, most of
them of the hooks and of what they import. `wasmtime compile` of it takes 0.10 s,
and 0.21 s of CPU, on 20 cores with a load of about 60. So the compilation by
wasmtime can be most of the cost, and what makes it smaller is a smaller
program. With a load of 45 to 80, the compilation of `echo 1 + 2` had medians
of 55 to 156 ms, and that of a program with an image, of 327 kB, 147 to 204 ms.
The limit of step 1 is then at risk for an image.

### The cost of an entry

Step 1, on 2026-12-27, in a release build, on 20 cores with a load of 44 to 54.
Each run has 25 entries, and each entry is two modules, as "The printer" says.
The times are the medians, in ms, of each run:

| Entry | Program | Check | Generate | wasmtime | Total | CPU |
|---|---:|---:|---:|---:|---:|---:|
| `1 + 2` | 233 kB | 1 | 41 to 42 | 104 to 112 | 152 to 154 | 252 to 272 |
| an image | 261 kB | 1 | 39 to 67 | 70 to 161 | 107 to 233 | 281 to 306 |
| a use of 100 groups of definitions | 237 kB | 1 | 49 to 50 | 105 | 162 to 163 | 269 to 274 |

The image ran five times, with totals of 107, 135, 173, 211 and 233 ms, so two
runs are over the 200 ms. The CPU time is steady, and the load moves the rest:
the fastest entries took 89 to 162 ms. The instantiation and the run are not in
these times. An entry on QuickJS takes 21 to 22 ms, with 21 to 22 of CPU, and has
the run. The size of the session does not matter, since a program has only what
it reaches. The `1 + 2` program has 721 functions, nearly all of the hooks and
of the runtime.

The user accepted this time on 2026-12-27, and said that sgleam will probably
run on WAMR alone and drop wasmtime. WAMR interprets a program and does not
compile it to machine code, so the column of wasmtime does not hold there. Steps
2 and 3 are the same for both engines. With the numbers below, the user chose on
the same day to have the REPL on WAMR alone.

The same programs on WAMR, on 2026-12-27, before step 4, in a release build with
a load of 53 to 57. "Run" is `run_with` of the runner of `sgleam wasm`, from the
bytes to the end of the program, so on wasmtime it has the compilation. The
times are the medians of two runs with 25 entries each, in ms:

| Entry | Generate, wasmtime | Run, wasmtime | Total, wasmtime | Generate, WAMR | Run, WAMR | Total, WAMR | CPU, WAMR |
|---|---:|---:|---:|---:|---:|---:|---:|
| `1 + 2` | 36, 66 | 104, 168 | 141, 223 | 32, 35 | 2.0, 2.1 | 34, 38 | 34, 37 |
| an image | 43, 84 | 107, 178 | 156, 259 | 42, 48 | 2.8, 2.9 | 45, 51 | 45, 46 |
| a use of 100 groups of definitions | 36, 40 | 95, 105 | 132, 145 | 49, 57 | 3.2, 5.1 | 52, 63 | 34, 41 |

The generation does not depend on the engine, so its differences are the load of
the machine. On WAMR it is nearly the whole entry. An entry on QuickJS took 21 to
24 ms in the same minute. These programs are not of a `Session`, which generates
the functions of every constructor.

## The design

### What crosses between two inputs

Only the values of the `let`s cross. A function, a type or a constant of an
earlier input is compiled again, from its typed module, into the program of
each input that reaches it. That is the decision of 009, and it is what the
backend already does with every import. The result is the same as with one copy,
since a module of Gleam has no state, and a generic function works at a new
type. Two things are not the same:

- A function compared with `==`. Each program has its own closure of a function
  of a module, and `==` of functions is `ref.eq`. After `let f = int.add`,
  `f == int.add` is `True` on QuickJS and `False` in a later input here. The
  user accepted the difference on 2026-12-27, since the way out, to publish the
  closure of each function used as a value, adds a kind of name to the session
  for something rare in the code of a student.
- `gleam/wasm/global`, whose value is of each program. In `lib/sgleam` only
  `sgleam/internal/tests` uses it, for the test that is running, and no test
  runs in the REPL.

A value that crosses is an object of the GC or a number, and never an address of
the linear memory: the strings, the bit arrays, the dicts and the captures of
the closures are all of the GC. A closure runs in the instance that made it,
with the memory, the strings and the constants of that instance. A `Dynamic`
takes with it the table of functions of its type, and two tables of one type
are compared by the name of the type.

The session keeps the typed `Module` of each input, since the program needs it,
and not only its interface. "The REPL and its engine" says where.

### The function that is computed once

The source that the REPL writes for a `let` stays as it is, without the call of
`repl_memo`: `repl_vals` is a public function without arguments that returns the
tuple. The compiler gets, with the module, two lists of functions of this kind:

- the one that this program **computes**. The first call evaluates its body and
  keeps the value in a mutable global, which starts null and is exported. The
  next calls read the global. A failure in the body leaves it null.
- those that earlier programs computed. The program **reads** each from an
  imported global, with the module `repl` and the name of `Once::name`, and
  does not compile the body.

The type of the global is the one of the result of the function, so nothing has
to write a type as text, and `lib/sgleam` declares no external. An imported
global is declared only when the program reaches the function.

Null says that the value is missing, so the result has to be a reference that is
never null. A number, an enum and a union with a variant without fields are not:
the compiler refuses such a function with an error. A tuple always is, also
`#(Nil)`, which is a struct without fields, and `repl_vals` returns a tuple.

This is the interface that the fork gains, as a parameter of
`webassembly::module` and not of `gleam.toml`:

```rust
/// How a program is linked to the programs that ran before it in the same
/// session.
pub struct Session<'a> {
    /// The function that this program computes, if any, whose value it exports.
    pub computes: Option<&'a Once>,
    /// The functions that earlier programs computed.
    pub computed: &'a [Once],
    /// Whether the program defines the tag of a failure or imports it.
    pub tag: FailureTag,
}

pub enum FailureTag {
    Defined,
    Imported,
}

/// A function without arguments whose value is computed once in a session. When
/// its type has variables, only the value with the variables left open is.
pub struct Once {
    pub module: EcoString,
    pub function: EcoString,
}

impl Once {
    /// The name of the export, and of the import in the module `repl`:
    /// `<module>.<function>`.
    pub fn name(&self) -> EcoString;
}
```

A program that reaches a generic function of either list at another type compiles
its body for that type, as it does with any generic function. "A value whose
type has a variable" uses this.

The engine calls `webassembly::module`, which is public and gives the bytes, and
not `WebAssembly::programs`. That one, in each call, parses and checks the
modules of the runtime (`runtime_modules`, about 4,000 lines of Gleam) and finds
the lines of every module of the library. The engine makes both once and keeps
them for the session. builtins-wasm is already parsed only once in a process.

The interface names no REPL of sgleam, so that another host can use it. A module
without a `Session` is generated as today, byte by byte.

### The entry point

With a `Session`, the program exports `run`, `[] -> []`, in the place of
`_start`, with the same content: it calls the function of `start` with `main`,
and so prints a failure as `sgleam wasm` does. A failure exits with 1, which
srepl gives back as `Why::Exit(1)`. The input failed, its names are not
published, and the session goes on.

`_start` catches a failure only when the program itself can fail. `run` always
catches it, since a closure of an earlier program can fail in a program that has
no `panic`.

`run`, the value of `computes`, the tag, and the memory that WASI needs are all
that the program exports. Today every public function, constant and enum value
of the main module is exported, and so compiled. A function with the name `run`
would collide, and a generic one without arguments, like `repl_vals`, would be
compiled a second time with its variables as `Nil`.

The program imports each name once: the function of WASI that the library
declares and the one that builtins-wasm imports become one import.

The start section of the module creates the strings and the constants, as today.
It calls no WASI.

### The tag of a failure

The first program of a session that needs the tag defines and exports it, and
the later ones import it, as the name `failure` of the module `repl`. The REPL
runs a first cell that publishes it, compiled from an empty `main`, so that no
input has to know whether it is the first. The field `tag` of `Session` says
which of the two a program does. A program that defines the tag exports it also
when it has no `panic`. With a `Session`, `failure = "exception"` is required.

The hooks need nothing new. `assert` is for the modules of the package of the
root, and `echo` for every module that the hooks do not import, so a module of
an earlier input is compiled with the same hooks in every program.

### The types

A recursive group is exactly a strongly connected component of the graph of the
types, and its members are in the order of their qualified names, with the
arguments. A type that only refers to a component stays out of it. This changes
the bytes of every program with a recursive type, and not what it does.

The component is of the types of Gleam, and not of the types of wasm, since
today the order of creation also decides which types of wasm are one:

- walrus joins two structs with the same fields, but not one that has a reserved
  id. With `type A { A(b: B, c: C) }`, `type B { B(f: fn() -> A) }` and
  `type C { C(f: fn() -> A) }`, a program that starts from `A` has a group of
  four types, where `B` and `C` are one, and one that starts from `B` has five.
  An `A` of one does not enter the other. So each type of Gleam in a component
  is a member of its own, also when two have the same fields.
- Two function types with the same signature in wasm, such as `fn(A) -> Bool`
  and `fn(A) -> Nil`, share the closure type, with the name of the first
  (`closure_with_signature`). In a component each has its own.

The name of a member is stable when it comes from the type of Gleam: the
qualified name with each type of the runtime in the place of the one that it
represents, so that a function that crosses to the runtime keeps its type. The
name of the struct in wasm is not stable, since the printed name of a type
depends on the imports of the main module. A closure type gives two members, the
struct and then its code. The struct of a union takes the name of its type. A
variant, the environment of a closure and the box of a `Dynamic` are never in a
component, as no field has one of them for its type.

Outside a component a type is alone in its group (a closure and its code are
two), and wasm compares it by its structure, with the supertype and whether it
is final. All of these come from the type of Gleam, the null of a union too. The
dead code elimination of walrus keeps or removes a whole group, so it does not
change one.

A test compiles two programs that create the same types in another order and
compares the groups, with the types above, two function types of one signature,
and a type that refers to a component from outside. The engine test links them.

### The constructors

With a `Session`, every constructor counts as constructed, so the equality, the
hash, the text and the `view` of a type always have their bodies. It has to be
so in the program that makes a value and in the one that reads it, since a
closure of an earlier program can receive a variant that only a later one makes.

The rule of today exists for a type that contains itself at a larger type, such
as `type T(a) { T(a, List(T(#(a, a)))) }`, whose equality needs the one of a
type without end. In a `Session`, `==` or the print of such a value is the error
`TypeTooLarge`.

### What stays in the instance of a program

The arena, the stack pointer of builtins-wasm and the depth of the calls are of
each instance. When `failure.catch` or `failure.isolate` of a later program
stops a closure of an earlier one, they go back only in the later one. A Ctrl-C
or a stack overflow that ends an input leaves them too, in every instance that
was running. What is left is the memory of the calls that did not end, and no
value of Gleam is there, so the next call of the closure works, with less room.
The stack of builtins-wasm has 1 MiB. A test runs a closure of an earlier input
until the stack overflow 1,000 times and then prints with it.

### A value whose type has a variable

A `let` whose type is still open, such as `let xs = []`, `let n = None` or
`let id = fn(x) { x }`, is generated with each use (decided by the user on
2026-12-27, in the place of the rule of 009, where the first use fixed the
type). `xs` then works as a `List(Int)` in one input and as a `List(String)` in
the next, and a generic function can use it, as on QuickJS. A `let` with a
closed type is computed once, and only its value crosses.

Nothing looks for the uses. `repl_vals` is a generic function, so the backend
compiles its body in each program, at each type that the program reaches:

- The input of the `let` computes the value with the variables open, as `Never`,
  prints it and publishes it. A later use that leaves them open, such as `xs`
  alone, reads that value.
- A use at a type evaluates the expression again, in the program of the use.
- In `let #(n, xs) = #(1, [])` the function of `n` reaches the tuple with the
  variables open, so `n` is read, and only `xs` is evaluated again.

Written by hand as functions, with the program of `sgleam wasm`, a `[]` used in a
generic function at two types and a `fn(x) { x }` at two types ran on
2026-12-27.

The evaluation again must not show:

- An `echo` would print once more, also one in a function that the expression
  calls. The function of each name of an open `let` calls `repl_vals` through
  `quiet`, of `sgleam/internal/repl`, which tells the host to drop what `echo`
  prints until it returns. The engine clears that before each program, for one
  that a trap or a Ctrl-C ended.
- The rest of what the student has is pure, but for the random functions of the
  stdlib. After `let t = #(int.random(100), [])`, a use of `t` at a type gives
  another number. The user accepted it, and an annotation that closes the type
  avoids it.
- A long computation runs again in each input that uses the value at a type.

### One item at a time

The REPLs keep the flow of today (decided by the user on 2026-12-27): the
imports of an input go in first, then its definitions, and then each statement
compiles and runs before the next one compiles. `echo "a" 1 + "a"` prints `a`
and then the type error, and what ran or went in before the error stays. The
commit `31bdf29ff` has the reason: the output is on the screen, so undoing the
bindings makes the two disagree. OCaml does the same, and it is `p; q` as `p`
and then `q`.

Decision 6 of `plans/done/001-first-version.md` of srepl, that an input is
compiled whole before any of it runs, does not hold for sgleam. srepl does not
ask for it: the engine calls `Session::run` with the cells of one item.

### What srepl gains

srepl builds the only WAMR of the binary. `engine/wamr/` of sgleam builds another
one today, with other options, and the two libraries have the same C symbols, so
a binary can not have both. The build of srepl gains the thread manager
(`WAMR_BUILD_THREAD_MGR`), without which a loop does not see a Ctrl-C, since a
program of Gleam does not call `env.check_interrupt`. `engine/wamr/` goes away.

With the thread manager, `thread_manager.c` calls
`wasm_interp_create_call_stack` each time an exception is set, also on the
thread that stops the code, which would read the frames while the code changes
them. So `wamr/CMakeLists.txt` of srepl points that call to a function that does
nothing, as the one of `engine/wamr/` does. On 2026-12-27 a stack overflow took
102 to 107 ms without it and left 70 MiB with the instance, and 54 to 56 ms with
it.

`Wamr` becomes generic over the state of the language, with this interface:

```rust
pub struct Wamr<T: 'static = ()> { /* ... */ }

impl<T: 'static> Wamr<T> {
    /// A runtime whose cells have `functions`, before the ones of srepl and of
    /// WASI. `overflow` gets each stack overflow that `env.wasm_try` catches.
    pub fn with_host(
        state: T,
        options: Options,
        functions: Vec<HostFunction<T>>,
        overflow: impl Fn(&mut T, &Trap) -> Result<(), Exit> + 'static,
    ) -> Result<Wamr<T>, StartError>;
    pub fn state_mut(&mut self) -> RefMut<'_, T>;
    /// A function that stops the code that runs, from any thread.
    pub fn stopper(&self) -> impl Fn() + Send + Sync + 'static;
}

impl<T> HostFunction<T> {
    /// `f` takes the memory of the cell that imports it, the state and a tuple
    /// of numbers. An `Err` ends the cell, as `Why::Exit`.
    pub fn new<P: Params, R: HostResult>(
        module: impl Into<String>,
        name: impl Into<String>,
        f: impl Fn(&mut [u8], &mut T, P) -> Result<R, Exit> + 'static,
    ) -> HostFunction<T>;
}

pub struct Exit(pub i32);

impl<R: Runtime> Session<R> {
    pub fn runtime_mut(&mut self) -> &mut R;
}
```

- **The functions are of a runtime, and WAMR registers names for the process.**
  srepl already writes the import section of a cell again, so it can give each
  module of the host a name of each runtime. A function has no C signature of
  its own: WAMR passes the arguments in an array
  (`wasm_runtime_register_natives_raw`), and an attachment says which function
  it is. So the `unsafe` code stays in srepl, in the file that has it. A
  function sees the instance that imports it, and the memory of that one, also
  when a later cell calls it by a reference or through a closure.
- **The registration has a lock and an end.** The list of the names in WAMR has
  no lock, and each load reads it. So a lock of srepl, one for the process,
  covers the registration, its end, `wasm_runtime_is_import_func_linked` and the
  load of a module. WAMR keeps pointers to the names and to the attachments, so
  a `Wamr` that goes takes its names out after its modules, and frees them then.
- **srepl looks for each import of the host in its own list, and checks its
  type**, as `check_program` of sgleam does. For a function without a signature
  WAMR checks no type, and `wasm_runtime_is_import_func_linked` also takes `_f`
  for `f`.
- **`Options` can leave the WASI of WAMR out**, and sgleam does it. With it, an
  external of the user such as `fd_close` would link to a function that sgleam
  does not provide, where today it is an error. `proc_exit` is of srepl and
  stays.
- **`Options` gains the stack of an instantiation**, where the start section
  runs. It has 64 KiB in srepl and 64 MiB in `sgleam wasm`, and the start of a
  program of Gleam creates each constant in one frame. On 2026-12-27 a constant
  with a list of 5,000 numbers was a stack overflow with 64 KiB, and one of
  20,000 with 256 KiB, but not with 1 MiB. sgleam gives 64 MiB. An instance
  whose closure another one calls keeps a stack of that size, and only its
  address space: 1,000 of them took 64 GiB, and 17 MiB resident.
- **`env.wasm_try` stays the one of srepl**, and `with_host` gains a function
  that gets the state and the `Trap` of each stack overflow that it catches, for
  `sgleam.stack_overflow`. Its `Err` ends the cell, since a `gleam.lines` that
  can not be read ends the program today.
- **`env.wasm_try` clears the stack overflow by its `ExecEnv`**, with
  `wasm_cluster_set_exception` and no text. `wasm_runtime_clear_exception` looks
  for an `ExecEnv` of the instance, and with the thread manager it can find the
  one that WAMR keeps for the calls from other instances. The flag that ends the
  code then stays in the one that runs. On 2026-12-27 a cell that an earlier one
  had called back ended in silence after `env.wasm_try`, as if it had returned,
  and with this change it went on.
- `TrapKind` gains the heap that filled and the exception that nothing caught.
  Both are `Other` today, and `sgleam wasm` has a message for each. The first
  has every text that `ending` of `webassembly/wamr.rs` knows, such as
  `allocate memory failed` and `create rtt type failed`.
- `Frame` gains the index of the function, by which sgleam finds the calls in
  `gleam.lines`. The functions of the host get a frame too, which srepl drops
  today: `CallSites` finds the line of a call by the function that it called,
  and one of `env.wasm_try` would lose its line.
- `Why` gains the import that the host does not have, with its module and its
  name. It is `Broken` today, a bug of the compiler, and in sgleam it comes from
  an `@external` of the user (`SgleamError::UnknownImport`).
- The contract says that a language can give each cell a memory of its own when
  it runs only outside a browser.

An `@external(webassembly, "repl", "x")` of the user would be linked to a name
of the session, so the REPL refuses the module `repl` in an external.

**The stop.** `wasm_runtime_terminate`, which `sgleam wasm` uses, takes an
instance and looks for the code that runs in it. A call from a cell to another
changes the instance, so a loop in a closure of an earlier input never stopped.
`wasm_cluster_set_exception` takes the `ExecEnv` of the call. It is not in the
header of WAMR, as `wasm_runtime_copy_exception` is not. On 2026-12-27, in a
copy of srepl with the thread manager, with a thread that called it each 2 ms,
it stopped 900 of 900 loops: 300 in a function of an earlier cell, 300 that
called a short function of an earlier cell, and 300 inside `env.wasm_try`. After
each stop both cells were called again and returned. The tests of srepl on WAMR
passed with the thread manager, and a loop and a recursion took the same time
within the noise of the machine. The stopper holds a lock that says which
`ExecEnv` runs, so the call can not end while it stops it. The thread of the
cells takes this lock only before and after a call, and never inside a function
of WAMR, so the two can not wait for each other. A function of the host that is
running ends first, and the code stops when it returns. The flag goes with the
`ExecEnv`, which is of one call, and the exception goes from each instance to
the one that called it. The `Trap` of a stop has the kind `Interrupt`.

It does not stop an instantiation, which runs in an `ExecEnv` of WAMR, as in
`sgleam wasm` today. The start of a program of Gleam only makes its constants,
which have no loop.

**The two defects of srepl on WAMR.** Its `PENDING.md` has them, and they stay:

- A function imported under a supertype loses its type. A program of a `Session`
  imports from the earlier ones only globals and the tag, and no function.
- A tail call from a cell to another takes native stack. It takes two closures of
  different inputs that call each other in the tail position, and on QuickJS such
  a loop fills the stack too, since only a function that calls itself becomes a
  loop there. It ends as a stack overflow, and the session goes on.

### The runner of sgleam

`webassembly/wamr.rs` changes to use srepl also for `sgleam wasm`: a program is
the only cell of a `Wamr`, which the runner instantiates and whose `_start` it
calls, through the trait `Runtime`. `Session::run` calls only `run`, and refuses
a program that imports a name twice, which `Runtime` takes. The functions of
`imports.rs` become a list of `HostFunction`, which the REPL uses too. The
declarations of the C API, the load and the checks go away, and with them the
`unsafe` code of the file and its line in `AGENTS.md`. `call_sites.rs` stays,
and so does `wasmparser` in `engine`. On 2026-12-27 a program of about 0.8 s,
with calls and lists, took the same time on both, within the noise. `sgleam
wasm` on wasmtime, the default build, does not change, and neither does
`webassembly/wasmtime.rs`.

`ProgramState` lives as long as the session, so a `Loaded` image of an earlier
input is still there. After each cell the engine closes the display that it left
open, through `state_mut`, before it prints a failure.

A stack overflow can have calls of several programs. `ProgramState` keeps the
`CallSites` of each program by the name of its module, which the fork already
writes in the name section. So each program of a session has a name of its own,
also the cell of the tag. An index is of one program: when the function called
is of another program, only a call by a reference can have made the call. The
calls of a program are read at its first stack overflow, as today, so the engine
keeps the bytes of each program. A stack overflow shows at most the first 100
frames, as today, and a `Trap` has 1,024.

A Ctrl-C goes on through `host::check_interrupt` and `Ticker`, and not through
the handler of srepl, since the displays and QuickJS depend on it. The line
editor reads a Ctrl-C at the prompt as a key. A `Ticker` lives while an input
runs, and calls the `stopper` at each tick while `check_interrupt` is true, as a
program can clear an exception at the moment that this one comes. So a Ctrl-C
that comes before the run or between two items also stops the code, at the next
tick. A call that a stop ended can return as if it had not failed, so the result
counts only when `check_interrupt` is false. An exit counts before it, as in
`sgleam wasm` today.

`Ticker` ends the process 200 ms after a Ctrl-C that the program does not see,
which would end the session: in the REPL it does not. What stays without an
answer is a call of the host that does not return, such as a write to a pipe
that no one reads, as on QuickJS. `sleep` and `wait_event` return on a Ctrl-C.
No input reads stdin, which only the launcher of an `smain` does.

### The collector

All the cells share the heap of the first instance, which starts with 4 MiB and
grows in place to 1 GiB, as in `sgleam wasm` on WAMR. WAMR has one collector, so
there is nothing to choose, and the doubt that srepl has about the `Copying` of
wasmtime does not matter here.

### A long session

The runtime keeps every instance until it goes, with its globals, which are the
roots of the collector. So the value of a `let` that another one shadowed stays,
and so do the strings and the constants of each program.

Measured on 2026-12-27 on x86_64 Linux, with a load of 55 to 60, by instantiating
again and again the program of `echo 1 + 2`, of 233 kB, on srepl with WAMR. The
start made the constants, and `_start` did not run:

| Programs | Address space | Resident | Maps | Time of a cell |
|---:|---:|---:|---:|---:|
| 10 | 1.1 GiB | 12 MiB | 41 | 1.1 to 1.5 ms |
| 100 | 1.2 GiB | 84 MiB | 41 | 1.0 to 1.1 ms |
| 1,000 | 2.8 GiB | 805 MiB | 53 | 1.0 to 1.5 ms |

On wasmtime 1,000 programs took 1.4 GiB, 4.0 TiB of address space and 6,165
maps, which the user accepted on the same day while the command is hidden. What
weighs is the copy of the libraries in each program. The time of a collection was
not measured on WAMR, and step 10 does it.

#### A long session of the REPL

Measured by step 10 on 2026-12-27, in a release build with a load of 14 to 28, on
a session of 1,000 inputs: a `let` of a list, a use of it, a function and a call,
in turns. The times are the CPU time of the main thread, the median of the last
40 inputs:

| | `sgleam repl` | `sgleam wasm-repl` |
|---|---:|---:|
| Start | 131 ms | 145 ms |
| An entry, after 100 | 8 ms | 29 ms |
| An entry, after 500 | 12 ms | 53 ms |
| An entry, after 1,000 | 12 ms | 32 ms |
| 20 lists of 100,000 numbers, at the start | 584 ms | 155 ms |
| 20 lists of 100,000 numbers, at the end | 620 ms | 196 ms |
| Resident, after 10 | 51 MiB | 115 MiB |
| Resident, after 1,000 | 75 MiB | 1,318 MiB |

A world ran after the 1,000 inputs in both. The lists make the collector run, so
its time grows little with the 1,000 instances. The memory of an input is
1.2 MiB, and the table above, which has the instances alone, has 0.8. The run
before the last cleanup took 28 ms after 500 inputs, so the 53 ms are the load
of the machine.

When the memory of the process ends, srepl gives `Why::Full`, and the REPL asks
the student to start another session. The heap of 1 GiB that fills is a trap:
the input ends with `Out of memory`, and the session goes on. Step 2 of 009,
where the programs import one runtime, comes before this REPL becomes the
default.

### The printer

`repl_print` and `repl_print_binding` of `sgleam_ffi.mjs` get a version in
Gleam, in the new module `sgleam/internal/repl`, over `inspect` and `display`.

One function that takes any value can not do it all. `inspect.show` receives a
`Dynamic`, which does not turn back into an `Image` or a `World(a)`, so it can
write `//world`, but neither draw an image nor run a world. The type of the
value has to pick the printer, as `smain_launcher` in
`engine/src/webassembly_program.rs` picks it for the result of `smain`. So on
WebAssembly the module of an item gives its value in a function, and the REPL
reads the type of that function in the typed module. Then it writes a second
module, the root of the program, whose `main` calls the function and the
printer of the type:

| Type | An expression | A `let` |
|---|---|---|
| `Image` | `display.print_image` | `display.print_image` |
| `World`, `Animation`, `MultiWorld` | runs it | `//world`, `//animation`, `//mworld` |
| any other | `inspect` | `inspect` |

A `Nil` prints `Nil`, unlike the result of `smain`. The second module is one
more type check for each item, and step 1 measures it.

The names that the session gives to `color`, `fill`, `stroke` and `style`
(`module_names` in `repl.rs`) go to the printer as an argument. `inspect.show`
has the short names fixed, so it gains a version that takes the names, and
`echo` and `string.inspect` keep the short ones, as today.

### The place of an error and of an `echo`

On JavaScript, `ReplFile.lines` turns a line of a module that the REPL wrote
into a line of the input, and `sgleam_ffi.mjs` prints `<repl>:2`. On
WebAssembly, `report.place`, `inspect.print` and the frames of a stack overflow
would show `repl1_1.gleam` and the line of the generated module.

The REPL already hands each `ReplFile` to the engine, in `MainFunction::Repl`.
The engine for WebAssembly keeps them in the state of the session, since a
closure of an earlier input can still fail. The frames of a stack overflow read
them in Rust. For the other two, `sgleam/internal/host` gains a function that
gives the line of the input for a file and a line. Only the hooks of the REPL
call it: `webassembly_config` names `start` and `print` of
`sgleam/internal/repl` for a program of the REPL, so a program of `sgleam wasm`
does not change, and neither does the fork. The text is the one of JavaScript:

- `Error at <repl>:2`, with no name of a function, and `Error: message` for a
  line that the REPL wrote;
- `<repl>:2` before the value of an `echo`;
- `at f (<repl>:2)` in a stack overflow, and `<repl>` alone for a line that the
  REPL wrote.

A module of the file that the user loaded keeps its path and its line.

### The REPL and its engine

`Repl<E: Engine>` serves both targets, with these changes:

- `Project::new` and `Backend` are private, and the public `Project::default` is
  JavaScript. A public constructor gives the project for WebAssembly together
  with the typed modules of the stdlib. The build of the start keeps the
  modules of the library too, which `copy_files_and_build` drops.
- The engine keeps the typed modules, and not the `Repl`. `guarded` clones the
  whole `Repl`, a `Module` of the compiler has no `Clone`, and
  `webassembly::module` takes references to them. The REPL hands each module that
  it compiles to run to the engine, which only adds to its list. A module of an
  input that failed stays there, and nothing names it. The engine on QuickJS
  ignores them.
- The source written for an item depends on the target: the externals and
  `repl_memo` on JavaScript, and the function of the value and the second
  module on WebAssembly.
- `run_main` gives back a failure whose message is already printed as
  `UserProgramFailed`, as on QuickJS. A trap has no message of the program, so
  the engine prints the one that `run_with` prints today.
- `has_var` says if the last cell published its names. One difference remains:
  on QuickJS a value that was computed and that failed to print, as when Ctrl-C
  stops the print, is bound, and on WebAssembly it is not.
- An input that reaches a function without a version for WebAssembly, such as
  every function of `sgleam/check` or an `@external(javascript, ...)` of the
  user, is refused before the generation of the program, with the search of
  `target_support.rs`. The hint of `not_supported` names `sgleam run`, so the
  REPL has words of its own. A file that only defines such a function, as the
  `_examples` of the user guide, loads.

All the modules of the session are of the package of the user, with the empty
name, as the launcher is, so an `assert` in any of them goes through
`tests.run_assert`. No test is running there, and a false one stops the input.

### The command

`sgleam wasm-repl [-d MODE] [-q] [FILE]` is hidden from `sgleam help`, as `wasm`
and `wasm-test` are, and so stays out of the user guide, in both languages.
`sgleam help wasm-repl` shows its help. There is no `-n`, since `Int` always has
64 bits. In a build without the feature `wamr`, as the default one is, the
command fails with a message that names the feature. The commands are those of
the `Shell`, with `:theme`. `:debug` shows the Gleam modules, and nothing in the
place of the `.mjs`.

### The tests

`make test-rs` takes about 50 s, and `AGENTS.md` asks for less than a minute.
`cli/tests/cli.rs` has about 150 tests of the REPL, each with one or more
processes, so to run them on both engines by default does not fit. They run
twice as `run_sgleam_cmd` already runs them against the browser build, behind
the feature `wasm-backend`: a feature of the crate `cli` runs each session also
on `wasm-repl` and compares stdout, stderr and the exit code. `make test-wamr`
turns it on, since the REPL needs the feature `wamr`. The default command, and
so the CI, has only the message of a build without it. `make test-wamr` also has
a few tests of `wasm-repl` alone: a `let` read by a later input, a closure of an
earlier input that fails, a shadowed type, an `echo`, an image with `-d none`
and a world.

These differ, and each test has its expected output for each engine or runs only
on QuickJS, with the reason:

- An `Int` has 64 bits. A larger literal is a compile error (`repl_bigint`), and
  an overflow is a runtime error.
- `-n` (`world_in_repl_number`).
- A random number in a `let` whose type is open.
- `==` of a function of a module with itself, taken in another input.
- An external of JavaScript (`repl_fn_external`) and `sgleam/check`.
- What `:debug` shows (`repl_import_shadow_debug`).
- The text of NaN and Infinity, and the order of the entries that `dict` gives,
  as 009 accepts. The print of a dict sorts them on both.

## Options

- **The REPL on wasmtime.** An entry took 2.3 to 5.9 times as long as on WAMR
  ("The cost of an entry"), and the user expects to drop wasmtime. It works on
  Windows and macOS and in the CI, where WAMR does not yet.
- **The runner of `sgleam wasm` as it is, on the WAMR that srepl builds.** It
  changes less, but two files would declare the same C functions, register the
  same names for the whole process and stop a program in two ways.
- **`srepl::Session` with a `Runtime` written in sgleam**, over
  `webassembly/wamr.rs`. It leaves srepl alone, but repeats the
  instantiation, the errors of the linking and the traps, and spython would
  write them again. The way chosen changes srepl once.
- **The `Shell` of srepl.** It replaces `engine/src/shell.rs`, with small
  differences in the help and in the stream of the errors. The REPL on QuickJS
  uses the shell of sgleam too, so the change would touch the default REPL. It
  stays out, and the line goes to `PENDING.md`.
- **Export every function of an input and import it later.** A program would be
  smaller, but a generic function can not cross, so the two ways would live
  together. The step that measures says if the size matters.
- **An external for each value, `@external(webassembly, "repl", "x")`.** The REPL
  would write the type of the value as text, which breaks with a shadowed type.
- **Run every input again.** It repeats the effects.
- **Replace the REPL on QuickJS at once.** It waits for the measurement.

## Steps

Each step ends with its tests and the checks of the project it changes.
"Fork" is `malbarbo/gleam`, and its changes are in the **Gleam compiler**.

1. **Measure an entry**, before the rest: the time to type check, to generate
   the program and to compile it on wasmtime, for an expression, an expression
   with `sgleam/image`, and an expression after 100 definitions, in a release
   build. If an entry takes more than 200 ms, stop and ask the user.
   `WebAssemblyBuild` and `Module::new` of today are enough: a file stands for
   the session, and the time to extract and compile the libraries at the start
   stays out. An entry is one item, and an input with three items costs three.
   The measurement gives the wall time and the CPU time, with the load of the
   machine, next to the same entry on QuickJS.
   Done, in "The cost of an entry".
2. **Fork:** the recursive groups by component and by name, and each name of
   WASI imported once. Done in `eaf36dc6a` and `3c94be086` of the fork.
3. **Fork:** `Session`, with the functions computed once, the export `run`, the
   tag and the constructors. The tests link two programs: a value of each kind
   of type that the second prints and compares, a closure of the first that
   fails in the second, and one that compares a variant that only the second
   makes. Done in `52b9d280a` of the fork, on node, whose engine compares the
   types of two programs. A `main` whose type is open keeps it open in a
   session, and not with `Nil` as in a program alone, or an open `let` would be
   evaluated and never published.
4. **srepl:** what "What srepl gains" says, for WAMR alone. Its tests give a
   cell a function of the host with a state, a memory of its own and a tag of an
   earlier cell, call the function by a reference from a later cell, run two
   runtimes with other functions of the same name, in two threads that start and
   drop them, and stop the three loops of "The stop". One more catches a stack
   overflow in a cell that an earlier one called back, and sees the cell go on.
   The contract in `session.rs` and the comments of `Wamr` that say that only
   `env.check_interrupt` sees a Stop change too.
   Done in `c1ee9d1` to `cd99703` of srepl. What the cells see through WASI is
   `Options::wasi`, which a language leaves out. A `HostFunction` is made from a
   function of Rust, whose type gives the one of wasm.
5. **sgleam:** `sgleam wasm` with the feature `wamr` over srepl, without
   `engine/wamr/` and the part of `engine/build.rs` that builds it. The tests
   that exist, by `make test-wamr`, are the check, with a new one of a constant
   with a list of 20,000 numbers, and the time of a program is measured before
   and after. `AGENTS.md` says what builds WAMR now. Then the engine that runs
   the cells of a session. Tests in `engine/tests/` give it programs: a stack
   overflow through two programs, two closures that tail call each other, a
   constant with a deep value, a Ctrl-C in a loop, in a `sleep` and between two
   items, and an input after each failure.
   Done in `0c309f68a` to `146162841`. The programs of the tests are written in
   wasm, as the source of the REPL for WebAssembly comes in step 7, and only the
   ones of Ctrl-C are in `engine/tests/`, since the interrupt is of the whole
   process. The engine is `webassembly::Session`, which runs one program at a
   time. The constant is of 10,000 objects, in wasm, on WAMR alone: wasmtime
   takes more than a minute to compile it. One of 20,000 numbers in Gleam ran by
   hand on both. The times of a program are in the message of the first commit.
6. **sgleam:** `sgleam/internal/repl`, with the printer and the places. The
   tests of `engine/tests/` run its functions.
   Done in `a25f58c31`, with step 7, which is what calls the functions. The
   names of the session go to the hook of `string.inspect` through
   `gleam/wasm/global`, since only the stdlib can turn a value into a `Dynamic`.
   The program that gives the tag is `main` of `sgleam/internal/repl`.
7. **sgleam:** the public constructor of the project, the changes in the trait
   `Engine`, and the source that the REPL writes for WebAssembly. Tests in
   `engine/tests/` run a `Repl` over the new engine.
   `docs/repl-redefinition.md`, which shows `repl_memo`, says what differs.
   Done in `c10f4f40e` to `a25f58c31`. `run_main` gives back the time that the
   program ran, without the time to generate it.
8. **sgleam:** `sgleam wasm-repl [-d MODE] [-q] [FILE]`, the few default tests
   and the feature that runs the tests of the REPL on both engines, with the
   ones that differ listed with the reason.
   Done, with the feature `wasm-repl` of the crate `cli`. Nine tests have a
   session that runs only on QuickJS, and a session with `-n` is not compared.
   One difference was not foreseen: the type variables that `:type` and an
   error show have other letters, as no external of JavaScript comes before.
9. **sgleam:** `quiet`, for a value whose type has a variable. The tests use a
   `[]` and a `fn` at two types, in one input and in two, inside a generic
   function, in a pattern with a closed name, and with an `echo`.
   Done. Each function of a name of a `let` reads the value through `quiet`,
   also when the type is closed, as the REPL writes them before it knows the
   type. The host keeps the count, since an `echo` of an earlier program has the
   globals of that program. In one statement the value has one type, as on
   QuickJS, so `#([1, ..xs], ["a", ..xs])` does not compile.
10. Measure again, with a session of 1,000 inputs: the time of an entry, the
    memory and the time of a collection, and a world after them. Close the plan,
    and bring 009 up to date.
    The first measurement gave 174 ms for an entry, since the compiler takes no
    module from its cache for WebAssembly and so compiled the library of sgleam
    again at each one. The REPL now starts from the interfaces of the library
    and of the file of the user, without their sources. "A long session of the
    REPL" has the numbers.

## Dependencies

`srepl`, from its public repository, with its feature `wamr` alone, for `engine`,
under the feature `wamr` of `engine` and in the dependencies that are not of
wasm32. The user approved it on 2026-12-27.

- With that feature it brings `wasmparser` 0.254, which is in the `Cargo.lock`,
  `libc`, and `cc` for its build. It brings neither wasmtime nor `wasmtime-wasi`,
  so the feature `wasi` that the plan had, to leave `tokio` out, is not needed.
- It needs `WAMR_DIR` and cmake, as `engine` does today with the feature `wamr`,
  and builds for Linux on x86_64 and aarch64.
- The `Cargo.lock` names a commit of the public repository, so step 5 needs the
  commits of step 4 pushed. The programs of a session in the tests of step 5
  need those of steps 2 and 3 of the fork pushed too.
- The handler of Ctrl-C of srepl is never installed.

## Out of this plan

- The browser: the memory that the programs share, since Chromium takes about
  124 instances with a memory, and the call of `env.check_interrupt` at the
  entry of a function, for Stop. In the terminal each program has its own
  memory, and the thread manager of WAMR stops the code. Nothing of this plan is
  in the way: a slot of `wasm_instantiate` takes a handle of any export, a tag
  and a global of the GC too. The host of simplecode has no function for the
  module `sgleam`, and refuses the import. The engine has to give its own
  exports, which `Host` of srepl can not name today, and read the memory of the
  program through a handle. The frames there have the offset in the module, and
  neither the module nor the index of the function.
- WAMR on Windows and macOS, and in a static binary with musl, where calls
  between cells on the main thread overflow between 70 and 80 deep. The fix of
  the last one is in the fork of WAMR, and `PENDING.md` of srepl has the three.
  The CI has no access to the source of WAMR.
- Taking wasmtime out of `sgleam wasm`, which waits for WAMR on the targets that
  sgleam releases.
- The REPL on QuickJS, which stays the default.
- The runtime imported by the programs (step 2 of 009).

## What landed

- `sgleam wasm-repl [-d MODE] [-q] [FILE]`, hidden, in a build with the feature
  `wamr`. `engine/src/webassembly/repl.rs` has its engine, over
  `webassembly::Session`, and `lib/sgleam/internal/repl.gleam` the hooks of its
  programs.
- `sgleam wasm` with the feature `wamr` runs on srepl, and `engine/wamr/` is
  gone.
- `make test-wamr` runs each session of the REPL of the CLI tests on both
  engines and compares them. The tests that differ call
  `run_sgleam_cmd_on_quickjs` or `repl_exec_on_quickjs`, and say why.
- The Gleam compiler changed in `eaf36dc6a` to `52b9d280a` of the fork: the
  order of the recursive groups, one import for each name, and
  `webassembly::Session`. They serve any program that links to another.
- The review found that `-x` read the `let` of the line before, and the
  measurement that each input compiled the library again. Both are fixed.

Left out, and in `PENDING.md`:

- The memory of a long session, which waits for step 2 of 009.
- What the cleanup would change in srepl and in the compiler.
- One place for what differs between the targets in `engine/src/repl.rs`.
