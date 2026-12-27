//// Shows the images of a program on the WebAssembly target, as the functions
//// of `sgleam_ffi.mjs` do on JavaScript. An image that no display shows goes
//// out as the word `Image`.

import gleam/float
import gleam/int
import sgleam/image.{type Image}
import sgleam/internal/host
import sgleam/internal/wasi

/// Prints `img` in the terminal. The canvas has one more column and one more
/// row, for an outline on the right or bottom edge.
pub fn print_image(img: Image) -> Nil {
  host.print_image(image.encode(img), size(img, 1)) |> or_text
}

/// Shows `img` as a frame of an animation.
pub fn show_image(img: Image) -> Nil {
  host.show_image(image.encode(img), size(img, 0)) |> or_text
}

/// Shows `img` as the next frame of the player with the number `player`.
pub fn show_player_image(player: Int, img: Image) -> Nil {
  host.show_player_image(player, image.encode(img), size(img, 0)) |> or_text
}

fn size(img: Image, margin: Int) -> #(Float, Float) {
  let #(width, height) = image.dimensionf(img)
  #(
    int.to_float(float.round(width) + margin),
    int.to_float(float.round(height) + margin),
  )
}

fn or_text(shown: Bool) -> Nil {
  case shown {
    True -> Nil
    False -> wasi.println("Image")
  }
}
