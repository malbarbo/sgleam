# A `let` of the REPL behaves as in a program

Status: draft

The goal: a program that works whole also works when its lines go to the REPL
one at a time, with the same values. The implementation has to stay simple.

## How a `let` gets its type

- **In a program**, Gleam does not generalise a `let`, so the first use fixes the
  type: after `let k = fn(x) { x }` and `k(1)`, `k("a")` is a type error. The
  exception is a type variable of an annotation, as in `fn(x: a) -> a { x }`: the
  analyser instantiates it at each use. JavaScript runs that at two types. The
  WebAssembly backend generates the code of a value once, so it accepts one type
  and reports `GenericLocalVariable` for two.
- **A `const`** is generated again at each type. It holds only literals,
  constructors and names of functions, so nothing can tell.
- **In the REPL**, a `let` becomes a function of a module, `repl_vals`, which
  Gleam generalises. Its body is computed once for each type that an input uses
  (decided on 2026-12-27, in `done/011-wasm-repl-on-srepl.md`). So the REPL
  accepts more than a program: `k(1)` and then `k("a")`.

## What was measured

44 sequences of inputs ran whole and line by line, on `de23f45c0` and on the
last version with QuickJS (`73dd57da2`): functions, constructors with and without
arguments (`Ok` and `Box` are functions, and work), lists, `None`, `dict.new()`,
calls that return an `fn`, patterns, aliases, captures, shadowing and
`int.random`. The ones that work whole and not in the REPL:

1. **Every value with an annotated type variable**, at one type already:
   `let k = fn(x: a) -> a { x }` and `k(1)`. It is the same in a list, in `Box(..)`,
   under `id(..)`, with captures, and in a pattern. The module of the `let` reads
   the value twice, in the pattern and in `#(repl_value, k)`, and each read is an
   instance of its own, so the backend sees two types.
2. **A value made from `int.random`** whose type is open: after
   `let t = #(int.random(1000000), [])`, `t.0` is one number, and the `t.0` of a use
   that gives a type to the list is another. Nothing tells the user.
3. **A field of a known variant**: with `type P { P(n: Int) Q(v: Int) }`,
   `let p = Q(1)` and `p.v` is an unknown field, as the function of `p` does not
   carry the variant. In a program the analyser knows it.

Two errors of the backend appeared on the way, in programs too:

4. `let k as v = fn(x: a) -> a { x }`, with `k(1)` and `v("a")`, compiles to an
   invalid module.
5. A value of a type without constructors, as in `type Foo` and
   `fn f() -> List(Foo) { [] }`, `echo f()`, fails with an import of `gleam:js`.

## Design

### 1. One read of the value, for a `let` of one name

When the pattern is a name alone, the value takes that name and nothing reads it
twice:

```gleam
pub fn repl_vals() {
  let k = fn(x: a) -> a { x }
  #(k)
}
```

`repl_vals().0` is the value to print and the value of `k`. The text of the user
stays in one function, so the messages, the warnings and what the analyser knows
of a variant do not change. A prototype fixed every case of item 1 but the ones
with a pattern, and the errors it was compared on were the same.

A pattern still reads the value twice, so `let #(p, q) = #(fn(x: a) -> a { x }, 1)`
and then `p(1)` stays an error. It goes to `PENDING.md`.

### 2. The same random numbers when a value is computed again

The value of a `let` is pure but for what the host draws. The host keeps the
bytes that `random_get` and `clock_time_get` gave while the `let` ran, when its
type is open, and gives the same ones while `quiet` reads that `let`. Then the
value computed at another type has the same numbers.

### 3. In the fork

- `conflicting_reference` compares each use with the type bound to the variable,
  and not only with the other uses of it, so item 4 is `GenericLocalVariable`.
- A type without constructors is an external type, and a program without a
  JavaScript host has no function that gives a value of it. Without that host it
  has no representation, so a program that needs one fails with
  `ExternalTypeWithoutRepresentation`, which exists. Declaring the type, and using
  it as a mark, as in `Length(Meters)`, still works.

## Options

- **The expression in a function of the module**, `fn computed() { .. }`, called by
  `repl_vals`: a call gives ordinary type variables, so it fixes patterns too. A
  prototype did, with one test of the REPL failing, but `let Q(v) = Q(1)`, which
  works today, became an inexhaustive pattern, the warning of a `let assert` that
  always fails went away, and a wrong annotation was reported as the one of a
  return. Refused.
- **Generalise only functions and constructors**, as the value restriction of ML,
  and let the first use fix the type of the rest: the value was already computed
  and printed before its first use, with the representation of an open type, so
  the first use would compute it again, and item 2 stays. Refusing instead would
  refuse `let d = dict.new()`, which works in a program.
- **One version of a local function for each type** in the backend, as for the
  functions of a module: only for a literal `fn`, as another value is computed
  once. It serves programs that use one annotated `fn` at two types, and those
  get a clear error. Left out.
- **Item 3**: left out, for `PENDING.md`. The REPL on QuickJS has it too, by
  reading the code; not run.

## Steps

1. Fork: item 4, then item 5, each with a test seen failing.
2. sgleam: `repl_vals` for one name, with the cases of item 1 as tests.
3. sgleam: the random numbers, with a test that compares two uses of `t`.
4. `PENDING.md`: take out the annotated `let`, and add the pattern and item 3.
