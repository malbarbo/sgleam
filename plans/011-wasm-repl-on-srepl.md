# The REPL on WebAssembly, on srepl, in the terminal

Status: reviewed. Three subagents checked the draft on 2026-12-27, against the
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
  are the two passes of an input, the printer chosen by the type, the place of
  an error, and the sections on the engine, the command and the tests.

The author read the result again, and ran or read again the unreachable
functions of a constructor, the output before a type error, and a generic `fn`
in a `let` that works at two types on QuickJS. The "Open decisions" wait for the
user.

A REPL of sgleam that compiles each input to WebAssembly and runs it with
[srepl](https://github.com/malbarbo/srepl), in the native binary, on wasmtime.
It is a command of its own, `sgleam wasm-repl`, and the REPL on QuickJS stays
the default. The browser comes in a later plan, with the same compiler, the
same code of the REPL and the runtime `Host` of srepl.

## Why the terminal first

`plans/009-wasm-browser-repl.md` puts the browser first, and its steps 6 and 7
have the REPL there. The user chose on 2026-12-27 to start in the terminal. The
hard part, one module per input that reaches the values of the earlier ones, is
the same on both, and in the terminal the tests of the REPL that exist run it
without a page. The decision of 009 that the native binary waits still holds
for the default REPL: this plan measures an entry on wasmtime, which is what
that decision waits for, and does not change the default.

## Where it stands

Read in the code on 2026-12-27.

**srepl** has what runs the cells. `Session<R>` links a cell to the names that
the earlier ones published, runs its `run`, and publishes its names when `run`
returns. `Wasmtime` is its runtime, and gives a cell WASI (of `wasmtime-wasi`),
`env.check_interrupt` and `env.wasm_try`, and nothing else. An export that a
cell publishes can be a function, a global, a memory, a table or a tag. The
contract in `session.rs` has the cells share one linear memory, and nothing in
the code asks for it. A `Session` gives no access to its runtime, nor
`Wasmtime` to its state.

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

## The design

### What crosses between two inputs

Only the values of the `let`s cross. A function, a type or a constant of an
earlier input is compiled again, from its typed module, into the program of
each input that reaches it. That is the decision of 009, and it is what the
backend already does with every import. The result is the same as with one copy,
since a module of Gleam has no state, and a generic function works at a new
type. Two things are not the same:

- A function compared with `==`. Each program has its own closure of a function
  of a module, and `==` of functions is `ref.eq`. This is one of the "Open
  decisions".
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
    pub computes: Option<Once>,
    /// The functions that earlier programs computed.
    pub computed: &'a [Once],
    /// Whether the program defines the tag of a failure or imports it.
    pub tag: FailureTag,
}

pub enum FailureTag {
    Defined,
    Imported,
}

/// A function without arguments whose value is computed once in a session.
pub struct Once {
    pub module: EcoString,
    pub function: EcoString,
    /// The type of the value, for a function whose own type has a variable.
    /// A variable that is left has no values, as in the rest of the backend.
    pub type_: Option<Arc<Type>>,
}

impl Once {
    /// The name of the export, and of the import in the module `repl`:
    /// `<module>.<function>`, with the type when the function is generic.
    pub fn name(&self) -> EcoString;
}
```

One function can be in `computed` with more than one type. A program that
reaches a function of the list at a type that is not there is an error of the
compiler, with the function and the type, and never a second evaluation of the
body.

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

`let xs = []` has the type of its first use (decided by the user on 2026-11-05,
in 009). The `let` is compiled with its variable as `Never`, printed, published
under the name with that type, and marked as open in the scope. The first input
whose typed code uses it at a type without variables computes it again at that
type, in a cell of its own that runs before, and prints nothing of the REPL. The
name is then fixed at that type, and another type is a type error.

The REPL finds the use in the typed module of the input, in the type of each
reference to the function of the name in the companion module, which both
`let xs = xs()` and `repl1.xs()` have. To fix the type, it changes the type of
that function in the `ModuleInterface` of the companion module and checks the
input again, so a second type is an error of the type checker, and no type is
written as text. The names of one pattern share a tuple, and a variable that
only one of them has leaves the others open. An `echo` in the value prints
again when the type is fixed.

The compiler finds the value by the type at which a program reaches `repl_vals`.
The function of one name reaches the tuple with only the variables of that name
bound and the others as `Never`, so that is the type the cell computes. The
value with `Never` stays published, for the functions that already use the name
without a type.

- A use that leaves the variable open, such as `xs` alone, fixes nothing, and
  reads the value computed with `Never`.
- `:type` fixes nothing, since it runs nothing.
- An input with only definitions can fix a name, and runs the cell that
  computes it.
- A generic function can use the name at its own type variable, which is not a
  type to fix. This is one of the "Open decisions".

Until the step that does this, the REPL refuses such a `let` with a message
that says that it is missing.

### Compile first, run later

An input is compiled whole before any of it runs (decided by the user on
2026-12-26, in decision 6 of `plans/done/001-first-version.md` of srepl).
Today `echo "a" 1 + "a"` prints `a` and then the type error, and it will print
only the error. (The decision has the example with `io.println`, but sgleam
leaves `gleam/io` out of the stdlib.) Whether the REPLs on QuickJS, in the
terminal and in the browser, change too is the first of the "Open decisions".

`run_source` has two passes in the place of the loop of `run_statements`:

- **Compile.** The imports, the definitions and each statement compile in the
  order of today. After a `let` compiles, its names enter the scope at once,
  as if it had run, so that `let x = 1 let x = x + 1 x` still works. Each
  compiled item keeps its module, and the scope as it was before the item.
- **Run.** The items run in order. When one fails, the scope goes back to the
  one kept with it, which has the names of the items before it and an older
  value that a later `let` of the input shadowed. The imports and the
  definitions stay.

An error in the first pass gives back the snapshot of the whole input, and not
of one item, as `guarded` does today. The refusal of a `use` outside a block
belongs to the first pass too. The warnings of every item, and the modules that
`:debug` shows, come before the output of the first item. `:time` still adds up
only the runs. The JavaScript modules load when an item runs, so on QuickJS the
second pass needs nothing new, and `const_refusal` does not change.

Three tests of `cli/tests/cli.rs` expect the output of an item before the error
of a later one, and change: `repl_input_stops_at_the_first_error`,
`repl_rollback_drops_the_values_it_saved` and
`repl_binding_that_did_not_run_is_not_bound`.
`repl_input_stops_at_a_runtime_error` stays as it is.

### What srepl gains

`Wasmtime` gives a cell only WASI and `env`, and its state is `WasiP1Ctx`. It
becomes generic over the state of the language, with this interface:

```rust
pub struct Wasmtime<T: 'static = WasiP1Ctx> { /* ... */ }

impl<T: 'static> Wasmtime<T> {
    /// A runtime whose modules get what `add` puts in the linker, and nothing
    /// else.
    pub fn with_host(
        state: T,
        options: Options,
        add: impl FnOnce(&mut Linker<T>) -> wasmtime::Result<()>,
    ) -> wasmtime::Result<Wasmtime<T>>;
    pub fn state_mut(&mut self) -> &mut T;
    /// A function that stops the code that runs, from any thread.
    pub fn stopper(&self) -> impl Fn() + Send + Sync + 'static;
}

impl<R: Runtime> Session<R> {
    pub fn runtime_mut(&mut self) -> &mut R;
}

/// The error with which a function of the host ends a cell, as `Why::Exit`.
pub struct Exit(pub i32);
```

The constructor of today, with `wasmtime-wasi`, stays for the languages that
need nothing else. `with_host` adds no `env.wasm_try`, since the one of sgleam
has to keep the calls of a stack overflow, and a `Linker` refuses a second
function with the same name.

A copy of srepl with these functions ran on wasmtime 48.0.3 on 2026-12-27, with
the collector of sgleam and cells written by hand, each with a memory of its
own. A later cell caught the exception of a closure of an earlier one through
the shared tag. The closure wrote from the memory of its own cell, and the
frames of its stack overflow had the name of its module. The session went on
after an exit, an exception that nothing caught, a heap that filled and a stop.

The rest that sgleam needs:

- `Options` gains the initial size of the GC heap, how many frames a backtrace
  keeps, and the address space that a linear memory reserves. srepl keeps as
  many frames as the stack holds, 1 million for the 16 MiB of sgleam. An
  overflow took 58 ms with them and 15 ms with the 100 of sgleam.
- `TrapKind` gains the heap that filled (`GcHeapOutOfMemory` and
  `AllocationTooLarge`) and the exception that nothing caught. Both are `Other`
  today, and `sgleam wasm` has a message for each.
- `Frame` gains the index of the function and the offset in it, which are the
  key of `gleam.lines`. It has only the name and the offset in the module.
- `Why` gains the import that the host does not have, with its module and its
  name. It is `Broken` today, a bug of the compiler, and in sgleam it comes from
  an `@external` of the user (`SgleamError::UnknownImport`).
- The contract says that a language can give each cell a memory of its own when
  it runs only outside a browser.

An `@external(webassembly, "repl", "x")` of the user would be linked to a name
of the session, so the REPL refuses the module `repl` in an external.

### The runner of sgleam

`webassembly/wasmtime.rs` is split in what configures the engine and adds the
functions, which the REPL also uses, and what runs one program. `ProgramState`
lives as long as the session, so a `Loaded` image of an earlier input is still
there. After each cell the engine closes the display that it left open, through
`state_mut`, before it prints a failure.

A backtrace can have frames of several programs. `ProgramState` keeps the
`gleam.lines` of each program by the name of its module, which the fork already
writes in the name section, and `wasm_try` and the end of a cell look there. So
each program of a session has a name of its own, also the cell of the tag and
the one that computes an open `let` again.

Each input runs in `stacker::grow`, as a program does, and the runtime stays
out of it. wasmtime sets the limit of the stack at each call that comes from
outside of wasm, so the calls of a session can be on different stacks.

A Ctrl-C goes on through `host::check_interrupt` and `Ticker`, and not through
the handler of srepl, since the displays and QuickJS depend on it. The line
editor reads a Ctrl-C at the prompt as a key. A `Ticker` lives while an input
runs, and calls the `stopper` only when `check_interrupt` is true. Then the
deadline that `Session::run` sets is enough, without the callback of
`sgleam wasm`, and a Ctrl-C that comes before the run or between two items also
stops the code, at the next tick.

`Ticker` ends the process 200 ms after a Ctrl-C that the program does not see,
which would end the session: in the REPL it does not. What stays without an
answer is a call of the host that does not return, such as a write to a pipe
that no one reads, as on QuickJS. `sleep` and `wait_event` return on a Ctrl-C.
No input reads stdin, which only the launcher of an `smain` does.

### The collector

The REPL uses `Copying` with 32 MiB, as `sgleam wasm`, and not the `Drc` of
srepl. `Drc` is several times slower in a program that allocates
(`webassembly/wasmtime.rs`), and what it is bad at, a cycle, is not a value that
Gleam makes. The risk is in the `PENDING.md` of srepl: spython found a program
that `Copying` runs wrong, on wasmtime 48, and did not keep it. The sources of
48.0.8, the version of sgleam, differ from those of 48.0.3 in nothing of the
collector. srepl brings the feature `gc-drc`, so the tests of step 6 run the
sessions on the two collectors and compare. A difference stops the plan.

### A long session

A `Store` keeps every instance until it goes, with its globals, which are the
roots of the collector. So the value of a `let` that another one shadowed stays,
and so do the strings and the constants of each program. After an input that
fills the heap, the session goes on, and the process keeps the 4 GiB.

Measured on 2026-12-27 on x86_64 Linux, with a load of 45 to 80, by
instantiating again and again the program of `echo 1 + 2`, of 229 kB, without
its `_start`:

| Programs | Address space | Resident | Maps |
|---:|---:|---:|---:|
| 10 | 47 GiB | 0.18 GiB | 227 |
| 100 | 0.4 TiB | 0.42 GiB | 767 |
| 1,000 | 4.0 TiB | 1.4 GiB | 6,165 |

- **The compiled modules are the memory.** One compiled module instantiated
  1,000 times takes 0.14 GiB. So a linear memory for each program is fine, and
  what weighs is the copy of the libraries in each one.
- **A collection gets slower.** It takes 2 ms after 20 programs and 85 to 170 ms
  after 1,000, which a world would show as a pause.
- **The address space.** wasmtime reserves 4 GiB for each memory. That fits the
  47 bits of x86_64, but a kernel with 39 bits, as some of aarch64, has room for
  about 120 programs: with a limit of 477 GiB the 114th cell failed. The REPL
  reserves 2 MiB for each memory, and keeps the 4 GiB of the GC heap, which
  otherwise follows it. 10,000 small cells then take 0.6 TiB in the place of 40.
- **The limits.** srepl gives `Why::Full` at 10,000 instances. Linux allows a
  process 65,530 maps, and 10,000 small cells take 60,200, so a failure of
  `mmap` can come first. srepl gives it as `Broken`, and has to give `Full`. The
  REPL shows the limit and asks the student to start another session.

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
64 bits. The commands are those of the `Shell`, with `:theme`. `:debug` shows
the Gleam modules, and nothing in the place of the `.mjs`.

### The tests

`make test-rs` takes about 50 s, and `AGENTS.md` asks for less than a minute.
`cli/tests/cli.rs` has about 150 tests of the REPL, each with one or more
processes, so to run them on both engines by default does not fit. They run
twice as `run_sgleam_cmd` already runs them against the browser build, behind
the feature `wasm-backend`: a feature of the crate `cli` runs each session also
on `wasm-repl` and compares stdout, stderr and the exit code. A target of the
`Makefile`, which `make test` calls, turns it on. The default command gets only
a few tests of `wasm-repl`: a `let` read by a later input, a closure of an
earlier input that fails, a shadowed type, an `echo`, an image with `-d none`
and a world.

These differ, and each test has its expected output for each engine or runs only
on QuickJS, with the reason:

- An `Int` has 64 bits. A larger literal is a compile error (`repl_bigint`), and
  an overflow is a runtime error.
- `-n` (`world_in_repl_number`).
- `let xs = []` used at two types, and a generic `fn` in a `let`.
- An external of JavaScript (`repl_fn_external`) and `sgleam/check`.
- What `:debug` shows (`repl_import_shadow_debug`).
- The text of NaN and Infinity, and the order of the entries that `dict` gives,
  as 009 accepts. The print of a dict sorts them on both.

## Options

- **`srepl::Session` with a `Runtime` written in sgleam**, over
  `webassembly/wasmtime.rs`. It leaves srepl alone, but repeats the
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

## Open decisions

- **Where an input is compiled whole.** Decision 6 of srepl says that sgleam
  "will print only the error", without naming the REPL on QuickJS, which stays
  the default here, or the one of the browser, which has the same code.
  Options: change the three REPLs, or only `wasm-repl`, with both flows in
  `repl.rs`. Recommended: the three, as one flow is less code and the tests
  compare the engines.
- **What stays of an input that does not compile.** Today, after
  `type T { A } 1 + "a"`, the type `T` stays, and so does the first of two
  imports when the second is wrong. Options: nothing of the input stays, or the
  imports and the definitions stay, as today. Recommended: nothing, which is
  what "compiled whole" says, and the student corrects the input and sends it
  again.
- **An open `let` in a generic function.** After `let xs = []`,
  `fn g(ys: List(a)) { list.append(ys, xs) }` works today for a list of any
  type. On WebAssembly the value has one type, and `a` is not one. Options:
  refuse the function, with a message that asks for a type annotation in the
  `let`, or compute the value once for each type that `g` is used at.
  Recommended: refuse, which agrees with the decision of 009 that a value has
  one type.
- **A function compared with `==`.** After `let f = int.add`, `f == int.add` is
  `True` on QuickJS and in one WebAssembly program, and `False` in a later
  input, since the closure of `int.add` in each program is another. Options:
  accept the difference and list it with the tests that differ, or publish the
  closure of each function that a program uses as a value, for the later ones to
  import, which adds a kind of name to the session and to `Session`.
  Recommended: accept, as comparing functions is rare in the code of a student.
- **The memory of a long session.** At 1.3 MiB for each program, 1,000 inputs
  take 1.4 GiB, and a collection takes about 0.1 s. Options: accept it in this
  plan, or bring here step 2 of 009, where the programs import one runtime,
  which also makes an entry faster to compile. Recommended: accept, since the
  command is hidden, and do step 2 of 009 before the REPL becomes the default.
  If step 1 stops at the 200 ms, the question comes then.
- **`wasmtime-wasi` in srepl.** The feature `native` brings it, with 18 crates
  that sgleam does not have, `tokio` among them. Options: put it and
  `Wasmtime::new` behind a feature `wasi` of srepl, on by default, or let
  sgleam build it without use. Recommended: the feature.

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
2. **Fork:** the recursive groups by component and by name, and each name of
   WASI imported once.
3. **Fork:** `Session`, with the functions computed once, the export `run`, the
   tag and the constructors. The tests link two programs: a value of each kind
   of type that the second prints and compares, a closure of the first that
   fails in the second, and one that compares a variant that only the second
   makes.
4. **srepl:** the runtime over the state and the functions of the language, with
   the rest of "What srepl gains". Its tests give a cell a function of the host
   with a state, a memory of its own, and a tag of an earlier cell.
5. **sgleam:** the REPL compiles an input whole and then runs it, on QuickJS,
   with the three tests that change. It needs none of the steps before it.
6. **sgleam:** the split of `webassembly/wasmtime.rs`, and the engine that runs
   the cells with `srepl::Session`. Tests in `engine/tests/` give it programs,
   on the two collectors: a stack overflow through two programs, a Ctrl-C in a
   loop, in a `sleep` and between two items, and an input after each failure.
7. **sgleam:** `sgleam/internal/repl`, with the printer and the places. The
   tests of `engine/tests/` run its functions.
8. **sgleam:** the public constructor of the project, the changes in the trait
   `Engine`, and the source that the REPL writes for WebAssembly. Tests in
   `engine/tests/` run a `Repl` over the new engine.
   `docs/repl-redefinition.md`, which shows `repl_memo`, says what differs.
9. **sgleam:** `sgleam wasm-repl [-d MODE] [-q] [FILE]`, the few default tests
   and the feature that runs the tests of the REPL on both engines, with the
   ones that differ listed with the reason.
10. **sgleam:** a value whose type has a variable.
11. Measure again, with a session of 1,000 inputs: the time of an entry, the
    memory and the time of a collection, and a world after them. Close the plan,
    and bring 009 up to date.

## Dependencies

`srepl`, from its public repository, with its feature `native`, for `engine`, in
the dependencies that are not of wasm32 and under the feature `wasmtime` of
`engine`. Its `main` on GitHub is the local one, `77ca36f`.

- It asks for `wasmtime` 48.0.3 or later of the 48, so it and sgleam share the
  48.0.8 of the `Cargo.lock`. The types of wasmtime cross the interface, so the
  two change to another major version together.
- `wasmparser` 0.254 is already in the `Cargo.lock`, through wasmtime.
- `wasmtime-wasi` is one of the "Open decisions".
- The handler of Ctrl-C of srepl is never installed, so the one of Windows,
  which was never run, does not matter here.

## Out of this plan

- The browser: the memory that the programs share, since Chromium takes about
  124 instances with a memory, and the call of `env.check_interrupt` at the
  entry of a function, for Stop. In the terminal each program has its own
  memory, and the epoch of wasmtime stops the code. Nothing of this plan is
  in the way: a slot of `wasm_instantiate` takes a handle of any export, a tag
  and a global of the GC too. The host of simplecode has no function for the
  module `sgleam`, and refuses the import. The engine has to give its own
  exports, which `Host` of srepl can not name today, and read the memory of the
  program through a handle. The frames there have the offset in the module, and
  neither the module nor the index of the function.
- WAMR. `sgleam wasm-repl` in a binary with the feature `wamr`, which turns the
  runner on wasmtime off, says that it needs wasmtime. The runtime of srepl on
  WAMR links a tag, but has no function of the language, and its `PENDING.md`
  has two defects that the REPL would find: a tail call between cells takes
  native stack, and a function imported under a supertype loses its type.
- The REPL on QuickJS, which stays the default.
- The runtime imported by the programs (step 2 of 009).
