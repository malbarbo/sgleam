import gleam/list

pub fn mean(sum: Int, n: Int) -> Int {
  assert n > 0 as "n must be positive"
  sum / n
}

// Only the `assert` stops this function when `n` is negative.
pub fn count_down(n: Int) -> List(Int) {
  assert n >= 0
  case n {
    0 -> []
    _ -> [n, ..count_down(n - 1)]
  }
}

fn check_twice(n: Int) -> Nil {
  assert mean(n, 1) == 0
  assert mean(n, 1) == 1
}

pub fn mean_examples() {
  assert mean(10, 2) == 5
  assert mean(10, 0) == 0
  assert mean(9, 3) == 4
  assert mean(9, 3) == 3
}

pub fn count_down_examples() {
  assert count_down(-1) == []
  assert count_down(2) == [2, 1]
}

pub fn closure_examples() {
  list.each([1, 2, 3], fn(n) {
    assert mean(n, 1) == 2
  })
}

// The `assert` of a function that the test calls outside an `assert` ends
// the test.
pub fn helper_examples() {
  check_twice(2)
  assert mean(1, 1) == 1
}
