//// What `echo` and `string.inspect` print. The compilation of the user's
//// package calls `print` for each `echo`, and `show` for each
//// `string.inspect`.

import gleam/dynamic.{type Dynamic}
import gleam/int
import gleam/list
import gleam/option.{type Option, None, Some}
import gleam/string
import gleam/wasm/reflect.{type Field}
import sgleam/color.{type Color}
import sgleam/internal/path
import sgleam/internal/wasi
import sgleam/style

/// Prints the place of an `echo`, its message, and `value` on stdout.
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

/// The text of `value`. A color or a style shows as an expression the user
/// could write, at any depth.
pub fn show(value: Dynamic) -> String {
  show_with(value, [])
}

/// As `show`, where a color or a style shows with the name that `names` gives to
/// its module, by the short name of the module.
pub fn show_with(value: Dynamic, names: List(#(String, String))) -> String {
  append(value, "", [], names)
}

/// What comes after a value, inside the one that holds it.
type Rest {
  /// The other items of a tuple.
  Items(List(Dynamic))
  /// The rest of a list.
  Tail(Dynamic)
  /// The other fields of a record.
  Fields(List(Field))
  /// The other entries of a dict, with the text of their keys.
  Entries(List(#(String, Dynamic)))
}

/// `text` followed by the text of `value` and of what is in `rest`, from the
/// innermost value to the outermost.
///
/// `append` and `append_rest` make only tail calls, so the depth of a value
/// takes no stack, and `text` only grows at its end, which does not copy it.
fn append(
  value: Dynamic,
  text: String,
  rest: List(Rest),
  names: List(#(String, String)),
) -> String {
  case reflect.view(value) {
    reflect.Record(type_: reflect.Type("sgleam/color", "Color"), ..) -> {
      let source = rename(color.to_source(to_color(value)), names)
      append_rest(text <> source, rest, names)
    }
    reflect.Record(type_: reflect.Type("sgleam/style", "Style"), ..) -> {
      let source = rename(style.to_source(to_style(value)), names)
      append_rest(text <> source, rest, names)
    }
    // The fields are functions of the library.
    reflect.Record(type_: reflect.Type("sgleam/world", "World"), ..) ->
      append_rest(text <> "//world", rest, names)
    reflect.Record(type_: reflect.Type("sgleam/world", "Animation"), ..) ->
      append_rest(text <> "//animation", rest, names)
    reflect.Record(type_: reflect.Type("sgleam/mworld", "MultiWorld"), ..) ->
      append_rest(text <> "//mworld", rest, names)
    reflect.Record(constructor:, fields: [field, ..fields], ..) -> {
      let text = append_label(text <> constructor <> "(", field)
      append(field.value, text, [Fields(fields), ..rest], names)
    }
    reflect.Tuple([]) -> append_rest(text <> "#()", rest, names)
    reflect.Tuple([item, ..items]) ->
      append(item, text <> "#(", [Items(items), ..rest], names)
    reflect.Cons(first:, rest: tail) ->
      append(first, text <> "[", [Tail(tail), ..rest], names)
    reflect.Entry(..) -> {
      // The runtime sorts the entries by the text of their keys, so the
      // text does not depend on the order of insertion. The order needs the text
      // of each key apart, so only a dict in the key of another one takes stack.
      let entries =
        entries(value)
        |> list.map(fn(entry) { #(show_with(entry.0, names), entry.1) })
        |> list.sort(fn(a, b) { string.compare(a.0, b.0) })
      append_entries(text <> "dict.from_list([", entries, rest, names)
    }
    _ -> append_rest(text <> reflect.inspect(value), rest, names)
  }
}

/// `text`, which ends with a value, followed by the text of what is in `rest`.
fn append_rest(
  text: String,
  rest: List(Rest),
  names: List(#(String, String)),
) -> String {
  case rest {
    [] -> text
    [Items([]), ..rest] | [Fields([]), ..rest] ->
      append_rest(text <> ")", rest, names)
    [Items([item, ..items]), ..rest] ->
      append(item, text <> ", ", [Items(items), ..rest], names)
    [Fields([field, ..fields]), ..rest] -> {
      let text = append_label(text <> ", ", field)
      append(field.value, text, [Fields(fields), ..rest], names)
    }
    [Tail(tail), ..rest] ->
      case reflect.view(tail) {
        reflect.Cons(first:, rest: tail) ->
          append(first, text <> ", ", [Tail(tail), ..rest], names)
        _ -> append_rest(text <> "]", rest, names)
      }
    [Entries([]), ..rest] -> append_rest(text <> ")])", rest, names)
    [Entries(entries), ..rest] ->
      append_entries(text <> "), ", entries, rest, names)
  }
}

/// `text` followed by the first of `entries`, by the others and by `rest`.
fn append_entries(
  text: String,
  entries: List(#(String, Dynamic)),
  rest: List(Rest),
  names: List(#(String, String)),
) -> String {
  case entries {
    [] -> append_rest(text <> "])", rest, names)
    [#(key, value), ..entries] -> {
      let text = text <> "#(" <> key <> ", "
      append(value, text, [Entries(entries), ..rest], names)
    }
  }
}

fn append_label(text: String, field: Field) -> String {
  case field.label {
    Some(label) -> text <> label <> ": "
    None -> text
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
