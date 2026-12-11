//! Core CSG value types shared by every boolean stage.
use super::prelude::*;

pub(crate) const PLANE_EPS: f64 = 1e-7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoolOp {
    Union,
    Difference,
    Intersect,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Tri {
    pub(crate) v: [Vec3; 3],
    pub(crate) normal: Vec3,
    pub(crate) w: f64,
    pub(crate) aabb: Aabb,
    pub(crate) centroid: Vec3,
    pub(crate) tag_idx: u32,
    pub(crate) lineage: LineageId,
    pub(crate) mat_id: u16,
    pub(crate) surface: Option<SurfaceRef>,
}

impl Tri {
    #[inline]
    pub(crate) fn from_verts(
        v0: Vec3,
        v1: Vec3,
        v2: Vec3,
        tag_idx: u32,
        lineage: LineageId,
        mat_id: u16,
        surface: Option<SurfaceRef>,
    ) -> Option<Self> {
        let n = (v1 - v0).cross(v2 - v0);
        let l = n.len();
        if l < 1e-13 {
            return None;
        }
        let normal = n / l;
        let w = normal.dot(v0);
        let aabb = Aabb {
            min: v0.min(v1).min(v2),
            max: v0.max(v1).max(v2),
        };
        let centroid = (v0 + v1 + v2) * (1.0 / 3.0);
        Some(Self {
            v: [v0, v1, v2],
            normal,
            w,
            aabb,
            centroid,
            tag_idx,
            lineage,
            mat_id,
            surface,
        })
    }

    /// Scale-invariant triangle builder: normalizes edge lengths before cross product so valid
    /// micro-scale or macro-scale triangles are never dropped by an absolute area threshold.
    #[inline]
    pub(crate) fn from_verts_rel(
        v0: Vec3,
        v1: Vec3,
        v2: Vec3,
        tag_idx: u32,
        lineage: LineageId,
        mat_id: u16,
    ) -> Option<Self> {
        let e1 = v1 - v0;
        let e2 = v2 - v0;
        let max_c =
            e1.x.abs()
                .max(e1.y.abs())
                .max(e1.z.abs())
                .max(e2.x.abs())
                .max(e2.y.abs())
                .max(e2.z.abs());
        if !max_c.is_finite() || max_c <= 0.0 {
            return None;
        }
        let inv = 1.0 / max_c;
        let n = (e1 * inv).cross(e2 * inv);
        let l = n.len();
        if !l.is_finite() || l < 1e-13 {
            return None;
        }
        let normal = n / l;
        let w = normal.dot(v0);
        let aabb = Aabb {
            min: v0.min(v1).min(v2),
            max: v0.max(v1).max(v2),
        };
        let centroid = (v0 + v1 + v2) * (1.0 / 3.0);
        Some(Self {
            v: [v0, v1, v2],
            normal,
            w,
            aabb,
            centroid,
            tag_idx,
            lineage,
            mat_id,
            surface: None,
        })
    }
}

pub(crate) type PolyVerts = SmallVec<[Vec3; 8]>;

pub(crate) struct OutTri {
    pub(crate) v: [Vec3; 3],
    pub(crate) tag_idx: u32,
    pub(crate) lineage: LineageId,
    pub(crate) mat_id: u16,
    pub(crate) surface: Option<SurfaceRef>,
}
