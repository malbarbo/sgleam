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

/// The test that `run` is running: the file and the function.
const test_file = "sgleam/internal/tests/file"

const test_function = "sgleam/internal/tests/function"

const successes = "sgleam/internal/tests/successes"

const failures = "sgleam/internal/tests/failures"

const errors = "sgleam/internal/tests/errors"

/// Runs `assertion`, an `assert` of the user's code in `function` of `file`,
/// on the WebAssembly target. The compiler also gives its line, which a
/// failure already has. In the function of the test that is
/// running, a true `assert` is a success, a false one is a failure, and a
/// failure in its expression is an error. The test goes on to the next
/// `assert` in every case. Anywhere else, a false `assert` stops the function
/// that has it, as on the JavaScript target, so the code after it never runs
/// with what the `assert` rules out.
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
        Ok(Nil) -> count(successes)
        Error(failure) if failure.kind == failure.StackOverflow -> {
          print_stack_overflow()
          count(errors)
        }
        Error(failure) ->
          // The `assert` of a function that the expression calls is also an
          // `Assert`, but the test did not compare anything.
          case
            failure.kind == failure.Assert
            && #(path.to_user(failure.file), failure.function) == here
          {
            True -> {
              print("Failure", failure, running)
              count(failures)
            }
            False -> {
              print("Error", failure, running)
              count(errors)
            }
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
        global.set(test_file, dynamic.string(file))
        global.set(test_function, dynamic.string(function))
        case failure.isolate(test_) {
          Ok(Nil) -> Nil
          Error(failure) if failure.kind == failure.StackOverflow -> {
            print_stack_overflow()
            count(errors)
          }
          Error(failure) -> {
            print("Error", failure, #(file, function))
            count(errors)
          }
        }
      })
      global.set(test_file, dynamic.nil())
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
  let string = fn(key) {
    global.get(key)
    |> result.try(fn(value) {
      decode.run(value, decode.string) |> result.replace_error(Nil)
    })
  }
  use file <- result.try(string(test_file))
  use function <- result.map(string(test_function))
  #(file, function)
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

/// Prints the calls of a stack overflow, which has no location of its own.
fn print_stack_overflow() -> Nil {
  wasi.stack_overflow()
  |> string.split("\n")
  |> list.each(fn(line) { wasi.println("    " <> line) })
}

/// Prints `failure` under the name of `running`, as `kind at` its location.
fn print(kind: String, failure: Failure, running: #(String, String)) -> Nil {
  let title = kind <> " at " <> location(failure, running)
  report.print(failure, title, indent: "    ")
}

/// Where `failure` is, with only what the name of `running` does not already
/// say.
fn location(failure: Failure, running: #(String, String)) -> String {
  let #(test_file, test_function) = running
  let line = int.to_string(failure.line)
  case
    path.to_user(failure.file) == test_file,
    failure.function == test_function
  {
    True, True -> "line " <> line
    True, False -> failure.function <> ":" <> line
    False, _ -> report.place(failure)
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
