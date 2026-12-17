//! Text object (`geometry::core::text_object`, roadmap M24) — extruded text solids built
//! from a compact built-in 5×7 bitmap font (ASCII letters/digits/basic punctuation).
//!
//! Each set pixel becomes a small box merged into one [`PolyMesh`] (disjoint solids per
//! glyph pixel — appropriate for signage/block text and as an editable base mesh).
//! Lowercase input maps to uppercase glyphs. TrueType-quality outlines are out of scope;
//! this module owns layout (advance, line height) and solid generation only.

use serde::{Deserialize, Serialize};

use crate::core::mesh::PolyMesh;
use crate::core::model::primitives::make_box;

/// Parameters for building a text object solid (extended for Blender Text3D alignment/spacing/shear, `C17`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextObjectSpec {
    pub body: String,
    /// Cap height of glyphs in meters (7 pixel rows).
    pub size: f64,
    /// Extrusion depth along +Z; `<= 0` falls back to `size * 0.1`.
    pub extrude: f64,
    /// Extra advance between characters, in pixel units (`0.0` default = 1 unit gap).
    pub tracking: f64,
    #[serde(default = "default_one")]
    pub space_word: f64,
    #[serde(default = "default_one")]
    pub line_spacing: f64,
    #[serde(default)]
    pub shear: f64,
    #[serde(default)]
    pub align_x: crate::core::model::primitives::ttf_text::TextAlignX,
}

fn default_one() -> f64 {
    1.0
}

impl TextObjectSpec {
    pub fn new(body: impl Into<String>, size: f64) -> Self {
        Self {
            body: body.into(),
            size,
            extrude: size * 0.1,
            tracking: 0.0,
            space_word: 1.0,
            line_spacing: 1.0,
            shear: 0.0,
            align_x: crate::core::model::primitives::ttf_text::TextAlignX::Left,
        }
    }
}

fn glyph_rows(c: char) -> Option<[&'static str; 7]> {
    Some(match c {
        'A' => ["01110", "10001", "10001", "11111", "10001", "10001", "10001"],
        'B' => ["11110", "10001", "10001", "11110", "10001", "10001", "11110"],
        'C' => ["01110", "10001", "10000", "10000", "10000", "10001", "01110"],
        'D' => ["11100", "10010", "10001", "10001", "10001", "10010", "11100"],
        'E' => ["11111", "10000", "10000", "11110", "10000", "10000", "11111"],
        'F' => ["11111", "10000", "10000", "11110", "10000", "10000", "10000"],
        'G' => ["01110", "10001", "10000", "10111", "10001", "10001", "01111"],
        'H' => ["10001", "10001", "10001", "11111", "10001", "10001", "10001"],
        'I' => ["01110", "00100", "00100", "00100", "00100", "00100", "01110"],
        'J' => ["00111", "00010", "00010", "00010", "00010", "10010", "01100"],
        'K' => ["10001", "10010", "10100", "11000", "10100", "10010", "10001"],
        'L' => ["10000", "10000", "10000", "10000", "10000", "10000", "11111"],
        'M' => ["10001", "11011", "10101", "10101", "10001", "10001", "10001"],
        'N' => ["10001", "11001", "10101", "10011", "10001", "10001", "10001"],
        'O' => ["01110", "10001", "10001", "10001", "10001", "10001", "01110"],
        'P' => ["11110", "10001", "10001", "11110", "10000", "10000", "10000"],
        'Q' => ["01110", "10001", "10001", "10001", "10101", "10010", "01101"],
        'R' => ["11110", "10001", "10001", "11110", "10100", "10010", "10001"],
        'S' => ["01111", "10000", "10000", "01110", "00001", "00001", "11110"],
        'T' => ["11111", "00100", "00100", "00100", "00100", "00100", "00100"],
        'U' => ["10001", "10001", "10001", "10001", "10001", "10001", "01110"],
        'V' => ["10001", "10001", "10001", "10001", "10001", "01010", "00100"],
        'W' => ["10001", "10001", "10001", "10101", "10101", "10101", "01010"],
        'X' => ["10001", "01010", "00100", "00100", "00100", "01010", "10001"],
        'Y' => ["10001", "10001", "01010", "00100", "00100", "00100", "00100"],
        'Z' => ["11111", "00001", "00010", "00100", "01000", "10000", "11111"],
        '0' => ["01110", "10001", "10011", "10101", "11001", "10001", "01110"],
        '1' => ["00100", "01100", "00100", "00100", "00100", "00100", "11111"],
        '2' => ["01110", "10001", "00001", "00110", "01000", "10000", "11111"],
        '3' => ["11111", "00010", "00100", "00010", "00001", "10001", "01110"],
        '4' => ["00010", "00110", "01010", "10010", "11111", "00010", "00010"],
        '5' => ["11111", "10000", "11110", "00001", "00001", "10001", "01110"],
        '6' => ["00110", "01000", "10000", "11110", "10001", "10001", "01110"],
        '7' => ["11111", "00001", "00010", "00100", "01000", "01000", "01000"],
        '8' => ["01110", "10001", "10001", "01110", "10001", "10001", "01110"],
        '9' => ["01110", "10001", "10001", "01111", "00001", "00010", "01100"],
        ' ' => ["00000", "00000", "00000", "00000", "00000", "00000", "00000"],
        '.' => ["00000", "00000", "00000", "00000", "00000", "00100", "00100"],
        ',' => ["00000", "00000", "00000", "00000", "00100", "00100", "01000"],
        '-' => ["00000", "00000", "00000", "11111", "00000", "00000", "00000"],
        '!' => ["00100", "00100", "00100", "00100", "00100", "00000", "00100"],
        '?' => ["01110", "10001", "00001", "00110", "00100", "00000", "00100"],
        '\'' => ["00100", "00100", "01000", "00000", "00000", "00000", "00000"],
        '+' => ["00000", "00100", "00100", "11111", "00100", "00100", "00000"],
        '/' => ["00001", "00010", "00010", "00100", "01000", "01000", "10000"],
        ':' => ["00000", "00100", "00000", "00000", "00000", "00100", "00000"],
        '(' => ["00010", "00100", "01000", "01000", "01000", "00100", "00010"],
        ')' => ["01000", "00100", "00010", "00010", "00010", "00100", "01000"],
        '_' => ["00000", "00000", "00000", "00000", "00000", "00000", "11111"],
        _ => return None,
    })
}

/// Builds an extruded text solid. Baseline starts at origin, text extends +X/+Y/+Z(extrude).
pub fn build_text_object(spec: &TextObjectSpec) -> Result<PolyMesh, String> {
    if spec.body.is_empty() {
        return Err("[CHECK] Text object body must not be empty".into());
    }
    if !(spec.size > 0.0 && spec.size.is_finite()) {
        return Err("[CHECK] Text object size must be positive and finite".into());
    }
    let extrude = if spec.extrude > 0.0 && spec.extrude.is_finite() {
        spec.extrude
    } else {
        spec.size * 0.1
    };
    let unit = spec.size / 7.0;
    let advance = (5.0 + 1.0 + spec.tracking.max(0.0)) * unit;
    let line_height = spec.size * 1.25 * spec.line_spacing.max(0.1);
    let space_adv = advance * spec.space_word.max(0.0);

    let mut mesh = PolyMesh::new();
    let mut baseline_y = 0.0f64;
    let mut op_id = 0u32;
    for line in spec.body.split('\n') {
        let line_w: f64 = line
            .chars()
            .map(|c| if c == ' ' { space_adv } else { advance })
            .sum();
        let mut cursor_x = match spec.align_x {
            crate::core::model::primitives::ttf_text::TextAlignX::Left
            | crate::core::model::primitives::ttf_text::TextAlignX::Justify => 0.0,
            crate::core::model::primitives::ttf_text::TextAlignX::Center => -line_w * 0.5,
            crate::core::model::primitives::ttf_text::TextAlignX::Right => -line_w,
        };
        for ch in line.chars() {
            let upper = ch.to_ascii_uppercase();
            let rows = glyph_rows(upper).ok_or_else(|| {
                format!("[CHECK] Unsupported character '{ch}' in text object (built-in 5x7 font)")
            })?;
            for (r, row) in rows.iter().enumerate() {
                for (c, bit) in row.bytes().enumerate() {
                    if bit != b'1' {
                        continue;
                    }
                    let ly = ((6 - r) as f64 + 0.5) * unit;
                    let cx = cursor_x + (c as f64 + 0.5) * unit + spec.shear * ly;
                    let cy = baseline_y + ly;
                    let mut pixel = make_box(unit * 0.92, unit * 0.92, extrude, op_id);
                    for v in pixel.verts.iter_mut() {
                        v.x += cx;
                        v.y += cy;
                        v.z += extrude * 0.5;
                    }
                    mesh.append_mesh(&pixel);
                }
            }
            cursor_x += if ch == ' ' { space_adv } else { advance };
            op_id += 1;
        }
        baseline_y -= line_height;
    }
    if mesh.verts.is_empty() {
        return Err("[CHECK] Text object produced no geometry (blank body?)".into());
    }
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(mesh: &PolyMesh) -> (f64, f64, f64, f64, f64, f64) {
        let mut min = (f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut max = (f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for v in &mesh.verts {
            min.0 = min.0.min(v.x);
            min.1 = min.1.min(v.y);
            min.2 = min.2.min(v.z);
            max.0 = max.0.max(v.x);
            max.1 = max.1.max(v.y);
            max.2 = max.2.max(v.z);
        }
        (min.0, min.1, min.2, max.0, max.1, max.2)
    }

    #[test]
    fn builds_extruded_text_with_expected_bounds() {
        let mesh = build_text_object(&TextObjectSpec::new("HI", 0.7)).unwrap();
        assert!(!mesh.verts.is_empty() && !mesh.faces.is_empty());
        let (x0, y0, z0, x1, y1, z1) = bounds(&mesh);
        // Two glyphs: width = 2 advances - last gap ~= (6+5)*0.1, height = size, depth = extrude.
        assert!((y1 - y0 - 0.7).abs() < 0.05, "height span {}", y1 - y0);
        assert!((z1 - z0 - 0.07).abs() < 1e-6, "extrude span {}", z1 - z0);
        assert!(x1 - x0 > 0.9 && x1 - x0 < 1.3, "width span {}", x1 - x0);

        // Lowercase maps to uppercase glyphs.
        let lower = build_text_object(&TextObjectSpec::new("hi", 0.7)).unwrap();
        assert_eq!(lower.verts.len(), mesh.verts.len());
        assert_eq!(lower.faces.len(), mesh.faces.len());
    }

    #[test]
    fn multiline_and_error_cases() {
        let mesh = build_text_object(&TextObjectSpec::new("A\nB", 0.7)).unwrap();
        let (_, y0, _, _, y1, _) = bounds(&mesh);
        assert!(y1 - y0 > 0.7 + 0.7, "two lines must exceed one cap height + gap: {}", y1 - y0);

        assert!(build_text_object(&TextObjectSpec::new("", 1.0)).is_err());
        assert!(build_text_object(&TextObjectSpec::new("   ", 1.0)).is_err());
        assert!(build_text_object(&TextObjectSpec::new("€", 1.0)).is_err());
        assert!(build_text_object(&TextObjectSpec::new("A", 0.0)).is_err());
        assert!(build_text_object(&TextObjectSpec::new("A", f64::NAN)).is_err());
    }
}
