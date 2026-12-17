//! TrueType outline text extrusion (GEO-08): parses a caller-supplied TTF
//! font (offset table, cmap format 4, glyf simple/composite outlines),
//! samples quadratic contours, and extrudes them into a watertight solid
//! with correct holes via the shared polygon-with-holes triangulator.
//! The built-in bitmap `make_text_3d` remains the zero-asset default.

use crate::core::shaping::curves::triangulate_polygon_with_holes_2d;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;

fn be_u16(b: &[u8], off: usize) -> Result<u16, String> {
    let s = b
        .get(off..off + 2)
        .ok_or_else(|| "[CHECK] ttf: unexpected EOF (u16)".to_string())?;
    Ok(u16::from_be_bytes([s[0], s[1]]))
}

fn be_i16(b: &[u8], off: usize) -> Result<i16, String> {
    Ok(be_u16(b, off)? as i16)
}

fn be_u32(b: &[u8], off: usize) -> Result<u32, String> {
    let s = b
        .get(off..off + 4)
        .ok_or_else(|| "[CHECK] ttf: unexpected EOF (u32)".to_string())?;
    Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

struct TtfFont<'a> {
    data: &'a [u8],
    units_per_em: f64,
    num_glyphs: usize,
    num_h_metrics: usize,
    index_to_loc_format: i16,
    cmap4_off: usize,
    cmap12_off: Option<usize>,
    kern0_off: Option<usize>,
    glyf_off: usize,
    loca_off: usize,
    hmtx_off: usize,
}

fn find_table(data: &[u8], tag: &[u8; 4]) -> Result<(usize, usize), String> {
    let num = be_u16(data, 4)? as usize;
    for i in 0..num {
        let rec = 12 + i * 16;
        if data.get(rec..rec + 4) == Some(tag) {
            let off = be_u32(data, rec + 8)? as usize;
            let len = be_u32(data, rec + 12)? as usize;
            if off.saturating_add(len) > data.len() {
                return Err(format!("[CHECK] ttf: table {} out of bounds", String::from_utf8_lossy(tag)));
            }
            return Ok((off, len));
        }
    }
    Err(format!(
        "[CHECK] ttf: missing required table {}",
        String::from_utf8_lossy(tag)
    ))
}

impl<'a> TtfFont<'a> {
    fn parse(data: &'a [u8]) -> Result<Self, String> {
        if data.len() < 12 {
            return Err("[CHECK] ttf: font too small".into());
        }
        let scaler = be_u32(data, 0)?;
        if scaler != 0x0001_0000 && scaler != 0x4F54_544F {
            return Err("[CHECK] ttf: unsupported scaler type (expected TrueType/OpenType)".into());
        }
        let (head_off, _) = find_table(data, b"head")?;
        let units_per_em = be_u16(data, head_off + 18)? as f64;
        if !(units_per_em > 0.0) {
            return Err("[CHECK] ttf: invalid unitsPerEm".into());
        }
        let index_to_loc_format = be_i16(data, head_off + 50)?;
        let (maxp_off, _) = find_table(data, b"maxp")?;
        let num_glyphs = be_u16(data, maxp_off + 4)? as usize;
        let (hhea_off, _) = find_table(data, b"hhea")?;
        let num_h_metrics = be_u16(data, hhea_off + 34)? as usize;
        if num_h_metrics == 0 {
            return Err("[CHECK] ttf: no horizontal metrics".into());
        }
        let (hmtx_off, _) = find_table(data, b"hmtx")?;
        let (glyf_off, _) = find_table(data, b"glyf")?;
        let (loca_off, _) = find_table(data, b"loca")?;
        let (cmap_off, _) = find_table(data, b"cmap")?;
        // Choose a format-4 subtable (platform 3/0 preferred, then any).
        let n_sub = be_u16(data, cmap_off + 2)? as usize;
        let mut chosen: Option<usize> = None;
        let mut fallback: Option<usize> = None;
        let mut cmap12_off: Option<usize> = None;
        for i in 0..n_sub {
            let rec = cmap_off + 4 + i * 8;
            let platform = be_u16(data, rec)?;
            let _encoding = be_u16(data, rec + 2)?;
            let sub_off = cmap_off + be_u32(data, rec + 4)? as usize;
            let fmt = be_u16(data, sub_off)?;
            if fmt == 4 {
                if platform == 3 || platform == 0 {
                    if chosen.is_none() {
                        chosen = Some(sub_off);
                    }
                } else if fallback.is_none() {
                    fallback = Some(sub_off);
                }
            } else if fmt == 12 && cmap12_off.is_none() {
                cmap12_off = Some(sub_off);
            }
        }
        let cmap4_off = chosen.or(fallback).ok_or("[CHECK] ttf: no format-4 cmap subtable".to_string())?;
        let kern0_off = find_table(data, b"kern").ok().and_then(|(koff, _)| {
            let n_tables = be_u16(data, koff + 2).ok()? as usize;
            let mut pos = koff + 4;
            for _ in 0..n_tables {
                let len = be_u16(data, pos + 2).ok()? as usize;
                let cov = be_u16(data, pos + 4).ok()?;
                let fmt = cov >> 8;
                let is_horiz = (cov & 1) != 0;
                if fmt == 0 && is_horiz && len >= 14 {
                    return Some(pos + 6);
                }
                pos = pos.checked_add(len.max(6))?;
            }
            None
        });
        Ok(Self {
            data,
            units_per_em,
            num_glyphs,
            num_h_metrics,
            index_to_loc_format,
            cmap4_off,
            cmap12_off,
            kern0_off,
            glyf_off,
            loca_off,
            hmtx_off,
        })
    }

    fn glyph_id(&self, ch: char) -> u16 {
        let code = ch as u32;
        if code > 0xFFFF {
            if let Some(c12) = self.cmap12_off {
                if let Ok(n_groups) = be_u32(self.data, c12 + 12) {
                    let groups_base = c12 + 16;
                    for gi in 0..(n_groups as usize) {
                        let off = groups_base + gi * 12;
                        let (Ok(s), Ok(e), Ok(g0)) = (
                            be_u32(self.data, off),
                            be_u32(self.data, off + 4),
                            be_u32(self.data, off + 8),
                        ) else {
                            break;
                        };
                        if code >= s && code <= e {
                            let gid = g0 + (code - s);
                            if (gid as usize) < self.num_glyphs {
                                return gid as u16;
                            }
                            return 0;
                        }
                    }
                }
            }
            return 0;
        }
        let base = self.cmap4_off;
        let Ok(seg_count) = be_u16(self.data, base + 6).map(|v| (v / 2) as usize) else {
            return 0;
        };
        let end_off = base + 14;
        let start_off = end_off + 2 * seg_count + 2;
        let delta_off = start_off + 2 * seg_count;
        let range_off = delta_off + 2 * seg_count;
        for i in 0..seg_count {
            let (Ok(end), Ok(start)) = (
                be_u16(self.data, end_off + 2 * i),
                be_u16(self.data, start_off + 2 * i),
            ) else {
                return 0;
            };
            if (code as u16) < start || (code as u16) > end {
                continue;
            }
            if start == 0xFFFF && end == 0xFFFF {
                return 0;
            }
            let delta = be_i16(self.data, delta_off + 2 * i).unwrap_or(0) as i32;
            let ro = be_u16(self.data, range_off + 2 * i).unwrap_or(0) as usize;
            if ro == 0 {
                return ((code as i32 + delta) & 0xFFFF) as u16;
            }
            let glyph_addr = range_off + 2 * i + ro + 2 * ((code as u16 - start) as usize);
            let gid = be_u16(self.data, glyph_addr).unwrap_or(0);
            if gid == 0 {
                return 0;
            }
            return ((gid as i32 + delta) & 0xFFFF) as u16;
        }
        0
    }

    fn advance(&self, gid: u16) -> f64 {
        let idx = (gid as usize).min(self.num_h_metrics - 1);
        be_u16(self.data, self.hmtx_off + idx * 4).unwrap_or(0) as f64
    }

    fn kerning(&self, left_gid: u16, right_gid: u16) -> f64 {
        let Some(k0) = self.kern0_off else {
            return 0.0;
        };
        let Ok(n_pairs) = be_u16(self.data, k0) else {
            return 0.0;
        };
        let target = ((left_gid as u32) << 16) | (right_gid as u32);
        let pairs_base = k0 + 8;
        let mut lo = 0usize;
        let mut hi = n_pairs as usize;
        while lo < hi {
            let mid = (lo + hi) / 2;
            let off = pairs_base + mid * 6;
            let Ok(pair) = be_u32(self.data, off) else {
                break;
            };
            if pair == target {
                return be_i16(self.data, off + 4).unwrap_or(0) as f64;
            }
            if pair < target {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        0.0
    }

    fn glyph_range(&self, gid: u16) -> Result<(usize, usize), String> {
        let gid = gid as usize;
        if gid >= self.num_glyphs {
            return Err("[CHECK] ttf: glyph id out of range".into());
        }
        if self.index_to_loc_format == 0 {
            let a = be_u16(self.data, self.loca_off + gid * 2)? as usize * 2;
            let b = be_u16(self.data, self.loca_off + (gid + 1) * 2)? as usize * 2;
            Ok((a, b))
        } else {
            let a = be_u32(self.data, self.loca_off + gid * 4)? as usize;
            let b = be_u32(self.data, self.loca_off + (gid + 1) * 4)? as usize;
            Ok((a, b))
        }
    }

    fn glyph_outlines(&self, gid: u16, depth: u32) -> Result<Vec<Vec<(f64, f64)>>, String> {
        if depth > 4 {
            return Err("[CHECK] ttf: composite glyph nesting too deep".into());
        }
        let (o0, o1) = self.glyph_range(gid)?;
        if o0 == o1 {
            return Ok(Vec::new());
        }
        let g = self.glyf_off + o0;
        let n_contours = be_i16(self.data, g)?;
        if n_contours >= 0 {
            let nc = n_contours as usize;
            let mut pos = g + 10;
            let mut ends: Vec<usize> = Vec::with_capacity(nc);
            for _ in 0..nc {
                ends.push(be_u16(self.data, pos)? as usize);
                pos += 2;
            }
            let instr_len = be_u16(self.data, pos)? as usize;
            pos += 2 + instr_len;
            let total = ends.last().copied().unwrap_or(0) + 1;
            if nc == 0 {
                return Ok(Vec::new());
            }
            // Flags with repeat expansion.
            let mut flags: Vec<u8> = Vec::with_capacity(total);
            while flags.len() < total {
                let f = *self
                    .data
                    .get(pos)
                    .ok_or("[CHECK] ttf: glyph flags out of bounds")?;
                pos += 1;
                flags.push(f);
                if f & 0x08 != 0 {
                    let rep = *self
                        .data
                        .get(pos)
                        .ok_or("[CHECK] ttf: glyph flag repeat out of bounds")? as usize;
                    pos += 1;
                    flags.extend(std::iter::repeat_n(f, rep));
                }
            }
            let mut xs: Vec<f64> = Vec::with_capacity(total);
            let mut x = 0i32;
            for &f in &flags {
                if f & 0x02 != 0 {
                    let d = *self.data.get(pos).ok_or("[CHECK] ttf: glyph x out of bounds")? as i32;
                    pos += 1;
                    x += if f & 0x10 != 0 { d } else { -d };
                } else if f & 0x10 == 0 {
                    x += be_i16(self.data, pos)? as i32;
                    pos += 2;
                }
                xs.push(x as f64);
            }
            let mut ys: Vec<f64> = Vec::with_capacity(total);
            let mut y = 0i32;
            for &f in &flags {
                if f & 0x04 != 0 {
                    let d = *self.data.get(pos).ok_or("[CHECK] ttf: glyph y out of bounds")? as i32;
                    pos += 1;
                    y += if f & 0x20 != 0 { d } else { -d };
                } else if f & 0x20 == 0 {
                    y += be_i16(self.data, pos)? as i32;
                    pos += 2;
                }
                ys.push(y as f64);
            }
            let pts: Vec<(f64, f64, bool)> = (0..total)
                .map(|i| (xs[i], ys[i], flags[i] & 0x01 != 0))
                .collect();
            let mut contours = Vec::with_capacity(nc);
            let mut start = 0usize;
            for &e in &ends {
                contours.push(sample_contour(&pts[start..=e.min(total - 1)]));
                start = e + 1;
            }
            return Ok(contours.into_iter().filter(|c| c.len() >= 3).collect());
        }

        // Composite glyph: sequence of transformed components.
        let mut pos = g + 10;
        let mut contours: Vec<Vec<(f64, f64)>> = Vec::new();
        loop {
            let flags = be_u16(self.data, pos)?;
            let comp_gid = be_u16(self.data, pos + 2)?;
            pos += 4;
            let (a1, a2) = if flags & 0x0001 != 0 {
                let v = (be_i16(self.data, pos)? as f64, be_i16(self.data, pos + 2)? as f64);
                pos += 4;
                v
            } else {
                let (b0, b1) = (
                    *self.data.get(pos).ok_or("[CHECK] ttf: composite args out of bounds")?,
                    *self.data.get(pos + 1).ok_or("[CHECK] ttf: composite args out of bounds")?,
                );
                pos += 2;
                if flags & 0x0002 != 0 {
                    (b0 as i8 as f64, b1 as i8 as f64)
                } else {
                    (b0 as f64, b1 as f64)
                }
            };
            let (m00, m01, m10, m11) = if flags & 0x0008 != 0 {
                let s = be_i16(self.data, pos)? as f64 / 16384.0;
                pos += 2;
                (s, 0.0, 0.0, s)
            } else if flags & 0x0040 != 0 {
                let sx = be_i16(self.data, pos)? as f64 / 16384.0;
                let sy = be_i16(self.data, pos + 2)? as f64 / 16384.0;
                pos += 4;
                (sx, 0.0, 0.0, sy)
            } else if flags & 0x0080 != 0 {
                let a = be_i16(self.data, pos)? as f64 / 16384.0;
                let b = be_i16(self.data, pos + 2)? as f64 / 16384.0;
                let c = be_i16(self.data, pos + 4)? as f64 / 16384.0;
                let d = be_i16(self.data, pos + 6)? as f64 / 16384.0;
                pos += 8;
                (a, b, c, d)
            } else {
                (1.0, 0.0, 0.0, 1.0)
            };
            let comp_contours = self.glyph_outlines(comp_gid, depth + 1)?;
            let (ox, oy) = if flags & 0x0002 == 0 {
                let parent_pt = contours.iter().flatten().nth(a1 as usize).copied();
                let child_pt = comp_contours.iter().flatten().nth(a2 as usize).copied();
                match (parent_pt, child_pt) {
                    (Some((px, py)), Some((cx, cy))) => (
                        px - (m00 * cx + m01 * cy),
                        py - (m10 * cx + m11 * cy),
                    ),
                    _ => (0.0, 0.0),
                }
            } else if flags & 0x0800 != 0 {
                (m00 * a1 + m01 * a2, m10 * a1 + m11 * a2)
            } else {
                (a1, a2)
            };
            for contour in comp_contours {
                contours.push(
                    contour
                        .into_iter()
                        .map(|(x, y)| (m00 * x + m01 * y + ox, m10 * x + m11 * y + oy))
                        .collect(),
                );
            }
            if flags & 0x0020 == 0 {
                break;
            }
        }
        Ok(contours)
    }
}

fn sample_contour(pts: &[(f64, f64, bool)]) -> Vec<(f64, f64)> {
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    // Expand with implied on-curve midpoints between consecutive off-curve
    // points, then rotate so the walk starts at an on-curve point. After
    // expansion an off-curve point is always followed by an on-curve point.
    let mut ext: Vec<(f64, f64, bool)> = Vec::with_capacity(n * 2);
    for i in 0..n {
        let cur = pts[i];
        let nxt = pts[(i + 1) % n];
        ext.push(cur);
        if !cur.2 && !nxt.2 {
            ext.push((((cur.0 + nxt.0) * 0.5), ((cur.1 + nxt.1) * 0.5), true));
        }
    }
    let start = ext.iter().position(|p| p.2).unwrap_or(0);
    ext.rotate_left(start);

    let mut out: Vec<(f64, f64)> = vec![(ext[0].0, ext[0].1)];
    let mut seg_start = (ext[0].0, ext[0].1);
    let mut i = 1usize;
    while i < ext.len() {
        let p = ext[i];
        if p.2 {
            if (p.0 - seg_start.0).abs() > 1e-12 || (p.1 - seg_start.1).abs() > 1e-12 {
                out.push((p.0, p.1));
            }
            seg_start = (p.0, p.1);
            i += 1;
        } else {
            let ctrl = (p.0, p.1);
            let end = if i + 1 < ext.len() {
                (ext[i + 1].0, ext[i + 1].1)
            } else {
                (ext[0].0, ext[0].1)
            };
            for step in 1..=8usize {
                let t = step as f64 / 8.0;
                let mt = 1.0 - t;
                out.push((
                    mt * mt * seg_start.0 + 2.0 * mt * t * ctrl.0 + t * t * end.0,
                    mt * mt * seg_start.1 + 2.0 * mt * t * ctrl.1 + t * t * end.1,
                ));
            }
            seg_start = end;
            i += 2; // skip control point and its on-curve end (already sampled)
        }
    }
    if out.len() > 1 {
        if let (Some(first), Some(last)) = (out.first(), out.last()) {
            if (first.0 - last.0).abs() < 1e-12 && (first.1 - last.1).abs() < 1e-12 {
                out.pop();
            }
        }
    }
    out
}

fn signed_area(pts: &[(f64, f64)]) -> f64 {
    let mut a = 0.0;
    for i in 0..pts.len() {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % pts.len()];
        a += x0 * y1 - x1 * y0;
    }
    0.5 * a
}

fn point_in_polygon(pt: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (x0, y0) = poly[i];
        let (x1, y1) = poly[(i + 1) % n];
        if (y0 > pt.1) != (y1 > pt.1) && pt.0 < (x1 - x0) * (pt.1 - y0) / (y1 - y0) + x0 {
            inside = !inside;
        }
    }
    inside
}

/// Horizontal text alignment (Blender Text `align_x`, `C17`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlignX {
    Left,
    #[default]
    Center,
    Right,
    Justify,
}

/// Vertical text alignment (Blender Text `align_y`, `C17`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlignY {
    Top,
    #[default]
    TopBaseline,
    Middle,
    Bottom,
    BottomBaseline,
}

/// Overflow policy when `box_width` is set (Blender Text `overflow`, `C17`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextOverflow {
    #[default]
    Overflow,
    Scale,
    Truncate,
}

/// Full Blender-parity Text3D options (`C17`): spacing, shear, align, overflow, and curve-follow.
#[derive(Clone, Debug, PartialEq)]
pub struct TtfTextOptions {
    pub height: f64,
    pub depth: f64,
    pub char_spacing: f64,
    pub word_spacing: f64,
    pub line_spacing: f64,
    pub shear: f64,
    pub align_x: TextAlignX,
    pub align_y: TextAlignY,
    pub overflow: TextOverflow,
    pub box_width: Option<f64>,
    pub curve_on: Option<Vec<Vec3>>,
}

impl Default for TtfTextOptions {
    fn default() -> Self {
        Self {
            height: 1.0,
            depth: 0.1,
            char_spacing: 1.0,
            word_spacing: 1.0,
            line_spacing: 1.0,
            shear: 0.0,
            align_x: TextAlignX::Center,
            align_y: TextAlignY::TopBaseline,
            overflow: TextOverflow::Overflow,
            box_width: None,
            curve_on: None,
        }
    }
}

/// Extruded text from a TrueType font supplied by the caller (`C17`).
pub fn make_text_3d_from_ttf(
    text: &str,
    font_bytes: &[u8],
    height: f64,
    depth: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    make_text_3d_from_ttf_ex(
        text,
        font_bytes,
        &TtfTextOptions {
            height,
            depth,
            ..TtfTextOptions::default()
        },
        op_id,
    )
}

pub fn make_text_3d_from_ttf_ex(
    text: &str,
    font_bytes: &[u8],
    opts: &TtfTextOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if text.trim().is_empty() {
        return Err("[CHECK] ttf text3d requires non-empty text".into());
    }
    if text.chars().count() > 4096 {
        return Err("[CHECK] ttf text3d exceeds maximum of 4096 characters".into());
    }
    if !opts.height.is_finite()
        || !opts.depth.is_finite()
        || opts.height <= 1e-5
        || opts.depth <= 1e-5
        || !opts.char_spacing.is_finite()
        || !opts.word_spacing.is_finite()
        || !opts.line_spacing.is_finite()
        || !opts.shear.is_finite()
    {
        return Err("[CHECK] ttf text3d numeric parameters must be finite and height/depth > 0".into());
    }
    let font = TtfFont::parse(font_bytes)?;
    let raw_scale = opts.height / font.units_per_em;
    let lines: Vec<&str> = text.split('\n').collect();
    let n_lines = lines.len();

    let mut mesh = PolyMesh::new();
    let curve_samples: Option<(Vec<Vec3>, Vec<f64>)> = if let Some(path) = &opts.curve_on {
        if path.len() < 2 {
            return Err("[CHECK] ttf text3d curve_on requires at least 2 points".into());
        }
        let mut cum = vec![0.0f64; path.len()];
        for i in 1..path.len() {
            cum[i] = cum[i - 1] + (path[i] - path[i - 1]).len();
        }
        Some((path.clone(), cum))
    } else {
        None
    };

    let y_shift = match opts.align_y {
        TextAlignY::TopBaseline => 0.0,
        TextAlignY::Top => -opts.height,
        TextAlignY::Middle => ((n_lines.saturating_sub(1)) as f64 * opts.height * opts.line_spacing) * 0.5,
        TextAlignY::Bottom | TextAlignY::BottomBaseline => {
            (n_lines.saturating_sub(1)) as f64 * opts.height * opts.line_spacing
        }
    };

    for (li, line) in lines.iter().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let gids: Vec<u16> = chars.iter().map(|&ch| font.glyph_id(ch)).collect();
        let raw_advs: Vec<f64> = chars
            .iter()
            .enumerate()
            .map(|(i, &ch)| {
                let g = gids[i];
                let kern = if i + 1 < gids.len() {
                    font.kerning(g, gids[i + 1])
                } else {
                    0.0
                };
                let mut adv = (font.advance(g) + kern) * raw_scale * opts.char_spacing.max(0.0);
                if ch == ' ' {
                    adv *= opts.word_spacing.max(0.0);
                }
                adv
            })
            .collect();
        let raw_width: f64 = raw_advs.iter().sum();
        let (x_scale, char_limit) = if let Some(bw) = opts.box_width.filter(|w| w.is_finite() && *w > 0.0) {
            match opts.overflow {
                TextOverflow::Scale if raw_width > bw && raw_width > 1e-12 => (bw / raw_width, chars.len()),
                TextOverflow::Truncate => {
                    let mut sum = 0.0;
                    let mut keep = 0;
                    for &a in &raw_advs {
                        if sum + a > bw {
                            break;
                        }
                        sum += a;
                        keep += 1;
                    }
                    (1.0, keep)
                }
                _ => (1.0, chars.len()),
            }
        } else {
            (1.0, chars.len())
        };
        let scale = raw_scale * x_scale;
        let line_width: f64 = raw_advs[..char_limit].iter().sum::<f64>() * x_scale;
        let spaces = chars[..char_limit].iter().filter(|&&c| c == ' ').count();
        let extra_justify = if opts.align_x == TextAlignX::Justify && spaces > 0 {
            if let Some(bw) = opts.box_width.filter(|w| w.is_finite() && *w > line_width) {
                (bw - line_width) / spaces as f64
            } else {
                0.0
            }
        } else {
            0.0
        };
        let mut pen_x = match opts.align_x {
            TextAlignX::Left | TextAlignX::Justify => 0.0,
            TextAlignX::Center => -line_width * 0.5,
            TextAlignX::Right => -line_width,
        };
        let pen_y = y_shift - (li as f64) * opts.height * opts.line_spacing;

        for (ci, &ch) in chars[..char_limit].iter().enumerate() {
            let gid = font.glyph_id(ch);
            let advance = raw_advs[ci] * x_scale + if ch == ' ' { extra_justify } else { 0.0 };
            let outlines = font.glyph_outlines(gid, 0)?;
            if !outlines.is_empty() {
                let mut contours: Vec<Vec<(f64, f64)>> = outlines
                    .iter()
                    .map(|c| {
                        c.iter()
                            .map(|&(x, y)| {
                                let lx = x * scale + opts.shear * (y * scale);
                                let ly = y * scale;
                                (pen_x + lx, pen_y + ly)
                            })
                            .collect()
                    })
                    .collect();
                let depths: Vec<usize> = contours
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        contours
                            .iter()
                            .enumerate()
                            .filter(|(j, o)| *j != i && !o.is_empty() && point_in_polygon(c[0], o))
                            .count()
                    })
                    .collect();
                for (i, c) in contours.iter_mut().enumerate() {
                    let want_positive = depths[i] % 2 == 0;
                    let area = signed_area(c);
                    if (want_positive && area < 0.0) || (!want_positive && area > 0.0) {
                        c.reverse();
                    }
                }
                let place_pt = |gx: f64, gy: f64, gz: f64| -> Vec3 {
                    if let Some((ref path, ref cum)) = curve_samples {
                        let s = gx.max(0.0);
                        let last = path.len() - 1;
                        let total = cum[last].max(1e-9);
                        let s_clamped = s.min(total);
                        let idx = cum.partition_point(|&c| c < s_clamped).saturating_sub(1).min(last - 1);
                        let seg_l = (cum[idx + 1] - cum[idx]).max(1e-9);
                        let frac = ((s_clamped - cum[idx]) / seg_l).clamp(0.0, 1.0);
                        let pos = path[idx] * (1.0 - frac) + path[idx + 1] * frac;
                        let tang = (path[idx + 1] - path[idx]).normalized();
                        let binorm = Vec3::new(-tang.y, tang.x, 0.0).normalized();
                        let normal = Vec3::Z;
                        let extra = if s > total { tang * (s - total) } else { Vec3::ZERO };
                        pos + extra + binorm * gy + normal * gz
                    } else {
                        Vec3::new(gx, gy, gz)
                    }
                };
                let mut contour_ids: Vec<(Vec<usize>, Vec<usize>)> = Vec::with_capacity(contours.len());
                for c in &contours {
                    let mut back = Vec::with_capacity(c.len());
                    let mut front = Vec::with_capacity(c.len());
                    for &(x, y) in c {
                        back.push(mesh.add_vert(place_pt(x, y, 0.0)));
                        front.push(mesh.add_vert(place_pt(x, y, opts.depth)));
                    }
                    contour_ids.push((back, front));
                }
                let outers: Vec<usize> = (0..contours.len()).filter(|&i| depths[i] % 2 == 0).collect();
                for &oi in &outers {
                    let hole_indices: Vec<usize> = contours
                        .iter()
                        .enumerate()
                        .filter(|(hi, _)| {
                            depths[*hi] % 2 == 1
                                && point_in_polygon(contours[*hi][0], &contours[oi])
                                && outers
                                    .iter()
                                    .filter(|&&oj| point_in_polygon(contours[*hi][0], &contours[oj]))
                                    .all(|&oj| signed_area(&contours[oi]).abs() <= signed_area(&contours[oj]).abs())
                        })
                        .map(|(hi, _)| hi)
                        .collect();
                    let holes: Vec<(Vec<(f64, f64)>, Vec<usize>)> = hole_indices
                        .iter()
                        .map(|&hi| (contours[hi].clone(), contour_ids[hi].1.clone()))
                        .collect();
                    let front_tris = triangulate_polygon_with_holes_2d(
                        &contours[oi],
                        &contour_ids[oi].1,
                        &holes,
                    );
                    for t in &front_tris {
                        mesh.add_face(smallvec![t[0], t[1], t[2]], op_id, None);
                    }
                    let back_holes: Vec<(Vec<(f64, f64)>, Vec<usize>)> = hole_indices
                        .iter()
                        .map(|&hi| (contours[hi].clone(), contour_ids[hi].0.clone()))
                        .collect();
                    let back_tris = triangulate_polygon_with_holes_2d(
                        &contours[oi],
                        &contour_ids[oi].0,
                        &back_holes,
                    );
                    for t in &back_tris {
                        mesh.add_face(smallvec![t[0], t[2], t[1]], op_id, None);
                    }
                }
                for (back_ids, front_ids) in &contour_ids {
                    let m = back_ids.len();
                    for k in 0..m {
                        let kn = (k + 1) % m;
                        mesh.add_face(
                            smallvec![back_ids[k], back_ids[kn], front_ids[kn], front_ids[k]],
                            op_id,
                            None,
                        );
                    }
                }
            }
            pen_x += advance;
        }
    }
    if mesh.faces.is_empty() {
        return Err("[CHECK] ttf text3d produced no geometry (unsupported glyphs?)".into());
    }
    if crate::invariants::MeshInvariants::compute(&mesh).watertight {
        mesh.ensure_outward_winding();
    }
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system_font() -> Option<Vec<u8>> {
        for p in [
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ] {
            if let Ok(b) = std::fs::read(p) {
                return Some(b);
            }
        }
        None
    }

    #[test]
    fn ttf_text_extrudes_watertight_glyphs_with_holes() {
        let Some(font) = system_font() else { return };
        let m = make_text_3d_from_ttf("Ago8", &font, 2.0, 0.5, 1).unwrap();
        assert!(!m.faces.is_empty() && !m.verts.is_empty());
        let inv = crate::invariants::MeshInvariants::compute(&m);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "extruded glyphs must be watertight: {inv:?}");
        assert!(inv.volume > 0.0, "extruded glyph volume must be positive: {}", inv.volume);
        assert!(m.verts.iter().all(|v| v.z >= -1e-9 && v.z <= 0.5 + 1e-9), "extrusion depth bounds");

        // C17: extended spacing, align_x, shear, multi-line, and text_on_curve.
        let long_txt = "ABC\nDEF ".repeat(10);
        assert!(long_txt.chars().count() > 64);
        let m_ex = make_text_3d_from_ttf_ex(
            &long_txt,
            &font,
            &TtfTextOptions {
                height: 1.0,
                depth: 0.2,
                char_spacing: 1.2,
                word_spacing: 1.5,
                line_spacing: 1.25,
                shear: 0.2,
                align_x: TextAlignX::Left,
                align_y: TextAlignY::TopBaseline,
                overflow: TextOverflow::Overflow,
                box_width: None,
                curve_on: Some(vec![
                    Vec3::ZERO,
                    Vec3::new(10.0, 5.0, 0.0),
                    Vec3::new(20.0, 0.0, 0.0),
                ]),
            },
            2,
        )
        .unwrap();
        assert!(!m_ex.faces.is_empty());
    }
}
