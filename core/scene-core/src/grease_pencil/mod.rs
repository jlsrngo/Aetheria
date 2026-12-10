//! Grease Pencil datablock (`scene-core`, roadmap M14) — layered 2D stroke animation
//! data (Blender `DNA_grease_pencil_types.h` / `blenkernel/intern/grease_pencil.cc`
//! equivalent): named layers, keyframed stroke frames, per-point pressure, and
//! hold-interpolation evaluation (a frame shows the most recent keyframed stroke set).
//!
//! Stroke *geometry operations* (simplify, fills, modifiers) live in
//! `core/geometry/src/grease_pencil/` (M15); this module owns only the datablock data
//! and its temporal evaluation semantics.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One stroke control point: 3D position (GP strokes live in object space), pressure
/// in `[0, 1]`, and an optional vertex-group weight for GP vertex-group deformation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpPoint {
    pub co: [f32; 3],
    pub pressure: f32,
    pub vertex_group_weight: f32,
}

impl GpPoint {
    pub fn new(x: f32, y: f32, z: f32) -> Self {
        Self {
            co: [x, y, z],
            pressure: 1.0,
            vertex_group_weight: 0.0,
        }
    }
}

/// A single polyline stroke belonging to one keyframed GP frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpStroke {
    pub points: Vec<GpPoint>,
    /// Index into the datablock's material name list (stroke color/opacity source).
    pub material_index: usize,
    /// Whether the stroke is a closed outline (fill outline).
    pub cyclic: bool,
}

impl GpStroke {
    pub fn new(points: Vec<GpPoint>) -> Self {
        Self {
            points,
            material_index: 0,
            cyclic: false,
        }
    }
}

/// All strokes keyframed at one frame number within a layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpFrame {
    pub frame_number: i32,
    pub strokes: Vec<GpStroke>,
}

/// One animation layer: keyframed frames held until the next keyframe (Blender GP default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpLayer {
    pub name: String,
    /// Keyframed frames keyed by frame number.
    pub frames: BTreeMap<i32, GpFrame>,
    pub opacity: f32,
    pub hide: bool,
}

impl GpLayer {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            frames: BTreeMap::new(),
            opacity: 1.0,
            hide: false,
        }
    }

    /// Adds (or replaces) the stroke set of one keyframe.
    pub fn add_stroke(&mut self, frame_number: i32, stroke: GpStroke) {
        self.frames
            .entry(frame_number)
            .or_insert_with(|| GpFrame {
                frame_number,
                strokes: Vec::new(),
            })
            .strokes
            .push(stroke);
    }

    /// Strokes visible at `frame`: the most recent keyframe at or before it (hold).
    pub fn strokes_at(&self, frame: i32) -> &[GpStroke] {
        if self.hide {
            return &[];
        }
        match self.frames.range(..=frame).next_back() {
            Some((_, gp_frame)) => &gp_frame.strokes,
            None => &[],
        }
    }

    /// First/last keyframed frame numbers, if any.
    pub fn frame_range(&self) -> Option<(i32, i32)> {
        let first = self.frames.keys().next().copied();
        let last = self.frames.keys().next_back().copied();
        match (first, last) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        }
    }
}

/// A Grease Pencil datablock: named layers of keyframed strokes (2D hand-drawn animation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GreasePencilDatablock {
    pub name: String,
    pub layers: Vec<GpLayer>,
    /// Material names indexed by `GpStroke::material_index`.
    pub materials: Vec<String>,
}

impl GreasePencilDatablock {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            layers: Vec::new(),
            materials: vec!["pencil".to_string()],
        }
    }

    pub fn add_layer(&mut self, layer: GpLayer) {
        self.layers.push(layer);
    }

    pub fn layer(&self, name: &str) -> Option<&GpLayer> {
        self.layers.iter().find(|l| l.name == name)
    }

    pub fn layer_mut(&mut self, name: &str) -> Option<&mut GpLayer> {
        self.layers.iter_mut().find(|l| l.name == name)
    }

    /// All strokes visible at `frame` across visible layers, as `(layer_index, stroke)` pairs.
    pub fn strokes_at(&self, frame: i32) -> Vec<(usize, &GpStroke)> {
        let mut out = Vec::new();
        for (idx, layer) in self.layers.iter().enumerate() {
            for stroke in layer.strokes_at(frame) {
                out.push((idx, stroke));
            }
        }
        out
    }

    /// Overall keyframed range across layers.
    pub fn frame_range(&self) -> Option<(i32, i32)> {
        let mut first: Option<i32> = None;
        let mut last: Option<i32> = None;
        for layer in &self.layers {
            if let Some((a, b)) = layer.frame_range() {
                first = Some(first.map_or(a, |f| f.min(a)));
                last = Some(last.map_or(b, |l| l.max(b)));
            }
        }
        match (first, last) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        }
    }

    /// Total stroke count across all keyframes of all layers.
    pub fn total_strokes(&self) -> usize {
        self.layers
            .iter()
            .flat_map(|l| l.frames.values())
            .map(|f| f.strokes.len())
            .sum()
    }
}

/// GP modifier: simplifies a stroke with Ramer–Douglas–Peucker, preserving per-point
/// pressure/vertex-group data of surviving points (Blender Simplify modifier equivalent).
pub fn gp_simplify_stroke(stroke: &GpStroke, tolerance: f32) -> GpStroke {
    let pts = &stroke.points;
    if pts.len() <= 2 || !(tolerance > 0.0) {
        return stroke.clone();
    }
    let coord = |i: usize| -> (f64, f64, f64) {
        let c = pts[i].co;
        (c[0] as f64, c[1] as f64, c[2] as f64)
    };
    let dist = |p: (f64, f64, f64), a: (f64, f64, f64), b: (f64, f64, f64)| -> f64 {
        let ab = (b.0 - a.0, b.1 - a.1, b.2 - a.2);
        let ap = (p.0 - a.0, p.1 - a.1, p.2 - a.2);
        let len2 = ab.0 * ab.0 + ab.1 * ab.1 + ab.2 * ab.2;
        if len2 <= 1e-24 {
            return (ap.0 * ap.0 + ap.1 * ap.1 + ap.2 * ap.2).sqrt();
        }
        let t = ((ap.0 * ab.0 + ap.1 * ab.1 + ap.2 * ab.2) / len2).clamp(0.0, 1.0);
        let dx = ap.0 - ab.0 * t;
        let dy = ap.1 - ab.1 * t;
        let dz = ap.2 - ab.2 * t;
        (dx * dx + dy * dy + dz * dz).sqrt()
    };
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let (a, b) = (coord(start), coord(end));
        let mut max_d = -1.0f64;
        let mut max_i = start;
        for i in (start + 1)..end {
            let d = dist(coord(i), a, b);
            if d > max_d {
                max_d = d;
                max_i = i;
            }
        }
        if max_d > tolerance as f64 {
            keep[max_i] = true;
            stack.push((start, max_i));
            stack.push((max_i, end));
        }
    }
    GpStroke {
        points: pts
            .iter()
            .zip(keep.iter())
            .filter(|(_, k)| **k)
            .map(|(p, _)| *p)
            .collect(),
        material_index: stroke.material_index,
        cyclic: stroke.cyclic,
    }
}

/// GP modifier: scales per-point pressure (rendered thickness proxy).
pub fn gp_thickness(stroke: &GpStroke, factor: f32) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        p.pressure = (p.pressure * factor).clamp(0.0, 1.0);
    }
    out
}

/// GP modifier: splits a stroke into dash sub-strokes by arc length (Blender Dash).
pub fn gp_dash_stroke(stroke: &GpStroke, dash_length: f32, gap_length: f32) -> Vec<GpStroke> {
    if stroke.points.len() < 2 || !(dash_length > 0.0) || gap_length < 0.0 {
        return vec![stroke.clone()];
    }
    let seg_len = |a: &GpPoint, b: &GpPoint| -> f32 {
        let dx = b.co[0] - a.co[0];
        let dy = b.co[1] - a.co[1];
        let dz = b.co[2] - a.co[2];
        (dx * dx + dy * dy + dz * dz).sqrt()
    };
    let lerp_point = |a: &GpPoint, b: &GpPoint, t: f32| GpPoint {
        co: [
            a.co[0] + (b.co[0] - a.co[0]) * t,
            a.co[1] + (b.co[1] - a.co[1]) * t,
            a.co[2] + (b.co[2] - a.co[2]) * t,
        ],
        pressure: a.pressure + (b.pressure - a.pressure) * t,
        vertex_group_weight: a.vertex_group_weight + (b.vertex_group_weight - a.vertex_group_weight) * t,
    };
    let mut dashes: Vec<GpStroke> = Vec::new();
    let mut current: Vec<GpPoint> = Vec::new();
    let mut in_dash = true;
    let mut phase_left = dash_length;
    current.push(stroke.points[0]);
    for w in stroke.points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let seg = seg_len(&a, &b);
        if seg <= 1e-12 {
            continue;
        }
        let mut consumed = 0.0f32;
        while consumed < seg {
            let step = (seg - consumed).min(phase_left);
            let t = (consumed + step) / seg;
            let point = if step >= seg - consumed {
                b
            } else {
                lerp_point(&a, &b, t)
            };
            if in_dash {
                current.push(point);
            }
            consumed += step;
            phase_left -= step;
            if phase_left <= 1e-9 {
                if in_dash && current.len() >= 2 {
                    dashes.push(GpStroke {
                        points: std::mem::take(&mut current),
                        material_index: stroke.material_index,
                        cyclic: false,
                    });
                } else {
                    current.clear();
                }
                in_dash = !in_dash;
                phase_left = if in_dash { dash_length } else { gap_length };
                if in_dash && phase_left <= 1e-9 {
                    // Zero gap: next segment starts a new dash immediately.
                    current.push(point);
                }
            }
        }
    }
    if in_dash && current.len() >= 2 {
        dashes.push(GpStroke {
            points: current,
            material_index: stroke.material_index,
            cyclic: false,
        });
    }
    if dashes.is_empty() {
        vec![stroke.clone()]
    } else {
        dashes
    }
}

/// GP modifier: shifts every keyframe of a layer by `frame_shift` (Blender Time offset).
pub fn gp_time_offset(layer: &mut GpLayer, frame_shift: i32) {
    if frame_shift == 0 {
        return;
    }
    let shifted: std::collections::BTreeMap<i32, GpFrame> = layer
        .frames
        .iter()
        .map(|(f, frame)| {
            (
                f + frame_shift,
                GpFrame {
                    frame_number: f + frame_shift,
                    strokes: frame.strokes.clone(),
                },
            )
        })
        .collect();
    layer.frames = shifted;
}

/// GP modifier: trims every stroke to a maximum arc length.
pub fn gp_length_trim(stroke: &GpStroke, max_length: f32) -> GpStroke {
    if !(max_length > 0.0) || stroke.points.len() < 2 {
        return stroke.clone();
    }
    let mut out: Vec<GpPoint> = vec![stroke.points[0]];
    let mut traveled = 0.0f32;
    for w in stroke.points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let dx = b.co[0] - a.co[0];
        let dy = b.co[1] - a.co[1];
        let dz = b.co[2] - a.co[2];
        let seg = (dx * dx + dy * dy + dz * dz).sqrt();
        if traveled + seg >= max_length {
            let t = if seg > 0.0 { (max_length - traveled) / seg } else { 0.0 };
            out.push(GpPoint {
                co: [
                    a.co[0] + dx * t,
                    a.co[1] + dy * t,
                    a.co[2] + dz * t,
                ],
                pressure: a.pressure + (b.pressure - a.pressure) * t,
                vertex_group_weight: a.vertex_group_weight
                    + (b.vertex_group_weight - a.vertex_group_weight) * t,
            });
            break;
        }
        traveled += seg;
        out.push(b);
    }
    GpStroke {
        points: out,
        material_index: stroke.material_index,
        cyclic: stroke.cyclic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(coords: &[[f32; 3]]) -> GpStroke {
        GpStroke::new(
            coords
                .iter()
                .map(|[x, y, z]| GpPoint::new(*x, *y, *z))
                .collect(),
        )
    }

    #[test]
    fn hold_evaluation_returns_most_recent_keyframe() {
        let mut datablock = GreasePencilDatablock::new("hero");
        let mut layer = GpLayer::new("ink");
        layer.add_stroke(1, stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]));
        layer.add_stroke(10, stroke(&[[0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 2.0, 0.0]]));
        datablock.add_layer(layer);

        assert!(datablock.strokes_at(0).is_empty(), "before the first keyframe nothing shows");
        let at5 = datablock.strokes_at(5);
        assert_eq!(at5.len(), 1);
        assert_eq!(at5[0].1.points.len(), 2, "frame 5 holds frame 1 strokes");
        let at10 = datablock.strokes_at(10);
        assert_eq!(at10[0].1.points.len(), 3);
        assert_eq!(datablock.strokes_at(99)[0].1.points.len(), 3);
        assert_eq!(datablock.frame_range(), Some((1, 10)));
        assert_eq!(datablock.total_strokes(), 2);
    }

    #[test]
    fn hidden_layers_and_multiple_layers_compose() {
        let mut datablock = GreasePencilDatablock::new("scene");
        let mut ink = GpLayer::new("ink");
        ink.add_stroke(1, stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]));
        datablock.add_layer(ink);
        let mut hidden = GpLayer::new("sketch");
        hidden.hide = true;
        hidden.add_stroke(1, stroke(&[[2.0, 2.0, 0.0], [3.0, 2.0, 0.0]]));
        datablock.add_layer(hidden);

        let visible = datablock.strokes_at(1);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].0, 0, "only the visible layer contributes");
        assert_eq!(datablock.layer("sketch").unwrap().strokes_at(1).len(), 0);
        assert!(datablock.layer_mut("sketch").is_some());
        assert!(datablock.layer("missing").is_none());
    }

    #[test]
    fn serde_roundtrip_preserves_datablock() {
        let mut datablock = GreasePencilDatablock::new("hero");
        let mut layer = GpLayer::new("ink");
        let mut s = stroke(&[[0.0, 0.0, 0.0], [0.5, 0.25, 0.0]]);
        s.cyclic = true;
        s.points[1].pressure = 0.6;
        layer.add_stroke(-3, s);
        datablock.add_layer(layer);

        let json = serde_json::to_string(&datablock).unwrap();
        let back: GreasePencilDatablock = serde_json::from_str(&json).unwrap();
        assert_eq!(back, datablock);
        assert_eq!(back.strokes_at(-3).len(), 1);
        assert!(back.strokes_at(-4).is_empty());
    }

    #[test]
    fn gp_modifiers_simplify_thickness_dash_trim_and_time_offset() {
        let line = GpStroke::new(
            (0..=10)
                .map(|i| {
                    let mut p = GpPoint::new(i as f32, if i == 5 { 0.05 } else { 0.0 }, 0.0);
                    p.pressure = 0.5;
                    p
                })
                .collect(),
        );
        let simplified = gp_simplify_stroke(&line, 0.1);
        assert_eq!(simplified.points.len(), 2, "near-collinear stroke simplifies to endpoints");
        let kept = gp_simplify_stroke(&line, 0.01);
        assert!(kept.points.len() > 2);

        let thick = gp_thickness(&line, 2.0);
        assert_eq!(thick.points[0].pressure, 1.0, "pressure clamps at 1");

        let dashes = gp_dash_stroke(&line, 2.0, 1.0);
        assert!(dashes.len() >= 3, "dash/gap 2/1 over length 10 -> several dashes: {}", dashes.len());
        for d in &dashes {
            assert!(d.points.len() >= 2);
        }

        let trimmed = gp_length_trim(&line, 3.5);
        assert_eq!(trimmed.points.last().unwrap().co[0], 3.5);

        let mut layer = GpLayer::new("ink");
        layer.add_stroke(1, line.clone());
        gp_time_offset(&mut layer, 9);
        assert!(layer.strokes_at(9).is_empty());
        assert_eq!(layer.strokes_at(10).len(), 1);
        assert_eq!(layer.frame_range(), Some((10, 10)));
    }
}
