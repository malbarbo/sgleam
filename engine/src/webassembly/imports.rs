//! What a program can import. The functions here work over the bytes of its
//! memory: the ones of WASI, and `sgleam.stack_overflow`, which follows the
//! rules of WASI. `proc_exit` and `wasm_try` are in each engine, as they end
//! or call the program.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{ErrorKind, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime};

use super::Io;
pub(super) use super::images::{
    answer, answer_size, close_display, image_to_svg, load_image, open_mworld, path_box,
    print_image, same_pixels, show_image, show_player_image, sleep, text_metrics, wait_event,
};
use super::stack_overflow::StackOverflow;
use crate::error::SgleamError;
use crate::host::{Host, HostOptions};
use crate::scene::Loaded;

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
            SGLEAM answer_size();
            SGLEAM answer(buffer: i32, capacity: i32);
            SGLEAM path_box(commands: i32, size: i32, result: i32);
            SGLEAM text_metrics(text: i32, size: i32, result: i32);
            SGLEAM load_image(data_uri: i32, size: i32, result: i32);
            SGLEAM same_pixels(a: i32, a_size: i32, b: i32, b_size: i32, width: f64, height: f64, result: i32);
            SGLEAM print_image(image: i32, size: i32, width: f64, height: f64, result: i32);
            SGLEAM show_image(image: i32, size: i32, width: f64, height: f64, result: i32);
            SGLEAM show_player_image(player: i32, image: i32, size: i32, width: f64, height: f64, result: i32);
            SGLEAM open_mworld(min_players: i32, max_players: i32);
            SGLEAM close_display();
            SGLEAM wait_event(ms: i64);
            SGLEAM sleep(ms: i64);
            SGLEAM image_to_svg(image: i32, size: i32, width: f64, height: f64);
        }
    };
}
pub(super) use memory_functions;

/// What a function gives back, as the number that the program receives.
pub(super) trait Status {
    fn status(self, state: &mut ProgramState) -> i32;
}

/// The number of the error, or 0, as the functions of WASI return.
impl Status for Result<(), Errno> {
    fn status(self, _state: &mut ProgramState) -> i32 {
        errno(self)
    }
}

impl Status for i32 {
    fn status(self, _state: &mut ProgramState) -> i32 {
        self
    }
}

/// An import that sgleam does not provide comes from an `@external` of the
/// user, so it is an error of the user and not of sgleam.
pub(super) fn unknown_import(module: &str, name: &str) -> SgleamError {
    SgleamError::UnknownImport {
        module: module.into(),
        name: name.into(),
    }
}

/// An error of WASI, with its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// The displays of the program.
    pub(super) host: Host,
    /// True while the frames of a world or of an animation have a display, for
    /// the ticker.
    displaying: Arc<AtomicBool>,
    /// What the last stack overflow that `wasm_try` caught shows.
    stack_overflow: String,
    /// The answer of the last function of `images.rs` that has one.
    pub(super) answer: Vec<u8>,
    /// The images that the program loaded, by their numbers.
    pub(super) images: Vec<Loaded>,
}

impl ProgramState {
    pub(super) fn new(args: &[String], io: Io, options: HostOptions) -> ProgramState {
        ProgramState {
            args: args.to_vec(),
            io,
            start: Instant::now(),
            host: Host::new(options),
            displaying: Arc::default(),
            stack_overflow: String::new(),
            answer: Vec::new(),
            images: Vec::new(),
        }
    }

    /// Keeps `overflow`, which `wasm_try` caught, for `sgleam.stack_overflow`.
    pub(super) fn caught(&mut self, overflow: &StackOverflow) {
        self.stack_overflow = overflow.to_string();
    }

    pub(super) fn displaying(&self) -> Arc<AtomicBool> {
        self.displaying.clone()
    }

    /// Shows a frame with `show`, which may open the display, and returns what
    /// it returns: `true` if there is a display, `false` otherwise.
    pub(super) fn show_frame(
        &self,
        show: impl FnOnce(&Host) -> Result<bool, String>,
    ) -> Result<bool, String> {
        self.displaying.store(true, Ordering::Release);
        let shown = show(&self.host);
        self.displaying
            .store(matches!(shown, Ok(true)), Ordering::Release);
        shown
    }

    /// Closes the display that a program left open, or that it asks to close,
    /// and prints the lines that were under the frame.
    pub(super) fn close_display(&mut self) {
        let lines = self.host.close_frames();
        self.displaying.store(false, Ordering::Release);
        for line in lines {
            self.print(&line);
        }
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

pub(super) fn bytes(memory: &[u8], address: i32, size: usize) -> Result<&[u8], Errno> {
    let start = address as u32 as usize;
    memory
        .get(start..start.saturating_add(size))
        .ok_or(Errno::Fault)
}

pub(super) fn bytes_mut(memory: &mut [u8], address: i32, size: usize) -> Result<&mut [u8], Errno> {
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

pub(super) fn store(memory: &mut [u8], address: i32, value: &[u8]) -> Result<(), Errno> {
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

/// The address and the size of the buffer `i` of the array at `iovecs`.
fn iovec(memory: &[u8], iovecs: i32, i: i32) -> Result<(i32, usize), Errno> {
    let iovec = iovecs.wrapping_add(8 * i);
    let buffer = load_u32(memory, iovec)? as i32;
    let length = load_u32(memory, iovec.wrapping_add(4))? as usize;
    Ok((buffer, length))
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
        let (buffer, length) = iovec(memory, iovecs, i)?;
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
    if fd == 1 && shown_under_frame(memory, state, iovecs, count)? {
        let written = (0..count).try_fold(0, |sum, i| Ok(sum + iovec(memory, iovecs, i)?.1))?;
        return store_u32(memory, size, written);
    }
    let out = match fd {
        1 => &mut state.io.stdout,
        2 => &mut state.io.stderr,
        _ => return Err(Errno::Badf),
    };
    let mut written = 0;
    for i in 0..count {
        let (buffer, length) = iovec(memory, iovecs, i)?;
        out.write_all(bytes(memory, buffer, length)?)
            .map_err(|_| Errno::Io)?;
        written += length;
    }
    out.flush().map_err(|_| Errno::Io)?;
    store_u32(memory, size, written)
}

/// Returns `true` if the buffers are whole lines that the terminal shows under
/// the frame of a world, `false` otherwise.
fn shown_under_frame(
    memory: &[u8],
    state: &ProgramState,
    iovecs: i32,
    count: i32,
) -> Result<bool, Errno> {
    let mut text = Vec::new();
    for i in 0..count {
        let (buffer, length) = iovec(memory, iovecs, i)?;
        text.extend_from_slice(bytes(memory, buffer, length)?);
    }
    let line = str::from_utf8(&text)
        .ok()
        .and_then(|text| text.strip_suffix('\n'));
    Ok(line.is_some_and(|line| state.host.show_under_frame(line)))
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

#[cfg(test)]
mod tests {
    use std::io::{self, Read, Write};
    use std::time::Duration;

    use super::{
        Errno, MONOTONIC, ProgramState, REALTIME, clock_time_get, fd_read, fd_write, load_u32,
        store, store_u32,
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
        let mut memory = vec![0; 64];
        store(&mut memory, 16, text.as_bytes()).expect("store the text");
        store_u32(&mut memory, 0, 16).expect("store the address");
        store_u32(&mut memory, 4, text.len()).expect("store the size");
        memory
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
            assert_eq!(fd_write(&mut memory, &mut state, fd, 0, 1, 8), Ok(()));
            assert_eq!(load_u32(&memory, 8), Ok(text.len() as u32));
        }
        assert_eq!(stdout.text(), "out");
        assert_eq!(stderr.text(), "error");
    }

    #[test]
    fn a_descriptor_that_is_not_open_is_badf() {
        for fd in [1, 2, 3, -1] {
            let result = fd_read(&mut memory("text"), &mut broken(), fd, 0, 1, 8);
            assert_eq!(result, Err(Errno::Badf), "{fd}");
        }
        for fd in [0, 3, -1] {
            let result = fd_write(&mut memory("text"), &mut broken(), fd, 0, 1, 8);
            assert_eq!(result, Err(Errno::Badf), "{fd}");
        }
    }

    #[test]
    fn a_stream_that_fails_is_io() {
        let result = fd_read(&mut memory("text"), &mut broken(), 0, 0, 1, 8);
        assert_eq!(result, Err(Errno::Io));
        for fd in [1, 2] {
            let result = fd_write(&mut memory("text"), &mut broken(), fd, 0, 1, 8);
            assert_eq!(result, Err(Errno::Io), "{fd}");
        }
    }

    #[test]
    fn an_address_out_of_the_memory_is_fault() {
        for address in [61, 64, -1] {
            let result = fd_write(&mut memory("text"), &mut broken(), 1, address, 1, 8);
            assert_eq!(result, Err(Errno::Fault), "{address}");
        }
    }

    fn time(state: &mut ProgramState, clock: i32) -> Result<Duration, Errno> {
        let mut memory = [0; 8];
        clock_time_get(&mut memory, state, clock, 0, 0)?;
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
