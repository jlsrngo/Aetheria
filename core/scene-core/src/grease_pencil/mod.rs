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
}
