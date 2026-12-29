//! Reading a Flash movie: its header, its tags, and the records the reticles need from them.
//!
//! A movie is a header, a rectangle giving the stage, then a run of tags, each a 10-bit code
//! and a length. Sprites hold their own run of tags, played frame by frame like the movie's.
//! Values inside tags are packed: whole bytes little-endian, and bit fields most significant
//! bit first.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use crate::ReticleError;

pub(crate) const SHOW_FRAME: u16 = 1;
pub(crate) const DEFINE_SHAPE: u16 = 2;
pub(crate) const PLACE_OBJECT: u16 = 4;
pub(crate) const REMOVE_OBJECT: u16 = 5;
pub(crate) const DEFINE_BITS_LOSSLESS: u16 = 20;
pub(crate) const DEFINE_SHAPE2: u16 = 22;
pub(crate) const PLACE_OBJECT2: u16 = 26;
pub(crate) const REMOVE_OBJECT2: u16 = 28;
pub(crate) const DEFINE_SHAPE3: u16 = 32;
pub(crate) const DEFINE_BITS_LOSSLESS2: u16 = 36;
pub(crate) const DEFINE_SPRITE: u16 = 39;
pub(crate) const FRAME_LABEL: u16 = 43;
pub(crate) const PLACE_OBJECT3: u16 = 70;
pub(crate) const DEFINE_SHAPE4: u16 = 83;

/// Sprites nest no deeper than this; deeper is taken as a loop.
pub(crate) const MAX_NESTING: usize = 32;

/// Reads bytes and bit fields from a slice. Reading past the end gives zeros and marks the
/// reader overrun, which callers check once they are done rather than at every field.
#[derive(Debug, Clone)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pub(crate) pos: usize,
    bit: u8,
    overrun: bool,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            bit: 0,
            overrun: false,
        }
    }

    pub(crate) fn overrun(&self) -> bool {
        self.overrun
    }

    pub(crate) fn u8(&mut self) -> u8 {
        self.align();
        let byte = self.data.get(self.pos).copied();
        self.pos += 1;
        byte.unwrap_or_else(|| {
            self.overrun = true;
            0
        })
    }

    pub(crate) fn u16(&mut self) -> u16 {
        u16::from_le_bytes([self.u8(), self.u8()])
    }

    pub(crate) fn skip(&mut self, len: usize) {
        self.align();
        self.pos += len;
        if self.pos > self.data.len() {
            self.overrun = true;
        }
    }

    /// A zero-terminated string.
    pub(crate) fn string(&mut self) -> String {
        self.align();
        let rest = self.data.get(self.pos..).unwrap_or_default();
        let Some(len) = rest.iter().position(|&b| b == 0) else {
            self.overrun = true;
            self.pos = self.data.len();
            return String::new();
        };
        self.pos += len + 1;
        String::from_utf8_lossy(&rest[..len]).into_owned()
    }

    /// An unsigned bit field of `n` bits.
    pub(crate) fn ub(&mut self, n: u32) -> u32 {
        let mut value = 0u32;
        for _ in 0..n {
            let byte = self.data.get(self.pos).copied().unwrap_or_else(|| {
                self.overrun = true;
                0
            });
            value = value << 1 | u32::from(byte >> (7 - self.bit) & 1);
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        value
    }

    /// A signed bit field of `n` bits.
    pub(crate) fn sb(&mut self, n: u32) -> i32 {
        let value = self.ub(n);
        if n > 0 && n < 32 && value >> (n - 1) & 1 == 1 {
            i32::try_from(i64::from(value) - (1i64 << n)).unwrap_or(0)
        } else {
            i32::try_from(value).unwrap_or(0)
        }
    }

    /// A 16.16 fixed-point bit field of `n` bits.
    pub(crate) fn fb(&mut self, n: u32) -> f64 {
        f64::from(self.sb(n)) / 65536.0
    }

    pub(crate) fn bit(&mut self) -> bool {
        self.ub(1) == 1
    }

    /// Skips to the next whole byte, as each record after a bit-packed one starts on one.
    pub(crate) fn align(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }

    pub(crate) fn rect(&mut self) -> Rect {
        let n = self.ub(5);
        let rect = Rect {
            x_min: self.sb(n),
            x_max: self.sb(n),
            y_min: self.sb(n),
            y_max: self.sb(n),
        };
        self.align();
        rect
    }

    pub(crate) fn matrix(&mut self) -> Matrix {
        let mut matrix = Matrix::IDENTITY;
        if self.bit() {
            let n = self.ub(5);
            matrix.a = self.fb(n);
            matrix.d = self.fb(n);
        }
        if self.bit() {
            let n = self.ub(5);
            matrix.b = self.fb(n);
            matrix.c = self.fb(n);
        }
        let n = self.ub(5);
        matrix.tx = f64::from(self.sb(n));
        matrix.ty = f64::from(self.sb(n));
        self.align();
        matrix
    }

    pub(crate) fn color_transform(&mut self, alpha: bool) -> ColorTransform {
        let mut cx = ColorTransform::IDENTITY;
        let has_add = self.bit();
        let has_mult = self.bit();
        let n = self.ub(4);
        let channels = if alpha { 4 } else { 3 };
        if has_mult {
            for slot in &mut cx.mult[..channels] {
                *slot = f64::from(self.sb(n)) / 256.0;
            }
        }
        if has_add {
            for slot in &mut cx.add[..channels] {
                *slot = f64::from(self.sb(n));
            }
        }
        self.align();
        cx
    }
}

/// A rectangle in twips, twentieths of a pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x_min: i32,
    pub x_max: i32,
    pub y_min: i32,
    pub y_max: i32,
}

/// A 2D affine transform. `a`, `b`, `c`, `d` are as in SVG's `matrix()`; the translation is
/// in twips.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Matrix {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Matrix {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    /// This transform applied after `inner`.
    #[must_use]
    pub fn then(&self, inner: &Self) -> Self {
        Self {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            tx: self.a * inner.tx + self.c * inner.ty + self.tx,
            ty: self.b * inner.tx + self.d * inner.ty + self.ty,
        }
    }

    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.tx,
            self.b * x + self.d * y + self.ty,
        )
    }

    #[must_use]
    pub fn invert(&self) -> Option<Self> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-12 {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Self {
            a,
            b,
            c,
            d,
            tx: -(a * self.tx + c * self.ty),
            ty: -(b * self.tx + d * self.ty),
        })
    }

    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }
}

/// A colour transform: each channel becomes `channel * mult + add`, channels counted 0–255.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorTransform {
    pub mult: [f64; 4],
    pub add: [f64; 4],
}

impl ColorTransform {
    pub const IDENTITY: Self = Self {
        mult: [1.0; 4],
        add: [0.0; 4],
    };

    /// What it multiplies alpha by where something is drawn. Flash adds to the alpha of
    /// drawn pixels only, so an add is taken as a factor on fully opaque ones.
    pub fn alpha_factor(&self) -> f64 {
        self.mult[3] + self.add[3] / 255.0
    }

    /// Whether everything under it is fully see-through.
    pub fn hides(&self) -> bool {
        self.alpha_factor() <= 0.0
    }

    /// Whether it leaves colour alone, changing alpha only.
    pub fn alpha_only(&self) -> bool {
        self.mult[..3] == [1.0; 3] && self.add[..3] == [0.0; 3]
    }
}

/// One tag: its code and where its body is in the movie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tag {
    pub code: u16,
    pub start: usize,
    pub len: usize,
}

/// The tags in `data[pos..end]`, up to and including an end tag.
pub(crate) fn tags(data: &[u8], mut pos: usize, end: usize) -> Vec<Tag> {
    let end = end.min(data.len());
    let mut out = Vec::new();
    while pos + 2 <= end {
        let header = u16::from_le_bytes([data[pos], data[pos + 1]]);
        pos += 2;
        let code = header >> 6;
        let mut len = usize::from(header & 0x3F);
        if len == 0x3F {
            let Some(long) = data.get(pos..pos + 4) else {
                break;
            };
            len = usize::try_from(u32::from_le_bytes([long[0], long[1], long[2], long[3]]))
                .unwrap_or(usize::MAX);
            pos += 4;
        }
        if pos.saturating_add(len) > end {
            break;
        }
        out.push(Tag {
            code,
            start: pos,
            len,
        });
        pos += len;
        if code == 0 {
            break;
        }
    }
    out
}

/// What a frame's override says to do with an instance placed under a given name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// Leave the instance out.
    Skip,
    /// Show the instance's sprite at this frame, counted from 0.
    At(u16),
    /// Show the instance's sprite at the frame with this label, or its first frame when it has
    /// no such label.
    Label(String),
}

/// One placed instance on a display list.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Placed {
    pub id: u16,
    pub matrix: Matrix,
    pub color: Option<ColorTransform>,
    pub name: Option<String>,
    /// When set, this instance masks the ones above it up to this depth instead of drawing.
    pub clip_depth: Option<u16>,
    pub visible: bool,
}

/// A place tag's fields, each present only when the tag sets it.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Place {
    pub depth: u16,
    pub moves: bool,
    pub id: Option<u16>,
    pub matrix: Option<Matrix>,
    pub color: Option<ColorTransform>,
    pub name: Option<String>,
    pub clip_depth: Option<u16>,
    pub visible: Option<bool>,
}

/// Reads a `PlaceObject`, `PlaceObject2` or `PlaceObject3` body.
pub(crate) fn place(data: &[u8], tag: Tag) -> Place {
    let body = data.get(tag.start..tag.start + tag.len).unwrap_or_default();
    let mut r = Reader::new(body, 0);
    if tag.code == PLACE_OBJECT {
        let id = r.u16();
        let depth = r.u16();
        let matrix = r.matrix();
        let color = (r.pos < body.len()).then(|| r.color_transform(false));
        return Place {
            depth,
            moves: false,
            id: Some(id),
            matrix: Some(matrix),
            color,
            ..Place::default()
        };
    }
    let flags = r.u8();
    let flags2 = if tag.code == PLACE_OBJECT3 { r.u8() } else { 0 };
    let mut out = Place {
        depth: r.u16(),
        moves: flags & 0x01 != 0,
        ..Place::default()
    };
    let has_id = flags & 0x02 != 0;
    if flags2 & 0x08 != 0 || (flags2 & 0x10 != 0 && has_id) {
        r.string();
    }
    if has_id {
        out.id = Some(r.u16());
    }
    if flags & 0x04 != 0 {
        out.matrix = Some(r.matrix());
    }
    if flags & 0x08 != 0 {
        out.color = Some(r.color_transform(true));
    }
    if flags & 0x10 != 0 {
        r.u16();
    }
    if flags & 0x20 != 0 {
        out.name = Some(r.string());
    }
    if flags & 0x40 != 0 {
        out.clip_depth = Some(r.u16());
    }
    if tag.code == PLACE_OBJECT3 {
        if flags2 & 0x01 != 0 {
            skip_filters(&mut r);
        }
        if flags2 & 0x02 != 0 {
            r.u8();
        }
        if flags2 & 0x04 != 0 {
            r.u8();
        }
        if flags2 & 0x20 != 0 {
            out.visible = Some(r.u8() != 0);
        }
    }
    out
}

/// Steps over a filter list, whose filters only change how things look, not where.
fn skip_filters(r: &mut Reader<'_>) {
    for _ in 0..r.u8() {
        match r.u8() {
            0 => r.skip(23),
            1 => r.skip(9),
            2 => r.skip(15),
            3 => r.skip(27),
            4 | 7 => {
                let colours = usize::from(r.u8());
                r.skip(colours * 5 + 19);
            }
            5 => {
                let (x, y) = (usize::from(r.u8()), usize::from(r.u8()));
                r.skip(8 + x * y * 4 + 5);
            }
            6 => r.skip(80),
            _ => {
                r.skip(usize::MAX / 2);
                return;
            }
        }
    }
}

/// The display list after the tags of frames `0..=frame` have run.
pub(crate) fn display_list(data: &[u8], tags: &[Tag], frame: u16) -> BTreeMap<u16, Placed> {
    let mut list: BTreeMap<u16, Placed> = BTreeMap::new();
    let mut at = 0u16;
    for &tag in tags {
        match tag.code {
            SHOW_FRAME => {
                if at == frame {
                    break;
                }
                at += 1;
            }
            PLACE_OBJECT | PLACE_OBJECT2 | PLACE_OBJECT3 => {
                let place = place(data, tag);
                let previous = list.get(&place.depth).filter(|_| place.moves).cloned();
                let Some(id) = place.id.or(previous.as_ref().map(|p| p.id)) else {
                    continue;
                };
                let keep = previous.unwrap_or(Placed {
                    id,
                    matrix: Matrix::IDENTITY,
                    color: None,
                    name: None,
                    clip_depth: None,
                    visible: true,
                });
                list.insert(
                    place.depth,
                    Placed {
                        id,
                        matrix: place.matrix.unwrap_or(keep.matrix),
                        color: place.color.or(keep.color),
                        name: place.name.or(keep.name),
                        clip_depth: place.clip_depth.or(keep.clip_depth),
                        visible: place.visible.unwrap_or(keep.visible),
                    },
                );
            }
            REMOVE_OBJECT => {
                let mut r = Reader::new(data, tag.start + 2);
                list.remove(&r.u16());
            }
            REMOVE_OBJECT2 => {
                let mut r = Reader::new(data, tag.start);
                list.remove(&r.u16());
            }
            _ => {}
        }
    }
    list
}

/// A whole movie, uncompressed, with where each character is defined.
#[derive(Debug)]
pub struct Movie {
    pub(crate) data: Vec<u8>,
    /// The stage, in twips.
    pub stage: Rect,
    pub(crate) root: Vec<Tag>,
    pub(crate) defs: HashMap<u16, Tag>,
    /// Bitmap characters in the order they are defined.
    pub(crate) bitmaps: Vec<u16>,
}

impl Movie {
    /// Reads a movie, inflating it first when it is zlib-compressed (`CWS`).
    pub fn parse(bytes: &[u8]) -> Result<Self, ReticleError> {
        let signature = bytes.get(..3).ok_or(ReticleError::NotSwf)?;
        let data = match signature {
            b"FWS" => bytes.to_vec(),
            b"CWS" => {
                let mut data = bytes.get(..8).ok_or(ReticleError::NotSwf)?.to_vec();
                flate2::read::ZlibDecoder::new(&bytes[8..])
                    .read_to_end(&mut data)
                    .map_err(|_| ReticleError::Truncated)?;
                data
            }
            _ => return Err(ReticleError::NotSwf),
        };
        let mut r = Reader::new(&data, 8);
        let stage = r.rect();
        r.skip(4);
        if r.overrun() {
            return Err(ReticleError::Truncated);
        }
        let root = tags(&data, r.pos, data.len());
        let mut defs = HashMap::new();
        let mut bitmaps = Vec::new();
        for &tag in &root {
            if matches!(
                tag.code,
                DEFINE_SHAPE
                    | DEFINE_SHAPE2
                    | DEFINE_SHAPE3
                    | DEFINE_SHAPE4
                    | DEFINE_SPRITE
                    | DEFINE_BITS_LOSSLESS
                    | DEFINE_BITS_LOSSLESS2
            ) && tag.len >= 2
            {
                let id = u16::from_le_bytes([data[tag.start], data[tag.start + 1]]);
                if matches!(tag.code, DEFINE_BITS_LOSSLESS | DEFINE_BITS_LOSSLESS2) {
                    bitmaps.push(id);
                }
                defs.insert(id, tag);
            }
        }
        Ok(Self {
            data,
            stage,
            root,
            defs,
            bitmaps,
        })
    }

    /// The tags inside sprite `id`.
    pub(crate) fn sprite_tags(&self, id: u16) -> Option<Vec<Tag>> {
        let tag = self.defs.get(&id).filter(|tag| tag.code == DEFINE_SPRITE)?;
        Some(tags(&self.data, tag.start + 4, tag.start + tag.len))
    }

    /// The frame each label in sprite `id` names.
    pub(crate) fn labels(&self, id: u16) -> HashMap<String, u16> {
        let mut out = HashMap::new();
        let mut frame = 0u16;
        for tag in self.sprite_tags(id).unwrap_or_default() {
            match tag.code {
                SHOW_FRAME => frame += 1,
                FRAME_LABEL => {
                    out.entry(Reader::new(&self.data, tag.start).string())
                        .or_insert(frame);
                }
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Writes bit fields most significant bit first, as a movie stores them.
    #[derive(Default)]
    pub(crate) struct Bits {
        pub bytes: Vec<u8>,
        used: u8,
    }

    impl Bits {
        pub fn put(&mut self, value: i64, n: u32) -> &mut Self {
            for i in (0..n).rev() {
                if self.used == 0 {
                    self.bytes.push(0);
                }
                let bit = u8::from(value >> i & 1 == 1);
                if let Some(last) = self.bytes.last_mut() {
                    *last |= bit << (7 - self.used);
                }
                self.used = (self.used + 1) % 8;
            }
            self
        }

        pub fn align(&mut self) -> &mut Self {
            self.used = 0;
            self
        }

        pub fn bytes(&mut self, more: &[u8]) -> &mut Self {
            self.align();
            self.bytes.extend_from_slice(more);
            self
        }
    }

    pub(crate) fn tag(code: u16, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        if body.len() < 0x3F {
            out.extend((code << 6 | u16::try_from(body.len()).unwrap_or(0)).to_le_bytes());
        } else {
            out.extend((code << 6 | 0x3F).to_le_bytes());
            out.extend(u32::try_from(body.len()).unwrap_or(0).to_le_bytes());
        }
        out.extend_from_slice(body);
        out
    }

    /// A movie with a 100×50 pixel stage holding `body`'s tags.
    pub(crate) fn movie(body: &[u8]) -> Vec<u8> {
        let mut rect = Bits::default();
        rect.put(12, 5)
            .put(0, 12)
            .put(2000, 12)
            .put(0, 12)
            .put(1000, 12);
        let mut out = b"FWS\x0a".to_vec();
        out.extend([0; 4]);
        out.extend(&rect.bytes);
        out.extend([0, 30, 1, 0]);
        out.extend_from_slice(body);
        out.extend(tag(0, &[]));
        let len = u32::try_from(out.len()).unwrap_or(0);
        out[4..8].copy_from_slice(&len.to_le_bytes());
        out
    }

    #[test]
    fn bit_fields_read_most_significant_first() {
        let mut r = Reader::new(&[0b1011_0110, 0b1000_0000], 0);
        assert_eq!(r.ub(3), 0b101);
        assert_eq!(r.sb(3), -3);
        assert!(r.bit());
        assert_eq!(r.ub(3), 0b010);
        assert!(!r.overrun());
        r.align();
        assert_eq!(r.u8(), 0);
        assert!(r.overrun());
    }

    #[test]
    fn matrices_read_scale_rotation_and_translation() {
        let mut bits = Bits::default();
        // Scale 2 and 0.5, no rotation, translation (-20, 40) twips.
        bits.put(1, 1).put(19, 5).put(2 << 16, 19).put(1 << 15, 19);
        bits.put(0, 1).put(7, 5).put(-20, 7).put(40, 7);
        let m = Reader::new(&bits.bytes, 0).matrix();
        assert_eq!(
            (m.a, m.b, m.c, m.d, m.tx, m.ty),
            (2.0, 0.0, 0.0, 0.5, -20.0, 40.0)
        );
        let inverse = m.invert().expect("invertible");
        let (x, y) = inverse.apply(m.apply(3.0, 4.0).0, m.apply(3.0, 4.0).1);
        assert!((x - 3.0).abs() < 1e-9 && (y - 4.0).abs() < 1e-9);
    }

    #[test]
    fn color_transforms_read_mult_and_add() {
        let mut bits = Bits::default();
        bits.put(1, 1).put(1, 1).put(10, 4);
        for value in [256, 256, 256, 128, 0, 0, 0, -255] {
            bits.put(value, 10);
        }
        let cx = Reader::new(&bits.bytes, 0).color_transform(true);
        assert_eq!(cx.mult, [1.0, 1.0, 1.0, 0.5]);
        assert_eq!(cx.add[3], -255.0);
        assert!(cx.hides());
        assert!(cx.alpha_only());
        assert!(
            ColorTransform {
                mult: [1.0, 1.0, 1.0, 0.0],
                add: [0.0; 4]
            }
            .hides()
        );
    }

    #[test]
    fn tags_read_short_and_long_headers() {
        let mut data = tag(9, &[1, 2, 3]);
        data.extend(tag(39, &[0; 70]));
        data.extend(tag(0, &[]));
        data.extend(tag(1, &[]));
        let found = tags(&data, 0, data.len());
        let codes: Vec<_> = found.iter().map(|t| (t.code, t.len)).collect();
        assert_eq!(codes, [(9, 3), (39, 70), (0, 0)]);
        assert_eq!(found[1].start, 5 + 6);
    }

    #[test]
    fn compressed_movies_inflate() {
        use std::io::Write;
        let plain = movie(&tag(1, &[]));
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&plain[8..]).expect("zlib");
        let mut packed = b"CWS".to_vec();
        packed.extend_from_slice(&plain[3..8]);
        packed.extend(encoder.finish().expect("zlib"));
        let parsed = Movie::parse(&packed).expect("movie");
        assert_eq!(
            parsed.stage,
            Rect {
                x_min: 0,
                x_max: 2000,
                y_min: 0,
                y_max: 1000
            }
        );
        assert_eq!(parsed.root.first().map(|t| t.code), Some(SHOW_FRAME));
        assert!(matches!(Movie::parse(b"GIF89a"), Err(ReticleError::NotSwf)));
    }

    fn place2(flags: u8, depth: u16, rest: &[u8]) -> Vec<u8> {
        let mut body = vec![flags];
        body.extend(depth.to_le_bytes());
        body.extend_from_slice(rest);
        tag(PLACE_OBJECT2, &body)
    }

    #[test]
    fn display_lists_follow_places_moves_and_removes() {
        // Frame 0: character 5 at depth 1 named "a", a mask at depth 2 clipping to depth 3.
        // Frame 1: depth 1 moves to (20, 0) twips; depth 2 removed.
        let mut tags_bytes = Vec::new();
        let mut rest = 5u16.to_le_bytes().to_vec();
        rest.extend(b"a\0");
        tags_bytes.extend(place2(0x22, 1, &rest));
        let mut rest = 6u16.to_le_bytes().to_vec();
        rest.extend(3u16.to_le_bytes());
        tags_bytes.extend(place2(0x42, 2, &rest));
        tags_bytes.extend(tag(SHOW_FRAME, &[]));
        let mut bits = Bits::default();
        bits.put(0, 1).put(0, 1).put(6, 5).put(20, 6).put(0, 6);
        tags_bytes.extend(place2(0x05, 1, &bits.bytes));
        tags_bytes.extend(tag(REMOVE_OBJECT2, &2u16.to_le_bytes()));
        tags_bytes.extend(tag(SHOW_FRAME, &[]));
        let all = tags(&tags_bytes, 0, tags_bytes.len());

        let first = display_list(&tags_bytes, &all, 0);
        assert_eq!(first.len(), 2);
        assert_eq!(first[&1].name.as_deref(), Some("a"));
        assert_eq!(first[&2].clip_depth, Some(3));

        let second = display_list(&tags_bytes, &all, 1);
        assert_eq!(second.len(), 1);
        assert_eq!((second[&1].id, second[&1].matrix.tx), (5, 20.0));
        assert_eq!(second[&1].name.as_deref(), Some("a"));
    }

    #[test]
    fn place_object3_reads_past_filters_to_visibility() {
        let mut body = vec![0x02, 0x21];
        body.extend(4u16.to_le_bytes());
        body.extend(9u16.to_le_bytes());
        body.extend([1, 1]);
        body.extend([0; 9]);
        body.push(0);
        body.extend([0; 4]);
        let found = place(
            &body_tag(PLACE_OBJECT3, &body),
            Tag {
                code: PLACE_OBJECT3,
                start: 2,
                len: body.len(),
            },
        );
        assert_eq!(
            (found.depth, found.id, found.visible),
            (4, Some(9), Some(false))
        );
    }

    fn body_tag(code: u16, body: &[u8]) -> Vec<u8> {
        tag(code, body)
    }

    #[test]
    fn sprite_labels_name_frames() {
        let mut inner = tag(SHOW_FRAME, &[]);
        inner.extend(tag(FRAME_LABEL, b"Hip\0"));
        inner.extend(tag(SHOW_FRAME, &[]));
        inner.extend(tag(0, &[]));
        let mut body = 7u16.to_le_bytes().to_vec();
        body.extend(2u16.to_le_bytes());
        body.extend(inner);
        let parsed = Movie::parse(&movie(&tag(DEFINE_SPRITE, &body))).expect("movie");
        assert_eq!(parsed.labels(7).get("Hip"), Some(&1));
        assert!(parsed.labels(8).is_empty());
    }
}
