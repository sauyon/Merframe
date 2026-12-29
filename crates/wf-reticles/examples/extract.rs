//! Draws every crosshair in the local game's cache into a folder.
//!
//! `cargo run -p wf-reticles --example extract -- <out_dir>` writes `<slug>.svg` for each
//! reticle, `<slug>.png` of where it draws for checks to place, and `index.json` listing them
//! as `{name, file, stage}`. It exits with status 2 when there is no game install or cache to
//! read, so tests can skip.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(out_dir) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: extract <out_dir>");
        return ExitCode::FAILURE;
    };
    let Some(log) = wf_reticles::default_log().filter(|log| log.is_file()) else {
        eprintln!("no Warframe install found: EE.log isn't under %LOCALAPPDATA%\\Warframe");
        return ExitCode::from(2);
    };
    let Some(dir) = wf_reticles::cache_dir_from_log(&log) else {
        eprintln!(
            "no Warframe cache found: {} names no cache folder",
            log.display()
        );
        return ExitCode::from(2);
    };
    let cache = match wf_reticles::Cache::open(&dir) {
        Ok(cache) => cache,
        Err(error) => {
            eprintln!("no Warframe cache found in {}: {error}", dir.display());
            return ExitCode::from(2);
        }
    };
    let extraction = match wf_reticles::extract(&cache) {
        Ok(extraction) => extraction,
        Err(error) => {
            eprintln!("reading the reticles failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    let written = std::fs::create_dir_all(&out_dir).and_then(|()| {
        for reticle in &extraction.reticles {
            std::fs::write(out_dir.join(format!("{}.svg", reticle.slug)), &reticle.svg)?;
            let png = raster(reticle).map_err(std::io::Error::other)?;
            std::fs::write(out_dir.join(format!("{}.png", reticle.slug)), png)?;
        }
        std::fs::write(
            out_dir.join("index.json"),
            wf_reticles::index_json(&extraction.reticles),
        )
    });
    if let Err(error) = written {
        eprintln!("writing to {} failed: {error}", out_dir.display());
        return ExitCode::FAILURE;
    }
    for problem in &extraction.problems {
        eprintln!("warning: {problem}");
    }
    println!(
        "wrote {} reticles to {}",
        extraction.reticles.len(),
        out_dir.display()
    );
    ExitCode::SUCCESS
}

/// A centred reticle's picture, square, enough pixels per unit to stay sharp opened out.
const CENTRED: u32 = 480;
/// A stage reticle's picture: the whole 1080p screen.
const STAGE: (u32, u32) = (1920, 1080);

/// Where a reticle draws, as a PNG for checks to place on a screen: a stage reticle over the
/// whole 1080p screen, a centred one over its `-50..50` box. What the picture leaves out is
/// what a check shouldn't count: fills the game paints over at run time (marked
/// `data-solid-texture`) go, and faint groups are drawn in full, being there all the same.
fn raster(reticle: &wf_reticles::Reticle) -> Result<Vec<u8>, String> {
    let solid = regex::Regex::new(r#"<path\b[^>]*\bdata-solid-texture="1"[^>]*/>"#)
        .map_err(|e| e.to_string())?;
    let faint = regex::Regex::new(r#"(<g\b[^>]*?)\sopacity="[^"]*""#).map_err(|e| e.to_string())?;
    let svg = solid.replace_all(&reticle.svg, "");
    let svg = faint.replace_all(&svg, "$1");
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())
        .map_err(|e| format!("{}: {e}", reticle.slug))?;
    let (width, height) = if reticle.stage {
        STAGE
    } else {
        (CENTRED, CENTRED)
    };
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| format!("{}: no room for the picture", reticle.slug))?;
    let size = tree.size();
    #[allow(clippy::cast_precision_loss, reason = "picture sizes are small")]
    let scale = resvg::tiny_skia::Transform::from_scale(
        width as f32 / size.width(),
        height as f32 / size.height(),
    );
    resvg::render(&tree, scale, &mut pixmap.as_mut());
    pixmap
        .encode_png()
        .map_err(|e| format!("{}: {e}", reticle.slug))
}
