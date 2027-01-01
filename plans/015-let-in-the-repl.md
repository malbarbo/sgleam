# A `let` of the REPL behaves as in a program

Status: in progress, from 62dabac7d, and from 966054777 in the fork of Gleam

The user approved it on 2026-12-31.

Two subagents reviewed the draft of 58f130327, each with prototypes in a copy:

- One took the REPL. It found that the host sees one draw of random bytes in a
  whole session, so recording them, as the draft said, records nothing; that one
  form of the `let` also fixes the patterns, which the draft left out; that the lost
  variant breaks ordinary programs, and can be kept; and the size of a part of a bit
  array. The author ran its prototype on the main cases.
- The other took the compiler. It found that refusing a type without constructors,
  as the draft said, refuses programs that never have a value of it, and run on
  Erlang and JavaScript; that comparing each use with the bound type refuses valid
  programs; and more ways to an invalid module. The author ran upstream Gleam on
  both targets, and the prototype, where one refusal is left (Design 4).

The goal: a program that works whole also works when its lines go to the REPL
one at a time, with the same values. The implementation has to stay simple.

## How a `let` gets its type

- **In a program**, Gleam does not generalise a `let`, so the first use fixes the
  type: after `let k = fn(x) { x }` and `k(1)`, `k("a")` is a type error. The
  exception is a type variable first named in an annotation inside a nested `fn`,
  as in `fn(x: a) -> a { x }`: once that `fn` ends, the analyser instantiates it at
  each use, also in the type of other variables that it was unified with. Erlang
  and JavaScript run that at two types. The WebAssembly backend generates the code
  of a value once, so it accepts one type and reports `GenericLocalVariable` for
  two.
- **A `const`** is generated again at each type. It holds only literals,
  constructors and names of functions, so nothing can tell.
- **In the REPL**, a `let` becomes a function of a module, `repl_vals`, which
  Gleam generalises. Its body is computed once for each type that an input uses
  (decided on 2026-12-27, in `done/011-wasm-repl-on-srepl.md`). So the REPL
  accepts more than a program: `k(1)` and then `k("a")`.

## What was measured

44 sequences of inputs ran whole and line by line, on `de23f45c0` and on the
last version with QuickJS (`73dd57da2`), and the reviewer ran about 50 more. What
works whole, and not in the REPL:

1. **A value with an annotated type variable**, at one type already:
   `let k = fn(x: a) -> a { x }` and `k(1)`. It is the same in a list, in `Box(..)`,
   under `id(..)`, with captures, and in a pattern. The module of the `let` reads
   the value twice, in the pattern and in `#(repl_value, k)`, and each read is an
   instance of its own, so the backend sees two types.
2. **A value made from `int.random`** whose type is open gives another number in
   each type, and nothing tells the user: after
   `let t = #(int.random(1000000000), [])`, which printed `409984638`,
   `#(t.0, [1, ..t.1])` has `993402674`.
3. **A value of a known variant**: with
   `type Shape { Circle(radius: Int) Square(side: Int) }` and `let c = Circle(1)`,
   `c.radius` is an unknown field, and `case c { Circle(r) -> r }` and
   `let Circle(r) = c` are inexhaustive. The function of `c` does not carry the
   variant, which the analyser knows in a program. QuickJS had it too.
4. **The size of a part of a bit array**: after `let n = 8`,
   `let assert <<a:size(n), _:bits>> = <<7, 2>>` finds `fn() -> Int` and not `Int`.
   `run_assignment` takes a pattern to read nothing.
5. **A failed check in an open `let`**, as in `let t = { check.eq(1, 2) [] }`, prints
   its failure again at each new type, as `quiet` silences only `echo`.

Two errors of the backend, in programs too:

6. `let k as v = fn(x: a) -> a { x }`, with `k(1)` and `v("a")`, compiles to an
   invalid module. Two elements of one list do the same, and so does one use, in
   `fn f(g) { let h = fn(x: a) { g(x) } h(1) }` called with a `fn(x: String)`, which the
   analyser should refuse: JavaScript prints `"1!"` and Erlang fails.
7. With `type Foo` and `fn f() -> List(Foo) { [] }`, `echo f()` fails with an import of
   `gleam:js`, and so does `echo Idle` with `type State { Idle Busy(Foo) }`. Erlang and
   JavaScript print `[]` and `Idle`.

## Design

### 1. One form for every `let`

The pattern of the user stays on the value, and names the whole with `as`, unless
it is a name or has an `as` already. Each name is matched out when it is read:

```gleam
pub fn repl_vals() {
  let #(p, q) as repl_value = #(fn(x: a) -> a { x }, 1)
  #(repl_value)
}

// The module of the names.
pub fn p() { quiet(fn() { let assert #(p, q) = repl_vals().0 p }) }
```

The value is read once, so item 1 goes, with any pattern. The pattern sees the
variant, so `let Square(s) = Square(4)` still works. The injections look at the
pattern too, so item 4 goes. The REPL drops the warning of an unused variable
inside the span of the pattern. In the prototype, the messages were the same in the
cases compared, but the span of an inexhaustive pattern is the whole `let`, as in a
program.

### 2. A seed for each `let`

`float.random` draws from a generator in the memory that the session shares, and
the host gives only its first seed. So each `let` gets a seed of its own, and every
time that its value is computed the generator starts from it and then goes on from
where it was. This takes a builtin of the fork, `random_reseed(seed) -> next`, and a
function of about five lines in Gleam. The host keeps nothing. It was not run on the
page.

The test `an_echo_prints_after_an_open_let_fails_in_a_use` waits for a value that
changes when it is computed again, so it needs another way to fail.

### 3. The whole type of each name

The analyser knows the variant of each name that a `let` binds, and of the parts of
its value, and keeps it in the type. It drops it in the type that a function of a
module returns, which is what the next input sees. So the REPL takes the type of each
name from the pattern of `repl_vals`, and puts it, with its variant, in the interface
of the module of the names. Nothing else changes: an input that reads `c` still gets
`let c = c()`.

It covers a name inside a pattern, as in `let #(c, d) = #(Circle(1), 2)`, and a part
of a value, as in `t.0.radius`. What the analyser does not know in a program, as
after `let g = f()`, is an error in both. `type_::generalise` drops the variant, so
the REPL needs a version that keeps it. About 60 lines in the prototype, which the
author ran after the review, with the tests of the REPL.

### 4. In the fork: one type for each local variable

The type of each use is unified with the type of its variable, and the first that
does not unify is `GenericLocalVariable`. An open use takes the type of the
variable. One function takes the place of the passes of `bind_pattern_variables` and
of `conflicting_reference`, with about as many lines. It also accepts
`let k = fn(x: List(a)) -> List(a) { x }` with `k([1])` and then `k([])`, refused today.

One program that works today is refused by the prototype: the same `fn` bound as
`k as v`, with `k([1])` and then `v([])` as the last expression of the function, whose
open type is already `Never` there. The work tries to accept it, and otherwise it
keeps the clear error.

The message says "than the one it has", as there can be a single use. The error of
the analyser gets a directory in `bugs/` of the fork.

### 5. In the fork: a type without constructors has no values

Without a JavaScript host nothing gives a value of such a type, so it is compared,
hashed and shown as `Never`, which the backend has. `[]` and `Idle` print as on
Erlang and JavaScript. A program that needs a value has to call an external that
the target does not have, which is already an error: "`main` uses `mk`, which the
WebAssembly target does not have". About four lines.

### 6. A check is quiet too

The print of `sgleam/internal/check` asks `host.repl_is_quiet()`, as `echo` does.
Not prototyped.

## Options

- **The expression in a function of the module**, called by `repl_vals`: fixes the
  patterns, but `let Q(v) = Q(1)`, which works today, became inexhaustive, and a
  warning and a message changed. Refused.
- **Tell the variant in the input**, with `let assert ReplVariant(..) as c = c()`, as
  the reviewer tried: it covers only the name of the whole value, and imports a
  constructor under another name. Refused for Design 3.
- **One read only for a `let` of one name**, as in the draft: leaves out the patterns
  and `let assert k`. Refused for Design 1.
- **Generalise only functions and constructors**, and let the first use fix the type
  of the rest. The value was computed and printed before that use, with the
  representation of an open type, so it would be computed again anyway. Refusing
  instead would refuse `let d = dict.new()` and `let k = mk()`, which work in a program.
- **Record what the host draws**: the host draws once in a session. Refused.
- **Refuse a type without constructors** where its representation is needed. That is
  every mention of it and not only a value, so it refuses `Idle`, `echo f() == []`, and a
  `pub fn` that takes a `Foo` and is never called, all of which run on Erlang and
  JavaScript. In the REPL the error shows the declaration, and not the input.
- **One version of a local function for each type** in the backend, for a program
  that uses an annotated `fn` at two types. The backend had it, and `b7833b5a3`
  removed it. It would cover only a literal bound to a name, in 150 to 250 lines by
  an estimate. Left out: the error is clear and says what to do.

## Steps

Each test is seen failing first.

1. Fork: Design 4, with the programs of item 6 and the ones that have to go on
   working.
2. Fork: Design 5.
3. Fork: `random_reseed`, with its line in `builtins-wasm/ABI.md`.
4. sgleam: Design 1, with items 1 and 4.
5. sgleam: Design 2.
6. sgleam: Design 3.
7. sgleam: Design 6.
8. Both: `PENDING.md`, the tests of every suite, the page, and the cost of a `let`
   before and after.

## Decisions

- A type without constructors has no values, as in Design 5, and a program that
  only mentions it compiles (decided by the user on 2026-12-31).
- Design 3, the whole type of each name, goes in this plan (decided by the user on
  2026-12-31).
