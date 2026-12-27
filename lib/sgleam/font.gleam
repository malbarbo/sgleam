import gleam/bit_array

pub type Font {
  Font(
    family: String,
    size: Float,
    font_style: FontStyle,
    font_weight: FontWeight,
    underline: Bool,
  )
}

pub type FontStyle {
  Normal
  Italic
  Slant
}

pub type FontWeight {
  Light
  Regular
  Bold
}

pub fn default() -> Font {
  Font("sans-serif", 14.0, Normal, Regular, False)
}

/// Writes `text` in `font` after `bytes`, for `sgleam/internal/host`.
@internal
pub fn encode_text(bytes: BitArray, text: String, font: Font) -> BitArray {
  let style = case font.font_style {
    Normal -> 0
    Italic -> 1
    Slant -> 2
  }
  let weight = case font.font_weight {
    Light -> 0
    Regular -> 1
    Bold -> 2
  }
  let underline = case font.underline {
    False -> 0
    True -> 1
  }
  <<
    bytes:bits,
    byte_size(text):32,
    text:utf8,
    byte_size(font.family):32,
    font.family:utf8,
    font.size:float,
    style,
    weight,
    underline,
  >>
}

fn byte_size(text: String) -> Int {
  bit_array.byte_size(<<text:utf8>>)
}
