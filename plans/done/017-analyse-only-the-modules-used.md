# Analyse only the modules that a program uses

Status: done on 2027-01-02, from 93749c611 to 3825934a3

The user approved it on 2027-01-01, with `sgleam check` in it and the hint for a module of
sgleam in every file.

A subagent reviewed the draft of f06f663d5 with a prototype of the whole design. It
checked the set of modules, the output of about 1,770 runs against the one of today,
the scan of the imports, and the times. Because of it, the library of sgleam is compiled
before the files of the user, an error compiles only the modules that are missing, a
second compilation that passes is a panic and not a debug assertion, each file is read
once, and the table has `sgleam test`. The author read the plan and the prototype's
outline, and reproduced the hint that depends on the name of the file.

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
module later. It keeps every module, also when it loads a file, and so does the page.

## Measurements before the work

A prototype of the design below, at f06f663d5. Each time is the CPU time of the whole
process, the least of 11 runs, pinned to one core, with the programs taking turns on a
machine with other work. QuickJS is 73dd57da2, the last commit of sgleam with it.

| Command | QuickJS | Today | Prototype |
| --- | --- | --- | --- |
| `run`, prints "ok" | 113 ms, 49 MB | 123 ms, 73 MB | 95 ms, 55 MB |
| `run`, `fib(30)` | 242 ms, 49 MB | 204 ms, 73 MB | 179 ms, 55 MB |
| `run`, a search tree | 573 ms, 49 MB | 193 ms, 78 MB | 167 ms, 61 MB |
| `run`, an image | 839 ms, 49 MB | 179 ms, 79 MB | 167 ms, 70 MB |
| `test`, one `assert` | 134 ms, 49 MB | 127 ms, 74 MB | 102 ms, 57 MB |
| the same, `--no-coverage` | 116 ms, 49 MB | 130 ms, 74 MB | 101 ms, 56 MB |
| `test`, one `check.eq` | 135 ms, 48 MB | 135 ms, 76 MB | 118 ms, 63 MB |
| the same, `--no-coverage` | 113 ms, 49 MB | 133 ms, 75 MB | 115 ms, 62 MB |
| `run`, `set.new()` without the import | 83 ms, 44 MB | 74 ms, 52 MB | 75 ms, 54 MB |

A program that imports nothing needs 34 of the 57 modules. `sgleam/check` and
`sgleam/world` import `sgleam/image`, the largest one, so a program with them gains less.

`cargo test` passes on the prototype, with no snapshot changed. The stdout, the stderr and
the exit code of `run`, `test` and `test --no-coverage` are the ones of today for
the files of `cli/tests/inputs` and `cli/tests/images`, for one program that imports each
module of the libraries, and for programs with errors, except for the hints that "The
errors" describes. Four examples with a world that does not end were not compared in
`run`.

To drop the build before the program runs changed neither the time nor the memory, so it
is not part of this plan.

## Design

Only `sgleam run` (and `sgleam server`, which shares `run_file`), `sgleam test` and
`sgleam check` change what they analyse. `Project::new` gets which modules of the two libraries to
write to the file system in memory: all, or the ones that the files of the user need.
The compiler analyses what it finds there, so the fork of Gleam does not change.
`WebAssemblyBuild::new`, which the REPL calls to load a file, keeps all of them, and `run`,
`test` and `check` call a constructor of their own.

The modules needed are the ones reached by imports from:

- the files of the user. `find_imports` already parses them, and today discards the
  imports of `gleam/` and `sgleam/`; it has to return them too. It also returns the
  sources, and the build takes them and reads no file. If the build read a file
  again, the file could have changed and import a module that is not in the set. This
  closes "engine, the build reads files" of `PENDING.md`;
- the modules of the functions of `webassembly_config`: `assert`, `echo`, `inspect` and
  `start`. They are read from the configuration, not from a second list. The compiler
  refuses a program without one of them, also if the program has no `assert` or `echo`;
- the modules that the two launchers import: `gleam/string`, `sgleam/env`,
  `sgleam/internal/wasi` and `sgleam/internal/tests`;
- `sgleam/internal/coverage`, for the marks of `sgleam test`. It has 29 lines, so `run` has
  it too, and there is one set for both;
- `sgleam/internal/display` when `sgleam/image` is in the set, as the launcher imports it
  for an `smain` that returns an `Image`. The other types that the launcher shows are of
  `sgleam/world` and `sgleam/mworld`, which are in the set if a value has the type.

`sgleam check` generates no program, so its set has only what the files of the user
reach, and none of the modules that sgleam names. In the prototype, the program that
prints "ok" goes from 69 to 2 ms and from 52 to 13 MB; one that uses `gleam/list`, from
70 to 12 ms; an image, from 70 to 48 ms. An error in it takes the second compilation too.

The compiler also names `gleam/option` and `gleam/dynamic`, in the types of `echo` and
`inspect`, and `gleam/dict`, for a JavaScript host. They need no entry, as the modules
above import them. A name that the libraries do not have, such as `gleam/io` or the prelude
`gleam`, is not an error of the set: the compiler reports it, or accepts it.

`webassembly_config` has a `check` only if `sgleam/check` is in the set, as the compiler
refuses one that names a module that the program does not have. `sgleam/check` imports
`sgleam/internal/check`, so the set needs no rule for it.

The imports of a module of the libraries are needed before the compiler parses it. To
parse the modules twice costs 5.5 ms, of the 28 ms that the plan gains, and a scan of the
lines that start with `import ` costs 0.3 ms. The scan is safe only because the sources
are ours and formatted: an import of more than one line has the name in the first one, and
a comment does not start with `import `. A test compares the scan with the parser for
every module of both libraries, and it passes today.

### The library of sgleam before the files of the user

Today the library of sgleam and the files of the user are one compilation. The library
becomes a compilation of its own, before the one of the user, with the same package
name, in a directory of its own, as the launcher and the marked modules are. The second
compilation below needs it. The order of the modules of the user does not change, so
neither does the order of the warnings.

### The errors

The compiler looks for suggestions in every module that it has. For `set.new()` without
the import, today it says "Did you mean to import `gleam/set`?", and the modules needed
alone lose this hint.

So when the files of the user do not compile, sgleam discards the errors and the
warnings, compiles the modules of the libraries that are missing over the ones that it has,
compiles the files of the user again, and reports the result of that. The interfaces
of the modules of the user from the first compilation do not go into the second, as the
compiler would suggest them. An error costs what it costs today, 75 ms against 74 ms. To
start again with all the modules costs 119 ms. A syntax error costs no compilation, as
`find_imports` finds it.

The warnings of the first compilation are kept until it is known to pass, so that
none shows twice. The second step reads no file and does not call `validate_path`, so
"Ignoring ..." shows once too.

If the second compilation passes, the set lacks a module, which is a bug of sgleam. It
panics, in every build, with the modules of the user that failed in the first one. To run
the program would hide the bug, and a debug assertion would hide it in the binary that
the students have. A module that is missing after the analysis, in the launcher or in
the generation, already stops with an error. For the coverage, `sgleam test` says "coverage
failed" and keeps the exit code of the examples, so a test has to look at it.

One hint changes. Today the compiler analyses the modules of sgleam and of the user in the
order of their names, so `image.circle(1, 2)` without the import gets "Did you mean to
import `sgleam/image`?" in `zimg.gleam` and not in `img.gleam`. With the library
compiled before, it gets the hint in both.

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
- **Parse the modules of the libraries to find their imports.** It needs no test of the
  scan, and costs 5.5 ms in each run. Refused.
- **Compile everything again on an error.** It is simpler, as the library of sgleam stays
  in the compilation of the user, but an error costs 119 ms and not 75 ms, and students see
  many. Refused.
- **Find the modules by function**, and not by module. The analysis of the compiler is of a
  whole module. Refused.

## Steps

Each test is seen failing first. A test of the set fails when its entry is taken out.

1. engine and cli: `find_imports` returns the sources and the modules of the libraries
   that the files import, and the build takes them. `engine/tests/`, `engine/benches/`
   and the load of a file by the REPL call both functions, and change with them.
   Delete the line of `PENDING.md`.
2. engine: compile the library of sgleam before the files of the user. Test: the hint for
   `sgleam/image` in a file whose name comes before `sgleam`.
3. engine: the set of needed modules, with the test of the scan against the parser, and one
   that every module that sgleam names is in the libraries.
4. engine and cli: `run`, `test` and `check` use the set, with the second compilation on an
   error. Tests:
   - the hint for `gleam/set`; a warning that shows once, also with an error; an import of a
     module that does not exist, of the user and of the libraries; an import cycle;
   - a program that imports each module of the libraries, one at a time, compiles and
     runs. It is 57 compilations, so it stays behind `--ignored`;
   - an `smain` that returns an `Image`, a `World`, an `Animation` and a `MultiWorld`,
     also when only another module of the user imports the type;
   - an `assert` and a `check.eq` in `run` and in `test`; the coverage, with no "coverage
     failed";
   - `check` of a program that compiles, of one with a warning, and of one with an error
     and the hint for `gleam/set`;
   - a program without `sgleam/image` does not have it in its build, so that the set does
     not grow back to all the modules unseen.
5. `make check`, `make test`, `make test-wasm-cli`, the ignored tests, and the table above
   again.
6. `PENDING.md`: the serialization, the runtime and the constants as later steps.

## What landed

- The design, for `run`, `server`, `test` and `check`. Steps 3 and 4 are one commit, as
  the set has no use before the commands take it.
- `/code-review` found nothing important. `/simplify` took out the list of the modules of
  every program, which was a copy: it now comes from the imports of the launchers and
  of the coverage marks. `sgleam/internal/display` is in the set of a program when a file
  of the user imports `sgleam/image`, and not in the one of `check`.
- The same measure as above, on the release build, with the same output for every
  program:

| Command | QuickJS | Before | After |
| --- | --- | --- | --- |
| `run`, prints "ok" | 111 ms, 48 MB | 121 ms, 73 MB | 94 ms, 57 MB |
| `run`, `fib(30)` | 229 ms, 49 MB | 193 ms, 73 MB | 163 ms, 57 MB |
| `run`, a search tree | 518 ms, 49 MB | 178 ms, 79 MB | 149 ms, 63 MB |
| `run`, an image | 808 ms, 49 MB | 178 ms, 80 MB | 162 ms, 72 MB |
| `test`, one `assert` | 128 ms, 49 MB | 125 ms, 74 MB | 99 ms, 59 MB |
| the same, `--no-coverage` | 112 ms, 49 MB | 127 ms, 74 MB | 100 ms, 58 MB |
| `test`, one `check.eq` | 130 ms, 49 MB | 133 ms, 76 MB | 115 ms, 65 MB |
| the same, `--no-coverage` | 115 ms, 49 MB | 132 ms, 75 MB | 112 ms, 64 MB |
| `run`, `set.new()` without the import | 81 ms, 44 MB | 71 ms, 53 MB | 70 ms, 38 MB |
| `run`, an argument of the wrong type | 79 ms, 44 MB | 70 ms, 53 MB | 71 ms, 38 MB |
| `check`, the same error | 82 ms, 44 MB | 72 ms, 53 MB | 72 ms, 55 MB |
| `check`, prints "ok" | 99 ms, 48 MB | 71 ms, 53 MB | 2 ms, 13 MB |
| `check`, `gleam/list` | 103 ms, 48 MB | 73 ms, 53 MB | 13 ms, 17 MB |
| `check`, an image | 101 ms, 48 MB | 71 ms, 53 MB | 50 ms, 43 MB |

- `make check`, `make test`, `make test-wasm-cli` and the ignored tests passed. No browser
  was opened.
- Left out, in `PENDING.md`: the libraries analysed in the build, the runtime of the
  compiler, and the constants.
- Every error compiles a second time, 72 ms in `sgleam check`, and not only an unknown
  module. The user decided that a faster error is not needed.
