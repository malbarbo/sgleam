//// What `echo` and `string.inspect` print on the WebAssembly target. The
//// compilation of the user's package calls `print` for each `echo`, and
//// `show` for each `string.inspect`.

import gleam/dynamic.{type Dynamic}
import gleam/int
import gleam/list
import gleam/option.{type Option, None, Some}
import gleam/string
import gleam/wasm/reflect.{type Field, Field}
import sgleam/color.{type Color}
import sgleam/internal/path
import sgleam/internal/wasi
import sgleam/style

/// Prints the place of an `echo`, its message, and `value` on stdout, as
/// the JavaScript target prints them.
pub fn print(
  file: String,
  line: Int,
  message: Option(String),
  value: Dynamic,
) -> Nil {
  print_at(place(file, line), message, value)
}

/// The place of an `echo`, in the file of the user.
pub fn place(file: String, line: Int) -> String {
  path.to_user(file) <> ":" <> int.to_string(line)
}

/// As `print`, for an `echo` at `place`.
pub fn print_at(place: String, message: Option(String), value: Dynamic) -> Nil {
  let message = case message {
    Some(message) -> " " <> message
    None -> ""
  }
  wasi.println(place <> message)
  wasi.println(show(value))
}

/// The text of `value`, as the JavaScript target shows it. A color or a
/// style shows as an expression the user could write, at any depth.
pub fn show(value: Dynamic) -> String {
  show_with(value, [])
}

/// As `show`, where a color or a style shows with the name that `names` gives to
/// its module, by the short name of the module.
pub fn show_with(value: Dynamic, names: List(#(String, String))) -> String {
  let show = show_with(_, names)
  case reflect.view(value) {
    reflect.Record(type_: reflect.Type("sgleam/color", "Color"), ..) ->
      rename(color.to_source(to_color(value)), names)
    reflect.Record(type_: reflect.Type("sgleam/style", "Style"), ..) ->
      rename(style.to_source(to_style(value)), names)
    // The fields are functions of the library.
    reflect.Record(type_: reflect.Type("sgleam/world", "World"), ..) ->
      "//world"
    reflect.Record(type_: reflect.Type("sgleam/world", "Animation"), ..) ->
      "//animation"
    reflect.Record(type_: reflect.Type("sgleam/mworld", "MultiWorld"), ..) ->
      "//mworld"
    reflect.Record(constructor:, fields: [_, ..] as fields, ..) ->
      constructor
      <> "("
      <> string.join(list.map(fields, show_field(_, show)), ", ")
      <> ")"
    reflect.Tuple(items) ->
      "#(" <> string.join(list.map(items, show), ", ") <> ")"
    reflect.Cons(..) ->
      "[" <> string.join(list.map(items(value), show), ", ") <> "]"
    reflect.Entry(..) -> {
      // The runtime sorts the entries by the text of their keys, so the
      // text does not depend on the order of insertion.
      let entries =
        entries(value)
        |> list.map(fn(entry) { #(show(entry.0), show(entry.1)) })
        |> list.sort(fn(a, b) { string.compare(a.0, b.0) })
        |> list.map(fn(entry) { "#(" <> entry.0 <> ", " <> entry.1 <> ")" })
      "dict.from_list([" <> string.join(entries, ", ") <> "])"
    }
    _ -> reflect.inspect(value)
  }
}

/// `source` with the names of the modules in `names`. In what the library
/// writes, only a module and the integer part of a number come before a dot.
fn rename(source: String, names: List(#(String, String))) -> String {
  string.split(source, ".")
  |> rename_loop(names, [])
  |> string.join(".")
}

fn rename_loop(
  pieces: List(String),
  names: List(#(String, String)),
  renamed: List(String),
) -> List(String) {
  case pieces {
    // What comes after the last dot has no module.
    [] | [_] -> list.reverse(list.append(pieces, renamed))
    [piece, ..pieces] -> {
      let piece = case
        list.find(names, fn(name) { string.ends_with(piece, name.0) })
      {
        Ok(#(short, name)) ->
          string.drop_end(piece, string.length(short)) <> name
        Error(Nil) -> piece
      }
      rename_loop(pieces, names, [piece, ..renamed])
    }
  }
}

fn show_field(field: Field, show: fn(Dynamic) -> String) -> String {
  case field {
    Field(label: Some(label), value:) -> label <> ": " <> show(value)
    Field(label: None, value:) -> show(value)
  }
}

/// The items of the list `value`.
fn items(value: Dynamic) -> List(Dynamic) {
  items_loop(value, [])
}

// A call for each item would go past the limit of nested calls in a long
// list.
fn items_loop(value: Dynamic, items: List(Dynamic)) -> List(Dynamic) {
  case reflect.view(value) {
    reflect.Cons(first:, rest:) -> items_loop(rest, [first, ..items])
    _ -> list.reverse(items)
  }
}

/// The keys and the values of the dict `value`.
fn entries(value: Dynamic) -> List(#(Dynamic, Dynamic)) {
  entries_loop(value, [])
}

fn entries_loop(
  value: Dynamic,
  entries: List(#(Dynamic, Dynamic)),
) -> List(#(Dynamic, Dynamic)) {
  case reflect.view(value) {
    reflect.Entry(key:, value:, rest:) ->
      entries_loop(rest, [#(key, value), ..entries])
    _ -> list.reverse(entries)
  }
}

// The functions below read a value of a type of sgleam, whose fields the
// type fixes, so a field of another kind is a bug of this module.

fn to_color(value: Dynamic) -> Color {
  case reflect.view(value) {
    reflect.Record(constructor: "Rgb", fields: [r, g, b, a], ..) ->
      color.rgba(
        to_int(r.value),
        to_int(g.value),
        to_int(b.value),
        to_float(a.value),
      )
    _ -> color.none
  }
}

fn to_style(value: Dynamic) -> style.Style {
  let assert reflect.Record(fields: [f1, f2, f3, f4, f5, f6, f7, f8, f9], ..) =
    reflect.view(value)
  style.new(
    to_option(f1.value, to_color),
    to_option(f2.value, to_float),
    to_option(f3.value, to_fill_rule),
    to_option(f4.value, to_color),
    to_option(f5.value, to_line_cap),
    to_option(f6.value, to_line_join),
    to_option(f7.value, to_float),
    to_option(f8.value, to_float),
    to_option(f9.value, fn(value) { list.map(items(value), to_float) }),
  )
}

fn to_option(value: Dynamic, to: fn(Dynamic) -> a) -> Option(a) {
  case reflect.view(value) {
    reflect.Record(constructor: "Some", fields: [field], ..) ->
      Some(to(field.value))
    _ -> None
  }
}

fn to_int(value: Dynamic) -> Int {
  let assert reflect.Int(n) = reflect.view(value)
  n
}

fn to_float(value: Dynamic) -> Float {
  let assert reflect.Float(x) = reflect.view(value)
  x
}

fn to_fill_rule(value: Dynamic) -> style.FillRule {
  case constructor(value) {
    "NonZero" -> style.NonZero
    "EvenOdd" -> style.EvenOdd
    other -> panic as { "not a FillRule: " <> other }
  }
}

fn to_line_cap(value: Dynamic) -> style.LineCap {
  case constructor(value) {
    "CapButt" -> style.CapButt
    "CapRound" -> style.CapRound
    "CapSquare" -> style.CapSquare
    other -> panic as { "not a LineCap: " <> other }
  }
}

fn to_line_join(value: Dynamic) -> style.LineJoin {
  case constructor(value) {
    "JoinBevel" -> style.JoinBevel
    "JoinMiter" -> style.JoinMiter
    "JoinRound" -> style.JoinRound
    other -> panic as { "not a LineJoin: " <> other }
  }
}

/// The name of the constructor of `value`, a record with no fields.
fn constructor(value: Dynamic) -> String {
  let assert reflect.Record(constructor:, fields: [], ..) = reflect.view(value)
  constructor
}
