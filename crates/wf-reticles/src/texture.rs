//! Decoding the game's textures to PNG.
//!
//! A texture's header, in `H.Texture`, holds its path, a properties string, then a marker
//! `a3 00 00 00`, the number of mip levels in its `B.Texture` body, the number of larger levels
//! kept apart in `F.Texture`, a flag byte of 1, the format (0 or 1 for BC1, 3 for BC3), a
//! count of 32-bit words to step over, and then the full width and height as 16-bit numbers.
//! Either body holds its levels smallest first, so the largest is at the end: `B.Texture` the
//! whole chain from the size below the `F.Texture` levels down to 1×1, `F.Texture` only those
//! larger levels. When the format byte is one this doesn't know, or its levels don't add up to
//! the body's length, the format is the one of BC3, BC1 and 8-bit alpha that, at the expected
//! size or halved a few times, gives levels adding up to it.

use crate::ReticleError;

const MARKER: [u8; 4] = [0xA3, 0, 0, 0];
const MAX_SIDE: u16 = 8192;

/// Pixel formats the HUD's textures come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// 16-byte blocks of 4×4 pixels with interpolated alpha.
    Bc3,
    /// 8-byte blocks of 4×4 pixels, opaque or with 1-bit alpha.
    Bc1,
    /// One byte of alpha per pixel, drawn white.
    Alpha8,
}

impl Format {
    /// Bytes for a level of `w`×`h` pixels.
    fn level_len(self, w: usize, h: usize) -> usize {
        match self {
            Self::Bc3 => w.div_ceil(4) * h.div_ceil(4) * 16,
            Self::Bc1 => w.div_ceil(4) * h.div_ceil(4) * 8,
            Self::Alpha8 => w * h,
        }
    }
}

/// RGBA pixels, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Image {
    /// Whether every pixel is the same colour.
    pub fn is_solid(&self) -> bool {
        let pixels = self.rgba.as_chunks::<4>().0;
        pixels.iter().all(|pixel| pixels.first() == Some(pixel))
    }
}

/// What a texture header says about its pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub width: u16,
    pub height: u16,
    /// How many of the largest levels are in `F.Texture` rather than `B.Texture`.
    pub full_levels: u8,
    pub format: Option<Format>,
}

impl Header {
    pub fn parse(head: &[u8]) -> Option<Self> {
        let path_len =
            usize::try_from(u32::from_le_bytes(head.get(0x14..0x18)?.try_into().ok()?)).ok()?;
        let mut from = 0x18 + path_len;
        loop {
            let at = from + head.get(from..)?.windows(4).position(|w| w == MARKER)?;
            let words = usize::from(*head.get(at + 8)?);
            let field = |offset: usize| {
                head.get(at + offset..at + offset + 2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
            };
            if let (Some(&1), Some(width), Some(height)) = (
                head.get(at + 6),
                field(12 + 4 * words),
                field(14 + 4 * words),
            ) && (1..=MAX_SIDE).contains(&width)
                && (1..=MAX_SIDE).contains(&height)
            {
                return Some(Self {
                    width,
                    height,
                    full_levels: *head.get(at + 5)?,
                    format: match head.get(at + 7) {
                        Some(0 | 1) => Some(Format::Bc1),
                        Some(3) => Some(Format::Bc3),
                        _ => None,
                    },
                });
            }
            from = at + 1;
        }
    }

    /// The size of the largest level in a body: full size for `F.Texture`, otherwise below
    /// the levels kept there.
    fn top(self, full: bool) -> (usize, usize) {
        let shift = if full { 0 } else { u32::from(self.full_levels) };
        let side = |n: u16| (usize::from(n) >> shift.min(15)).max(1);
        (side(self.width), side(self.height))
    }
}

/// The size of each mip level from `w`×`h` down to 1×1, largest first.
fn levels(w: usize, h: usize) -> Vec<(usize, usize)> {
    let (mut w, mut h) = (w.max(1), h.max(1));
    let mut out = vec![(w, h)];
    while w > 1 || h > 1 {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        out.push((w, h));
    }
    out
}

/// Whether `len` bytes are the largest level of `w`×`h` in `format` and some or all of the
/// levels below it.
fn holds(format: Format, w: usize, h: usize, len: usize) -> bool {
    let mut total = 0;
    levels(w, h).into_iter().any(|(lw, lh)| {
        total += format.level_len(lw, lh);
        total == len
    })
}

/// The format and size of the largest level in a body of `len` bytes for a texture whose
/// largest level should be `w`×`h`, trying smaller sizes in case it is not.
pub fn identify(w: usize, h: usize, len: usize) -> Option<(Format, usize, usize)> {
    for shift in 0..6 {
        let (sw, sh) = ((w >> shift).max(1), (h >> shift).max(1));
        for format in [Format::Bc3, Format::Bc1, Format::Alpha8] {
            if holds(format, sw, sh, len) {
                return Some((format, sw, sh));
            }
        }
    }
    None
}

/// Decodes a texture's largest level from its header and a body, from `F.Texture` when
/// `full`, otherwise from `B.Texture`.
pub fn decode(head: &[u8], body: &[u8], full: bool) -> Result<Image, ReticleError> {
    let header = Header::parse(head).ok_or(ReticleError::Texture)?;
    let (w, h) = header.top(full);
    let (format, width, height) = header
        .format
        .filter(|&format| holds(format, w, h, body.len()))
        .map(|format| (format, w, h))
        .or_else(|| identify(w, h, body.len()))
        .ok_or(ReticleError::Texture)?;
    let top = &body[body.len() - format.level_len(width, height)..];
    Ok(Image {
        width,
        height,
        rgba: match format {
            Format::Bc3 => blocks(top, width, height, 16, bc3_block),
            Format::Bc1 => blocks(top, width, height, 8, bc1_block),
            Format::Alpha8 => top.iter().flat_map(|&a| [255, 255, 255, a]).collect(),
        },
    })
}

/// Decodes block-compressed pixels, each block giving 16 RGBA pixels in rows of 4.
fn blocks(
    data: &[u8],
    width: usize,
    height: usize,
    block_len: usize,
    block: fn(&[u8]) -> [[u8; 4]; 16],
) -> Vec<u8> {
    let across = width.div_ceil(4);
    let mut out = vec![0u8; width * height * 4];
    for (index, bytes) in data.chunks_exact(block_len).enumerate() {
        let (bx, by) = (index % across * 4, index / across * 4);
        for (pixel, rgba) in block(bytes).iter().enumerate() {
            let (x, y) = (bx + pixel % 4, by + pixel / 4);
            if x < width && y < height {
                let at = (y * width + x) * 4;
                out[at..at + 4].copy_from_slice(rgba);
            }
        }
    }
    out
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a weighted mean of bytes is a byte"
)]
fn mix(a: u8, b: u8, wa: u32, wb: u32) -> u8 {
    let total = wa + wb;
    ((u32::from(a) * wa + u32::from(b) * wb + total / 2) / total) as u8
}

fn rgb565(c: u16) -> [u8; 3] {
    let expand = |value: u16, bits: u32| {
        let max = (1u32 << bits) - 1;
        u8::try_from((u32::from(value) * 255 + max / 2) / max).unwrap_or(u8::MAX)
    };
    [
        expand(c >> 11, 5),
        expand(c >> 5 & 0x3F, 6),
        expand(c & 0x1F, 5),
    ]
}

/// A BC1 colour block. With its first colour not above its second, the block has three
/// colours and see-through black.
fn colour_block(bytes: &[u8], four: bool) -> [[u8; 4]; 16] {
    let c0 = u16::from_le_bytes([bytes[0], bytes[1]]);
    let c1 = u16::from_le_bytes([bytes[2], bytes[3]]);
    let (a, b) = (rgb565(c0), rgb565(c1));
    let blend = |wa, wb| {
        let [r, g, bl] = [0, 1, 2].map(|i| mix(a[i], b[i], wa, wb));
        [r, g, bl, 255]
    };
    let palette = if four || c0 > c1 {
        [
            [a[0], a[1], a[2], 255],
            [b[0], b[1], b[2], 255],
            blend(2, 1),
            blend(1, 2),
        ]
    } else {
        [
            [a[0], a[1], a[2], 255],
            [b[0], b[1], b[2], 255],
            blend(1, 1),
            [0, 0, 0, 0],
        ]
    };
    let bits = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    std::array::from_fn(|pixel| palette[(bits >> (pixel * 2) & 3) as usize])
}

fn bc1_block(bytes: &[u8]) -> [[u8; 4]; 16] {
    colour_block(bytes, false)
}

fn bc3_block(bytes: &[u8]) -> [[u8; 4]; 16] {
    let (a0, a1) = (bytes[0], bytes[1]);
    let mut alphas = [a0, a1, 0, 0, 0, 0, 0, 255];
    let between: u32 = if a0 > a1 { 7 } else { 5 };
    for (slot, step) in alphas[2..].iter_mut().zip(1..between) {
        *slot = mix(a0, a1, between - step, step);
    }
    let alpha_bits = bytes[2..8]
        .iter()
        .rev()
        .fold(0u64, |bits, &byte| bits << 8 | u64::from(byte));
    let mut pixels = colour_block(&bytes[8..16], true);
    for (pixel, rgba) in pixels.iter_mut().enumerate() {
        rgba[3] = alphas[(alpha_bits >> (pixel * 3) & 7) as usize];
    }
    pixels
}

/// The image as a PNG.
pub fn png(image: &Image) -> Result<Vec<u8>, ReticleError> {
    let mut out = Vec::new();
    let size = |n: usize| u32::try_from(n).map_err(|_| ReticleError::Texture);
    let mut encoder = png::Encoder::new(&mut out, size(image.width)?, size(image.height)?);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&image.rgba))
        .map_err(|error| ReticleError::Png(error.to_string()))?;
    Ok(out)
}

/// A PNG as a `data:` URI.
pub fn data_uri(png: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(22 + png.len().div_ceil(3) * 4);
    out.push_str("data:image/png;base64,");
    for chunk in png.chunks(3) {
        let bytes = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from(bytes[0]) << 16 | u32::from(bytes[1]) << 8 | u32::from(bytes[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A texture header: `format` 3 for BC3, 0 for BC1, `full_levels` kept in `F.Texture`.
    fn header(w: u16, h: u16, format: u8, full_levels: u8) -> Vec<u8> {
        let path = b"/Temp/SWF/x_fa.png";
        let mut out = vec![0u8; 0x14];
        out.extend(u32::try_from(path.len()).expect("len").to_le_bytes());
        out.extend(path);
        out.extend([0, 0, 0, 0]);
        out.extend(MARKER);
        out.extend([8, full_levels, 1, format]);
        if full_levels > 0 {
            out.extend([1, 0, 0, 0, 0xEE, 0x14, 0, 0]);
        } else {
            out.extend([0, 0, 0, 0]);
        }
        out.extend(w.to_le_bytes());
        out.extend(h.to_le_bytes());
        out.extend([0; 12]);
        out
    }

    #[test]
    fn headers_give_size_format_and_full_levels() {
        assert_eq!(
            Header::parse(&header(128, 32, 3, 0)),
            Some(Header {
                width: 128,
                height: 32,
                full_levels: 0,
                format: Some(Format::Bc3)
            })
        );
        assert_eq!(
            Header::parse(&header(512, 256, 0, 2)),
            Some(Header {
                width: 512,
                height: 256,
                full_levels: 2,
                format: Some(Format::Bc1)
            })
        );
        assert_eq!(Header::parse(&header(0, 32, 3, 0)), None);
        assert_eq!(Header::parse(b"short"), None);
    }

    #[test]
    fn formats_come_from_the_chain_length() {
        // 128×32 BC3, every level: 4096 + 1024 + 256 + 64 + 32 + 16 + 16 + 16.
        assert_eq!(identify(128, 32, 5520), Some((Format::Bc3, 128, 32)));
        // 4×4 BC1: three 8-byte levels.
        assert_eq!(identify(4, 4, 24), Some((Format::Bc1, 4, 4)));
        // A 256×256 texture whose body starts at 128×128 BC3.
        assert_eq!(identify(256, 256, 21_872), Some((Format::Bc3, 128, 128)));
        // A 512×512 texture's two largest BC3 levels, as `F.Texture` keeps them.
        assert_eq!(identify(512, 512, 327_680), Some((Format::Bc3, 512, 512)));
        assert_eq!(identify(64, 64, 7), None);
    }

    #[test]
    fn bodies_decode_at_the_size_the_header_puts_them() {
        // 512×512 BC3 with two levels in `F.Texture`: `B.Texture` starts at 128×128.
        let head = header(512, 512, 3, 2);
        assert_eq!(
            decode(&head, &vec![0; 21_872], false).map(|i| i.width).ok(),
            Some(128)
        );
        assert_eq!(
            decode(&head, &vec![0; 327_680], true).map(|i| i.width).ok(),
            Some(512)
        );
        // A body the header's format can't account for falls back to its length: 8×2 alpha.
        let head = header(8, 2, 9, 0);
        let image = decode(&head, &[7; 16 + 4 + 1 + 1], false).expect("alpha");
        assert_eq!(image.rgba[..4], [255, 255, 255, 7]);
    }

    #[test]
    fn bc1_blocks_decode_with_cutout_alpha() {
        // White then black, c0 > c1: four opaque colours; first pixel white, second black.
        let mut block = [0xFF, 0xFF, 0, 0, 0b0100, 0, 0, 0];
        let pixels = bc1_block(&block);
        assert_eq!(pixels[0], [255, 255, 255, 255]);
        assert_eq!(pixels[1], [0, 0, 0, 255]);
        // Swapped so c0 <= c1: index 3 is see-through.
        block = [0, 0, 0xFF, 0xFF, 0b1111, 0, 0, 0];
        let pixels = bc1_block(&block);
        assert_eq!(pixels[0], [0, 0, 0, 0]);
        assert_eq!(pixels[1], [0, 0, 0, 0]);
        assert_eq!(pixels[2], [0, 0, 0, 255]);
    }

    #[test]
    fn bc3_blocks_decode_alpha() {
        let mut block = [0u8; 16];
        block[0] = 255;
        let alpha_bits: u64 = (4..16).fold(0, |bits, pixel| bits | 1 << (pixel * 3));
        block[2..8].copy_from_slice(&alpha_bits.to_le_bytes()[..6]);
        block[8..10].copy_from_slice(&0xFFFFu16.to_le_bytes());
        let pixels = bc3_block(&block);
        assert_eq!(pixels[0], [255, 255, 255, 255]);
        assert_eq!(pixels[15][3], 0);
    }

    #[test]
    fn non_square_textures_decode_their_largest_level() {
        // 8×4 BC1 with every level: 2 blocks, then 1 block for 4×2, 2×1 and 1×1.
        let mut body = vec![0u8; 8 * 3];
        body.extend([0xFF, 0xFF, 0, 0, 0, 0, 0, 0]);
        body.extend([0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
        let image = decode(&header(8, 4, 0, 0), &body, false).expect("decodes");
        assert_eq!((image.width, image.height), (8, 4));
        assert_eq!(image.rgba[..4], [255, 255, 255, 255]);
        assert_eq!(image.rgba[4 * 4..4 * 4 + 4], [0, 0, 0, 0]);
        assert!(!image.is_solid());
        assert!(
            Image {
                width: 1,
                height: 2,
                rgba: vec![9; 8]
            }
            .is_solid()
        );
        let png = png(&image).expect("png");
        assert_eq!(&png[1..4], b"PNG");
    }

    #[test]
    fn data_uris_are_base64() {
        assert_eq!(data_uri(b"Man"), "data:image/png;base64,TWFu");
        assert_eq!(data_uri(b"Ma"), "data:image/png;base64,TWE=");
        assert_eq!(data_uri(b"M"), "data:image/png;base64,TQ==");
    }
}
