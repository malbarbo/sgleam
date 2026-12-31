import sgleam/image.{type Image}
import sgleam/internal/check

// The compiler does not call the functions of this module: a call in the code
// of the user goes to `sgleam/internal/check`, with its place. The bodies are
// what a call from another package does.

pub fn eq(a: x, b: x) -> Bool {
  check.eq("", "", 0, fn() { a }, fn() { b })
}

pub fn approx(a: Float, b: Float, tolerance: Float) -> Bool {
  check.approx("", "", 0, fn() { a }, fn() { b }, fn() { tolerance })
}

/// Passes if `a` and `b` are the same by `image.same`, which compares the
/// pixels when the trees differ.
pub fn same(a: Image, b: Image) -> Bool {
  check.same("", "", 0, fn() { a }, fn() { b })
}

pub fn true(val: Bool) -> Bool {
  check.true("", "", 0, fn() { val })
}

pub fn false(val: Bool) -> Bool {
  check.false("", "", 0, fn() { val })
}
