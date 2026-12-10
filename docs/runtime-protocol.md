# The Sarcade ↔ runtime protocol

This contract connects the Sarcade server to the sgleam runtime (and to
spython). The message format comes from the `sinteract` crate, module
`wire`, and the schema in `sinteract/schema/*.capnp` is the source of truth.
The room rules live in `sinteract::server::ServerCore`. This document says
how the server uses the two.

The server does not need to know Cap'n Proto. It depends only on
`sinteract`, without the screen features, and calls `ServerCore` for each
thing that happens. `ServerCore` does no I/O and has no clock. Tokio takes
care of the I/O and the timer.

```toml
sinteract = { git = "...", default-features = false }
```

## The three sides

- The **engine** is the game process (`sgleam server jogo.gleam`). It runs
  the program, reads the session on fd 3 and writes the frames on fd 4. On
  its side, `sinteract` offers `Session`, which turns the bytes of fd 3
  into game events and writes the frames with their images.
- The **view** is the browser. It draws the frames and sends the input over
  the WebSocket.
- The **server** is Sarcade. It owns the session, runs the lobby, tells the
  engine who plays and forwards the input of each view with the player
  number.

Each side writes its own root message of the `protocol.capnp` schema:

| who writes   | root            | magic  | arms                                            |
|--------------|-----------------|--------|-------------------------------------------------|
| engine       | `EngineMessage` | `SIE1` | `hello`, `asset`, `frame`, `tickTaken`          |
| server       | `ServerMessage` | `SIS1` | `start`, `event`, `tick`, `lost`                |
| view         | `ViewMessage`   | —      | only the `event` field                          |

`EngineMessage` also has the `forget` arm, which only the server writes,
for the view. The view only talks over the WebSocket, so it has no magic.

No message ends the session. The end of the stream ends it, the end of a
pipe or the close of a WebSocket, which also covers a side that drops.

## Process and life cycle

Each match has one engine process. The server creates two pipes and hands
them to the engine as fd 3 and fd 4, with `SINTERACT_SESSION=1` in the
environment. The engine reads the server messages (`SIS1`) on fd 3 and
writes its own (`SIE1`) on fd 4. The numbers are fixed, because the Deno
permissions already name `/dev/fd/3` and `/dev/fd/4`. The `command-fds`
crate puts the pipes in place. The `Command` holds the engine ends, so the
server drops it right after the `spawn`. Otherwise, the server holds the
write end of fd 4 and never sees its end.

`stdin`, `stdout` and `stderr` stay free for the program. A `print` from
the student does not go through the session pipes and does not break the
match. The server can keep `stdout` and `stderr` as a log.

The engine has no clock. Each step of the game starts with a blocking read
of fd 3, and without a `tick` the game waits.

The room goes through five phases:

1. It waits for the engine `hello`, the first message on fd 4, which says
   how many players the game accepts. A first message that is not a
   `hello` ends the room (`EngineError::NoHello`).
2. With the `hello`, it waits for the start. The lobby belongs to the
   server, and `ServerCore::players()` gives the range of players it
   accepts.
3. The `start` begins the game with the players from the lobby. The
   players stay the same until the end.
4. The server `close` stops writing to fd 3. The server closes fd 3, and
   its end tells the engine to finish. The engine can still send the last
   frames.
5. The room is over (`is_over`) when fd 4 reaches its end, or breaks with
   an invalid header or with the end in the middle of a message.

The engine can also exit on its own, and the end of fd 4 ends the room the
same way. When the room is over, each view gets the last frame and then
`Gone`, and the server closes the WebSocket. The server waits a little and
kills the process if it does not exit. After a broken stream, the engine
can stay alive and blocked on a write, so the server closes fd 3 or kills
the process.

## Framing

On the pipes, each message has an 8-byte header in front of the Cap'n
Proto payload:

```text
+-----------------+------------------+----------------+
| magic: 4 bytes  | size: u32 LE     | payload        |
| SIE1 or SIS1    | multiple of 8    | size bytes     |
+-----------------+------------------+----------------+
```

The size limit is 64 MiB and is checked before the allocation.
`ServerCore` does the framing of both pipes. It writes the fd 3 headers and
splits the fd 4 messages, so the server passes the bytes as they arrived,
in chunks of any size.

On the WebSocket there is no header. Each binary WebSocket message is a
whole payload, and the version goes in the subprotocol, `sinteract.v1`. The
engine payload goes to the browser as it arrived, and the view payload goes
to `ServerCore` as it arrived.

`player` is the player number in the match, starting at 1, its position in
the members of the `start`. It goes in the first field of the payload of
the messages that are about a player:

- the server `event` carries the player;
- the engine `frame` carries the player who receives it, or 0 for all.

The view does not say who it is, because the server knows from the
connection.

## `ServerCore`

```rust
use sinteract::server::{Conn, EngineError, Next, ServerCore};

let mut core = ServerCore::new();
let errors: Vec<EngineError> = core.from_engine(&bytes); // bytes from fd 4
core.players();                           // the hello range, for the lobby
core.start(&nicknames)?;                  // the end of the lobby
let conn: Conn = core.connect(player)?;   // a view with the player token
core.from_view(conn, &payload)?;          // a WebSocket message
core.tick();                              // from the timer
core.take_engine_output(&mut buf);        // bytes for fd 3, or false
match core.next_for(conn) {               // what to send to the view
    Next::Send(payload) => { /* one binary message */ }
    Next::Idle => { /* wait */ }
    Next::Gone => { /* close the WebSocket */ }
}
core.leave(conn);                         // the connection dropped
core.close();                             // the server shuts down
core.engine_ended();                      // fd 4 ended
core.is_over();                           // the engine is over
```

The core writes the messages for the engine into a buffer, in the order of
the calls. `take_engine_output(&mut buf)` moves everything to the end of
`buf`, and the server writes `buf` to fd 3. If a single task takes the
output, the order on fd 3 is the order of the lock. After `close`, or at
the end of the room, it returns `false`, and the task closes fd 3.

### The lobby and the players

- The core has no lobby. After the `hello`, `players()` returns the range
  of players of the game, from 1 to 1024, and the server lobby gathers the
  nicknames.
- `start(&nicknames)` numbers the players from 1, in the order of the
  list, and sends the `start` to the engine. It refuses a number of players
  outside the range, a `start` before the `hello` and a second `start`
  (`StartError`).
- `start` strips the control characters from the nickname and cuts it at
  64 bytes. The nickname comes from the login or from the lobby, never from
  the engine.
- After the `start`, the server gives each player a token, as 16 random
  bytes in the player link, and the page keeps the token in
  `sessionStorage`. The server checks the token and calls
  `connect(player)`, the first time and after a drop.
- `connect` returns a new `Conn`. The previous connection for the same seat
  gets `Gone` and changes nothing else, even if it still looks alive to the
  server. `connect` returns `None` before the `start`, for a player that
  does not exist and at the end of the room.
- `leave(conn)` says that the WebSocket closed. The seat stays, and the
  engine keeps seeing the player. A second `leave`, or the `leave` of an
  old connection, does nothing.

### The pace and the end

- `tick` tells the engine it is time to draw the next frames, only during
  the game. A server timer calls `tick`, and the pace does not suffer from
  the WebSocket delay of any player.
- The engine answers each `tick` with a `tickTaken`, and the core only
  sends the next `tick` after it. An engine slower than the timer does not
  pile up `tick`s. `Session` writes the `tickTaken` on its own.
- `close` stops writing to fd 3 and drops what the server has not taken
  yet. The core keeps reading fd 4, and the last frames still reach the
  views.
- `is_over` says that the engine is over. The timer and the fd 4 task stop
  there.

### The view

- `from_view` refuses a payload above 64 KiB (`MAX_VIEW_BYTES`), and
  returns a `ViewError` for a payload that does not decode. An arm from a
  newer schema is dropped.
- An `event` goes to the engine with the player number of the connection,
  and the view never chooses on whose behalf it plays. Before the `start`
  and after the `close`, the input is dropped, as is the input of an old
  connection.
- The core keeps track of the keys and buttons the view holds down. When
  the view leaves, or when another connection takes the seat, the engine
  gets an `Up` for each one, and no key stays stuck. A `Down` of a new key
  while 32 keys are held is dropped.

The `ViewMessage` and `ServerMessage` roots are different, so the core
decodes and encodes again each input. This costs little, and it is the
point where the player number goes in. An event of an arm that the server's
`sinteract` does not know only goes through after the server updates
`sinteract`.

### The engine

The core looks at the arm of each fd 4 message, the player of a frame and
the ids of its images, without decoding the rest of the scene:

- The **`hello`** comes first and once. A second `hello` is dropped
  (`EngineError::SecondHello`).
- An **`asset`** is an image, PNG, JPEG, GIF or WebP, that the following
  frames draw by `id`. An image in another format or above 2048×2048
  pixels is refused (`EngineError::Asset`), as is an `id` that already
  names a live asset (`EngineError::LiveId`).
- A **`frame`** is a whole scene, for one player or for all. Only the
  newest one counts. While the WebSocket of a player is busy, a new frame
  replaces the one that was waiting, and a slow connection skips frames
  without delaying the others. The core keeps the last frame of each
  player, and a view that connects starts with it.
- A frame for all before the `start` reaches no screen and is dropped. A
  frame for a player that does not exist is an error
  (`EngineError::NoSeat`).
- A **`tickTaken`** releases the next `tick`.
- A `forget` from the engine is an error (`EngineError::Forget`).
- A payload that does not decode comes back as `EngineError::Payload`, and
  the stream goes on. A broken stream comes back as `EngineError::Broken`,
  and the room is over.

### The image limits

Each view decodes an asset at 4 bytes per pixel, and the server keeps the
bytes of each asset and sends them to each view. The live assets of a room
stay below two limits, 8 images of 2048×2048 pixels (`MAX_LIVE_PIXELS`)
and 48 MiB (`MAX_LIVE_BYTES`).

On each frame, the core marks the assets that the frame draws and, if the
room goes over the limits, drops the ones the frames used longest ago, and
the ones of the current frame last. An engine that fits in the limits on
every frame never loses an image it draws. The core does not separate the
players, because the views of a room almost always draw the same images.
The engine gets a `lost` for each dropped asset. An asset that does not fit next to the ones that arrived after the last
frame is lost right away. Before the `start`, the `lost`s wait for the `start`.

The engine does not deal with this. `Session::write_frame` sends each image
once, before the first frame that draws it, and sends again, with another
`id`, an image that the server lost. A frame whose images together go over
the limits does not go out (`FrameError::Full`), because the server would
lose one of them on every frame. The front end calls `asset::fit_image`
when it loads an image, and an image above 2048×2048 pixels is scaled down.

### What goes to each view

`next_for(conn)` returns, in order:

1. a `forget` for each asset that the view has and that neither the frame
   on its screen nor the next frame draws;
2. the assets of the next frame that the view does not have yet;
3. the newest frame that the view has not received yet;
4. at the end of the room, after the last frame, and for an old
   connection, `Gone`, and `Idle` in the other cases.

The assets come before the frame, so an asset arrives before the frame
that uses it. The frame keeps the assets it draws as they were on arrival,
so a late view gets the assets even after the core dropped them. `forget`
keeps the memory of the view within the limit, as `lost` does for the
engine. `Next::Send` carries an `Arc<[u8]>`, and the frame for all is a
single `Arc`. `Bytes::from_owner` puts it in an axum message without a
copy.

### How to wake the tasks

The core sits behind a `std::sync::Mutex`, and no call waits.

- The fd 3 task wakes up with a `Notify::notify_one` after every call that
  leaves output. `notify_waiters` loses the signal when the task is not
  waiting yet.
- The view tasks wake up with a `watch` for the whole room, after
  `from_engine`, `engine_ended`, `leave` and `connect`. Each task
  subscribes to the `watch` before the first `next_for`.

The sketch below wakes both after every call, which is simple and correct.

## Connection and drop

- The view sends a `resize` as the first event of each connection, so that
  the engine knows its size.
- The server uses the WebSocket ping and pong. The browser answers the
  ping on its own, even in a background tab, so there is no keep-alive
  message.
- When the connection drops, the server calls `leave`. The player stays in
  the match, and the engine gets the `Up` of the keys the player was
  holding. A player who comes back brings the same token, the server calls
  `connect`, and the view gets the assets and the newest frame of the
  player again. The view also sends the `up` of the pressed keys when it
  loses focus.
- What the server tells the view outside the game, such as the reason for
  the end, goes in the code and the reason of the WebSocket close, or in
  text messages. The binary messages belong only to the engine.

## A complete server example

An axum sketch that compiles with `sinteract` without features, `tokio`,
`axum` (feature `ws`), `bytes`, `futures`, `rand` and `command-fds`
(feature `tokio`). It has one task on fd 3, one on fd 4, one on the `tick`
timer and one per WebSocket. `POST /join?nick=` puts a nickname in the
lobby, `POST /start` starts the match and returns the link of each player,
and `GET /play?token=` opens the WebSocket.

```rust
use std::collections::HashMap;
use std::io;
use std::num::NonZeroU32;
use std::os::fd::OwnedFd;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::ws::{Message as Ws, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use bytes::Bytes;
use command_fds::{CommandFdExt, FdMapping};
use futures::{SinkExt, StreamExt};
use sinteract::server::{MAX_VIEW_BYTES, Next, ServerCore};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::unix::pipe;
use tokio::process::{Child, Command};
use tokio::sync::{Notify, watch};
use tokio::time::MissedTickBehavior;

/// The room: the core behind a Mutex, the two ways to wake the tasks, the
/// lobby and the token of each player.
struct Room {
    core: Mutex<ServerCore>,
    /// Wakes the task that writes to fd 3.
    to_engine: Notify,
    /// Wakes the view tasks.
    views: watch::Sender<()>,
    /// The nicknames of those waiting for the start, in order of arrival.
    lobby: Mutex<Vec<String>>,
    /// The player of each token, after the start.
    tokens: Mutex<HashMap<String, NonZeroU32>>,
}

impl Room {
    /// Calls the core and wakes whoever may have something new.
    fn with<T>(&self, f: impl FnOnce(&mut ServerCore) -> T) -> T {
        let out = f(&mut self.core.lock().unwrap());
        self.to_engine.notify_one();
        self.views.send_replace(());
        out
    }
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let (engine_reads, fd3) = io::pipe()?;
    let (fd4, engine_writes) = io::pipe()?;
    let child = {
        // The Command holds the engine ends. It goes out of scope here,
        // otherwise the server would never see the end of fd 4.
        let mut command = Command::new("sgleam");
        command
            .args(["server", "jogo.gleam"])
            .env("SINTERACT_SESSION", "1")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .fd_mappings(vec![
                FdMapping { parent_fd: OwnedFd::from(engine_reads), child_fd: 3 },
                FdMapping { parent_fd: OwnedFd::from(engine_writes), child_fd: 4 },
            ])
            .map_err(io::Error::other)?;
        command.spawn()?
    };
    let fd3 = pipe::Sender::from_owned_fd(OwnedFd::from(fd3))?;
    let fd4 = pipe::Receiver::from_owned_fd(OwnedFd::from(fd4))?;
    let room = Arc::new(Room {
        core: Mutex::default(),
        to_engine: Notify::new(),
        views: watch::channel(()).0,
        lobby: Mutex::default(),
        tokens: Mutex::default(),
    });
    tokio::spawn(write_engine(room.clone(), fd3));
    let reader = tokio::spawn(read_engine(room.clone(), fd4, child));
    tokio::spawn(tick(room.clone()));
    let app = Router::new()
        .route("/join", post(join))
        .route("/start", post(start))
        .route("/play", get(upgrade))
        .with_state(room.clone());
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await?;
    tokio::select! {
        r = axum::serve(listener, app) => r?,
        _ = tokio::signal::ctrl_c() => {
            room.with(ServerCore::close);
            let _ = reader.await; // the engine still sends the final screen
        }
    }
    Ok(())
}

/// Takes to fd 3 what the core wrote for the engine, in the order of the lock.
async fn write_engine(room: Arc<Room>, mut fd3: pipe::Sender) {
    let mut buf = Vec::new();
    loop {
        if !room.core.lock().unwrap().take_engine_output(&mut buf) {
            return; // closes fd 3, and the engine reads the end of the session
        }
        if buf.is_empty() {
            room.to_engine.notified().await;
        } else if fd3.write_all(&buf).await.is_err() {
            return;
        } else {
            buf.clear();
        }
    }
}

/// Passes the bytes of fd 4 to the core until the room is over, and waits for the engine to exit.
async fn read_engine(room: Arc<Room>, mut fd4: pipe::Receiver, mut child: Child) {
    let mut buf = vec![0; 64 * 1024];
    while !room.with(|core| core.is_over()) {
        let errors = match fd4.read(&mut buf).await {
            Ok(0) | Err(_) => room.with(|core| core.engine_ended()).into_iter().collect(),
            Ok(n) => room.with(|core| core.from_engine(&buf[..n])),
        };
        for e in errors {
            eprintln!("engine: {e}");
        }
    }
    if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
}

/// The tick at 30 Hz. A late tick does not turn into a burst.
async fn tick(room: Arc<Room>) {
    let mut every = tokio::time::interval(Duration::from_millis(33));
    every.set_missed_tick_behavior(MissedTickBehavior::Skip);
    while !room.with(|core| core.is_over()) {
        every.tick().await;
        room.with(ServerCore::tick);
    }
}

/// Puts a nickname in the lobby.
async fn join(Query(q): Query<HashMap<String, String>>, State(room): State<Arc<Room>>) {
    let nickname = q.get("nick").cloned().unwrap_or_default();
    room.lobby.lock().unwrap().push(nickname);
}

/// Starts the match with those in the lobby, and returns the link of each one.
async fn start(State(room): State<Arc<Room>>) -> Response {
    let lobby = std::mem::take(&mut *room.lobby.lock().unwrap());
    if let Err(e) = room.with(|core| core.start(&lobby)) {
        *room.lobby.lock().unwrap() = lobby;
        return (StatusCode::CONFLICT, e.to_string()).into_response();
    }
    let mut tokens = room.tokens.lock().unwrap();
    let mut links = String::new();
    for (player, nickname) in (1..).map_while(NonZeroU32::new).zip(&lobby) {
        let token = format!("{:032x}", rand::random::<u128>());
        links += &format!("{nickname}: /play?token={token}\n");
        tokens.insert(token, player);
    }
    links.into_response()
}

async fn upgrade(
    ws: WebSocketUpgrade,
    Query(q): Query<HashMap<String, String>>,
    State(room): State<Arc<Room>>,
) -> Response {
    let player = q.get("token").and_then(|t| room.tokens.lock().unwrap().get(t).copied());
    let Some(player) = player else {
        return StatusCode::FORBIDDEN.into_response();
    };
    ws.protocols(["sinteract.v1"])
        .max_message_size(MAX_VIEW_BYTES)
        .on_upgrade(move |socket| play(socket, room, player))
}

/// A view: sends what the core has for it and passes the input to the core.
async fn play(socket: WebSocket, room: Arc<Room>, player: NonZeroU32) {
    let mut wake = room.views.subscribe(); // before the first next_for
    let Some(conn) = room.with(|core| core.connect(player)) else {
        return; // the room is over
    };
    let (mut sink, mut stream) = socket.split();
    let outgoing = async {
        loop {
            let next = room.core.lock().unwrap().next_for(conn);
            match next {
                Next::Send(payload) => {
                    if sink.send(Ws::Binary(Bytes::from_owner(payload))).await.is_err() {
                        return;
                    }
                }
                Next::Idle => {
                    if wake.changed().await.is_err() {
                        return;
                    }
                }
                Next::Gone => {
                    let _ = sink.close().await;
                    return;
                }
            }
        }
    };
    let incoming = async {
        while let Some(Ok(message)) = stream.next().await {
            let Ws::Binary(payload) = message else { continue };
            if let Err(e) = room.with(|core| core.from_view(conn, &payload)) {
                eprintln!("jogador {player}: {e}");
            }
        }
    };
    tokio::select! {
        _ = outgoing => {}
        _ = incoming => {}
    }
    room.with(|core| core.leave(conn));
}
```

The sketch leaves out:
- the WebSocket ping;
- the engine `stdout` and `stderr` as a log;
- who may call `start`, and the `players()` range in the lobby.

## The engine side

The engine sends the `hello`, reads fd 3 with `Session` and writes to fd 4
with `Session::write_frame`:

```rust
use sinteract::session::{Session, SessionEvent};
use sinteract::wire::to_view::{self, PlayerRange};

// SAFETY: SINTERACT_SESSION says that the parent opened fd 3 and fd 4.
let (mut from_server, to_view) = unsafe { (File::from_raw_fd(3), File::from_raw_fd(4)) };
let mut to_view = BufWriter::new(to_view);
to_view::write_hello(&mut to_view, PlayerRange::new(1, 4).unwrap())?;
let mut session = Session::new();
loop {
    match session.wait(&mut from_server, &mut to_view)? {
        SessionEvent::Start(nicknames) => mundo.start(nicknames), // player 1 is the first
        SessionEvent::Tick => {
            for p in mundo.jogadores() {
                session.write_frame(&mut to_view, Some(p), &mundo.cena_de(p))?;
            }
        }
        SessionEvent::Input { player, event } => mundo.on_input(player, event),
        SessionEvent::Error(e) => eprintln!("{e}"), // broken message, the session goes on
        SessionEvent::End(_) => break,              // fd 3 ended
    }
}
```

`Start` comes before any other event, and once. `Tick` comes only from the
server `tick`, and `Session::wait` writes the `tickTaken` to fd 4 before
it delivers the `Tick`. A mouse move or a `resize` that has not been read
yet is replaced by the newest one from the same player, without jumping
over the input of another player. `Session` keeps the server `lost`s and
sends the lost image again in the next `write_frame` that draws it. The
`examples/engine.rs` of `sinteract` is a complete engine.

## What the browser shows

The frames are `sinteract` scenes, not SVG. There are two paths:

- the server converts the scene to SVG with the `svg` renderer of
  `sinteract` and sends the SVG to the browser, which is what Sarcade
  already shows today;
- the browser decodes the scene and draws it on a canvas, with a JS
  decoder or with `sinteract` in wasm, whose `to_view::Reader` keeps the
  asset images and returns each frame as a `Scene` with the images.

This decision is still open.
