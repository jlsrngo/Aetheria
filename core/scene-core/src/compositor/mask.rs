//! 2D Roto Mask datablock (`scene_core::compositor::mask`, kernel K-CMP8).
//!
//! Bezier splines with per-point feather widths, per-frame shape keys
//! (linear interpolation, topology must match), cyclic/open splines
//! with optional fill, and 9 layer blend modes — rasterized to a
//! grayscale FloatImage at a given frame. Positions are normalized
//! image coordinates (x = fraction of width, y = fraction of height
//! from the top row); feather widths are in normalized x units.
//!
//! Rasterizer (documented v1, replacing Blender's CDT/Sweep-Line
//! solvers): cubic Bezier segments are flattened with fixed
//! 16-step subdivision; per-pixel inside test is even-odd over the
//! flattened polygons (union across splines of a layer); the soft
//! edge comes from the signed distance to the nearest flattened
//! segment ramped over the nearest segment's feather width
//! (`alpha = clamp(0.5 + signed / feather)` for filled splines,
//! `clamp(1 - |signed| / feather)` band for no-fill splines).
//! Point/plane track parenting is deferred (tracks arrive with the
//! clip-tracking system); shape keys carry the animation.

use serde::{Deserialize, Serialize};

use super::nodes::FloatImage;

/// One Bezier control point with independent feather width.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskPoint {
    pub x: f32,
    pub y: f32,
    pub handle_left: [f32; 2],
    pub handle_right: [f32; 2],
    /// Feather width at this point (normalized x units; 0 = hard edge).
    #[serde(default)]
    pub feather: f32,
}

/// One mask spline (Bezier chain, optionally cyclic/filled).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskSpline {
    pub points: Vec<MaskPoint>,
    #[serde(default)]
    pub cyclic: bool,
    #[serde(default = "default_true_mask")]
    pub use_fill: bool,
}

fn default_true_mask() -> bool {
    true
}

/// Per-frame shape key: point sets per spline index (topology must
/// match the base splines exactly).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskShapeKey {
    pub frame: f64,
    pub splines: Vec<Vec<MaskPoint>>,
}

/// Mask layer blend modes (Blender's 9 mask layer blends).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskBlendMode {
    #[default]
    Add,
    Subtract,
    Multiply,
    Darken,
    Lighten,
    Difference,
    MergeAdd,
    MergeSubtract,
    Replace,
}

/// One mask layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskLayer {
    pub name: String,
    pub splines: Vec<MaskSpline>,
    #[serde(default)]
    pub blend: MaskBlendMode,
    #[serde(default)]
    pub invert: bool,
    #[serde(default = "default_one_mask")]
    pub alpha: f32,
    #[serde(default)]
    pub shape_keys: Vec<MaskShapeKey>,
}

fn default_one_mask() -> f32 {
    1.0
}

/// A complete roto mask datablock (ordered layers).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MaskDatablock {
    pub layers: Vec<MaskLayer>,
}

#[derive(Debug, Clone, Copy)]
struct FlatVertex {
    x: f32,
    y: f32,
    feather: f32,
}

fn flatten_spline(spline: &MaskSpline) -> Vec<FlatVertex> {
    let pts = &spline.points;
    if pts.is_empty() {
        return Vec::new();
    }
    if pts.len() == 1 {
        return vec![FlatVertex {
            x: pts[0].x,
            y: pts[0].y,
            feather: pts[0].feather,
        }];
    }
    let segments: Vec<(MaskPoint, MaskPoint)> = if spline.cyclic {
        pts.iter().zip(pts.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)).collect()
    } else {
        pts.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let steps = 16usize;
    let mut out: Vec<FlatVertex> = Vec::new();
    for (p0, p1) in segments {
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let mt = 1.0 - t;
            let x = mt * mt * mt * p0.x
                + 3.0 * mt * mt * t * p0.handle_right[0]
                + 3.0 * mt * t * t * p1.handle_left[0]
                + t * t * t * p1.x;
            let y = mt * mt * mt * p0.y
                + 3.0 * mt * mt * t * p0.handle_right[1]
                + 3.0 * mt * t * t * p1.handle_left[1]
                + t * t * t * p1.y;
            out.push(FlatVertex {
                x,
                y,
                feather: p0.feather * (1.0 - t) + p1.feather * t,
            });
        }
    }
    out.push(FlatVertex {
        x: pts.last().unwrap().x,
        y: pts.last().unwrap().y,
        feather: pts.last().unwrap().feather,
    });
    out
}

fn point_in_polygon(poly: &[FlatVertex], x: f32, y: f32) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        let a = &poly[i];
        let b = &poly[(i + 1) % n];
        if (a.y > y) != (b.y > y) {
            let x_int = a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y);
            if x < x_int {
                inside = !inside;
            }
        }
    }
    inside
}

fn segment_distance(px_: f32, py_: f32, a: &FlatVertex, b: &FlatVertex) -> (f32, f32) {
    // Returns (distance, feather at closest point).
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((px_ - a.x) * dx + (py_ - a.y) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let cx = a.x + dx * t;
    let cy = a.y + dy * t;
    let d = ((px_ - cx).powi(2) + (py_ - cy).powi(2)).sqrt();
    (d, a.feather * (1.0 - t) + b.feather * t)
}

fn interpolate_points(a: &MaskPoint, b: &MaskPoint, t: f32) -> MaskPoint {
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    MaskPoint {
        x: lerp(a.x, b.x),
        y: lerp(a.y, b.y),
        handle_left: [lerp(a.handle_left[0], b.handle_left[0]), lerp(a.handle_left[1], b.handle_left[1])],
        handle_right: [lerp(a.handle_right[0], b.handle_right[0]), lerp(a.handle_right[1], b.handle_right[1])],
        feather: lerp(a.feather, b.feather),
    }
}

fn splines_at_frame(layer: &MaskLayer, frame: f64) -> Result<Vec<MaskSpline>, String> {
    if layer.shape_keys.is_empty() {
        return Ok(layer.splines.clone());
    }
    let mut keys: Vec<&MaskShapeKey> = layer.shape_keys.iter().collect();
    keys.sort_by(|a, b| a.frame.partial_cmp(&b.frame).unwrap_or(std::cmp::Ordering::Equal));
    let check_topology = |key: &MaskShapeKey| -> Result<(), String> {
        if key.splines.len() != layer.splines.len() {
            return Err(format!(
                "[CHECK] mask shape key at frame {} has {} splines, base has {}",
                key.frame,
                key.splines.len(),
                layer.splines.len()
            ));
        }
        for (i, (k, base)) in key.splines.iter().zip(layer.splines.iter()).enumerate() {
            if k.len() != base.points.len() {
                return Err(format!(
                    "[CHECK] mask shape key at frame {} spline {i} has {} points, base has {}",
                    key.frame,
                    k.len(),
                    base.points.len()
                ));
            }
        }
        Ok(())
    };
    for k in &keys {
        check_topology(k)?;
    }
    let pick = |key: &MaskShapeKey| -> Vec<MaskSpline> {
        layer
            .splines
            .iter()
            .enumerate()
            .map(|(i, base)| MaskSpline {
                points: key.splines[i].clone(),
                cyclic: base.cyclic,
                use_fill: base.use_fill,
            })
            .collect()
    };
    if frame <= keys.first().unwrap().frame {
        return Ok(pick(keys.first().unwrap()));
    }
    if frame >= keys.last().unwrap().frame {
        return Ok(pick(keys.last().unwrap()));
    }
    for pair in keys.windows(2) {
        let (ka, kb) = (pair[0], pair[1]);
        if frame >= ka.frame && frame <= kb.frame {
            let span = kb.frame - ka.frame;
            let t = if span > 0.0 { ((frame - ka.frame) / span) as f32 } else { 0.0 };
            let mut out: Vec<MaskSpline> = Vec::with_capacity(layer.splines.len());
            for i in 0..layer.splines.len() {
                let base = &layer.splines[i];
                let points = ka.splines[i]
                    .iter()
                    .zip(kb.splines[i].iter())
                    .map(|(a, b)| interpolate_points(a, b, t))
                    .collect();
                out.push(MaskSpline {
                    points,
                    cyclic: base.cyclic,
                    use_fill: base.use_fill,
                });
            }
            return Ok(out);
        }
    }
    Ok(layer.splines.clone())
}

fn spline_alpha(spline: &MaskSpline, poly: &[FlatVertex], x: f32, y: f32) -> f32 {
    if poly.is_empty() {
        return 0.0;
    }
    let inside = spline.use_fill && point_in_polygon(poly, x, y);
    let mut min_d = f32::INFINITY;
    let mut feather = 0.0f32;
    let seg_count = if spline.cyclic { poly.len() } else { poly.len().saturating_sub(1) };
    for i in 0..seg_count {
        let a = &poly[i];
        let b = &poly[(i + 1) % poly.len()];
        let (d, f) = segment_distance(x, y, a, b);
        if d < min_d {
            min_d = d;
            feather = f;
        }
    }
    if feather <= 0.0 {
        return if spline.use_fill && inside { 1.0 } else { 0.0 };
    }
    if spline.use_fill {
        let signed = if inside { min_d } else { -min_d };
        (0.5 + signed / feather).clamp(0.0, 1.0)
    } else {
        // No-fill: only the feather band around the spline stroke.
        (1.0 - min_d / feather).clamp(0.0, 1.0)
    }
}

fn blend_layer(acc: f32, layer_v: f32, mode: MaskBlendMode) -> f32 {
    match mode {
        MaskBlendMode::Add => acc + layer_v,
        MaskBlendMode::Subtract => acc - layer_v,
        MaskBlendMode::Multiply => acc * layer_v,
        MaskBlendMode::Darken => acc.min(layer_v),
        MaskBlendMode::Lighten => acc.max(layer_v),
        MaskBlendMode::Difference => (acc - layer_v).abs(),
        // Union-style blends (documented v1 mapping).
        MaskBlendMode::MergeAdd => 1.0 - (1.0 - acc) * (1.0 - layer_v),
        MaskBlendMode::MergeSubtract => (acc - layer_v).clamp(0.0, 1.0),
        MaskBlendMode::Replace => layer_v,
    }
    .clamp(0.0, 1.0)
}

/// Rasterizes the mask datablock at `frame` (K-CMP8).
pub(crate) fn rasterize_mask(
    block: &MaskDatablock,
    frame: f64,
    width: u32,
    height: u32,
) -> Result<FloatImage, String> {
    if width == 0 || height == 0 {
        return Err("[CHECK] mask raster dimensions must be non-zero".into());
    }
    if !frame.is_finite() {
        return Err("[CHECK] mask frame must be finite".into());
    }
    // Flatten every (layer, spline) once, keeping spline metadata.
    let mut layers_flat: Vec<(MaskLayer, Vec<(MaskSpline, Vec<FlatVertex>)>)> = Vec::new();
    for layer in &block.layers {
        let splines = splines_at_frame(layer, frame)?;
        let polys: Vec<(MaskSpline, Vec<FlatVertex>)> = splines
            .into_iter()
            .map(|s| {
                let poly = flatten_spline(&s);
                (s, poly)
            })
            .collect();
        layers_flat.push((layer.clone(), polys));
    }
    let mut data = vec![0.0f32; (width as usize) * (height as usize) * 4];
    for y in 0..height {
        for x in 0..width {
            let (nx, ny) = (
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            );
            let mut acc = 0.0f32;
            for (layer, polys) in &layers_flat {
                let mut layer_v = 0.0f32;
                for (spline, poly) in polys {
                    let v = spline_alpha(spline, poly, nx, ny);
                    layer_v = layer_v.max(v);
                }
                if layer.invert {
                    layer_v = 1.0 - layer_v;
                }
                layer_v *= layer.alpha;
                acc = blend_layer(acc, layer_v, layer.blend);
            }
            let i = ((y * width + x) * 4) as usize;
            data[i] = acc;
            data[i + 1] = acc;
            data[i + 2] = acc;
            data[i + 3] = 1.0;
        }
    }
    Ok(FloatImage {
        width,
        height,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f32, y: f32, feather: f32) -> MaskPoint {
        MaskPoint {
            x,
            y,
            handle_left: [x, y],
            handle_right: [x, y],
            feather,
        }
    }

    fn square_spline(feather: f32) -> MaskSpline {
        MaskSpline {
            points: vec![
                pt(0.25, 0.25, feather),
                pt(0.75, 0.25, feather),
                pt(0.75, 0.75, feather),
                pt(0.25, 0.75, feather),
            ],
            cyclic: true,
            use_fill: true,
        }
    }

    fn block_with(spline: MaskSpline) -> MaskDatablock {
        MaskDatablock {
            layers: vec![MaskLayer {
                name: "L".into(),
                splines: vec![spline],
                blend: MaskBlendMode::Replace,
                invert: false,
                alpha: 1.0,
                shape_keys: vec![],
            }],
        }
    }

    #[test]
    fn hard_square_fill_center_and_corner() {
        let img = rasterize_mask(&block_with(square_spline(0.0)), 0.0, 5, 5).unwrap();
        let at = |x: usize, y: usize| img.data[(y * 5 + x) * 4];
        assert_eq!(at(2, 2), 1.0, "center inside");
        assert_eq!(at(0, 0), 0.0, "corner outside");
        assert_eq!(img.data[3], 1.0, "alpha opaque");
    }

    #[test]
    fn feather_ramps_at_boundary() {
        // Feather 0.2 in normalized units: boundary pixel at the
        // spline edge (x=1.25/5=0.25 edge, pixel center 1.5/5=0.3 is
        // 0.05 inside -> alpha = 0.5 + 0.05/0.2 = 0.75).
        let img = rasterize_mask(&block_with(square_spline(0.2)), 0.0, 5, 5).unwrap();
        let at = |x: usize, y: usize| img.data[(y * 5 + x) * 4];
        let edge = at(1, 2);
        assert!((edge - 0.75).abs() < 1e-4, "feather edge alpha: {edge}");
        assert_eq!(at(2, 2), 1.0, "deep inside saturates");
    }

    #[test]
    fn shape_key_interpolation_moves_spline() {
        let mut layer = MaskLayer {
            name: "L".into(),
            splines: vec![square_spline(0.0)],
            blend: MaskBlendMode::Replace,
            invert: false,
            alpha: 1.0,
            shape_keys: vec![
                MaskShapeKey {
                    frame: 0.0,
                    splines: vec![square_spline(0.0).points],
                },
                MaskShapeKey {
                    frame: 10.0,
                    splines: vec![vec![
                        pt(0.5, 0.25, 0.0),
                        pt(1.0, 0.25, 0.0),
                        pt(1.0, 0.75, 0.0),
                        pt(0.5, 0.75, 0.0),
                    ]],
                },
            ],
        };
        // Frame 5: square shifted +0.125 -> spans x 0.375..0.875.
        let block = MaskDatablock {
            layers: vec![layer.clone()],
        };
        let img = rasterize_mask(&block, 5.0, 8, 8).unwrap();
        let at = |x: usize, y: usize| img.data[(y * 8 + x) * 4];
        assert_eq!(at(6, 4), 1.0, "shifted square covers x=6 at mid frame");
        assert_eq!(at(1, 4), 0.0, "left of shifted square empty");
        // Topology mismatch is a [CHECK] error.
        layer.shape_keys[0].splines[0].pop();
        let block = MaskDatablock { layers: vec![layer] };
        let err = rasterize_mask(&block, 5.0, 8, 8).unwrap_err();
        assert!(err.contains("[CHECK]"), "topology err: {err}");
    }

    #[test]
    fn layer_blend_multiply_overlap() {
        let half = MaskLayer {
            name: "half".into(),
            splines: vec![square_spline(0.0)],
            blend: MaskBlendMode::Replace,
            invert: false,
            alpha: 0.5,
            shape_keys: vec![],
        };
        let mul = MaskLayer {
            name: "mul".into(),
            splines: vec![square_spline(0.0)],
            blend: MaskBlendMode::Multiply,
            invert: false,
            alpha: 1.0,
            shape_keys: vec![],
        };
        let block = MaskDatablock {
            layers: vec![half, mul],
        };
        let img = rasterize_mask(&block, 0.0, 5, 5).unwrap();
        // Center: 0.5 (replace) then * 1.0 (multiply by full) = 0.5.
        assert!((img.data[(2 * 5 + 2) * 4] - 0.5).abs() < 1e-6);
    }
}
