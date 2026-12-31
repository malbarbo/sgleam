//// Runs the tests of a program on the WebAssembly target. The launcher of
//// `sgleam wasm-test` calls `run`, and the compilation of the user's package
//// calls `run_assert` for each `assert`.

import gleam/dynamic
import gleam/dynamic/decode
import gleam/int
import gleam/list
import gleam/result
import gleam/string
import gleam/wasm/failure.{type Failure}
import gleam/wasm/global
import sgleam/internal/path
import sgleam/internal/report
import sgleam/internal/wasi

/// The file and the function of the test that is running, or `Nil`.
const running = "sgleam/internal/tests/running"

const successes = "sgleam/internal/tests/successes"

const failures = "sgleam/internal/tests/failures"

const errors = "sgleam/internal/tests/errors"

/// Runs `assertion`, an `assert` of the user's code in `function` of `file`,
/// on the WebAssembly target. The compiler also gives its line, which a
/// failure already has. In the function of the test that is running, a true
/// `assert` is a success, a false one is a failure, and a failure in its
/// expression is an error. The test goes on to the next `assert` in every
/// case. Anywhere else, a false `assert` stops the function that has it, as on
/// the JavaScript target, so the code after it never runs with what the
/// `assert` rules out.
pub fn run_assert(
  file: String,
  function: String,
  _line: Int,
  assertion: fn() -> Nil,
) -> Nil {
  let here = #(path.to_user(file), function)
  case current() {
    Ok(running) if running == here ->
      case failure.isolate(assertion) {
        Ok(Nil) -> count_success()
        Error(failure) ->
          // The `assert` of a function that the expression calls is also an
          // `Assert`, but the test did not compare anything.
          case
            failure.kind == failure.Assert
            && #(path.to_user(failure.file), failure.function) == here
          {
            True -> {
              print("Failure", failure)
              count_failure()
            }
            False -> report_error(failure)
          }
      }
    _ -> assertion()
  }
}

/// Runs each test, a file, the name of a function and the function, as
/// `sgleam test` runs the `_examples` functions on the JavaScript target.
/// A failure in the function outside an `assert` is an error, and ends the
/// test. Returns `True` if every test passed, `False` otherwise. It prints
/// nothing when there are no tests.
pub fn run(tests: List(#(String, String, fn() -> Nil))) -> Bool {
  case tests {
    [] -> True
    _ -> {
      // This prints before the test runs, so a test that hangs still says
      // where.
      wasi.println("Running tests...")
      list.each(tests, fn(test_) {
        let #(file, function, test_) = test_
        wasi.println("  " <> file <> "/" <> function)
        global.set(
          running,
          dynamic.list([dynamic.string(file), dynamic.string(function)]),
        )
        case failure.isolate(test_) {
          Ok(Nil) -> Nil
          Error(failure) -> report_error(failure)
        }
      })
      global.set(running, dynamic.nil())
      let successes = counted(successes)
      let failures = counted(failures)
      let errors = counted(errors)
      wasi.println(
        plural(successes + failures + errors, "test", "tests")
        <> ", "
        <> plural(successes, "success", "successes")
        <> ", "
        <> plural(failures, "failure", "failures")
        <> " and "
        <> plural(errors, "error", "errors")
        <> ".",
      )
      failures + errors == 0
    }
  }
}

/// The file and the function of the test that is running.
fn current() -> Result(#(String, String), Nil) {
  use value <- result.try(global.get(running))
  case decode.run(value, decode.list(decode.string)) {
    Ok([file, function]) -> Ok(#(file, function))
    _ -> Error(Nil)
  }
}

@internal
pub fn count_success() -> Nil {
  count(successes)
}

@internal
pub fn count_failure() -> Nil {
  count(failures)
}

@internal
pub fn count_error() -> Nil {
  count(errors)
}

fn count(key: String) -> Nil {
  global.set(key, dynamic.int(counted(key) + 1))
}

fn counted(key: String) -> Int {
  global.get(key)
  |> result.try(fn(value) {
    decode.run(value, decode.int) |> result.replace_error(Nil)
  })
  |> result.unwrap(0)
}

/// Prints and counts an error in the test that is running.
fn report_error(failure: Failure) -> Nil {
  case failure.kind {
    failure.StackOverflow -> print_stack_overflow()
    _ -> print("Error", failure)
  }
  count_error()
}

/// Prints the calls of a stack overflow, which has no location of its own.
fn print_stack_overflow() -> Nil {
  wasi.stack_overflow()
  |> string.split("\n")
  |> list.each(fn(line) { wasi.println("    " <> line) })
}

/// Prints `failure` under the name of the test that is running, as `kind at` its
/// location.
fn print(kind: String, failure: Failure) -> Nil {
  let place = location(failure.file, failure.function, failure.line)
  report.print(failure, kind <> " at " <> place, indent: indent())
}

/// What comes before a line under the name of the test that is running.
@internal
pub fn indent() -> String {
  case current() {
    Ok(_) -> "    "
    Error(Nil) -> ""
  }
}

/// The line `line` of `function` of `file`, with only what the name of the test
/// that is running does not already say. A constant has no function, and only
/// the file is known.
@internal
pub fn location(file: String, function: String, line: Int) -> String {
  let user_file = path.to_user(file)
  case current() {
    _ if function == "" -> user_file
    Ok(#(test_file, test_function)) if test_file == user_file ->
      case test_function == function {
        True -> "line " <> int.to_string(line)
        False -> function <> ":" <> int.to_string(line)
      }
    _ -> report.place(file, function, line)
  }
}

fn plural(n: Int, one: String, many: String) -> String {
  int.to_string(n)
  <> " "
  <> case n {
    1 -> one
    _ -> many
  }
}
