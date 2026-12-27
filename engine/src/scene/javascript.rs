//! Reads an `Image` of `sgleam/image` from the value of the compiled
//! JavaScript, for the functions that the library calls.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::rc::Rc;

use rquickjs::atom::PredefinedAtom;
use rquickjs::class::{JsClass, Readable, Trace, Tracer};
use rquickjs::function::This;
use rquickjs::{
    Class, Constructor, Ctx, Exception, FromJs, Function, JsLifetime, Object, Result, Value,
    convert::List,
};
use sinteract::scene::{FillRule, FontStyle, LineCap, LineJoin, Scene, TextSpec, Weight};

use super::{
    Color, Command, FontText, ImageBox, ImageReader, Loaded, Node, Shape, Style, coordinate, leaves,
};
use crate::host::Host;
use crate::quickjs::throw_host_error;

/// The svg of `image` on a canvas of `width` by `height`.
pub fn to_svg(image: Object<'_>, width: f64, height: f64) -> Result<String> {
    Ok(super::to_svg(&to_scene(image, width, height)?))
}

/// Prints `image` in the terminal on a canvas of `width` by `height`.
/// Returns `true` if the image went out, `false` otherwise, and then the repl
/// prints the word `Image`.
#[cfg(not(target_arch = "wasm32"))]
pub fn print_image(host: &Host, image: Object<'_>, width: f64, height: f64) -> Result<bool> {
    Ok(host.print_scene(&to_scene(image, width, height)?))
}

/// Shows `image` as a frame of a world, on a canvas of `width` by `height`.
/// Returns `true` if the display of the world is open, `false` otherwise, and
/// then the world prints the word `Image`. A display that fails to open
/// throws its error.
pub fn show_image(host: &Host, image: Object<'_>, width: f64, height: f64) -> Result<bool> {
    let ctx = image.ctx().clone();
    host.show_scene(to_scene(image, width, height)?)
        .map_err(|error| throw_host_error(&ctx, &error))
}

/// Keeps `image` as the next frame of one player of a multiplayer world. A
/// display that fails to open throws its error.
pub fn show_player_image(
    host: &Host,
    player: u32,
    image: Object<'_>,
    width: f64,
    height: f64,
) -> Result<bool> {
    let ctx = image.ctx().clone();
    host.show_player_scene(player, to_scene(image, width, height)?)
        .map_err(|error| throw_host_error(&ctx, &error))
}

/// `image` drawn on a canvas of `width` by `height`.
fn to_scene(image: Object<'_>, width: f64, height: f64) -> Result<Scene> {
    super::to_scene(&mut Reader::default(), image, width, height)
}

/// `same_pixels` of `sgleam/image`, as [`super::same_pixels`] says.
pub fn same_pixels<'js>(
    ctx: Ctx<'js>,
    a: Object<'js>,
    b: Object<'js>,
    width: f64,
    height: f64,
) -> Result<bool> {
    let a = leaves(&mut Reader::default(), a)?;
    let b = leaves(&mut Reader::default(), b)?;
    super::same_pixels(a, b, width, height)
        .map_err(|error| Exception::throw_range(&ctx, &error.to_string()))
}

/// Reads the nodes from their JavaScript objects.
#[derive(Default)]
struct Reader<'js> {
    /// A program often places one shape in many places, so each `Path` is
    /// read from JavaScript once.
    shapes: HashMap<Value<'js>, Option<Rc<Shape>>>,
}

impl<'js> ImageReader for Reader<'js> {
    type Image = Object<'js>;
    type Error = rquickjs::Error;

    fn node(&mut self, image: Object<'js>) -> Result<Node<Object<'js>>> {
        Ok(match class(&image)?.as_str() {
            "Path" => Node::Path(match self.shapes.entry(image.as_value().clone()) {
                Entry::Occupied(entry) => entry.get().clone(),
                Entry::Vacant(entry) => entry.insert(shape(&image)?.map(Rc::new)).clone(),
            }),
            "Line" => Node::Line {
                style: style(&image.get("style")?)?,
                from: point(&image.get("from")?)?,
                to: point(&image.get("to")?)?,
            },
            "Combination" => Node::Combination {
                a: image.get("a")?,
                a_at: point(&image.get("a_at")?)?,
                b: image.get("b")?,
                b_at: point(&image.get("b_at")?)?,
            },
            "Crop" => Node::Crop {
                area: image_box(&image.get("box")?)?,
                image: image.get("image")?,
                at: point(&image.get("at")?)?,
            },
            "Text" => Node::Text {
                style: style(&image.get("style")?)?,
                area: image_box(&image.get("box")?)?,
                text: font_text(image.get("text")?, &image.get("font")?)?,
            },
            "Bitmap" => {
                let loaded: Option<Class<LoadedClass>> = image.get("image")?;
                Node::Bitmap {
                    area: image_box(&image.get("box")?)?,
                    image: loaded.map(|loaded| loaded.borrow().0.clone()),
                }
            }
            other => return Err(type_error(image.ctx(), &format!("cannot draw a {other}"))),
        })
    }
}

/// The class of a `Loaded`. The garbage collector of JavaScript frees the
/// image with the last bitmap that holds it.
pub struct LoadedClass(Loaded);

unsafe impl<'js> JsLifetime<'js> for LoadedClass {
    type Changed<'to> = LoadedClass;
}

impl<'js> Trace<'js> for LoadedClass {
    fn trace<'a>(&self, _tracer: Tracer<'a, 'js>) {}
}

impl<'js> JsClass<'js> for LoadedClass {
    const NAME: &'static str = "Loaded";

    type Mutable = Readable;

    /// The prototype has the `equals` that the `==` of Gleam calls. Two
    /// images are equal when their files are, as sinteract compares them.
    /// Without it, `==` would find no field to compare and take any two
    /// bitmaps as equal.
    fn prototype(ctx: &Ctx<'js>) -> Result<Option<Object<'js>>> {
        let proto = Object::new(ctx.clone())?;
        let equals = |this: This<Class<'js, LoadedClass>>, other: Value<'js>| {
            other
                .as_object()
                .and_then(Class::<LoadedClass>::from_object)
                .is_some_and(|other| this.borrow().0 == other.borrow().0)
        };
        proto.set("equals", Function::new(ctx.clone(), equals)?)?;
        Ok(Some(proto))
    }

    fn constructor(_ctx: &Ctx<'js>) -> Result<Option<Constructor<'js>>> {
        Ok(None)
    }
}

/// The width and the height of an image, and the image.
type Sized<'js> = List<(f64, f64, Class<'js, LoadedClass>)>;

/// `system.load_image`, as [`super::load_image`] says.
pub fn load_image<'js>(ctx: Ctx<'js>, data_uri: String) -> Result<Option<Sized<'js>>> {
    let Some((width, height, loaded)) = super::load_image(&data_uri) else {
        return Ok(None);
    };
    let loaded = Class::instance(ctx, LoadedClass(loaded))?;
    Ok(Some(List((width, height, loaded))))
}

/// The shape of a `Path`, or `None` when it draws nothing.
fn shape(image: &Object) -> Result<Option<Shape>> {
    let style = style(&image.get("style")?)?;
    let commands = commands(image.get("commands")?)?;
    Ok(Shape::new(&style, commands, image.get("closed")?))
}

/// A `Pointf`.
fn point(p: &Object) -> Result<(f64, f64)> {
    Ok((float(p, "x")?, float(p, "y")?))
}

/// A `Box`.
fn image_box(b: &Object) -> Result<ImageBox> {
    Ok(ImageBox {
        center: point(&b.get("center")?)?,
        x_axis: point(&b.get("x_axis")?)?,
        y_axis: point(&b.get("y_axis")?)?,
    })
}

/// The commands of a list of `PathCmd`.
fn commands(commands: Object) -> Result<Vec<Command>> {
    list::<Object>(commands)?.iter().map(command).collect()
}

/// The command of `cmd`.
fn command(cmd: &Object) -> Result<Command> {
    let at = |name: &str| point(&cmd.get(name)?);
    Ok(match class(cmd)?.as_str() {
        "MoveTo" => Command::Move(at("0")?),
        "LineTo" => Command::Line(at("0")?),
        "QuadTo" => Command::Quad(at("control")?, at("end")?),
        "CubicTo" => Command::Cubic(at("c1")?, at("c2")?, at("end")?),
        "ArcTo" => Command::Arc {
            rx: float(cmd, "rx")?,
            ry: float(cmd, "ry")?,
            rotation: float(cmd, "rotation")?,
            large_arc: cmd.get("large_arc")?,
            sweep: cmd.get("sweep")?,
            end: at("end")?,
        },
        other => return Err(type_error(cmd.ctx(), &format!("cannot draw a {other}"))),
    })
}

/// `path_box` of `sgleam/image`, as [`super::path_box`] says.
pub fn path_box(path: Object<'_>) -> Result<List<(f64, f64, f64, f64)>> {
    Ok(List(super::path_box(&commands(path)?)))
}

/// `system.text_metrics` gives the width and the height of the box around
/// `text` in `font`, a `Font` of `sgleam/font`.
pub fn text_metrics(text: String, font: Object<'_>) -> Result<List<(f64, f64)>> {
    Ok(List(font_text(text, &font)?.metrics()))
}

/// The `text` in `font`, a `Font` of `sgleam/font`.
fn font_text(text: String, font: &Object) -> Result<FontText> {
    let spec = TextSpec {
        size: font.get::<_, f64>("size")? as f32,
        family: font.get::<_, String>("family")?.into(),
        weight: match class(&font.get("font_weight")?)?.as_str() {
            "Light" => Weight::LIGHT,
            "Bold" => Weight::BOLD,
            _ => Weight::REGULAR,
        },
        font_style: match class(&font.get("font_style")?)?.as_str() {
            "Italic" => FontStyle::Italic,
            "Slant" => FontStyle::Oblique,
            _ => FontStyle::Normal,
        },
        text,
    };
    Ok(FontText {
        spec,
        underline: font.get("underline")?,
    })
}

/// Reads `style`, a `Style` of `sgleam/style`.
fn style(style: &Object) -> Result<Style> {
    let bad = |field: &str, other: &str| {
        type_error(
            style.ctx(),
            &format!("the {field} of a style cannot be a {other}"),
        )
    };
    let color_at = |name| -> Result<Option<Color>> {
        some::<Object>(style, name)?.map(|c| color(&c)).transpose()
    };
    let dash = match some::<Object>(style, "stroke_dash_array")? {
        Some(values) => {
            let values: Vec<Value> = list(values)?;
            Some(values.iter().map(|v| number(v) as f32).collect())
        }
        None => None,
    };
    Ok(Style {
        fill: color_at("fill")?,
        fill_opacity: some::<f64>(style, "fill_opacity")?.map_or(1.0, |v| v as f32),
        fill_rule: match some::<Object>(style, "fill_rule")? {
            None => FillRule::NonZero,
            Some(rule) => match class(&rule)?.as_str() {
                "NonZero" => FillRule::NonZero,
                "EvenOdd" => FillRule::EvenOdd,
                other => return Err(bad("fill_rule", other)),
            },
        },
        stroke: color_at("stroke")?,
        stroke_width: some::<f64>(style, "stroke_width")?.map(|v| v as f32),
        stroke_opacity: some::<f64>(style, "stroke_opacity")?.map_or(1.0, |v| v as f32),
        dash,
        line_cap: match some::<Object>(style, "stroke_linecap")? {
            None => None,
            Some(cap) => Some(match class(&cap)?.as_str() {
                "CapButt" => LineCap::Butt,
                "CapRound" => LineCap::Round,
                "CapSquare" => LineCap::Square,
                other => return Err(bad("stroke_linecap", other)),
            }),
        },
        line_join: match some::<Object>(style, "stroke_linejoin")? {
            None => None,
            Some(join) => Some(match class(&join)?.as_str() {
                "JoinBevel" => LineJoin::Bevel,
                "JoinMiter" => LineJoin::default(),
                "JoinRound" => LineJoin::Round,
                other => return Err(bad("stroke_linejoin", other)),
            }),
        },
    })
}

/// A `Color` of `sgleam/color`. `None` has no alpha.
fn color(c: &Object) -> Result<Color> {
    if class(c)? == "None" {
        return Ok(Color::default());
    }
    let channel = |name: &str| -> Result<u8> { Ok(number(&c.get(name)?).clamp(0.0, 255.0) as u8) };
    Ok(Color {
        r: channel("0")?,
        g: channel("1")?,
        b: channel("2")?,
        a: c.get::<_, f64>("3")? as f32,
    })
}

/// The name of the constructor of `value`, which is the name of its variant.
fn class(value: &Object) -> Result<String> {
    value
        .get::<_, Object>(PredefinedAtom::Constructor)?
        .get(PredefinedAtom::Name)
}

/// The value in the `Option` of `gleam/option` at `obj.name`.
fn some<'js, T: FromJs<'js>>(obj: &Object<'js>, name: &str) -> Result<Option<T>> {
    let option: Object = obj.get(name)?;
    if class(&option)? == "Some" {
        Ok(Some(option.get("0")?))
    } else {
        Ok(None)
    }
}

/// The elements of a Gleam list.
fn list<'js, T: FromJs<'js>>(mut list: Object<'js>) -> Result<Vec<T>> {
    let mut items = Vec::new();
    while class(&list)? == "NonEmpty" {
        items.push(list.get("head")?);
        list = list.get("tail")?;
    }
    Ok(items)
}

/// The coordinate at `obj.name`.
fn float(obj: &Object, name: &str) -> Result<f64> {
    Ok(coordinate(obj.get(name)?))
}

/// A number, which an `Int` is too, as a `BigInt` when the program runs with
/// big integers. Anything else is 0.
fn number(v: &Value) -> f64 {
    if let Some(n) = v.as_number() {
        n
    } else if let Some(n) = v.as_big_int() {
        n.clone().to_i64().map_or(0.0, |n| n as f64)
    } else {
        0.0
    }
}

fn type_error(ctx: &Ctx, message: &str) -> rquickjs::Error {
    Exception::throw_type(ctx, message)
}
