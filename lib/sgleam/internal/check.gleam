//// Runs the checks of `sgleam/check`. The compilation of the user's package
//// makes each call of a function of `sgleam/check` call the function here with
//// the same name, with the file, the function and the line of the call, and
//// each argument in a function.

import gleam/float
import gleam/list
import gleam/option.{Some}
import gleam/string
import gleam/wasm/failure.{type Failure}
import sgleam/image.{type Image}
import sgleam/internal/display
import sgleam/internal/host
import sgleam/internal/report
import sgleam/internal/tests
import sgleam/internal/wasi

pub fn eq(
  file: String,
  function: String,
  line: Int,
  a: fn() -> x,
  b: fn() -> x,
) -> Bool {
  use <- run(file, function, line)
  let a = a()
  let b = b()
  use <- compared(a == b)
  [Text("Actual  ", string.inspect(a)), Text("Expected", string.inspect(b))]
}

pub fn approx(
  file: String,
  function: String,
  line: Int,
  a: fn() -> Float,
  b: fn() -> Float,
  tolerance: fn() -> Float,
) -> Bool {
  use <- run(file, function, line)
  let a = a()
  let b = b()
  let tolerance = tolerance()
  use <- compared(float.absolute_value(a -. b) <=. tolerance)
  [
    Text("Actual   ", string.inspect(a)),
    Text("Expected ", string.inspect(b)),
    Text("Tolerance", string.inspect(tolerance)),
  ]
}

pub fn same(
  file: String,
  function: String,
  line: Int,
  a: fn() -> Image,
  b: fn() -> Image,
) -> Bool {
  use <- run(file, function, line)
  let a = a()
  let b = b()
  use <- compared(image.same(a, b))
  [Drawing("Actual  ", a), Drawing("Expected", b)]
}

pub fn true(
  file: String,
  function: String,
  line: Int,
  val: fn() -> Bool,
) -> Bool {
  eq(file, function, line, val, fn() { True })
}

pub fn false(
  file: String,
  function: String,
  line: Int,
  val: fn() -> Bool,
) -> Bool {
  eq(file, function, line, val, fn() { False })
}

/// A value that a failed check shows, after its label.
@internal
pub type Shown {
  Text(label: String, text: String)
  Drawing(label: String, image: Image)
}

/// The values to show if `passes` is `False`.
fn compared(
  passes: Bool,
  shown: fn() -> List(Shown),
) -> Result(Nil, List(Shown)) {
  case passes {
    True -> Ok(Nil)
    False -> Error(shown())
  }
}

/// Runs `compare`, counts what it gives and prints what failed. A failure inside
/// `compare` is an error of the check, and the program goes on after it. It has
/// no type variables, so the programs of a session of the REPL share it. Inside
/// `host.repl_quiet`, the check has run before, so it only gives its result.
@internal
pub fn run(
  file: String,
  function: String,
  line: Int,
  compare: fn() -> Result(Nil, List(Shown)),
) -> Bool {
  let quiet = host.repl_is_quiet()
  case failure.isolate(compare) {
    Ok(Ok(Nil)) if quiet -> True
    _ if quiet -> False
    Ok(Ok(Nil)) -> {
      tests.count_success()
      True
    }
    Ok(Error(shown)) -> {
      let indent = tests.indent()
      let place = {
        use <- host.user_place(file, line)
        tests.location(file, function, line)
      }
      wasi.println(indent <> "Failure at " <> place)
      list.each(shown, show(_, indent <> "  "))
      tests.count_failure()
      False
    }
    Error(failure) -> {
      print_error(failure, file, function, line)
      tests.count_error()
      False
    }
  }
}

/// An image draws under its label, and goes out as text where nothing draws.
fn show(shown: Shown, indent: String) -> Nil {
  case shown {
    Text(label:, text:) -> wasi.println(indent <> label <> ": " <> text)
    Drawing(label:, image:) ->
      case host.prints_images() {
        True -> {
          wasi.println(indent <> label <> ":")
          display.print_image(image)
        }
        False -> wasi.println(indent <> label <> ": " <> string.inspect(image))
      }
  }
}

/// Prints `failure`, of the check at `line`. A stack overflow has no location,
/// so it shows the one of the check.
fn print_error(
  failure: Failure,
  file: String,
  function: String,
  line: Int,
) -> Nil {
  let failure = case failure.kind {
    failure.StackOverflow ->
      failure.Failure(
        ..failure,
        file:,
        function:,
        line:,
        message: Some("Maximum call stack size exceeded"),
      )
    _ -> failure
  }
  let place = tests.location(failure.file, failure.function, failure.line)
  report.print_error(failure, place, indent: tests.indent())
}
