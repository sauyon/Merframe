//! Shapes: their fill and line styles and the edges drawn with them.
//!
//! A shape's records walk a pen around in twips. Each edge says which fill lies on its left
//! (fill 0) and on its right (fill 1) and which line strokes it. Collecting, for each fill,
//! the edges with it on the right and the reversed edges with it on the left gives that fill's
//! outlines all running the same way round, ready to join into closed paths. A record can
//! bring in a new set of styles, which start a new group drawn over the earlier ones.

use std::collections::HashMap;
use std::fmt::Write;

use crate::swf::{DEFINE_SHAPE, DEFINE_SHAPE2, DEFINE_SHAPE3, DEFINE_SHAPE4, Matrix, Reader, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GradientKind {
    Linear,
    Radial,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fill {
    Solid(Rgba),
    Gradient {
        kind: GradientKind,
        /// Maps the gradient square, ±16384 twips, onto the shape.
        matrix: Matrix,
        /// 0 pad, 1 reflect, 2 repeat.
        spread: u8,
        stops: Vec<(u8, Rgba)>,
    },
    Bitmap {
        id: u16,
        /// Maps bitmap pixels onto the shape's twips.
        matrix: Matrix,
        repeat: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// In twips; 0 is a hairline.
    pub width: u16,
    pub color: Rgba,
    /// 0 round, 1 none, 2 square.
    pub cap: u8,
    /// 0 round, 1 bevel, 2 miter.
    pub join: u8,
}

/// One edge in twips, straight when it has no control point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub from: (i32, i32),
    pub control: Option<(i32, i32)>,
    pub to: (i32, i32),
}

impl Edge {
    fn reversed(self) -> Self {
        Self {
            from: self.to,
            control: self.control,
            to: self.from,
        }
    }
}

/// The styles brought in together and what is drawn with them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Group {
    pub fills: Vec<(Fill, Vec<Edge>)>,
    pub lines: Vec<(Line, Vec<Edge>)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shape {
    pub bounds: Rect,
    pub groups: Vec<Group>,
}

/// Reads a `DefineShape` (1 to 4) body, starting after its character id.
pub(crate) fn parse(data: &[u8], code: u16, start: usize) -> Option<Shape> {
    let version = match code {
        DEFINE_SHAPE => 1,
        DEFINE_SHAPE2 => 2,
        DEFINE_SHAPE3 => 3,
        DEFINE_SHAPE4 => 4,
        _ => return None,
    };
    let mut r = Reader::new(data, start);
    let bounds = r.rect();
    if version == 4 {
        r.rect();
        r.u8();
    }
    let mut fills = fill_styles(&mut r, version)?;
    let mut lines = line_styles(&mut r, version)?;
    let mut fill_bits = r.ub(4);
    let mut line_bits = r.ub(4);
    let mut groups = vec![Group::default()];
    let mut edges: Vec<(usize, usize, Edge)> = Vec::new();
    let mut line_edges: Vec<(usize, Edge)> = Vec::new();
    let (mut x, mut y) = (0i32, 0i32);
    let (mut left, mut right, mut line) = (0usize, 0usize, 0usize);
    let mut styles = (fills.clone(), lines.clone());
    loop {
        if r.overrun() {
            return None;
        }
        if !r.bit() {
            let flags = r.ub(5);
            if flags == 0 {
                break;
            }
            if flags & 0x01 != 0 {
                let n = r.ub(5);
                x = r.sb(n);
                y = r.sb(n);
            }
            if flags & 0x02 != 0 {
                left = r.ub(fill_bits) as usize;
            }
            if flags & 0x04 != 0 {
                right = r.ub(fill_bits) as usize;
            }
            if flags & 0x08 != 0 {
                line = r.ub(line_bits) as usize;
            }
            if flags & 0x10 != 0 && version > 1 {
                close_group(&mut groups, &styles, &mut edges, &mut line_edges);
                fills = fill_styles(&mut r, version)?;
                lines = line_styles(&mut r, version)?;
                fill_bits = r.ub(4);
                line_bits = r.ub(4);
                styles = (fills.clone(), lines.clone());
                groups.push(Group::default());
                (left, right, line) = (0, 0, 0);
            }
            continue;
        }
        let edge = if r.bit() {
            let n = r.ub(4) + 2;
            // 2 for a general line, 1 for vertical, 0 for horizontal.
            let kind = if r.bit() { 2 } else { u8::from(r.bit()) };
            let first = r.sb(n);
            let (dx, dy) = match kind {
                2 => (first, r.sb(n)),
                1 => (0, first),
                _ => (first, 0),
            };
            Edge {
                from: (x, y),
                control: None,
                to: (x + dx, y + dy),
            }
        } else {
            let n = r.ub(4) + 2;
            let (cx, cy, ax, ay) = (r.sb(n), r.sb(n), r.sb(n), r.sb(n));
            Edge {
                from: (x, y),
                control: Some((x + cx, y + cy)),
                to: (x + cx + ax, y + cy + ay),
            }
        };
        (x, y) = edge.to;
        edges.push((left, right, edge));
        if line != 0 {
            line_edges.push((line, edge));
        }
    }
    close_group(&mut groups, &styles, &mut edges, &mut line_edges);
    Some(Shape { bounds, groups })
}

/// Sorts the edges collected so far into the current group's fills and lines.
fn close_group(
    groups: &mut [Group],
    (fills, lines): &(Vec<Fill>, Vec<Line>),
    edges: &mut Vec<(usize, usize, Edge)>,
    line_edges: &mut Vec<(usize, Edge)>,
) {
    let Some(group) = groups.last_mut() else {
        return;
    };
    let mut by_fill: Vec<Vec<Edge>> = vec![Vec::new(); fills.len()];
    for (fill0, fill1, edge) in edges.drain(..) {
        if let Some(list) = fill1.checked_sub(1).and_then(|i| by_fill.get_mut(i)) {
            list.push(edge);
        }
        if let Some(list) = fill0.checked_sub(1).and_then(|i| by_fill.get_mut(i)) {
            list.push(edge.reversed());
        }
    }
    group.fills = fills
        .iter()
        .cloned()
        .zip(by_fill)
        .filter(|(_, edges)| !edges.is_empty())
        .collect();
    let mut by_line: Vec<Vec<Edge>> = vec![Vec::new(); lines.len()];
    for (line, edge) in line_edges.drain(..) {
        if let Some(list) = by_line.get_mut(line - 1) {
            list.push(edge);
        }
    }
    group.lines = lines
        .iter()
        .cloned()
        .zip(by_line)
        .filter(|(_, edges)| !edges.is_empty())
        .collect();
}

fn color(r: &mut Reader<'_>, alpha: bool) -> Rgba {
    Rgba {
        r: r.u8(),
        g: r.u8(),
        b: r.u8(),
        a: if alpha { r.u8() } else { 255 },
    }
}

fn count(r: &mut Reader<'_>, version: u8) -> usize {
    let n = r.u8();
    if n == 0xFF && version > 1 {
        usize::from(r.u16())
    } else {
        usize::from(n)
    }
}

fn fill_styles(r: &mut Reader<'_>, version: u8) -> Option<Vec<Fill>> {
    (0..count(r, version))
        .map(|_| fill_style(r, version))
        .collect()
}

fn fill_style(r: &mut Reader<'_>, version: u8) -> Option<Fill> {
    let kind = r.u8();
    Some(match kind {
        0x00 => Fill::Solid(color(r, version >= 3)),
        0x10 | 0x12 | 0x13 => {
            let matrix = r.matrix();
            let head = r.u8();
            let stops = (0..head & 0x0F)
                .map(|_| (r.u8(), color(r, version >= 3)))
                .collect();
            if kind == 0x13 {
                r.u16();
            }
            Fill::Gradient {
                kind: if kind == 0x10 {
                    GradientKind::Linear
                } else {
                    GradientKind::Radial
                },
                matrix,
                spread: head >> 6,
                stops,
            }
        }
        0x40..=0x43 => Fill::Bitmap {
            id: r.u16(),
            matrix: r.matrix(),
            repeat: kind & 1 == 0,
        },
        _ => return None,
    })
}

fn line_styles(r: &mut Reader<'_>, version: u8) -> Option<Vec<Line>> {
    (0..count(r, version))
        .map(|_| {
            let width = r.u16();
            if version < 4 {
                return Some(Line {
                    width,
                    color: color(r, version >= 3),
                    cap: 0,
                    join: 0,
                });
            }
            let flags = r.u8();
            let flags2 = r.u8();
            let join = flags >> 4 & 3;
            if join == 2 {
                r.u16();
            }
            let color = if flags & 0x08 != 0 {
                match fill_style(r, version)? {
                    Fill::Solid(c) => c,
                    Fill::Gradient { stops, .. } => stops.first().map_or(WHITE, |s| s.1),
                    Fill::Bitmap { .. } => WHITE,
                }
            } else {
                color(r, true)
            };
            let _ = flags2;
            Some(Line {
                width,
                color,
                cap: flags >> 6,
                join,
            })
        })
        .collect()
}

const WHITE: Rgba = Rgba {
    r: 255,
    g: 255,
    b: 255,
    a: 255,
};

/// A coordinate in twips as pixels.
pub(crate) fn px(twips: i32) -> String {
    num(f64::from(twips) / 20.0)
}

/// A number written briefly: rounded to millionths, without trailing zeros.
pub(crate) fn num(value: f64) -> String {
    let rounded = (value * 1e6).round() / 1e6;
    if rounded == 0.0 {
        "0".to_owned()
    } else {
        format!("{rounded}")
    }
}

fn segment(out: &mut String, edge: &Edge) {
    let _ = match edge.control {
        Some((cx, cy)) => write!(
            out,
            "Q{} {} {} {}",
            px(cx),
            px(cy),
            px(edge.to.0),
            px(edge.to.1)
        ),
        None => write!(out, "L{} {}", px(edge.to.0), px(edge.to.1)),
    };
}

/// SVG path data for a fill: its edges joined end to start into closed outlines.
pub(crate) fn fill_path(edges: &[Edge]) -> String {
    let mut starts: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, edge) in edges.iter().enumerate() {
        starts.entry(edge.from).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut out = String::new();
    for first in 0..edges.len() {
        if used[first] {
            continue;
        }
        let _ = write!(
            out,
            "M{} {}",
            px(edges[first].from.0),
            px(edges[first].from.1)
        );
        let mut current = Some(first);
        while let Some(i) = current {
            used[i] = true;
            segment(&mut out, &edges[i]);
            current = starts
                .get(&edges[i].to)
                .and_then(|next| next.iter().copied().find(|&j| !used[j]));
        }
        out.push('Z');
    }
    out
}

/// SVG path data for a line: its edges in order, lifting the pen where they don't meet.
pub(crate) fn line_path(edges: &[Edge]) -> String {
    let mut out = String::new();
    let mut last = None;
    for edge in edges {
        if last != Some(edge.from) {
            let _ = write!(out, "M{} {}", px(edge.from.0), px(edge.from.1));
        }
        segment(&mut out, edge);
        last = Some(edge.to);
    }
    out
}

/// The extent of `edges` in the space `matrix` maps from, as width and height, rounded.
/// For a bitmap fill this is the part of the bitmap the fill shows, normally all of it.
pub(crate) fn extent_under(edges: &[Edge], matrix: &Matrix) -> Option<(u32, u32)> {
    let inverse = matrix.invert()?;
    let (mut u_min, mut u_max, mut v_min, mut v_max) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for edge in edges {
        for (x, y) in [Some(edge.from), edge.control, Some(edge.to)]
            .into_iter()
            .flatten()
        {
            let (u, v) = inverse.apply(f64::from(x), f64::from(y));
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
        }
    }
    if u_min > u_max {
        return None;
    }
    let size = |span: f64| {
        let rounded = span.round();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "checked to be a whole number in 0..=65535"
        )]
        (0.0..=f64::from(u16::MAX))
            .contains(&rounded)
            .then_some(rounded as u32)
    };
    Some((size(u_max - u_min)?, size(v_max - v_min)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swf::tests::Bits;

    /// A `DefineShape3` body (after its id) of a 10×10 pixel square from (0, 0), filled with
    /// `fill` on its right and outlined with a 1 pixel red line.
    fn square(fill: &[u8]) -> Vec<u8> {
        let mut bits = Bits::default();
        bits.put(9, 5)
            .put(0, 9)
            .put(200, 9)
            .put(0, 9)
            .put(200, 9)
            .align();
        bits.bytes(&[1]).bytes(fill);
        bits.bytes(&[1, 20, 0, 255, 0, 0, 255]);
        bits.put(1, 4).put(1, 4);
        // Move to (0, 0) choosing fill 1 and line 1.
        bits.put(0, 1)
            .put(0b01101, 5)
            .put(1, 5)
            .put(0, 1)
            .put(0, 1)
            .put(1, 1)
            .put(1, 1);
        // Four straight edges round the square, clockwise on screen.
        for (vertical, delta) in [(false, 200), (true, 200), (false, -200), (true, -200)] {
            bits.put(1, 1)
                .put(1, 1)
                .put(7, 4)
                .put(0, 1)
                .put(i64::from(vertical), 1);
            bits.put(delta, 9);
        }
        bits.put(0, 6).align();
        bits.bytes
    }

    #[test]
    fn solid_squares_close_into_one_outline() {
        let body = square(&[0x00, 10, 20, 30, 128]);
        let shape = parse(&body, DEFINE_SHAPE3, 0).expect("shape");
        assert_eq!(shape.bounds.x_max, 200);
        let group = &shape.groups[0];
        assert_eq!(group.fills.len(), 1);
        assert_eq!(
            group.fills[0].0,
            Fill::Solid(Rgba {
                r: 10,
                g: 20,
                b: 30,
                a: 128
            })
        );
        assert_eq!(fill_path(&group.fills[0].1), "M0 0L10 0L10 10L0 10L0 0Z");
        assert_eq!(group.lines[0].0.width, 20);
        assert_eq!(line_path(&group.lines[0].1), "M0 0L10 0L10 10L0 10L0 0");
    }

    #[test]
    fn bitmap_fills_give_the_extent_they_show() {
        let mut fill = vec![0x41];
        fill.extend(3u16.to_le_bytes());
        let mut bits = Bits::default();
        // Scale 20/2 = 10 twips per bitmap pixel, so the 200-twip square shows 20 pixels.
        bits.put(1, 1)
            .put(22, 5)
            .put(10 << 16, 22)
            .put(10 << 16, 22)
            .put(0, 1)
            .put(0, 5);
        fill.extend(bits.bytes);
        let shape = parse(&square(&fill), DEFINE_SHAPE3, 0).expect("shape");
        let (style, edges) = &shape.groups[0].fills[0];
        let Fill::Bitmap { id, matrix, repeat } = style else {
            panic!("not a bitmap fill: {style:?}");
        };
        assert_eq!((*id, *repeat), (3, false));
        assert_eq!(extent_under(edges, matrix), Some((20, 20)));
    }

    #[test]
    fn fills_on_the_left_run_reversed() {
        let edges = [
            Edge {
                from: (0, 0),
                control: None,
                to: (20, 0),
            },
            Edge {
                from: (20, 0),
                control: Some((40, 20)),
                to: (0, 0),
            },
        ];
        assert_eq!(fill_path(&edges), "M0 0L1 0Q2 1 0 0Z");
        assert_eq!(edges[1].reversed().from, (0, 0));
        assert_eq!(num(0.125_000_000_1), "0.125");
        assert_eq!(num(-0.000_000_1), "0");
    }
}
