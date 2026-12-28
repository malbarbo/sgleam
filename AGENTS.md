# AGENTS.md

## This file

This file holds what an agent needs to work on the project today: no
history, no counts that a run changes, no log of a session. Those live in a
plan, in `PENDING.md`, or in git. Reference material, such as a schema or a
protocol, lives in `docs/`, and "Project" points to it. Keep "Project" under
about 150 lines.

## Dependencies

A dependency has a comment next to its entry that says why the project
needs it. Turn off the default features you do not use.

## Types

Make invalid states unrepresentable. If a value the type allows makes no
sense, change the type.

- An enum with data, not flags or `Option` fields of which only some
  combinations make sense.
- A newtype for a value with a rule of its own, such as an id, a non-empty
  list, or a checked path. Its constructor checks the rule once, and the rest
  of the code trusts the type.
- Parse, don't validate. Turn raw input into a typed value at the edge, and
  pass the typed value inward.
- No strings for what has a fixed set of values.

`unsafe` is used only in the areas listed under "Exceptions", such as an
FFI module, each with its reason.

## Functions

Prefer pure functions: a function takes what it needs as arguments and
returns the result. I/O, the clock, the environment, and global state stay
at the edges of the program, out of the logic in the middle. A pure
function is tested without setup.

Before you write logic the code already has, call the function that has it,
and move it to a shared place if you need to.

## Errors

A failure says what failed and stops. No error is swallowed, and no fallback
hides it. Input the program does not support is refused with a message,
never ignored. Code that is not done yet fails with a message that names
what is missing, such as `todo!("...")`. Do not write code for a case
nothing uses yet: no speculative parameter, field, or shim.

## Comments

A comment says why, not what the code already says. Never tell history in a
comment.

## Build and test

Before you call a change done, run the checks of its language. If the
project has a target that wraps them, such as `make check`, use it. Extra
commands, such as for wasm or Windows, are listed under "Project".

Rust:

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

New code that runs in a browser or under Deno is TypeScript, not
JavaScript. A file that a tool requires in JavaScript, such as a Gleam FFI
`.mjs`, stays JavaScript and is listed under "Exceptions".

```sh
deno fmt
deno lint
deno check
```

Python code has type annotations, and `ty` checks them:

```sh
ruff format
ruff check
ty check
```

A warning is an error, and so is code that a formatter would change, even
when it was there before your change. Fix such old problems in a commit of
their own, before the change. If the fix is large or changes behavior, add
it to `PENDING.md` and tell the user instead; then you may commit with only
those old warnings failing, and the commit message says so.

The project's lints live in `[lints]` of `Cargo.toml`. To silence a lint for
some code, put the `#[allow]` or `#[expect]` on the item, with a comment
that says why; the same holds for `# type: ignore`, `noqa` and
`deno-lint-ignore`. Never on a whole module or crate. An old `#![allow]` on
a module or crate goes to `PENDING.md`; it is not removed as part of another
change.

A unit test lives in a `#[cfg(test)]` module in the file it tests, and may
use private items. An integration test lives in `tests/` and uses only the
public API of the crate or its binary.

The default test command, the one you run after each change, finishes in
under a minute. Slow tests, such as integration tests, a corpus or image
snapshots, stay out of it, behind `--ignored`, a feature or a target of
their own. "Project" says how to run them, how long they take, and when,
such as at the end of a plan. If the default command takes more than a
minute, say so, and add an item to `PENDING.md` to move the slow tests out.

New behavior gets its tests in the same commit. A bug fix starts with a
failing test, when one can be written. Write the test first and see it fail,
then write the fix; the test and the fix go in the same commit.

A new test or assertion must be seen failing before you trust it: run it
against the code without the fix, or break the code on purpose. After you
add tests, check that the count of tests that ran went up.

Never make a failing test pass by weakening its assertion, deleting it, or
ignoring it. Fix the code, or list the test as a known failure with the
reason. A listed test that starts to pass fails the run.

A test that needs a missing tool or file fails, or prints that it skipped.
It never passes in silence.

A test that fails only some of the time is a bug. Never hide it with a
sleep, a retry, or a longer timeout. Run it alone once to tell a flaky test
from a broken one, and put a flaky one in `PENDING.md` with the output of
the failure.

When a test fails, find the cause and look for its other effects before you
patch the one case that failed.

When a reference program exists, such as the original of a port, CPython or
the JVM, the expected result of a test comes from running it, not from
writing it by hand.

A change made for speed is measured before and after, with the same build
and flags, and the numbers go in the commit message.

## Generated and vendored files

Never edit a generated file or a snapshot by hand. Change its source,
regenerate it with the project's command in the same commit, and read the
diff of what was regenerated. Do not edit a vendored copy of another project
either: updating it is a commit of its own, and formatters and lints stay
off it. "Project" lists the generated and vendored paths and the command
that regenerates each.

## Plans

Something new, such as a feature, starts with a plan in `plans/NNN-slug.md`,
numbered in the order the plans are written. A plan is one file, and the
options it weighed are its "Options" section. There is no `changelog/`: the
reason for a decision lives in the plan or in the commit message. The
first paragraph after the title is the status line:

- `Status: draft`
- `Status: reviewed`, with each reviewer (the user, or a subagent), what each
  one checked, and what changed because of it
- `Status: in progress, from <commit>`, the commit the work starts from
- `Status: done`, with the date and the last commit of the work
- `Status: dropped`, with the reason

When the work is done, close the plan. It gets a last section, "What
landed", and what was left out goes to `PENDING.md`. The same commit sets
the status to done and moves the plan to `plans/done/` with `git mv`.

## Commits

An agent commits on its own once a change is done and its checks pass,
inside a plan or outside one. One change per commit. Write the subject
before you start; if it does not fit in one concrete line, split the
change. A refactor and the fix it prepares are two commits. A change that
makes `AGENTS.md`, the README, or a doc untrue updates it in the same
commit.

The subject says what the change does to the code:

- A prefix for the part of the tree, then a lowercase sentence:
  `cli: say that a directory is not a module`. The prefixes are listed
  under "Project"; a small project with no parts may drop the prefix.
- Imperative mood, active voice.
- Name the concrete thing that changed and what happened to it, such as a
  function, a command, a flag or a message, so the reader knows what to
  look for in the diff.
- No rhetorical contrast, no metaphor, no joke.
- Under about 65 characters, no period at the end.

The body is optional. Write one when the subject leaves something out,
which is usually why. Say what was wrong, then what the change does, in two
to four sentences, one paragraph, wrapped at 72 columns. No bullet lists, no
list of files, no narration of the process (`also`, `while at it`,
`cleaned up`).

No trailers in a commit message or in the description of a pull request:
no `Co-Authored-By`, no `Signed-off-by`, no `Generated with`, no session
link. This rule overrides the default attribution of any tool.

Never commit a credential, a personal address, the name of a machine, or an
absolute path from your machine. Never rewrite a commit that was pushed.

## Pending and bugs

`PENDING.md` is the index of what is open: a bug, a problem found on the
way, something a session could not finish, and something the user put off.
One line per item, with where its detail lives: a plan, `bugs/`, or the line
itself. The line goes in the commit that puts the work off, or in a commit
of its own, and the commit that closes the item deletes the line.

A bug found in another project, such as an upstream or a dependency, gets a
directory of its own in `bugs/`, listed in `bugs/README.md`. The directory
holds a `README.md` with the kind, the component, the version, whether it
was reported, and how to reproduce it, and the files the reproduction needs.
If the bug affects this project, it also gets a line in `PENDING.md`.

## Language

Everything in the repository is in English, whatever the language of the
conversation: names in the code, comments, messages of the program, commit
messages, docs, and the files of the agent (`AGENTS.md`, `PENDING.md`,
`plans/`, `bugs/`). Documentation for the users of the program may be in
their language, as "Project" says.

## Project

sgleam is a version of Gleam for students: a REPL, a runner for single
files, and libraries for images and interactive programs. It compiles Gleam
with a fork of the Gleam compiler and runs the JavaScript on QuickJS, in a
native binary and in the browser.

### Layout

- `engine/`: compiles Gleam and runs the JavaScript on QuickJS.
  `engine/tests/` is for what needs a REPL in the test's own process.
- `engine/src/program.rs`: what a file has to run, on any target.
  `engine/src/run.rs` runs it on JavaScript.
- `engine/src/webassembly_program.rs`: builds the program of `sgleam wasm`.
  `engine/src/webassembly.rs` runs it on wasmtime, or on WAMR with the
  feature `wamr`. The crate `srepl`, of the same author, builds WAMR.
- `engine/src/webassembly/page.rs`: runs the programs on the page, on the
  WebAssembly of the browser.
- `engine/src/shell.rs`: the `:` commands and the keys of the REPL, over the
  shell of `srepl`, for the terminal and for the page.
- `engine/src/webassembly/repl.rs`: the engine of `sgleam wasm-repl`, which
  runs on WAMR alone, and of the page with `target=webassembly`.
- `cli/`: the `sgleam` binary. `cli/tests/integration.rs` has one test per
  file under `cli/tests/inputs` and `cli/tests/images`; `cli/build.rs`
  writes the list, so adding a file is enough. The expected output lives in
  `cli/tests/snapshots/`, written by `insta`.
- `wasm/`: exports the engine for the browser, over `srepl::page`;
  `wasm/tests/` runs it under Deno, on each target.
- `lib/sgleam/`: the Gleam libraries and their JavaScript FFI.
  `lib/sgleam/internal/` has the modules that only sgleam calls.
- `docs/`: the user guide, in `docs/en/` and `docs/pt-br/`. `make docs`
  builds it into `dist/docs`.
- `plans/`, `PENDING.md`, and `bugs/` as the rules above say.

Generated: the snapshots in `cli/tests/snapshots/` (review them with
`cargo insta review`, never edit them by hand) and `docs/images.svg` (written
by `make docs`, not tracked).

### Commands

```sh
make check        # clippy (native and wasm), cargo fmt, gleam format, deno fmt
make test-rs      # cargo test, the default test command
make test         # cargo test, the deno tests and the wasm CLI tests
make wasm         # the WASM binary (needs the wasm32-wasip1 target)
cargo test -p sgleam --test integration   # snapshots of what the binary prints
cargo test -- --ignored                   # image snapshots, slow
make check-wamr   # clippy with the feature `wamr`, needs WAMR_DIR
make test-wamr    # cargo test with the feature `wamr`, needs WAMR_DIR,
                  # and each session of the REPL also on `sgleam wasm-repl`
```

Every build needs the target `wasm32-unknown-unknown`, for which the fork of
the compiler builds its runtime: `rustup target add wasm32-unknown-unknown`.
`make test-rs` takes about 50 s once the tests are built. Run `make test`
and the ignored tests at the end of a plan or a wave. `WAMR_DIR` is the
absolute path of the source of WAMR, a fork whose commits are not published.
Run the `-wamr` targets after a change in `engine/src/webassembly/`.

### Conventions in the code

- The REPL imports nothing on start. The user imports every module, as in a
  source file.
- A student calls no function with a side effect, except the checks of
  `sgleam/check`. A function with one goes in `sgleam/internal/`, or is
  `@internal` when it needs an opaque type, and the student gets what it
  gives as a value, as in `Env`.
- Nothing the user reads names a path inside the source root. A diagnostic,
  an `echo`, and a runtime error all say the path the user gave.
- Colour is decided by `color_stderr` and `color_stdout` in
  `engine/src/error.rs`, and nowhere else. A non-empty `NO_COLOR` keeps the
  escape codes out of both streams, as <https://no-color.org> asks, and a
  non-empty `FORCE_COLOR` asks for them where no terminal is watching.
- `gleam-core` and `rustyline` come from forks under `malbarbo/`. Prefer a
  change in `engine` or `cli` to a change in a fork.
- `dlib`, `x11-dl` and `x11rb` come from the `no-dlopen` branch of forks
  under `malbarbo/`. Under `--cfg no_dlopen`, they link X11 and Wayland into
  the static musl binary, which has no dlopen.

### Commits

Prefixes: `engine:`, `cli:`, `repl:`, `wasm:`, `format:`, `docs:`, `ci:`,
`plans:`, and `all:` when a change crosses them.

The notes of a GitHub release open with the first sentence of the README,
then the link to the web version, then the list of changes. Each change is
the subject of a commit, or the subjects of a few commits joined, and not a
rewrite of them.

### Language

`docs/pt-br/` is in Portuguese.

### Exceptions

- `bugs/` is in `.gitignore`, so the reproducers stay out of git.
- `unsafe` is allowed in these places, for the reason given:
  - `wasm/src/lib.rs`: the functions the browser's JavaScript calls, which
    pass pointers and lengths.
  - `engine/src/webassembly/page.rs`: the exports that `srepl::cell_functions!`
    writes, which a program of the page calls.
  - `engine/src/quickjs.rs`: direct calls to the C API of QuickJS.
  - `engine/src/host/wasm.rs`: the functions the host imports into the wasm
    (`check_interrupt`, `draw_svg`).
  - `engine/src/scene.rs`: the `unsafe impl JsLifetime` that `rquickjs`
    requires for a type stored in JavaScript.
  - `cli/src/main.rs`: `libc::signal` to restore `SIGPIPE`.
- `lib/sgleam/sgleam_ffi.mjs` stays JavaScript, because Gleam's JavaScript
  FFI requires it.

### Reference

- `docs/runtime-protocol.md`: the contract between the Sarcade server and
  the sgleam runtime.
- `docs/repl-redefinition.md`: what happens when a REPL input redefines a
  name.
