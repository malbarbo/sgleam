# sgleam, plan for the migration to sinteract::image

Status: dropped on 2026-12-27. sgleam keeps its image model in Gleam, as
the decision of `plans/done/010-images-on-wasm.md` says: the move to
`sinteract::image` was decided when sgleam had only the JavaScript backend,
and it will have only the WebAssembly one.

Step 5 of the project described in `~/projetos/sinteract/IMAGE.md`: the image
model of sgleam becomes `sinteract::image`, as it already is in spython
(spython commits `7dcdb8b`, `67d0c72` and `75a3e1a`). This file is only the
plan. Nothing has been implemented.

## Where sgleam stands today

- `Image` (`lib/sgleam/image.gleam:146`), `PathCmd` (`:88`), `Style`
  (`style.gleam:6`) and `Color` (`color.gleam:4`) are opaque types. `Font`,
  `FontStyle`, `FontWeight`, `Point`, `Pointf`, `XPlace` and `YPlace` are
  public and the student builds them.
- Gleam runs on QuickJS, both native and in the browser. `sgleam_ffi.mjs`
  calls Rust functions on the global object `sgleam.*`, which `add_sgleam`
  (`engine/src/quickjs.rs:249`) registers. `engine/src/scene.rs` (805
  lines) walks the JavaScript tree by the names of the classes and fields and
  builds the `Scene`, as `_spython_scene` did.
- sgleam never raises an error. It corrects the input or returns `empty` (table
  below). Non-finite values, which come from overflow such as `1e308 *. 10.0`,
  are not handled.
- `==` on images is structural over the Gleam tree, and `check_image_trees.gleam`
  depends on it (9 assertions). The prelude's `isEqual` calls the prototype's
  `equals` when it exists, as `Loaded` already does.
- `variants()` (`image.gleam:177`) exists only so the FFI can find the classes
  of the variants and recognize an image in the REPL (`is_image`, ffi:157).
- The REPL shows the image with the canvas plus 1 (`to_repl_svg`, `print_image`),
  the world without the plus 1 (`show_image`), and `same` compares on the canvas
  plus 1.
- 154 image snapshots in `cli/tests/images`, plus `check_image_same`,
  `check_image_trees`, `bitmap_data_uri_invalid` and 8 tests in
  `wasm/tests/wasm_test.ts`.

### Constants

`style.gleam`, `fill.gleam`, `stroke.gleam` and `color.gleam` have about 770
`pub const` of `Style` and `Color`, such as `style.none`, `fill.red` and
`color.aliceblue`, and `image.gleam` has `pub const empty`. A Gleam constant
can only be built with Gleam's own constructors, never with the value of a
call to the FFI. So `Style` and `Color` remain Gleam types, and the binding
converts them on every call. Unlike spython, there is no commit that makes
them native. `empty` is question 2 below.

## Decisions

1. The sgleam corrections stay in the Rust binding (option a, approved on
   14/Oct/2026). Each argument goes through a helper that converts it to the
   core type and corrects it at the same time, such as `length_or_zero` or
   `opacity_clamped`, and the same helper handles `NaN` and `inf`.
   `image.gleam` keeps only the signatures and the `@external`s. It is the
   same design as spython, where the binding decides what to do with each
   rule of the core.

## Commits

1. `engine: pass an IdPrefix to the svg renderer`. The engine calls
   `with_id_prefix(&str)`, which does not compile with the current sinteract.
   During the work, a `[patch."https://github.com/malbarbo/sinteract.git"]` with
   `path = "../sinteract"` in the root `Cargo.toml`, kept out of the stage, as
   in spython. `Cargo.lock` comes in by rebase after the sinteract push.
2. `lib: build Image on sinteract::image`. A Rust module with rquickjs classes
   `Image` and `PathCmd` over the core types replaces `scene.rs`. The
   functions of `image.gleam` become `@external`s that call `sgleam.*`. The
   Gleam tree, `variants()`, `path_box`, `text_metrics` and the tree walk go
   away. `to_svg`, `print_image`, `show_image` and `same` use the core's
   `to_svg`, `to_repl_svg`, `canvas_size`, `repl_canvas_size`, `draw` and
   `same`. `Style`, `Color` and `Font` are read on every call.

Each snapshot difference is shown before it is accepted. A small difference
may be accepted.

## Corrections, function by function

What sgleam does today with invalid input, and the proposed rule for the
binding. The rows marked with (?) depend on the questions below.

| Function | Today | In the binding |
|---|---|---|
| rectangle, square, ellipse, circle, triangle, right_triangle | negative length becomes 0 | same |
| line | no correction, `fix_position` | same |
| isosceles_triangle, rhombus | negative side becomes 0, any angle | same, the core accepts any finite angle |
| triangle_sss | negative side becomes 0; a side longer than the sum of the others gives `empty` | same, `TooLong` gives `empty` |
| triangle_sas, ssa, ass | negative side becomes 0; any angle, cosine limited to [-1, 1] | angle outside (0, 180) (?) |
| triangle_aas, asa, saa | negative angles or sum >= 180 give `empty`; angle 0 is accepted | angle 0 (?) |
| regular_polygon, star_polygon | fewer than 3 sides, step < 1 or gcd != 1 give `empty` | same |
| radial_star | fewer than 2 points gives `empty` | same |
| pulled_regular_polygon | fewer than 3 sides gives `empty`; any pull and angle | same |
| wedge, place_wedge, add_wedge | negative radius becomes 0; angle 0 makes an arc to the same point; abs(angle) >= 360 is the circle | angle 0 and abs(angle) > 360 (?) |
| text, textf, text_font | size <= 0 or non-finite measures 0 by 0 | (?) |
| bitmap_data_uri | invalid URI or size 0 gives `empty` | same |
| rotate | any angle | same |
| scale, scale_xy | factor <= 0 becomes 0 and flattens the image | (?) |
| crop, crop_align | negative size becomes 0 | same |
| place_images | stops at the end of the shorter list | same |
| combine | empty list gives `empty` | same, stays in Gleam |
| empty_scene | negative size becomes 0 | same |
| polygon and variants | 0, 1, 2 or 3+ points | same, the core does the same |
| fill/stroke opacity | limited to [0, 1] | same |
| stroke_width, stroke_dash_array | negative becomes 0 | same |
| rgb, rgba | channels limited to 0..255, alpha to [0, 1] | same, in Gleam |

## Open questions

One at a time, in order.

2. `image.empty` is a `pub const`, and a native image cannot be a constant.
   One way out is `pub opaque type Image { Empty  Native(NativeImage) }`, with
   the binding replacing `Empty` with `Image::empty()` on input and returning
   `Empty` when the result is empty, so that `==` stays correct. The other is
   to replace `pub const empty` with `pub fn empty()`, which changes the API.
3. A non-finite value or an `Overflow` from the core: return `empty`, or raise
   an error, which shows up in Gleam as a panic.
4. `scale` and `scale_xy` with factor <= 0. The core requires a positive
   factor, and sgleam today flattens the image. Returning `empty` changes the
   size of the result.
5. Angles of the `triangle_*`: outside (0, 180) in `sas`, `ssa` and `ass`, and
   angle 0 in `aas`, `asa` and `saa`, which the core rejects and sgleam
   accepts.
6. `wedge` with angle 0, which the core rejects, and with abs(angle) > 360,
   which the core rejects and sgleam draws as a circle.
7. `text` with size <= 0 or non-finite: today a 0 by 0 node, in the core size
   0 already gives `empty`.
8. `==` and `inspect` of a native image: `equals` on the class prototype with
   the core's structural `==`, and what `inspect`, `echo` and the messages of
   `check.eq` show, since today they show the Gleam tree.
