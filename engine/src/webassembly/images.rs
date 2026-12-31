//! The functions of the module `sgleam` that `sgleam/internal/host` imports,
//! to measure, to draw and to show the images, to place a line of the REPL and to
//! silence its `echo`.
//! That module says how they give their results, and `scene/encoded.rs` how an
//! image comes.

use sinteract::scene::Scene;

use super::imports::{Errno, Memory, ProgramState, Status};
use super::repl_files::Place;
use crate::host::{self, check_interrupt};
use crate::scene::encoded::{Encoded, Malformed};
use crate::scene::{self, Loaded, Run};

/// Why a function could not do its work, which ends the program with the
/// message.
pub(super) struct HostError(String);

impl From<Errno> for HostError {
    fn from(errno: Errno) -> HostError {
        HostError(format!("sgleam received a wrong address ({errno:?})"))
    }
}

impl From<Malformed> for HostError {
    fn from(_: Malformed) -> HostError {
        HostError("sgleam received an image that it can not read".into())
    }
}

/// 0, 1 with the message as the answer, or 2 if a Stop arrived. A Stop makes the
/// session fail to open, and that error is not the program's.
impl Status for Result<(), HostError> {
    fn status(self, state: &mut ProgramState) -> i32 {
        match self {
            Ok(()) => 0,
            Err(_) if check_interrupt() => 2,
            Err(HostError(message)) => {
                state.answer = message.into_bytes();
                1
            }
        }
    }
}

/// The size of the answer of the last function that has one.
pub(super) fn answer_size(_memory: &mut (impl Memory + ?Sized), state: &mut ProgramState) -> i32 {
    state.answer.len() as i32
}

/// Writes the answer at `buffer`, which has the size that `answer_size` gave.
/// The host keeps it no more.
pub(super) fn answer(
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    buffer: i32,
) -> Result<(), Errno> {
    memory.write(buffer, &std::mem::take(&mut state.answer))
}

/// Writes at `kind` where the line `line` of the module with the name in the
/// `size` bytes at `file` is: 0 for a file of the user, 1 for an input of the
/// REPL, and 2 for a line that the REPL wrote. The answer is the text of the
/// place, but for a file.
pub(super) fn repl_place(
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    file: i32,
    size: i32,
    line: i64,
    kind: i32,
) -> Result<(), HostError> {
    let file = memory.read(file, size as u32 as usize)?;
    let file = String::from_utf8_lossy(&file);
    let (number, text) = match state.repl_files.place(&file, usize::try_from(line).ok()) {
        Place::File => (0, String::new()),
        Place::Input(place) => (1, place),
        Place::Written(place) => (2, place.into()),
    };
    state.answer = text.into_bytes();
    Ok(memory.write(kind, &[number])?)
}

/// Adds `change` to the number of calls that no `echo` shows in, and returns
/// it.
pub(super) fn repl_quiet(
    _memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    change: i32,
) -> i32 {
    state.quiet = state.quiet.saturating_add(change);
    state.quiet
}

/// What `read` reads from the `size` bytes at `address`, with `images` as the
/// ones that a bitmap can name.
fn decode<T>(
    memory: &(impl Memory + ?Sized),
    images: &[Loaded],
    address: i32,
    size: i32,
    read: impl FnOnce(&mut Encoded<'_>) -> Result<T, Malformed>,
) -> Result<T, HostError> {
    let bytes = memory.read(address, size as u32 as usize)?;
    Ok(Encoded::read_all(&bytes, images, read)?)
}

fn store_floats(
    memory: &mut (impl Memory + ?Sized),
    address: i32,
    floats: &[f64],
) -> Result<(), Errno> {
    let bytes: Vec<u8> = floats.iter().flat_map(|x| x.to_be_bytes()).collect();
    memory.write(address, &bytes)
}

/// Writes at `result` the box of the commands at `address`, as four floats.
pub(super) fn path_box(
    memory: &mut (impl Memory + ?Sized),
    _state: &mut ProgramState,
    address: i32,
    size: i32,
    result: i32,
) -> Result<(), HostError> {
    let commands = decode(memory, &[], address, size, |encoded| encoded.commands())?;
    let (x0, y0, x1, y1) = scene::path_box(&commands);
    Ok(store_floats(memory, result, &[x0, y0, x1, y1])?)
}

/// Writes at `result` the width and the height of the text at `address`.
pub(super) fn text_metrics(
    memory: &mut (impl Memory + ?Sized),
    _state: &mut ProgramState,
    address: i32,
    size: i32,
    result: i32,
) -> Result<(), HostError> {
    let text = decode(memory, &[], address, size, |encoded| encoded.text())?;
    let (width, height) = text.metrics();
    Ok(store_floats(memory, result, &[width, height])?)
}

/// The image at `address` drawn on a canvas of `width` by `height`.
fn scene_at(
    memory: &(impl Memory + ?Sized),
    state: &ProgramState,
    address: i32,
    size: i32,
    width: f64,
    height: f64,
) -> Result<Scene, HostError> {
    decode(memory, &state.images, address, size, |encoded| {
        scene::to_scene(encoded, (), width, height)
    })
}

/// Answers the svg of the image at `address`.
pub(super) fn image_to_svg(
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    address: i32,
    size: i32,
    width: f64,
    height: f64,
) -> Result<(), HostError> {
    let scene = scene_at(memory, state, address, size, width, height)?;
    state.answer = scene::to_svg(&scene).into_bytes();
    Ok(())
}

/// Writes at `result` a 1, the number of the image in the data URI at
/// `address`, its width and its height, or only a 0 when the data URI holds no
/// image. The same file always has the same number. The program can not say
/// when it drops an image, so the host keeps each one until the program ends.
pub(super) fn load_image(
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    address: i32,
    size: i32,
    result: i32,
) -> Result<(), HostError> {
    // The program passes a `String`, which is always UTF-8.
    let data_uri = memory.read(address, size as u32 as usize)?;
    let data_uri = str::from_utf8(&data_uri).map_err(|_| Errno::Inval)?;
    let Some((width, height, image)) = scene::load_image(data_uri) else {
        return Ok(memory.write(result, &[0])?);
    };
    let known = state.images.iter().position(|known| *known == image);
    let number = known.unwrap_or_else(|| {
        state.images.push(image);
        state.images.len() - 1
    });
    let number = u32::try_from(number).map_err(|_| Errno::Inval)?;
    let mut found = vec![1];
    found.extend(number.to_be_bytes());
    found.extend(width.to_be_bytes());
    found.extend(height.to_be_bytes());
    Ok(memory.write(result, &found)?)
}

/// Writes at `result` a 1 if the images at `a` and at `b` draw the same pixels
/// on a canvas of `width` by `height`, a 0 otherwise.
#[expect(clippy::too_many_arguments, reason = "the program passes each one")]
pub(super) fn same_pixels(
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    a: i32,
    a_size: i32,
    b: i32,
    b_size: i32,
    width: f64,
    height: f64,
    result: i32,
) -> Result<(), HostError> {
    let leaves_at = |address, size| -> Result<Vec<Run>, HostError> {
        decode(memory, &state.images, address, size, |encoded| {
            scene::leaves(encoded, ())
        })
    };
    let same = scene::same_pixels(leaves_at(a, a_size)?, leaves_at(b, b_size)?, width, height)
        .map_err(|error| HostError(error.to_string()))?;
    Ok(memory.write(result, &[same.into()])?)
}

/// Prints the image at `address` in the terminal, and writes at `result` a 1
/// if a terminal shows it, a 0 otherwise.
pub(super) fn print_image(
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    address: i32,
    size: i32,
    width: f64,
    height: f64,
    result: i32,
) -> Result<(), HostError> {
    let scene = scene_at(memory, state, address, size, width, height)?;
    let shown = state.host.print_scene(&scene);
    Ok(memory.write(result, &[shown.into()])?)
}

/// Returns 1 if there is a terminal for `print_image`, 0 otherwise.
pub(super) fn prints_images(_memory: &mut (impl Memory + ?Sized), state: &mut ProgramState) -> i32 {
    state.host.prints_images().into()
}

/// Shows the image at `address` as a frame of an animation, and writes at
/// `result` a 1 if there is a display, a 0 otherwise.
pub(super) fn show_image(
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    address: i32,
    size: i32,
    width: f64,
    height: f64,
    result: i32,
) -> Result<(), HostError> {
    let scene = scene_at(memory, state, address, size, width, height)?;
    let shown = state.host.show_scene(scene).map_err(HostError)?;
    Ok(memory.write(result, &[shown.into()])?)
}

/// As `show_image`, for the next frame of one player.
#[expect(clippy::too_many_arguments, reason = "the program passes each one")]
pub(super) fn show_player_image(
    memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    player: i32,
    address: i32,
    size: i32,
    width: f64,
    height: f64,
    result: i32,
) -> Result<(), HostError> {
    let scene = scene_at(memory, state, address, size, width, height)?;
    let shown = state
        .host
        .show_player_scene(player as u32, scene)
        .map_err(HostError)?;
    Ok(memory.write(result, &[shown.into()])?)
}

/// Starts a world, and answers the number and the nickname of each player.
pub(super) fn open_mworld(
    _memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    min_players: i32,
    max_players: i32,
) -> Result<(), HostError> {
    let players = state
        .host
        .open_mworld(min_players as u32, max_players as u32)
        .map_err(HostError)?;
    state.answer = encode_strings(&players);
    Ok(())
}

pub(super) fn close_display(_memory: &mut (impl Memory + ?Sized), state: &mut ProgramState) -> i32 {
    state.close_display();
    0
}

/// Answers the event of the display that `Host::wait_event` gives.
pub(super) fn wait_event(
    _memory: &mut (impl Memory + ?Sized),
    state: &mut ProgramState,
    ms: i64,
) -> i32 {
    let event = state.host.wait_event(u64::try_from(ms).unwrap_or(0));
    state.answer = encode_strings(&event);
    0
}

pub(super) fn sleep(
    _memory: &mut (impl Memory + ?Sized),
    _state: &mut ProgramState,
    ms: i64,
) -> i32 {
    host::sleep(u64::try_from(ms).unwrap_or(0));
    0
}

/// The size of each string, as a big endian `u32`, and its bytes.
fn encode_strings(strings: &[String]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for string in strings {
        bytes.extend((string.len() as u32).to_be_bytes());
        bytes.extend(string.as_bytes());
    }
    bytes
}
