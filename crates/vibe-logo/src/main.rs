//! Renders the vibe wordmark as a deterministic rainbow pixel-art SVG.
//!
//! This is a development tool, not part of the shipped `vibe` binary. It has no
//! dependencies, reads no image files, and defines its bitmap font in code so
//! the output is reproducible from source alone.
//!
//! Run with `cargo run -p vibe-logo`; it writes `docs/img/logo.svg`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Width of one glyph cell, in font pixels.
const GLYPH_W: usize = 5;
/// Height of one glyph cell, in font pixels.
const GLYPH_H: usize = 7;
/// Empty columns between glyphs, in font pixels.
const GLYPH_GAP: usize = 1;
/// Dark border around the wordmark, in font pixels.
const MARGIN: usize = 2;
/// SVG units per font pixel. Keeps the font blocky while leaving room for a
/// hairline (1 unit) outline instead of a cell-thick one.
const SUB: usize = 4;
/// Pixels per SVG unit in the emitted `width`/`height` attributes.
const SCALE: usize = 5;

/// The wordmark, 5x7 per glyph. `#` is ink, `.` is empty.
const GLYPHS: [(char, [&str; GLYPH_H]); 4] = [
    (
        'v',
        [
            ".....", ".....", "#...#", "#...#", ".#.#.", ".#.#.", "..#..",
        ],
    ),
    (
        'i',
        [
            "..#..", ".....", "..#..", "..#..", "..#..", "..#..", "..#..",
        ],
    ),
    (
        'b',
        [
            "#....", "#....", "#####", "#...#", "#...#", "#...#", "#####",
        ],
    ),
    (
        'e',
        [
            ".....", ".....", "####.", "#....", "###..", "#....", "####.",
        ],
    ),
];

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

const WORD_W: usize = GLYPHS.len() * GLYPH_W + (GLYPHS.len() - 1) * GLYPH_GAP;
const VIEW_W: usize = (WORD_W + 2 * MARGIN) * SUB;
const VIEW_H: usize = (GLYPH_H + 2 * MARGIN) * SUB;

type Cell = (isize, isize);

/// Ink cells at font resolution, in glyph/row/column order.
fn ink_cells() -> Vec<(usize, usize)> {
    let mut cells = Vec::new();
    for (index, (_, rows)) in GLYPHS.iter().enumerate() {
        let origin_x = MARGIN + index * (GLYPH_W + GLYPH_GAP);
        for (row, line) in rows.iter().enumerate() {
            for (col, px) in line.bytes().enumerate() {
                if px == b'#' {
                    cells.push((origin_x + col, MARGIN + row));
                }
            }
        }
    }
    cells
}

/// The ink expanded to SVG units: every font pixel becomes a `SUB`-sized block.
fn ink_mask() -> BTreeSet<Cell> {
    let mut mask = BTreeSet::new();
    for (x, y) in ink_cells() {
        for dy in 0..SUB {
            for dx in 0..SUB {
                mask.insert(((x * SUB + dx) as isize, (y * SUB + dy) as isize));
            }
        }
    }
    mask
}

/// The 1-unit outline: the eight-neighbour dilation of the ink, minus the ink,
/// shifted one unit down and right so it reads as depth rather than a border.
///
/// Returned as horizontal runs `(x, y, width)` in unit coordinates, which keeps
/// the SVG small and the output order stable.
fn outline_runs(mask: &BTreeSet<Cell>) -> Vec<(isize, isize, usize)> {
    let mut ring = BTreeSet::new();
    for &(x, y) in mask {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let cell = (x + dx, y + dy);
                if !mask.contains(&cell) {
                    ring.insert(cell);
                }
            }
        }
    }

    let mut rows: BTreeMap<isize, Vec<isize>> = BTreeMap::new();
    for (x, y) in ring {
        let cell = (x + 1, y + 1);
        if !mask.contains(&cell) {
            rows.entry(cell.1).or_default().push(cell.0);
        }
    }

    let mut runs = Vec::new();
    for (y, xs) in rows {
        let mut iter = xs.into_iter().peekable();
        while let Some(start) = iter.next() {
            let mut width = 1;
            let mut last = start;
            while let Some(&next) = iter.peek() {
                if next != last + 1 {
                    break;
                }
                last = next;
                width += 1;
                iter.next();
            }
            runs.push((start, y, width));
        }
    }
    runs
}

fn push_rects(svg: &mut String, cells: &[(usize, usize)], size: usize, class: &str) {
    for &(x, y) in cells {
        svg.push_str(&format!(
            "    <rect class=\"{class}\" x=\"{}\" y=\"{}\" width=\"{size}\" height=\"{size}\"/>\n",
            x * SUB,
            y * SUB
        ));
    }
}

fn push_runs(svg: &mut String, runs: &[(isize, isize, usize)], class: &str) {
    for &(x, y, width) in runs {
        svg.push_str(&format!(
            "    <rect class=\"{class}\" x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"1\"/>\n"
        ));
    }
}

/// Render the wordmark. Pure: identical output on every call and platform.
fn render() -> String {
    let mask = ink_mask();
    let outline = outline_runs(&mask);

    let mut svg = String::new();
    svg.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    svg.push_str("<!-- Generated by `cargo run -p vibe-logo`. Do not edit by hand. -->\n");
    svg.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {VIEW_W} {VIEW_H}\" \
         width=\"{}\" height=\"{}\" shape-rendering=\"crispEdges\" role=\"img\" \
         aria-label=\"vibe\">\n",
        VIEW_W * SCALE,
        VIEW_H * SCALE
    ));
    svg.push_str("  <title>vibe</title>\n");
    svg.push_str(&format!(
        "  <desc>Rainbow pixel-art wordmark: {GLYPH_W}x{GLYPH_H} glyph cells over a dark ground, \
         with a white 1px outline offset by one pixel.</desc>\n"
    ));
    svg.push_str("  <defs>\n");
    svg.push_str(&format!(
        "    <linearGradient id=\"rainbow\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" \
         y1=\"0\" x2=\"{}\" y2=\"0\">\n",
        MARGIN * SUB,
        (MARGIN + WORD_W) * SUB
    ));
    for (offset, hex) in RAMP {
        svg.push_str(&format!(
            "      <stop offset=\"{offset:.2}\" stop-color=\"{hex}\"/>\n"
        ));
    }
    svg.push_str("    </linearGradient>\n");
    svg.push_str("  </defs>\n");
    svg.push_str(&format!(
        "  <rect width=\"{VIEW_W}\" height=\"{VIEW_H}\" fill=\"#0b1020\"/>\n"
    ));
    svg.push_str("  <g fill=\"#ffffff\">\n");
    push_runs(&mut svg, &outline, "outline");
    svg.push_str("  </g>\n");
    svg.push_str("  <g fill=\"url(#rainbow)\">\n");
    push_rects(&mut svg, &ink_cells(), SUB, "cell");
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

    fn count(haystack: &str, needle: &str) -> usize {
        haystack.matches(needle).count()
    }

    #[test]
    fn render_is_byte_identical_across_calls() {
        assert_eq!(render(), render());
    }

    #[test]
    fn svg_contains_every_glyph_cell() {
        let svg = render();
        let font_cells: usize = GLYPHS
            .iter()
            .flat_map(|(_, rows)| rows.iter())
            .map(|row| row.bytes().filter(|px| *px == b'#').count())
            .sum();
        assert_eq!(font_cells, 46, "font cell count changed");
        assert_eq!(count(&svg, "class=\"cell\""), font_cells);
        assert!(count(&svg, "class=\"outline\"") > font_cells / 4);
    }

    #[test]
    fn viewbox_is_sized_to_the_glyph_grid() {
        let svg = render();
        let view_box = svg
            .split("viewBox=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_default();
        let dims: Vec<usize> = view_box
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        assert_eq!(dims.len(), 4, "viewBox {view_box:?} is not four numbers");
        let (Some(&width), Some(&height)) = (dims.get(2), dims.get(3)) else {
            panic!("viewBox {view_box:?} has no size");
        };
        assert!(width >= 20, "viewBox width {width} is too small");
        assert!(height >= 7, "viewBox height {height} is too small");
        assert_eq!(width, (WORD_W + 2 * MARGIN) * SUB);
        assert_eq!(height, (GLYPH_H + 2 * MARGIN) * SUB);
    }

    #[test]
    fn glyphs_are_five_by_seven() {
        for (name, rows) in GLYPHS {
            assert_eq!(rows.len(), GLYPH_H, "glyph {name} height");
            for row in rows {
                assert_eq!(row.len(), GLYPH_W, "glyph {name} row {row:?} width");
                assert!(row.bytes().all(|px| px == b'#' || px == b'.'));
            }
        }
    }

    #[test]
    fn svg_is_vector_only_and_uses_the_sampled_ramp() {
        let svg = render();
        assert!(!svg.contains("data:image"));
        assert!(!svg.contains(".png"));
        assert!(svg.contains("fill=\"#0b1020\""));
        for (_, hex) in RAMP {
            assert!(svg.contains(hex), "ramp stop {hex} missing");
        }
    }
}
