//! What a program can import. The functions here work over the bytes of its
//! memory: the ones of `images.rs` and of `wasi.rs`, and `sgleam.stack_overflow`,
//! which follows the rules of WASI. srepl and the page have `wasm_try`, as it
//! calls the program.

use std::borrow::Cow;
use std::io::{self, Write};

use super::Io;
pub(super) use super::images::{
    answer, answer_size, close_display, image_to_svg, load_image, open_mworld, path_box,
    print_image, prints_images, repl_place, same_pixels, show_image, show_player_image, sleep,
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

/// Calls the macro `$each` with the functions of the module `sgleam` that
/// `swasm.rs` and `page.rs` declare: the name, the function of this file, the
/// name of the export that the page makes of it, and the parameters.
macro_rules! sgleam_functions {
    ($each:ident) => {
        $each! {
            SGLEAM "answer_size" answer_size as sgleam_answer_size();
            SGLEAM "answer" answer as sgleam_answer(buffer: i32);
            SGLEAM "repl_place" repl_place as sgleam_repl_place(file: i32, size: i32, line: i64, kind: i32);
            SGLEAM "path_box" path_box as sgleam_path_box(commands: i32, size: i32, result: i32);
            SGLEAM "text_metrics" text_metrics as sgleam_text_metrics(text: i32, size: i32, result: i32);
            SGLEAM "load_image" load_image as sgleam_load_image(data_uri: i32, size: i32, result: i32);
            SGLEAM "same_pixels" same_pixels as sgleam_same_pixels(a: i32, a_size: i32, b: i32, b_size: i32, width: f64, height: f64, result: i32);
            SGLEAM "print_image" print_image as sgleam_print_image(image: i32, size: i32, width: f64, height: f64, result: i32);
            SGLEAM "prints_images" prints_images as sgleam_prints_images();
            SGLEAM "show_image" show_image as sgleam_show_image(image: i32, size: i32, width: f64, height: f64, result: i32);
            SGLEAM "show_player_image" show_player_image as sgleam_show_player_image(player: i32, image: i32, size: i32, width: f64, height: f64, result: i32);
            SGLEAM "open_mworld" open_mworld as sgleam_open_mworld(min_players: i32, max_players: i32);
            SGLEAM "close_display" close_display as sgleam_close_display();
            SGLEAM "wait_event" wait_event as sgleam_wait_event(ms: i64);
            SGLEAM "coverage_hit" coverage_hit as sgleam_coverage_hit(mark: f64);
            SGLEAM "sleep" sleep as sgleam_sleep(ms: i64);
            SGLEAM "image_to_svg" image_to_svg as sgleam_image_to_svg(image: i32, size: i32, width: f64, height: f64);
        }
    };
}
pub(super) use sgleam_functions;

/// What a function gives back, as the number that the program receives.
pub(super) trait Status {
    fn status(self, state: &mut ProgramState) -> i32;
}

/// The number of the error, or 0, as the functions of WASI return.
impl Status for Result<(), Errno> {
    fn status(self, _state: &mut ProgramState) -> i32 {
        match self {
            Ok(()) => 0,
            Err(errno) => errno as i32,
        }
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
    /// The answer of the last function of `images.rs` that has one.
    pub(super) answer: Vec<u8>,
    /// The images that the program loaded, by their numbers.
    pub(super) images: Vec<Loaded>,
    /// If each coverage mark of the program ran, by its number.
    pub(super) marks: Vec<bool>,
    /// The first read of stdin that failed.
    pub(super) failed_read: Option<io::Error>,
    /// The first write to stdout that failed.
    failed_write: Option<io::Error>,
}

impl ProgramState {
    pub(super) fn new(args: &[String], io: Io, options: HostOptions) -> ProgramState {
        ProgramState {
            args: args.to_vec(),
            io,
            host: Host::new(options),
            stack_overflow: String::new(),
            repl_files: ReplFiles::default(),
            answer: Vec::new(),
            images: Vec::new(),
            marks: Vec::new(),
            failed_read: None,
            failed_write: None,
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

    /// Writes a line to the stdout of the program. `written` gives a failure.
    pub(super) fn print(&mut self, line: &str) {
        let _ = self.write_stdout(format!("{line}\n").as_bytes());
    }

    /// Writes `text` to the stdout of the program and flushes it, so that it
    /// shows at once.
    pub(super) fn write_stdout(&mut self, text: &[u8]) -> Result<(), Errno> {
        let stdout = &mut self.io.stdout;
        stdout
            .write_all(text)
            .and_then(|()| stdout.flush())
            .map_err(|err| {
                self.failed_write.get_or_insert(err);
                Errno::Io
            })
    }

    /// Returns an error if a read of stdin or a write to stdout failed. It ends
    /// the program, which does not print it.
    pub(super) fn check_streams(&mut self) -> Result<(), SgleamError> {
        if let Some(err) = self.failed_read.take() {
            return Err(SgleamError::InputNotRead(err));
        }
        match self.failed_write.take() {
            Some(err) => Err(SgleamError::OutputNotWritten(err)),
            None => Ok(()),
        }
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

/// Keeps that the coverage mark `mark` ran. A program that the engine did not
/// mark has none to keep.
pub(super) fn coverage_hit(
    _memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    mark: f64,
) -> i32 {
    if let Some(ran) = state.marks.get_mut(mark as usize) {
        *ran = true;
    }
    0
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
