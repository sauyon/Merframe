//! Drawing a movie's characters as SVG.
//!
//! A sprite is drawn as its display list stands at one frame, each instance in depth order
//! inside a group carrying its transform. An instance's name can pick the frame its own
//! sprite shows, by number or label, or leave it out, which is how the HUD's reticle states
//! are chosen. A mask instance draws nothing itself and clips the instances above it up to
//! its clip depth. Colour transforms become opacity, or a colour matrix filter when they
//! change colour, and an instance they make fully see-through is left out. Units are pixels:
//! a twentieth of the movie's twips.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::hash::BuildHasher;

use crate::shape::{self, Fill, GradientKind, Rgba, Shape, num, px};
use crate::swf::{
    ColorTransform, DEFINE_SHAPE, DEFINE_SHAPE2, DEFINE_SHAPE3, DEFINE_SHAPE4, DEFINE_SPRITE,
    Frame, MAX_NESTING, Matrix, Movie, Placed, display_list,
};

/// A bitmap ready to draw: the size the movie draws it at and its pixels as a `data:` URI,
/// which may hold fewer or more pixels than that size and is stretched to it.
#[derive(Debug, Clone, PartialEq)]
pub struct Bitmap {
    pub width: f64,
    pub height: f64,
    pub uri: String,
    /// Whether every pixel is the same colour. The game's scripts draw materials and other
    /// textures onto such quads, so fills with it are marked `data-solid-texture="1"`.
    pub solid: bool,
}

/// SVG for some characters: definitions, the drawing, and bitmaps it wanted but couldn't
/// draw, whose fills were left out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawing {
    pub defs: String,
    pub body: String,
    pub missing: BTreeSet<u16>,
}

impl Drawing {
    /// A standalone SVG document showing `x, y, width, height` in pixels.
    pub fn document(&self, view: (f64, f64, f64, f64), stage: bool) -> String {
        let (x, y, w, h) = view;
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\"{}><defs>{}</defs>{}</svg>",
            num(x),
            num(y),
            num(w),
            num(h),
            if stage { " data-stage=\"1\"" } else { "" },
            self.defs,
            self.body
        )
    }
}

/// Overrides by instance name for the frames sprites show.
pub type Overrides<'a> = &'a [(&'a str, Frame)];

struct Renderer<'a, S> {
    movie: &'a Movie,
    bitmaps: &'a HashMap<u16, Bitmap, S>,
    overrides: Overrides<'a>,
    shapes: HashMap<u16, Option<Shape>>,
    drawn_bitmaps: BTreeSet<u16>,
    next_id: usize,
    out: Drawing,
}

/// Draws character `id`, a shape or sprite, with a sprite at `frame`.
pub fn character<S: BuildHasher>(
    movie: &Movie,
    bitmaps: &HashMap<u16, Bitmap, S>,
    id: u16,
    frame: u16,
    overrides: Overrides<'_>,
) -> Drawing {
    let mut renderer = Renderer::new(movie, bitmaps, overrides);
    let body = renderer.character(id, frame, 0);
    renderer.finish(body)
}

/// Draws the movie's own display list at `frame`.
pub fn root<S: BuildHasher>(
    movie: &Movie,
    bitmaps: &HashMap<u16, Bitmap, S>,
    frame: u16,
    overrides: Overrides<'_>,
) -> Drawing {
    let mut renderer = Renderer::new(movie, bitmaps, overrides);
    let list = display_list(&movie.data, &movie.root, frame);
    let mut body = String::new();
    renderer.entries(&list.into_iter().collect::<Vec<_>>(), 0, &mut body);
    renderer.finish(body)
}

fn transform(m: &Matrix) -> String {
    format!(
        "matrix({} {} {} {} {} {})",
        num(m.a),
        num(m.b),
        num(m.c),
        num(m.d),
        num(m.tx / 20.0),
        num(m.ty / 20.0)
    )
}

fn rgb(c: Rgba) -> String {
    format!("rgb({},{},{})", c.r, c.g, c.b)
}

fn opacity(c: Rgba) -> String {
    num(f64::from(c.a) / 255.0)
}

impl<'a, S: BuildHasher> Renderer<'a, S> {
    fn new(
        movie: &'a Movie,
        bitmaps: &'a HashMap<u16, Bitmap, S>,
        overrides: Overrides<'a>,
    ) -> Self {
        Self {
            movie,
            bitmaps,
            overrides,
            shapes: HashMap::new(),
            drawn_bitmaps: BTreeSet::new(),
            next_id: 0,
            out: Drawing::default(),
        }
    }

    fn finish(mut self, body: String) -> Drawing {
        self.out.body = body;
        self.out
    }

    fn id(&mut self, prefix: char) -> String {
        self.next_id += 1;
        format!("{prefix}{}", self.next_id)
    }

    fn shape(&mut self, id: u16) -> Option<Shape> {
        let movie = self.movie;
        self.shapes
            .entry(id)
            .or_insert_with(|| {
                let tag = movie.defs.get(&id)?;
                shape::parse(&movie.data, tag.code, tag.start + 2)
            })
            .clone()
    }

    fn character(&mut self, id: u16, frame: u16, nesting: usize) -> String {
        let Some(tag) = self.movie.defs.get(&id).copied() else {
            return String::new();
        };
        if nesting > MAX_NESTING {
            return String::new();
        }
        match tag.code {
            DEFINE_SHAPE | DEFINE_SHAPE2 | DEFINE_SHAPE3 | DEFINE_SHAPE4 => self.draw_shape(id),
            DEFINE_SPRITE => {
                let tags = self.movie.sprite_tags(id).unwrap_or_default();
                let list = display_list(&self.movie.data, &tags, frame);
                let mut out = String::new();
                self.entries(&list.into_iter().collect::<Vec<_>>(), nesting, &mut out);
                out
            }
            _ => String::new(),
        }
    }

    /// The frame an instance's sprite shows, or `None` to leave it out.
    fn frame_for(&self, placed: &Placed) -> Option<u16> {
        let name = placed.name.as_deref();
        let wanted = self
            .overrides
            .iter()
            .find(|(n, _)| Some(*n) == name)
            .map(|(_, f)| f);
        match wanted {
            Some(Frame::Skip) => None,
            Some(Frame::At(n)) => Some(*n),
            Some(Frame::Label(label)) => Some(
                self.movie
                    .labels(placed.id)
                    .get(label)
                    .copied()
                    .unwrap_or(0),
            ),
            None => Some(0),
        }
    }

    fn entries(&mut self, entries: &[(u16, Placed)], nesting: usize, out: &mut String) {
        let mut i = 0;
        while i < entries.len() {
            let placed = &entries[i].1;
            let Some(clip_depth) = placed.clip_depth else {
                self.placed(placed, nesting, out);
                i += 1;
                continue;
            };
            let end = entries[i + 1..]
                .iter()
                .position(|(depth, _)| *depth > clip_depth)
                .map_or(entries.len(), |k| i + 1 + k);
            let mut paths = String::new();
            self.clip_paths(placed, &Matrix::IDENTITY, nesting, &mut paths);
            // A mask with nothing in it shows nothing under it.
            if !paths.is_empty() {
                let mut inner = String::new();
                self.entries(&entries[i + 1..end], nesting, &mut inner);
                if !inner.is_empty() {
                    let id = self.id('c');
                    let _ = write!(self.out.defs, "<clipPath id=\"{id}\">{paths}</clipPath>");
                    let _ = write!(out, "<g clip-path=\"url(#{id})\">{inner}</g>");
                }
            }
            i = end;
        }
    }

    fn placed(&mut self, placed: &Placed, nesting: usize, out: &mut String) {
        if !placed.visible || placed.color.as_ref().is_some_and(ColorTransform::hides) {
            return;
        }
        let Some(frame) = self.frame_for(placed) else {
            return;
        };
        let body = self.character(placed.id, frame, nesting + 1);
        if body.is_empty() {
            return;
        }
        let mut attrs = String::new();
        if !placed.matrix.is_identity() {
            let _ = write!(attrs, " transform=\"{}\"", transform(&placed.matrix));
        }
        if let Some(cx) = placed.color.filter(|cx| *cx != ColorTransform::IDENTITY) {
            let alpha = cx.alpha_factor().min(1.0);
            if cx.alpha_only() {
                if alpha < 1.0 {
                    let _ = write!(attrs, " opacity=\"{}\"", num(alpha));
                }
            } else {
                // Alpha is scaled rather than added to, so empty space stays empty.
                let id = self.id('f');
                let row = |i: usize| {
                    let mut cells = ["0"; 4].map(str::to_owned);
                    cells[i] = num(cx.mult[i]);
                    format!("{} {}", cells.join(" "), num(cx.add[i] / 255.0))
                };
                let _ = write!(
                    self.out.defs,
                    "<filter id=\"{id}\" filterUnits=\"userSpaceOnUse\" x=\"-100000\" y=\"-100000\" \
                     width=\"200000\" height=\"200000\" color-interpolation-filters=\"sRGB\">\
                     <feColorMatrix type=\"matrix\" values=\"{} {} {} 0 0 0 {} 0\"/></filter>",
                    row(0),
                    row(1),
                    row(2),
                    num(alpha)
                );
                let _ = write!(attrs, " filter=\"url(#{id})\"");
            }
        }
        if attrs.is_empty() {
            out.push_str(&body);
        } else {
            let _ = write!(out, "<g{attrs}>{body}</g>");
        }
    }

    /// Fill outlines under a mask instance, as paths transformed into its parent's space.
    fn clip_paths(&mut self, placed: &Placed, parent: &Matrix, nesting: usize, out: &mut String) {
        if nesting > MAX_NESTING {
            return;
        }
        let Some(frame) = self.frame_for(placed) else {
            return;
        };
        let matrix = parent.then(&placed.matrix);
        let Some(tag) = self.movie.defs.get(&placed.id).copied() else {
            return;
        };
        if tag.code == DEFINE_SPRITE {
            let tags = self.movie.sprite_tags(placed.id).unwrap_or_default();
            let list: BTreeMap<u16, Placed> = display_list(&self.movie.data, &tags, frame);
            for child in list.values().filter(|c| c.clip_depth.is_none()) {
                self.clip_paths(child, &matrix, nesting + 1, out);
            }
            return;
        }
        let Some(shape) = self.shape(placed.id) else {
            return;
        };
        let attr = if matrix.is_identity() {
            String::new()
        } else {
            format!(" transform=\"{}\"", transform(&matrix))
        };
        for group in &shape.groups {
            for (_, edges) in &group.fills {
                let _ = write!(out, "<path{attr} d=\"{}\"/>", shape::fill_path(edges));
            }
        }
    }

    fn draw_shape(&mut self, id: u16) -> String {
        let Some(shape) = self.shape(id) else {
            return String::new();
        };
        let mut out = String::new();
        for group in &shape.groups {
            for (fill, edges) in &group.fills {
                let Some(paint) = self.paint(fill) else {
                    continue;
                };
                let _ = write!(out, "<path d=\"{}\"{paint}/>", shape::fill_path(edges));
            }
            for (line, edges) in &group.lines {
                let width = if line.width == 0 {
                    "1\" vector-effect=\"non-scaling-stroke".to_owned()
                } else {
                    px(i32::from(line.width))
                };
                let cap = ["round", "butt", "square"]
                    .get(usize::from(line.cap))
                    .unwrap_or(&"round");
                let join = ["round", "bevel", "miter"]
                    .get(usize::from(line.join))
                    .unwrap_or(&"round");
                let alpha = if line.color.a == 255 {
                    String::new()
                } else {
                    format!(" stroke-opacity=\"{}\"", opacity(line.color))
                };
                let _ = write!(
                    out,
                    "<path d=\"{}\" fill=\"none\" stroke=\"{}\"{alpha} stroke-width=\"{width}\" \
                     stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\"/>",
                    shape::line_path(edges),
                    rgb(line.color),
                );
            }
        }
        out
    }

    /// The fill attributes for a fill style, or `None` when it can't be drawn.
    fn paint(&mut self, fill: &Fill) -> Option<String> {
        match fill {
            Fill::Solid(c) => Some(if c.a == 255 {
                format!(" fill=\"{}\"", rgb(*c))
            } else {
                format!(" fill=\"{}\" fill-opacity=\"{}\"", rgb(*c), opacity(*c))
            }),
            Fill::Gradient {
                kind,
                matrix,
                spread,
                stops,
            } => {
                let id = self.id('g');
                let (tag, geometry) = match kind {
                    GradientKind::Linear => (
                        "linearGradient",
                        "x1=\"-819.2\" y1=\"0\" x2=\"819.2\" y2=\"0\"",
                    ),
                    GradientKind::Radial => ("radialGradient", "cx=\"0\" cy=\"0\" r=\"819.2\""),
                };
                let spread = ["pad", "reflect", "repeat"]
                    .get(usize::from(*spread))
                    .unwrap_or(&"pad");
                let mut stops_svg = String::new();
                for (ratio, c) in stops {
                    let _ = write!(
                        stops_svg,
                        "<stop offset=\"{}\" stop-color=\"{}\" stop-opacity=\"{}\"/>",
                        num(f64::from(*ratio) / 255.0),
                        rgb(*c),
                        opacity(*c)
                    );
                }
                let _ = write!(
                    self.out.defs,
                    "<{tag} id=\"{id}\" gradientUnits=\"userSpaceOnUse\" {geometry} spreadMethod=\"{spread}\" \
                     gradientTransform=\"{}\">{stops_svg}</{tag}>",
                    transform(matrix)
                );
                Some(format!(" fill=\"url(#{id})\""))
            }
            Fill::Bitmap { id, matrix, repeat } => {
                let Some(bitmap) = self.bitmaps.get(id) else {
                    self.out.missing.insert(*id);
                    return None;
                };
                if self.drawn_bitmaps.insert(*id) {
                    let _ = write!(
                        self.out.defs,
                        "<image id=\"b{id}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" href=\"{}\"/>",
                        num(bitmap.width),
                        num(bitmap.height),
                        bitmap.uri
                    );
                }
                // The tile is the bitmap, clipped fills as well: every clipped fill in the
                // reticles lies within its bitmap, so it shows once all the same, and a tile
                // larger than the bitmap is drawn whole by some renderers, which run out of
                // memory on one many times the screen.
                let _ = repeat;
                let tile = 1.0;
                let pattern = self.id('p');
                let scaled = Matrix {
                    a: matrix.a / 20.0,
                    b: matrix.b / 20.0,
                    c: matrix.c / 20.0,
                    d: matrix.d / 20.0,
                    ..*matrix
                };
                let _ = write!(
                    self.out.defs,
                    "<pattern id=\"{pattern}\" patternUnits=\"userSpaceOnUse\" width=\"{}\" height=\"{}\" \
                     patternTransform=\"{}\"><use href=\"#b{id}\"/></pattern>",
                    num(bitmap.width * tile),
                    num(bitmap.height * tile),
                    transform(&scaled)
                );
                let mark = if bitmap.solid {
                    " data-solid-texture=\"1\""
                } else {
                    ""
                };
                Some(format!(" fill=\"url(#{pattern})\"{mark}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swf::tests::{Bits, movie, tag};
    use crate::swf::{DEFINE_SHAPE3, DEFINE_SPRITE, FRAME_LABEL, PLACE_OBJECT2, SHOW_FRAME};

    /// A `DefineShape3` of a 10×10 pixel square filled with `fill`.
    fn square(id: u16, fill: &[u8]) -> Vec<u8> {
        let mut bits = Bits::default();
        bits.bytes(&id.to_le_bytes());
        bits.put(9, 5)
            .put(0, 9)
            .put(200, 9)
            .put(0, 9)
            .put(200, 9)
            .align();
        bits.bytes(&[1]).bytes(fill).bytes(&[0]);
        bits.put(1, 4).put(0, 4);
        bits.put(0, 1)
            .put(0b00101, 5)
            .put(1, 5)
            .put(0, 1)
            .put(0, 1)
            .put(1, 1);
        for (vertical, delta) in [(false, 200), (true, 200), (false, -200), (true, -200)] {
            bits.put(1, 1)
                .put(1, 1)
                .put(7, 4)
                .put(0, 1)
                .put(i64::from(vertical), 1);
            bits.put(delta, 9);
        }
        bits.put(0, 6).align();
        tag(DEFINE_SHAPE3, &bits.bytes)
    }

    fn place(
        depth: u16,
        id: u16,
        name: Option<&str>,
        clip: Option<u16>,
        tx: Option<i64>,
    ) -> Vec<u8> {
        let mut flags = 0x02;
        let mut rest = id.to_le_bytes().to_vec();
        if let Some(tx) = tx {
            flags |= 0x04;
            let mut bits = Bits::default();
            bits.put(0, 1).put(0, 1).put(12, 5).put(tx, 12).put(0, 12);
            rest.extend(bits.bytes);
        }
        if let Some(name) = name {
            flags |= 0x20;
            rest.extend(name.as_bytes());
            rest.push(0);
        }
        if let Some(clip) = clip {
            flags |= 0x40;
            rest.extend(clip.to_le_bytes());
        }
        let mut body = vec![flags];
        body.extend(depth.to_le_bytes());
        body.extend(rest);
        tag(PLACE_OBJECT2, &body)
    }

    fn sprite(id: u16, frames: &[Vec<u8>]) -> Vec<u8> {
        let mut body = id.to_le_bytes().to_vec();
        body.extend(u16::try_from(frames.len()).expect("frames").to_le_bytes());
        for frame in frames {
            body.extend(frame);
            body.extend(tag(SHOW_FRAME, &[]));
        }
        body.extend(tag(0, &[]));
        tag(DEFINE_SPRITE, &body)
    }

    fn test_movie() -> Movie {
        let mut body = square(1, &[0, 255, 0, 0, 255]);
        body.extend(square(2, &[0, 0, 0, 255, 128]));
        // Sprite 3: frame 0 red square; frame 1, labelled "Blue", the blue one 10 px right.
        let mut second = tag(FRAME_LABEL, b"Blue\0");
        second.extend(tag(28, &1u16.to_le_bytes()));
        second.extend(place(1, 2, None, None, Some(200)));
        body.extend(sprite(3, &[place(1, 1, None, None, None), second]));
        // Root: sprite 3 named "s", then a mask at depth 2 over depth 3, holding sprite 3 again.
        body.extend(place(1, 3, Some("s"), None, None));
        body.extend(place(2, 1, None, Some(3), Some(100)));
        body.extend(place(3, 3, Some("t"), None, None));
        body.extend(tag(SHOW_FRAME, &[]));
        Movie::parse(&movie(&body)).expect("movie")
    }

    #[test]
    fn sprites_draw_at_the_frame_their_name_picks() {
        let movie = test_movie();
        let none = HashMap::new();
        let first = character(&movie, &none, 3, 0, &[]);
        assert_eq!(
            first.body,
            "<path d=\"M0 0L10 0L10 10L0 10L0 0Z\" fill=\"rgb(255,0,0)\"/>"
        );
        let blue = root(
            &movie,
            &none,
            0,
            &[("s", Frame::Label("Blue".into())), ("t", Frame::Skip)],
        );
        assert_eq!(
            blue.body,
            "<g transform=\"matrix(1 0 0 1 10 0)\"><path d=\"M0 0L10 0L10 10L0 10L0 0Z\" \
             fill=\"rgb(0,0,255)\" fill-opacity=\"0.501961\"/></g>"
        );
    }

    #[test]
    fn masks_clip_the_depths_above_them() {
        let movie = test_movie();
        let drawing = root(&movie, &HashMap::new(), 0, &[("s", Frame::Skip)]);
        assert_eq!(
            drawing.defs,
            "<clipPath id=\"c1\"><path transform=\"matrix(1 0 0 1 5 0)\" \
             d=\"M0 0L10 0L10 10L0 10L0 0Z\"/></clipPath>"
        );
        assert_eq!(
            drawing.body,
            "<g clip-path=\"url(#c1)\"><path d=\"M0 0L10 0L10 10L0 10L0 0Z\" fill=\"rgb(255,0,0)\"/></g>"
        );
        let doc = drawing.document((0.0, 0.0, 100.0, 50.0), true);
        assert!(doc.starts_with(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 50\" data-stage=\"1\">"
        ));
    }

    #[test]
    fn unresolved_bitmaps_draw_nothing_and_are_reported() {
        let mut fill = vec![0x41];
        fill.extend(9u16.to_le_bytes());
        fill.extend([0]);
        let mut body = square(1, &fill);
        body.extend(place(1, 1, None, None, None));
        body.extend(tag(SHOW_FRAME, &[]));
        let movie = Movie::parse(&movie(&body)).expect("movie");
        let drawing = root(&movie, &HashMap::new(), 0, &[]);
        assert_eq!(drawing.body, "");
        assert_eq!(drawing.missing, BTreeSet::from([9]));

        let bitmaps = HashMap::from([(
            9,
            Bitmap {
                width: 4.0,
                height: 2.0,
                uri: "data:image/png;base64,".into(),
                solid: true,
            },
        )]);
        let drawing = root(&movie, &bitmaps, 0, &[]);
        assert!(drawing.missing.is_empty());
        assert!(
            drawing
                .defs
                .contains("<image id=\"b9\" width=\"4\" height=\"2\"")
        );
        assert!(drawing.defs.contains(
            "<pattern id=\"p1\" patternUnits=\"userSpaceOnUse\" width=\"4\" height=\"2\""
        ));
        assert!(
            drawing
                .body
                .contains("fill=\"url(#p1)\" data-solid-texture=\"1\"")
        );
    }
}
