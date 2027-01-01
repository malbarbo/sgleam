# Refuse a `let` of the REPL by its value, and not by its type

Status: reviewed, and waiting for the approval of the user

Two subagents reviewed the draft of 9c6de011b, each in a copy:

- One tried to break the rule, with about 30 values read at four types and with both
  `Int`s. The rule held for the data. It found two values that plan 015 accepts and
  that fail with an illegal cast (step 1), and that the walk can stop at a `Dynamic`
  and at a closure, whatever it captures.
- The other made the prototype of both projects, and ran the inputs below in the REPL.
  It found that the type cannot tell a later program whether to make a value again,
  how the error gets to the `let` of the user, and that the page needs a change in
  srepl. The author then tried the rule for `OnceValue::Function` below in that
  prototype, which needs less than the mark that it had added.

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

A value can be read at every type unless a part of it is one of these:

- a function whose type has an open variable. What a closure captured does not
  matter, as only its own code reads it;
- a tuple or a struct that can be in the rec group of a closure, even when the
  functions in it have closed types.

The wasm type of a struct depends only on the fields that every value of it has
(`referenced_types`), so one that depends on the variable always has such a part, or
is one.

The decisions of plan 015 stand: nothing runs twice, no effect is special, and only a
function that the `let` has alone has several types.

## Design

The type gives one of three answers, before the input runs:

1. **No value has such a part**, as in `List(a)`: accepted, as today.
2. **Every value has one**, as in `fn(a) -> a`, `#(Int, fn(a) -> a)`,
   `Box(run: fn(a) -> a)` and a `World(a)`: the error of today, before the input
   runs. So `mk()`, `konst(5)` and `world.create([], draw)` stay refused. It is decided by
   the wasm type, with `referenced_types`. A type that gives no clear answer is of
   case 3.
3. **Some values have one**, as in `Ev(a)` and `List(fn(a) -> a)`: the program computes
   the value once, and a function generated for its type walks it. If it finds one,
   the input gives the message of today, after its effects, prints no value, and
   binds nothing.

**The walk** goes only into the parts of cases 2 and 3: the fields of the variant that
the tag gives, the items of a list and the entries of a dict. It stops at a `Dynamic`,
which has no type variable. A list takes no stack (1,000,000 items ran on node), and
a deep tree has the limit of `==`.

**The error** of case 3 is an exception with a tag of its own, which no function of the
program catches. The engine gives `Error::OpenFunctionInOnce` with the place that it
has in `Once`, so the message shows the `let` of the user, as in case 2. In the page,
srepl gives every exception as `TrapKind::Other`, so it needs a code for an uncaught
one, in `web/wasm_host.ts` and in `runtime/host.rs`.

**`OnceValue::Function`** is only for a value whose type is a function. A later program
then knows by the type whether to make the value again. `let e = NoEv` is computed
once, as any data. After `const o = On(id)`, `let p = o`, accepted today, asks for an
annotation, which is the rule of plan 015.

The prototype has about 160 lines in a new file of the fork, 70 changed in
`session.rs`, and 40 in sgleam, without the tests.

## Options

- **Look at the expression**: `NoEv` inside tuples, lists and constructors is known
  to have no function. Nothing runs before an error, but `make()`, `#(e, 1)` and a block
  are still refused, though their representation is the same.
- **Both**: the expression first, for an error before the input runs when it can tell,
  as in `[fn(x) { x }]`. More code for the same programs accepted.
- **Accept every value, and fail in the use**: `let m = mk()` prints, and `m(1)` is the
  error. It is far from the `let` that needs the annotation.

- **A failure as the one of `panic`** for case 3: it prints `Error at <repl>:1`, with no
  excerpt, and `failure.catch` would hide it. Refused.

## Steps

Each test is seen failing first.

1. Fork, a fix of plan 015, in a commit of its own. These are accepted, and fail when
   read at `Int`: with `R(f: fn(#(List(Int), R)) -> #(List(String), R))`, the value
   `#([], R(..))`, as `is_in_group_of_function` looks only at custom types; and a record
   inside another one whose path to the closure is an argument, as `field_types` puts
   `Nil` in its place. The tests need two types in the closure, as with one alone
   the failure does not show. Types that grow without bound still have to end.
2. Fork: the three answers, the walk and `OnceValue::Function`, with tests at two
   types. `function_with_an_open_type_in_a_value` and
   `functions_are_equal_between_programs` change.
3. srepl: the code of an uncaught exception.
4. sgleam: `Cargo.lock`, the error, and the tests with the inputs above, also on the page.
5. Both: every suite, and the cost of a `let` before and after.

## For the user to decide

1. In case 3 the error comes after the effects of the expression.
2. The change in srepl.
