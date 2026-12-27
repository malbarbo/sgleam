//! The functions of the module `sgleam` that `sgleam/internal/host` imports,
//! to measure, to draw and to show the images. That module says how they give
//! their results, and `scene/encoded.rs` how an image comes.

use sinteract::scene::Scene;

use super::imports::{Errno, ProgramState, Status, bytes, bytes_mut, store};
use crate::host;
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

/// 0, or 1 with the message as the answer.
impl Status for Result<(), HostError> {
    fn status(self, state: &mut ProgramState) -> i32 {
        match self {
            Ok(()) => 0,
            Err(HostError(message)) => {
                state.answer = message.into_bytes();
                1
            }
        }
    }
}

/// The size of the answer of the last function that has one.
pub(super) fn answer_size(_memory: &mut [u8], state: &mut ProgramState) -> i32 {
    state.answer.len() as i32
}

/// Writes the answer at `buffer`, which has `capacity` bytes. The host keeps
/// it no more.
pub(super) fn answer(
    memory: &mut [u8],
    state: &mut ProgramState,
    buffer: i32,
    capacity: i32,
) -> Result<(), Errno> {
    let answer = std::mem::take(&mut state.answer);
    bytes_mut(memory, buffer, capacity as u32 as usize)?
        .get_mut(..answer.len())
        .ok_or(Errno::Inval)?
        .copy_from_slice(&answer);
    Ok(())
}

/// Reads the `size` bytes at `address`, with `images` as the ones that a bitmap
/// can name.
fn encoded<'a>(
    memory: &'a [u8],
    images: &'a [Loaded],
    address: i32,
    size: i32,
) -> Result<Encoded<'a>, Errno> {
    let bytes = bytes(memory, address, size as u32 as usize)?;
    Ok(Encoded::new(bytes, images))
}

fn store_floats(memory: &mut [u8], address: i32, floats: &[f64]) -> Result<(), Errno> {
    let bytes: Vec<u8> = floats.iter().flat_map(|x| x.to_be_bytes()).collect();
    store(memory, address, &bytes)
}

/// Writes at `result` the box of the commands at `address`, as four floats.
pub(super) fn path_box(
    memory: &mut [u8],
    _state: &mut ProgramState,
    address: i32,
    size: i32,
    result: i32,
) -> Result<(), HostError> {
    let mut encoded = encoded(memory, &[], address, size)?;
    let commands = encoded.commands()?;
    let (x0, y0, x1, y1) = scene::path_box(&encoded.end(commands)?);
    Ok(store_floats(memory, result, &[x0, y0, x1, y1])?)
}

/// Writes at `result` the width and the height of the text at `address`.
pub(super) fn text_metrics(
    memory: &mut [u8],
    _state: &mut ProgramState,
    address: i32,
    size: i32,
    result: i32,
) -> Result<(), HostError> {
    let mut encoded = encoded(memory, &[], address, size)?;
    let text = encoded.text()?;
    let (width, height) = encoded.end(text)?.metrics();
    Ok(store_floats(memory, result, &[width, height])?)
}

/// The image at `address` drawn on a canvas of `width` by `height`.
fn scene_at(
    memory: &[u8],
    state: &ProgramState,
    address: i32,
    size: i32,
    width: f64,
    height: f64,
) -> Result<Scene, HostError> {
    let mut encoded = encoded(memory, &state.images, address, size)?;
    let scene = scene::to_scene(&mut encoded, (), width, height)?;
    Ok(encoded.end(scene)?)
}

/// Answers the svg of the image at `address`.
pub(super) fn image_to_svg(
    memory: &mut [u8],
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
    memory: &mut [u8],
    state: &mut ProgramState,
    address: i32,
    size: i32,
    result: i32,
) -> Result<(), HostError> {
    // The program passes a `String`, which is always UTF-8.
    let data_uri =
        str::from_utf8(bytes(memory, address, size as u32 as usize)?).map_err(|_| Errno::Inval)?;
    let Some((width, height, image)) = scene::load_image(data_uri) else {
        return Ok(store(memory, result, &[0])?);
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
    Ok(store(memory, result, &found)?)
}

/// Writes at `result` a 1 if the images at `a` and at `b` draw the same pixels
/// on a canvas of `width` by `height`, a 0 otherwise.
#[expect(clippy::too_many_arguments, reason = "the program passes each one")]
pub(super) fn same_pixels(
    memory: &mut [u8],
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
        let mut encoded = encoded(memory, &state.images, address, size)?;
        let leaves = scene::leaves(&mut encoded, ())?;
        Ok(encoded.end(leaves)?)
    };
    let same = scene::same_pixels(leaves_at(a, a_size)?, leaves_at(b, b_size)?, width, height)
        .map_err(|error| HostError(error.to_string()))?;
    Ok(store(memory, result, &[same.into()])?)
}

/// Prints the image at `address` in the terminal, and writes at `result` a 1
/// if a terminal shows it, a 0 otherwise.
pub(super) fn print_image(
    memory: &mut [u8],
    state: &mut ProgramState,
    address: i32,
    size: i32,
    width: f64,
    height: f64,
    result: i32,
) -> Result<(), HostError> {
    let scene = scene_at(memory, state, address, size, width, height)?;
    let shown = state.host.print_scene(&scene);
    Ok(store(memory, result, &[shown.into()])?)
}

/// Shows the image at `address` as a frame of an animation, and writes at
/// `result` a 1 if there is a display, a 0 otherwise.
pub(super) fn show_image(
    memory: &mut [u8],
    state: &mut ProgramState,
    address: i32,
    size: i32,
    width: f64,
    height: f64,
    result: i32,
) -> Result<(), HostError> {
    let scene = scene_at(memory, state, address, size, width, height)?;
    let shown = state
        .show_frame(|host| host.show_scene(scene))
        .map_err(HostError)?;
    Ok(store(memory, result, &[shown.into()])?)
}

/// As `show_image`, for the next frame of one player.
#[expect(clippy::too_many_arguments, reason = "the program passes each one")]
pub(super) fn show_player_image(
    memory: &mut [u8],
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
        .show_frame(|host| host.show_player_scene(player as u32, scene))
        .map_err(HostError)?;
    Ok(store(memory, result, &[shown.into()])?)
}

/// Starts a world, and answers the number and the nickname of each player.
pub(super) fn open_mworld(
    _memory: &mut [u8],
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

pub(super) fn close_display(_memory: &mut [u8], state: &mut ProgramState) -> i32 {
    state.close_display();
    0
}

/// Answers the event of the display that `Host::wait_event` gives.
pub(super) fn wait_event(_memory: &mut [u8], state: &mut ProgramState, ms: i64) -> i32 {
    let event = state.host.wait_event(u64::try_from(ms).unwrap_or(0));
    state.answer = encode_strings(&event);
    0
}

pub(super) fn sleep(_memory: &mut [u8], _state: &mut ProgramState, ms: i64) -> i32 {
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
