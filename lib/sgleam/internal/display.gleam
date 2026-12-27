//// Shows the images of a program. An image that no display shows goes out as the
//// word `Image`.

import gleam/int
import sgleam/image.{type Image}
import sgleam/internal/host
import sgleam/internal/wasi

/// Prints `img` in the terminal. The canvas has one more column and one more
/// row, for an outline on the right or bottom edge. Only the WebAssembly target
/// calls it.
pub fn print_image(img: Image) -> Nil {
  host.print_image(image.encode(img), size(img, 1)) |> or_text
}

/// Shows `img` as a frame of an animation.
@external(javascript, "../../sgleam/sgleam_ffi.mjs", "show_image")
pub fn show_image(img: Image) -> Nil {
  host.show_image(image.encode(img), size(img, 0)) |> or_text
}

/// Shows `img` as the next frame of the player with the number `player`.
@external(javascript, "../../sgleam/sgleam_ffi.mjs", "show_player_image")
pub fn show_player_image(player: Int, img: Image) -> Nil {
  host.show_player_image(player, image.encode(img), size(img, 0)) |> or_text
}

fn size(img: Image, margin: Int) -> #(Float, Float) {
  let #(width, height) = image.dimension(img)
  #(int.to_float(width + margin), int.to_float(height + margin))
}

fn or_text(shown: Bool) -> Nil {
  case shown {
    True -> Nil
    False -> wasi.println("Image")
  }
}
