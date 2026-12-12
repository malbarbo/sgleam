//! What a program can import. The functions here work over the bytes of its
//! memory: the ones of WASI, and `sgleam.stack_overflow`, which follows the
//! rules of WASI. `proc_exit` and `wasm_try` are in each engine, as they end
//! or call the program.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{ErrorKind, Write};
use std::time::{Instant, SystemTime};

use super::Io;
use super::stack_overflow::StackOverflow;
use crate::error::SgleamError;

pub(super) const WASI: &str = "wasi_snapshot_preview1";

/// The module of the functions that only sgleam has.
pub(super) const SGLEAM: &str = "sgleam";

/// The import of `failure.isolate`, which calls a function of the program
/// and returns 1 when a stack overflow ended the call.
pub(super) const WASM_TRY: (&str, &str) = ("env", "wasm_try");

/// Calls the macro `$each` with the functions that work over the memory of the
/// program, by module, name and parameters. Each engine declares them from this
/// list, with the function of this file that has the name.
macro_rules! memory_functions {
    ($each:ident) => {
        $each! {
            WASI args_sizes_get(count: i32, size: i32);
            WASI args_get(pointers: i32, buffer: i32);
            WASI random_get(buffer: i32, size: i32);
            WASI clock_time_get(clock: i32, precision: i64, time: i32);
            WASI fd_read(fd: i32, iovecs: i32, count: i32, size: i32);
            WASI fd_write(fd: i32, iovecs: i32, count: i32, size: i32);
            SGLEAM stack_overflow(buffer: i32, capacity: i32, size: i32);
        }
    };
}
pub(super) use memory_functions;

/// An import that sgleam does not provide comes from an `@external` of the
/// user, so it is an error of the user and not of sgleam.
pub(super) fn unknown_import(module: &str, name: &str) -> SgleamError {
    SgleamError::UnknownImport {
        module: module.into(),
        name: name.into(),
    }
}

/// An error of WASI, with its number.
#[derive(Clone, Copy)]
pub(super) enum Errno {
    /// The file descriptor is not open.
    Badf = 8,
    /// The address is out of the memory.
    Fault = 21,
    /// An argument has no meaning.
    Inval = 28,
    Io = 29,
}

/// The name of the program in `argv[0]`.
const PROGRAM: &str = "program.wasm";

/// What the functions know of the program that calls them.
pub(super) struct ProgramState {
    args: Vec<String>,
    io: Io,
    start: Instant,
    /// What the last stack overflow that `wasm_try` caught shows.
    stack_overflow: String,
}

impl ProgramState {
    pub(super) fn new(args: &[String], io: Io) -> ProgramState {
        ProgramState {
            args: args.to_vec(),
            io,
            start: Instant::now(),
            stack_overflow: String::new(),
        }
    }

    /// Keeps `overflow`, which `wasm_try` caught, for `sgleam.stack_overflow`.
    pub(super) fn caught(&mut self, overflow: &StackOverflow) {
        self.stack_overflow = overflow.to_string();
    }

    /// Writes a line to the stdout of the program. A stdout that is closed
    /// has no one to tell.
    pub(super) fn print(&mut self, line: &str) {
        let _ = writeln!(self.io.stdout, "{line}");
        let _ = self.io.stdout.flush();
    }
}

/// The number that a function of WASI returns for `result`.
pub(super) fn errno(result: Result<(), Errno>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(errno) => errno as i32,
    }
}

fn bytes(memory: &[u8], address: i32, size: usize) -> Result<&[u8], Errno> {
    let start = address as u32 as usize;
    memory
        .get(start..start.saturating_add(size))
        .ok_or(Errno::Fault)
}

fn bytes_mut(memory: &mut [u8], address: i32, size: usize) -> Result<&mut [u8], Errno> {
    let start = address as u32 as usize;
    memory
        .get_mut(start..start.saturating_add(size))
        .ok_or(Errno::Fault)
}

fn load_u32(memory: &[u8], address: i32) -> Result<u32, Errno> {
    let mut word = [0; 4];
    word.copy_from_slice(bytes(memory, address, 4)?);
    Ok(u32::from_le_bytes(word))
}

fn store(memory: &mut [u8], address: i32, value: &[u8]) -> Result<(), Errno> {
    bytes_mut(memory, address, value.len())?.copy_from_slice(value);
    Ok(())
}

fn store_u32(memory: &mut [u8], address: i32, value: usize) -> Result<(), Errno> {
    let value = u32::try_from(value).map_err(|_| Errno::Inval)?;
    store(memory, address, &value.to_le_bytes())
}

fn argv(state: &ProgramState) -> impl Iterator<Item = &str> {
    std::iter::once(PROGRAM).chain(state.args.iter().map(String::as_str))
}

pub(super) fn args_sizes_get(
    memory: &mut [u8],
    state: &mut ProgramState,
    count: i32,
    size: i32,
) -> Result<(), Errno> {
    let total = argv(state).map(|arg| arg.len() + 1).sum();
    store_u32(memory, count, argv(state).count())?;
    store_u32(memory, size, total)
}

/// Writes the address of each argument at `pointers`, and the arguments, each
/// ending in a 0, at `buffer`.
pub(super) fn args_get(
    memory: &mut [u8],
    state: &mut ProgramState,
    pointers: i32,
    buffer: i32,
) -> Result<(), Errno> {
    let mut address = buffer;
    for (i, arg) in argv(state).enumerate() {
        let pointer = pointers.wrapping_add(4 * i as i32);
        store_u32(memory, pointer, address as u32 as usize)?;
        store(memory, address, arg.as_bytes())?;
        store(memory, address.wrapping_add(arg.len() as i32), &[0])?;
        address = address.wrapping_add(arg.len() as i32 + 1);
    }
    Ok(())
}

/// Fills the buffer from the keys of `RandomState`, which the system draws at
/// random.
pub(super) fn random_get(
    memory: &mut [u8],
    _state: &mut ProgramState,
    buffer: i32,
    size: i32,
) -> Result<(), Errno> {
    for chunk in bytes_mut(memory, buffer, size as u32 as usize)?.chunks_mut(8) {
        let random = RandomState::new().build_hasher().finish();
        for (byte, value) in chunk.iter_mut().zip(random.to_le_bytes()) {
            *byte = value;
        }
    }
    Ok(())
}

const REALTIME: i32 = 0;
const MONOTONIC: i32 = 1;

pub(super) fn clock_time_get(
    memory: &mut [u8],
    state: &mut ProgramState,
    clock: i32,
    _precision: i64,
    time: i32,
) -> Result<(), Errno> {
    let elapsed = match clock {
        REALTIME => SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|_| Errno::Io)?,
        MONOTONIC => state.start.elapsed(),
        _ => return Err(Errno::Inval),
    };
    let nanoseconds = u64::try_from(elapsed.as_nanos()).map_err(|_| Errno::Io)?;
    store(memory, time, &nanoseconds.to_le_bytes())
}

/// Reads stdin into the first buffer that has room. A read may stop short of
/// filling it, as WASI allows.
pub(super) fn fd_read(
    memory: &mut [u8],
    state: &mut ProgramState,
    fd: i32,
    iovecs: i32,
    count: i32,
    size: i32,
) -> Result<(), Errno> {
    if fd != 0 {
        return Err(Errno::Badf);
    }
    let mut read = 0;
    for i in 0..count {
        let iovec = iovecs.wrapping_add(8 * i);
        let buffer = load_u32(memory, iovec)? as i32;
        let length = load_u32(memory, iovec.wrapping_add(4))? as usize;
        if length > 0 {
            let target = bytes_mut(memory, buffer, length)?;
            read = loop {
                match state.io.stdin.read(target) {
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    result => break result.map_err(|_| Errno::Io)?,
                }
            };
            break;
        }
    }
    store_u32(memory, size, read)
}

/// Writes every buffer to stdout or stderr, and flushes it, so that what the
/// program writes shows at once.
pub(super) fn fd_write(
    memory: &mut [u8],
    state: &mut ProgramState,
    fd: i32,
    iovecs: i32,
    count: i32,
    size: i32,
) -> Result<(), Errno> {
    let out = match fd {
        1 => &mut state.io.stdout,
        2 => &mut state.io.stderr,
        _ => return Err(Errno::Badf),
    };
    let mut written = 0;
    for i in 0..count {
        let iovec = iovecs.wrapping_add(8 * i);
        let buffer = load_u32(memory, iovec)? as i32;
        let length = load_u32(memory, iovec.wrapping_add(4))? as usize;
        out.write_all(bytes(memory, buffer, length)?)
            .map_err(|_| Errno::Io)?;
        written += length;
    }
    out.flush().map_err(|_| Errno::Io)?;
    store_u32(memory, size, written)
}

/// Writes the text of the last stack overflow that `wasm_try` caught at
/// `buffer`, if it fits in `capacity`, and the size of the text at `size`.
pub(super) fn stack_overflow(
    memory: &mut [u8],
    state: &mut ProgramState,
    buffer: i32,
    capacity: i32,
    size: i32,
) -> Result<(), Errno> {
    let text = state.stack_overflow.as_bytes();
    if text.len() <= capacity as u32 as usize {
        store(memory, buffer, text)?;
    }
    store_u32(memory, size, text.len())
}
