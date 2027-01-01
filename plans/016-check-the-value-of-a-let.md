# Refuse a `let` of the REPL by its value, and not by its type

Status: draft

The user asked on 2027-01-01: a `let` is accepted when the types are compatible and
the representation of its value is the same.

## The problem

Plan 015 reads the value of a `let` at any type, and refuses one with a function of
an open type, as its code depends on the type. It decides by the type, so it also
refuses a value that has no function. With

```gleam
type Ev(a) { NoEv On(fn(a) -> a) }
type Cfg(a) { Cfg(name: String, ev: Ev(a)) }
fn make() { Cfg("x", NoEv) }
let e = NoEv
```

these are refused on `dcf05e723`, and a program accepts all of them: `#(NoEv, 1)`,
`#(e, 1)`, `make()`, `[NoEv]` and `{ echo "x" NoEv }`.

With the refusal taken out, `#(NoEv, 1)` and `Cfg("x", NoEv)` were read at `Int` and at
`String`, in the backend alone. `#(On(fn(x) { x }), 1)` failed with an illegal cast.

## The rule

A value with no function of an open type, and no struct whose wasm type depends on
the variable, has the same representation at every type. The claim to prove: such a
struct has in every value a function of an open type, or is in the rec group of a
closure (`is_in_group_of_function`), so to look for these two is enough.

The decisions of plan 015 stand: nothing runs twice, no effect is special, and only a
function that the `let` has alone has several types.

## Design

The type gives one of three answers, before the input runs:

1. **No value has one**, as in `List(a)`: accepted, as today.
2. **Every value has one**, as in `fn(a) -> a`, `#(Int, fn(a) -> a)` and
   `Box(run: fn(a) -> a)`: the error of today, before the input runs.
3. **Some values have one**, as in `Ev(a)` and `List(fn(a) -> a)`: the program computes
   the value, and a function generated for its type, `has_open_function(T)`, walks it
   as `==` and the hash do. If it finds one, the input fails with the message of
   today, after its effects, and binds nothing. Otherwise the value is kept.

The walk is generated only in case 3, and goes only into the parts whose type is of
case 2 or 3.

## Options

- **Look at the expression**: `NoEv` inside tuples, lists and constructors is known
  to have no function. Nothing runs before an error, but `make()`, `#(e, 1)` and a block
  are still refused, though their representation is the same.
- **Both**: the expression first, for an error before the input runs when it can tell,
  as in `[fn(x) { x }]`. More code for the same programs accepted.
- **Accept every value, and fail in the use**: `let m = mk()` prints, and `m(1)` is the
  error. It is far from the `let` that needs the annotation.

## Open questions

- Where the error of case 3 comes from, so that it shows the `let` of the user as
  the one of case 2 does: a failure of the program, or an answer that the engine
  reads.
- What the walk does in a type of the runtime, such as `Dynamic`.
- A long list must not overflow the stack in the walk.

## Steps

Each test is seen failing first.

1. Fork: the three answers, and the walk, with tests at two types.
2. sgleam: `Cargo.lock`, the error, and the tests with the inputs above.
3. Both: every suite, and the cost of a `let` before and after.
