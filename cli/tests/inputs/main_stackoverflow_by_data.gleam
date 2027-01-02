pub fn search(n: Int) -> Int {
  case n * n % 7 {
    1 | 4 -> {
      let a = search(n + 1)
      a + 1
    }
    2 -> 1 + helper(n + 1)
    _ -> {
      let b = search(n + 1)
      b + 2
    }
  }
}

fn helper(n: Int) -> Int {
  let c = search(n + 1)
  c + 3
}

pub fn main() {
  search(1)
}
