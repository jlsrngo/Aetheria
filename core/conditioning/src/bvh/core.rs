//! `TriBvh` public type and its query/build entry points.
use crate::math::{Aabb, Vec3};
use crate::mesh::Mesh;
use crate::parallel::par_ranges;
use std::sync::atomic::{AtomicBool, Ordering};

use super::build::{
    aabb_f32_overlaps, build_node_par, collapse_to_bvh4, pack_leaf_packets, shares_vertex,
};
use super::codec::{decode_leaf, encode_leaf, LEAF_BIT};
use super::geom::{closest_pt_on_tri, tri_tri_intersect_strict};
use super::kernels::{
    aabb4_dist_sq, aabb4_overlaps, aabb4_ray_hit, tri4_any_hit, tri4_closest_hit,
};
use super::stacks::{FastStackDist, FastStackU32, StackItem};
use super::traverse::{push_sorted_desc_dist, push_sorted_desc_u32};
use super::types::{
    BuildTri, Bvh4Node, TriAux, TriHot, TriPacket4, widen_max, widen_min,
};

/// Split self-intersection counts separating within-shell defects from cross-component overlaps.
#[derive(Debug, Clone, Default)]
pub struct SelfIntersectionSplit {
    pub total_pairs: usize,
    pub within_pairs: usize,
    pub cross_pairs: usize,
    pub intersecting_faces: usize,
    /// Unique unordered `(comp_a, comp_b)` component pairs that interpenetrate (links contact graph).
    pub cross_edges: Vec<(usize, usize)>,
}

pub struct TriBvh {
    origin_shift: Vec3,
    root_min: [f32; 3],
    root_max: [f32; 3],
    nodes4: Vec<Bvh4Node>,
    packets: Vec<TriPacket4>,
    leaf_overflow: Vec<(u32, u32)>,
    tri_hot: Vec<TriHot>,
    tri_aux: Vec<TriAux>,
}

impl TriBvh {
    pub fn build(mesh: &Mesh) -> Self {
        if mesh.tris.is_empty() {
            return Self {
                origin_shift: Vec3::ZERO,
                root_min: [0.0; 3],
                root_max: [0.0; 3],
                nodes4: Vec::new(),
                packets: Vec::new(),
                leaf_overflow: Vec::new(),
                tri_hot: Vec::new(),
                tri_aux: Vec::new(),
            };
        }

        let mut v_norms = vec![Vec3::ZERO; mesh.verts.len()];
        for &t in &mesh.tris {
            let n =
                (mesh.verts[t[1]] - mesh.verts[t[0]]).cross(mesh.verts[t[2]] - mesh.verts[t[0]]);
            v_norms[t[0]] = v_norms[t[0]] + n;
            v_norms[t[1]] = v_norms[t[1]] + n;
            v_norms[t[2]] = v_norms[t[2]] + n;
        }
        for n in &mut v_norms {
            *n = if n.len_sq() > 1e-18 {
                n.norm()
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            };
        }

        let mut full_bb = Aabb::empty();
        let mut tris = Vec::with_capacity(mesh.tris.len());
        for (ti, &t) in mesh.tris.iter().enumerate() {
            let v0 = mesh.verts[t[0]];
            let v1 = mesh.verts[t[1]];
            let v2 = mesh.verts[t[2]];
            let mut bb = Aabb::empty();
            bb.expand(v0);
            bb.expand(v1);
            bb.expand(v2);
            full_bb.expand(bb.min);
            full_bb.expand(bb.max);
            tris.push(BuildTri {
                v0,
                v1,
                v2,
                centroid: (v0 + v1 + v2) * (1.0 / 3.0),
                aabb: bb,
                tri_idx: ti as u32,
            });
        }

        let origin_shift = (full_bb.min + full_bb.max) * 0.5;
        let root_min = [
            widen_min(full_bb.min.x - origin_shift.x),
            widen_min(full_bb.min.y - origin_shift.y),
            widen_min(full_bb.min.z - origin_shift.z),
        ];
        let root_max = [
            widen_max(full_bb.max.x - origin_shift.x),
            widen_max(full_bb.max.y - origin_shift.y),
            widen_max(full_bb.max.z - origin_shift.z),
        ];

        // 1) Parallel 8-bin SAH binary BVH build
        let mut bin_nodes = Vec::with_capacity(tris.len().max(1) * 2);
        let n = tris.len();
        build_node_par(&mut tris, &mut bin_nodes, origin_shift, 0, n, 0);

        // 2) Split into cache-hot geometry (`tri_hot`) and cold normals (`tri_aux`)
        let mut tri_hot = Vec::with_capacity(n);
        let mut tri_aux = Vec::with_capacity(n);
        for t in &tris {
            let ti = t.tri_idx as usize;
            let idx3 = mesh.tris[ti];
            tri_hot.push(TriHot {
                v0: t.v0,
                v1: t.v1,
                v2: t.v2,
                bb_min: [
                    widen_min(t.aabb.min.x - origin_shift.x),
                    widen_min(t.aabb.min.y - origin_shift.y),
                    widen_min(t.aabb.min.z - origin_shift.z),
                ],
                bb_max: [
                    widen_max(t.aabb.max.x - origin_shift.x),
                    widen_max(t.aabb.max.y - origin_shift.y),
                    widen_max(t.aabb.max.z - origin_shift.z),
                ],
                tri_idx: t.tri_idx,
            });
            tri_aux.push(TriAux {
                n0: v_norms[idx3[0]],
                n1: v_norms[idx3[1]],
                n2: v_norms[idx3[2]],
                tri_idx: ti,
            });
        }

        // 3) Collapse binary BVH -> 4-wide SIMD BVH4 + SoA 4-triangle leaf packets
        let mut nodes4 = Vec::with_capacity((bin_nodes.len() / 2).max(1));
        let mut packets = Vec::with_capacity((n + 3) / 4 + 8);
        let mut leaf_overflow = Vec::new();
        if bin_nodes[0].is_leaf() {
            let mut root = Bvh4Node::empty();
            let bn = &bin_nodes[0];
            let (pkt_start, pkt_count) =
                pack_leaf_packets(&tri_hot, origin_shift, bn.start(), bn.count(), &mut packets);
            root.min_x[0] = bn.min[0];
            root.max_x[0] = bn.max[0];
            root.min_y[0] = bn.min[1];
            root.max_y[0] = bn.max[1];
            root.min_z[0] = bn.min[2];
            root.max_z[0] = bn.max[2];
            root.children[0] = encode_leaf(pkt_start, pkt_count, &mut leaf_overflow);
            root.valid_mask = 1;
            nodes4.push(root);
        } else {
            collapse_to_bvh4(
                &bin_nodes,
                0,
                &tri_hot,
                origin_shift,
                &mut nodes4,
                &mut packets,
                &mut leaf_overflow,
            );
        }

        Self {
            origin_shift,
            root_min,
            root_max,
            nodes4,
            packets,
            leaf_overflow,
            tri_hot,
            tri_aux,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.nodes4.is_empty()
    }

    #[cfg(feature = "gpu")]
    pub(crate) fn gpu_buffers(
        &self,
    ) -> (&[u8], usize, &[u8], usize, Vec3, [f32; 3], [f32; 3], bool) {
        const _: () = assert!(std::mem::size_of::<Bvh4Node>() == 128);
        const _: () = assert!(std::mem::size_of::<TriPacket4>() == 192);
        let nb = unsafe {
            std::slice::from_raw_parts(
                self.nodes4.as_ptr() as *const u8,
                self.nodes4.len() * std::mem::size_of::<Bvh4Node>(),
            )
        };
        let pb = unsafe {
            std::slice::from_raw_parts(
                self.packets.as_ptr() as *const u8,
                self.packets.len() * std::mem::size_of::<TriPacket4>(),
            )
        };
        (
            nb,
            self.nodes4.len(),
            pb,
            self.packets.len(),
            self.origin_shift,
            self.root_min,
            self.root_max,
            self.leaf_overflow.is_empty(),
        )
    }

    #[inline(always)]
    fn leaf_tri_range(&self, child: u32) -> (usize, usize) {
        let (pkt_start, pkt_count) = decode_leaf(child, &self.leaf_overflow);
        let s = self.packets[pkt_start].tri_start as usize;
        let last = &self.packets[pkt_start + pkt_count - 1];
        let e = last.tri_start as usize + last.lane_count as usize;
        (s, e)
    }

    #[inline(always)]
    fn root_ray_ok(&self, orig: [f32; 3], inv: [f32; 3], tmin: f32, tmax: f32) -> bool {
        let tx1 = (self.root_min[0] - orig[0]) * inv[0];
        let tx2 = (self.root_max[0] - orig[0]) * inv[0];
        let mut tlo = tmin.max(tx1.min(tx2));
        let mut thi = tmax.min(tx1.max(tx2));
        let ty1 = (self.root_min[1] - orig[1]) * inv[1];
        let ty2 = (self.root_max[1] - orig[1]) * inv[1];
        tlo = tlo.max(ty1.min(ty2));
        thi = thi.min(ty1.max(ty2));
        let tz1 = (self.root_min[2] - orig[2]) * inv[2];
        let tz2 = (self.root_max[2] - orig[2]) * inv[2];
        tlo = tlo.max(tz1.min(tz2));
        thi = thi.min(tz1.max(tz2));
        thi >= tlo
    }

    /// Count pairs of non-adjacent self-intersecting triangles via BVH4 AABB pruning +
    /// exact edge-vs-triangle Möller–Trumbore piercing test.
    pub fn count_self_intersections(&self, mesh: &Mesh, max_limit: usize) -> usize {
        self.collect_self_intersections(mesh, max_limit, None)
    }

    /// Return all triangle indices participating in at least one non-adjacent self-intersection.
    pub fn self_intersecting_tris(&self, mesh: &Mesh) -> Vec<usize> {
        let mut hit = vec![false; mesh.tris.len()];
        self.collect_self_intersections(mesh, 0, Some(&mut hit));
        hit.into_iter()
            .enumerate()
            .filter_map(|(i, b)| if b { Some(i) } else { None })
            .collect()
    }

    /// Split non-adjacent self-intersections into within-component vs. cross-component pairs,
    /// also returning unique `(comp_a, comp_b)` piercing edges for the spatial contact graph.
    pub fn count_self_intersections_split(
        &self,
        mesh: &Mesh,
        tri_comp: &[usize],
        max_limit: usize,
    ) -> SelfIntersectionSplit {
        let mut out = SelfIntersectionSplit::default();
        if self.nodes4.is_empty() || mesh.tris.len() < 2 || tri_comp.len() != mesh.tris.len() {
            return out;
        }
        let mut hit = vec![false; mesh.tris.len()];
        let mut stack = FastStackU32::new(0);
        let mut cross_edges: Vec<(usize, usize)> = Vec::new();
        let shift = self.origin_shift;

        'outer: for (ti, &t1) in mesh.tris.iter().enumerate() {
            let a0 = mesh.verts[t1[0]];
            let a1 = mesh.verts[t1[1]];
            let a2 = mesh.verts[t1[2]];
            let mut bb = Aabb::empty();
            bb.expand(a0);
            bb.expand(a1);
            bb.expand(a2);
            let ca = tri_comp[ti];
            let bmin = [
                widen_min(bb.min.x - shift.x),
                widen_min(bb.min.y - shift.y),
                widen_min(bb.min.z - shift.z),
            ];
            let bmax = [
                widen_max(bb.max.x - shift.x),
                widen_max(bb.max.y - shift.y),
                widen_max(bb.max.z - shift.z),
            ];

            stack.reset(0);
            while let Some(child) = stack.pop() {
                if (child & LEAF_BIT) != 0 {
                    let (ts, te) = self.leaf_tri_range(child);
                    for bt in &self.tri_hot[ts..te] {
                        let tj = bt.tri_idx as usize;
                        if tj <= ti || !aabb_f32_overlaps(bt.bb_min, bt.bb_max, bmin, bmax) {
                            continue;
                        }
                        let t2 = mesh.tris[tj];
                        if shares_vertex(t1, t2) {
                            continue;
                        }
                        if tri_tri_intersect_strict(a0, a1, a2, bt.v0, bt.v1, bt.v2) {
                            out.total_pairs += 1;
                            hit[ti] = true;
                            hit[tj] = true;
                            let cb = tri_comp[tj];
                            if ca == cb {
                                out.within_pairs += 1;
                            } else {
                                out.cross_pairs += 1;
                                let edge = if ca < cb { (ca, cb) } else { (cb, ca) };
                                cross_edges.push(edge);
                            }
                            if max_limit > 0 && out.total_pairs >= max_limit {
                                break 'outer;
                            }
                        }
                    }
                } else {
                    let node = &self.nodes4[child as usize];
                    let mut mask = aabb4_overlaps(node, bmin, bmax);
                    while mask != 0 {
                        let lane = mask.trailing_zeros() as usize;
                        mask &= mask - 1;
                        stack.push(node.children[lane]);
                    }
                }
            }
        }
        cross_edges.sort_unstable();
        cross_edges.dedup();
        out.intersecting_faces = hit.into_iter().filter(|&b| b).count();
        out.cross_edges = cross_edges;
        out
    }

    /// Bounded closest-point search returning `(other_comp, dist_sq)` for any triangle belonging to
    /// a different component (`tri_comp[ti] != my_comp`) within `max_dist_sq`.
    pub fn closest_point_other_comp(
        &self,
        p: Vec3,
        my_comp: usize,
        tri_comp: &[usize],
        max_dist_sq: f64,
    ) -> Option<(usize, f64)> {
        if self.nodes4.is_empty() || tri_comp.is_empty() {
            return None;
        }
        let mut best_d2 = max_dist_sq;
        let mut best_comp: Option<usize> = None;
        let pf = [
            (p.x - self.origin_shift.x) as f32,
            (p.y - self.origin_shift.y) as f32,
            (p.z - self.origin_shift.z) as f32,
        ];

        let mut stack = FastStackDist::new(StackItem {
            child: 0,
            dist: 0.0,
        });
        while let Some(item) = stack.pop() {
            if (item.dist as f64) > best_d2 {
                continue;
            }
            if (item.child & LEAF_BIT) != 0 {
                let (ts, te) = self.leaf_tri_range(item.child);
                for t in &self.tri_hot[ts..te] {
                    let comp = tri_comp[t.tri_idx as usize];
                    if comp == my_comp {
                        continue;
                    }
                    let (q, _, _, _) = closest_pt_on_tri(p, t.v0, t.v1, t.v2);
                    let d2 = (q - p).len_sq();
                    if d2 <= best_d2 {
                        best_d2 = d2;
                        best_comp = Some(comp);
                    }
                }
            } else {
                let node = &self.nodes4[item.child as usize];
                let d4 = aabb4_dist_sq(node, pf);
                let mut hits = [StackItem {
                    child: 0,
                    dist: 0.0,
                }; 4];
                let mut n = 0usize;
                let mut vm = node.valid_mask;
                while vm != 0 {
                    let i = vm.trailing_zeros() as usize;
                    vm &= vm - 1;
                    if (d4[i] as f64) <= best_d2 {
                        hits[n] = StackItem {
                            child: node.children[i],
                            dist: d4[i],
                        };
                        n += 1;
                    }
                }
                push_sorted_desc_dist(&mut stack, hits, n);
            }
        }
        best_comp.map(|c| (c, best_d2))
    }

    /// Exact squared distance from `p` to the closest triangle where `tri_mask[tri_idx]` is true.
    pub fn closest_dist_sq_in_mask(&self, p: Vec3, tri_mask: &[bool]) -> Option<f64> {
        if self.nodes4.is_empty() {
            return None;
        }
        let mut best_d2 = f64::INFINITY;
        let pf = [
            (p.x - self.origin_shift.x) as f32,
            (p.y - self.origin_shift.y) as f32,
            (p.z - self.origin_shift.z) as f32,
        ];
        let mut stack = FastStackDist::new(StackItem {
            child: 0,
            dist: 0.0,
        });
        while let Some(item) = stack.pop() {
            if (item.dist as f64) >= best_d2 {
                continue;
            }
            if (item.child & LEAF_BIT) != 0 {
                let (ts, te) = self.leaf_tri_range(item.child);
                for t in &self.tri_hot[ts..te] {
                    if !tri_mask[t.tri_idx as usize] {
                        continue;
                    }
                    let (q, _, _, _) = closest_pt_on_tri(p, t.v0, t.v1, t.v2);
                    let d2 = (q - p).len_sq();
                    if d2 < best_d2 {
                        best_d2 = d2;
                    }
                }
            } else {
                let node = &self.nodes4[item.child as usize];
                let d4 = aabb4_dist_sq(node, pf);
                let mut hits = [StackItem {
                    child: 0,
                    dist: 0.0,
                }; 4];
                let mut n = 0usize;
                let mut vm = node.valid_mask;
                while vm != 0 {
                    let i = vm.trailing_zeros() as usize;
                    vm &= vm - 1;
                    if (d4[i] as f64) < best_d2 {
                        hits[n] = StackItem {
                            child: node.children[i],
                            dist: d4[i],
                        };
                        n += 1;
                    }
                }
                push_sorted_desc_dist(&mut stack, hits, n);
            }
        }
        if best_d2.is_finite() {
            Some(best_d2)
        } else {
            None
        }
    }

    fn collect_self_intersections(
        &self,
        mesh: &Mesh,
        max_limit: usize,
        mut mark: Option<&mut [bool]>,
    ) -> usize {
        if self.nodes4.is_empty() || mesh.tris.len() < 2 {
            return 0;
        }
        let n_tris = mesh.tris.len();
        let need_mark = mark.is_some();
        let stop = AtomicBool::new(false);
        let shift = self.origin_shift;

        let chunks = par_ranges(n_tris, 256, |start, end| {
            let mut local_count = 0usize;
            let mut local_marked: Vec<usize> = Vec::new();
            let mut stack = FastStackU32::new(0);

            for ti in start..end {
                if max_limit > 0 && stop.load(Ordering::Relaxed) {
                    break;
                }
                let t1 = mesh.tris[ti];
                let a0 = mesh.verts[t1[0]];
                let a1 = mesh.verts[t1[1]];
                let a2 = mesh.verts[t1[2]];
                let mut bb = Aabb::empty();
                bb.expand(a0);
                bb.expand(a1);
                bb.expand(a2);

                let bmin = [
                    widen_min(bb.min.x - shift.x),
                    widen_min(bb.min.y - shift.y),
                    widen_min(bb.min.z - shift.z),
                ];
                let bmax = [
                    widen_max(bb.max.x - shift.x),
                    widen_max(bb.max.y - shift.y),
                    widen_max(bb.max.z - shift.z),
                ];
                stack.reset(0);
                while let Some(child) = stack.pop() {
                    if (child & LEAF_BIT) != 0 {
                        let (ts, te) = self.leaf_tri_range(child);
                        for bt in &self.tri_hot[ts..te] {
                            let tj = bt.tri_idx as usize;
                            if tj <= ti || !aabb_f32_overlaps(bt.bb_min, bt.bb_max, bmin, bmax) {
                                continue;
                            }
                            let t2 = mesh.tris[tj];
                            if shares_vertex(t1, t2) {
                                continue;
                            }
                            if tri_tri_intersect_strict(a0, a1, a2, bt.v0, bt.v1, bt.v2) {
                                local_count += 1;
                                if need_mark {
                                    local_marked.push(ti);
                                    local_marked.push(tj);
                                }
                                if max_limit > 0 && local_count >= max_limit {
                                    stop.store(true, Ordering::Relaxed);
                                    return (local_count, local_marked);
                                }
                            }
                        }
                    } else {
                        let node = &self.nodes4[child as usize];
                        let mut mask = aabb4_overlaps(node, bmin, bmax);
                        while mask != 0 {
                            let lane = mask.trailing_zeros() as usize;
                            mask &= mask - 1;
                            stack.push(node.children[lane]);
                        }
                    }
                }
            }
            (local_count, local_marked)
        });

        let mut total = 0usize;
        for (c, marked) in chunks {
            total += c;
            if let Some(ref mut m) = mark {
                for ti in marked {
                    m[ti] = true;
                }
            }
        }
        if max_limit > 0 {
            total.min(max_limit)
        } else {
            total
        }
    }

    /// Exact closest point on the mesh: returns `(point, smooth_normal, tri_idx, dist_sq)`.
    pub fn closest_point(&self, p: Vec3) -> Option<(Vec3, Vec3, usize, f64)> {
        self.closest_point_bary(p)
            .map(|(pt, n, ti, _, d2)| (pt, n, ti, d2))
    }

    /// Exact closest point with barycentric weights `[w0, w1, w2]` on `tri_idx`.
    /// Uses 4-wide SIMD AABB distance traversal, zero-memset stack, and hot/cold triangle splitting.
    pub fn closest_point_bary(&self, p: Vec3) -> Option<(Vec3, Vec3, usize, [f64; 3], f64)> {
        if self.nodes4.is_empty() {
            return None;
        }
        let mut best_d2 = f64::INFINITY;
        let mut best_pt = p;
        let mut best_slot = 0usize;
        let mut best_bary = [1.0, 0.0, 0.0];

        let pf = [
            (p.x - self.origin_shift.x) as f32,
            (p.y - self.origin_shift.y) as f32,
            (p.z - self.origin_shift.z) as f32,
        ];
        let mut stack = FastStackDist::new(StackItem {
            child: 0,
            dist: 0.0,
        });
        while let Some(item) = stack.pop() {
            if (item.dist as f64) >= best_d2 {
                continue;
            }
            if (item.child & LEAF_BIT) != 0 {
                let (ts, te) = self.leaf_tri_range(item.child);
                for slot in ts..te {
                    let t = &self.tri_hot[slot];
                    let (q, u, v, w) = closest_pt_on_tri(p, t.v0, t.v1, t.v2);
                    let d2 = (q - p).len_sq();
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_pt = q;
                        best_slot = slot;
                        best_bary = [u, v, w];
                    }
                }
            } else {
                let node = &self.nodes4[item.child as usize];
                let d4 = aabb4_dist_sq(node, pf);
                let mut hits = [StackItem {
                    child: 0,
                    dist: 0.0,
                }; 4];
                let mut n = 0usize;
                let mut vm = node.valid_mask;
                while vm != 0 {
                    let i = vm.trailing_zeros() as usize;
                    vm &= vm - 1;
                    if (d4[i] as f64) < best_d2 {
                        hits[n] = StackItem {
                            child: node.children[i],
                            dist: d4[i],
                        };
                        n += 1;
                    }
                }
                push_sorted_desc_dist(&mut stack, hits, n);
            }
        }

        if best_d2.is_finite() {
            let aux = &self.tri_aux[best_slot];
            let n = aux.n0 * best_bary[0] + aux.n1 * best_bary[1] + aux.n2 * best_bary[2];
            let best_n = if n.len_sq() > 1e-18 {
                n.norm()
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            };
            Some((best_pt, best_n, aux.tri_idx, best_bary, best_d2))
        } else {
            None
        }
    }

    /// Closest ray-triangle intersection in `[t_min, t_max]`. Returns `(t, smooth_normal, tri_idx)`.
    pub fn ray_hit(
        &self,
        orig: Vec3,
        dir: Vec3,
        t_min: f64,
        t_max: f64,
    ) -> Option<(f64, Vec3, usize)> {
        self.ray_hit_bary(orig, dir, t_min, t_max)
            .map(|(t, n, ti, _)| (t, n, ti))
    }

    /// Closest ray-triangle intersection with barycentric weights `[w0, w1, w2]` on `tri_idx`.
    /// Uses 4-wide SIMD BVH4 traversal + division-free 4-wide SIMD Möller–Trumbore leaf packets.
    pub fn ray_hit_bary(
        &self,
        orig: Vec3,
        dir: Vec3,
        t_min: f64,
        t_max: f64,
    ) -> Option<(f64, Vec3, usize, [f64; 3])> {
        if self.nodes4.is_empty() {
            return None;
        }
        let orig_f = [
            (orig.x - self.origin_shift.x) as f32,
            (orig.y - self.origin_shift.y) as f32,
            (orig.z - self.origin_shift.z) as f32,
        ];
        let dir_f = [dir.x as f32, dir.y as f32, dir.z as f32];
        let inv_f = [
            if dir.x.abs() > 1e-12 {
                (1.0 / dir.x) as f32
            } else {
                1e12f32
            },
            if dir.y.abs() > 1e-12 {
                (1.0 / dir.y) as f32
            } else {
                1e12f32
            },
            if dir.z.abs() > 1e-12 {
                (1.0 / dir.z) as f32
            } else {
                1e12f32
            },
        ];
        let tmin_f = t_min as f32;
        let mut best_t = t_max as f32;
        if !self.root_ray_ok(orig_f, inv_f, tmin_f, best_t) {
            return None;
        }

        let mut hit_found = false;
        let mut best_slot = 0usize;
        let mut best_u = 0.0f32;
        let mut best_v = 0.0f32;

        let mut stack = FastStackDist::new(StackItem {
            child: 0,
            dist: tmin_f,
        });
        while let Some(item) = stack.pop() {
            if item.dist > best_t {
                continue;
            }
            if (item.child & LEAF_BIT) != 0 {
                let (pkt_s, pkt_c) = decode_leaf(item.child, &self.leaf_overflow);
                for pkt in &self.packets[pkt_s..pkt_s + pkt_c] {
                    tri4_closest_hit(
                        pkt,
                        orig_f,
                        dir_f,
                        tmin_f,
                        &mut best_t,
                        &mut best_slot,
                        &mut best_u,
                        &mut best_v,
                        &mut hit_found,
                    );
                }
            } else {
                let node = &self.nodes4[item.child as usize];
                let (mut mask, t4) = aabb4_ray_hit(node, orig_f, inv_f, tmin_f, best_t);
                if mask == 0 {
                    continue;
                }
                let mut hits = [StackItem {
                    child: 0,
                    dist: 0.0,
                }; 4];
                let mut n = 0usize;
                while mask != 0 {
                    let lane = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    hits[n] = StackItem {
                        child: node.children[lane],
                        dist: t4[lane],
                    };
                    n += 1;
                }
                push_sorted_desc_dist(&mut stack, hits, n);
            }
        }

        if hit_found {
            let u = (best_u as f64).clamp(0.0, 1.0);
            let v = (best_v as f64).clamp(0.0, 1.0 - u);
            let w = (1.0 - u - v).max(0.0);
            let aux = &self.tri_aux[best_slot];
            let n = aux.n0 * w + aux.n1 * u + aux.n2 * v;
            let nh = if n.len_sq() > 1e-18 {
                n.norm()
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            };
            Some((best_t as f64, nh, aux.tri_idx, [w, u, v]))
        } else {
            None
        }
    }

    /// Fast boolean occlusion ray test in `[t_min, t_max]` (exits on first hit).
    /// Runs 100% in `f32` 4-wide SIMD with ZERO floating-point divisions and ZERO stack memset.
    pub fn any_hit(&self, orig: Vec3, dir: Vec3, t_min: f64, t_max: f64) -> bool {
        if self.nodes4.is_empty() {
            return false;
        }
        let orig_f = [
            (orig.x - self.origin_shift.x) as f32,
            (orig.y - self.origin_shift.y) as f32,
            (orig.z - self.origin_shift.z) as f32,
        ];
        let dir_f = [dir.x as f32, dir.y as f32, dir.z as f32];
        let inv_f = [
            if dir.x.abs() > 1e-12 {
                (1.0 / dir.x) as f32
            } else {
                1e12f32
            },
            if dir.y.abs() > 1e-12 {
                (1.0 / dir.y) as f32
            } else {
                1e12f32
            },
            if dir.z.abs() > 1e-12 {
                (1.0 / dir.z) as f32
            } else {
                1e12f32
            },
        ];
        let tmin_f = t_min as f32;
        let tmax_f = t_max as f32;
        if !self.root_ray_ok(orig_f, inv_f, tmin_f, tmax_f) {
            return false;
        }

        let mut stack = FastStackU32::new(0);
        while let Some(child) = stack.pop() {
            if (child & LEAF_BIT) != 0 {
                let (pkt_s, pkt_c) = decode_leaf(child, &self.leaf_overflow);
                for pkt in &self.packets[pkt_s..pkt_s + pkt_c] {
                    if tri4_any_hit(pkt, orig_f, dir_f, tmin_f, tmax_f) {
                        return true;
                    }
                }
            } else {
                let node = &self.nodes4[child as usize];
                let (mut mask, t4) = aabb4_ray_hit(node, orig_f, inv_f, tmin_f, tmax_f);
                if mask == 0 {
                    continue;
                }
                let mut hc = [0u32; 4];
                let mut hd = [0.0f32; 4];
                let mut n = 0usize;
                while mask != 0 {
                    let lane = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    hc[n] = node.children[lane];
                    hd[n] = t4[lane];
                    n += 1;
                }
                push_sorted_desc_u32(&mut stack, hc, hd, n);
            }
        }
        false
    }
}
