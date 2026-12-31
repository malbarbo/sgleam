import gleam/result
import sgleam/font.{type Font}
import sgleam/internal/host
import sgleam/internal/wasi

pub fn sleep(ms: Int) -> Nil {
  host.sleep(ms)
}

pub fn unix_time_ms() -> Int {
  wasi.time()
}

pub fn elapsed_ms() -> Int {
  wasi.elapsed()
}

pub fn wait_event(ms: Int) -> List(String) {
  host.wait_event(ms)
}

/// Starts a world, and returns the number and the nickname of each player, one
/// after the other.
pub fn open_mworld(min_players: Int, max_players: Int) -> List(String) {
  host.open_mworld(min_players, max_players)
}

/// Ends the display of a world or of an animation.
pub fn close_display() -> Nil {
  host.close_display()
}

/// Returns #(width, height) for a piece of text in `font`.
pub fn text_metrics(text: String, font: Font) -> #(Float, Float) {
  host.text_metrics(font.encode_text(<<>>, text, font))
}

/// An image that the engine holds, which a bitmap draws. `number` is the one
/// that the host gives to the image, the same one for the same file, so `==`
/// compares the files.
pub type Loaded {
  Loaded(number: Int)
}

/// Returns #(width, height, image) for the image in `data_uri`, or an error
/// when the data URI holds no image.
pub fn load_image(data_uri: String) -> Result(#(Float, Float, Loaded), Nil) {
  use #(width, height, number) <- result.map(host.load_image(data_uri))
  #(width, height, Loaded(number))
}
