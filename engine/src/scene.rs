//! What draws an `Image` of `sgleam/image`. An [`ImageReader`] reads the image
//! out of the program, and this module makes a sinteract [`Scene`] of it, which
//! the svg renderer of sinteract writes out, a display shows, or a pixmap
//! compares.
//!
//! The size of a text comes from here too, so the text measures with the
//! face that draws it, and so does the box of a path.

#[cfg(not(target_arch = "wasm32"))]
pub mod encoded;
pub mod javascript;

use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kurbo::{BezPath, ParamCurveExtrema, Point, Rect, SvgArc, Vec2};
use sinteract::asset::{ImageFormat, decode_data_uri};
use sinteract::renderer::Renderer;
use sinteract::renderer::pixmap::render_to_pixmap;
use sinteract::renderer::svg::{IdPrefix, SvgRenderer};
use sinteract::scene::{
    Affine, ArcSize, Bitmap, ClipPath, Dash, FillRule, Image, LineCap, LineJoin, Paint, Path,
    PathFill, PathStroke, PathStyle, Rgba, Sampling, Scene, Segment, StrokeWidth, Sweep, Text,
    TextSpec, TextStyle,
};

/// The number in the id prefix of the next svg. The page puts every svg of a
/// run into one HTML document, so two svgs must not share an id.
static NEXT_SVG: AtomicUsize = AtomicUsize::new(0);

/// How far from a whole number, or from 0, a coordinate may be and still
/// count as one.
const FP_EPSILON: f64 = 1.0e-10;

/// Reads the image of a program, one node at a time.
pub trait ImageReader {
    /// Where the reader finds an image inside another.
    type Image;
    type Error;

    /// The node at the top of `image`. The reader of `leaves` reads the nodes
    /// in drawing order: a node, then all of its first child, then all of its
    /// second one.
    fn node(&mut self, image: Self::Image) -> Result<Node<Self::Image>, Self::Error>;
}

/// The top of an `Image`, whose children are each an `I`.
pub enum Node<I> {
    /// `None` is a path that draws nothing.
    Path(Option<Rc<Shape>>),
    Line {
        style: Style,
        from: (f64, f64),
        to: (f64, f64),
    },
    Combination {
        a: I,
        a_at: Offset,
        b: I,
        b_at: Offset,
    },
    Crop {
        area: ImageBox,
        image: I,
        at: Offset,
    },
    Text {
        style: Style,
        area: ImageBox,
        text: FontText,
    },
    Bitmap {
        area: ImageBox,
        /// `None` is the image of `system.no_image`.
        image: Option<Loaded>,
    },
}

/// A `Box` of `sgleam/image`.
pub struct ImageBox {
    center: (f64, f64),
    x_axis: (f64, f64),
    y_axis: (f64, f64),
}

impl ImageBox {
    /// The map that takes the unit square centred on the origin to the box
    /// moved by `at`.
    fn affine(&self, at: Offset) -> Affine {
        let narrow = |(x, y): (f64, f64)| (x as f32, y as f32);
        Affine {
            x_axis: narrow(self.x_axis),
            y_axis: narrow(self.y_axis),
            origin: narrow(moved(at, self.center)),
        }
    }
}

/// A text in a `Font` of `sgleam/font`.
pub struct FontText {
    spec: TextSpec,
    underline: bool,
}

impl FontText {
    /// The width and the height of the box around the text. sinteract
    /// measures, with the fonts that it embeds, so a text has the same size on
    /// every target. A size that cannot draw measures nothing.
    pub fn metrics(&self) -> (f64, f64) {
        match sinteract::text::measure(&self.spec) {
            Some(m) => (f64::from(m.width()), f64::from(m.height())),
            None => (0.0, 0.0),
        }
    }
}

/// The image of a `Bitmap`, so a frame draws the image with no decode.
#[derive(Clone)]
pub struct Loaded {
    image: Image,
    /// Whether the image is a PNG, the one format that the pixmap decodes.
    png: bool,
}

/// Two images are equal when their files are, as sinteract compares them.
impl PartialEq for Loaded {
    fn eq(&self, other: &Loaded) -> bool {
        self.image == other.image
    }
}

/// The width and the height of the image in `data_uri`, and its image, or
/// `None` when the data URI holds no image. An image larger than the limit of
/// sinteract shrinks, and the size stays the one of the original.
pub fn load_image(data_uri: &str) -> Option<(f64, f64, Loaded)> {
    let (image, head) = Image::fit_with_head(decode_data_uri(data_uri)?).ok()?;
    if head.width == 0 || head.height == 0 {
        return None;
    }
    let png = head.format == ImageFormat::Png;
    Some((
        f64::from(head.width),
        f64::from(head.height),
        Loaded { image, png },
    ))
}

/// The svg of `scene`.
pub fn to_svg(scene: &Scene) -> String {
    let prefix = format!("s{}-", NEXT_SVG.fetch_add(1, Ordering::Relaxed));
    let prefix = IdPrefix::new(&prefix).expect("a valid id prefix");
    let mut renderer = SvgRenderer::with_id_prefix(prefix).keep_image_formats();
    let Ok(svg) = renderer.render(scene);
    svg.to_owned()
}

/// `image` drawn on a canvas of `width` by `height`.
pub fn to_scene<R: ImageReader>(
    reader: &mut R,
    image: R::Image,
    width: f64,
    height: f64,
) -> Result<Scene, R::Error> {
    let mut scene = Scene::new(width as f32, height as f32);
    draw(leaves(reader, image)?, &mut scene);
    Ok(scene)
}

/// Images too large for a pixmap, which `same_pixels` can not compare.
#[derive(Debug)]
pub struct TooLarge;

impl std::fmt::Display for TooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the images are too large to compare by their pixels")
    }
}

/// `same_pixels` of `sgleam/image` returns `true` if the elements `a` and `b`,
/// which `leaves` gives, draw the same pixels on a canvas of `width` by
/// `height`, `false` otherwise. The pixmap draws a marker for an image that is
/// not a PNG, so the bitmaps of such images also have to show the same images
/// in the same order.
pub fn same_pixels(a: Vec<Run>, b: Vec<Run>, width: f64, height: f64) -> Result<bool, TooLarge> {
    if other_images(&a) != other_images(&b) {
        return Ok(false);
    }
    Ok(pixels(a, width, height)? == pixels(b, width, height)?)
}

/// The images of the bitmaps in `runs` that are not a PNG.
fn other_images(runs: &[Run]) -> Vec<&Image> {
    runs.iter()
        .flat_map(|(_, leaves)| leaves)
        .filter_map(|leaf| match leaf {
            Leaf::Bitmap { bitmap, png: false } => Some(&bitmap.image),
            _ => None,
        })
        .collect()
}

/// The pixels of `runs` on a canvas of `width` by `height`.
fn pixels(runs: Vec<Run>, width: f64, height: f64) -> Result<Vec<u8>, TooLarge> {
    let mut scene = Scene::new(width as f32, height as f32);
    draw(runs, &mut scene);
    match render_to_pixmap(&scene, 1.0) {
        Ok(pixmap) => Ok(pixmap.take()),
        Err(_) => Err(TooLarge),
    }
}

/// Puts `runs` into `scene`. A crop inside another becomes one clip of the
/// two boxes together, so no clip of the scene holds another, and the
/// nesting limit of sinteract drops nothing.
fn draw(runs: Vec<Run>, scene: &mut Scene) {
    for (region, leaves) in runs {
        let Some(region) = region else {
            leaves.into_iter().for_each(|leaf| leaf.add_to(scene));
            continue;
        };
        let Some((&(x, y), rest)) = region.split_first() else {
            continue;
        };
        let mut clip = ClipPath::builder(FillRule::default(), x as f32, y as f32);
        for &(x, y) in rest {
            clip = clip.line_to(x as f32, y as f32);
        }
        scene.clip(clip.build(), |inner| {
            leaves.into_iter().for_each(|leaf| leaf.add_to(inner));
        });
    }
}

/// The area that the crops around an element leave visible, as the corners
/// of a convex polygon. `None` is no crop, and no corners is an area with
/// nothing in it.
pub type Region = Option<Vec<(f64, f64)>>;

/// How far the nodes above an element move it, as the offsets of the
/// children of `Combination` and `Crop` say.
pub type Offset = (f64, f64);

/// Elements in a row that share a region.
pub type Run = (Region, Vec<Leaf>);

/// An element of the scene, before it goes into a clip.
pub enum Leaf {
    Path(Path),
    Text(Text),
    Bitmap { bitmap: Bitmap, png: bool },
}

impl Leaf {
    /// A box around the pixels that the leaf can mark, as the least x, the
    /// least y, the greatest x and the greatest y, or `None` for a text,
    /// whose glyphs may go past its box.
    fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        match self {
            Leaf::Path(path) => path_bounds(path),
            Leaf::Text(_) => None,
            Leaf::Bitmap { bitmap, .. } => enclose(corners(bitmap.transform)),
        }
    }

    fn add_to(self, scene: &mut Scene) {
        match self {
            Leaf::Path(path) => scene.add_path(path),
            Leaf::Text(text) => scene.add_text(text),
            Leaf::Bitmap { bitmap, .. } => scene.add_bitmap(bitmap),
        }
    }
}

/// The elements of `image`, in runs that share a region, in drawing order.
/// The nodes wait on a stack of their own, so a deep image does not overflow
/// the stack of the thread.
pub fn leaves<R: ImageReader>(reader: &mut R, image: R::Image) -> Result<Vec<Run>, R::Error> {
    let mut runs: Vec<Run> = Vec::new();
    let mut pending = vec![(image, (0.0, 0.0), Rc::new(None))];
    while let Some((image, at, region)) = pending.pop() {
        let leaf = match reader.node(image)? {
            Node::Path(shape) => shape.map(|shape| Leaf::Path(shape.at(at))),
            Node::Line { style, from, to } => line(&style, from, to, at).map(Leaf::Path),
            Node::Combination { a, a_at, b, b_at } => {
                // The stack gives back the last node first, and `a` draws
                // before `b`.
                pending.push((b, moved(at, b_at), region.clone()));
                pending.push((a, moved(at, a_at), region.clone()));
                None
            }
            Node::Crop {
                area,
                image,
                at: inner,
            } => {
                let inside = intersect(&region, &corners(area.affine(at)));
                pending.push((image, moved(at, inner), Rc::new(inside)));
                None
            }
            Node::Text { style, area, text } => text_leaf(&style, &area, text, at).map(Leaf::Text),
            Node::Bitmap { area, image } => image.map(|loaded| Leaf::Bitmap {
                bitmap: Bitmap {
                    image: loaded.image,
                    transform: area.affine(at),
                    sampling: Sampling::Smooth,
                },
                png: loaded.png,
            }),
        };
        let Some(leaf) = leaf else {
            continue;
        };
        let region = match region.as_ref() {
            Some(corners) if corners.is_empty() => continue,
            // A clip around each tile of a grid makes a scene with a clip
            // for each tile, and a clip that cuts no pixel draws the same.
            Some(corners) if leaf.bounds().is_some_and(|b| covers(corners, b)) => &None,
            region => region,
        };
        match runs.last_mut() {
            Some((last, leaves)) if last == region => leaves.push(leaf),
            _ => runs.push((region.clone(), vec![leaf])),
        }
    }
    Ok(runs)
}

/// `at` moved by the point `by`.
fn moved(at: Offset, by: (f64, f64)) -> Offset {
    (at.0 + by.0, at.1 + by.1)
}

/// `v`, or 0 when it is within [`FP_EPSILON`] of 0. A sine or a cosine leaves
/// a residue near 0 that differs from one libm to another, and the svg would
/// write the residue in full. A reader passes every coordinate through here.
fn coordinate(v: f64) -> f64 {
    if v.abs() < FP_EPSILON { 0.0 } else { v }
}

/// The corners of the box of `m`, in the convention of
/// [`ClipPath::from_transform`].
fn corners(m: Affine) -> [(f64, f64); 4] {
    let wide = |(x, y): (f32, f32)| (f64::from(x), f64::from(y));
    let ((a, b), (c, d), (e, f)) = (wide(m.x_axis), wide(m.y_axis), wide(m.origin));
    [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
        .map(|(u, v)| (a * u + c * v + e, b * u + d * v + f))
}

/// How far a point may be outside a box and still count as inside, so a box
/// that matches the region up to rounding does not cut it.
const INSIDE_TOLERANCE: f64 = 1.0e-3;

/// The part of `region` inside the box with `corners`. A box with no area, or
/// one that is not finite, leaves nothing.
fn intersect(region: &Region, corners: &[(f64, f64); 4]) -> Region {
    let finite = corners.iter().all(|&(x, y)| x.is_finite() && y.is_finite());
    let area = cross(corners[0], corners[1], corners[2]);
    if !finite || area == 0.0 {
        return Some(Vec::new());
    }
    // The sign makes the distance to an edge positive inside the box,
    // whichever way its corners turn.
    let sign = area.signum();
    let edges = || {
        corners
            .iter()
            .copied()
            .zip(corners.iter().copied().cycle().skip(1))
    };
    let distance = |(p, q): ((f64, f64), (f64, f64)), r: (f64, f64)| {
        sign * cross(p, q, r) / (q.0 - p.0).hypot(q.1 - p.1)
    };
    let Some(region) = region else {
        return Some(corners.to_vec());
    };
    let contains = |r: (f64, f64)| edges().all(|e| distance(e, r) >= -INSIDE_TOLERANCE);
    if region.iter().all(|&r| contains(r)) {
        return Some(region.clone());
    }
    // Sutherland-Hodgman. The box is convex, so each of its edges cuts away
    // what lies outside it.
    let mut out = region.clone();
    for edge in edges() {
        let points = std::mem::take(&mut out);
        let sides = points
            .iter()
            .copied()
            .zip(points.iter().copied().cycle().skip(1));
        for (p, q) in sides {
            let (dp, dq) = (distance(edge, p), distance(edge, q));
            if dp >= 0.0 {
                out.push(p);
            }
            if (dp >= 0.0) != (dq >= 0.0) {
                let t = dp / (dp - dq);
                out.push((p.0 + t * (q.0 - p.0), p.1 + t * (q.1 - p.1)));
            }
        }
        // A corner on the edge comes back as itself and as the point where
        // the edge cuts the side.
        let same = |p: (f64, f64), q: (f64, f64)| (p.0 - q.0).hypot(p.1 - q.1) < INSIDE_TOLERANCE;
        out.dedup_by(|p, q| same(*p, *q));
        while let [first, .., last] = out[..]
            && same(first, last)
        {
            out.pop();
        }
    }
    if out.len() < 3 {
        out.clear();
    }
    Some(out)
}

/// The box around the points of `path`, with room for its stroke. A cubic
/// stays inside its control points, and so does a quad.
fn path_bounds(path: &Path) -> Option<(f64, f64, f64, f64)> {
    let points = path.segments().flat_map(|segment| match segment {
        // A point twice in the array leaves the box the same.
        Segment::Move { x, y } | Segment::Line { x, y } => [(x, y); 3],
        Segment::Quad { cx, cy, x, y } => [(cx, cy), (x, y), (x, y)],
        Segment::Cubic {
            c1x,
            c1y,
            c2x,
            c2y,
            x,
            y,
        } => [(c1x, c1y), (c2x, c2y), (x, y)],
    });
    let (x0, y0, x1, y1) = enclose(points.map(|(x, y)| (f64::from(x), f64::from(y))))?;
    let Some(stroke) = path.style.stroke() else {
        return Some((x0, y0, x1, y1));
    };
    let half = f64::from(stroke.width.get()) / 2.0;
    // A miter goes up to the limit times the half width past the corner, and
    // a square cap goes along the diagonal of the half width.
    let join = match stroke.join {
        LineJoin::Miter(limit) => f64::from(limit.get()),
        _ => 1.0,
    };
    let cap = match stroke.cap {
        LineCap::Square => std::f64::consts::SQRT_2,
        _ => 1.0,
    };
    let pad = half * join.max(cap);
    Some((x0 - pad, y0 - pad, x1 + pad, y1 + pad))
}

/// The box around `points`, or `None` when there is no point or one is not
/// finite.
fn enclose(points: impl IntoIterator<Item = (f64, f64)>) -> Option<(f64, f64, f64, f64)> {
    let mut points = points.into_iter().peekable();
    points.peek()?;
    let mut b = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for (x, y) in points {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
    }
    Some(b)
}

/// Returns `true` if the convex polygon of `corners` covers every pixel that
/// meets the box `b`, `false` otherwise. A clip leaves such a pixel whole, so
/// it changes nothing inside the box.
fn covers(corners: &[(f64, f64)], b: (f64, f64, f64, f64)) -> bool {
    let (x0, y0, x1, y1) = (b.0.floor(), b.1.floor(), b.2.ceil(), b.3.ceil());
    let edges = || {
        corners
            .iter()
            .copied()
            .zip(corners.iter().copied().cycle().skip(1))
    };
    let area: f64 = edges().map(|(p, q)| p.0 * q.1 - q.0 * p.1).sum();
    if area == 0.0 {
        return false;
    }
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        .into_iter()
        .all(|r| edges().all(|(p, q)| area.signum() * cross(p, q, r) >= 0.0))
}

/// Twice the signed area of the triangle `p`, `q`, `r`.
fn cross(p: (f64, f64), q: (f64, f64), r: (f64, f64)) -> f64 {
    (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
}

/// A `Path` in the coordinates of the image, before a place moves it.
pub struct Shape {
    style: PathStyle,
    aligned: bool,
    start: (f64, f64),
    commands: Vec<Command>,
}

#[derive(Clone, Copy)]
pub enum Command {
    Move((f64, f64)),
    Line((f64, f64)),
    Quad((f64, f64), (f64, f64)),
    Cubic((f64, f64), (f64, f64), (f64, f64)),
    Arc {
        rx: f64,
        ry: f64,
        rotation: f64,
        large_arc: bool,
        sweep: bool,
        end: (f64, f64),
    },
}

impl Shape {
    /// The shape of a `Path`, or `None` when it draws nothing: its style marks
    /// nothing, or its commands do not start with a move, which svg does not
    /// draw either.
    fn new(style: &Style, commands: Vec<Command>, closed: bool) -> Option<Shape> {
        let mut commands = commands.into_iter();
        let Some(Command::Move(start)) = commands.next() else {
            return None;
        };
        Some(Shape {
            style: style.path_style(closed)?,
            aligned: style.aligned(),
            start,
            commands: commands.collect(),
        })
    }

    /// The path of the shape moved by `at`.
    fn at(&self, at: Offset) -> Path {
        let p = |(x, y): (f64, f64)| {
            (
                snap(self.aligned, x + at.0) as f32,
                snap(self.aligned, y + at.1) as f32,
            )
        };
        let (x, y) = p(self.start);
        let mut builder = Path::builder(self.style.clone(), x, y);
        for command in &self.commands {
            builder = match *command {
                Command::Move(end) => {
                    let (x, y) = p(end);
                    builder.move_to(x, y)
                }
                Command::Line(end) => {
                    let (x, y) = p(end);
                    builder.line_to(x, y)
                }
                Command::Quad(control, end) => {
                    let (cx, cy) = p(control);
                    let (x, y) = p(end);
                    builder.quad_to(cx, cy, x, y)
                }
                Command::Cubic(c1, c2, end) => {
                    let (c1x, c1y) = p(c1);
                    let (c2x, c2y) = p(c2);
                    let (x, y) = p(end);
                    builder.cubic_to(c1x, c1y, c2x, c2y, x, y)
                }
                Command::Arc {
                    rx,
                    ry,
                    rotation,
                    large_arc,
                    sweep,
                    end,
                } => {
                    let (x, y) = p(end);
                    let size = if large_arc {
                        ArcSize::Large
                    } else {
                        ArcSize::Small
                    };
                    let sweep = if sweep {
                        Sweep::Clockwise
                    } else {
                        Sweep::Counterclockwise
                    };
                    builder.arc_to(rx as f32, ry as f32, rotation as f32, size, sweep, x, y)
                }
            };
        }
        builder.build()
    }
}

/// The path of a `Line`, from one end to the other, or `None` when its style
/// marks nothing.
fn line(style: &Style, from: (f64, f64), to: (f64, f64), at: Offset) -> Option<Path> {
    let aligned = style.aligned();
    let p = |point: (f64, f64)| {
        let (x, y) = moved(at, point);
        (snap(aligned, x) as f32, snap(aligned, y) as f32)
    };
    let (x, y) = p(from);
    let (to_x, to_y) = p(to);
    let style = style.path_style(false)?;
    Some(Path::builder(style, x, y).line_to(to_x, to_y).build())
}

/// The text of a `Text`, or `None` when it draws nothing.
fn text_leaf(style: &Style, area: &ImageBox, text: FontText, at: Offset) -> Option<Text> {
    let style = style.path_style(false)?;
    let FontText { spec, underline } = text;
    let mut text = spec.fit_transform(area.affine(at), TextStyle::from(style))?;
    text.underline = underline;
    Some(text)
}

/// A coordinate of a path. A thin outline on a half pixel covers one row of
/// pixels, and on a whole pixel it blurs over two, so an aligned style puts
/// the point on the center of its pixel. The epsilon takes
/// 9.999999999999998 as 10.
fn snap(aligned: bool, v: f64) -> f64 {
    if aligned {
        (v + FP_EPSILON).floor() + 0.5
    } else {
        v
    }
}

/// `path_box` of `sgleam/image` gives the box around the path of
/// `commands` as the least x, the least y, the greatest x and the greatest y.
/// An arc counts as the cubics that sinteract draws for it.
pub fn path_box(commands: &[Command]) -> (f64, f64, f64, f64) {
    let mut path = BezPath::new();
    for &cmd in commands {
        let (Command::Move(end)
        | Command::Line(end)
        | Command::Quad(_, end)
        | Command::Cubic(_, _, end)
        | Command::Arc { end, .. }) = cmd;
        let end = Point::from(end);
        // The first command, a move, starts the path.
        let Some(from) = path.elements().last().and_then(|el| el.end_point()) else {
            path.move_to(end);
            continue;
        };
        match cmd {
            Command::Move(_) => path.move_to(end),
            Command::Line(_) => path.line_to(end),
            Command::Quad(control, _) => path.quad_to(Point::from(control), end),
            Command::Cubic(c1, c2, _) => path.curve_to(Point::from(c1), Point::from(c2), end),
            Command::Arc {
                rx,
                ry,
                rotation,
                large_arc,
                sweep,
                ..
            } => {
                let arc = SvgArc {
                    from,
                    to: end,
                    radii: Vec2::new(rx, ry),
                    x_rotation: rotation.to_radians(),
                    large_arc,
                    sweep,
                };
                match kurbo::Arc::from_svg_arc(&arc) {
                    Some(arc) => {
                        let tolerance = arc_tolerance(arc.radii.x.max(arc.radii.y));
                        path.extend(arc.append_iter(tolerance));
                    }
                    None => path.line_to(end),
                }
            }
        }
    }
    // A move adds its point even when no segment leaves it.
    let mut points = path.elements().iter().filter_map(|el| el.end_point());
    let Some(first) = points.next() else {
        return (0.0, 0.0, 0.0, 0.0);
    };
    let rect = points.fold(Rect::from_points(first, first), |rect, p| rect.union_pt(p));
    let rect = path
        .segments()
        .fold(rect, |rect, seg| rect.union(seg.bounding_box()));
    (rect.x0, rect.y0, rect.x1, rect.y1)
}

/// The tolerance that sinteract takes to turn an arc of `radius` into
/// cubics. It grows with the radius, so one turn takes at most 64 cubics.
fn arc_tolerance(radius: f64) -> f64 {
    0.1f64.max(1.1163 * radius / 64f64.powi(6))
}

/// A `Style` of `sgleam/style`, with a default for each attribute left out.
pub struct Style {
    fill: Option<Color>,
    fill_opacity: f32,
    fill_rule: FillRule,
    stroke: Option<Color>,
    stroke_width: Option<f32>,
    stroke_opacity: f32,
    dash: Option<Vec<f32>>,
    line_cap: Option<LineCap>,
    line_join: Option<LineJoin>,
}

impl Style {
    /// Returns `true` if the path draws a thin outline on half pixels, `false`
    /// otherwise. A width of 1 is the width an outline has by default, so it
    /// draws the same, and a fill that paints nothing counts as no fill.
    fn aligned(&self) -> bool {
        self.stroke
            .is_some_and(|c| paint(c, self.stroke_opacity).is_some())
            && self
                .fill
                .is_none_or(|c| paint(c, self.fill_opacity).is_none())
            && self.stroke_width.is_none_or(|w| w == 1.0)
    }

    /// The style of a path, with every sub-path closed when `closed` is
    /// `true`, or `None` when the path marks nothing.
    fn path_style(&self, closed: bool) -> Option<PathStyle> {
        let outline = self.stroke.is_some();
        // A shape with no fill is black, as in svg, and an outline is not
        // filled.
        let fill = match self.fill {
            Some(c) => Some(c),
            None if outline => None,
            None => Some(Color {
                r: 0,
                g: 0,
                b: 0,
                a: 1.0,
            }),
        };
        let fill = fill
            .and_then(|c| paint(c, self.fill_opacity))
            .map(|paint| PathFill {
                paint,
                rule: self.fill_rule,
            });
        let stroke = self.stroke.and_then(|c| {
            Some(PathStroke {
                paint: paint(c, self.stroke_opacity)?,
                width: StrokeWidth::new(self.stroke_width.unwrap_or(1.0))?,
                cap: self.line_cap.unwrap_or(LineCap::Round),
                // An outline with no join of its own gets a limit of 10.
                join: self
                    .line_join
                    .unwrap_or(LineJoin::miter(10.0).unwrap_or_default()),
                dash: self.dash.as_ref().and_then(|a| Dash::new(a.clone(), 0.0)),
                closed,
            })
        });
        PathStyle::new(fill, stroke)
    }
}

/// A `Color` of `sgleam/color`, with the alpha as a fraction from 0 to 1.
#[derive(Clone, Copy, Default)]
struct Color {
    r: u8,
    g: u8,
    b: u8,
    a: f32,
}

/// The color with its alpha times `opacity`, rounded once to the byte of the
/// scene, or `None` when the color is transparent.
fn paint(c: Color, opacity: f32) -> Option<Paint> {
    let a = (c.a * opacity).clamp(0.0, 1.0) * 255.0;
    Paint::solid(Rgba {
        r: c.r,
        g: c.g,
        b: c.b,
        a: a.round() as u8,
    })
}
