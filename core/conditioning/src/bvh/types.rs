use crate::math::{Aabb, Vec3};

use super::codec::{EMPTY_CHILD, LEAF_BIT};

#[derive(Clone, Copy)]
pub(crate) struct BuildTri {
    pub(crate) v0: Vec3,
    pub(crate) v1: Vec3,
    pub(crate) v2: Vec3,
    pub(crate) centroid: Vec3,
    pub(crate) aabb: Aabb,
    pub(crate) tri_idx: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct TriHot {
    pub(crate) v0: Vec3,
    pub(crate) v1: Vec3,
    pub(crate) v2: Vec3,
    pub(crate) bb_min: [f32; 3],
    pub(crate) bb_max: [f32; 3],
    pub(crate) tri_idx: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct TriAux {
    pub(crate) n0: Vec3,
    pub(crate) n1: Vec3,
    pub(crate) n2: Vec3,
    pub(crate) tri_idx: usize,
}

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

#[derive(Clone, Copy)]
pub(crate) struct BinNode {
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
    pub(crate) a: u32,
    pub(crate) b: u32,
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

#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub(crate) struct Bvh4Node {
    pub(crate) min_x: [f32; 4],
    pub(crate) max_x: [f32; 4],
    pub(crate) min_y: [f32; 4],
    pub(crate) max_y: [f32; 4],
    pub(crate) min_z: [f32; 4],
    pub(crate) max_z: [f32; 4],
    pub(crate) children: [u32; 4],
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
