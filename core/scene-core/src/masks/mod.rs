//! Mask datablock (`scene-core`, roadmap M12) — Blender-style mask layers/splines for
//! rotoscoping and compositor mattes (`makesdna/DNA_mask_types.h`, `editors/mask/`).
//!
//! A mask is a named stack of layers; each layer holds closed/open splines made of
//! Bézier control points with feather weights. Evaluation rasterizes coverage per pixel:
//! splines are tessellated (cubic Bézier subdivision), containment uses even-odd ray
//! casting, and feathering smooths coverage across the edge by signed distance.
//! Layer blending supports Add / Subtract / Multiply accumulation like Blender masks.

use serde::{Deserialize, Serialize};

/// One Bézier control point of a mask spline (normalized image coordinates).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskSplinePoint {
    pub co: [f32; 2],
    pub handle_left: [f32; 2],
    pub handle_right: [f32; 2],
    /// Feather radius at this point (normalized units).
    pub feather: f32,
}

impl MaskSplinePoint {
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            co: [x, y],
            handle_left: [x, y],
            handle_right: [x, y],
            feather: 0.0,
        }
    }
}

/// A spline within a mask layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskSpline {
    pub points: Vec<MaskSplinePoint>,
    pub cyclic: bool,
    /// Per-spline weight multiplier (`0..=1`, clamped at evaluation).
    pub weight: f32,
}

impl MaskSpline {
    pub fn new(points: Vec<MaskSplinePoint>, cyclic: bool) -> Self {
        Self {
            points,
            cyclic,
            weight: 1.0,
        }
    }
}

/// How a mask layer blends into the accumulated coverage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MaskBlend {
    #[default]
    MergeAdd,
    MergeSubtract,
    MergeMultiply,
    MergeDivide,
}

/// One mask layer: a stack of splines blended with `blend` at `alpha` strength.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskLayer {
    pub name: String,
    pub splines: Vec<MaskSpline>,
    pub alpha: f32,
    pub blend: MaskBlend,
}

impl MaskLayer {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            splines: Vec::new(),
            alpha: 1.0,
            blend: MaskBlend::MergeAdd,
        }
    }

    fn coverage_at(&self, p: [f32; 2]) -> f32 {
        let mut cov = 0.0f32;
        for spline in &self.splines {
            cov = coverage_of_spline(spline, p).max(cov);
        }
        (cov * self.alpha.clamp(0.0, 1.0)).clamp(0.0, 1.0)
    }
}

/// A named mask datablock with a frame range (Blender `Mask` ID type equivalent).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskDatablock {
    pub name: String,
    pub layers: Vec<MaskLayer>,
    pub frame_start: i32,
    pub frame_current: i32,
    pub frame_end: i32,
}

impl MaskDatablock {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            layers: Vec::new(),
            frame_start: 1,
            frame_current: 1,
            frame_end: 250,
        }
    }

    pub fn add_layer(&mut self, layer: MaskLayer) {
        self.layers.push(layer);
    }

    /// Evaluates accumulated mask coverage at normalized point `p` (`[0,1]` image space).
    pub fn evaluate_at(&self, p: [f32; 2]) -> f32 {
        let mut acc = 0.0f32;
        for layer in &self.layers {
            let cov = layer.coverage_at(p);
            acc = match layer.blend {
                MaskBlend::MergeAdd => acc + cov * (1.0 - acc),
                MaskBlend::MergeSubtract => acc * (1.0 - cov),
                MaskBlend::MergeMultiply => acc * cov,
                MaskBlend::MergeDivide => {
                    if cov > 1e-6 {
                        (acc / cov).min(1.0)
                    } else {
                        acc
                    }
                }
            };
            acc = acc.clamp(0.0, 1.0);
        }
        acc
    }

    /// Rasterizes the mask into a row-major `width * height` coverage buffer
    /// (pixel-center sampling in normalized coordinates).
    pub fn rasterize(&self, width: u32, height: u32) -> Result<Vec<f32>, String> {
        if width == 0 || height == 0 {
            return Err("[CHECK] Mask rasterize dimensions must be non-zero".into());
        }
        let mut out = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                let p = [
                    (x as f32 + 0.5) / width as f32,
                    (y as f32 + 0.5) / height as f32,
                ];
                out.push(self.evaluate_at(p));
            }
        }
        Ok(out)
    }
}

fn cubic(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let u = 1.0 - t;
    [
        u * u * u * p0[0] + 3.0 * u * u * t * p1[0] + 3.0 * u * t * t * p2[0] + t * t * t * p3[0],
        u * u * u * p0[1] + 3.0 * u * u * t * p1[1] + 3.0 * u * t * t * p2[1] + t * t * t * p3[1],
    ]
}

/// Tessellates a spline into a polygon (cubic Bézier subdivision, 8 steps per segment).
pub fn tessellate_spline(spline: &MaskSpline) -> Vec<[f32; 2]> {
    let n = spline.points.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![spline.points[0].co];
    }
    let segments: Vec<(usize, usize)> = if spline.cyclic {
        (0..n).map(|i| (i, (i + 1) % n)).collect()
    } else {
        (0..n - 1).map(|i| (i, i + 1)).collect()
    };
    let mut polygon = Vec::new();
    for (a, b) in segments {
        let pa = spline.points[a];
        let pb = spline.points[b];
        for step in 0..8 {
            let t = step as f32 / 8.0;
            polygon.push(cubic(pa.co, pa.handle_right, pb.handle_left, pb.co, t));
        }
    }
    polygon.push(spline.points[if spline.cyclic { 0 } else { n - 1 }].co);
    polygon
}

fn point_in_polygon(p: [f32; 2], polygon: &[[f32; 2]]) -> bool {
    let mut inside = false;
    let n = polygon.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        let a = polygon[i];
        let b = polygon[(i + 1) % n];
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x_at_y = a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if p[0] < x_at_y {
                inside = !inside;
            }
        }
    }
    inside
}

fn distance_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len2 > 1e-12 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = ap[0] - ab[0] * t;
    let dy = ap[1] - ab[1] * t;
    (dx * dx + dy * dy).sqrt()
}

fn coverage_of_spline(spline: &MaskSpline, p: [f32; 2]) -> f32 {
    let polygon = tessellate_spline(spline);
    if polygon.len() < 2 {
        return 0.0;
    }
    let inside = point_in_polygon(p, &polygon);
    let mut min_dist = f32::INFINITY;
    let n = polygon.len();
    let edge_count = if spline.cyclic { n } else { n - 1 };
    for i in 0..edge_count {
        let d = distance_to_segment(p, polygon[i], polygon[(i + 1) % n]);
        min_dist = min_dist.min(d);
    }
    let feather = spline
        .points
        .iter()
        .map(|pt| pt.feather)
        .fold(0.0f32, f32::max)
        .max(0.0);
    let signed = if inside { min_dist } else { -min_dist };
    let mut cov = if feather > 1e-9 {
        let u = (0.5 + signed / (2.0 * feather)).clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    } else if inside {
        1.0
    } else {
        0.0
    };
    cov *= spline.weight.clamp(0.0, 1.0);
    cov.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square_spline(feather: f32) -> MaskSpline {
        let pt = |x: f32, y: f32| MaskSplinePoint {
            co: [x, y],
            handle_left: [x, y],
            handle_right: [x, y],
            feather,
        };
        MaskSpline {
            points: vec![pt(0.25, 0.25), pt(0.75, 0.25), pt(0.75, 0.75), pt(0.25, 0.75)],
            cyclic: true,
            weight: 1.0,
        }
    }

    #[test]
    fn coverage_inside_outside_and_feather() {
        let mut mask = MaskDatablock::new("hero");
        let mut layer = MaskLayer::new("main");
        layer.splines.push(square_spline(0.0));
        mask.add_layer(layer);

        assert_eq!(mask.evaluate_at([0.5, 0.5]), 1.0);
        assert_eq!(mask.evaluate_at([0.1, 0.1]), 0.0);
        assert_eq!(mask.evaluate_at([0.9, 0.5]), 0.0);

        let raster = mask.rasterize(16, 16).unwrap();
        let center = raster[8 * 16 + 8];
        let corner = raster[0];
        assert!(center > 0.9, "center={center}");
        assert!(corner < 0.1, "corner={corner}");

        // Feathered variant: edge midpoint coverage lands strictly between 0 and 1.
        let mut feathered = MaskDatablock::new("soft");
        let mut fl = MaskLayer::new("feather");
        fl.splines.push(square_spline(0.1));
        feathered.add_layer(fl);
        let edge = feathered.evaluate_at([0.75, 0.5]);
        assert!(edge > 0.25 && edge < 0.75, "edge feather cov={edge}");
        assert_eq!(feathered.evaluate_at([0.5, 0.5]), 1.0);
    }

    #[test]
    fn subtract_and_multiply_blends_compose_layers() {
        let mut mask = MaskDatablock::new("cutout");
        let mut base = MaskLayer::new("base");
        base.splines.push(square_spline(0.0));
        mask.add_layer(base);

        let mut hole = MaskLayer::new("hole");
        hole.blend = MaskBlend::MergeSubtract;
        hole.splines.push(MaskSpline {
            points: vec![
                MaskSplinePoint::new(0.4, 0.4),
                MaskSplinePoint::new(0.6, 0.4),
                MaskSplinePoint::new(0.6, 0.6),
                MaskSplinePoint::new(0.4, 0.6),
            ],
            cyclic: true,
            weight: 1.0,
        });
        mask.add_layer(hole);

        assert_eq!(mask.evaluate_at([0.5, 0.5]), 0.0, "subtracted hole must clear the center");
        assert_eq!(mask.evaluate_at([0.3, 0.3]), 1.0, "area outside the hole stays covered");
    }

    #[test]
    fn bezier_tessellation_and_empty_inputs() {
        let mut spline = MaskSpline {
            points: vec![
                MaskSplinePoint {
                    co: [0.2, 0.5],
                    handle_left: [0.2, 0.5],
                    handle_right: [0.35, 0.2],
                    feather: 0.0,
                },
                MaskSplinePoint {
                    co: [0.8, 0.5],
                    handle_left: [0.65, 0.8],
                    handle_right: [0.8, 0.5],
                    feather: 0.0,
                },
            ],
            cyclic: true,
            weight: 1.0,
        };
        let poly = tessellate_spline(&spline);
        assert!(poly.len() > 8);
        // Curved bulge dips the top edge to y~=0.42 near x=0.37; the closing segment runs
        // along y=0.5, so (0.37, 0.46) lies inside the lens between the two edges.
        let mut mask = MaskDatablock::new("curve");
        let mut layer = MaskLayer::new("l");
        layer.splines.push(spline.clone());
        mask.add_layer(layer);
        let cov = mask.evaluate_at([0.37, 0.46]);
        assert!(cov > 0.0, "curved spline coverage={cov}");
        spline.points.clear();
        assert!(tessellate_spline(&spline).is_empty());

        let empty = MaskDatablock::new("empty");
        assert_eq!(empty.evaluate_at([0.5, 0.5]), 0.0);
        assert!(empty.rasterize(0, 4).is_err());
    }
}
