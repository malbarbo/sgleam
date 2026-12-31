//// The marks that a run with coverage puts at the start of each region of
//// the program. The engine writes the calls, and the user never imports this
//// module.

import gleam/wasm.{type I32}

/// Marks the region `n` as run. The number is a `Float`, so the mark does not
/// depend on what an `Int` is.
@external(javascript, "../../sgleam/sgleam_ffi.mjs", "coverage_hit")
pub fn hit(n: Float) -> Nil {
  let _ = host_coverage_hit(n)
  Nil
}

/// Returns `True`, after it marks the region `n` as run. The engine puts
/// it before the right operand of `&&`.
pub fn hit_true(n: Float) -> Bool {
  hit(n)
  True
}

/// Returns `False`, after it marks the region `n` as run. The engine puts
/// it before the right operand of `||`.
pub fn hit_false(n: Float) -> Bool {
  hit(n)
  False
}

@external(webassembly, "sgleam", "coverage_hit")
fn host_coverage_hit(_n: Float) -> I32 {
  panic as "only on the WebAssembly target"
}
