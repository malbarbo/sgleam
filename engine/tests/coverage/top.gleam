import sgleam/check
import tests/coverage/sign

pub fn top_examples() {
  check.eq(sign.sign(-3), "negative")
}
