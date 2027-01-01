# Refuse a `let` of the REPL by what its program makes

Status: done on 2027-01-01, from c2bfab524 to c84c8df76, and in the fork of Gleam from
5f3ffd352 to 38ebdcd17

The user approved it on 2027-01-01.

A subagent reviewed the draft of 21bed0de4, which looked at the expression. It wrote
that walk, and found a smaller way that accepts more (Design), two ways to an illegal
cast in its own first versions, and that comparing names refuses a value that has to
be accepted. It read 119 values at five types, with both `Int`s and in the three modes
of the tests: none was accepted and failed. The author read the code, and ran 31
inputs in the REPL of the prototype.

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

The compiler generates the program of the input before it runs, and it records the
constructors that the program makes values of (`constructors.rs`). So `Never` is
searched in the type, as today, but **a constructor that the program does not use has
no part in the value**. `make()` of the type `Cfg(a)` is accepted when its code makes no
`On`, and refused when it can make one.

After the code is generated, and before it runs, each part of the type with `Never` is
looked at, and the error is the one of today when:

1. **the part is a function**; or
2. **the part has another wasm type at another type**. It is so when a function names
   it at two types, and the compiler compares the wasm types themselves. This takes
   the place of `is_in_group_of_function`, and `field_types` goes away.

A part that comes from an earlier input passed this in its own `let`. But a function
with an open type is an exception of the rule, so **its code is generated again in each
program that uses it**. Without this, after `let k = fn(f) { On(f) }`, the program of
`let e = k(fn(x) { x })` would not show that it makes an `On`. Nothing runs again.

`#([], fn(x: Int) { x })` is accepted, as today.

**Only a value whose type is a function is made again.** The REPL tells if the
expression is a `fn` or a name, and the compiler looks at the type, as a later program
does. `let e = NoEv` is computed
once, as any data. After `const o = On(id)`, `let p = o`, accepted today, asks for an
annotation.

The prototype adds 87 lines to the fork and takes out 78, and changes 3 in sgleam,
without the tests.

Still refused, though it would work: a function with only its result open inside
another value, as `#(fn(_: Int) { NoEv }, 1)`; a dict whose open function was deleted; and
code that makes an `On` and discards it. An annotation solves each.

## Options

- **Look at the expression**, as the draft said: about 300 lines, with a rule for each
  form, and it still refuses `make()` and `dict.insert(..)` with a `NoEv`. Refused.
- **Compare the names of the types** in question 2: refuses
  `#([], fn(p: #(Int, Int)) { p.0 })`. Refused.
- **Look at the value after it is computed**: the error comes after the effects, and
  the page needs a change in srepl. A reviewer made the prototype. Refused by the
  user.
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

1. Fork: the wasm type of a part at another type, which fixes the two illegal casts,
   in a commit of its own.
2. Fork: the constructors that the program uses, the code of a function in each
   program, and which values are made again. `function_with_an_open_type_in_a_value` accepts
   `Empty` and `Stop`, and `functions_are_equal_between_programs` needs annotations.
3. sgleam: `Cargo.lock` and the tests with the inputs above.
4. Both: every suite, the page, and the cost of a `let` before and after.

## What landed

- The design, in both projects. The five inputs of "The problem" are accepted, and the
  two illegal casts are errors before the input runs.
- `/code-review` found nothing important. `/simplify` moved to the compiler the whole
  decision of what is made again: the REPL told it, and the compiler trusted it, so a
  mistake skipped the check.
- An input costs the same as before, in `engine/benches/session.rs`: about 26 million
  instructions for a `let` of a function, and 19 for `1 + 1`.
- Every suite of both passed, with the backend in its three modes, and the tests of the
  REPL on the engine of the page, under Deno. No browser was opened.
