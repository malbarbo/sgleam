# Images and worlds on the WebAssembly backend

Status: done on 2026-12-27, from 5f95e30d6 to 140ba009d. Three subagents
checked the draft on 2026-12-27, against the code: one from the side of the
compiler of the fork, one from sinteract and spython, and one from the needs
of sgleam. They corrected what crosses to Rust today, the list of the
externals, the size of `sinteract::image`, the spython commits and its `==`,
and the cost of option A. They added options B1 and A′, the prerequisite of
the runtime bytes, the cheaper accesses of C, the native displays, which take
a `Scene`, and new measurements.

Step 5 of `plans/done/009-wasm-browser-repl.md` is the largest wall between the
WebAssembly backend and the page: the functions of `lib/sgleam/` that call the
host, for images and worlds. This plan weighs where the image model lives and
how a value crosses between Gleam and Rust. spython has the same open
question in step 10 of its `plans/003-wasmgc-backend.md` (in Portuguese:
"falta decidir entre chamar o Image em Rust do sinteract pela fronteira e
reescrever a biblioteca no prelude"). The choice here should serve both.

## Where it stands

- In sgleam, the model of an image is Gleam: `lib/sgleam/image.gleam` (about
  2,200 lines) has the tree, the transforms and the box of each image, kept in
  the `drawn` field of `Path` and `Combination`. `check.same` is Gleam too: a
  test of the sizes, then `==`, then `same_pixels`.
- Rust does the rest: `path_box` (the box of a path, where an arc counts as
  the cubics that sinteract draws for it, computed with `kurbo`),
  `text_metrics`, `load_image` and `no_image` (a bitmap, and the `Loaded` that
  `variants()` uses), `same_pixels`, `image_to_svg`, and the display:
  `print_image` for the REPL and the checks in the terminal, `show_image` and
  `show_player_image` for the frames, `open_mworld`, `close_display`,
  `wait_event`, and the clock (`sleep`, `elapsed_ms`, `unix_time_ms`).
  `engine/src/scene.rs` walks the JavaScript tree by the names of its classes
  to build the `Scene`. `==` of two `Loaded` is the `equals` of the class of
  rquickjs, which compares the `sinteract::asset::Image`, and
  `check_image_trees` depends on it.
- A text measures the same on every target in the families that sinteract
  embeds (Sinteract Sans, Serif and Mono, with the metrics of Liberation),
  and the SVG draws it as the outlines of those glyphs, never as `<text>`.
  Any other family goes to `fontdb` natively and falls back to Sinteract Sans
  on `wasm32`, which has no `native-fonts`, so its width differs between the
  terminal and the page. The browser of today is `wasm32` already, and the
  difference is the same in every option.
- `random` and `math` call JavaScript, not Rust. They need a home on wasm too,
  but are outside this plan (plan 009 already notes `random.coerce`).
- `image_to_svg` is `to_scene` in `scene.rs` (crops, pixel snapping, affine
  maps, styles, dashes, text) plus the SVG renderer of sinteract
  (`src/renderer/svg.rs`, about 1,150 lines), which draws text as the outlines
  of the glyphs of the embedded fonts and writes bitmaps as data URLs.
- The page shows an SVG (`env.draw_svg` in simplecode, step 1 of plan 009).
  The terminal, the worlds, `mworld` and `sgleam server` take a sinteract
  `Scene` (`Host::show_scene`, `show_player_scene`, `print_scene`), which
  Rust builds from the tree. So every option keeps a Rust reader of the tree
  for the native side.
- `~/projetos/sinteract/IMAGE.md` decided that the model of spython and of
  sgleam moves to `sinteract::image`, in Rust. spython has moved (`67d0c72`,
  `75a3e1a`). For sgleam it was step 5 of that file, and `plans/done/001-image.md`,
  a draft written for QuickJS that made the tree an opaque class of
  rquickjs, was dropped (see "Decisions").
- `sinteract::image` is about 3,500 lines of code, plus 3,200 of tests.
  `Image(Arc<Node>)`, and a `Node` keeps the drawn bounds of a `Path` and of a
  `Combination`, and the offset of each part. `Style(Arc<[Attribute]>)`,
  `Font` and `Color` are Rust objects too. Its `==` flattens nested
  combinations, so the grouping does not count, and spython's `==` compares
  pixels. `kurbo` and `ttf-parser` are always on, and `tiny-skia`, which
  `same` needs, is behind the feature `pixmap`.
- The two models are close in shape: sinteract took sgleam's tree of offsets,
  and its `ImageBox` is sgleam's `Box`. They differ in the n-ary
  `Combination` (binary in Gleam), the `start` of a `Path`, the rules of the
  box of a path, the validation (Gleam corrects the input or gives `empty`,
  sinteract gives typed errors), the rounding of the canvas, the math of the
  angles, and `text("")`.
- The backend of the fork passes to Rust only `Int`, `Float`, `String` and
  the external types of numbers as parameters, and a result may also be a
  `String`, a `Result` or `Nil` (`builtins-wasm/ABI.md`). Every import of the
  Rust becomes an import of the host: no path sends one to a generated
  function. Only the standard library may put `@external(webassembly, ...)`
  on a type, and only the runtime may use `AnyRef`. Any package may call the
  functions of an environment module, such as `env`, with wasm values.
- The Rust of the runtime is a constant of the compiler (`BUILTINS_WASM`,
  built by `compiler-core/build.rs`), and no package can add Rust. Options
  B1, B2 and C need the runtime bytes of `WebAssemblyConfig`, step 2 of
  plan 009.
- WebAssembly has no finalizers. A value that Rust owns and that a Gleam value
  points to is never freed when the program drops it. An `Int` id of a bitmap
  has the same problem in every option, so it does not separate them.

## Options

### A. The model stays in Gleam, and Gleam writes the SVG

`image.gleam` keeps the model. `path_box` is ported to Gleam: the arc
converted from its end points to its centre and split into cubics with the
tolerance of `kurbo`, and the roots of the quadratic and cubic curves, about
200 to 300 lines that must match `kurbo` to the bit, as the rounding of the
width sets the canvas. `image_to_svg` is written in Gleam: `to_scene` and the
SVG renderer, about 1,000 to 1,500 lines, with a host call for the outlines
of the glyphs, checked byte by byte against the 154 snapshots of images.

- No boundary for the model on the page, `==` stays structural.
- The native side still needs the Rust reader of the tree, so A does not
  remove the serialization: it duplicates `scene.rs` in Gleam for the page.
- Goes against the decision of `IMAGE.md`. Needs the user.

### A′. The model stays in Gleam, and Rust draws it through a trait

The Gleam model builds the tree, and only `draw` and `to_scene` of sinteract
(and with them the SVG and `same`) become generic over a trait that reads a
node. No serialization and no port of the SVG. But the bounds that Gleam
computed follow other rules than sinteract's, and the trait needs the
accessors of C.

### B1. Today's model, encoded in a flat format

What plan 009 chose ("An `Image` stays a Gleam tree... Gleam writes the tree
in a flat format before it calls Rust"). The model and its `drawn` stay in
Gleam. Gleam writes the tree into linear memory through `gleam/wasm/memory`
(`write(BitArray)`, `store_u32`), `scene.rs` reads that buffer in place of
the JavaScript objects, `path_box` takes the commands in the same format,
and a `Loaded` becomes an `Int` that the host interns by content, so `==`
holds. The Rust stays in `sgleam-builtins`. `text_metrics` gives a tuple
today, which the glue does not take as a result, so it becomes two calls or
an encoded result.

- Nothing new in the compiler besides step 2, and no port to Gleam.
- Rust sees the tree only to draw it, which is linear in the tree anyway, so
  there is nothing quadratic.
- Defers the decision of `IMAGE.md` without reversing it.

### B2. `sinteract::image`, encoded in a flat format

As B1, but Rust builds a `sinteract::image::Image` from the buffer, and the
Gleam tree keeps the measures that Rust gave, as `drawn` does today, so a
`beside` sends only the boxes of its parts, as numbers. The model of
sinteract, with its rules, serves both languages. The order of the cost is
the one of B1.

### C. `sinteract::image` over handles, without serialization

Rust has no type for a GC reference (wasm-bindgen gets an `externref` by
rewriting the output after the build), so Rust holds a `u32`, an index into a
table of references of the module, which lives for one call, with a mark and
a release like the arena. Rust keeps no handle after the call, so the GC
keeps every image alive.

- **In the compiler.** `declare_functions` in `link.rs` maps the imports of a
  reserved module to the `FunctionId`s of generated functions, which the
  linking by remapping of indexes makes small. The linker gains a table of
  references besides the one of `funcref` (`val_type` refuses reference
  types today). The accessors reuse the layout: the tag of a union
  (`UnionTag::Tagged`) and the index of each field (`UnionFieldLayout`). The
  nearest annotation is `@external` on a function with a reserved module. A
  generic type has one struct per instantiation, so the mechanism refuses
  one or names the instantiation.
- **Cheaper accesses.** A typed table, `(ref null $Image)`, needs no
  `ref.cast`. One call per node that writes all its numbers into the arena
  crosses once per node and not once per field.
- **In sinteract.** `Node` is matched only in `tree.rs` (about 730 lines of
  code) and in `draw`, so the seam of reading and building is narrow, but
  every public constructor returns an `Image`, so all 3,500 lines gain a type
  parameter. `EMPTY`, a static compared by pointer, needs one per backend. The
  accessors cover `Style`, `Attribute`, `Font` and `Color` too, not only the
  nodes.
- **`==`.** The derived `==` of a GC object counts the grouping, and
  sinteract's does not, and spython's compares pixels. The languages agree
  on `==` before the same Rust can serve both.
- **The runtime.** Step 2 of plan 009 makes each program import one shared
  instance of the runtime. In that mode the accessors, generated for each
  program, reach the runtime at run time, as funcrefs or a table each program
  fills, and the GC types must match across the modules, which the
  canonicalization of the recursion groups gives when they are the same. In
  the mode that copies the runtime into each program, they are direct calls.
- spython's wasmgc runtime emits its types from Rust and links a `wasm32`
  crate (its plan 003), so it can generate the same accessors.

### D. A WebAssembly GC backend for Rust

Rust compiled to WasmGC would share the heap, and values would cross with no
handle. The semantics of Rust assume linear memory (raw pointers, `unsafe`,
`transmute`, byte layouts), so such a backend covers at most a safe subset,
and `tiny-skia` with SIMD and `ttf-parser` likely fall outside it. A research
project of years, recorded as a direction, not a step of this plan.

## Measurements before the work

The time to encode the largest image of the snapshots against the time to
render it, and the time of one frame of a world (encode, decode, render), on
V8, wasmtime and WAMR. If the encoding is not small next to the rendering,
the work stops and the plan comes back to the user. The measurements of A
and C, written for the choice, are no longer needed.

Taken on 2026-12-27, on a machine with other work (load of about 55 on 20
threads), so each number is the least of 4 runs for the carpet and of 30 for
the world. The carpet is `colored_carpet`, the largest snapshot, and takes
5.5 MB. The world is a frame of 800 by 600 with 100 circles and 100 squares,
and takes 37 KB. The host decodes, builds the `Scene`, and renders the svg or
the pixmap.

| | Encode | Decode and `Scene` | svg | Pixmap |
|---|---|---|---|---|
| carpet, wasmtime | 52 ms | 9.6 ms | 16 ms | 12 ms |
| carpet, WAMR | 298 ms | 9.4 ms | 16 ms | 12 ms |
| carpet, V8 | 22 to 30 ms | | | |
| world, wasmtime | 0.23 ms | 0.09 ms | 0.17 ms | 1.3 ms |
| world, WAMR | 1.8 ms | 0.09 ms | 0.17 ms | 1.3 ms |
| world, V8 | about 0.2 ms | | | |

The encoding is not small next to the rendering: it takes twice the time of
the decode and the svg of the carpet on wasmtime. The runtime writes a float
of a `BitArray` one byte at a time, about 60 ns for each float. The whole
`to_svg` of the carpet takes 77 ms on wasmtime and 43 ms on QuickJS, where a
shape that is in many places is read once, and the one of the world takes
0.4 ms and 0.6 ms.

A prototype gave the numbers to the host in calls with `Float` parameters, and
the host built the same buffer. The encoding on WAMR fell to 71 ms and 0.42 ms.
On wasmtime it took 59 ms and 0.37 ms, in a run where the decode was also 1.5
times slower, so it gains little there.

## Decisions

- sgleam keeps its model in Gleam, and sinteract and spython keep theirs
  (decided by the user on 2026-12-27). The move of `IMAGE.md` was decided
  when sgleam had only the JavaScript backend, and sgleam will have only the
  WebAssembly one. Two models are the best for now. This rules out B2 and C,
  which move sgleam to `sinteract::image`, and leaves A, A′ and B1.
  `plans/done/001-image.md`, the move, is dropped (decided by the user on
  2026-12-27).
- B1 (decided by the user on 2026-12-27). The other options stay above as
  the record of what was weighed.
- The Rust that reads the buffer runs in the host, behind the environment
  module `sgleam` (decided by the user on 2026-12-27). Two subagents
  compared it with Rust linked into the program, one from the fork and one
  from the hosts, and both chose the host:
  - The fork needs no change: an environment module takes `Int`, `Float`,
    `Bool`, the number types and `String`, a program that imports one exports
    its memory, and sgleam already gives `sgleam.stack_overflow` this way.
  - The native binary adds the functions to `memory_functions!`, which
    wasmtime and WAMR share, and they call the `Host` of today. The page
    gives them from `sgleam.wasm`, which has sinteract.
  - The state between calls lives in the host, in plain Rust, and outlives
    an entry of the REPL. In the program, sinteract would need a third
    target (its `display` does not build for `wasm32-unknown-unknown`, and
    it uses `Instant`), and the native binary a server of its own.
  - The risks: a result of variable size takes two calls (the size, then a
    buffer from `memory.alloc`), as does `text_metrics`; on the page the
    program calls the engine while the engine is inside its call to the
    program, so no `RefCell` stays borrowed across it; `ProgramState` of
    both engines reaches the `Host`.
  - A standalone program, the binary with the code of the student, fits:
    the binary is the host. A page of its own needs a wasm with sinteract
    and the host functions and without the compiler, from the same crate.
- The buffer stays as it is, written as a `BitArray`, although the encoding is
  not small next to the rendering (decided by the user on 2026-12-27, with the
  numbers above). A frame of a world takes 0.23 ms to encode on wasmtime. A
  faster encoder comes later, and keeps the format and the reader.

## The format of the buffer

The table in the module comment of `engine/src/scene/encoded.rs` is the
format, and `encode` of `lib/sgleam/image.gleam` writes it. These are the
choices behind it:

- The nodes are in drawing order, each one before the images inside it, so
  the reader keeps no index and no table of nodes.
- A subtree that is in many places is written in each one. Gleam does not tell
  that two values are the same object, and a lookup by `==` costs more than
  writing it again.
- The numbers are big endian and a float is an `f64`, as `BitArray` writes
  them by default, so no measure changes on the way.
- A bitmap goes as the number that the host gave it. The host gives the same
  number to equal files, so `==` of two `Loaded` holds.
- A result of variable size stays in the host, and the program asks for its
  size, then for its bytes in a buffer of its own.
- A function of the host that fails returns the status 1 and leaves its
  message as the result, and the library panics with it.

## Steps

1. The measurement above, with a first encoder and a reader of the buffer.
2. The format of the buffer, in this plan: the variants of `Image`, the
   `PathCmd`, the `Style`, the `Font` and the `Loaded`, and how a shared
   subtree is written.
3. In `image.gleam`, the encoder for the WebAssembly target, through
   `gleam/wasm/memory`. A test writes each variant and reads it back in Rust.
4. `scene.rs` builds the `Scene` from the buffer. The image snapshots of
   `cli/tests/images` pass on wasm with the SVG they have on QuickJS.
5. The externals of `lib/sgleam/` in the host: `path_box` over the encoded
   commands, `text_metrics` as two calls or an encoded result, `load_image`
   and `no_image` with an `Int` that the host interns by content, so `==`
   of two `Loaded` holds and `check_image_trees` passes, and `same_pixels`.
6. The display: `print_image` in the REPL and the checks, `show_image`,
   `show_player_image`, `open_mworld`, `close_display`, `wait_event` and the
   clock, on the native binary and on the page.
7. `variants()` and `is_image` leave the wasm path, as the REPL knows an
   image by its static type.

## What landed

- `sgleam wasm` and `sgleam wasm-test` run a program with images, and
  `sgleam wasm` runs a world, an animation and a world of several players.
  Both take `-d`, and `sgleam wasm` takes `--players`.
- The image snapshots pass on wasmtime and on WAMR with the svg of QuickJS.
  `cli/tests/images/encode_all.gleam` has each command of a path and each
  option of a style and of a font, and `check_image_assert.gleam` has the
  bitmaps and `image.same`.
- `engine/src/scene.rs` reads an image through `ImageReader`, which
  `scene/javascript.rs` and `scene/encoded.rs` implement. The functions of
  the module `sgleam` are in `engine/src/webassembly/images.rs`, and
  `lib/sgleam/internal/host.gleam` imports them.
- The Gleam compiler and sinteract did not change.
- The review found two failures of a world in the terminal, both fixed: a long
  failure lost its first lines, and a Ctrl-C in a slow call of the host left
  the terminal in the alternate screen.

Left out, and in `PENDING.md`:

- The page of step 6, as it runs no program on WebAssembly yet.
- The drawing of an image in a failure of `sgleam/check`, which has no
  WebAssembly version.
- A faster encoder, and a cache for `load_image`.

`variants()` stays in `image.gleam` for `is_image` of `sgleam_ffi.mjs`, and
nothing on the WebAssembly target calls it.
