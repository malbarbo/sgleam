//! What a program asks of the world around it. The page answers in `wasm` and
//! the operating system in `native`.
//!
//! Each target provides every function re-exported below, under the name and
//! with the meaning written here. A `cfg` on a re-export says that only one
//! target has the function, and whatever asks for it says the same `cfg`.
//! The frames of a world are the same on both, over `Worlds` of sinteract.

#[cfg(not(target_arch = "wasm32"))]
use std::cell::OnceCell;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(not(target_arch = "wasm32"))]
use sinteract::display::Printer;
use sinteract::display::{ShowError, WorldEvent, Worlds};
use sinteract::event::{InputEvent, KeyEvent, KeyKind, PadButton, PadEvent};
use sinteract::scene::Scene;
use sinteract::session::PlayerRange;

/// Makes the world ready to answer. An engine calls it as it is built. The
/// first call does the work and a later one gives back its result.
pub use target::init;

/// Returns `true` if an interruption is waiting, `false` otherwise. The
/// request stays until the next input starts, so every check of the run sees
/// it.
pub use target::check_interrupt;

/// Drops a waiting interruption, so the input about to run does not stop at
/// its first check.
pub use target::clear_interrupt;

/// `system.sleep` holds the program for `ms` milliseconds. An interruption may
/// end it early.
pub use target::sleep;

/// `system.draw_svg` puts a drawing on the page. Only the browser draws, so a
/// native run has no such function.
#[cfg(target_arch = "wasm32")]
pub use target::draw_svg;

/// The choice of the display for the frames of a world and the images of the
/// repl. The browser always draws on the page, so it has no such choice.
#[cfg(not(target_arch = "wasm32"))]
pub use target::DisplayMode;

/// Fails when the terminal does not show the display that the command line
/// names.
#[cfg(not(target_arch = "wasm32"))]
pub use target::check_display;

/// What the command line chooses for the displays of an engine.
pub use target::HostOptions;

#[cfg(target_arch = "wasm32")]
#[path = "host/wasm.rs"]
mod target;
#[cfg(not(target_arch = "wasm32"))]
#[path = "host/native.rs"]
mod target;

/// The time since the host started, which times the ticks of a world.
enum Clock {
    Real {
        start: Instant,
    },
    /// The time moves only in `Host::wait_event`, by what it would wait, so a
    /// world prints the same on a machine that is late.
    Stepped {
        now: Cell<Duration>,
    },
}

/// The time between two ticks of the display with `Clock::Stepped`.
const STEPPED_FRAME: Duration = Duration::from_millis(16);

/// The displays of one engine. The frames show the worlds, and on a native
/// target the printer shows the images of the repl in the terminal.
pub(crate) struct Host {
    options: HostOptions,
    frames: RefCell<Worlds>,
    /// True while the frames have a display.
    displaying: Arc<AtomicBool>,
    clock: Clock,
    // Empty until the first print, so the printer asks the terminal nothing
    // until a run prints an image. `None` inside means there is no terminal to
    // print to.
    #[cfg(not(target_arch = "wasm32"))]
    printer: OnceCell<Option<RefCell<Printer>>>,
}

impl Host {
    pub(crate) fn new(options: HostOptions) -> Host {
        Host {
            options,
            frames: RefCell::new(Worlds::new("sgleam", move || target::stage_mode(options))),
            displaying: Arc::default(),
            clock: if target::has_stepped_clock(options) {
                Clock::Stepped {
                    now: Cell::default(),
                }
            } else {
                Clock::Real {
                    start: Instant::now(),
                }
            },
            #[cfg(not(target_arch = "wasm32"))]
            printer: OnceCell::new(),
        }
    }

    /// `system.elapsed_ms` gives milliseconds since the host started. A world
    /// times its ticks by it, so a change of the system clock does not move
    /// them.
    pub fn elapsed_ms(&self) -> u64 {
        self.elapsed().as_millis() as u64
    }

    /// The time since the host started.
    pub fn elapsed(&self) -> Duration {
        match &self.clock {
            Clock::Real { start } => start.elapsed(),
            Clock::Stepped { now } => now.get(),
        }
    }

    /// True while the frames have a display, for a thread that would end the
    /// process, as only the close of the display gives the terminal back.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn displaying(&self) -> Arc<AtomicBool> {
        self.displaying.clone()
    }

    /// Shows a frame of a world, in a window or the terminal, or in a session
    /// of sinteract on the page. The first frame of a world opens the display
    /// with its own size, and the frame goes out at the next tick of the
    /// display. Returns `true` if the display is open, `false` if `-d` asked
    /// for none, and the error of the display if it failed to open. An
    /// animation has no players, so `--players` is an error.
    pub fn show_scene(&self, scene: Scene) -> Result<bool, String> {
        if let Some(players) = target::players(self.options) {
            return Err(format!(
                "an animation takes no players, and --players asks for {players}"
            ));
        }
        self.show(&mut self.frames.borrow_mut(), |frames| frames.show(scene))
    }

    /// Chooses the players of a multiplayer world and returns alternating
    /// player numbers and nicknames from its fixed start. The first frame
    /// of the world opens its display, at the size of the frame.
    pub fn open_mworld(&self, min_players: u32, max_players: u32) -> Result<Vec<String>, String> {
        let mut frames = self.frames.borrow_mut();
        if frames.is_open() {
            return Err("a world is already running".into());
        }
        let range = PlayerRange::new(min_players, max_players)
            .ok_or_else(|| "the number of players must be between 1 and 1024".to_string())?;
        match frames.open(range) {
            Ok(players) => Ok(players
                .into_iter()
                .flat_map(|(player, nickname)| [player.number().get().to_string(), nickname])
                .collect()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Keeps the latest scene for one player until the next stage tick. The
    /// first scene of a world opens its display. Returns `true` if the
    /// display is open, `false` if `-d` asked for none, and the error of the
    /// display if it failed to open.
    pub fn show_player_scene(&self, player: u32, scene: Scene) -> Result<bool, String> {
        let mut frames = self.frames.borrow_mut();
        let Some(&player) = frames.players().iter().find(|p| p.number().get() == player) else {
            return Ok(false);
        };
        self.show(&mut frames, |frames| frames.show_to(player, scene))
    }

    /// Shows a frame with `show`, which may open the display. Returns `true` if
    /// the frame reaches a display, `false` if there is none, and the error of a
    /// display that failed to open.
    fn show(
        &self,
        frames: &mut Worlds,
        show: impl FnOnce(&mut Worlds) -> Result<(), ShowError>,
    ) -> Result<bool, String> {
        self.displaying.store(true, Ordering::Release);
        let result = show(frames);
        self.displaying
            .store(frames.is_open() && self.shows_frames(), Ordering::Release);
        match result {
            Ok(()) => Ok(self.shows_frames()),
            Err(ShowError::Unavailable | ShowError::NoPlayer(_)) => Ok(false),
            Err(ShowError::Open(error)) => Err(error.to_string()),
        }
    }

    /// Returns `true` if the frames of a world reach a display, `false` if
    /// `-d none` asked for none. The stage still opens and ticks then.
    fn shows_frames(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.options.display != DisplayMode::None;
        #[cfg(target_arch = "wasm32")]
        true
    }

    /// Closes the display of the frames, so the world that comes next opens
    /// its own. A window goes away, and the terminal keeps the last frame on
    /// screen.
    ///
    /// The lines that it returns were under the frame, and the caller prints
    /// them, as they go under it after the close.
    #[must_use]
    pub fn close_frames(&self) -> Vec<String> {
        let lines = self.frames.borrow_mut().close();
        self.displaying.store(false, Ordering::Release);
        lines
    }

    /// Returns `true` if a world or an animation is running, `false` otherwise.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn frames_open(&self) -> bool {
        self.frames.borrow().is_open()
    }

    /// Returns `true` if the terminal shows `line` under the frame of a world,
    /// `false` if the caller prints it. `close_frames` gives it back.
    pub fn show_under_frame(&self, line: &str) -> bool {
        self.frames.borrow_mut().print_line(line)
    }

    /// `console.log` prints a line, and so does `echo`. While the terminal
    /// shows the frames of a world, the line shows under the frame and prints
    /// when the frames close.
    pub fn print_line(&self, line: &str) {
        if !self.show_under_frame(line) {
            println!("{line}");
        }
    }

    /// `system.wait_event` waits at most `ms` milliseconds for an input of a
    /// player, a tick of the display, or the close of the display. For an
    /// input it gives the kind of the event, the number of the player, and
    /// the name of the key or of the pad input, then for a key the modifiers
    /// that are on. A scene shown after a tick goes out at the next one. It
    /// gives nothing when the time runs out.
    pub fn wait_event(&self, ms: u64) -> Vec<String> {
        if let Clock::Stepped { now } = &self.clock {
            return self.step(now, Duration::from_millis(ms));
        }
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            // Short slices, so an interruption ends a long wait at once.
            let deadline = (Instant::now() + Duration::from_millis(10)).min(end);
            let event = self
                .frames
                .borrow_mut()
                .wait(deadline, |error| tracing::warn!("{error}"));
            let event = match event {
                WorldEvent::Key(player, key) => {
                    player_event(player.number().get(), InputEvent::Key(key))
                }
                WorldEvent::Pad(player, pad) => {
                    player_event(player.number().get(), InputEvent::Pad(pad))
                }
                WorldEvent::Frame => return vec!["tick".into()],
                WorldEvent::Close => return vec!["close".into()],
                WorldEvent::Timeout => None,
            };
            if let Some(event) = event {
                return event;
            }
            if Instant::now() >= end || target::check_interrupt() {
                return vec![];
            }
        }
    }

    /// Moves the stepped clock `now` to the next tick of the display, if a
    /// world is open and the tick comes within `wait`, and by `wait` otherwise.
    /// Answers as `wait_event`.
    fn step(&self, now: &Cell<Duration>, wait: Duration) -> Vec<String> {
        let end = now.get() + wait;
        let frames = now.get().as_millis() / STEPPED_FRAME.as_millis() + 1;
        let frame = STEPPED_FRAME * frames as u32;
        if self.frames.borrow().is_open() && frame <= end {
            now.set(frame);
            vec!["tick".into()]
        } else {
            now.set(end);
            vec![]
        }
    }

    /// Prints a scene in the terminal at the cursor. Returns `true` if the
    /// scene went out, `false` otherwise. With `-d none` nothing goes out. A
    /// backend that `-d` names prints to stdout whatever it is, and otherwise
    /// the scene goes out only if stdout is a terminal that shows images. The
    /// page always draws it, as an svg.
    pub fn print_scene(&self, scene: &Scene) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self
            .printer()
            .is_some_and(|printer| printer.borrow_mut().print(scene).is_ok());
        #[cfg(target_arch = "wasm32")]
        {
            target::draw_svg(crate::scene::to_svg(scene));
            true
        }
    }

    /// Returns `true` if [`Host::print_scene`] has a terminal to print to,
    /// `false` otherwise. A failed check asks it before it prints the label
    /// of an image. The page always draws it.
    pub fn prints_images(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.printer().is_some();
        #[cfg(target_arch = "wasm32")]
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn printer(&self) -> Option<&RefCell<Printer>> {
        self.printer
            .get_or_init(|| target::new_printer(self.options).map(RefCell::new))
            .as_ref()
    }
}

fn player_event(player: u32, event: InputEvent) -> Option<Vec<String>> {
    match event {
        InputEvent::Key(key) => {
            let mut event = key_event(key);
            event.insert(1, player.to_string());
            Some(event)
        }
        InputEvent::Pad(PadEvent::Down(button)) => pad_event("paddown", player, button),
        InputEvent::Pad(PadEvent::Up(button)) => pad_event("padup", player, button),
        InputEvent::Pad(PadEvent::Connected | PadEvent::Disconnected)
        | InputEvent::Mouse(_)
        | InputEvent::Resize { .. } => None,
    }
}

fn pad_event(kind: &str, player: u32, button: PadButton) -> Option<Vec<String>> {
    let input = match button {
        PadButton::DpadUp => "Up",
        PadButton::DpadDown => "Down",
        PadButton::DpadLeft => "Left",
        PadButton::DpadRight => "Right",
        PadButton::A => "ActionA",
        PadButton::B => "ActionB",
        PadButton::X
        | PadButton::Y
        | PadButton::LeftShoulder
        | PadButton::RightShoulder
        | PadButton::Select
        | PadButton::Start => return None,
    };
    Some(vec![kind.into(), player.to_string(), input.into()])
}

/// The kind first, then the name of the key, then one name per modifier that
/// is on.
fn key_event(key: KeyEvent) -> Vec<String> {
    let kind = match key.kind {
        KeyKind::Press => "keypress",
        KeyKind::Down => "keydown",
        KeyKind::Up => "keyup",
    };
    let mut event = vec![kind.to_string(), key.key];
    let modifiers = key.modifiers;
    for (on, name) in [
        (modifiers.alt, "alt"),
        (modifiers.ctrl, "ctrl"),
        (modifiers.shift, "shift"),
        (modifiers.meta, "meta"),
    ] {
        if on {
            event.push(name.into());
        }
    }
    event
}

/// `system.unix_time_ms` gives milliseconds since the Unix epoch.
pub fn unix_time_ms() -> u64 {
    use std::time::SystemTime;
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use sinteract::event::{InputEvent, KeyEvent, KeyKind, Modifiers, PadButton, PadEvent};

    use super::player_event;

    #[test]
    fn a_key_event_carries_its_player_and_modifiers() {
        let event = player_event(
            3,
            InputEvent::Key(KeyEvent {
                kind: KeyKind::Down,
                key: "a".into(),
                modifiers: Modifiers {
                    ctrl: true,
                    shift: true,
                    ..Modifiers::default()
                },
            }),
        );
        assert_eq!(
            event,
            Some(vec![
                "keydown".into(),
                "3".into(),
                "a".into(),
                "ctrl".into(),
                "shift".into(),
            ])
        );
    }

    #[test]
    fn the_teaching_pad_keeps_only_its_six_inputs() {
        assert_eq!(
            player_event(2, InputEvent::Pad(PadEvent::Down(PadButton::DpadUp))),
            Some(vec!["paddown".into(), "2".into(), "Up".into()])
        );
        assert_eq!(
            player_event(2, InputEvent::Pad(PadEvent::Up(PadButton::B))),
            Some(vec!["padup".into(), "2".into(), "ActionB".into()])
        );
        assert_eq!(
            player_event(2, InputEvent::Pad(PadEvent::Down(PadButton::Start))),
            None
        );
    }
}
