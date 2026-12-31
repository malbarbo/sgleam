//// How a program runs on the WebAssembly target. The compilation of the
//// user's package makes `start` run each `main`.

import gleam/wasm/failure
import sgleam/internal/host
import sgleam/internal/report
import sgleam/internal/wasi

/// Runs `main`. A failure that `main` does not catch is printed as on the
/// JavaScript target, and the program exits with 1. A stack overflow is a
/// trap, which goes to the host.
pub fn start(main: fn() -> a) -> Nil {
  case failure.catch(main) {
    Ok(_) -> Nil
    Error(failure) -> {
      // The terminal shows only a few lines under the frame of a world.
      host.close_display()
      let place = report.place(failure.file, failure.function, failure.line)
      report.print_error(failure, place, indent: "")
      wasi.exit(1)
    }
  }
}
