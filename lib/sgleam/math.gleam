import gleam/wasm/math

pub fn cos_deg(angle: Float) -> Float {
  cos(angle *. pi /. 180.0)
}

pub fn sin_deg(angle: Float) -> Float {
  sin(angle *. pi /. 180.0)
}

pub fn hypot(a: Float, b: Float) -> Float {
  math.hypot(a, b)
}

pub fn cos(angle: Float) -> Float {
  math.cos(angle)
}

pub fn sin(angle: Float) -> Float {
  math.sin(angle)
}

pub fn atan2(y: Float, x: Float) -> Float {
  math.atan2(y, x)
}

pub fn sqrt(x: Float) -> Float {
  math.sqrt(x)
}

pub const pi = 3.141592653589793
