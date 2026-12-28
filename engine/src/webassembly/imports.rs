//! What a program can import. The functions here work over the bytes of its
//! memory: the ones of `images.rs` and of `wasi.rs`, and `sgleam.stack_overflow`,
//! which follows the rules of WASI. `wasm_try` is in each engine, as it calls the
//! program.

use std::borrow::Cow;
use std::io::Write;

use super::Io;
pub(super) use super::images::{
    answer, answer_size, close_display, image_to_svg, load_image, open_mworld, path_box,
    print_image, repl_place, repl_quiet, same_pixels, show_image, show_player_image, sleep,
    text_metrics, wait_event,
};
use super::repl_files::ReplFiles;
use super::stack_overflow::StackOverflow;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use super::wasi::{
    WASI, args_get, args_sizes_get, clock_time_get, fd_read, fd_write, random_get,
};
use crate::error::SgleamError;
use crate::host::{Host, HostOptions};
use crate::scene::Loaded;

/// The module of the functions that only sgleam has.
#[cfg(not(target_arch = "wasm32"))]
pub(super) const SGLEAM: &str = "sgleam";

/// Calls the macro `$each` with the functions of the module `sgleam` that every
/// engine declares in the same way: the name, the function of this file, the
/// name of the export that the engine on the page makes of it, and the
/// parameters.
macro_rules! sgleam_functions {
    ($each:ident) => {
        $each! {
            SGLEAM "answer_size" answer_size as sgleam_answer_size();
            SGLEAM "answer" answer as sgleam_answer(buffer: i32);
            SGLEAM "repl_place" repl_place as sgleam_repl_place(file: i32, size: i32, line: i64, kind: i32);
            SGLEAM "repl_quiet" repl_quiet as sgleam_repl_quiet(change: i32);
            SGLEAM "path_box" path_box as sgleam_path_box(commands: i32, size: i32, result: i32);
            SGLEAM "text_metrics" text_metrics as sgleam_text_metrics(text: i32, size: i32, result: i32);
            SGLEAM "load_image" load_image as sgleam_load_image(data_uri: i32, size: i32, result: i32);
            SGLEAM "same_pixels" same_pixels as sgleam_same_pixels(a: i32, a_size: i32, b: i32, b_size: i32, width: f64, height: f64, result: i32);
            SGLEAM "print_image" print_image as sgleam_print_image(image: i32, size: i32, width: f64, height: f64, result: i32);
            SGLEAM "show_image" show_image as sgleam_show_image(image: i32, size: i32, width: f64, height: f64, result: i32);
            SGLEAM "show_player_image" show_player_image as sgleam_show_player_image(player: i32, image: i32, size: i32, width: f64, height: f64, result: i32);
            SGLEAM "open_mworld" open_mworld as sgleam_open_mworld(min_players: i32, max_players: i32);
            SGLEAM "close_display" close_display as sgleam_close_display();
            SGLEAM "wait_event" wait_event as sgleam_wait_event(ms: i64);
            SGLEAM "sleep" sleep as sgleam_sleep(ms: i64);
            SGLEAM "image_to_svg" image_to_svg as sgleam_image_to_svg(image: i32, size: i32, width: f64, height: f64);
        }
    };
}
pub(super) use sgleam_functions;

/// As `sgleam_functions`, with the ones that the engine on the page has in
/// another way: the page gives the WASI, and the calls of a stack overflow come
/// from the browser.
#[cfg(not(target_arch = "wasm32"))]
macro_rules! native_functions {
    ($each:ident) => {
        $each! {
            WASI "args_sizes_get" args_sizes_get(count: i32, size: i32);
            WASI "args_get" args_get(pointers: i32, buffer: i32);
            WASI "random_get" random_get(buffer: i32, size: i32);
            WASI "clock_time_get" clock_time_get(clock: i32, precision: i64, time: i32);
            WASI "fd_read" fd_read(fd: i32, iovecs: i32, count: i32, size: i32);
            WASI "fd_write" fd_write(fd: i32, iovecs: i32, count: i32, size: i32);
            SGLEAM "stack_overflow" stack_overflow(buffer: i32, capacity: i32, size: i32);
        }
    };
}
#[cfg(not(target_arch = "wasm32"))]
pub(super) use native_functions;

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
#[cfg_attr(
    target_arch = "wasm32",
    expect(dead_code, reason = "the page gives the WASI")
)]
pub(super) enum Errno {
    /// The file descriptor is not open.
    Badf = 8,
    /// The address is out of the memory.
    Fault = 21,
    /// An argument has no meaning.
    Inval = 28,
    Io = 29,
}

/// What the functions know of the program that calls them.
pub(super) struct ProgramState {
    #[cfg_attr(
        target_arch = "wasm32",
        expect(dead_code, reason = "the page gives the WASI")
    )]
    pub(super) args: Vec<String>,
    pub(super) io: Io,
    /// The displays of the program.
    pub(super) host: Host,
    /// What the last stack overflow that `wasm_try` caught shows.
    stack_overflow: String,
    /// The modules that the REPL wrote for the program and for the ones before.
    pub(super) repl_files: ReplFiles,
    /// How many calls that no `echo` of the REPL shows in are running.
    pub(super) quiet: i32,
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
            host: Host::new(options),
            stack_overflow: String::new(),
            repl_files: ReplFiles::default(),
            quiet: 0,
            answer: Vec::new(),
            images: Vec::new(),
        }
    }

    /// Keeps `overflow`, which `wasm_try` caught, for `sgleam.stack_overflow`.
    pub(super) fn caught(&mut self, overflow: &StackOverflow) {
        self.stack_overflow = overflow.to_string();
    }

    /// Closes the display that a program left open, or that it asks to close,
    /// and prints the lines that were under the frame.
    pub(super) fn close_display(&mut self) {
        for line in self.host.close_frames() {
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

/// The memory of the program that calls a function. The addresses are the ones
/// that the program gives, and an address out of the memory is an error.
pub(super) trait Memory {
    fn read(&self, address: i32, size: usize) -> Result<Cow<'_, [u8]>, Errno>;

    /// Writes all of `bytes`, or nothing.
    fn write(&mut self, address: i32, bytes: &[u8]) -> Result<(), Errno>;
}

impl Memory for [u8] {
    fn read(&self, address: i32, size: usize) -> Result<Cow<'_, [u8]>, Errno> {
        let start = address as u32 as usize;
        self.get(start..start.saturating_add(size))
            .map(Cow::Borrowed)
            .ok_or(Errno::Fault)
    }

    fn write(&mut self, address: i32, bytes: &[u8]) -> Result<(), Errno> {
        let start = address as u32 as usize;
        self.get_mut(start..start.saturating_add(bytes.len()))
            .ok_or(Errno::Fault)?
            .copy_from_slice(bytes);
        Ok(())
    }
}

pub(super) fn store_u32(
    memory: &mut (impl Memory + ?Sized),
    address: i32,
    value: usize,
) -> Result<(), Errno> {
    let value = u32::try_from(value).map_err(|_| Errno::Inval)?;
    memory.write(address, &value.to_le_bytes())
}

/// Writes the text of the last stack overflow that `wasm_try` caught at
/// `buffer`, if it fits in `capacity`, and the size of the text at `size`.
pub(super) fn stack_overflow(
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    buffer: i32,
    capacity: i32,
    size: i32,
) -> Result<(), Errno> {
    let text = state.stack_overflow.as_bytes();
    if text.len() <= capacity as u32 as usize {
        memory.write(buffer, text)?;
    }
    store_u32(memory, size, text.len())
}
