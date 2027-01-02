pub fn even(n: Int) -> Int {
  case n % 4 == 0 {
    True -> 1 + odd(n + 1)
    False -> 2 + odd(n + 1)
  }
}

pub fn odd(n: Int) -> Int {
  let a = even(n + 1)
  a + 1
}

pub fn main() {
  even(0)
}
