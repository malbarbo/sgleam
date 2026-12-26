import sgleam/check

fn double(x: Int) -> Int {
  x + x
}

pub fn double_examples() {
  check.eq(double(0), 0)
  check.eq(double(3), 6)
}
