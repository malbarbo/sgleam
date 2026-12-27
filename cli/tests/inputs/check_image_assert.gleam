import sgleam/fill
import sgleam/font.{Font}
import sgleam/image
import sgleam/stroke

const red_dot =
  "data:image/bmp;base64,Qk06AAAAAAAAADYAAAAoAAAAAQAAAAEAAAABABgAAAAAAAQAAAATCwAAEwsAAAAAAAAAAAAAAAD/AA=="

const blue_dot =
  "data:image/bmp;base64,Qk06AAAAAAAAADYAAAAoAAAAAQAAAAEAAAABABgAAAAAAAQAAAATCwAAEwsAAAAAAAAAAAAA/wAAAA=="

// Two bitmaps are equal when their files are.
pub fn bitmap_examples() {
  let red = image.bitmap_data_uri(red_dot)
  let blue = image.bitmap_data_uri(blue_dot)
  assert image.dimension(red) == #(1, 1)
  assert red == image.bitmap_data_uri(red_dot)
  assert red != blue
  assert image.same(image.beside(red, blue), image.beside(red, blue))
  assert !image.same(red, blue)
  assert image.bitmap_data_uri("data:image/png;base64,AAAA") == image.empty
  assert image.bitmap_data_uri("") == image.empty
}

// The trees differ, so the pixels decide.
pub fn same_examples() {
  let r = image.rectangle(20, 10, fill.red)
  assert image.rotate(r, 90) != image.rectangle(10, 20, fill.red)
  assert image.same(image.rotate(r, 90), image.rectangle(10, 20, fill.red))
  assert !image.same(r, image.rectangle(20, 10, fill.blue))
  assert !image.same(
    image.square(10, stroke.black),
    image.square(10, fill.black),
  )
}

pub fn text_examples() {
  let font = Font(..font.default(), family: "ação", size: 20.0, underline: True)
  assert image.width(image.text("", 20, fill.black)) == 0
  assert image.text_font("olá", font, fill.black)
    == image.text_font("olá", font, fill.black)
  assert !image.same(
    image.text("a", 20, fill.black),
    image.text("b", 20, fill.black),
  )
}
