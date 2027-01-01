//! The functions of WASI that a program can import, over the bytes of its
//! memory. `proc_exit` is in `swasm.rs`, as it ends the program. On the page,
//! the page has them all.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::ErrorKind;
use std::time::SystemTime;

use super::imports::{Errno, Memory, ProgramState, store_u32};
use crate::host::Host;

pub(super) const WASI: &str = "wasi_snapshot_preview1";

/// The name of the program in `argv[0]`.
const PROGRAM: &str = "program.wasm";

fn load_u32(memory: &(impl Memory + ?Sized), address: i32) -> Result<u32, Errno> {
    let mut word = [0; 4];
    word.copy_from_slice(&memory.read(address, 4)?);
    Ok(u32::from_le_bytes(word))
}

fn argv(state: &ProgramState) -> impl Iterator<Item = &str> {
    std::iter::once(PROGRAM).chain(state.args.iter().map(String::as_str))
}

pub(super) fn args_sizes_get(
    memory: &mut (impl Memory + ?Sized),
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
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    pointers: i32,
    buffer: i32,
) -> Result<(), Errno> {
    let mut address = buffer;
    for (i, arg) in argv(state).enumerate() {
        let pointer = pointers.wrapping_add(4 * i as i32);
        store_u32(memory, pointer, address as u32 as usize)?;
        memory.write(address, arg.as_bytes())?;
        memory.write(address.wrapping_add(arg.len() as i32), &[0])?;
        address = address.wrapping_add(arg.len() as i32 + 1);
    }
    Ok(())
}

/// Fills the buffer from the keys of `RandomState`, which the system draws at
/// random.
pub(super) fn random_get(
    memory: &mut (impl Memory + ?Sized),
    _state: &mut ProgramState,
    buffer: i32,
    size: i32,
) -> Result<(), Errno> {
    let mut bytes = memory.read(buffer, size as u32 as usize)?.into_owned();
    for chunk in bytes.chunks_mut(8) {
        let random = RandomState::new().build_hasher().finish();
        for (byte, value) in chunk.iter_mut().zip(random.to_le_bytes()) {
            *byte = value;
        }
    }
    memory.write(buffer, &bytes)
}

const REALTIME: i32 = 0;
const MONOTONIC: i32 = 1;

pub(super) fn clock_time_get(
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    clock: i32,
    _precision: i64,
    time: i32,
) -> Result<(), Errno> {
    let elapsed = match clock {
        REALTIME => SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|_| Errno::Io)?,
        MONOTONIC => state.host.elapsed(),
        _ => return Err(Errno::Inval),
    };
    let nanoseconds = u64::try_from(elapsed.as_nanos()).map_err(|_| Errno::Io)?;
    memory.write(time, &nanoseconds.to_le_bytes())
}

/// The address and the size of the buffer `i` of the array at `iovecs`.
fn iovec(memory: &(impl Memory + ?Sized), iovecs: i32, i: i32) -> Result<(i32, usize), Errno> {
    let iovec = iovecs.wrapping_add(8 * i);
    let buffer = load_u32(memory, iovec)? as i32;
    let length = load_u32(memory, iovec.wrapping_add(4))? as usize;
    Ok((buffer, length))
}

/// Reads stdin into the first buffer that has room. A read may stop short of
/// filling it, as WASI allows.
pub(super) fn fd_read(
    memory: &mut (impl Memory + ?Sized),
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
        let (buffer, length) = iovec(memory, iovecs, i)?;
        if length > 0 {
            // An address out of the memory takes nothing of stdin.
            let mut target = memory.read(buffer, length)?.into_owned();
            read = loop {
                match state.io.stdin.read(&mut target) {
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(err) => {
                        state.failed_read.get_or_insert(err);
                        return Err(Errno::Io);
                    }
                    Ok(read) => break read,
                }
            };
            memory.write(buffer, target.get(..read).ok_or(Errno::Io)?)?;
            break;
        }
    }
    store_u32(memory, size, read)
}

/// Writes every buffer to stdout or stderr, and flushes it, so that what the
/// program writes shows at once.
pub(super) fn fd_write(
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    fd: i32,
    iovecs: i32,
    count: i32,
    size: i32,
) -> Result<(), Errno> {
    if fd != 1 && fd != 2 {
        return Err(Errno::Badf);
    }
    let mut text = Vec::new();
    for i in 0..count {
        let (buffer, length) = iovec(memory, iovecs, i)?;
        text.extend_from_slice(&memory.read(buffer, length)?);
    }
    if fd == 2 {
        let stderr = &mut state.io.stderr;
        stderr.write_all(&text).map_err(|_| Errno::Io)?;
        stderr.flush().map_err(|_| Errno::Io)?;
    } else if !shown_under_frame(&state.host, &text) {
        state.write_stdout(&text)?;
    }
    store_u32(memory, size, text.len())
}

/// Returns `true` if `text` is whole lines that the terminal shows under the
/// frame of a world, `false` otherwise.
fn shown_under_frame(host: &Host, text: &[u8]) -> bool {
    host.frames_open()
        && str::from_utf8(text)
            .ok()
            .and_then(|text| text.strip_suffix('\n'))
            .is_some_and(|line| host.show_under_frame(line))
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read, Write};
    use std::time::Duration;

    use super::{
        Errno, MONOTONIC, Memory, ProgramState, REALTIME, clock_time_get, fd_read, fd_write,
        load_u32, store_u32,
    };
    use crate::host::HostOptions;
    use crate::webassembly::Io;
    use crate::webassembly::tests::Output;

    /// A stream where everything fails.
    struct Broken;

    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("broken"))
        }
    }

    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("broken"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("broken"))
        }
    }

    fn broken() -> ProgramState {
        let io = Io {
            stdin: Box::new(Broken),
            stdout: Box::new(Broken),
            stderr: Box::new(Broken),
        };
        ProgramState::new(&[], io, HostOptions::default())
    }

    /// A memory with an iovec at 0, of the `text` at 16.
    fn memory(text: &str) -> Vec<u8> {
        let mut bytes = vec![0; 64];
        let memory = bytes.as_mut_slice();
        memory.write(16, text.as_bytes()).expect("write the text");
        store_u32(memory, 0, 16).expect("write the address");
        store_u32(memory, 4, text.len()).expect("write the size");
        bytes
    }

    #[test]
    fn fd_write_writes_to_the_stream_of_the_descriptor() {
        let (stdout, stderr) = (Output::default(), Output::default());
        let io = Io {
            stdin: Box::new(io::empty()),
            stdout: Box::new(stdout.clone()),
            stderr: Box::new(stderr.clone()),
        };
        let mut state = ProgramState::new(&[], io, HostOptions::default());
        for (fd, text) in [(1, "out"), (2, "error")] {
            let mut memory = memory(text);
            assert_eq!(
                fd_write(memory.as_mut_slice(), &mut state, fd, 0, 1, 8),
                Ok(())
            );
            assert_eq!(load_u32(memory.as_slice(), 8), Ok(text.len() as u32));
        }
        assert_eq!(stdout.text(), "out");
        assert_eq!(stderr.text(), "error");
    }

    #[test]
    fn a_descriptor_that_is_not_open_is_badf() {
        for fd in [1, 2, 3, -1] {
            let result = fd_read(memory("text").as_mut_slice(), &mut broken(), fd, 0, 1, 8);
            assert_eq!(result, Err(Errno::Badf), "{fd}");
        }
        for fd in [0, 3, -1] {
            let result = fd_write(memory("text").as_mut_slice(), &mut broken(), fd, 0, 1, 8);
            assert_eq!(result, Err(Errno::Badf), "{fd}");
        }
    }

    #[test]
    fn a_stream_that_fails_is_io() {
        let result = fd_read(memory("text").as_mut_slice(), &mut broken(), 0, 0, 1, 8);
        assert_eq!(result, Err(Errno::Io));
        for fd in [1, 2] {
            let result = fd_write(memory("text").as_mut_slice(), &mut broken(), fd, 0, 1, 8);
            assert_eq!(result, Err(Errno::Io), "{fd}");
        }
    }

    #[test]
    fn an_address_out_of_the_memory_is_fault() {
        for address in [61, 64, -1] {
            let result = fd_write(
                memory("text").as_mut_slice(),
                &mut broken(),
                1,
                address,
                1,
                8,
            );
            assert_eq!(result, Err(Errno::Fault), "{address}");
        }
    }

    #[test]
    fn a_buffer_out_of_the_memory_takes_nothing_of_stdin() {
        let io = Io {
            stdin: Box::new(io::Cursor::new(b"line")),
            stdout: Box::new(io::sink()),
            stderr: Box::new(io::sink()),
        };
        let mut state = ProgramState::new(&[], io, HostOptions::default());
        let mut memory = memory("text");
        let memory = memory.as_mut_slice();
        store_u32(memory, 0, 61).expect("write the address");
        assert_eq!(fd_read(memory, &mut state, 0, 0, 1, 8), Err(Errno::Fault));
        store_u32(memory, 0, 16).expect("write the address");
        assert_eq!(fd_read(memory, &mut state, 0, 0, 1, 8), Ok(()));
        assert_eq!(memory.read(16, 4).as_deref(), Ok(&b"line"[..]));
    }

    fn time(state: &mut ProgramState, clock: i32) -> Result<Duration, Errno> {
        let mut memory = [0; 8];
        clock_time_get(memory.as_mut_slice(), state, clock, 0, 0)?;
        Ok(Duration::from_nanos(u64::from_le_bytes(memory)))
    }

    /// The monotonic clock starts with the program, and the realtime one in
    /// 1970.
    #[test]
    fn each_clock_has_its_own_start() {
        let state = &mut broken();
        let day = Duration::from_secs(24 * 60 * 60);
        let first = time(state, MONOTONIC).expect("the monotonic clock");
        let second = time(state, MONOTONIC).expect("the monotonic clock");
        assert!(first <= second && second < day, "{first:?} {second:?}");
        let realtime = time(state, REALTIME).expect("the realtime clock");
        assert!(realtime > 365 * day, "{realtime:?}");
    }

    #[test]
    fn a_clock_that_does_not_exist_is_inval() {
        assert_eq!(time(&mut broken(), 2), Err(Errno::Inval));
    }
}
