//// What a program reads from WASI when it starts, the arguments, a seed, the
//// time and stdin, and what the run of the program writes to it.
//// `stack_overflow` asks the host of sgleam in the same way. The run calls
//// these functions, and a program does not.
////
//// A call that WASI fails gives what an empty source gives: no arguments, a
//// seed of 0, the time 0 and no lines.

import gleam/bit_array
import gleam/bool
import gleam/list
import gleam/result
import gleam/string
import gleam/wasm.{type I32, type I64}
import gleam/wasm/memory

const buffer_size = 65_536

const line_feed = 10

const carriage_return = 13

/// The arguments after the program.
pub fn args() -> List(String) {
  let text = {
    use <- memory.scope
    use sizes <- result.try(memory.alloc(8))
    use _ <- result.try(succeeded(args_sizes_get(i32(sizes), i32(sizes + 4))))
    use count <- result.try(memory.load_u32(sizes))
    use size <- result.try(memory.load_u32(sizes + 4))
    use pointers <- result.try(memory.alloc(4 * count))
    use buffer <- result.try(memory.alloc(size))
    use _ <- result.try(succeeded(args_get(i32(pointers), i32(buffer))))
    use bytes <- result.try(memory.read(buffer, size))
    bit_array.to_string(bytes)
  }
  case text {
    // Each argument ends in a 0, the name of the program too.
    Ok(text) ->
      text |> string.drop_end(1) |> string.split("\u{0}") |> list.drop(1)
    Error(Nil) -> []
  }
}

/// A number from 0 to 2^32 - 1 that changes from one run to the next.
pub fn seed() -> Int {
  {
    use <- memory.scope
    use address <- result.try(memory.alloc(4))
    use _ <- result.try(succeeded(random_get(i32(address), i32(4))))
    memory.load_u32(address)
  }
  |> result.unwrap(0)
}

/// The milliseconds since 1970-01-01 00:00 UTC.
pub fn time() -> Int {
  clock(realtime)
}

/// The milliseconds since the program started, which a change of the system
/// clock does not move.
pub fn elapsed() -> Int {
  clock(monotonic)
}

const realtime = 0

const monotonic = 1

fn clock(id: Int) -> Int {
  {
    use <- memory.scope
    use address <- result.try(memory.alloc(8))
    let precision = wasm.i64_from_int(1_000_000)
    use _ <- result.try(
      succeeded(clock_time_get(i32(id), precision, i32(address))),
    )
    memory.load_i64(address)
  }
  |> result.map(fn(nanoseconds) { nanoseconds / 1_000_000 })
  |> result.unwrap(0)
}

/// The lines of stdin, read to its end, without the `\n` or `\r\n` that
/// ends each one. A byte that is not part of a UTF-8 character becomes
/// `\u{FFFD}`, so that the program receives every line. A read that fails ends
/// the program, which would take a part of the input for all of it. The run gives
/// the error.
pub fn stdin_lines() -> List(String) {
  let bytes = {
    use <- memory.scope
    // An iovec, the address and the size of the buffer, then the size read.
    use iovec <- result.try(memory.alloc(12))
    use buffer <- result.try(memory.alloc(buffer_size))
    use _ <- result.try(memory.store_u32(iovec, buffer))
    use _ <- result.try(memory.store_u32(iovec + 4, buffer_size))
    read_stdin(iovec, buffer, [])
  }
  let bytes =
    result.lazy_unwrap(bytes, fn() {
      exit(1)
      <<>>
    })
  case bit_array.to_string(bytes) {
    Ok(text) -> text_lines(text)
    Error(Nil) -> split_lines(bytes, bytes, 0, 0, [])
  }
}

/// Writes `text` and a line feed to stdout. A write that fails ends the program,
/// which could print for ever and no one would see it. The run gives the error.
pub fn println(text: String) -> Nil {
  let written = {
    use <- memory.scope
    use #(address, size) <- result.try(
      memory.write(bit_array.from_string(text <> "\n")),
    )
    // An iovec, the address and the size of the text, then the size written.
    use iovec <- result.try(memory.alloc(12))
    write_stdout(iovec, address, size)
  }
  case written {
    Ok(Nil) -> Nil
    Error(Nil) -> exit(1)
  }
}

/// Writes the `size` bytes at `address` to stdout. `fd_write` can write
/// fewer bytes than it was given, so it goes on from where it stopped.
fn write_stdout(iovec: Int, address: Int, size: Int) -> Result(Nil, Nil) {
  use <- bool.guard(size <= 0, Ok(Nil))
  use _ <- result.try(memory.store_u32(iovec, address))
  use _ <- result.try(memory.store_u32(iovec + 4, size))
  let stdout = i32(1)
  use _ <- result.try(
    succeeded(fd_write(stdout, i32(iovec), i32(1), i32(iovec + 8))),
  )
  use written <- result.try(memory.load_u32(iovec + 8))
  // Nothing written would never end.
  use <- bool.guard(written == 0, Error(Nil))
  write_stdout(iovec, address + written, size - written)
}

/// "Stack overflow" and the calls that repeat in the last stack overflow that
/// `failure.isolate` caught, one line each.
pub fn stack_overflow() -> String {
  {
    use <- memory.scope
    use size <- result.try(memory.alloc(4))
    // With no room for the text, the host only gives its size.
    use _ <- result.try(
      succeeded(host_stack_overflow(i32(0), i32(0), i32(size))),
    )
    use capacity <- result.try(memory.load_u32(size))
    use buffer <- result.try(memory.alloc(capacity))
    use _ <- result.try(
      succeeded(host_stack_overflow(i32(buffer), i32(capacity), i32(size))),
    )
    use bytes <- result.try(memory.read(buffer, capacity))
    bit_array.to_string(bytes)
  }
  |> result.unwrap("Stack overflow")
}

/// Ends the program with the exit `code`.
pub fn exit(code: Int) -> Nil {
  proc_exit(i32(code))
}

fn read_stdin(
  iovec: Int,
  buffer: Int,
  chunks: List(BitArray),
) -> Result(BitArray, Nil) {
  let chunk = {
    let stdin = i32(0)
    use _ <- result.try(
      succeeded(fd_read(stdin, i32(iovec), i32(1), i32(iovec + 8))),
    )
    use size <- result.try(memory.load_u32(iovec + 8))
    memory.read(buffer, size)
  }
  case chunk {
    Ok(chunk) if chunk != <<>> -> read_stdin(iovec, buffer, [chunk, ..chunks])
    Ok(_) -> Ok(bit_array.concat(list.reverse(chunks)))
    Error(Nil) -> Error(Nil)
  }
}

/// As `split_lines`, for a text, with functions that read it much faster.
fn text_lines(text: String) -> List(String) {
  let lines = text |> string.replace("\r\n", "\n") |> string.split("\n")
  // The text either ends in a line feed, or has a last line without one.
  case list.reverse(lines) {
    ["", ..lines] -> list.reverse(lines)
    _ -> lines
  }
}

/// The lines of `bytes`, of which `rest` is what is left from `at` on. The
/// line that is being read starts at `start`.
fn split_lines(
  bytes: BitArray,
  rest: BitArray,
  start: Int,
  at: Int,
  lines: List(String),
) -> List(String) {
  case rest {
    <<byte, rest:bytes>> if byte == line_feed -> {
      let line = line(bytes, start, before_carriage_return(bytes, start, at))
      split_lines(bytes, rest, at + 1, at + 1, [line, ..lines])
    }
    <<_, rest:bytes>> -> split_lines(bytes, rest, start, at + 1, lines)
    // The text either ends in a line feed, or has a last line without one.
    _ if at == start -> list.reverse(lines)
    _ -> list.reverse([line(bytes, start, at), ..lines])
  }
}

/// The end of the line of `bytes` from `start` to the line feed at `end`,
/// which is before the `\r` of a `\r\n`.
fn before_carriage_return(bytes: BitArray, start: Int, end: Int) -> Int {
  case bit_array.slice(bytes, end - 1, 1) {
    Ok(<<byte>>) if byte == carriage_return && end > start -> end - 1
    _ -> end
  }
}

/// The line of `bytes` from `start` to `end`.
fn line(bytes: BitArray, start: Int, end: Int) -> String {
  let assert Ok(line) = bit_array.slice(bytes, start, end - start)
  case bit_array.to_string(line) {
    Ok(text) -> text
    Error(Nil) -> replace_invalid(line, [])
  }
}

/// The text of `bytes`, with `\u{FFFD}` in the place of each byte that is not
/// part of a UTF-8 character. `characters` are the ones before, in reverse.
fn replace_invalid(bytes: BitArray, characters: List(UtfCodepoint)) -> String {
  case bytes {
    <<character:utf8_codepoint, rest:bytes>> ->
      replace_invalid(rest, [character, ..characters])
    <<_, rest:bytes>> -> {
      let assert Ok(replacement) = string.utf_codepoint(0xFFFD)
      replace_invalid(rest, [replacement, ..characters])
    }
    _ -> string.from_utf_codepoints(list.reverse(characters))
  }
}

fn i32(n: Int) -> I32 {
  wasm.i32_wrap(n)
}

/// Returns `Ok(Nil)` if the errno of WASI is 0, `Error(Nil)` otherwise.
fn succeeded(errno: I32) -> Result(Nil, Nil) {
  case wasm.i32_to_int(errno) {
    0 -> Ok(Nil)
    _ -> Error(Nil)
  }
}

@external(webassembly, "wasi_snapshot_preview1", "args_sizes_get")
fn args_sizes_get(_count: I32, _size: I32) -> I32

@external(webassembly, "wasi_snapshot_preview1", "args_get")
fn args_get(_pointers: I32, _buffer: I32) -> I32

@external(webassembly, "wasi_snapshot_preview1", "random_get")
fn random_get(_buffer: I32, _size: I32) -> I32

@external(webassembly, "wasi_snapshot_preview1", "clock_time_get")
fn clock_time_get(_clock: I32, _precision: I64, _time: I32) -> I32

@external(webassembly, "wasi_snapshot_preview1", "fd_read")
fn fd_read(_fd: I32, _iovecs: I32, _count: I32, _size_read: I32) -> I32

@external(webassembly, "wasi_snapshot_preview1", "fd_write")
fn fd_write(_fd: I32, _iovecs: I32, _count: I32, _size_written: I32) -> I32

@external(webassembly, "sgleam", "stack_overflow")
fn host_stack_overflow(_buffer: I32, _capacity: I32, _size: I32) -> I32

@external(webassembly, "wasi_snapshot_preview1", "proc_exit")
fn proc_exit(_code: I32) -> Nil
