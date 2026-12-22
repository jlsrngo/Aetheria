use crate::core::d2::math::{Aabb2, Transform2D, Vec2};
use crate::core::d2::triangulate::{clean_polygon_ccw, triangulate_ear_clip, triangulate_polygon_refined};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Shape2D {
    Circle { center: Vec2, radius: f64 },
    Capsule { a: Vec2, b: Vec2, radius: f64 },
    Rect { center: Vec2, half_extents: Vec2 },
    ConvexPoly { verts: Vec<Vec2> },
    EdgeChain { points: Vec<Vec2>, closed: bool },
}

impl Shape2D {
    #[must_use]
    pub fn local_aabb(&self) -> Aabb2 {
        match self {
            Shape2D::Circle { center, radius } => {
                Aabb2::from_point(*center).expand_scalar(radius.abs())
            }
            Shape2D::Capsule { a, b, radius } => {
                let mut bb = Aabb2::from_point(*a);
                bb.expand_point(*b);
                bb.expand_scalar(radius.abs())
            }
            Shape2D::Rect { center, half_extents } => Aabb2 {
                min: *center - half_extents.abs(),
                max: *center + half_extents.abs(),
            },
            Shape2D::ConvexPoly { verts } => {
                let mut bb = Aabb2::EMPTY;
                for &v in verts {
                    bb.expand_point(v);
                }
                bb
            }
            Shape2D::EdgeChain { points, .. } => {
                let mut bb = Aabb2::EMPTY;
                for &v in points {
                    bb.expand_point(v);
                }
                bb.expand_scalar(1e-3)
            }
        }
    }

    #[must_use]
    pub fn as_convex_verts(&self) -> Option<Vec<Vec2>> {
        match self {
            Shape2D::Rect { center, half_extents } => {
                let hx = half_extents.x.abs();
                let hy = half_extents.y.abs();
                Some(vec![
                    *center + Vec2::new(-hx, -hy),
                    *center + Vec2::new(hx, -hy),
                    *center + Vec2::new(hx, hy),
                    *center + Vec2::new(-hx, hy),
                ])
            }
            Shape2D::ConvexPoly { verts } if verts.len() >= 3 => Some(verts.clone()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Style2D {
    pub name: String,
    pub fill: [f32; 4],
    pub stroke: Option<([f32; 4], f64)>,
}

impl Default for Style2D {
    fn default() -> Self {
        Self {
            name: "default_2d".into(),
            fill: [0.38, 0.62, 0.86, 1.0],
            stroke: Some(([0.12, 0.14, 0.18, 1.0], 0.004)),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Mesh2D {
    pub name: String,
    pub positions: Vec<Vec2>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<[u32; 3]>,
    pub outline: Vec<Vec2>,
    pub style: Style2D,
}

impl Mesh2D {
    #[must_use]
    pub fn from_parts(
        name: impl Into<String>,
        positions: Vec<Vec2>,
        indices: Vec<[u32; 3]>,
        outline: Vec<Vec2>,
    ) -> Self {
        let mut mesh = Self {
            name: name.into(),
            positions,
            uvs: Vec::new(),
            indices,
            outline,
            style: Style2D::default(),
        };
        mesh.recompute_uvs();
        mesh
    }

    #[must_use]
    pub fn with_color(mut self, r: f32, g: f32, b: f32) -> Self {
        self.style.fill = [r, g, b, 1.0];
        self
    }

    #[must_use]
    pub fn with_rgba(mut self, r: f32, g: f32, b: f32, a: f32) -> Self {
        self.style.fill = [r, g, b, a];
        self
    }

    #[must_use]
    pub fn with_stroke(mut self, rgba: [f32; 4], width: f64) -> Self {
        self.style.stroke = if width > 0.0 { Some((rgba, width)) } else { None };
        self
    }

    pub fn recompute_uvs(&mut self) {
        let bb = self.aabb();
        if bb.is_empty() {
            self.uvs = vec![[0.0, 0.0]; self.positions.len()];
            return;
        }
        let sz = bb.size();
        let inv_x = if sz.x > 1e-12 { 1.0 / sz.x } else { 0.0 };
        let inv_y = if sz.y > 1e-12 { 1.0 / sz.y } else { 0.0 };
        self.uvs = self
            .positions
            .iter()
            .map(|&p| [((p.x - bb.min.x) * inv_x) as f32, ((p.y - bb.min.y) * inv_y) as f32])
            .collect();
    }

    #[must_use]
    pub fn aabb(&self) -> Aabb2 {
        let mut bb = Aabb2::EMPTY;
        for &p in &self.positions {
            bb.expand_point(p);
        }
        bb
    }

    #[must_use]
    pub fn transformed(&self, tf: &Transform2D) -> Self {
        Self {
            name: self.name.clone(),
            positions: self.positions.iter().map(|&p| tf.transform_point(p)).collect(),
            uvs: self.uvs.clone(),
            indices: self.indices.clone(),
            outline: self.outline.iter().map(|&p| tf.transform_point(p)).collect(),
            style: self.style.clone(),
        }
    }

    #[must_use]
    pub fn make_rect(name: impl Into<String>, w: f64, h: f64) -> Self {
        let hx = 0.5 * w.abs().max(1e-5);
        let hy = 0.5 * h.abs().max(1e-5);
        let outline = vec![
            Vec2::new(-hx, -hy),
            Vec2::new(hx, -hy),
            Vec2::new(hx, hy),
            Vec2::new(-hx, hy),
        ];
        Self::from_parts(name, outline.clone(), vec![[0, 1, 2], [0, 2, 3]], outline)
    }

    #[must_use]
    pub fn make_rounded_rect(
        name: impl Into<String>,
        w: f64,
        h: f64,
        radius: f64,
        corner_segs: usize,
    ) -> Self {
        let hx = 0.5 * w.abs().max(1e-5);
        let hy = 0.5 * h.abs().max(1e-5);
        let r = radius.clamp(0.0, hx.min(hy) * 0.99);
        if r <= 1e-6 {
            return Self::make_rect(name, w, h);
        }
        let segs = corner_segs.max(2);
        let corners = [
            (Vec2::new(hx - r, hy - r), 0.0, 0.5 * PI),
            (Vec2::new(-hx + r, hy - r), 0.5 * PI, PI),
            (Vec2::new(-hx + r, -hy + r), PI, 1.5 * PI),
            (Vec2::new(hx - r, -hy + r), 1.5 * PI, 2.0 * PI),
        ];
        let mut outline = Vec::with_capacity(4 * (segs + 1));
        for (c, a0, a1) in corners {
            for i in 0..=segs {
                let a = a0 + (a1 - a0) * (i as f64) / (segs as f64);
                outline.push(c + Vec2::from_angle(a) * r);
            }
        }
        Self::make_polygon(name, &outline)
    }

    #[must_use]
    pub fn make_circle(name: impl Into<String>, radius: f64, segs: usize) -> Self {
        let r = radius.abs().max(1e-5);
        let segs = segs.clamp(8, 128);
        let mut positions = Vec::with_capacity(segs + 1);
        let mut outline = Vec::with_capacity(segs);
        positions.push(Vec2::ZERO);
        for i in 0..segs {
            let a = 2.0 * PI * (i as f64) / (segs as f64);
            let p = Vec2::from_angle(a) * r;
            positions.push(p);
            outline.push(p);
        }
        let mut indices = Vec::with_capacity(segs);
        for i in 0..segs {
            let next = (i + 1) % segs;
            indices.push([0, (i + 1) as u32, (next + 1) as u32]);
        }
        Self::from_parts(name, positions, indices, outline)
    }

    #[must_use]
    pub fn make_capsule(name: impl Into<String>, r: f64, len: f64, vertical: bool, segs: usize) -> Self {
        let r = r.abs().max(1e-5);
        let hl = 0.5 * len.abs();
        let half_segs = segs.clamp(6, 48);
        let mut outline = Vec::with_capacity(2 * (half_segs + 1));
        if vertical {
            for i in 0..=half_segs {
                let a = PI * (i as f64) / (half_segs as f64);
                outline.push(Vec2::new(r * a.cos(), hl + r * a.sin()));
            }
            for i in 0..=half_segs {
                let a = PI + PI * (i as f64) / (half_segs as f64);
                outline.push(Vec2::new(r * a.cos(), -hl + r * a.sin()));
            }
        } else {
            for i in 0..=half_segs {
                let a = -0.5 * PI + PI * (i as f64) / (half_segs as f64);
                outline.push(Vec2::new(hl + r * a.cos(), r * a.sin()));
            }
            for i in 0..=half_segs {
                let a = 0.5 * PI + PI * (i as f64) / (half_segs as f64);
                outline.push(Vec2::new(-hl + r * a.cos(), r * a.sin()));
            }
        }
        Self::make_polygon(name, &outline)
    }

    #[must_use]
    pub fn make_gear(name: impl Into<String>, teeth: usize, module: f64) -> Self {
        let teeth = teeth.clamp(6, 96);
        let m = module.abs().max(1e-4);
        let pitch_r = 0.5 * (teeth as f64) * m;
        let outer_r = pitch_r + m;
        let root_r = (pitch_r - 1.2 * m).max(0.25 * pitch_r);
        let mut outline = Vec::with_capacity(teeth * 4);
        let step = 2.0 * PI / (teeth as f64);
        for k in 0..teeth {
            let base = (k as f64) * step;
            outline.push(Vec2::from_angle(base + 0.05 * step) * root_r);
            outline.push(Vec2::from_angle(base + 0.25 * step) * outer_r);
            outline.push(Vec2::from_angle(base + 0.55 * step) * outer_r);
            outline.push(Vec2::from_angle(base + 0.75 * step) * root_r);
        }
        Self::make_polygon(name, &outline)
    }

    #[must_use]
    pub fn make_polygon(name: impl Into<String>, pts: &[Vec2]) -> Self {
        let outline = clean_polygon_ccw(pts);
        let indices = triangulate_ear_clip(&outline);
        Self::from_parts(name, outline.clone(), indices, outline)
    }

    #[must_use]
    pub fn make_polygon_refined(name: impl Into<String>, pts: &[Vec2], max_edge: f64) -> Self {
        let outline = clean_polygon_ccw(pts);
        let (positions, indices) = triangulate_polygon_refined(&outline, max_edge);
        Self::from_parts(name, positions, indices, outline)
    }
}
