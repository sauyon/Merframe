//! Which game texture stands in for each of a movie's bitmaps.
//!
//! The game strips every bitmap out of its movies, leaving 2×1 placeholders, and keeps the
//! pixels as textures under `/Temp/SWF/`. The movie's header file, in `H.AnimRetarget`, lists
//! them: after the movie's path (and the paths of movies it imports) and a properties string
//! come a version, the movies it imports
//! with the textures each of those uses, a few zero words, then the movie's own list. Each
//! entry there is the reciprocal of the bitmap's width and height as floats, twelve zero bytes,
//! the texture's path and a zero word.
//!
//! The list runs in the order the bitmaps are defined, but can hold more than the movie has:
//! font textures, and in the HUD three leading entries for no bitmap. So bitmaps are lined up
//! with the `/Temp/SWF/` entries by size, the size each bitmap was drawn at being read off the
//! shapes that fill with it, keeping the order and, where sizes don't decide, the latest
//! entries.

/// One texture in a movie's own list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texture {
    pub path: String,
    /// The bitmap's width and height in pixels, as the movie draws it.
    pub size: (u32, u32),
}

const MAX_ENTRIES: u32 = 4096;
const MAX_PATH: u32 = 1024;
const VERSION: u32 = 9;

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn f32_at(bytes: &[u8], at: usize) -> Option<f32> {
    u32_at(bytes, at).map(f32::from_bits)
}

/// A length-prefixed string at `at`, and where it ends.
fn string_at(bytes: &[u8], at: usize) -> Option<(String, usize)> {
    let len = u32_at(bytes, at).filter(|&len| len <= MAX_PATH)?;
    let start = at + 4;
    let end = start + usize::try_from(len).ok()?;
    let text = std::str::from_utf8(bytes.get(start..end)?).ok()?;
    Some((text.to_owned(), end))
}

/// The movie's own texture list from its header file.
pub fn textures(head: &[u8]) -> Option<Vec<Texture>> {
    let mut at = 0x14;
    for _ in 0..u32_at(head, 0x10)?.min(MAX_ENTRIES) {
        at = string_at(head, at)?.1;
    }
    let props_len = usize::try_from(u32_at(head, at)?).ok()?;
    // The properties end with a zero byte their length doesn't count.
    at += 4 + props_len + 1;
    if u32_at(head, at)? != VERSION {
        return None;
    }
    let imports = u32_at(head, at + 4)?;
    at += 8;
    for _ in 0..imports.min(MAX_ENTRIES) {
        let (_, end) = string_at(head, at)?;
        let count = u32_at(head, end)?.min(MAX_ENTRIES);
        at = end + 4;
        for _ in 0..count {
            at = string_at(head, at)?.1;
        }
    }
    // The zero words before the list differ in number; the list is the first that reads whole.
    (0..=6)
        .find_map(|skip| own_list(head, at + skip * 4))
        .or(Some(Vec::new()))
}

fn own_list(head: &[u8], mut at: usize) -> Option<Vec<Texture>> {
    let count = u32_at(head, at).filter(|&n| n > 0 && n <= MAX_ENTRIES)?;
    at += 4;
    let mut out = Vec::new();
    for _ in 0..count {
        let (u, v) = (f32_at(head, at)?, f32_at(head, at + 4)?);
        let (path, end) = string_at(head, at + 20)?;
        if !path.starts_with('/') || u32_at(head, end)? != 0 {
            return None;
        }
        let side = |scale: f32| {
            if scale > 0.0 && scale <= 1.0 {
                let side = (1.0 / scale).round();
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a positive side under 2^24"
                )]
                Some(side as u32)
            } else {
                None
            }
        };
        out.push(Texture {
            path,
            size: (side(u).unwrap_or(0), side(v).unwrap_or(0)),
        });
        at = end + 4;
    }
    Some(out)
}

/// For each bitmap, given the sizes it is drawn at (empty when no shape says), the index in
/// `textures` of the one standing in for it. Only `/Temp/SWF/` textures are candidates.
pub fn assign(bitmaps: &[Vec<(u32, u32)>], textures: &[Texture]) -> Vec<Option<usize>> {
    let candidates: Vec<usize> = textures
        .iter()
        .enumerate()
        .filter(|(_, t)| t.path.starts_with("/Temp/SWF/"))
        .map(|(i, _)| i)
        .collect();
    let (n, m) = (bitmaps.len(), candidates.len());
    if n == 0 {
        return Vec::new();
    }
    if m < n {
        // Too few to place them all: give the last bitmaps the entries there are.
        let mut out = vec![None; n - m];
        out.extend(candidates.into_iter().map(Some));
        return out;
    }
    let matches =
        |i: usize, j: usize| u32::from(bitmaps[i].contains(&textures[candidates[j]].size));
    // best[i][j]: most size matches lining up bitmaps i.. with candidates j.., in order.
    let mut best = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let room = m - j >= n - i;
            if !room {
                continue;
            }
            let take = matches(i, j) + best[i + 1][j + 1];
            let skip = if m - j > n - i { best[i][j + 1] } else { 0 };
            best[i][j] = take.max(skip);
        }
    }
    // Walk forward, skipping a candidate whenever that loses nothing, so ties go to later ones.
    let mut out = Vec::with_capacity(n);
    let mut j = 0;
    for (i, row) in best.iter().enumerate().take(n) {
        while m - j > n - i && row[j + 1] >= row[j] {
            j += 1;
        }
        out.push(Some(candidates[j]));
        j += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn string(text: &str) -> Vec<u8> {
        let mut out = u32::try_from(text.len())
            .expect("len")
            .to_le_bytes()
            .to_vec();
        out.extend(text.as_bytes());
        out
    }

    fn entry(w: f32, h: f32, path: &str) -> Vec<u8> {
        let mut out = (1.0 / w).to_le_bytes().to_vec();
        out.extend((1.0 / h).to_le_bytes());
        out.extend([0; 12]);
        out.extend(string(path));
        out.extend([0; 4]);
        out
    }

    fn head(imports: &[(&str, &[&str])], zeros: usize, own: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![0u8; 0x10];
        out.extend(1u32.to_le_bytes());
        out.extend(string("/Lotus/Interface/X.swf"));
        out.extend(string("IsHud=1\n"));
        out.push(0);
        out.extend(VERSION.to_le_bytes());
        out.extend(u32::try_from(imports.len()).expect("len").to_le_bytes());
        for (path, textures) in imports {
            out.extend(string(path));
            out.extend(u32::try_from(textures.len()).expect("len").to_le_bytes());
            for texture in *textures {
                out.extend(string(texture));
            }
        }
        out.extend(vec![0; zeros]);
        out.extend(u32::try_from(own.len()).expect("len").to_le_bytes());
        for e in own {
            out.extend(e);
        }
        out.extend(b"Instance=4294967295\n\0");
        out
    }

    #[test]
    fn own_lists_read_with_or_without_imports() {
        let own = [
            entry(128.0, 32.0, "/Temp/SWF/a_fa.png"),
            entry(1.0, 1.0, "/Temp/FontCache/F_en_sdf.png"),
        ];
        for (imports, zeros) in [
            (&[][..], 16),
            (&[("/Lotus/Lib.swf", &["/Temp/SWF/l.png"][..])][..], 12),
        ] {
            let found = textures(&head(imports, zeros, &own)).expect("list");
            assert_eq!(
                found,
                [
                    Texture {
                        path: "/Temp/SWF/a_fa.png".into(),
                        size: (128, 32)
                    },
                    Texture {
                        path: "/Temp/FontCache/F_en_sdf.png".into(),
                        size: (1, 1)
                    },
                ]
            );
        }
        assert_eq!(textures(&head(&[], 16, &[])), Some(Vec::new()));
    }

    fn texture(path: &str, size: (u32, u32)) -> Texture {
        Texture {
            path: path.into(),
            size,
        }
    }

    #[test]
    fn bitmaps_line_up_by_size_skipping_extra_entries() {
        let list = [
            texture("/Temp/SWF/extra.png", (256, 256)),
            texture("/Temp/SWF/extra.png", (256, 256)),
            texture("/Temp/SWF/a.png", (128, 16)),
            texture("/Temp/SWF/b.png", (64, 64)),
            texture("/Temp/SWF/c.png", (256, 256)),
            texture("/Temp/FontCache/f.png", (1, 1)),
        ];
        let bitmaps = [vec![(128, 16)], vec![], vec![(256, 256)]];
        assert_eq!(assign(&bitmaps, &list), [Some(2), Some(3), Some(4)]);
        // With nothing to go on, the last entries are taken.
        assert_eq!(assign(&[vec![], vec![]], &list), [Some(3), Some(4)]);
        // Too few entries: the earliest bitmaps go without.
        assert_eq!(
            assign(&[vec![], vec![], vec![], vec![], vec![]], &list[..3]),
            [None, None, Some(0), Some(1), Some(2)]
        );
    }
}
