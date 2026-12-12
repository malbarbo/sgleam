import gleam/bit_array
import gleam/string

// The stdlib has a version of each of these functions for each target.
pub fn main() {
  echo string.to_utf_codepoints("aé")
  echo bit_array.compare(<<1>>, <<1, 2>>)
}
