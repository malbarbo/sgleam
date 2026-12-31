//// The functions of the host of sgleam, on the WebAssembly target, that need
//// sinteract: they measure, draw and show the images. An image goes to them
//// in the bytes that `sgleam/image` writes, which `engine/src/scene/encoded.rs`
//// describes and reads.
////
//// Each function of the host returns 0, or 1 when it fails, and then the
//// answer of the host is the message of the failure, which ends the program
//// as a `panic` does. It returns 2 when it fails after a Stop. A result with a fixed size goes to an address that the
//// program gives, and any other one is the answer.

import gleam/bit_array
import gleam/list
import gleam/result
import gleam/wasm.{type I32}
import gleam/wasm/failure.{type Failure}
import gleam/wasm/memory

/// The least x, the least y, the greatest x and the greatest y of the path of
/// the encoded `commands`.
pub fn path_box(commands: BitArray) -> #(Float, Float, Float, Float) {
  let box = {
    use address, size <- with_bytes(commands)
    use box <- with_result(32)
    host_path_box(address, size, box)
  }
  let assert <<min_x:float, min_y:float, max_x:float, max_y:float>> = box
  #(min_x, min_y, max_x, max_y)
}

/// The width and the height of the encoded `text`, with its font.
pub fn text_metrics(text: BitArray) -> #(Float, Float) {
  let size = {
    use address, size <- with_bytes(text)
    use metrics <- with_result(16)
    host_text_metrics(address, size, metrics)
  }
  let assert <<width:float, height:float>> = size
  #(width, height)
}

/// The svg of the encoded `image` on a canvas of `width` by `height`.
pub fn image_to_svg(image: BitArray, width: Float, height: Float) -> String {
  use address, size <- with_bytes(image)
  check(host_image_to_svg(address, size, width, height))
  text_answer()
}

/// The width, the height and the number of the image in `data_uri`, or an error
/// when the data URI holds no image.
pub fn load_image(data_uri: String) -> Result(#(Float, Float, Int), Nil) {
  let image = {
    use address, size <- with_bytes(<<data_uri:utf8>>)
    use image <- with_result(21)
    host_load_image(address, size, image)
  }
  case image {
    <<1, number:32, width:float, height:float>> -> Ok(#(width, height, number))
    _ -> Error(Nil)
  }
}

/// Returns `True` if the encoded images `a` and `b` draw the same pixels on a
/// canvas of `width` by `height`, `False` otherwise.
pub fn same_pixels(
  a: BitArray,
  b: BitArray,
  width: Float,
  height: Float,
) -> Bool {
  let same = {
    use a, a_size <- with_bytes(a)
    use b, b_size <- with_bytes(b)
    use same <- with_result(1)
    host_same_pixels(a, a_size, b, b_size, width, height, same)
  }
  same == <<1>>
}

/// Prints the encoded `image` in the terminal, on a canvas of `size`, a width
/// and a height. Returns `True` if there is a terminal that shows it, `False`
/// otherwise.
pub fn print_image(image: BitArray, size: #(Float, Float)) -> Bool {
  use address, bytes, shown <- shows(image)
  host_print_image(address, bytes, size.0, size.1, shown)
}

/// Returns `True` if `print_image` has a terminal to print to, `False`
/// otherwise.
pub fn prints_images() -> Bool {
  wasm.i32_to_int(host_prints_images()) == 1
}

/// Shows the encoded `image` as a frame of an animation, on a canvas of
/// `size`. Returns `True` if there is a display, `False` otherwise.
pub fn show_image(image: BitArray, size: #(Float, Float)) -> Bool {
  use address, bytes, shown <- shows(image)
  host_show_image(address, bytes, size.0, size.1, shown)
}

/// As `show_image`, for the next frame of one player of a world.
pub fn show_player_image(
  player: Int,
  image: BitArray,
  size: #(Float, Float),
) -> Bool {
  use address, bytes, shown <- shows(image)
  host_show_player_image(i32(player), address, bytes, size.0, size.1, shown)
}

/// Starts a world, and returns the number and the nickname of each player, one
/// after the other.
pub fn open_mworld(min_players: Int, max_players: Int) -> List(String) {
  check(host_open_mworld(i32(min_players), i32(max_players)))
  strings(answer(), [])
}

/// Ends the display of a world or of an animation.
pub fn close_display() -> Nil {
  check(host_close_display())
}

/// Waits at most `ms` milliseconds for an event of the display, and returns
/// its kind and its values, or nothing when the time runs out.
pub fn wait_event(ms: Int) -> List(String) {
  check(host_wait_event(ms))
  strings(answer(), [])
}

/// Holds the program for `ms` milliseconds.
pub fn sleep(ms: Int) -> Nil {
  check(host_sleep(ms))
}

/// Where a line of a module is, for the user.
pub type Place {
  /// In a file of the user.
  File
  /// In an input of the REPL, with the place as the user reads it.
  Input(place: String)
  /// In a line that the REPL wrote, with the name of the REPL.
  Written(place: String)
}

/// Where the line `line` of the module `file` is.
pub fn repl_place(file: String, line: Int) -> Place {
  let kind = {
    use address, size <- with_bytes(<<file:utf8>>)
    use kind <- with_result(1)
    host_repl_place(address, size, line, kind)
  }
  case kind {
    <<0>> -> File
    <<1>> -> Input(text_answer())
    _ -> Written(text_answer())
  }
}

/// The place of the line `line` of the module `file` as the user reads it, which
/// `in_file` gives for a file of the user.
pub fn user_place(file: String, line: Int, in_file: fn() -> String) -> String {
  case repl_place(file, line) {
    File -> in_file()
    Input(place) | Written(place) -> place
  }
}

/// Calls `f`, with `repl_is_quiet` true until it returns, also for the code of
/// an earlier program of the session.
pub fn repl_quiet(f: fn() -> a) -> a {
  let _ = host_repl_quiet(i32(1))
  let value = f()
  let _ = host_repl_quiet(i32(-1))
  value
}

/// Returns `True` inside a call of `repl_quiet`, `False` otherwise.
pub fn repl_is_quiet() -> Bool {
  wasm.i32_to_int(host_repl_quiet(i32(0))) > 0
}

/// Returns `True` if `show`, which receives the encoded `image` and where to
/// write the result, shows it, `False` otherwise.
fn shows(image: BitArray, show: fn(I32, I32, I32) -> I32) -> Bool {
  let shown = {
    use address, size <- with_bytes(image)
    use shown <- with_result(1)
    show(address, size, shown)
  }
  shown == <<1>>
}

/// The strings of an answer, each after the 32 bits of its size in bytes.
fn strings(bytes: BitArray, read: List(String)) -> List(String) {
  case bytes {
    <<size:32, string:bytes-size(size), rest:bytes>> -> {
      let assert Ok(string) = bit_array.to_string(string)
      strings(rest, [string, ..read])
    }
    _ -> list.reverse(read)
  }
}

/// Calls `f` with the address and the size of a copy of `bytes`, which lasts
/// for the call.
fn with_bytes(bytes: BitArray, f: fn(I32, I32) -> a) -> a {
  use <- memory.scope
  case memory.write(bytes) {
    Ok(#(address, size)) -> f(i32(address), i32(size))
    Error(Nil) -> panic as out_of_memory
  }
}

/// The `size` bytes that `f` writes at the address that it receives.
fn with_result(size: Int, f: fn(I32) -> I32) -> BitArray {
  let result = {
    use address <- result.try(memory.alloc(size))
    check(f(i32(address)))
    memory.read(address, size)
  }
  case result {
    Ok(bytes) -> bytes
    Error(Nil) -> panic as out_of_memory
  }
}

const out_of_memory = "Out of memory"

/// Fails with the message of the host if `status` is 1, and waits for the Stop
/// that arrived if it is 2.
fn check(status: I32) -> Nil {
  case wasm.i32_to_int(status) {
    0 -> Nil
    2 -> wait_stop()
    _ -> {
      let message = bit_array.to_string(answer())
      panic as { result.unwrap(message, "The host of sgleam failed") }
    }
  }
}

/// Runs until the Stop ends the program, which a call of the host can not do.
fn wait_stop() -> Nil {
  wait_stop()
}

/// Returns `True` if `failure` is one of the host, which has no place that the
/// user knows, `False` otherwise.
pub fn is_failure(failure: Failure) -> Bool {
  failure.module == "sgleam/internal/host"
}

/// The answer of the last function of the host that has one, a text.
fn text_answer() -> String {
  let assert Ok(text) = bit_array.to_string(answer())
  text
}

/// The answer of the last function of the host that has one.
fn answer() -> BitArray {
  let bytes = {
    use <- memory.scope
    let size = wasm.i32_to_int(host_answer_size())
    use address <- result.try(memory.alloc(size))
    let _ = host_answer(i32(address))
    memory.read(address, size)
  }
  case bytes {
    Ok(bytes) -> bytes
    Error(Nil) -> panic as out_of_memory
  }
}

fn i32(n: Int) -> I32 {
  wasm.i32_wrap(n)
}

@external(webassembly, "sgleam", "answer_size")
fn host_answer_size() -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "answer")
fn host_answer(_buffer: I32) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "repl_place")
fn host_repl_place(_file: I32, _size: I32, _line: Int, _kind: I32) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "repl_quiet")
fn host_repl_quiet(_change: I32) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "path_box")
fn host_path_box(_commands: I32, _size: I32, _box: I32) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "text_metrics")
fn host_text_metrics(_text: I32, _size: I32, _metrics: I32) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "prints_images")
fn host_prints_images() -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "image_to_svg")
fn host_image_to_svg(
  _image: I32,
  _size: I32,
  _width: Float,
  _height: Float,
) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "load_image")
fn host_load_image(_data_uri: I32, _size: I32, _image: I32) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "same_pixels")
fn host_same_pixels(
  _a: I32,
  _a_size: I32,
  _b: I32,
  _b_size: I32,
  _width: Float,
  _height: Float,
  _same: I32,
) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "print_image")
fn host_print_image(
  _image: I32,
  _size: I32,
  _width: Float,
  _height: Float,
  _shown: I32,
) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "show_image")
fn host_show_image(
  _image: I32,
  _size: I32,
  _width: Float,
  _height: Float,
  _shown: I32,
) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "show_player_image")
fn host_show_player_image(
  _player: I32,
  _image: I32,
  _size: I32,
  _width: Float,
  _height: Float,
  _shown: I32,
) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "open_mworld")
fn host_open_mworld(_min: I32, _max: I32) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "close_display")
fn host_close_display() -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "wait_event")
fn host_wait_event(_ms: Int) -> I32 {
  panic as "only on the WebAssembly target"
}

@external(webassembly, "sgleam", "sleep")
fn host_sleep(_ms: Int) -> I32 {
  panic as "only on the WebAssembly target"
}
