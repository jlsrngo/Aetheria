//! Build-time and SoA node/triangle-packet layouts for BVH4.
use crate::math::{Aabb, Vec3};

use super::codec::{EMPTY_CHILD, LEAF_BIT};

/// Temporary triangle descriptor used during parallel SAH binary BVH construction.
#[derive(Clone, Copy)]
pub(crate) struct BuildTri {
    pub(crate) v0: Vec3,
    pub(crate) v1: Vec3,
    pub(crate) v2: Vec3,
    pub(crate) centroid: Vec3,
    pub(crate) aabb: Aabb,
    pub(crate) tri_idx: u32,
}

/// Compact hot triangle geometry for exact `f64` closest-point & self-intersection leaf tests.
/// Kept separate from vertex normals (`TriAux`) to minimize L1 cache footprint during traversal.
#[derive(Clone, Copy)]
pub(crate) struct TriHot {
    pub(crate) v0: Vec3,
    pub(crate) v1: Vec3,
    pub(crate) v2: Vec3,
    pub(crate) bb_min: [f32; 3],
    pub(crate) bb_max: [f32; 3],
    pub(crate) tri_idx: u32,
}

/// Cold per-triangle payload (vertex normals), loaded only when a hit improves `best`.
#[derive(Clone, Copy)]
pub(crate) struct TriAux {
    pub(crate) n0: Vec3,
    pub(crate) n1: Vec3,
    pub(crate) n2: Vec3,
    pub(crate) tri_idx: usize,
}

/// 64-byte aligned Structure-of-Arrays 4-triangle leaf packet for 4-wide SIMD Möller–Trumbore.
/// Vertices are shifted by `TriBvh::origin_shift` for full 24-bit `f32` precision anywhere in space.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub(crate) struct TriPacket4 {
    pub(crate) v0x: [f32; 4],
    pub(crate) v0y: [f32; 4],
    pub(crate) v0z: [f32; 4],
    pub(crate) e1x: [f32; 4],
    pub(crate) e1y: [f32; 4],
    pub(crate) e1z: [f32; 4],
    pub(crate) e2x: [f32; 4],
    pub(crate) e2y: [f32; 4],
    pub(crate) e2z: [f32; 4],
    pub(crate) tri_start: u32,
    pub(crate) lane_count: u8,
}

/// Temporary binary SAH node used during parallel construction before collapse into `Bvh4Node`.
#[derive(Clone, Copy)]
pub(crate) struct BinNode {
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
    pub(crate) a: u32, // leaf: start; internal: left child
    pub(crate) b: u32, // leaf: count | LEAF_BIT; internal: right child
}

impl BinNode {
    #[inline(always)]
    pub(crate) fn leaf(bb: &Aabb, shift: Vec3, start: usize, count: usize) -> Self {
        Self {
            min: [
                widen_min(bb.min.x - shift.x),
                widen_min(bb.min.y - shift.y),
                widen_min(bb.min.z - shift.z),
            ],
            max: [
                widen_max(bb.max.x - shift.x),
                widen_max(bb.max.y - shift.y),
                widen_max(bb.max.z - shift.z),
            ],
            a: start as u32,
            b: (count as u32) | LEAF_BIT,
        }
    }
    #[inline(always)]
    pub(crate) fn internal(bb: &Aabb, shift: Vec3, left: usize, right: usize) -> Self {
        Self {
            min: [
                widen_min(bb.min.x - shift.x),
                widen_min(bb.min.y - shift.y),
                widen_min(bb.min.z - shift.z),
            ],
            max: [
                widen_max(bb.max.x - shift.x),
                widen_max(bb.max.y - shift.y),
                widen_max(bb.max.z - shift.z),
            ],
            a: left as u32,
            b: right as u32,
        }
    }
    #[inline(always)]
    pub(crate) fn is_leaf(&self) -> bool {
        (self.b & LEAF_BIT) != 0
    }
    #[inline(always)]
    pub(crate) fn start(&self) -> usize {
        self.a as usize
    }
    #[inline(always)]
    pub(crate) fn count(&self) -> usize {
        (self.b & !LEAF_BIT) as usize
    }
    #[inline(always)]
    pub(crate) fn left(&self) -> usize {
        self.a as usize
    }
    #[inline(always)]
    pub(crate) fn right(&self) -> usize {
        self.b as usize
    }
    #[inline(always)]
    pub(crate) fn half_area(&self) -> f32 {
        let dx = (self.max[0] - self.min[0]).max(0.0);
        let dy = (self.max[1] - self.min[1]).max(0.0);
        let dz = (self.max[2] - self.min[2]).max(0.0);
        dx * dy + dy * dz + dz * dx
    }
}

/// 128-byte (2 cache lines) 4-wide SIMD BVH4 (`QBVH`) internal node in SoA layout.
/// Every traversal step tests all 4 child AABBs simultaneously via NEON / SSE2.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub(crate) struct Bvh4Node {
    pub(crate) min_x: [f32; 4],
    pub(crate) max_x: [f32; 4],
    pub(crate) min_y: [f32; 4],
    pub(crate) max_y: [f32; 4],
    pub(crate) min_z: [f32; 4],
    pub(crate) max_z: [f32; 4],
    /// Single-`u32` child slots:
    /// - Internal: child `Bvh4Node` index.
    /// - Leaf: `LEAF_BIT | (pkt_count << 26) | pkt_start`.
    /// - Empty: `EMPTY_CHILD`.
    pub(crate) children: [u32; 4],
    /// 4-bit active lane bitmask (`bit i == 1` iff `children[i] != EMPTY_CHILD`).
    pub(crate) valid_mask: u32,
}

impl Bvh4Node {
    #[inline(always)]
    pub(crate) fn empty() -> Self {
        Self {
            min_x: [1e30; 4],
            max_x: [-1e30; 4],
            min_y: [1e30; 4],
            max_y: [-1e30; 4],
            min_z: [1e30; 4],
            max_z: [-1e30; 4],
            children: [EMPTY_CHILD; 4],
            valid_mask: 0,
        }
    }
}

#[inline(always)]
pub(crate) fn widen_min(v: f64) -> f32 {
    let f = v as f32;
    f - f.abs() * 1e-5 - 1e-6
}

#[inline(always)]
pub(crate) fn widen_max(v: f64) -> f32 {
    let f = v as f32;
    f + f.abs() * 1e-5 + 1e-6
}
