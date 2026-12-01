//! Renders the vibe wordmark as a deterministic rainbow pixel-art SVG.
//!
//! This is a development tool, not part of the shipped `vibe` binary. It has a
//! single runtime dependency (`fontdue`) and rasterises the word from the
//! vendored, OFL-licensed `Press Start 2P` font at build time; the emitted SVG
//! contains no font reference and no embedded raster — only `<rect>` pixels.
//!
//! Run with `cargo run -p vibe-logo`; it writes `docs/img/logo.svg`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use fontdue::{Font, FontSettings};

/// The vendored font. SIL Open Font License 1.1; see `assets/OFL.txt`.
const FONT_BYTES: &[u8] = include_bytes!("../assets/PressStart2P-Regular.ttf");

/// The wordmark text. Lowercase, four glyphs.
const WORD: &str = "vibe";

/// Rasterisation size in font pixels.
///
/// Press Start 2P draws 2 px stems at 8 px and 4 px at 16 px, but its counters
/// are only 1 px and 2 px tall there: a true 1 px dilation then fills them, and
/// the `e` renders as a solid block with white slots. At 24 px the same design
/// has 6 px stems and 3 px counters, so a 1 px keyline leaves every counter
/// dark, while the grid stays coarse (~100 units across) and the strokes stay
/// in the 5-6 px range the wordmark is modelled on.
const PX: f32 = 24.0;

/// Coverage at or above this value becomes ink. Everything else is ground, so
/// the output has no antialiased pixels at all.
const INK_THRESHOLD: u8 = 128;

/// Empty pixels around the ink. One for the outline, one for the shadow.
const PAD: i32 = 2;

/// Emitted `width` in CSS pixels; the height follows the grid's aspect ratio.
const DISPLAY_W: usize = 360;

/// Dark ground.
const GROUND: &str = "#0b1020";
/// White 1-pixel keyline.
const OUTLINE: &str = "#ffffff";
/// Grey extrusion, one pixel down-right of the keyline.
const SHADOW: &str = "#4a5068";

/// Rainbow ramp sampled left-to-right from the previous `docs/img/logo.png`.
///
/// Kept as `(offset, hex)` pairs so the emitted gradient stops read as the
/// palette rather than as floating point noise.
const RAMP: [(f32, &str); 8] = [
    (0.00, "#f45b4e"), // orange
    (0.15, "#f68442"),
    (0.32, "#f2ae3d"), // yellow
    (0.48, "#b7c343"),
    (0.62, "#62bd6e"), // green
    (0.72, "#3dafad"), // teal
    (0.83, "#4885e4"), // blue
    (1.00, "#7b5be8"), // purple
];

/// Extra pixels between glyph advances, so neighbouring keylines do not merge.
const TRACKING: i32 = 2;

type Cell = (i32, i32);

/// One rasterised glyph, positioned on a shared baseline at y = 0.
struct Glyph {
    /// Ink pixels relative to the artwork origin, in row/column order.
    ink: Vec<Cell>,
}

/// The laid-out wordmark.
struct Artwork {
    width: usize,
    height: usize,
    ink: BTreeSet<Cell>,
    /// Ink pixels counted per glyph before placement. Equal to `ink.len()`
    /// unless glyphs overlap.
    glyph_pixels: usize,
}

/// Parse the embedded font. A corrupt vendored asset is a programming error,
/// so this panics rather than threading a `Result` through every call site.
fn font() -> Font {
    match Font::from_bytes(FONT_BYTES, FontSettings::default()) {
        Ok(font) => font,
        Err(err) => panic!("vendored Press Start 2P failed to parse: {err}"),
    }
}

/// Rasterise every glyph with hard (thresholded) coverage edges.
fn glyphs() -> Vec<Glyph> {
    let font = font();
    let mut glyphs = Vec::new();
    let mut pen_x = 0i32;

    for ch in WORD.chars() {
        let (metrics, bitmap) = font.rasterize(ch, PX);
        let top = -(metrics.ymin + metrics.height as i32);
        let mut ink = Vec::new();

        for row in 0..metrics.height {
            for col in 0..metrics.width {
                if bitmap[row * metrics.width + col] >= INK_THRESHOLD {
                    ink.push((pen_x + metrics.xmin + col as i32, top + row as i32));
                }
            }
        }

        glyphs.push(Glyph { ink });
        pen_x += metrics.advance_width.round() as i32 + TRACKING;
    }

    glyphs
}

/// Lay the glyphs out, trim to the ink bounds and add the pad.
fn artwork() -> Artwork {
    let glyphs = glyphs();
    let mut cells = BTreeSet::new();
    let mut glyph_pixels = 0;

    for glyph in &glyphs {
        glyph_pixels += glyph.ink.len();
        cells.extend(glyph.ink.iter().copied());
    }

    let min_x = cells.iter().map(|cell| cell.0).min().unwrap_or(0);
    let min_y = cells.iter().map(|cell| cell.1).min().unwrap_or(0);
    let max_x = cells.iter().map(|cell| cell.0).max().unwrap_or(0);
    let max_y = cells.iter().map(|cell| cell.1).max().unwrap_or(0);

    let shift = (PAD - min_x, PAD - min_y);
    let ink = cells
        .into_iter()
        .map(|(x, y)| (x + shift.0, y + shift.1))
        .collect::<BTreeSet<_>>();

    Artwork {
        // +1: the shadow is extruded one pixel down-right, so without it the
        // extrusion sits exactly on the right/bottom edge and the mark reads as
        // clipped on one side only.
        width: (max_x - min_x + 1) as usize + 2 * PAD as usize + 1,
        height: (max_y - min_y + 1) as usize + 2 * PAD as usize + 1,
        ink,
        glyph_pixels,
    }
}

/// A true eight-neighbour dilation of the ink, minus the ink itself.
fn outline(ink: &BTreeSet<Cell>) -> BTreeSet<Cell> {
    let mut ring = BTreeSet::new();
    for &(x, y) in ink {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let cell = (x + dx, y + dy);
                if !ink.contains(&cell) {
                    ring.insert(cell);
                }
            }
        }
    }
    ring
}

/// The keyline silhouette shifted one pixel down-right, minus the silhouette
/// itself: the grey extrusion sits *behind* the outline, never on top of it.
fn shadow(ink: &BTreeSet<Cell>, outline: &BTreeSet<Cell>) -> BTreeSet<Cell> {
    let mut cells = BTreeSet::new();
    for &(x, y) in ink.iter().chain(outline.iter()) {
        let cell = (x + 1, y + 1);
        if !ink.contains(&cell) && !outline.contains(&cell) {
            cells.insert(cell);
        }
    }
    cells
}

/// Emit one unit rect per pixel, row-major so the file is stable.
fn push_rects(svg: &mut String, cells: &BTreeSet<Cell>, class: &str) {
    let mut cells: Vec<Cell> = cells.iter().copied().collect();
    cells.sort_by_key(|(x, y)| (*y, *x));
    for (x, y) in cells {
        svg.push_str(&format!(
            "    <rect class=\"{class}\" x=\"{x}\" y=\"{y}\" width=\"1\" height=\"1\"/>\n"
        ));
    }
}

/// Render the wordmark. Pure: identical output on every call and platform.
fn render() -> String {
    let art = artwork();
    debug_assert_eq!(
        art.ink.len(),
        art.glyph_pixels,
        "glyph bitmaps overlap in the layout"
    );
    let outline = outline(&art.ink);
    let shadow = shadow(&art.ink, &outline);
    let display_h = (DISPLAY_W as f32 * art.height as f32 / art.width as f32).round() as usize;
    let ink_left = PAD as f32;
    let ink_right = (art.width as i32 - PAD) as f32;

    let mut svg = String::new();
    svg.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    svg.push_str("<!-- Generated by `cargo run -p vibe-logo`. Do not edit by hand. -->\n");
    svg.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" \
         width=\"{DISPLAY_W}\" height=\"{display_h}\" shape-rendering=\"crispEdges\" \
         role=\"img\" aria-label=\"vibe\">\n",
        art.width, art.height
    ));
    svg.push_str("  <title>vibe</title>\n");
    svg.push_str(&format!(
        "  <desc>Rainbow pixel-art wordmark rendered from Press Start 2P at {PX} px with a hard \
         alpha threshold, a white 1-pixel keyline and a grey shadow extrusion on a dark ground.</desc>\n"
    ));
    svg.push_str("  <defs>\n");
    svg.push_str(&format!(
        "    <linearGradient id=\"rainbow\" gradientUnits=\"userSpaceOnUse\" x1=\"{ink_left}\" \
         y1=\"0\" x2=\"{ink_right}\" y2=\"0\">\n"
    ));
    for (offset, hex) in RAMP {
        svg.push_str(&format!(
            "      <stop offset=\"{offset:.2}\" stop-color=\"{hex}\"/>\n"
        ));
    }
    svg.push_str("    </linearGradient>\n");
    svg.push_str("  </defs>\n");
    svg.push_str(&format!(
        "  <rect class=\"ground\" width=\"{}\" height=\"{}\" fill=\"{GROUND}\"/>\n",
        art.width, art.height
    ));
    svg.push_str(&format!("  <g fill=\"{SHADOW}\">\n"));
    push_rects(&mut svg, &shadow, "shadow");
    svg.push_str("  </g>\n");
    svg.push_str(&format!("  <g fill=\"{OUTLINE}\">\n"));
    push_rects(&mut svg, &outline, "outline");
    svg.push_str("  </g>\n");
    svg.push_str("  <g fill=\"url(#rainbow)\">\n");
    push_rects(&mut svg, &art.ink, "cell");
    svg.push_str("  </g>\n");
    svg.push_str("</svg>\n");
    svg
}

fn output_path() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap_or(Path::new("."));
    root.join("docs/img/logo.svg")
}

fn main() -> std::io::Result<()> {
    let path = output_path();
    std::fs::write(&path, render())?;
    println!("wrote {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn count(haystack: &str, needle: &str) -> usize {
        haystack.matches(needle).count()
    }

    fn sha256(text: &str) -> String {
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    #[test]
    fn render_is_byte_identical_across_calls() {
        let first = render();
        let second = render();
        assert_eq!(first, second);
        assert_eq!(sha256(&first), sha256(&second));
    }

    #[test]
    fn svg_contains_ink_outline_and_shadow() {
        let svg = render();
        let art = artwork();
        let outline = outline(&art.ink);
        let shadow = shadow(&art.ink, &outline);

        assert_eq!(count(&svg, "class=\"cell\""), art.ink.len());
        assert_eq!(count(&svg, "class=\"outline\""), outline.len());
        assert_eq!(count(&svg, "class=\"shadow\""), shadow.len());
        assert!(!art.ink.is_empty(), "no ink");
        assert!(!outline.is_empty(), "no outline");
        assert!(!shadow.is_empty(), "no shadow");
    }

    #[test]
    fn glyph_count_matches_rendered_ink_cells() {
        let glyphs = glyphs();
        assert_eq!(glyphs.len(), WORD.chars().count());
        for glyph in &glyphs {
            assert!(!glyph.ink.is_empty(), "a glyph rasterised to nothing");
        }

        let art = artwork();
        let per_glyph: usize = glyphs.iter().map(|glyph| glyph.ink.len()).sum();
        assert_eq!(per_glyph, art.glyph_pixels);
        assert_eq!(
            per_glyph,
            art.ink.len(),
            "glyph bitmaps overlap in the layout"
        );
    }

    #[test]
    fn outline_is_a_true_eight_neighbour_dilation() {
        let art = artwork();
        let outline = outline(&art.ink);
        assert!(outline.is_disjoint(&art.ink));
        for &(x, y) in &outline {
            assert!(
                (-1..=1).any(|dy| (-1..=1).any(|dx| art.ink.contains(&(x + dx, y + dy)))),
                "outline cell ({x}, {y}) has no ink neighbour"
            );
        }
    }

    #[test]
    fn shadow_is_the_silhouette_offset_down_right() {
        let art = artwork();
        let outline = outline(&art.ink);
        let shadow = shadow(&art.ink, &outline);
        assert!(shadow.is_disjoint(&art.ink));
        assert!(shadow.is_disjoint(&outline));
        for &(x, y) in &shadow {
            assert!(
                art.ink.contains(&(x - 1, y - 1)) || outline.contains(&(x - 1, y - 1)),
                "shadow cell ({x}, {y}) is not down-right of the keyline"
            );
        }
    }

    #[test]
    fn svg_is_self_contained_pixels() {
        let svg = render();
        assert!(svg.contains("shape-rendering=\"crispEdges\""));
        assert!(svg.contains(&format!("fill=\"{GROUND}\"")));
        assert!(!svg.contains("data:image"));
        assert!(!svg.contains(".png"));
        assert!(!svg.contains(".ttf"));
        assert!(!svg.contains("<text"));
        assert!(!svg.contains("font-family"));
        for (_, hex) in RAMP {
            assert!(svg.contains(hex), "ramp stop {hex} missing");
        }
    }

    #[test]
    fn viewbox_matches_the_pixel_grid() {
        let art = artwork();
        let svg = render();
        assert!(svg.contains(&format!("viewBox=\"0 0 {} {}\"", art.width, art.height)));
        assert!(svg.contains("width=\"1\" height=\"1\""));
        // +2, not +1: one unit of pad plus the one pixel the shadow extrusion
        // occupies down-right, so neither edge of the mark touches the canvas.
        assert_eq!(
            art.ink.iter().map(|cell| cell.0).max().unwrap_or(0) as usize + PAD as usize + 2,
            art.width
        );
        assert_eq!(
            art.ink.iter().map(|cell| cell.1).max().unwrap_or(0) as usize + PAD as usize + 2,
            art.height
        );
    }
}
