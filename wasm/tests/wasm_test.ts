import { assertEquals, assertMatch } from "jsr:@std/assert";
import { FakeRoom, type Step } from "./room.ts";
import { encodeString, takeCstr, type WasmExports, withSource } from "./abi.ts";
import { instantiate } from "./engine.ts";

const decoder = new TextDecoder();

// --- WASM loader ---

interface WasmContext {
  exports: WasmExports;
  stdout: string[];
  stderr: string[];
  svgs: string[];
  // The frames of the worlds, which go to the room of a session.
  room: FakeRoom;
}

// What runs the code of the user.
type Target = "javascript" | "webassembly";

interface LoadOptions {
  // JavaScript without it, as in the page.
  target?: Target;
  bigint?: boolean;
  interruptAfter?: number;
  // What the player does in a world.
  steps?: Step[];
  nickname?: string;
  // A Stop that comes before the first frame, so the write that opens the
  // session fails.
  stopAtOpen?: boolean;
}

async function loadWasm(options: LoadOptions = {}): Promise<WasmContext> {
  const stdout: string[] = [];
  const stderr: string[] = [];
  const svgs: string[] = [];

  const wasmPath = new URL(
    "../../target/wasm32-wasip1/release-small/sgleam.wasm",
    import.meta.url,
  ).pathname;
  const wasmBytes = await Deno.readFile(wasmPath);
  const module = await WebAssembly.compile(wasmBytes);

  // The engine reads the time through WASI, and a wait moves it on, so a
  // world runs its ticks without burning wall-clock time.
  const room = new FakeRoom(options.steps, options.nickname);
  let stopped = false;
  const session = options.stopAtOpen
    ? {
      ...room.pipe,
      write: () => {
        stopped = true;
        throw new Error("the page stopped the session");
      },
    }
    : room.pipe;

  let asked = 0;
  const { interruptAfter = Infinity } = options;
  const exports = await instantiate(module, {
    write: (fd, text) => {
      if (fd === 2) stderr.push(text);
      else stdout.push(text);
    },
    env: ["RUST_BACKTRACE=1"],
    now: () => room.ms,
    advance: (until) => room.advance(until),
    session,
  }, {
    checkInterrupt: () => {
      asked++;
      return stopped || asked >= interruptAfter;
    },
    drawSvg: (svg) => svgs.push(svg),
  });

  return { exports, stdout, stderr, svgs, room };
}

// --- Helper ---

interface ReplContext extends WasmContext {
  repl: number;
}

async function newRepl(
  source = "",
  options: LoadOptions = {},
): Promise<ReplContext> {
  const ctx = await loadWasm(options);
  const config = [
    ...(options.bigint !== false ? ["bigint=true"] : []),
    ...(options.target ? [`target=${options.target}`] : []),
  ].join("\n");
  const repl = withSource(ctx.exports, source, config, ctx.exports.repl_new);
  return { ...ctx, repl };
}

function run(
  ctx: ReplContext,
  input: string,
): {
  result: number;
  stdout: string;
  stderr: string;
  svgs: string[];
  frames: Uint8Array[];
} {
  ctx.stdout.length = 0;
  ctx.stderr.length = 0;
  ctx.svgs.length = 0;
  ctx.room.frames.length = 0;
  const [ptr, len] = encodeString(ctx.exports, input);
  const result = ctx.exports.repl_run(ctx.repl, ptr, len);
  ctx.exports.string_deallocate(ptr, len);
  return {
    result,
    stdout: ctx.stdout.join(""),
    stderr: ctx.stderr.join(""),
    svgs: [...ctx.svgs],
    frames: [...ctx.room.frames],
  };
}

function destroy(ctx: ReplContext): void {
  ctx.exports.repl_destroy(ctx.repl);
}

// A test of a session, on each target.
function testTargets(
  name: string,
  test: (target: Target) => Promise<void>,
): void {
  for (const target of ["javascript", "webassembly"] as const) {
    Deno.test(`${name} (${target})`, () => test(target));
  }
}

// --- Constants ---

const REPL_OK = 0;
const REPL_ERROR = 1;
const REPL_QUIT = 2;

// --- World program used in multiple tests ---

const MOVE_SQUARE = `import gleam/int
import sgleam/fill
import sgleam/image
import sgleam/key
import sgleam/stroke
import sgleam/style
import sgleam/world
import sgleam/xplace
import sgleam/yplace

pub fn main() {
  world.create(Pos(lines / 2, columns / 2), draw)
  |> world.on_key_down(move)
  |> world.stop_when(fn(p) { p.line == 0 && p.column == 0 })
}

const lines = 9
const columns = 11
const size = 30

pub type Pos {
  Pos(line: Int, column: Int)
}

pub fn draw(p: Pos) -> image.Image {
  image.empty_scene(size * columns, size * lines)
  |> image.place_image_align(
    size * p.column,
    size * p.line,
    xplace.Left,
    yplace.Top,
    image.square(size, [fill.red, stroke.black] |> style.join),
  )
}

pub fn move(p: Pos, event: key.Event) -> Pos {
  let p = case event {
    key.ArrowLeft -> Pos(..p, column: p.column - 1)
    key.ArrowRight -> Pos(..p, column: p.column + 1)
    key.ArrowDown -> Pos(..p, line: p.line + 1)
    key.ArrowUp -> Pos(..p, line: p.line - 1)
    _ -> p
  }
  Pos(int.clamp(p.line, 0, lines - 1), int.clamp(p.column, 0, columns - 1))
}
`;

// A world with a handler for every kind of key event but keydown. What it
// prints says which handler ran, and for which key.
const KEY_HANDLERS = `import sgleam/image
import sgleam/key
import sgleam/stroke
import sgleam/world

pub fn main() {
  world.create(0, draw)
  |> world.on_key_press(handler("press"))
  |> world.on_key_up(handler("up"))
  |> world.stop_when(fn(handled) { handled == 2 })
}

pub fn draw(_handled: Int) -> image.Image {
  image.circle(20, stroke.red)
}

fn handler(name: String) -> fn(Int, key.Event) -> Int {
  fn(handled, key) {
    echo key as name
    handled + 1
  }
}
`;

// Every name `world` knows, in the order it lists them.
const KEY_NAMES = [
  "ArrowLeft",
  "ArrowRight",
  "ArrowUp",
  "ArrowDown",
  "PageUp",
  "PageDown",
  "Home",
  "End",
  "Backspace",
  "Tab",
  "Enter",
  "Escape",
  "Delete",
  "Insert",
  "F1",
  "F2",
  "F3",
  "F4",
  "F5",
  "F6",
  "F7",
  "F8",
  "F9",
  "F10",
  "F11",
  "F12",
  "CapsLock",
  "NumLock",
  "ScrollLock",
  "PrintScreen",
  "Pause",
  "Shift",
  "Control",
  "Alt",
  "Meta",
];

// A world that prints the key of every keydown it is given, and stops once it
// has seen `count` of them.
function keyNamesProgram(count: number): string {
  return `import sgleam/image
import sgleam/stroke
import sgleam/world

pub fn main() {
  world.create(0, draw)
  |> world.on_key_down(fn(seen, key) {
    echo key
    seen + 1
  })
  |> world.stop_when(fn(seen) { seen == ${count} })
}

pub fn draw(_seen: Int) -> image.Image {
  image.circle(20, stroke.red)
}
`;
}

// A world that prints every keydown, keypress and paddown it is given, and
// stops after three of them.
function padKeysProgram(keysAsPad: boolean): string {
  return `import sgleam/image
import sgleam/key
import sgleam/pad
import sgleam/stroke
import sgleam/world

pub fn main() {
  world.create(0, draw)
  ${keysAsPad ? "|> world.keys_as_pad(pad.from_key)" : "// no keys_as_pad"}
  |> world.on_pad_down(on_pad)
  |> world.on_key_down(on_key("down"))
  |> world.on_key_press(on_key("press"))
  |> world.stop_when(fn(handled) { handled == 3 })
}

pub fn draw(_handled: Int) -> image.Image {
  image.circle(20, stroke.red)
}

fn on_pad(handled: Int, button: pad.Event) -> Int {
  echo button as "pad"
  handled + 1
}

fn on_key(name: String) -> fn(Int, key.Event) -> Int {
  fn(handled, key) {
    echo key as name
    handled + 1
  }
}
`;
}

const ANIMATE = `import sgleam/image
import sgleam/stroke
import sgleam/world

pub fn main() {
  world.animation(fn(frame) {
    echo frame as "frame"
    image.circle(10 + frame, stroke.red)
  })
}
`;

const MULTIPLAYER_COUNTER = `import sgleam/fill
import sgleam/image
import sgleam/mworld
import sgleam/pad

pub fn main() {
  mworld.create(0, min: 1, max: 1, to_image: draw)
  |> mworld.keys_as_pad(pad.from_key)
  |> mworld.on_pad_down(count_input)
  |> mworld.stop_when(fn(count) { count == 1 })
}

fn count_input(count: Int, player: mworld.Player, event: pad.Event) -> Int {
  echo #(mworld.player_index(player), mworld.player_nickname(player), event)
  count + 1
}

fn draw(count: Int, player: mworld.Player) -> image.Image {
  echo #(mworld.player_index(player), mworld.player_nickname(player), count)
  image.square(20 + count, fill.red)
}
`;

const MULTIPLAYER_TICKS = `import sgleam/fill
import sgleam/image
import sgleam/mworld

pub fn main() {
  mworld.create(0, min: 1, max: 1, to_image: draw)
  |> mworld.tick_rate(60)
  |> mworld.on_tick(fn(ticks) { ticks + 1 })
  |> mworld.stop_when(fn(ticks) { ticks == 60 })
}

fn draw(ticks: Int, _player: mworld.Player) -> image.Image {
  image.square(20 + ticks, fill.red)
}
`;

// --- Tests ---

Deno.test("version returns non-empty string", async () => {
  const ctx = await loadWasm();
  const ptr = ctx.exports.version();
  const ver = takeCstr(ctx.exports, ptr);
  assertEquals(ver.length > 0, true, "version should be non-empty");
});

Deno.test("font_face gives the faces of the frames", async () => {
  const { exports } = await loadWasm();
  const families = new Set<string>();
  let i = 0;
  for (let ptr; (ptr = exports.font_face(i)) !== 0; i++) {
    const [bytes, bytesLen, family, familyLen, weight] = new Uint32Array(
      exports.memory.buffer,
      ptr,
      6,
    );
    // A TrueType file starts with version 1.0.
    assertEquals(
      [...new Uint8Array(exports.memory.buffer, bytes, 4)],
      [0, 1, 0, 0],
    );
    assertEquals(bytesLen > 0, true);
    assertEquals(weight === 400 || weight === 700, true);
    families.add(
      decoder.decode(new Uint8Array(exports.memory.buffer, family, familyLen)),
    );
  }
  // Four faces a family.
  assertEquals(i, families.size * 4);
  assertEquals(i > 0, true);
});

testTargets("repl smoke test", async (target) => {
  const ctx = await newRepl("", { target });
  const r = run(ctx, "1 + 2");
  assertEquals(r.result, REPL_OK, `stderr:\n${r.stderr}\nstdout:\n${r.stdout}`);
  assertEquals(r.stdout, "3\n");
  destroy(ctx);
});

testTargets(
  "an import of a pasted input is in scope for its definitions",
  async (target) => {
    const ctx = await newRepl("", { target });
    const r = run(
      ctx,
      "import gleam/int\n\npub fn f(n) {\n  int.to_string(n)\n}\n\nf(5)\n",
    );
    assertEquals(
      r.result,
      REPL_OK,
      `stderr:\n${r.stderr}\nstdout:\n${r.stdout}`,
    );
    assertEquals(r.stdout, '"5"\n');
    destroy(ctx);
  },
);

testTargets(":quit returns quit status", async (target) => {
  const ctx = await newRepl("", { target });
  const r = run(ctx, ":quit");
  assertEquals(r.result, REPL_QUIT);
  destroy(ctx);
});

testTargets("multiple runs", async (target) => {
  const ctx = await newRepl("", { target });
  const r1 = run(ctx, "1 + 2");
  assertEquals(r1.stdout, "3\n");
  const r2 = run(ctx, "10 + 20");
  assertEquals(r2.stdout, "30\n");
  destroy(ctx);
});

testTargets("error output contains ansi codes", async (target) => {
  const ctx = await newRepl("", { target });
  const r = run(ctx, "unknown_variable");
  assertEquals(r.result, REPL_ERROR);
  assertMatch(r.stderr, /\x1b\[/, "expected ANSI codes in error output");
  destroy(ctx);
});

testTargets("load with errors returns null", async (target) => {
  const source = "pub fn f(x) { x + 1 }\npub fn g() { unknown }";
  const ctx = await newRepl(source, { target });
  assertEquals(ctx.repl, 0, "repl_new should return null for code with errors");
  const stderr = ctx.stderr.join("");
  assertEquals(stderr.split("Unknown variable").length, 2, stderr);
});

testTargets("load without errors", async (target) => {
  const ctx = await newRepl("pub fn f(x: Int) -> Int { x + 1 }", { target });
  assertEquals(ctx.repl !== 0, true, "repl_new should return non-null");
  const r = run(ctx, "f(10)");
  assertEquals(r.result, REPL_OK);
  assertEquals(r.stdout, "11\n");
  destroy(ctx);
});

Deno.test("load with examples", async () => {
  const source = `import sgleam/check

pub fn add(a: Int, b: Int) -> Int {
  a + b
}

pub fn add_examples() {
  check.eq(add(1, 2), 3)
  check.eq(add(0, 0), 0)
}
`;
  const ctx = await loadWasm();
  const repl = withSource(ctx.exports, source, "", ctx.exports.repl_new);
  assertEquals(repl !== 0, true);
  const stdout = ctx.stdout.join("");
  assertEquals(
    stdout.includes("2 tests"),
    true,
    `expected test output, got: ${stdout}`,
  );
  ctx.exports.repl_destroy(repl);
});

Deno.test("repl_new runs an internal example", async () => {
  const source = `import sgleam/check

@internal
pub fn a_examples() {
  check.eq(1 + 1, 2)
}
`;
  const ctx = await newRepl(source);
  const stdout = ctx.stdout.join("");
  assertEquals(stdout.includes("1 test, 1 success"), true, stdout);
  destroy(ctx);
});

Deno.test("repl_new refuses an example with arguments", async () => {
  const source = "pub fn a_examples(n: Int) { assert n == n }";
  for (const config of ["", "target=webassembly", ...COVERAGE]) {
    const { lines, stdout, ctx } = await coverage(source, config);
    const stderr = ctx.stderr.join("");
    assertEquals(stdout, "");
    assertEquals(stderr.split("takes arguments").length, 2, stderr);
    assertEquals(lines, null);
    // The repl still has the program.
    assertEquals(run(ctx, "1 + 1").result, REPL_OK);
    destroy(ctx);
  }
});

Deno.test("repl_new shows the interrupt that stops the examples", async () => {
  const source = `pub fn f() { f() }

pub fn f_examples() {
  f()
}
`;
  const cases: [string, number][] = [
    ["", 100],
    ["coverage=true", 100],
    ["target=webassembly", 100],
    ["coverage=true\ntarget=webassembly", 100],
    // The Stop comes while the page compiles the code.
    ["target=webassembly", 1],
  ];
  for (const [config, interruptAfter] of cases) {
    const ctx = await loadWasm({ interruptAfter });
    const repl = withSource(ctx.exports, source, config, ctx.exports.repl_new);
    const stderr = ctx.stderr.join("");
    assertEquals(stderr.includes("Interrupted"), true, `${config}: ${stderr}`);
    // A Stop also ends the code that JavaScript runs to open the session.
    const opens = config.includes("target=webassembly");
    assertEquals(repl !== 0, opens, config);
    ctx.exports.repl_destroy(repl);
  }
});

Deno.test("a failed check draws its images", async () => {
  const source = `import sgleam/check
import sgleam/fill
import sgleam/image

pub fn square_examples() {
  check.same(image.square(10, fill.red), image.square(10, fill.blue))
}
`;
  const ctx = await loadWasm();
  const repl = withSource(ctx.exports, source, "", ctx.exports.repl_new);
  const stdout = ctx.stdout.join("");
  assertEquals(ctx.svgs.length, 2, stdout);
  assertEquals(stdout.includes("Actual  :\n"), true, stdout);
  assertEquals(stdout.includes("Path("), false, stdout);
  ctx.exports.repl_destroy(repl);
});

testTargets("circle image produces SVG", async (target) => {
  const ctx = await newRepl("", { target });
  const r = run(
    ctx,
    "import sgleam/image\nimport sgleam/stroke\nimage.circle(30, stroke.red)",
  );
  assertEquals(r.result, REPL_OK);
  assertEquals(
    r.svgs.length > 0,
    true,
    `expected SVG, got none. stdout: ${r.stdout}`,
  );
  assertEquals(r.svgs[0].includes("<svg"), true, "expected SVG content");
  destroy(ctx);
});

testTargets(
  "repl draws an image with one more column and row",
  async (target) => {
    const ctx = await newRepl("", { target });
    const r = run(
      ctx,
      "import sgleam/image\nimport sgleam/stroke\nimage.rectangle(40, 20, stroke.black)",
    );
    assertEquals(r.result, REPL_OK);
    assertEquals(r.svgs[0].includes('width="41" height="21"'), true, r.svgs[0]);
    destroy(ctx);
  },
);

testTargets("wedge image produces SVG", async (target) => {
  const ctx = await newRepl("", { target });
  const r = run(
    ctx,
    "import sgleam/image\nimport sgleam/fill\nimage.wedge(40, 90, fill.red)",
  );
  assertEquals(r.result, REPL_OK);
  assertEquals(r.svgs.length > 0, true, "expected SVG output");
  destroy(ctx);
});

testTargets("add_curve renders", async (target) => {
  const ctx = await newRepl("", { target });
  const r = run(
    ctx,
    "import sgleam/image\nimport sgleam/stroke\nimage.add_curve(image.rectangle(100, 100, stroke.black), 20, 20, 0, 0.333, 80, 80, 0, 0.333, stroke.red)",
  );
  assertEquals(r.result, REPL_OK);
  assertEquals(r.stderr, "", `unexpected stderr: ${r.stderr}`);
  destroy(ctx);
});

Deno.test("format code", async () => {
  const ctx = await loadWasm();
  const input = "pub fn f( x : Int ) { x+1 }";
  const [ptr, len] = encodeString(ctx.exports, input);
  const resultPtr = ctx.exports.format(ptr, len);
  ctx.exports.string_deallocate(ptr, len);
  assertEquals(resultPtr !== 0, true, "format should return non-null");
  const formatted = takeCstr(ctx.exports, resultPtr);
  assertEquals(formatted, "pub fn f(x: Int) {\n  x + 1\n}\n");
});

Deno.test("format says why it gives null for a code with a NUL", async () => {
  const ctx = await loadWasm();
  const [ptr, len] = encodeString(ctx.exports, 'pub const a = "x\0"\n');
  const resultPtr = ctx.exports.format(ptr, len);
  ctx.exports.string_deallocate(ptr, len);
  assertEquals(resultPtr, 0);
  const stderr = ctx.stderr.join("");
  assertEquals(stderr.includes("NUL"), true, stderr);
});

testTargets("sleep works with BigInt", async (target) => {
  const ctx = await newRepl("", { target });
  const r = run(ctx, "import sgleam/internal/system\nsystem.sleep(10)");
  assertEquals(r.result, REPL_OK);
  assertEquals(r.stderr, "", `unexpected stderr: ${r.stderr}`);
  destroy(ctx);
});

testTargets("sleep works with computed BigInt value", async (target) => {
  const ctx = await newRepl("", { target });
  const r = run(
    ctx,
    "import sgleam/internal/system\nlet ms = 25 + 25\nsystem.sleep(ms)",
  );
  assertEquals(r.result, REPL_OK);
  assertEquals(r.stderr, "", `unexpected stderr: ${r.stderr}`);
  destroy(ctx);
});

Deno.test("sleep works with Number (bigint disabled)", async () => {
  const ctx = await newRepl("", { bigint: false });
  const r = run(ctx, "import sgleam/internal/system\nsystem.sleep(50)");
  assertEquals(r.result, REPL_OK);
  assertEquals(r.stderr, "", `unexpected stderr: ${r.stderr}`);
  destroy(ctx);
});

testTargets("move_square loads without crash", async (target) => {
  const ctx = await newRepl(MOVE_SQUARE, { target });
  assertEquals(ctx.repl !== 0, true, "repl_new should return non-null");
  assertEquals(
    ctx.stderr.join(""),
    "",
    `unexpected stderr: ${ctx.stderr.join("")}`,
  );
  destroy(ctx);
});

testTargets("a world shows its frames in a session", async (target) => {
  const ctx = await newRepl(MOVE_SQUARE, { target, interruptAfter: 50 });
  assertEquals(ctx.repl !== 0, true);
  const r = run(ctx, "main()");
  assertEquals(r.frames.length > 0, true, "expected frames from the world");
  assertEquals(r.svgs.length, 0, "a world draws no svg");
  // check_interrupt fires here, so stderr says "Interrupted."
  destroy(ctx);
});

testTargets(
  "mworld fixes the player and maps keys to pad input",
  async (target) => {
    const ctx = await newRepl(MULTIPLAYER_COUNTER, {
      target,
      interruptAfter: 200_000,
      nickname: "Ana",
      steps: [{ type: "down", key: "ArrowRight" }],
    });
    const r = run(ctx, "main()");
    assertEquals(r.result, REPL_OK, `stderr:\n${r.stderr}`);
    assertEquals(
      r.stdout.includes('#(1, "Ana", Right)'),
      true,
      `expected the fixed player and pad input in:\n${r.stdout}`,
    );
    assertEquals(
      r.stdout.includes('#(1, "Ana", 1)'),
      true,
      `expected the per-player final view in:\n${r.stdout}`,
    );
    assertEquals(
      r.stdout.includes('#(1, "", 0)'),
      false,
      `the drawing function received a provisional player:\n${r.stdout}`,
    );
    assertEquals(r.frames.length, 2, `stderr:\n${r.stderr}`);
    destroy(ctx);
  },
);

testTargets(
  "keys_as_pad sends a mapped key only to the pad",
  async (target) => {
    const ctx = await newRepl(padKeysProgram(true), {
      target,
      interruptAfter: 200_000,
      steps: [
        { type: "down", key: "a" },
        { type: "press", key: "a" },
        { type: "down", key: "b" },
        { type: "press", key: "b" },
      ],
    });
    const r = run(ctx, "main()");
    assertEquals(
      r.stdout,
      'user.gleam:21 pad\nLeft\nuser.gleam:27 down\nChar("b")\n' +
        'user.gleam:27 press\nChar("b")\n',
      `stderr:\n${r.stderr}`,
    );
    destroy(ctx);
  },
);

testTargets("without keys_as_pad a key stays a key", async (target) => {
  const ctx = await newRepl(padKeysProgram(false), {
    target,
    interruptAfter: 200_000,
    steps: [
      { type: "down", key: "ArrowLeft" },
      { type: "press", key: "a" },
      { type: "down", key: "a" },
    ],
  });
  const r = run(ctx, "main()");
  assertEquals(
    r.stdout,
    "user.gleam:27 down\nArrowLeft\nuser.gleam:27 press\n" +
      'Char("a")\nuser.gleam:27 down\nChar("a")\n',
    `stderr:\n${r.stderr}`,
  );
  destroy(ctx);
});

testTargets("mworld keeps fractional tick periods", async (target) => {
  const ctx = await newRepl(MULTIPLAYER_TICKS, {
    target,
    interruptAfter: 200_000,
  });
  const r = run(ctx, "main()");
  assertEquals(r.result, REPL_OK, `stderr:\n${r.stderr}`);
  assertEquals(ctx.room.ms, 1_000n);
  destroy(ctx);
});

// The events a handler is not for go by untouched: this world has no
// on_key_down, so the keydown it is given reaches none of its handlers.
testTargets(
  "on_key_press and on_key_up take their own events",
  async (target) => {
    const ctx = await newRepl(KEY_HANDLERS, {
      target,
      interruptAfter: 200_000,
      steps: [
        { type: "down", key: "ArrowLeft" },
        { type: "press", key: "a" },
        { type: "up", key: "Enter" },
      ],
    });
    const r = run(ctx, "main()");
    assertEquals(
      r.stdout,
      'user.gleam:19 press\nChar("a")\nuser.gleam:19 up\nEnter\n',
    );
    // A view drawn at a tick goes out at the next tick. The world stops before
    // the tick that sends the view after the press, so the close sends the
    // last view in its place.
    assertEquals(r.frames.length, 2, `stderr:\n${r.stderr}`);
    destroy(ctx);
  },
);

testTargets("a close ends a world", async (target) => {
  const ctx = await newRepl(KEY_HANDLERS, {
    target,
    interruptAfter: 200_000,
    steps: [{ type: "press", key: "a" }, "close"],
  });
  const r = run(ctx, "main()");
  assertEquals(r.stdout, 'user.gleam:19 press\nChar("a")\n');
  destroy(ctx);
});

testTargets("a close ends world.animation", async (target) => {
  const ctx = await newRepl(ANIMATE, {
    target,
    interruptAfter: 200_000,
    steps: [{ type: "press", key: "a" }, "close"],
  });
  const r = run(ctx, "main()");
  // The key goes unused, so the first frame is the only one.
  assertEquals(r.stdout, "user.gleam:7 frame\n0\n");
  assertEquals(r.frames.length, 1, `stderr:\n${r.stderr}`);
  destroy(ctx);
});

testTargets("every key name decodes to its Key", async (target) => {
  const keys = [...KEY_NAMES, "a"];
  const ctx = await newRepl(keyNamesProgram(keys.length), {
    target,
    interruptAfter: 200_000,
    steps: keys.map((key) => ({ type: "down", key })),
  });
  const r = run(ctx, "main()");
  const expected = [...KEY_NAMES, 'Char("a")']
    .map((k) => `user.gleam:8\n${k}\n`)
    .join("");
  assertEquals(r.stdout, expected, `stderr:\n${r.stderr}`);
  destroy(ctx);
});

testTargets(
  "a Stop before the first frame of a world says Interrupted",
  async (target) => {
    const ctx = await newRepl(MOVE_SQUARE, { target, stopAtOpen: true });
    const r = run(ctx, "main()");
    assertEquals(r.stdout, "");
    assertEquals(r.stderr, "Interrupted.\n");
    destroy(ctx);
  },
);

// An animation has no stop of its own: it draws until it is interrupted.
testTargets("an animation draws a frame per number", async (target) => {
  const ctx = await newRepl(ANIMATE, { target, interruptAfter: 20 });
  const r = run(ctx, "main()");
  assertEquals(
    r.stdout.startsWith(
      [0, 1, 2].map((n) => `user.gleam:7 frame\n${n}\n`).join(""),
    ),
    true,
    `stdout:\n${r.stdout}`,
  );
  assertEquals(r.frames.length >= 3, true, `got ${r.frames.length} frames`);
  // The frame is what the image is drawn from, so no two frames are alike.
  assertEquals(
    r.frames[0].join() !== r.frames[1].join(),
    true,
    "expected the frames to differ",
  );
  destroy(ctx);
});

// --- Completion ---

testTargets("repl_complete returns candidates", async (target) => {
  const ctx = await newRepl("", { target });
  run(ctx, "fn my_func() { 1 }");
  const input = "my_f";
  const [ptr, len] = encodeString(ctx.exports, input);
  const resultPtr = ctx.exports.repl_complete(ctx.repl, ptr, len, len);
  ctx.exports.string_deallocate(ptr, len);
  assertEquals(resultPtr !== 0, true, "repl_complete should return non-null");
  const result = takeCstr(ctx.exports, resultPtr);
  assertEquals(result.startsWith("c "), true, "should start with 'c '");
  assertEquals(
    result.includes("my_func"),
    true,
    `should include my_func, got: ${result}`,
  );
  destroy(ctx);
});

testTargets("repl_complete counts in bytes, not chars", async (target) => {
  const ctx = await newRepl("", { target });
  run(ctx, "fn my_func() { 1 }");
  // The break char before the word takes three bytes, and the one before
  // that takes two, so a `start` counted in chars would land inside them.
  const input = 'let x = "ol\u00e1\u2026my_f';
  const [ptr, len] = encodeString(ctx.exports, input);
  const resultPtr = ctx.exports.repl_complete(ctx.repl, ptr, len, len);
  ctx.exports.string_deallocate(ptr, len);
  assertEquals(resultPtr !== 0, true, "repl_complete should return non-null");
  const result = takeCstr(ctx.exports, resultPtr);
  assertEquals(
    result.startsWith("c 16\n"),
    true,
    `word should start at byte 16, got: ${result}`,
  );
  assertEquals(
    result.includes("my_func"),
    true,
    `should include my_func, got: ${result}`,
  );
  destroy(ctx);
});

testTargets(
  "repl_complete keeps the space a candidate ends with",
  async (target) => {
    const ctx = await newRepl("", { target });
    // The completion offers `:type` with the space that goes after it, and a
    // line is what tells one candidate from the next, so the space arrives.
    const input = ":ty";
    const [ptr, len] = encodeString(ctx.exports, input);
    const resultPtr = ctx.exports.repl_complete(ctx.repl, ptr, len, len);
    ctx.exports.string_deallocate(ptr, len);
    assertEquals(resultPtr !== 0, true, "repl_complete should return non-null");
    const result = takeCstr(ctx.exports, resultPtr);
    assertEquals(result, "c 0\n:type ", `got: ${result}`);
    destroy(ctx);
  },
);

testTargets("repl_complete survives a cursor inside a char", async (target) => {
  const ctx = await newRepl("", { target });
  // Byte 12 is the middle of the `\u00e1`, which is where a host counting in
  // UTF-16 puts the cursor at the end of this line.
  const input = 'let x = "ol\u00e1';
  const [ptr, len] = encodeString(ctx.exports, input);
  const resultPtr = ctx.exports.repl_complete(ctx.repl, ptr, len, 12);
  ctx.exports.string_deallocate(ptr, len);
  if (resultPtr !== 0) ctx.exports.cstr_deallocate(resultPtr);
  // The module is still there to answer, which is the whole of the question.
  assertEquals(
    run(ctx, "1 + 1").result,
    0,
    "repl should still run after completing",
  );
  destroy(ctx);
});

testTargets("repl_complete returns null for no match", async (target) => {
  const ctx = await newRepl("", { target });
  const input = "zzz_no_match";
  const [ptr, len] = encodeString(ctx.exports, input);
  const resultPtr = ctx.exports.repl_complete(ctx.repl, ptr, len, len);
  ctx.exports.string_deallocate(ptr, len);
  assertEquals(resultPtr, 0, "repl_complete should return null for no match");
  destroy(ctx);
});

testTargets("repl_complete returns null for empty prefix", async (target) => {
  const ctx = await newRepl("", { target });
  const input = "";
  const [ptr, len] = encodeString(ctx.exports, input);
  const resultPtr = ctx.exports.repl_complete(ctx.repl, ptr, len, 0);
  ctx.exports.string_deallocate(ptr, len);
  assertEquals(
    resultPtr,
    0,
    "repl_complete should return null for empty input",
  );
  destroy(ctx);
});

// --- Ready ---

testTargets("repl_ready says what the input still needs", async (target) => {
  const ctx = await newRepl("", { target });
  const cases: [string, number][] = [
    // Finished: run it.
    ["1 + 2", -1],
    ["pub fn f() {\n  1\n}", -1],
    // Waiting on a value, with no bracket open.
    ["let x =", 0],
    // A level per bracket left open, whatever the bracket is.
    ["case x {", 2],
    ["io.println(", 2],
    ["let x = [1,", 2],
    ["pub fn f() {\n  case x {", 4],
    // A bracket the input only mentions opens nothing.
    ["1 + 1 // {", -1],
    // The way out of an input that will not close. With nothing open, a
    // blank line runs it and the error it earns is the engine's to give.
    ["let x =\n", -1],
    // With a bracket open it is a blank line inside the input -- how the
    // user writes a function with two statements.
    ["pub fn f() {\n  let x = 1\n", 2],
  ];
  for (const [input, expected] of cases) {
    const [ptr, len] = encodeString(ctx.exports, input);
    const result = ctx.exports.repl_ready(ctx.repl, ptr, len, len);
    ctx.exports.string_deallocate(ptr, len);
    assertEquals(result, expected, JSON.stringify(input));
  }
  destroy(ctx);
});

// --- Coverage ---

const SIGN = `import sgleam/check

pub fn sign(n: Int) -> String {
  case n < 0 {
    True -> "negative"
    False -> "positive"
  }
}

pub fn sign_examples() {
  check.eq(sign(-1), "negative")
}
`;

// The configurations that ask for the coverage, one for each target.
const COVERAGE = ["coverage=true", "coverage=true\ntarget=webassembly"];

// What `repl_coverage` gives for `source` and `config`, or null.
async function coverage(
  source: string,
  config: string,
): Promise<{ lines: string | null; stdout: string; ctx: ReplContext }> {
  const ctx = await loadWasm();
  const repl = withSource(ctx.exports, source, config, ctx.exports.repl_new);
  const ptr = ctx.exports.repl_coverage(repl);
  const lines = ptr === 0 ? null : takeCstr(ctx.exports, ptr);
  return { lines, stdout: ctx.stdout.join(""), ctx: { ...ctx, repl } };
}

Deno.test("repl_coverage gives the code the examples did not run", async () => {
  const start = SIGN.indexOf(`False -> "positive"`);
  const end = start + `False -> "positive"`.length;
  for (const config of COVERAGE) {
    const { lines, stdout, ctx } = await coverage(SIGN, config);
    assertEquals(lines, `${start} ${end} clause\n`, config);
    assertEquals(stdout.split("Running tests").length, 2, stdout);
    // The repl still runs the program after the run with the marks.
    const r = run(ctx, "sign(1)");
    assertEquals(r.stdout, '"positive"\n', config);
    destroy(ctx);
  }
});

Deno.test("repl_coverage is empty when every part ran", async () => {
  const source = SIGN.replace(
    `check.eq(sign(-1), "negative")`,
    `check.eq(sign(-1), "negative")\n  check.eq(sign(1), "positive")`,
  );
  for (const config of COVERAGE) {
    const { lines, ctx } = await coverage(source, config);
    assertEquals(lines, "", config);
    destroy(ctx);
  }
});

Deno.test("repl_coverage is null when repl_new measured nothing", async () => {
  const noExamples = SIGN.slice(0, SIGN.indexOf("pub fn sign_examples"));
  const cases: [string, string][] = [
    [SIGN, ""],
    [SIGN, "target=webassembly"],
    ...COVERAGE.flatMap((config): [string, string][] => [
      [noExamples, config],
      ["", config],
    ]),
  ];
  for (const [source, config] of cases) {
    const { lines, ctx } = await coverage(source, config);
    assertEquals(lines, null, JSON.stringify([source, config]));
    destroy(ctx);
  }
});

// --- Config ---

Deno.test("repl_new config bigint=true enables BigInt", async () => {
  const ctx = await newRepl("", { bigint: true });
  const r = run(ctx, "9_007_199_254_740_993");
  assertEquals(r.result, REPL_OK);
  assertEquals(r.stdout, "9007199254740993\n");
  destroy(ctx);
});

Deno.test("repl_new config bigint=false disables BigInt", async () => {
  const ctx = await newRepl("", { bigint: false });
  const r = run(ctx, "9_007_199_254_740_993");
  assertEquals(r.result, REPL_OK);
  assertEquals(r.stdout, "9007199254740992.0\n");
  destroy(ctx);
});

// --- Interrupt ---

testTargets("check_interrupt stops infinite recursion", async (target) => {
  const ctx = await newRepl("", { target, interruptAfter: 100 });
  const r = run(ctx, "fn f() { f() } f()");
  assertEquals(r.result, REPL_ERROR);
  assertEquals(
    r.stderr.includes("Interrupted"),
    true,
    `expected 'Interrupted' in stderr, got: ${r.stderr}`,
  );
  destroy(ctx);
});

// --- The WebAssembly target ---

const wasm = { target: "webassembly" } as const;

Deno.test("check_interrupt stops one operation of a large Int", async () => {
  const ctx = await newRepl("", { ...wasm, interruptAfter: 100 });
  // What runs before the operation asks fewer times.
  assertEquals(run(ctx, "import gleam/int int.to_string(1)").result, REPL_OK);
  const r = run(ctx, "int.to_string(int.bitwise_shift_left(1, 200_000))");
  assertEquals(r.result, REPL_ERROR);
  assertEquals(r.stderr.includes("Interrupted"), true, r.stderr);
  destroy(ctx);
});

Deno.test("repl_new refuses an unknown target", async () => {
  const ctx = await loadWasm();
  const { exports } = ctx;
  const repl = withSource(exports, "", "target=erlang", exports.repl_new);
  assertEquals(repl, 0);
  const stderr = ctx.stderr.join("");
  assertEquals(stderr.includes("no target `erlang`"), true, stderr);
});

Deno.test("repl_new runs the examples on WebAssembly", async () => {
  const ctx = await newRepl(
    `pub fn add(a, b) { a + b }

@internal
pub fn add_examples() {
  assert add(1, 2) == 3
  assert add(1, 2) == 4
}
`,
    wasm,
  );
  const stdout = ctx.stdout.join("");
  assertEquals(stdout.includes("2 tests, 1 success"), true, stdout);
  // The session opens after an example that fails.
  assertEquals(run(ctx, "add(1, 2)").stdout, "3\n");
  // The module that ran the examples is not one of the session.
  const launcher = run(ctx, "import sgleam/launcher");
  assertEquals(launcher.result, REPL_ERROR);
  assertMatch(launcher.stderr, /Unknown module/);
  destroy(ctx);
});

Deno.test("the page is not told to run a command of the terminal", async () => {
  const ctx = await newRepl(
    `import sgleam/image
pub fn a_examples() { image.variants() }
`,
    wasm,
  );
  const examples = ctx.stderr.join("");
  assertMatch(
    examples,
    /`sgleam\/image\.variants`, which the WebAssembly target/,
  );
  const input = run(ctx, "import sgleam/image\nimage.variants()").stderr;
  assertMatch(input, /`sgleam\/image\.variants`, which the WebAssembly target/);
  for (const text of [examples, input]) {
    assertEquals(/sgleam (repl|test)/.test(text), false, text);
  }
  destroy(ctx);
});

Deno.test("a failed check on WebAssembly draws the images of same", async () => {
  const ctx = await newRepl(
    `import sgleam/check
import sgleam/fill
import sgleam/image
pub fn square_examples() {
  check.eq(1, 1)
  check.same(image.square(10, fill.red), image.square(11, fill.red))
}
`,
    wasm,
  );
  const stdout = ctx.stdout.join("");
  assertMatch(stdout, /Failure at line 6\n +Actual +:\n +Expected:\n/);
  assertMatch(stdout, /2 tests, 1 success, 1 failure and 0 errors\./);
  assertEquals(ctx.svgs.length, 2, stdout);
  run(ctx, "import sgleam/check");
  const input = run(ctx, "check.eq(1, 2)");
  assertEquals(
    input.stdout,
    "Failure at <repl>:1\n  Actual  : 1\n  Expected: 2\nFalse\n",
  );
  destroy(ctx);
});

Deno.test("an unknown external function is an error of the user", async () => {
  const ctx = await newRepl("", wasm);
  const { stderr } = run(
    ctx,
    '@external(webassembly, "env", "foo")\nfn foo() -> Nil\nfoo()',
  );
  assertMatch(stderr, /unknown external function/);
  assertMatch(stderr, /foo/);
  destroy(ctx);
});

Deno.test("a stack overflow says the lines of a cycle", async () => {
  const names = ["a", "b", "c", "d", "e", "f"];
  // Each call is on the second line of its function.
  const source = names.map((name, i) =>
    `pub fn ${name}(n: Int) -> Int {\n  1 + ${
      names[(i + 1) % names.length]
    }(n + 1)\n}\n`
  ).join("");
  const ctx = await newRepl(source, wasm);
  const { result, stdout } = run(ctx, "a(0)");
  assertEquals(result, REPL_ERROR);
  assertMatch(stdout, /Stack overflow/);
  names.forEach((name, i) => {
    const call = `at ${name} (user.gleam:${3 * i + 2})`;
    assertEquals(stdout.includes(call), true, `${call} in:\n${stdout}`);
  });
  assertEquals(run(ctx, "1 + 1").stdout, "2\n");
  destroy(ctx);
});

Deno.test("an example that overflows does not stop the next one", async () => {
  const ctx = await newRepl(
    `pub fn deep(n: Int) -> Int {
  1 + deep(n + 1)
}

pub fn deep_examples() {
  assert deep(0) == 1
  assert 1 + 1 == 2
}
`,
    wasm,
  );
  const stdout = ctx.stdout.join("");
  assertMatch(stdout, /Stack overflow/);
  assertEquals(stdout.includes("at deep (user.gleam:2)"), true, stdout);
  assertEquals(stdout.includes("2 tests, 1 success"), true, stdout);
  destroy(ctx);
});

// The first call of a function of sgleam, or of the one that draws, has the
// least stack to run on.
for (
  const [name, body] of [
    ["same", "case image.same(circle(n), circle(n)) { True -> 1 _ -> 2 }"],
    [
      "text",
      'case image.width(image.text("a", 10, fill.red)) { 0 -> 1 _ -> 2 }',
    ],
    ["print", "print(circle(n))"],
  ]
) {
  Deno.test(`an overflow in ${name} leaves the session whole`, async () => {
    const source = `import sgleam/fill
import sgleam/image
import sgleam/internal/display

pub fn circle(n: Int) { image.circle(n % 30 + 1, fill.red) }
pub fn print(i: image.Image) -> Int { display.print_image(i) 1 }
pub fn deep(n: Int) -> Int { ${body} + deep(n + 1) }
`;
    const ctx = await newRepl(source, wasm);
    assertEquals(ctx.repl !== 0, true, ctx.stderr.join(""));
    for (let i = 0; i < 3; i++) {
      assertMatch(run(ctx, "deep(0)").stdout, /Stack overflow/);
    }
    assertEquals(run(ctx, "circle(3)").svgs.length, 1);
    destroy(ctx);
  });
}

Deno.test("a session keeps its values over many inputs", async () => {
  const ctx = await newRepl("", wasm);
  for (let i = 0; i < 300; i++) {
    const r = run(ctx, `let v${i} = ${i}`);
    assertEquals(r.stdout, `${i}\n`, r.stderr);
  }
  assertEquals(run(ctx, "v0 + v150 + v299").stdout, "449\n");
  destroy(ctx);
});

// --- Stress ---

testTargets("move_square survives many frames", async (target) => {
  // The world has no on_tick, so frames are produced only when key
  // handlers run. Feed ArrowRight events (move clamps, so the square
  // sits at the right edge after a few presses without triggering
  // stop_when). Each press renders, so N events => N frames.
  const steps = Array.from({ length: 150 }, (): Step => ({
    type: "down",
    key: "ArrowRight",
  }));
  const ctx = await newRepl(MOVE_SQUARE, {
    target,
    interruptAfter: 15_000,
    steps,
  });
  assertEquals(ctx.repl !== 0, true);
  const r = run(ctx, "main()");
  assertEquals(
    r.frames.length > 100,
    true,
    `expected many frames, got ${r.frames.length}`,
  );
  destroy(ctx);
});

Deno.test("panic handler intercepts Rust panics", async () => {
  const ctx = await newRepl(); // init is called
  try {
    // A null pointer is no text of the engine, which it asserts.
    ctx.exports.cstr_deallocate(0);
  } catch (e) {
    // The WASM module execution will abort on panic.
  }
  const stderr = ctx.stderr.join("");
  assertEquals(
    stderr.includes("This is a bug in sgleam, sorry!"),
    true,
    `expected the panic handler's message in stderr, got: ${stderr}`,
  );
  destroy(ctx);
});

// The cli reads a line at a time, so an input holding several items only
// reaches the repl through this api, which takes the whole of it at once.
testTargets("pub on a line of its own", async (target) => {
  for (
    const input of [
      "pub\nfn f() { 1 }\nf()",
      "pub\ttype T {\n  A\n}\nA",
      "pub\nconst c = 1\nc",
      "@internal\npub fn g() { 2 }\ng()",
    ]
  ) {
    const ctx = await newRepl("", { target });
    const r = run(ctx, input);
    assertEquals(r.stderr, "", `${input} wrote to stderr`);
    assertEquals(r.stdout.length > 0, true, `${input} produced nothing`);
    destroy(ctx);
  }
});
