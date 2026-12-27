# Images and worlds on the WebAssembly backend

Status: draft

Step 5 of `plans/009-wasm-browser-repl.md` is the largest wall between the
WebAssembly backend and the page: the functions of `lib/sgleam/` that call the
host, for images and worlds. This plan weighs where the image model lives and
how a value crosses between Gleam and Rust. spython has the same open
question in step 10 of its `plans/003-wasmgc-backend.md`: "call the Rust Image
of sinteract across the boundary, or rewrite the library in the prelude". The
choice here should serve both.

## Where it stands

- In sgleam, the model of an image is Gleam: `lib/sgleam/image.gleam` (about
  2,200 lines) has the tree, the transforms and the box of each image, kept in
  the `drawn` field of `Path` and `Combination`. Rust does only what Gleam does
  not: `path_box` (the box of a path with curves, which sinteract computes with
  `kurbo`), `text_metrics` (fonts), `load_image` (decoding a bitmap),
  `same_pixels` (rendering), `image_to_svg`, and showing a world
  (`show_image`, `wait_event`, `open_mworld`). `engine/src/scene.rs` walks the
  JavaScript tree by the names of its classes to build the `Scene`.
- `~/projetos/sinteract/IMAGE.md` decided that the model of spython and of
  sgleam moves to `sinteract::image`, in Rust. spython has moved (spython
  `7dcdb8b`, `67d0c72` and `75a3e1a`). For sgleam it is step 5 of that file,
  and `plans/001-image.md`, a draft written for QuickJS, makes the tree an
  opaque class of rquickjs.
- `sinteract::image` is about 6,700 lines. `Image(Arc<Node>)`, and a `Node`
  keeps what it measured: the drawn bounds of a `Path` and a `Combination`,
  and the offset of each part. It uses `kurbo`, `ttf-parser` and, for
  `same`, `tiny-skia`.
- The backend of the fork passes to Rust only numbers, `String`, `List`,
  tuples and `Result`, copied into linear memory by glue that the compiler
  generates (`builtins-wasm/ABI.md`). Rust can call back into Gleam. Only the
  standard library and the runtime may declare an external type or use
  `AnyRef`.
- WebAssembly has no finalizers. A value that Rust owns and that a Gleam value
  points to is never freed when the program drops it.

## What any option needs from the host

The page and the native binary give, whatever the option: the display of a
frame (`env.draw_svg` exists in simplecode, step 1 of plan 009), the events of
a world, the fonts, and the clock. These cross as numbers and bytes.

## Options

### A. The model stays in Gleam

`image.gleam` keeps the model, as today. `path_box` is ported to Gleam (the
extrema of the quadratic and cubic curves and of the arcs), and
`image_to_svg` is written in Gleam. The host keeps `text_metrics`,
`load_image` (which gives an `Int` that the host interns by content, so `==`
holds) and the pixels of `same`.

- No boundary for the model, `==` stays structural, nothing to free.
- Goes against the decision of `IMAGE.md`: sgleam and spython keep two
  models, which already differ today, and spython still has to choose for its
  backend. Needs the user.
- The SVG of the page and of the terminal must agree with sinteract, which
  draws the frames, so the SVG writer in Gleam duplicates a part of
  sinteract.

### B. `sinteract::image` across the boundary, by serialization

The tree stays a Gleam value. Each call that needs Rust writes the tree in a
flat format into linear memory, and Rust builds an `Image` from it, uses it,
and drops it at the end of the call, with the arena.

- One model for both languages, nothing to free.
- Each call walks the whole tree. If the measures are computed in Rust, a
  `beside` in a loop over a growing image is quadratic, unless the Gleam tree
  keeps the measures that Rust gave, as `drawn` does today.

### C. `sinteract::image` over handles, without serialization

Rust never holds a GC reference: `rustc` can keep an `externref` only in a
local or a table, never in linear memory. Rust holds a `u32`, an index into a
table of `anyref` of the module, which lives for one call, with a mark and a
release like the arena. Rust keeps no handle after the call, so the GC keeps
every image alive and nothing needs a finalizer.

- **Accessors and constructors made by the compiler.** For a type that a
  package names, the compiler generates functions of numbers and handles,
  such as `image_tag(h) -> i32`, `image_f64(h, field) -> f64`,
  `image_child(h, i) -> h` and `image_beside(parts, ...) -> h`, as the
  compiler builtins of `ABI.md` already work on GC values. Rust imports them,
  and they are direct calls inside the module.
- **A trait in `sinteract::image`.** The algorithms (measure, draw, SVG,
  `same`) become generic over a trait that reads and builds a node. Natively
  the trait is the `Arc<Node>` of today, and monomorphization keeps its cost
  at zero; on wasm it is the handles.
- **The GC object keeps what a `Node` keeps.** Rust builds it, through the
  imported constructor, with the bounds and the offsets, so a measure reads a
  field and never walks the tree. `==` stays structural.
- Only the text of a `text` and the bytes of a bitmap are copied, and a
  bitmap can be an interned id.
- spython's backend generates the same accessors for its `Image` class, and
  the same Rust serves both.
- The cost: a new mechanism in the fork, for a package outside the standard
  library, and the change of 6,700 lines of `sinteract::image` to a trait.
  Each access is a `table.get` and a `ref.cast`, whose price in V8 and in
  wasmtime is not measured.
- The Rust is linked into the program, so step 2 of plan 009 goes to the
  runtime side for images, and the display and the events stay in `env`.

### D. A WebAssembly GC backend for Rust

Rust compiled to WasmGC would share the heap, and values would cross with no
handle. The semantics of Rust assume linear memory (raw pointers, `unsafe`,
`transmute`, byte layouts), so such a backend covers at most a safe subset,
and `tiny-skia` with SIMD and `ttf-parser` likely fall outside it. A research
project of years, recorded as a direction, not a step of this plan.

## Measurements before the choice

1. The cost of an access in C: a loop of `table.get`, `ref.cast` and
   `struct.get` against `struct.get` alone, in V8 and in wasmtime.
2. The cost of B: the bytes and the time to write the tree of a `beside` of
   1,000 images, in a loop that measures after each `beside`.
3. For A: the lines of `path_box` and of `image_to_svg` in Gleam, from the
   Rust that does it now.

## Open questions

1. A keeps two models. Does the decision of `IMAGE.md` stand for the
   WebAssembly backend?
2. Does `plans/001-image.md` stay, rewritten for the option chosen, or go?

## Steps

They depend on the choice, and this plan lists them after it.
