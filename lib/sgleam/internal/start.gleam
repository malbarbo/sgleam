//// How a program runs on the WebAssembly target. The compilation of the
//// user's package makes `start` run each `main`.

import gleam/wasm/failure.{type Failure}
import sgleam/internal/host
import sgleam/internal/report
import sgleam/internal/wasi

/// Runs `main`. A failure that `main` does not catch is printed as on the
/// JavaScript target, and the program exits with 1. A stack overflow is a
/// trap, which goes to the host.
pub fn start(main: fn() -> a) -> Nil {
  start_with(main, report)
}

/// As `start`, with `report` to print the failure.
pub fn start_with(main: fn() -> a, report: fn(Failure) -> Nil) -> Nil {
  case failure.catch(main) {
    Ok(_) -> Nil
    Error(failure) -> {
      // The terminal shows only a few lines under the frame of a world.
      host.close_display()
      report(failure)
      wasi.exit(1)
    }
  }
}

/// Prints `failure` with its place in the file of the user.
pub fn report(failure: Failure) -> Nil {
  report.print(failure, "Error at " <> place(failure), indent: "")
}

/// The place of `failure`.
@internal
pub fn place(failure: Failure) -> String {
  report.place(failure.file, failure.function, failure.line)
}
