# Analyse only the modules that a program uses

Status: draft

## The problem

`sgleam run` analyses the whole standard library and the whole library of sgleam,
and then runs one program. The generation of the code already starts from `main` or
`smain` and takes only the functions that they reach, but the modules are parsed and
type checked before, all of them.

For a program that prints "ok", the instructions of the release build, counted by
callgrind at 5217bdb03, go to:

| Step | Part |
| --- | --- |
| the library of sgleam and the file of the user | 29% |
| the standard library | 20% |
| the generation of the program | 25% |
| the runtime of the compiler written in Gleam | 17% |
| load and run | 2% |

The heap at its peak has 62 MB, of which 44 MB come from the analysis.

The REPL does the same work, but once in a session, and its user can import any
module later. It stays as it is, and so does the page.

## Measurements before the work

A prototype that finds the imports by the lines that start with `import `. Each time is
the CPU time, the least of 7 runs, pinned to one core. QuickJS is 73dd57da2, the last
commit of sgleam with it.

| Program | QuickJS | Today | Prototype |
| --- | --- | --- | --- |
| prints "ok" | 120 ms, 49 MB | 127 ms, 72 MB | 90 ms, 56 MB |
| `fib(30)` | 244 ms, 49 MB | 206 ms, 72 MB | 171 ms, 56 MB |
| a search tree | 564 ms, 49 MB | 198 ms, 78 MB | 159 ms, 62 MB |
| an image | 831 ms, 49 MB | 195 ms, 79 MB | 173 ms, 71 MB |

The output of the 7 programs was the same. The test suite did not run on it. The
time of `sgleam test` is not known: the prototype left out
`sgleam/internal/coverage`, so the program with the marks did not compile and a
second one was generated.

To drop the build before the program runs changed neither the time nor the memory, so it
is not part of this plan.

## Design

Only `sgleam run` (and `sgleam server`, which shares `run_file`) and `sgleam test`
change. `Project::new` gets which modules of the two libraries to write to the file
system in memory: all, or the ones that the files of the user need. The compiler
analyses what it finds there, so the fork of Gleam does not change.

The modules needed are the ones reached by imports from:

- the files of the user. `find_imports` already parses them, and today discards the
  imports of `gleam/` and `sgleam/`; it has to return them too;
- the modules that sgleam and the compiler name: `gleam/dict`, `gleam/option` and
  `gleam/dynamic` for the compiler; the modules of the hooks of `webassembly_config`
  (`echo`, `inspect`, `start`, `assert`); the imports of the two launchers; and
  `sgleam/internal/coverage` for the marks of `sgleam test`;
- `sgleam/internal/display` when `sgleam/image` is in the set, as the launcher imports it
  for an `smain` that returns an `Image`;
- `sgleam/internal/check` when `sgleam/check` is in the set. Without `sgleam/check`
  the configuration has no `check`, as the compiler refuses one that names a module that
  the program does not have.

The imports of a module of the libraries are needed before it is parsed. To parse it
twice loses part of the gain, so a scan of the lines that start with `import ` reads
them. This is safe only because the sources are ours and formatted: a test compares
the scan with the parser for every module of both libraries.

### The errors stay the same

The compiler looks for suggestions in every module that it has. For `set.new()` without
the import, today it says "Did you mean to import `gleam/set`?", and the prototype
lost this hint. A student needs it more than the 37 ms.

So when the compilation with the needed modules fails, sgleam discards its errors and
its warnings, compiles again with all the modules, and reports the result of that. An
error costs about one analysis more. The warnings of the first compilation are kept
until it is known to pass, so that none shows twice.

If the second compilation passes, the list of modules is wrong. The program runs, as the
whole build is a valid one, but this must not go unseen: a debug assertion fails, so the
tests catch it.

## Options

- **Serialize the analysed modules into the binary.** It would also help the REPL and
  the page, and reach the 17% of the runtime. The compiler can serialize the
  interface of a module, but not the typed bodies of its functions, which the
  generation needs. It needs changes across files of the upstream, which conflict in
  each merge, a compiler that runs in the build, and a larger binary. Loading it has a cost
  that nobody measured. It adds to this plan and does not replace it, so it is left
  for later, and a prototype decides.
- **Keep the analysed runtime, or share the constants that the analysis copies.**
  Both change the fork, and the second one changes code of the upstream. Left for later.
- **A fixed table of the modules that each one imports**, written by `build.rs`. It
  saves the scan, which costs little, and adds a generated file. Refused.
- **Find the modules by function**, and not by module. The analysis of the compiler is of a
  whole module. Refused.

## Steps

Each test is seen failing first.

1. engine: `find_imports` returns the modules of the libraries that the files import.
2. engine: the set of needed modules, with the tests of the scan against the parser and of
   each module that sgleam names.
3. engine and cli: `run` and `test` use the set, with the second compilation on an
   error. Tests: the hint for `gleam/set`; a warning that shows once, also with an error; an
   `smain` that returns an `Image`, a `World`, an `Animation` and a `MultiWorld`, also
   when only another module of the user imports the type; an `assert` and a
   `check.eq` in `run` and in `test`; the coverage.
4. Every suite, and the table above again with `sgleam test` in it.
5. `PENDING.md`: the serialization, the runtime and the constants as later steps.

## Open decisions

- **`sgleam check`** could do the same. In the prototype it goes from 76 to 47 ms and from
  53 to 35 MB. It was not in the scope the user approved.
