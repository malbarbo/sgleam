//! Reads an `Image` of `sgleam/image` from the bytes that a program on the
//! WebAssembly target writes.
//!
//! The nodes are in drawing order, each one before the images inside it. An
//! image that a program places twice is there twice, as it draws twice, and
//! Gleam does not tell that the two are the same value. The numbers are big
//! endian, a `float` is an `f64`, a `count` is a `u32`, and every other field
//! with no type is a byte.
//!
//! | What | Bytes |
//! |---|---|
//! | `Path` | 0, closed, style, commands |
//! | `Line` | 1, point `from`, point `to`, style |
//! | `Combination` | 2, point `a_at`, point `b_at`, image `a`, image `b` |
//! | `Crop` | 3, point `at`, box, image |
//! | `Text` | 4, box, style, text |
//! | `Bitmap` | 5, box, number of the image (`count`) |
//! | point | float `x`, float `y` |
//! | box | point `center`, point `x_axis`, point `y_axis` |
//! | commands | each command, then 0 |
//! | `MoveTo` | 1, point |
//! | `LineTo` | 2, point |
//! | `QuadTo` | 3, points `control` and `end` |
//! | `CubicTo` | 4, points `c1`, `c2` and `end` |
//! | `ArcTo` | 5, floats `rx`, `ry` and `rotation`, large arc, sweep, point `end` |
//! | style | the options of the fields of `Style`, in the order of the type |
//! | option | 0, or 1 and the value |
//! | color | 0 for `None`, or 1, red, green, blue, float alpha |
//! | fill rule | 0 `NonZero`, 1 `EvenOdd` |
//! | line cap | 0 `CapButt`, 1 `CapRound`, 2 `CapSquare` |
//! | line join | 0 `JoinBevel`, 1 `JoinMiter`, 2 `JoinRound` |
//! | dashes | `count`, then the floats |
//! | text | string, string `family`, float `size`, font style, weight, underline |
//! | string | `count` of the bytes, then the UTF-8 bytes |
//! | font style | 0 `Normal`, 1 `Italic`, 2 `Slant` |
//! | weight | 0 `Light`, 1 `Regular`, 2 `Bold` |

use std::rc::Rc;

use sinteract::scene::{FillRule, FontStyle, LineCap, LineJoin, TextSpec, Weight};

use super::{
    Color, Command, FontText, ImageBox, ImageReader, Loaded, Node, Shape, Style, coordinate,
};

/// The bytes are not the ones of an image. The library of sgleam writes them,
/// so it is a bug.
#[derive(Debug, PartialEq, Eq)]
pub struct Malformed;

type Result<T> = std::result::Result<T, Malformed>;

/// The bytes that are left to read.
pub struct Encoded<'a> {
    bytes: &'a [u8],
    /// The images of the bitmaps, by their numbers.
    images: &'a [Loaded],
}

impl ImageReader for Encoded<'_> {
    /// The next image to read is the one that `leaves` asks for.
    type Image = ();
    type Error = Malformed;

    fn node(&mut self, (): ()) -> Result<Node<()>> {
        Ok(match self.byte()? {
            0 => {
                let closed = self.bool()?;
                let style = self.style()?;
                let commands = self.commands()?;
                Node::Path(Shape::new(&style, commands, closed).map(Rc::new))
            }
            1 => Node::Line {
                from: self.point()?,
                to: self.point()?,
                style: self.style()?,
            },
            2 => Node::Combination {
                a_at: self.point()?,
                b_at: self.point()?,
                a: (),
                b: (),
            },
            3 => Node::Crop {
                at: self.point()?,
                area: self.image_box()?,
                image: (),
            },
            4 => Node::Text {
                area: self.image_box()?,
                style: self.style()?,
                text: self.text()?,
            },
            5 => Node::Bitmap {
                area: self.image_box()?,
                image: {
                    let number = self.count()?;
                    Some(self.images.get(number).ok_or(Malformed)?.clone())
                },
            },
            _ => return Err(Malformed),
        })
    }
}

impl<'a> Encoded<'a> {
    /// What `read` reads from `bytes`, which have nothing after it.
    pub fn read_all<T>(
        bytes: &'a [u8],
        images: &'a [Loaded],
        read: impl FnOnce(&mut Encoded<'a>) -> Result<T>,
    ) -> Result<T> {
        let mut encoded = Encoded { bytes, images };
        let value = read(&mut encoded)?;
        if encoded.bytes.is_empty() {
            Ok(value)
        } else {
            Err(Malformed)
        }
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.bytes.split_at_checked(size).ok_or(Malformed)?;
        self.bytes = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (taken, rest) = self.bytes.split_first_chunk().ok_or(Malformed)?;
        self.bytes = rest;
        Ok(*taken)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    fn bool(&mut self) -> Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Malformed),
        }
    }

    fn count(&mut self) -> Result<usize> {
        Ok(u32::from_be_bytes(self.array()?) as usize)
    }

    fn float(&mut self) -> Result<f64> {
        Ok(f64::from_be_bytes(self.array()?))
    }

    fn string(&mut self) -> Result<&'a str> {
        let size = self.count()?;
        std::str::from_utf8(self.take(size)?).map_err(|_| Malformed)
    }

    fn option<T>(&mut self, value: impl FnOnce(&mut Self) -> Result<T>) -> Result<Option<T>> {
        self.bool()?.then(|| value(self)).transpose()
    }

    /// The value of `values` that the next byte numbers.
    fn one_of<T: Copy>(&mut self, values: &[T]) -> Result<T> {
        values
            .get(usize::from(self.byte()?))
            .copied()
            .ok_or(Malformed)
    }

    fn point(&mut self) -> Result<(f64, f64)> {
        Ok((coordinate(self.float()?), coordinate(self.float()?)))
    }

    fn image_box(&mut self) -> Result<ImageBox> {
        Ok(ImageBox {
            center: self.point()?,
            x_axis: self.point()?,
            y_axis: self.point()?,
        })
    }

    /// The commands of a path.
    pub fn commands(&mut self) -> Result<Vec<Command>> {
        let mut commands = Vec::new();
        loop {
            commands.push(match self.byte()? {
                0 => return Ok(commands),
                1 => Command::Move(self.point()?),
                2 => Command::Line(self.point()?),
                3 => Command::Quad(self.point()?, self.point()?),
                4 => Command::Cubic(self.point()?, self.point()?, self.point()?),
                5 => Command::Arc {
                    rx: coordinate(self.float()?),
                    ry: coordinate(self.float()?),
                    rotation: coordinate(self.float()?),
                    large_arc: self.bool()?,
                    sweep: self.bool()?,
                    end: self.point()?,
                },
                _ => return Err(Malformed),
            });
        }
    }

    fn style(&mut self) -> Result<Style> {
        Ok(Style {
            fill: self.option(Self::color)?,
            fill_opacity: self.option(Self::float)?.map_or(1.0, |v| v as f32),
            fill_rule: self
                .option(|s| s.one_of(&[FillRule::NonZero, FillRule::EvenOdd]))?
                .unwrap_or(FillRule::NonZero),
            stroke: self.option(Self::color)?,
            line_cap: self
                .option(|s| s.one_of(&[LineCap::Butt, LineCap::Round, LineCap::Square]))?,
            line_join: self
                .option(|s| s.one_of(&[LineJoin::Bevel, LineJoin::default(), LineJoin::Round]))?,
            stroke_width: self.option(Self::float)?.map(|v| v as f32),
            stroke_opacity: self.option(Self::float)?.map_or(1.0, |v| v as f32),
            dash: self.option(|s| {
                let count = s.count()?;
                (0..count).map(|_| Ok(s.float()? as f32)).collect()
            })?,
        })
    }

    fn color(&mut self) -> Result<Color> {
        if !self.bool()? {
            return Ok(Color::default());
        }
        Ok(Color {
            r: self.byte()?,
            g: self.byte()?,
            b: self.byte()?,
            a: self.float()? as f32,
        })
    }

    /// A text and its font.
    pub fn text(&mut self) -> Result<FontText> {
        let spec = TextSpec {
            text: self.string()?.into(),
            family: self.string()?.to_string().into(),
            size: self.float()? as f32,
            font_style: self.one_of(&[FontStyle::Normal, FontStyle::Italic, FontStyle::Oblique])?,
            weight: self.one_of(&[Weight::LIGHT, Weight::REGULAR, Weight::BOLD])?,
        };
        Ok(FontText {
            spec,
            underline: self.bool()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Encoded, Malformed};
    use crate::scene::{leaves, load_image};

    const DOT: &str = "data:image/bmp;base64,Qk06AAAAAAAAADYAAAAoAAAAAQAAAAEAAAABABgAAAAAAAQAAAATCwAAEwsAAAAAAAAAAAAAAAD/AA==";

    fn floats(floats: &[f64]) -> Vec<u8> {
        floats.iter().flat_map(|x| x.to_be_bytes()).collect()
    }

    /// A red line and the bitmap `number`, one over the other.
    fn line_and_bitmap(number: u32) -> Vec<u8> {
        let fill = [1, 1, 255, 0, 0];
        [
            &[2][..],
            &floats(&[0.0, 0.0, 5.0, 5.0]),
            &[1],
            &floats(&[0.0, 0.0, 9.0, 9.0]),
            &fill,
            &floats(&[1.0]),
            &[0; 8],
            &[5],
            &floats(&[0.5, 0.5, 1.0, 0.0, 0.0, 1.0]),
            &number.to_be_bytes(),
        ]
        .concat()
    }

    fn count_leaves(bytes: &[u8]) -> Result<usize, Malformed> {
        let (_, _, dot) = load_image(DOT).expect("an image");
        let images = [dot];
        let runs = Encoded::read_all(bytes, &images, |encoded| leaves(encoded, ()))?;
        Ok(runs.iter().map(|(_, leaves)| leaves.len()).sum())
    }

    #[test]
    fn the_images_of_a_combination_come_after_it() {
        assert_eq!(count_leaves(&line_and_bitmap(0)), Ok(2));
    }

    #[test]
    fn bytes_that_are_not_an_image_are_malformed() {
        let bytes = line_and_bitmap(0);
        for size in 0..bytes.len() {
            let cut: Vec<u8> = bytes.iter().copied().take(size).collect();
            assert_eq!(count_leaves(&cut), Err(Malformed), "{size}");
        }
        assert_eq!(count_leaves(&[bytes, vec![0]].concat()), Err(Malformed));
        assert_eq!(count_leaves(&line_and_bitmap(1)), Err(Malformed));
        assert_eq!(count_leaves(&[6]), Err(Malformed));
    }
}
