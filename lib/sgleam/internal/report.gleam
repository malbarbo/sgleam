//// What a failure prints on the WebAssembly target, as on the JavaScript
//// target.

import gleam/int
import gleam/list
import gleam/option
import gleam/wasm/failure.{type Asserted, type Failure}
import sgleam/internal/host
import sgleam/internal/inspect
import sgleam/internal/path
import sgleam/internal/wasi

/// Prints `title`, and under it the message of `failure` and the values that
/// explain it. Each line starts with `indent`.
pub fn print(failure: Failure, title: String, indent indent: String) -> Nil {
  case host.is_failure(failure) {
    True -> print_without_place(failure, indent:)
    False -> {
      wasi.println(indent <> title)
      wasi.println(indent <> "  " <> message(failure))
      print_details(failure, indent)
    }
  }
}

/// As `print`, for a failure in a place that the user does not know.
pub fn print_without_place(failure: Failure, indent indent: String) -> Nil {
  wasi.println(indent <> "Error: " <> message(failure))
  print_details(failure, indent)
}

fn message(failure: Failure) -> String {
  option.lazy_unwrap(failure.message, fn() {
    failure.default_message(failure.kind)
  })
}

fn print_details(failure: Failure, indent: String) -> Nil {
  list.each(details(failure), fn(detail) {
    wasi.println(indent <> "  " <> detail.0 <> ": " <> detail.1)
  })
}

/// The file, the function and the line of `failure`.
pub fn place(failure: Failure) -> String {
  path.to_user(failure.file)
  <> " ("
  <> failure.function
  <> ":"
  <> int.to_string(failure.line)
  <> ")"
}

/// The values that explain `failure`, by name.
fn details(failure: Failure) -> List(#(String, String)) {
  case failure.details {
    failure.LetAssertValue(value) -> [#("value", inspect.show(value))]
    failure.BinaryOperator(operator:, left:, right:) -> [
      #("operator", operator),
      #("left", asserted(left)),
      #("right", asserted(right)),
    ]
    failure.FunctionCall(arguments) ->
      list.index_map(arguments, fn(argument, i) {
        #("argument " <> int.to_string(i + 1), asserted(argument))
      })
    // The value of a plain expression is always `False`.
    failure.Expression(_) | failure.NoDetails -> []
  }
}

fn asserted(expression: Asserted) -> String {
  case expression {
    failure.Evaluated(value:, ..) -> inspect.show(value)
    failure.Unevaluated -> "not evaluated"
  }
}
