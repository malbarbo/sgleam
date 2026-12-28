//// What a program of the REPL prints on the WebAssembly target, as on the
//// JavaScript target. The compilation of an input makes `start` run each
//// `main`, `echo` call `print`, and `string.inspect` call `show`.

import gleam/dynamic.{type Dynamic}
import gleam/dynamic/decode
import gleam/list
import gleam/option.{type Option}
import gleam/result
import gleam/string
import gleam/wasm/failure.{type Failure}
import gleam/wasm/global
import sgleam/internal/host
import sgleam/internal/inspect
import sgleam/internal/report
import sgleam/internal/start
import sgleam/internal/wasi

/// The first program of a session, which only has what the others share.
pub fn main() -> Nil {
  Nil
}

/// Runs `main` with `run`, which has no type variables.
pub fn start(main: fn() -> a) -> Nil {
  run(fn() {
    let _ = main()
    Nil
  })
}

/// As `start.start`, with the place of a failure in the input of the user.
@internal
pub fn run(main: fn() -> Nil) -> Nil {
  // The names of an earlier input stay when a stack overflow or a Ctrl-C stops
  // its print.
  set_names([])
  start.start_with(main, report)
}

fn report(failure: Failure) -> Nil {
  case host.repl_place(failure.file, failure.line) {
    host.File -> start.report(failure)
    host.Input(place) -> report.print(failure, "Error at " <> place, indent: "")
    // The repl wrote that line, so there is nowhere to point at.
    host.Written(_) -> report.print_without_place(failure, indent: "")
  }
}

/// As `inspect.print`, with the place of the `echo` in the input of the user. It
/// prints nothing inside `quiet`.
pub fn print(
  file: String,
  line: Int,
  message: Option(String),
  value: Dynamic,
) -> Nil {
  case host.repl_is_quiet() {
    True -> Nil
    False -> {
      let place = case host.repl_place(file, line) {
        host.File -> inspect.place(file, line)
        host.Input(place) | host.Written(place) -> place
      }
      inspect.print_at(place, message, value)
    }
  }
}

/// Reads with `read` the value that a `let` bound, where an `echo` prints
/// nothing. A value whose type has a variable is computed again for each type,
/// and what its expression prints came out when the `let` ran.
pub fn quiet(read: fn() -> a) -> a {
  host.repl_quiet(read)
}

/// Prints `value`. `names` has the name that the session gives to a module, by
/// its short name, as `#("color", "c")` after an `import sgleam/color as c`.
pub fn print_value(value: a, names: List(#(String, String))) -> Nil {
  // `show` has no other way to receive the names, and only the hook of
  // `string.inspect` makes a `Dynamic` of any value.
  set_names(names)
  print_text(string.inspect(value))
}

/// Prints `text`, the one of the value of `print_value`.
@internal
pub fn print_text(text: String) -> Nil {
  set_names([])
  wasi.println(text)
}

/// As `inspect.show`, with the names that `print_value` receives while it
/// prints. An `echo` prints the short names.
pub fn show(value: Dynamic) -> String {
  inspect.show_with(value, names())
}

const names_key = "sgleam/repl_names"

/// Gives `names` to `show`, see `print_value`.
@internal
pub fn set_names(names: List(#(String, String))) -> Nil {
  let names =
    list.map(names, fn(name) {
      dynamic.array([dynamic.string(name.0), dynamic.string(name.1)])
    })
  global.set(names_key, dynamic.list(names))
}

fn names() -> List(#(String, String)) {
  let name = {
    use short <- decode.field(0, decode.string)
    use name <- decode.field(1, decode.string)
    decode.success(#(short, name))
  }
  global.get(names_key)
  |> result.map(decode.run(_, decode.list(name)))
  |> result.map(result.unwrap(_, []))
  |> result.unwrap([])
}
