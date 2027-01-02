import gleam/int
import gleam/list
import gleam/string

fn sum(l: List(Int)) -> Int {
  case l {
    [] -> 0
    [x, ..r] -> x + sum(r)
  }
}

fn twice(f: fn(Int) -> Int) -> Int {
  f(1) + f(2)
}

fn rec(l: List(Int)) -> Int {
  let s = sum(l)
  let t = string.length(int.to_string(s))
  let u = int.sum(list.map(l, fn(a) { a + sum(l) }))
  s + t + u + twice(fn(a) { a + rec(l) })
}

pub fn main() {
  rec(list.repeat(1, 60))
}
