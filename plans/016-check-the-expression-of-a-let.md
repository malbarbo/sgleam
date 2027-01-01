# Refuse a `let` of the REPL by its expression, and not by its type

Status: draft

The user asked on 2027-01-01: a `let` is accepted when the types are compatible and
the representation of its value is the same; an error comes before the input runs; and
the rule is simple and has no exception that fails later.

## The problem

Plan 015 reads the value of a `let` at any type. The compiler puts `Never` in the
part of a type that is open. It is harmless in data, as `[]` of `List(Never)` has no
item, and not in a function, whose code is generated for `Never`. So a value with a
function that has `Never` in its type is refused. Two things are wrong:

1. **It looks for the function in the definition of the type**, and not in what the
   user wrote. With

   ```gleam
   type Ev(a) { NoEv On(fn(a) -> a) }
   type Cfg(a) { Cfg(name: String, ev: Ev(a)) }
   let e = NoEv
   ```

   it refuses `#(NoEv, 1)`, `#(e, 1)`, `[NoEv]`, `Cfg("x", NoEv)` and
   `{ echo "x" NoEv }`, which a program accepts and which have no function.
2. **It accepts two values that fail with an illegal cast** when read at `Int`. Their
   functions have no `Never`, but take a type that the value has with `Never`, so wasm
   has both in one rec group, where types of the same form are different:

   ```gleam
   type R { R(f: fn(#(List(Int), R)) -> #(List(String), R)) }
   let t = #([], R(fn(_) { panic }))

   type P(a, b) { P(l: List(a), b: b) }
   type Bx(a, b) { Bx(p: P(a, b)) }
   type S { S(f: fn(P(Int, S)) -> P(String, S)) }
   let u = Bx(P([], S(fn(_) { panic })))
   ```

   `is_in_group_of_function` looks only at custom types, and `field_types` puts `Nil` in
   the place of an argument.

The decisions of plan 015 stand: nothing runs twice, no effect is special, and only a
function that the `let` has alone has several types.

## Design

Two questions, before the input runs. A yes to one is the error of today. A `let` with
only a function, and a type with no `Never`, need neither.

1. **Is there a function with `Never` in its type?** It is asked of the expression:
   - a tuple, a list and a constructor with its arguments: of each part. A
     constructor alone, as `NoEv`, and a literal have none;
   - a `fn`: of its type;
   - a block: of its last expression, and a `case`: of each branch;
   - the name of a `let` of the session: no, unless its type is a function, as that
     `let` passed the same questions;
   - anything else, as a call, a `const` or a local variable: of its type, through the
     fields of its definition, as today.

   So `make()` of the type `Cfg(a)` is refused, as nothing tells what it gives, and
   `let m: Cfg(Int) = make()` is the way.
2. **Does a function of the value name a type that the value has with `Never`?** The
   names are the ones of the custom types, and the number of elements of a tuple,
   that the type of the function reaches, without their arguments. A name alone can
   refuse a value that would work, and only when the function uses that type. Without
   arguments, a type that grows has a finite number of names.

`#([], fn(x: Int) { x })` is accepted, as today. `List` is not in a rec group, so a
function that takes a list is accepted too.

**`OnceValue::Function`** is only for a value whose type is a function. A later program
then knows by the type whether to make the value again. `let e = NoEv` is computed
once, as any data. After `const o = On(id)`, `let p = o`, accepted today, asks for an
annotation.

## Options

- **Look at the value after it is computed**: it also accepts `make()`, but the error of
  the others comes after the effects, and the page needs a change in srepl. A reviewer
  made the prototype. Refused by the user.
- **Refuse any function in a value with an open part**: one question, but it refuses
  `#([], fn(x: Int) { x })`, whose representation is the same. Refused by the user.
- **Only the type**, as today: refuses a value with no function.

## What a review of the first draft found

It was about the value and not the expression. About 30 values were read at four
types, with the refusal taken out. Every illegal cast had a function in the value, and
no value without one failed. What a closure captured, and a `Dynamic`, are harmless.
The rec group shows a failure only when the function names the type at two types.

## Steps

Each test is seen failing first.

1. Fork: question 2, which fixes the two illegal casts, in a commit of its own.
2. Fork: question 1 of the expression, and `OnceValue::Function`.
3. sgleam: `Cargo.lock` and the tests with the inputs above.
4. Both: every suite, and the cost of a `let` before and after.
