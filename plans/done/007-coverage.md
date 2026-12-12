# Proposal: code coverage (2026-11-24)

Status: done, 2026-11-25, 467e7c5af

The data generation is done, from `6f38d4c1c` to `6dab64f27`, and
`run_test_coverage` in `engine/src/run.rs` exposes it. The output is the second
part of this file, "Part 2: the output", and is done too; "What landed", at the
end, says what differs from the text. Three reviewers read the first version and
tested its claims, and the "Review" section says what changed.
The student writes the examples for a function and wants to know whether they
go through all of the code. With coverage on, sgleam runs the examples and
records which parts of the program ran:

```gleam
import sgleam/check

pub fn sinal(n: Int) -> String {
  case n < 0 {
    True -> "negativo"
    False -> "positivo"
  }
}

pub fn sinal_examples() {
  check.eq(sinal(-3), "negativo")
}
```

Here the clause `False -> "positivo"` never ran. The terminal and simplecode
will show this, each in its own way.

This proposal covers only the data generation: which regions exist and which
ran. The output format, which simplecode needs to know how to show, is left
for a proposal of its own.

## How other tools do it

There are three levels of detail:

- **Per line or per block.** This is the case of coverage.py, `go cover`,
  JaCoCo and gcov. An `a && b` on a single line counts as one thing, and the
  tool does not say whether `b` ran.
- **Per region.** This is the case of Istanbul, V8, LLVM and DrRacket. The
  right side of a `&&` is a region with its own counter, and the report
  highlights the region that never ran. DrRacket, made for students, paints in
  the editor each expression that was never evaluated, without counts.
- **Per condition.** LLVM and GCC 14 say, for each condition, whether it has
  ever been true and whether it has ever been false (MC/DC). This level serves
  standards for critical software and is too much for a student.

This proposal uses the second level, like DrRacket.

## QuickJS does not measure coverage

The native build runs the JavaScript in the QuickJS of `rquickjs-sys` 0.14,
which has no coverage hook and no debugger hook. The interrupt handler runs
from time to time, not on every line. So the counting has to be in the program
itself.

## The rewrite

The `engine` rewrites the Gleam text of each of the student's files before
compiling. The rewrite puts a call to `sgleam/coverage` at the start of each
region, and each number corresponds to a span of the file. The compiler and
the fork do not change, and the same rewrite later serves the wasm backend.

### The regions

The `engine` already uses `parse_module` from `gleam-core`, which gives the
position of each node. Gleam has no grouping parentheses, and comments do not
go into the tree, so no span leaves out a `(` or a comment. The rewrite marks
three kinds of region.

1. **The body of a function, named or anonymous.** The rewrite puts the call
   before the first statement:
   ```gleam
   fn dobro(x) { x * 2 }
   fn dobro(x) { sgleam_coverage.hit(1) x * 2 }
   ```
   The position comes from the start of the first statement, and not from a
   search for the `{` in the text, which a comment could fool. A capture such
   as `soma(_, 1)` is also an `UntypedExpr::Fn` in the parser, but it has no
   body, and the rewrite leaves it as it is.
2. **The expression of a `case` clause.** The rewrite puts the expression in a
   block:
   ```gleam
   False -> "positivo"
   False -> { sgleam_coverage.hit(2) "positivo" }
   ```
3. **The right side of `&&` and `||`.** The rewrite passes the operand to a
   function that returns it:
   ```gleam
   a && b
   a && sgleam_coverage.hit_bool(3, b)
   ```
   A block would also work, but the generated JavaScript turns the block into
   an anonymous function. In `x && { hit(3) all(r) }`, each level of the
   recursion gets one more frame on the stack, the recursion overflows at
   30,000 levels instead of 45,000, and the stack of the overflow shows an
   `<anonymous>` that the student did not write. `hit_bool` adds no frame,
   since it is only called after the operand finishes. For the same reason, an
   operand that hits a `panic` or overflows the stack is never marked, and
   Part 2 replaces `hit_bool` with a mark before the operand.

Some cases need care in the rewrite:

- **An expression that starts with `-`.** The parser joins `hit(1) -x` into a
  subtraction, and the compilation fails. When the first statement or the
  expression of the clause starts with `-`, the rewrite puts the negated value
  in a block of its own: `hit(1) { -x } * 2`. Gleam has no unary `-.`, and a
  literal such as `-1` also goes into the block, which changes nothing.
- **An empty body.** For `fn g() {}`, the parser creates an implicit `todo`.
  A call before it would become the whole body, and the function would start
  to return `Nil`. The rewrite does not mark an empty body, and the `todo`
  already warns the student.
- **The end of the file.** The rewrite puts a line break before the
  `import`, because a file that ends in a comment without a line break would
  swallow the `import`. This line comes after all of the student's code and
  does not change the line of anything.
- **The module name.** A local module `sgleam_coverage.gleam`, or an import
  with that alias, gives `Duplicate import`. The rewrite reads the imports of
  the file and picks a free alias, such as `sgleam_coverage_1`.

The `import` goes at the end of the file, after the last definition:

```gleam
import sgleam/coverage as sgleam_coverage
```

Gleam accepts an `import` after the definitions, also in a file that only has
imports. An `@external` in place of the import does not work, because the path
of the `.mjs` is relative to the module and changes with the folder of the
student's file.

### The lines do not change

The rewrite only inserts text without line breaks, except at the end of the
file. So each span stays on the same line. `echo`, runtime errors and the
stack of an overflow go through the source map and show only the line, never
the column, so the student sees the lines of the original file. The parser's
positions are byte offsets at token boundaries, so the insertion never falls
in the middle of an accented character.

## The two compilations

1. sgleam compiles the files as it does today and shows the errors and the
   warnings. If there is an error, sgleam stops here.
2. sgleam rewrites the student's files, writes the rewritten version to the
   same path in the in-memory file system and compiles again. This
   compilation discards the warnings. An error in it is a bug in sgleam, and
   the message says so, without showing the rewritten text or a path inside
   `/src`.

Before the second compilation, sgleam deletes from `/build` the `.gleam` and
the `.cache_meta` of each rewritten module. `PackageCompiler` makes a hardlink
of each `.gleam` in `/build`. In the second compilation, it finds the link and
calls `InMemoryFileSystem::is_same_file`, which is an `unreachable!()`
(`gleam-core` `bcafa94`, `build/package_compiler.rs:511` and
`io/memory.rs:328`). A reviewer reproduced this panic. Deleting the
`.cache_meta` also ensures the recompilation when the clock has low
resolution, as in the WASI shim of the Deno tests.

A reviewer measured, in the release build, 198 ms for the first compilation,
with 37 modules. The second took 45 ms and recompiled only the student's
modules, because the stdlib has the fixed mtime of the extraction and comes
from the cache.

The student's files are all the paths that `find_imports` returns, which
already leaves out `gleam/*` and `sgleam/*`. The `user_files` of `run_test`
does not work, because `cli/src/main.rs:268` builds it with only the file the
student passed.

## The collection

`lib/sgleam/coverage.gleam` declares `hit(n: Float) -> Nil` and
`hit_bool(n: Float, b: Bool) -> Bool` as externals from `sgleam_ffi.mjs`.
Both mark position `n` of an array that the FFI also keeps in `globalThis`,
where the Rust `ctx.globals()` can read it. The mark is a `Float`, and the
rewrite writes `hit(3.0)`. In sgleam's default mode, an `Int` reaches the FFI
as a `BigInt`, and the conversion with `Number(n)` cost more than the call
itself (see "Cost").

Today `run_test` creates the engine and runs the tests in the same statement
(`engine/src/run.rs:89`), and the `?` returns the error right away. The engine
moves to a local variable. sgleam runs the tests, reads the set and only then
returns the result. The reading also happens when a test fails
(`TestsFailed`) or a `panic` ends the execution (`UserProgramFailed`), since
the context is still alive. After a Ctrl-C (`Interrupted`), the execution
returns no data.

The reading is a method of `QuickJsEngine`, and not of the `Engine` trait.
`run.rs` already uses `QuickJsEngine` directly, and a new method in the trait
would break the `Recorder` in `engine/tests/repl_files.rs:24`.

## The data

The result of a run is a list of regions, one for each mark that the rewrite
put in. Each region has:

- the file, with the path the student gave;
- the kind: function body, `case` clause, or operand of `&&` and `||`;
- the span, as byte offsets into the original text (`SrcSpan`);
- the name of the function the region is in;
- whether it ran or not.

The list has all the regions, the ones that ran and the ones that did not.
What to show is up to the output. For example, the output can leave out a
region inside another one that also did not run, the `*_examples` functions,
and `main` and `smain`, which no example calls. The data keeps enough for
this, since each region has the span and the name of the function.

A file without examples runs nothing and has no data.

The `engine` keeps the original text of each file along with the list. The
output will need it to convert the byte offsets. The simplecode editor runs in
JavaScript, where a position counts UTF-16 units, and not bytes. This
conversion is part of the output.

To test the generation, the tests in `engine/tests/` call the `engine` and
check the list. They run in the same process and do not need an output
format.

## What is left for later

- Coverage for `sgleam run`. Without the examples, no `*_examples` function
  runs, and a world ends when the student closes the window or presses
  Ctrl-C. Coverage only makes sense together with the examples.
- The body after a `use`. An introductory student hardly uses `use`, and a
  `use` with nothing after it has an implicit `todo` that only the type
  checker creates.
- The REPL and the browser. `sgleam repl FILE` and `repl_new` in `wasm/`
  keep the session's `Project`, and the rewrite would leave the rewritten text
  in it. simplecode loads the file through this path, so the data only
  reaches the browser when loading a file also generates it.
- The wasm backend, which needs a wasm external in `sgleam/coverage`.

## Tests done

With the `target/debug/sgleam` of `68cd2c4f7`, in a separate directory:

- `{ hit(N) expr }` compiles and keeps the type and the line, including with a
  list, a bit array, a tuple, `!b`, `todo as`, `panic as` and `let assert`
  in the expression.
- An `import` after the last definition compiles, also after a comment with a
  line break.
- Tail recursion stays tail recursion. `conta(10_000_000, 0)` with the marks
  in the body and in the clauses finishes without overflowing the stack.
- A `case` outside tail position overflows at the same depth with and without
  the clause block.
- In the worst case, a tight loop, the time went from 5.0 s to 9.2 s in the
  debug build, with an empty Gleam function in place of the external. It
  still needs to be measured with the external and in the release build.

## Limits

- The mark counts the region as soon as the region starts. If a `panic` ends
  the body of a function in the middle, the rest of the body shows as run.
- A helper function that only other functions call shows as run, even without
  examples of its own. DrRacket does the same. The documentation should say
  that full coverage does not mean that every function has examples.
- A `case` guard does not accept function calls, so the right side of a `&&`
  in a guard has no mark. The clause of the guard has its own mark.
- A clause with several patterns, such as `1 | 2 -> x`, is a single region.
- A step of a pipeline (`|>`) is not a region.
- Constants have no marks, since they cannot call functions.

## Steps

1. `engine: add the coverage rewrite of a Gleam source`. A text-to-text
   function that also returns the table of regions, with unit tests for each
   case of the rewrite.
2. `lib: add sgleam/coverage`, with the externals and the FFI.
3. `engine: add QuickJsEngine::coverage to read the hit set`.
4. `engine: compile the rewritten sources a second time`, with the removal of
   the files from `/build`.
5. `engine: return the coverage regions of a test run`, with tests in
   `engine/tests/`.

The five steps have one commit each.

## Cost

Measured in the release build on 2026-11-24, with `sgleam test`:

- A tail loop with 20 million iterations and two marks per iteration took
  2.2 s without marks. With the `Int` mark and a `Set` in `globalThis`, it
  took 15.8 s. With the `Float` mark and an array local to the module, it took
  6.6 s. A student's program does far fewer iterations, and the difference
  disappears.
- In `qjs`, 40 million calls to an empty external cost 1.1 s beyond the
  loop. `Number()` on a `BigInt` costs another 2.3 s, the `Set` costs 3.5
  s and the lookup in `globalThis` on each call costs another 3.5 s. The array
  with a plain number costs 0.8 s.
- The recursion `n > 0 && all(n - 1)` overflows at about 88,800 levels
  without marks and 85,900 with them. `hit_bool` is only called after the
  recursive call returns, so it is not on the stack during it.

Later, in a proposal of its own: the output format, for the terminal and for
simplecode, and the `--coverage` option of `sgleam test`.

## Review

Three reviewers read the first version on 2026-11-24. One tested the rewrite
against the parser, another checked the integration with the `engine`, and the
third evaluated what the student sees. What changed:

- The second compilation, as the first version described it, caused a panic
  in `is_same_file`. Now sgleam deletes the files from `/build` first.
- The right side of `&&` and `||` is passed to a function instead of staying
  in a block, because of the extra frame on the stack.
- The rewrite handles the `-` at the start of an expression, the empty body,
  the end of the file without a line break and the alias already in use.
- The student's files come from `find_imports`, and not from `user_files`.
- Reading the set is a method of `QuickJsEngine` and happens before returning
  the error of a test.
- Coverage for `sgleam run` and the body after a `use` are left for later.

After the review, the proposal came to cover only the data generation. The
reviewers suggested for the output: leave out `main`, `smain` and the
`*_examples`, underline the whole clause and only the head of a function that
never ran, and show neither counts nor percentages. These suggestions are left
for the output proposal, which also needs to serve simplecode.
- The old reason for the external, the unused value warning, did not hold,
  since the second compilation discards the warnings. The reason that remains
  is the set that the FFI keeps and that the engine reads.


# Part 2: the output (2026-11-24)

The first part generates a list of regions, each with the span, the kind, the
function and whether it ran. This part decides what the student sees, in the
terminal and in simplecode, and how the data reaches simplecode. Three
reviewers read the first version, and the "Review of Part 2" section at the
end says what changed.

## Before the output, a fix to the mark of `&&` and `||`

`hit_bool(n, b)` receives `b` already evaluated, because JavaScript evaluates
the arguments before the call. An operand that hits a `panic`, reaches a
`todo` or overflows the stack is never marked. The student would see the error
inside the operand and, along with it, the operand underlined as "no example
ran".

The mark now comes before the operand, as one more operand:

```gleam
a && b      a && sgleam_coverage.hit_true(3.0) && b
a || b      a || sgleam_coverage.hit_false(3.0) || b
```

`hit_true` marks and returns `True`, and `hit_false` marks and returns
`False`. The rewrite only inserts text before the operand, without closing
parentheses. The precedence stays right, since `&&` and `||` associate to the
left and `&&` binds tighter: `a || b && c` becomes `a || hit_false(1.0) || b
&& hit_true(2.0) && c`. The call finishes before the operand starts and does
not stay on the stack. `hit_bool` leaves `sgleam/coverage` and the FFI.

## A format of our own, and not a standard

- **LCOV** has line records, function records (`FN`, `FNDA`) and branch
  records (`BRDA`), but none of them has a column. It cannot point at the
  right side of a `&&`, nor at an anonymous function on a line that ran.
- **The Istanbul JSON** and **the llvm-cov export** have columns, but they
  carry counts, statement maps and gap regions that simplecode would build and
  take apart for no gain.
- **The LSP `Diagnostic`s** would be the closest, but they count lines and
  UTF-16 units, and `ENGINE.md` already speaks of byte offsets in
  `repl_complete` and `repl_ready`.
- **SARIF**, **Cobertura XML** and **V8 coverage** are for CI and for
  JavaScript.

No ready-made reader of these formats runs in simplecode. A small format in
`ENGINE.md` also serves the other engines (`spython`, `sc`, `expr`). An export
to LCOV, if a teacher wants CI, comes from the same data and is left for
later.

## What to show

The `engine` picks the spans, and the terminal and simplecode show the same
ones. Each `Region` gets a `shown: SrcSpan` field, the span to show:

- the head, for a named function, which is the `location` of the `Function`,
  from `pub` to the return annotation;
- the head, for an anonymous function, which is the `head` of
  `FunctionLiteralKind::Anonymous`;
- the same `span`, for a `case` clause and for an operand.

The rewrite creates no regions for `main`, `smain` and the functions whose
names end in `_examples`, since no example calls them. A function with the
wrong name, such as `sign_example`, does show, which helps the student find
the mistake. `run_test_coverage` rewrites only the files in `user_files`.
`sgleam test a.gleam` runs only the examples of `a.gleam`, and an imported
`b.gleam`, with examples of its own, would show entirely as not run.

A new function, `coverage::not_run(&[File]) -> Vec<(&File, Vec<SrcSpan>)>`,
starts from the regions that did not run and leaves out a region inside
another one that also did not run. A function that never ran shows once, and
not once for each of its clauses. The function sorts the regions by start and,
on a tie, by the larger end, and then one linear pass is enough.

A region only runs if the region around it ran, since the mark of the body is
on the first statement, the mark of the clause at the start of the expression,
and the mark of the operand before it. After `not_run`, each span that remains
is inside a region that ran, or at the top level of the file. The spans come
out in order and do not overlap.

There are no counts or percentages. A student who sees "87%" wants to get to
100% and does not know where to look. A list of what did not run says where to
look.

## In the terminal

Coverage is on by default in `sgleam test FILE`, and `--no-coverage` turns it
off. If the compilation with the marks fails, which would be a bug in sgleam,
the examples run without them and sgleam shows the error, without changing the
exit code. After the test summary,
sgleam shows what did not run, file by file, with the line and the span
underlined. With `engine/tests/coverage/sign.gleam`, run from `engine/`,
the report shows only `sign.gleam`:

```
Running tests...
  tests/coverage/sign.gleam/sign_examples
1 test, 1 success, 0 failures and 0 errors.

Code that no example ran:

  tests/coverage/sign.gleam:7, in sign
    False -> "positive"
    ^^^^^^^^^^^^^^^^^^^ no example reaches this clause
```

Each span has one entry, with the function that contains it and the reason. A
top-level function does not repeat its own name. The reasons are:

- `no example calls this function`, for a function, named or anonymous;
- `no example reaches this clause`, for a `case` clause;
- `no example reaches this code`, for the code after a `use` whose
  callback no example called;
- `n > 0 was never true`, for the right side of a `&&`, with the text of the
  left side, or `the left side` when it spans several lines;
- `n > 0 was never false`, for the right side of a `||`.

- The title says that an example is missing, and not that the code is wrong.
  When everything ran, the section is a single line: `Every part of the code ran
  in some example.` It does not say "All the code ran", which a student reads
  as "everything worked", right below a summary with errors.
- The line shows without its indentation, and the `^` sits under the span. A
  span that continues on the next line is underlined to the end of the first
  line. A head that `gleam format` broke over several lines shows only
  `pub fn f(`, which already has the name.
- Two spans on the same line are two entries, each with its own reason.
- The underline uses the display width from `unicode-width`, like the
  compiler's diagnostics. A tab before the span becomes a tab in the `^`
  line. The line comes from `str::lines()`, without the `\r` of a Windows
  file. The line number comes from `LineNumbers`, as in
  `engine/src/source.rs:127`.
- The path is the same as in the other messages of `sgleam test`.
- The `^` comes out in the warning color when `color_stdout` allows it, and not
  in red. Code without an example is not an error.
- The output goes to stdout, like the rest of `sgleam test`. The exit code
  does not change.
- No section when the compilation fails or the student presses Ctrl-C, since
  there is no data.

The text of the section comes from a function in `engine`, and not in `cli`, so
that the REPL can use it later.

## In `wasm/`

`repl_new` compiles the code, runs the examples in a `QuickJsEngine` of its
own (`wasm/src/lib.rs:135`) and creates the `Repl` with the same `Project`.
With the key `coverage=true` and a program with examples, it:

1. compiles as it does today, and stops on an error;
2. rewrites, compiles again and runs the examples with the marks. This run
   replaces today's, so that the examples do not run or print twice;
3. reads the marks and keeps the spans in the session;
4. writes the original code back with `Project::rewrite_source` before
   `Repl::new`.

`Repl::new` already compiles the project (`engine/src/repl.rs:178`), and this
compilation rebuilds the student's module with the original code. There is no
third compilation. Without step 4, the REPL would run the JavaScript with the
marks, and the code and the source map in `/build` would not be the ones the
student sees. A reviewer did the four steps in a separate test: after
`Repl::new`, `/build/user.mjs` has no marks, and the warning for an unused
variable shows only once.

Without the key, or without examples, `repl_new` does what it does today.

`coverage::compile` asks for a `Built`, which `repl_new` does not have. It now
receives pairs of path and `Module`. `run.rs` builds the pairs from the
`Built`, and `wasm/` passes `[(USER_FILE, module)]`. `module.code` is exactly
the text that `repl_new` received, so the offsets are valid for it.

## The contract in `ENGINE.md`

The text of `ENGINE.md` is in English, in the style of `AGENTS.md`.

- **The key `coverage=true`** asks `repl_new` for coverage. Every engine
  ignores a key it does not know (`wasm/src/lib.rs:87`, `spython`, `sc` and
  `expr` checked), so simplecode can send it to all of them.
- **A new optional export:**

  > ### `repl_coverage(repl: i32) -> i32`
  >
  > The code that the examples of the last `repl_new` did not run, one
  > `<start> <end> <kind>` per line. `start` and `end` are byte offsets
  > into the code `repl_new` received, and `kind` is `function`, `clause`,
  > `use`, `and` or `or`. A reader ignores the fields after the ones it knows, so
  > a later version can add fields at the end. The spans are in order and
  > do not overlap, and an empty string means every part ran. The caller frees the string with
  > `cstr_deallocate`. Returns 0 when `repl_new` measured nothing: no
  > `coverage=true`, an empty program, a program with no examples, or a
  > Stop.

  The exports that return text use lines, like `repl_complete` and
  `wasm_frames`, and not JSON. An engine in C does not need to write JSON. The
  0 and the empty text are different: a program without examples is never
  painted.
- The list of texts that `cstr_deallocate` frees, the "Memory protocol" and
  the `WasmExports` of `src/langs/config.ts` get the new export.

## In simplecode

- **The key.** `buildConfig` (`src/model.ts:238`) adds `coverage=true`
  when coverage is on. The page builds the configuration, and not the
  worker.
- **The reading.** The worker calls `repl_coverage` in the same task as
  `engine-load` (`src/worker.ts:302`), after the `repl_new` that stayed, and
  not the one that failed and was replaced by an empty one. A failure there is
  a crash like any other.
- **The conversion.** The worker converts the bytes into CodeMirror positions
  in `load`, which still has the code, in the opposite direction of what
  `complete` does (`src/worker.ts:233`). The page, the model and the
  recordings only see CodeMirror positions.
- **The path.** The spans go in the `loaded` message, in the `ready` Cmd and
  in the UI's `ready` message (`src/ui_channel.ts:74`). There is no new message
  and no new row in the `DISPATCH` table.
- **The text changed.** The editor stays editable during Run, and the student
  can type while the examples run (`src/model.ts:90`). If the editor text at
  `ready` is not the text that Run loaded, which the `dirty` model already
  knows (`src/dirty.ts:15`), the page discards the spans.
- **The decoration.** A `StateEffect` adds or removes the marks, and a
  `StateField` keeps them, with `EditorView.decorations.from(field)` and a
  class in the theme. It goes in the extension list of `src/editor.ts:96`,
  through `getCM()`, like the other fields. Each mark has a translated
  `title`, which comes from the `kind`, with the same reasons as the terminal:
  "Nenhum exemplo chama esta função",
  "Nenhum exemplo chega a este braço", "Nenhum exemplo chega a este
  código" for what comes after a `use`, and for `and` and `or` "O lado esquerdo
  nunca foi verdadeiro" or "nunca foi falso".
- **When the marks disappear:**
  - on the student's first edit, as in DrRacket, since a rewritten clause or
    a new example makes the mark false;
  - at the `formatted` of a new Run, where the transcript starts over
    (`src/model.ts:1036`), so that a Run that fails does not leave the old
    marks;
  - at a `ready` with `lost`, after a crash;
  - at a Stop, and when opening another file (`openCode`, `src/editor.ts:325`).

  The `ready` that comes from a `reloading`, after a `quit()`, carries no
  spans and does not clear the marks, since the text did not change.
- **Recordings.** The recording keeps the `ready` without some fields
  (`src/recording.ts:102`). The spans go into it without changing the version,
  and an old recording still plays. The replay ignores the spans for
  now.

I recommend turning coverage on by default, as DrRacket does in the teaching
languages, with a way to turn it off. A program without examples is not
painted, and `main` and `smain` are left out. Before deciding, `repl_new`
still needs to be measured with and without the key on a program with many
images. The extra compilation took 386 ms in the reviewer's debug build.

## The error message does not change

The rewrite keeps the lines and changes the columns, and sgleam only shows
lines (see "The lines do not change"). A reviewer ran the 10 `check*` files of
`cli/tests/inputs` with and without coverage. The stdout was the same except
for the new lines at the end, the stderr was identical, and so was the exit
code. `check_todo_panic_stackoverflow.gleam` shows the same line, since
`sgleam test` does not print the stack, and the block of a marked clause
becomes ordinary statements in the JavaScript, without an anonymous function.

To keep it that way, `cli/build.rs` generates a test for each `check*` file,
through the same `tests()` that already adds `#[cfg(target_os = "linux")]` to
the stack overflow ones. The test runs `sgleam test --no-coverage` and
`sgleam test` and checks that:

- the stdout of the second starts with the whole stdout of the first;
- the stderr is the same;
- the exit code is the same.

The `run_tests@arquivo` snapshot keeps the whole output of `sgleam test`,
with the coverage section.

## The documentation

`docs/en/cli.md` and `docs/pt-br/cli.md` describe coverage and `--no-coverage`, and
the `web.md` of both languages describes the marks in the editor. Both say:

- that full coverage does not mean that every function has examples of its
  own, since a helper function runs through the examples of its callers;
- that full coverage does not mean that the code is right, since a clause
  that only a failing example reaches counts as run;
- what an underlined operand means: the left side of a `&&` was never
  true, or the left side of a `||` was never false.

## Steps

In sgleam, one commit each:

1. `engine: mark && and || operands before they run`, with `hit_true` and
   `hit_false` in place of `hit_bool`.
2. `engine: add the shown span to coverage::Region`.
3. `engine: add coverage::not_run`, with unit tests for the three
   rules.
4. `engine: add the text of the coverage report`, with unit tests
   for the underline, the width, the tab, the `\r` and two spans on the same
   line.
5. `cli: add --coverage to sgleam test`.
6. `cli: compare the output of test with and without --coverage`, the tests
   generated by `cli/build.rs`.
7. `engine: change coverage::compile to receive the modules`.
8. `wasm: add repl_coverage and the coverage key of repl_new`, with a test
   in `wasm/tests/`.
9. `docs: describe the coverage of sgleam test`.

In simplecode, after step 8:

10. `ENGINE.md` and `WasmExports`, with the key and the export.
11. The worker, the `ready` message and the configuration.
12. The decoration in the editor and the text of `web.md`.

## Outside this part

- Coverage in the terminal REPL (`sgleam repl FILE`), which could be a
  `:coverage` command.
- The export to LCOV.
- Execution counts, which the collection does not keep.
- The marks in the replay of a recording.
- A `sgleam test` on a file without examples prints nothing, with or without
  `--coverage`. A line such as `No examples to run.` would help, but it is a
  different change.

## Review of Part 2

Three reviewers read the first version on 2026-11-24. One tested the sgleam
side in a copy of the tree, another checked simplecode and `ENGINE.md`, and
the third evaluated what the student sees. What changed:

- `hit_bool` marked the operand only after it finished. The mark now comes
  before, with `hit_true` and `hit_false`.
- The report showed the imported modules, whose examples `sgleam
  test` does not run. Now it shows only the tested file.
- `repl_coverage` returns lines, and not JSON, like the other exports.
- The key comes from the page's `buildConfig`, and not from the worker. The
  worker converts the offsets, and the spans go along in `ready`.
- The editor text may not be the one that Run loaded. The page discards the
  spans in that case, and the marks disappear on the first edit, instead of
  following the text.
- `repl_new` does not compile a third time. It writes the original back before
  `Repl::new`, which already compiles.
- The section title says that an example is missing, and the `^` uses the
  warning color.
- The underline handles width, tab and `\r`, and the example uses the real
  paths.
- The output test also checks the exit code, and the snapshot keeps only
  the new section.
- The argument against LCOV was wrong. It has function and branch records,
  and what it lacks is the column.

## What landed

Both parts, in sgleam from `6f38d4c1c` to `467e7c5af`, released in 0.10.0, and
in simplecode from `3d5f512` to `ec896d0`.

- `sgleam test` shows the code that no example ran, and `--no-coverage` turns
  it off.
- `repl_new` takes `coverage=true`, and `repl_coverage` gives the spans.
- simplecode sends the key in every Run, with no option to turn it off, and
  marks the spans in the editor until the first edit.
- The code after a `use` is a region, which part 1 had left for later.

Left out, and listed in `PENDING.md`: coverage in the terminal REPL, the export
to LCOV, and the marks in the replay of a recording. Execution counts and
coverage for `sgleam run` are not planned, for the reasons in the text. The
wasm external of `sgleam/coverage` belongs to step 5 of the wasm work.
