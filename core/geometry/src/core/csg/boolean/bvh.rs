//! Flat binary AABB BVH, ray intersection, and generalized winding number.
use super::prelude::*;
use super::*;

/// Flat array-backed binary AABB-BVH (64B node = 1 cache line) for O(log N) overlap & ray queries.
pub(crate) struct BvhNode {
    pub(crate) aabb: Aabb,
    pub(crate) left: u32, // if count > 0, start index into `indices`; else left child node index
    pub(crate) right: u32, // right child node index (unused for leaf)
    pub(crate) count: u32, // > 0 => leaf
}

pub(crate) struct TriBvh {
    pub(crate) nodes: Vec<BvhNode>,
    pub(crate) indices: Vec<u32>,
    pub(crate) root_aabb: Aabb,
    pub(crate) uniform_ray_pad: bool,
}

impl TriBvh {
    pub(crate) fn build(tris: &[Tri]) -> Self {
        let n = tris.len();
        if n == 0 {
            return Self {
                nodes: Vec::new(),
                indices: Vec::new(),
                root_aabb: Aabb::empty(),
                uniform_ray_pad: true,
            };
        }
        let mut indices: Vec<u32> = (0..n as u32).collect();
        let mut nodes = Vec::with_capacity(n / 2 + 2);
        Self::build_rec(tris, &mut indices, &mut nodes, 0, n);
        let root_aabb = nodes[0].aabb;
        let uniform_ray_pad = root_aabb.size().len_sq() <= 100.0;
        Self {
            nodes,
            indices,
            root_aabb,
            uniform_ray_pad,
        }
    }

    fn build_rec(
        tris: &[Tri],
        indices: &mut [u32],
        nodes: &mut Vec<BvhNode>,
        start: usize,
        end: usize,
    ) -> u32 {
        let mut aabb = Aabb::empty();
        let mut cmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut cmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for &idx in &indices[start..end] {
            let t = &tris[idx as usize];
            aabb.min = aabb.min.min(t.aabb.min);
            aabb.max = aabb.max.max(t.aabb.max);
            cmin = cmin.min(t.centroid);
            cmax = cmax.max(t.centroid);
        }
        let count = end - start;
        let node_idx = nodes.len() as u32;
        nodes.push(BvhNode {
            aabb,
            left: start as u32,
            right: 0,
            count: count as u32,
        });
        if count <= 8 {
            return node_idx;
        }
        let ext = cmax - cmin;
        let axis = if ext.x >= ext.y && ext.x >= ext.z {
            0
        } else if ext.y >= ext.z {
            1
        } else {
            2
        };
        let mid = start + count / 2;
        indices[start..end].select_nth_unstable_by(mid - start, |&a, &b| {
            let ca = tris[a as usize].centroid;
            let cb = tris[b as usize].centroid;
            let (va, vb) = match axis {
                0 => (ca.x, cb.x),
                1 => (ca.y, cb.y),
                _ => (ca.z, cb.z),
            };
            va.total_cmp(&vb).then_with(|| a.cmp(&b))
        });
        let left = Self::build_rec(tris, indices, nodes, start, mid);
        let right = Self::build_rec(tris, indices, nodes, mid, end);
        nodes[node_idx as usize].left = left;
        nodes[node_idx as usize].right = right;
        nodes[node_idx as usize].count = 0;
        node_idx
    }

    /// Collect all triangle indices whose AABB overlaps `query` (within `eps`).
    pub(crate) fn query_aabb(&self, query: &Aabb, eps: f64, out: &mut Vec<u32>) {
        out.clear();
        if self.nodes.is_empty() {
            return;
        }
        let qmin = query.min - Vec3::splat(eps);
        let qmax = query.max + Vec3::splat(eps);
        let rb = &self.root_aabb;
        if rb.max.x < qmin.x
            || rb.min.x > qmax.x
            || rb.max.y < qmin.y
            || rb.min.y > qmax.y
            || rb.max.z < qmin.z
            || rb.min.z > qmax.z
        {
            return;
        }
        let mut stack: SmallVec<[u32; 64]> = SmallVec::new();
        stack.push(0);
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni as usize];
            let nb = &node.aabb;
            if nb.max.x < qmin.x
                || nb.min.x > qmax.x
                || nb.max.y < qmin.y
                || nb.min.y > qmax.y
                || nb.max.z < qmin.z
                || nb.min.z > qmax.z
            {
                continue;
            }
            if node.count > 0 {
                let s = node.left as usize;
                let e = s + node.count as usize;
                out.extend_from_slice(&self.indices[s..e]);
            } else {
                stack.push(node.left);
                stack.push(node.right);
            }
        }
    }

    /// Fast O(log N) signed-crossing winding test along a non-axis-aligned
    /// golden-ratio ray (audit B12: crossing signs sum to the winding
    /// number, so same-winding nested shells classify as inside like
    /// the exact solver instead of parity-even outside).
    /// If ray 1 grazes an edge/vertex, tries a second independent irrational ray in O(log N)
    /// before falling back to exact Generalized Winding Number.
    pub(crate) fn point_inside(&self, tris: &[Tri], p: Vec3) -> bool {
        if self.nodes.is_empty() || !self.root_aabb.overlaps(&Aabb { min: p, max: p }, 1e-6) {
            return false;
        }
        const RAYS: [(Vec3, Vec3); 2] = [
            (
                Vec3 {
                    x: 0.7310552815,
                    y: 0.5178911243,
                    z: 0.4442371891,
                },
                Vec3 {
                    x: 1.0 / 0.7310552815,
                    y: 1.0 / 0.5178911243,
                    z: 1.0 / 0.4442371891,
                },
            ),
            (
                Vec3 {
                    x: 0.3917284512,
                    y: 0.8129471638,
                    z: 0.4309184726,
                },
                Vec3 {
                    x: 1.0 / 0.3917284512,
                    y: 1.0 / 0.8129471638,
                    z: 1.0 / 0.4309184726,
                },
            ),
        ];

        let mut stack: SmallVec<[u32; 64]> = SmallVec::new();
        if self.uniform_ray_pad {
            // Fast branchless uniform-pad path (99.9% of normalized CSG calls): pre-shift `p` once!
            let p_lo = p + Vec3::splat(1e-4);
            let p_hi = p - Vec3::splat(1e-4);
            for &(ray_dir, inv_dir) in &RAYS {
                let mut signed: i32 = 0;
                let mut grazing = false;
                stack.clear();
                stack.push(0);
                while let Some(ni) = stack.pop() {
                    let node = &self.nodes[ni as usize];
                    if !ray_hits_aabb_preshifted(p_lo, p_hi, inv_dir, &node.aabb) {
                        continue;
                    }
                    if node.count > 0 {
                        let s = node.left as usize;
                        let e = s + node.count as usize;
                        for &ti in &self.indices[s..e] {
                            let lt = &tris[ti as usize];
                            if !ray_hits_aabb_preshifted(p_lo, p_hi, inv_dir, &lt.aabb) {
                                continue;
                            }
                            match ray_tri_intersect(p, ray_dir, lt.v[0], lt.v[1], lt.v[2]) {
                                RayHit::Hit => { let n = (lt.v[1] - lt.v[0]).cross(lt.v[2] - lt.v[0]); signed += if n.dot(ray_dir) >= 0.0 { 1 } else { -1 }; },
                                RayHit::Graze => {
                                    grazing = true;
                                    break;
                                }
                                RayHit::Miss => {}
                            }
                        }
                        if grazing {
                            break;
                        }
                    } else {
                        stack.push(node.left);
                        stack.push(node.right);
                    }
                }
                if !grazing {
                    return signed != 0;
                }
            }
        } else {
            for &(ray_dir, inv_dir) in &RAYS {
                let mut signed: i32 = 0;
                let mut grazing = false;
                stack.clear();
                stack.push(0);
                while let Some(ni) = stack.pop() {
                    let node = &self.nodes[ni as usize];
                    if !ray_hits_aabb_padded(p, inv_dir, &node.aabb, aabb_ray_pad(&node.aabb)) {
                        continue;
                    }
                    if node.count > 0 {
                        let s = node.left as usize;
                        let e = s + node.count as usize;
                        for &ti in &self.indices[s..e] {
                            let lt = &tris[ti as usize];
                            if !ray_hits_aabb_padded(p, inv_dir, &lt.aabb, aabb_ray_pad(&lt.aabb)) {
                                continue;
                            }
                            match ray_tri_intersect(p, ray_dir, lt.v[0], lt.v[1], lt.v[2]) {
                                RayHit::Hit => { let n = (lt.v[1] - lt.v[0]).cross(lt.v[2] - lt.v[0]); signed += if n.dot(ray_dir) >= 0.0 { 1 } else { -1 }; },
                                RayHit::Graze => {
                                    grazing = true;
                                    break;
                                }
                                RayHit::Miss => {}
                            }
                        }
                        if grazing {
                            break;
                        }
                    } else {
                        stack.push(node.left);
                        stack.push(node.right);
                    }
                }
                if !grazing {
                    return signed != 0;
                }
            }
        }
        // Exact Generalized Winding Number fallback + §2 Fase D exact rational SoS tiebreak
        let wn = winding_number(tris, p).abs();
        if (wn - 0.5).abs() < 0.25 {
            let mut count = 0u32;
            for t in tris {
                let (a, b, c) = (t.v[0], t.v[1], t.v[2]);
                if a.x.max(b.x).max(c.x) < p.x {
                    continue;
                }
                if p.y < a.y.min(b.y).min(c.y)
                    || p.y > a.y.max(b.y).max(c.y)
                    || p.z < a.z.min(b.z).min(c.z)
                    || p.z > a.z.max(b.z).max(c.z)
                {
                    continue;
                }
                if super::predicates::exact_ray_hits_tri_pos_x(p, a, b, c) {
                    count += 1;
                }
            }
            return (count & 1) == 1;
        }
        wn > 0.5
    }
}

#[inline(always)]
pub(crate) fn ray_hits_aabb_preshifted(p_lo: Vec3, p_hi: Vec3, inv_d: Vec3, bb: &Aabb) -> bool {
    let tx0 = (bb.min.x - p_lo.x) * inv_d.x;
    let tx1 = (bb.max.x - p_hi.x) * inv_d.x;
    let ty0 = (bb.min.y - p_lo.y) * inv_d.y;
    let ty1 = (bb.max.y - p_hi.y) * inv_d.y;
    let tz0 = (bb.min.z - p_lo.z) * inv_d.z;
    let tz1 = (bb.max.z - p_hi.z) * inv_d.z;
    let tmin = tx0.max(ty0).max(tz0).max(0.0);
    let tmax = tx1.min(ty1).min(tz1);
    tmax >= tmin
}

#[expect(
    dead_code,
    reason = "kept as branchless reference helper alongside ray_hits_aabb_dist"
)]
#[inline]
pub(crate) fn ray_hits_aabb(p: Vec3, inv_d: Vec3, bb: &Aabb) -> bool {
    // Since inv_d > 0 on all 3 axes, tmin/tmax are branchless!
    let tx0 = (bb.min.x - p.x) * inv_d.x;
    let tx1 = (bb.max.x - p.x) * inv_d.x;
    let ty0 = (bb.min.y - p.y) * inv_d.y;
    let ty1 = (bb.max.y - p.y) * inv_d.y;
    let tz0 = (bb.min.z - p.z) * inv_d.z;
    let tz1 = (bb.max.z - p.z) * inv_d.z;
    let tmin = tx0.max(ty0).max(tz0);
    let tmax = tx1.min(ty1).min(tz1);
    tmax >= tmin.max(0.0) - 1e-9
}

/// Exact equivalent of `1e-4_f64.max(1e-5 * bb.size().len())` without calling `sqrt()`
/// when `len_sq <= 100.0` (the 99.9% case in normalized CSG space).
#[inline]
pub(crate) fn aabb_ray_pad(bb: &Aabb) -> f64 {
    let len_sq = bb.size().len_sq();
    if len_sq > 100.0 {
        1e-5 * len_sq.sqrt()
    } else {
        1e-4
    }
}

/// Conservative padded slab test (pad >> all ray_tri_intersect tolerances) used as a
/// pure Miss-prefilter: never rejects a triangle that could report Hit or Graze.
#[inline]
pub(crate) fn ray_hits_aabb_padded(p: Vec3, inv_d: Vec3, bb: &Aabb, pad: f64) -> bool {
    let tx0 = (bb.min.x - p.x - pad) * inv_d.x;
    let tx1 = (bb.max.x - p.x + pad) * inv_d.x;
    let ty0 = (bb.min.y - p.y - pad) * inv_d.y;
    let ty1 = (bb.max.y - p.y + pad) * inv_d.y;
    let tz0 = (bb.min.z - p.z - pad) * inv_d.z;
    let tz1 = (bb.max.z - p.z + pad) * inv_d.z;
    let tmin = tx0.max(ty0).max(tz0).max(0.0);
    let tmax = tx1.min(ty1).min(tz1);
    tmax >= tmin
}

pub(crate) enum RayHit {
    Miss,
    Hit,
    Graze,
}

#[inline]
pub(crate) fn ray_tri_intersect(orig: Vec3, dir: Vec3, v0: Vec3, v1: Vec3, v2: Vec3) -> RayHit {
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let h = dir.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-11 {
        // Ray parallel to triangle plane
        let dist = (orig - v0).dot(e1.cross(e2).normalized()).abs();
        return if dist < 1e-7 {
            RayHit::Graze
        } else {
            RayHit::Miss
        };
    }
    let f = 1.0 / a;
    let s = orig - v0;
    let u = f * s.dot(h);
    if !(-1e-6..=1.0 + 1e-6).contains(&u) {
        return RayHit::Miss;
    }
    let q = s.cross(e1);
    let v = f * dir.dot(q);
    if v < -1e-6 || u + v > 1.0 + 1e-6 {
        return RayHit::Miss;
    }
    let t = f * e2.dot(q);
    if t < -1e-6 {
        return RayHit::Miss;
    }
    if t < 1e-6 || u < 1e-6 || v < 1e-6 || u + v > 1.0 - 1e-6 {
        return RayHit::Graze;
    }
    RayHit::Hit
}

/// Half solid angle `atan2(det, denom)` subtended by triangle `t` at `p`
/// (Van Oosterom & Strackee; sum over a closed mesh equals `2*PI * winding_number`).
#[inline]
pub(crate) fn tri_half_solid_angle(t: &Tri, p: Vec3) -> f64 {
    let a = t.v[0] - p;
    let b = t.v[1] - p;
    let c = t.v[2] - p;
    let la = a.len();
    let lb = b.len();
    let lc = c.len();
    let det = a.dot(b.cross(c));
    let denom = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
    det.atan2(denom)
}

pub(crate) fn winding_number(tris: &[Tri], p: Vec3) -> f64 {
    let mut sum = 0.0;
    for t in tris {
        sum += tri_half_solid_angle(t, p);
    }
    sum / (2.0 * PI)
}
