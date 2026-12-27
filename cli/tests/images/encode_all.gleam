import gleam/list
import sgleam/color
import sgleam/fill
import sgleam/font.{Font}
import sgleam/image
import sgleam/stroke
import sgleam/style

// Each command of a path, and each option of a style and of a font.
pub fn smain() {
  let paths =
    list.map(styles(), fn(style) { image.pathf(commands(), True, style) })
  let open = image.pathf(commands(), False, stroke.red)
  list.flatten([paths, [open, image.line(30, 20, stroke.blue)], texts()])
  |> image.combine(image.above)
  |> image.crop(2, 3, 60, 1000)
  |> image.to_svg
}

fn commands() {
  [
    image.move_to(0.0, 0.0),
    image.line_to(20.0, 5.0),
    image.quad_to(30.0, 0.0, 25.0, 15.0),
    image.cubic_to(20.0, 30.0, 10.0, 10.0, 5.0, 25.0),
    image.arc_to(8.0, 5.0, 30.0, False, True, 10.0, 12.0),
    image.arc_to(8.0, 5.0, 0.0, True, False, 2.0, 3.0),
    image.move_to(3.0, 3.0),
    image.line_to(9.0, 9.0),
  ]
}

fn styles() {
  [
    style.none,
    fill.none,
    fill.with(color.rgba(1, 128, 255, 0.25)),
    style.join([fill.green, fill.opacity(50), fill.rule_nonzero]),
    style.join([fill.green, fill.rule_evenodd]),
    style.join([stroke.red, stroke.width(3), stroke.opacity(50)]),
    style.join([stroke.red, stroke.linecap_butt, stroke.linejoin_bevel]),
    style.join([stroke.red, stroke.linecap_round, stroke.linejoin_miter]),
    style.join([stroke.red, stroke.linecap_square, stroke.linejoin_round]),
    style.join([stroke.red, stroke.dash_array([4, 2, 1])]),
  ]
}

fn texts() {
  let font = font.default()
  [
    font,
    Font(..font, family: "serif", font_style: font.Italic),
    Font(..font, size: 20.5, font_style: font.Slant, font_weight: font.Light),
    Font(..font, family: "mono", font_weight: font.Bold, underline: True),
  ]
  |> list.map(image.text_font("Olá", _, fill.black))
}
