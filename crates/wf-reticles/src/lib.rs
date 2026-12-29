//! Warframe's crosshairs, drawn as SVG from the Flash movies in the game's content cache.
//!
//! The HUD movie, `/Lotus/Interface/HudRedux.swf`, holds the default reticle, whose states
//! (hip fire, aiming, melee, the dot alone) are picked by which frame each named part shows,
//! plus the recoil and custom reticles. Weapons with their own crosshair use a movie under
//! `/Lotus/Interface/SpecialReticles/`, drawn whole on its stage. Movies live in
//! `B.AnimRetarget`, each with a header file in `H.AnimRetarget` listing the textures that
//! stand in for its bitmaps, which are in `H.Texture` and `F.Texture` or `B.Texture`.

pub mod manifest;
pub mod render;
pub mod shape;
pub mod swf;
pub mod texture;

use std::collections::HashMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

use wf_cache::Package;

pub use render::{Bitmap, Drawing};
pub use swf::{Frame, Movie};

#[derive(Debug, thiserror::Error)]
pub enum ReticleError {
    #[error("not a Flash movie")]
    NotSwf,
    #[error("the movie is cut short")]
    Truncated,
    #[error("not a texture this can decode")]
    Texture,
    #[error("encoding a PNG failed: {0}")]
    Png(String),
    #[error("the cache has no {0}")]
    Missing(String),
    #[error(transparent)]
    Cache(#[from] wf_cache::CacheError),
}

pub type Result<T> = std::result::Result<T, ReticleError>;

const HUD: &str = "/Lotus/Interface/HudRedux.swf";
const SPECIAL: &str = "/Lotus/Interface/SpecialReticles/";
/// How much of `EE.log` to read for the cache folder, which the game names as it starts.
const LOG_HEAD: usize = 64 * 1024;
/// The default reticle's half-width in its own pixels, as drawn in a centred view.
const CENTRED_HALF: f64 = 50.0;

/// Where the game writes `EE.log` on this machine, if there is a place for it.
pub fn default_log() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(Path::new(&base).join("Warframe").join("EE.log"))
}

/// The cache folder named at the start of the log at `log`.
pub fn cache_dir_from_log(log: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(log).ok()?;
    let head = &bytes[..bytes.len().min(LOG_HEAD)];
    wf_cache::cache_dir(&String::from_utf8_lossy(head))
}

/// The packages the reticles are read from.
#[derive(Debug)]
pub struct Cache {
    movies: Package,
    movie_heads: Package,
    texture_heads: Package,
    /// Full-size bodies first, then the reduced ones every texture has, each marked whether
    /// it is the full-size package.
    texture_bodies: Vec<(Package, bool)>,
}

/// A movie with its bitmaps resolved.
#[derive(Debug)]
pub struct Loaded {
    pub movie: Movie,
    pub bitmaps: HashMap<u16, Bitmap>,
    /// What went wrong resolving bitmaps, one line each.
    pub problems: Vec<String>,
}

impl Cache {
    pub fn open(dir: &Path) -> Result<Self> {
        let mut texture_bodies = Vec::new();
        if let Ok(full) = Package::open(dir, "F.Texture") {
            texture_bodies.push((full, true));
        }
        texture_bodies.push((Package::open(dir, "B.Texture")?, false));
        Ok(Self {
            movies: Package::open(dir, "B.AnimRetarget")?,
            movie_heads: Package::open(dir, "H.AnimRetarget")?,
            texture_heads: Package::open(dir, "H.Texture")?,
            texture_bodies,
        })
    }

    /// Paths of every special reticle movie, sorted.
    pub fn special_reticles(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .movies
            .paths()
            .filter(|p| {
                p.starts_with(SPECIAL)
                    && Path::new(p)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("swf"))
            })
            .map(str::to_owned)
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }

    /// A texture decoded to a PNG `data:` URI, and whether every pixel is the same colour.
    pub fn texture(&self, path: &str) -> Result<(String, bool)> {
        let head = self
            .texture_heads
            .read(path)?
            .ok_or_else(|| ReticleError::Missing(format!("texture header {path}")))?;
        let mut last = ReticleError::Missing(format!("texture body {path}"));
        for (bodies, full) in &self.texture_bodies {
            if let Some(body) = bodies.read(path)? {
                match texture::decode(&head, &body, *full) {
                    Ok(image) => {
                        return Ok((texture::data_uri(&texture::png(&image)?), image.is_solid()));
                    }
                    Err(error) => last = error,
                }
            }
        }
        Err(last)
    }

    /// The movie at `path` with the textures standing in for its bitmaps.
    pub fn load(&self, path: &str) -> Result<Loaded> {
        let bytes = self
            .movies
            .read(path)?
            .ok_or_else(|| ReticleError::Missing(path.to_owned()))?;
        let movie = Movie::parse(&bytes)?;
        let mut problems = Vec::new();
        let list = if let Some(head) = self.movie_heads.read(path)? {
            manifest::textures(&head).unwrap_or_else(|| {
                problems.push("its header's texture list didn't read".to_owned());
                Vec::new()
            })
        } else {
            problems.push("it has no header file".to_owned());
            Vec::new()
        };
        let drawn = drawn_sizes(&movie);
        let sizes: Vec<Vec<(u32, u32)>> = movie
            .bitmaps
            .iter()
            .map(|id| drawn.get(id).cloned().unwrap_or_default())
            .collect();
        let assigned = manifest::assign(&sizes, &list);
        let mut bitmaps = HashMap::new();
        for ((&id, choice), drawn) in movie.bitmaps.iter().zip(assigned).zip(&sizes) {
            let Some(texture) = choice.and_then(|i| list.get(i)) else {
                if let Some(bitmap) = own_bitmap(&movie, id) {
                    bitmaps.insert(id, bitmap);
                } else {
                    problems.push(format!("bitmap {id} has no texture listed"));
                }
                continue;
            };
            // A fill may show part of its bitmap, but never more than all of it.
            let (w, h) = texture.size;
            if drawn.iter().any(|&(dw, dh)| dw > w + 1 || dh > h + 1) {
                problems.push(format!(
                    "bitmap {id} is drawn at {drawn:?}, larger than {} at {:?}, so may be \
                     mismatched",
                    texture.path, texture.size
                ));
            }
            match self.texture(&texture.path) {
                Ok((uri, solid)) => {
                    let (w, h) = texture.size;
                    if solid {
                        problems.push(format!(
                            "bitmap {id}, {}: one plain colour, a quad the script likely draws \
                             a material or texture on (marked data-solid-texture)",
                            texture.path
                        ));
                    }
                    bitmaps.insert(
                        id,
                        Bitmap {
                            width: f64::from(w),
                            height: f64::from(h),
                            uri,
                            solid,
                        },
                    );
                }
                Err(error) => problems.push(format!("bitmap {id}, {}: {error}", texture.path)),
            }
        }
        Ok(Loaded {
            movie,
            bitmaps,
            problems,
        })
    }
}

/// A movie's own pixels for bitmap `id`, when it kept them rather than a placeholder.
fn own_bitmap(movie: &Movie, id: u16) -> Option<Bitmap> {
    use std::io::Read;
    let tag = movie.defs.get(&id)?;
    let body = movie.data.get(tag.start..tag.start + tag.len)?;
    let format = *body.get(2)?;
    let width = usize::from(u16::from_le_bytes([*body.get(3)?, *body.get(4)?]));
    let height = usize::from(u16::from_le_bytes([*body.get(5)?, *body.get(6)?]));
    if width * height <= 2 {
        return None;
    }
    let alpha = tag.code == swf::DEFINE_BITS_LOSSLESS2;
    let (colours, packed) = if format == 3 {
        (usize::from(*body.get(7)?) + 1, body.get(8..)?)
    } else {
        (0, body.get(7..)?)
    };
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(packed)
        .read_to_end(&mut raw)
        .ok()?;
    let mut rgba = Vec::with_capacity(width * height * 4);
    match format {
        3 => {
            let size = if alpha { 4 } else { 3 };
            let stride = (width + 3) & !3;
            for row in 0..height {
                for column in 0..width {
                    let index = usize::from(*raw.get(colours * size + row * stride + column)?);
                    let colour = raw.get(index * size..index * size + size)?;
                    let opacity = if alpha { colour[3] } else { 255 };
                    rgba.extend_from_slice(&[colour[0], colour[1], colour[2], opacity]);
                }
            }
        }
        5 => {
            for &[a, r, g, b] in raw.as_chunks::<4>().0.iter().take(width * height) {
                if alpha && a > 0 {
                    let un = |c: u8| u8::try_from(u32::from(c) * 255 / u32::from(a)).unwrap_or(255);
                    rgba.extend_from_slice(&[un(r), un(g), un(b), a]);
                } else {
                    rgba.extend_from_slice(&[r, g, b, if alpha { a } else { 255 }]);
                }
            }
        }
        _ => return None,
    }
    let image = texture::Image {
        width,
        height,
        rgba,
    };
    let png = texture::png(&image).ok()?;
    #[allow(clippy::cast_precision_loss, reason = "bitmap sides are 16-bit")]
    Some(Bitmap {
        width: width as f64,
        height: height as f64,
        uri: texture::data_uri(&png),
        solid: image.is_solid(),
    })
}

/// For each bitmap, the sizes its fills show it at, read off the shapes.
fn drawn_sizes(movie: &Movie) -> HashMap<u16, Vec<(u32, u32)>> {
    let mut out: HashMap<u16, Vec<(u32, u32)>> = HashMap::new();
    for tag in movie.defs.values() {
        let Some(parsed) = shape::parse(&movie.data, tag.code, tag.start + 2) else {
            continue;
        };
        for group in &parsed.groups {
            for (fill, edges) in &group.fills {
                if let shape::Fill::Bitmap { id, matrix, .. } = fill
                    && let Some(size) = shape::extent_under(edges, matrix)
                {
                    let sizes = out.entry(*id).or_default();
                    if !sizes.contains(&size) {
                        sizes.push(size);
                    }
                }
            }
        }
    }
    out
}

/// One crosshair drawn.
#[derive(Debug, Clone)]
pub struct Reticle {
    pub name: String,
    /// A file name stem: lowercase letters, digits and dashes.
    pub slug: String,
    /// Whether the SVG is the movie's whole stage (1920×1080 or so) rather than a reticle
    /// centred in `-50..50`, which the game draws 120 pixels wide at 1080p.
    pub stage: bool,
    pub svg: String,
}

/// Everything drawn, and what went wrong along the way, one line each.
#[derive(Debug, Default)]
pub struct Extraction {
    pub reticles: Vec<Reticle>,
    pub problems: Vec<String>,
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// `TempleGuitarReticle` as `Temple Guitar Reticle`, `ArchwingCannonHud` as
/// `Archwing Cannon HUD`, `1999InfShotgun` as `1999 Inf Shotgun`.
pub fn title(stem: &str) -> String {
    let chars: Vec<char> = stem.chars().collect();
    let mut words: Vec<String> = Vec::new();
    for (i, &c) in chars.iter().enumerate() {
        let previous = i.checked_sub(1).map(|j| chars[j]);
        let next = chars.get(i + 1);
        let starts = match previous {
            None => true,
            Some(p) => {
                (c.is_ascii_uppercase()
                    && (p.is_ascii_lowercase()
                        || p.is_ascii_digit()
                        || (p.is_ascii_uppercase() && next.is_some_and(char::is_ascii_lowercase))))
                    || (c.is_ascii_digit() && !p.is_ascii_digit())
            }
        };
        if starts || words.is_empty() {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut() {
            word.push(c);
        }
    }
    words
        .into_iter()
        .map(|w| if w == "Hud" { "HUD".to_owned() } else { w })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The character placed on the movie's own timeline under `name`.
fn root_instance(movie: &Movie, name: &str) -> Option<u16> {
    movie.root.iter().find_map(|&tag| {
        if !matches!(tag.code, swf::PLACE_OBJECT2 | swf::PLACE_OBJECT3) {
            return None;
        }
        let place = swf::place(&movie.data, tag);
        (place.name.as_deref() == Some(name))
            .then_some(place.id)
            .flatten()
    })
}

type Job = (&'static str, &'static str, Vec<(&'static str, Frame)>);

/// The HUD's reticles: a name, the instance on the HUD's timeline, and the frame overrides.
fn hud_jobs() -> Vec<Job> {
    let label = |l: &str| Frame::Label(l.to_owned());
    let gun = |arm: Frame, dot: Frame| {
        vec![
            ("MeleeOnly", Frame::Skip),
            ("HipMelee", Frame::Skip),
            ("Speed", Frame::Skip),
            ("SpeedMelee", Frame::Skip),
            ("Arm1", arm),
            ("Dot", dot),
        ]
    };
    vec![
        (
            "Default — aiming",
            "Reticle",
            gun(label("StopHipToAim"), label("Normal")),
        ),
        (
            "Default — dot, invulnerable",
            "Reticle",
            gun(Frame::Skip, label("Invlun")),
        ),
        (
            "Default — hip fire",
            "Reticle",
            gun(label("Hip"), label("Normal")),
        ),
        (
            "Default — melee",
            "Reticle",
            vec![
                ("Hip", Frame::Skip),
                ("Speed", Frame::Skip),
                ("SpeedMelee", Frame::Skip),
                ("Arm1", label("Hip")),
                ("Dot", label("Normal")),
            ],
        ),
        ("Custom reticle", "ReticleCustom", Vec::new()),
        ("Recoil reticle", "RecoilReticle", Vec::new()),
    ]
}

/// Draws the HUD's reticles and every special reticle in the cache.
pub fn extract(cache: &Cache) -> Result<Extraction> {
    let mut out = Extraction::default();
    let hud = cache.load(HUD)?;
    out.problems
        .extend(hud.problems.iter().map(|p| format!("HudRedux: {p}")));
    for (name, instance, overrides) in hud_jobs() {
        let Some(id) = root_instance(&hud.movie, instance) else {
            out.problems
                .push(format!("{name}: the HUD has no instance {instance}"));
            continue;
        };
        let drawing = render::character(&hud.movie, &hud.bitmaps, id, 0, &overrides);
        report_missing(&mut out.problems, name, &drawing);
        out.reticles.push(Reticle {
            name: name.to_owned(),
            slug: slug(name),
            stage: false,
            svg: drawing.document(
                (
                    -CENTRED_HALF,
                    -CENTRED_HALF,
                    2.0 * CENTRED_HALF,
                    2.0 * CENTRED_HALF,
                ),
                false,
            ),
        });
    }
    for path in cache.special_reticles() {
        let stem = path
            .rsplit('/')
            .next()
            .and_then(|f| f.strip_suffix(".swf"))
            .unwrap_or(&path)
            .to_owned();
        let name = title(&stem);
        let loaded = match cache.load(&path) {
            Ok(loaded) => loaded,
            Err(error) => {
                out.problems.push(format!("{name}: {error}"));
                continue;
            }
        };
        out.problems
            .extend(loaded.problems.iter().map(|p| format!("{name}: {p}")));
        let drawing = render::root(&loaded.movie, &loaded.bitmaps, 0, &[]);
        report_missing(&mut out.problems, &name, &drawing);
        let stage = loaded.movie.stage;
        let px = |twips: i32| f64::from(twips) / 20.0;
        out.reticles.push(Reticle {
            name,
            slug: stem.to_lowercase(),
            stage: true,
            svg: drawing.document(
                (
                    px(stage.x_min),
                    px(stage.y_min),
                    px(stage.x_max - stage.x_min),
                    px(stage.y_max - stage.y_min),
                ),
                true,
            ),
        });
    }
    Ok(out)
}

fn report_missing(problems: &mut Vec<String>, name: &str, drawing: &Drawing) {
    if !drawing.missing.is_empty() {
        problems.push(format!(
            "{name}: left out fills of unresolved bitmaps {:?}",
            drawing.missing
        ));
    }
}

/// The `index.json` entries for `reticles`, as `{name, file, stage}`.
pub fn index_json(reticles: &[Reticle]) -> String {
    let escape = |s: &str| {
        let mut out = String::new();
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                c if u32::from(c) < 0x20 => {
                    let _ = write!(out, "\\u{:04x}", u32::from(c));
                }
                c => out.push(c),
            }
        }
        out
    };
    let entries: Vec<String> = reticles
        .iter()
        .map(|r| {
            format!(
                "  {{\"name\": \"{}\", \"file\": \"{}.svg\", \"stage\": {}}}",
                escape(&r.name),
                escape(&r.slug),
                r.stage
            )
        })
        .collect();
    format!("[\n{}\n]\n", entries.join(",\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_split_into_words() {
        assert_eq!(title("TempleGuitarReticle"), "Temple Guitar Reticle");
        assert_eq!(title("ArchwingCannonHud"), "Archwing Cannon HUD");
        assert_eq!(title("ReticleIOS"), "Reticle IOS");
        assert_eq!(
            title("1999InfShotgunWeaponReticle"),
            "1999 Inf Shotgun Weapon Reticle"
        );
        assert_eq!(
            slug("Default — dot, invulnerable"),
            "default-dot-invulnerable"
        );
    }

    #[test]
    fn index_lists_name_file_and_stage() {
        let reticles = [Reticle {
            name: "Say \"hi\"".into(),
            slug: "say-hi".into(),
            stage: true,
            svg: String::new(),
        }];
        let parsed: serde_json::Value = serde_json::from_str(&index_json(&reticles)).expect("json");
        assert_eq!(
            parsed,
            serde_json::json!([{"name": "Say \"hi\"", "file": "say-hi.svg", "stage": true}])
        );
    }
}
