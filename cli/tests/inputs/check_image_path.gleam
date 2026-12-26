import sgleam/check
import sgleam/image
import sgleam/stroke

// A path that does not start with a move draws nothing, so it is the empty
// image.
pub fn path_without_move_examples() {
  let p =
    image.pathf(
      [image.line_to(10.0, 10.0), image.line_to(50.0, 50.0)],
      False,
      stroke.black,
    )
  check.eq(image.width(p), 0)
  check.eq(image.height(p), 0)
  check.eq(image.to_svg(p), image.to_svg(image.empty))
}
