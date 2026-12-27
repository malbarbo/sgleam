import gleam/result
import sgleam/font.{type Font}
import sgleam/internal/host
import sgleam/internal/wasi

@external(javascript, "../../sgleam/sgleam_ffi.mjs", "sleep")
pub fn sleep(ms: Int) -> Nil {
  host.sleep(ms)
}

@external(javascript, "../../sgleam/sgleam_ffi.mjs", "unix_time_ms")
pub fn unix_time_ms() -> Int {
  wasi.time()
}

@external(javascript, "../../sgleam/sgleam_ffi.mjs", "elapsed_ms")
pub fn elapsed_ms() -> Int {
  wasi.elapsed()
}

@external(javascript, "../../sgleam/sgleam_ffi.mjs", "wait_event")
pub fn wait_event(ms: Int) -> List(String) {
  host.wait_event(ms)
}

/// Starts a world, and returns the number and the nickname of each player, one
/// after the other.
@external(javascript, "../../sgleam/sgleam_ffi.mjs", "open_mworld")
pub fn open_mworld(min_players: Int, max_players: Int) -> List(String) {
  host.open_mworld(min_players, max_players)
}

/// Ends the display of a world or of an animation.
@external(javascript, "../../sgleam/sgleam_ffi.mjs", "close_display")
pub fn close_display() -> Nil {
  host.close_display()
}

/// Returns #(width, height) for a piece of text in `font`.
@external(javascript, "../../sgleam/sgleam_ffi.mjs", "text_metrics")
pub fn text_metrics(text: String, font: Font) -> #(Float, Float) {
  host.text_metrics(font.encode_text(<<>>, text, font))
}

/// An image that the engine holds, which a bitmap draws. On the WebAssembly
/// target, `number` is the one that the host gives to the image, the same one
/// for the same file, so `==` compares the files as on JavaScript, where the
/// value is an object of the engine.
pub type Loaded {
  Loaded(number: Int)
}

/// Returns #(width, height, image) for the image in `data_uri`, or an error
/// when the data URI holds no image.
@external(javascript, "../../sgleam/sgleam_ffi.mjs", "load_image")
pub fn load_image(data_uri: String) -> Result(#(Float, Float, Loaded), Nil) {
  use #(width, height, number) <- result.map(host.load_image(data_uri))
  #(width, height, Loaded(number))
}

/// An image that draws nothing, for a bitmap that only stands for its class,
/// which only the JavaScript target asks for.
@external(javascript, "../../sgleam/sgleam_ffi.mjs", "no_image")
pub fn no_image() -> Loaded
