//! Point BVH over seam vertices (T-junction resolver support).
use super::super::prelude::*;

pub(crate) struct PtBvhNode {
    pub(crate) aabb: Aabb,
    pub(crate) left: u32,
    pub(crate) right: u32,
    pub(crate) count: u32,
}

/// Compact 3D point-BVH over boundary vertex indices for O(log B + k) T-junction queries.
pub(crate) struct PointBvh {
    nodes: Vec<PtBvhNode>,
    verts: Vec<usize>,
}

impl PointBvh {
    pub(crate) fn build(positions: &[Vec3], indices: &[usize]) -> Self {
        let mut verts = indices.to_vec();
        let mut nodes = Vec::with_capacity(verts.len() / 4 + 1);
        if !verts.is_empty() {
            let len = verts.len();
            Self::build_node(positions, &mut verts, 0, len, &mut nodes);
        }
        Self { nodes, verts }
    }

    pub(crate) fn build_node(
        positions: &[Vec3],
        verts: &mut [usize],
        start: usize,
        end: usize,
        nodes: &mut Vec<PtBvhNode>,
    ) -> u32 {
        let mut aabb = Aabb::empty();
        for &vi in &verts[start..end] {
            aabb.include(positions[vi]);
        }
        let node_idx = nodes.len() as u32;
        let count = end - start;
        if count <= 8 {
            nodes.push(PtBvhNode {
                aabb,
                left: start as u32,
                right: 0,
                count: count as u32,
            });
            return node_idx;
        }
        let ext = aabb.size();
        let axis = if ext.x >= ext.y && ext.x >= ext.z {
            0
        } else if ext.y >= ext.z {
            1
        } else {
            2
        };
        let mid = start + count / 2;
        verts[start..end].select_nth_unstable_by(mid - start, |&a, &b| {
            let pa = positions[a];
            let pb = positions[b];
            let (ca, cb) = match axis {
                0 => (pa.x, pb.x),
                1 => (pa.y, pb.y),
                _ => (pa.z, pb.z),
            };
            ca.total_cmp(&cb).then_with(|| a.cmp(&b))
        });
        nodes.push(PtBvhNode {
            aabb,
            left: 0,
            right: 0,
            count: 0,
        });
        let left = Self::build_node(positions, verts, start, mid, nodes);
        let right = Self::build_node(positions, verts, mid, end, nodes);
        nodes[node_idx as usize].left = left;
        nodes[node_idx as usize].right = right;
        node_idx
    }

    pub(crate) fn query_aabb(&self, q: &Aabb, pad: f64, out: &mut Vec<usize>) {
        out.clear();
        if self.nodes.is_empty() {
            return;
        }
        let mut stack: SmallVec<[u32; 64]> = SmallVec::new();
        stack.push(0);
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni as usize];
            if !node.aabb.overlaps(q, pad) {
                continue;
            }
            if node.count > 0 {
                let s = node.left as usize;
                let e = s + node.count as usize;
                out.extend_from_slice(&self.verts[s..e]);
            } else {
                stack.push(node.left);
                stack.push(node.right);
            }
        }
    }
}
