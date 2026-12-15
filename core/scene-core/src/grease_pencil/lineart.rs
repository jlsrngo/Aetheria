//! LineArt analytical/BVH engine (kernel K-GP14, M2):
//! extracts contour, crease, material border, per-edge mark, and
//! mesh-intersection edges, accelerates culling with a triangle AABB BVH,
//! clips edges analytically against occluding triangles over occlusion level
//! ranges `[level_start, level_end]`, and stitches/smooths chains.

use super::{default_gp_true, gp_convert_points_to_stroke, GpStroke};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// LineArt parameters (kernel K-GP14): edge category switches, per-edge
/// crease marks, occlusion level range, and chain post-processing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpLineArtParams {
    pub crease_deg: f32,
    #[serde(default = "default_gp_true")]
    pub contour: bool,
    #[serde(default = "default_gp_true")]
    pub crease: bool,
    #[serde(default = "default_gp_true")]
    pub material_border: bool,
    #[serde(default = "default_gp_true")]
    pub edge_mark: bool,
    #[serde(default = "default_gp_true")]
    pub intersections: bool,
    /// Explicit per-edge crease/lineart marks `(min_v, max_v)`.
    #[serde(default)]
    pub edge_marks: HashSet<(usize, usize)>,
    /// Minimum occlusion depth to emit (`0` = unoccluded).
    #[serde(default)]
    pub level_start: u8,
    /// Maximum occlusion depth to emit (`0` = unoccluded only).
    #[serde(default)]
    pub level_end: u8,
    /// Minimum total chain arc length to keep (`0.0` = keep all).
    #[serde(default)]
    pub min_chain_length: f32,
    /// Optional RDP collinearity smoothing tolerance for stitched chains.
    #[serde(default)]
    pub chain_smooth_tolerance: f32,
    /// Optional target mesh entity id (None = all scene mesh entities).
    #[serde(default)]
    pub target_entity: Option<String>,
    /// Default stroke point radius for generated LineArt strokes.
    #[serde(default = "default_lineart_radius")]
    pub radius: f32,
}

fn default_lineart_radius() -> f32 {
    0.025
}

impl Default for GpLineArtParams {
    fn default() -> Self {
        Self {
            crease_deg: 30.0,
            contour: true,
            crease: true,
            material_border: true,
            edge_mark: true,
            intersections: true,
            edge_marks: HashSet::new(),
            level_start: 0,
            level_end: 0,
            min_chain_length: 0.0,
            chain_smooth_tolerance: 0.0,
            target_entity: None,
            radius: default_lineart_radius(),
        }
    }
}

/// Triangle entry stored in [`GpLineArtBvh`].
#[derive(Debug, Clone)]
pub struct LineArtTri {
    pub verts: [glam::Vec3; 3],
    pub indices: [usize; 3],
    pub bmin: glam::Vec3,
    pub bmax: glam::Vec3,
    pub centroid: glam::Vec3,
}

#[derive(Debug, Clone)]
enum BvhNodeKind {
    Leaf { start: usize, end: usize },
    Interior { left: usize, right: usize },
}

#[derive(Debug, Clone)]
struct BvhNode {
    bmin: glam::Vec3,
    bmax: glam::Vec3,
    kind: BvhNodeKind,
}

/// Flat AABB BVH over mesh triangles for fast LineArt occlusion and
/// triangle-triangle intersection queries.
#[derive(Debug, Clone)]
pub struct GpLineArtBvh {
    pub tris: Vec<LineArtTri>,
    tri_order: Vec<usize>,
    nodes: Vec<BvhNode>,
}

fn aabb_overlaps(amin: glam::Vec3, amax: glam::Vec3, bmin: glam::Vec3, bmax: glam::Vec3) -> bool {
    !(amin.x > bmax.x
        || bmin.x > amax.x
        || amin.y > bmax.y
        || bmin.y > amax.y
        || amin.z > bmax.z
        || bmin.z > amax.z)
}

impl GpLineArtBvh {
    /// Builds a median-split AABB BVH over `tris`.
    pub fn build(tris: Vec<LineArtTri>) -> Self {
        let n = tris.len();
        let mut tri_order: Vec<usize> = (0..n).collect();
        let mut nodes = Vec::new();
        if n > 0 {
            Self::build_node(&tris, &mut tri_order, &mut nodes, 0, n);
        }
        Self {
            tris,
            tri_order,
            nodes,
        }
    }

    fn build_node(
        tris: &[LineArtTri],
        tri_order: &mut [usize],
        nodes: &mut Vec<BvhNode>,
        start: usize,
        end: usize,
    ) -> usize {
        let mut bmin = glam::Vec3::splat(f32::INFINITY);
        let mut bmax = glam::Vec3::splat(f32::NEG_INFINITY);
        let mut cmin = glam::Vec3::splat(f32::INFINITY);
        let mut cmax = glam::Vec3::splat(f32::NEG_INFINITY);
        for &ti in &tri_order[start..end] {
            let t = &tris[ti];
            bmin = bmin.min(t.bmin);
            bmax = bmax.max(t.bmax);
            cmin = cmin.min(t.centroid);
            cmax = cmax.max(t.centroid);
        }
        let node_idx = nodes.len();
        if end - start <= 4 {
            nodes.push(BvhNode {
                bmin,
                bmax,
                kind: BvhNodeKind::Leaf { start, end },
            });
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
        if ext[axis] <= 1e-9 {
            nodes.push(BvhNode {
                bmin,
                bmax,
                kind: BvhNodeKind::Leaf { start, end },
            });
            return node_idx;
        }
        let mid = (start + end) / 2;
        let local_mid = mid - start;
        tri_order[start..end].select_nth_unstable_by(local_mid, |&a, &b| {
            tris[a].centroid[axis].total_cmp(&tris[b].centroid[axis])
        });
        nodes.push(BvhNode {
            bmin,
            bmax,
            kind: BvhNodeKind::Leaf { start, end },
        });
        let left = Self::build_node(tris, tri_order, nodes, start, mid);
        let right = Self::build_node(tris, tri_order, nodes, mid, end);
        nodes[node_idx].kind = BvhNodeKind::Interior { left, right };
        node_idx
    }

    /// Collects all triangle indices whose AABB overlaps `[qmin, qmax]`.
    pub fn query_aabb(&self, qmin: glam::Vec3, qmax: glam::Vec3, out: &mut Vec<usize>) {
        out.clear();
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = Vec::with_capacity(32);
        stack.push(0usize);
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni];
            if !aabb_overlaps(node.bmin, node.bmax, qmin, qmax) {
                continue;
            }
            match node.kind {
                BvhNodeKind::Leaf { start, end } => {
                    for &ti in &self.tri_order[start..end] {
                        let t = &self.tris[ti];
                        if aabb_overlaps(t.bmin, t.bmax, qmin, qmax) {
                            out.push(ti);
                        }
                    }
                }
                BvhNodeKind::Interior { left, right } => {
                    stack.push(left);
                    stack.push(right);
                }
            }
        }
    }
}

fn gp_ray_triangle(
    o: glam::Vec3,
    d: glam::Vec3,
    a: glam::Vec3,
    b: glam::Vec3,
    c: glam::Vec3,
) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let tv = o - a;
    let u = tv.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = tv.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    if t < 0.0 {
        return None;
    }
    Some(t)
}

fn gp_tri_tri_intersection(
    t1: [glam::Vec3; 3],
    t2: [glam::Vec3; 3],
) -> Option<(glam::Vec3, glam::Vec3)> {
    let mut hits: Vec<glam::Vec3> = Vec::new();
    let mut test_edges = |src: [glam::Vec3; 3], dst: [glam::Vec3; 3]| {
        for e in 0..3 {
            let p = src[e];
            let q = src[(e + 1) % 3];
            let d = q - p;
            if let Some(t) = gp_ray_triangle(p, d, dst[0], dst[1], dst[2]) {
                if t > 1e-5 && t < 1.0 - 1e-5 {
                    let hit = p + d * t;
                    if !hits.iter().any(|h| h.distance_squared(hit) < 1e-8) {
                        hits.push(hit);
                    }
                }
            }
        }
    };
    test_edges(t1, t2);
    test_edges(t2, t1);
    if hits.len() >= 2 && hits[0].distance_squared(hits[1]) > 1e-8 {
        Some((hits[0], hits[1]))
    } else {
        None
    }
}

/// Analytical edge-triangle occlusion interval: returns the sub-interval
/// `[t_lo, t_hi] ⊆ [0, 1]` along segment `(p0, p1)` where camera rays from
/// `eye` intersect `tri` strictly in front of the segment (`s(t) < 1 - eps`).
pub fn gp_edge_triangle_occlusion_interval(
    eye: glam::Vec3,
    p0: glam::Vec3,
    p1: glam::Vec3,
    tri: &[glam::Vec3; 3],
) -> Option<(f32, f32)> {
    let p0_rel = p0 - eye;
    let p1_rel = p1 - eye;
    let d_rel = p1_rel - p0_rel;
    let a = tri[0] - eye;
    let mut b = tri[1] - eye;
    let mut c = tri[2] - eye;
    let mut n = (b - a).cross(c - a);
    if n.length_squared() < 1e-20 {
        return None;
    }
    let mut k_t = n.dot(a);
    if k_t < 0.0 {
        std::mem::swap(&mut b, &mut c);
        n = -n;
        k_t = -k_t;
    }
    // Triangle plane passing through eye has zero screen area.
    if k_t <= 1e-10 {
        return None;
    }
    let n0 = a.cross(b);
    let n1 = b.cross(c);
    let n2 = c.cross(a);
    let constraints = [
        (n0.dot(p0_rel), n0.dot(d_rel), n0.length()),
        (n1.dot(p0_rel), n1.dot(d_rel), n1.length()),
        (n2.dot(p0_rel), n2.dot(d_rel), n2.length()),
        (
            n.dot(p0_rel) - k_t * (1.0 + 1e-4),
            n.dot(d_rel),
            n.length(),
        ),
    ];
    let mut t_lo = 0.0f32;
    let mut t_hi = 1.0f32;
    for (u_raw, v_raw, scale) in constraints {
        if scale <= 1e-12 {
            return None;
        }
        let u = u_raw / scale;
        let v = v_raw / scale;
        if v.abs() <= 1e-7 {
            if u < -1e-6 {
                return None;
            }
        } else if v > 0.0 {
            t_lo = t_lo.max(-u / v);
        } else {
            t_hi = t_hi.min(-u / v);
        }
        if t_hi <= t_lo + 1e-5 {
            return None;
        }
    }
    Some((t_lo.clamp(0.0, 1.0), t_hi.clamp(0.0, 1.0)))
}

/// Splits edge `(p0, p1)` analytically against BVH triangles and returns
/// sub-segments whose occlusion depth lies in `[level_start, level_end]`.
pub fn gp_clip_edge_analytical(
    eye: glam::Vec3,
    p0: glam::Vec3,
    p1: glam::Vec3,
    bvh: &GpLineArtBvh,
    level_start: u8,
    level_end: u8,
    scratch: &mut Vec<usize>,
) -> Vec<(glam::Vec3, glam::Vec3)> {
    if p0.distance_squared(p1) < 1e-12 {
        return Vec::new();
    }
    let pad = glam::Vec3::splat(1e-4);
    let qmin = eye.min(p0).min(p1) - pad;
    let qmax = eye.max(p0).max(p1) + pad;
    bvh.query_aabb(qmin, qmax, scratch);

    let mut occlusions: Vec<(f32, f32)> = Vec::new();
    for &ti in scratch.iter() {
        if let Some((a, b)) = gp_edge_triangle_occlusion_interval(eye, p0, p1, &bvh.tris[ti].verts)
        {
            occlusions.push((a, b));
        }
    }

    let lo_level = level_start.min(level_end);
    let hi_level = level_start.max(level_end);
    if occlusions.is_empty() {
        return if lo_level == 0 {
            vec![(p0, p1)]
        } else {
            Vec::new()
        };
    }

    let mut cuts: Vec<f32> = Vec::with_capacity(2 + occlusions.len() * 2);
    cuts.push(0.0);
    cuts.push(1.0);
    for &(a, b) in &occlusions {
        cuts.push(a);
        cuts.push(b);
    }
    cuts.sort_by(|a, b| a.total_cmp(b));
    let mut unique: Vec<f32> = Vec::with_capacity(cuts.len());
    for c in cuts {
        if unique.last().is_none_or(|&prev| (c - prev).abs() > 1e-5) {
            unique.push(c);
        }
    }
    if let Some(last) = unique.last_mut() {
        *last = 1.0;
    }

    let mut kept: Vec<(f32, f32)> = Vec::new();
    for w in unique.windows(2) {
        let (u0, u1) = (w[0], w[1]);
        if u1 - u0 <= 1e-5 {
            continue;
        }
        let mid = 0.5 * (u0 + u1);
        let depth = occlusions
            .iter()
            .filter(|&&(a, b)| a <= mid && mid <= b)
            .count()
            .min(255) as u8;
        if depth >= lo_level && depth <= hi_level {
            if let Some(prev) = kept.last_mut() {
                if (prev.1 - u0).abs() <= 1e-5 {
                    prev.1 = u1;
                    continue;
                }
            }
            kept.push((u0, u1));
        }
    }

    kept.into_iter()
        .map(|(u0, u1)| (p0.lerp(p1, u0), p0.lerp(p1, u1)))
        .collect()
}

fn rdp_smooth_chain(chain: &[glam::Vec3], tolerance: f32) -> Vec<glam::Vec3> {
    if chain.len() <= 2 || !(tolerance > 0.0) {
        return chain.to_vec();
    }
    let mut keep = vec![false; chain.len()];
    keep[0] = true;
    keep[chain.len() - 1] = true;
    let mut stack = vec![(0usize, chain.len() - 1)];
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let a = chain[start];
        let b = chain[end];
        let ab = b - a;
        let len2 = ab.length_squared();
        let mut max_d = -1.0f32;
        let mut max_i = start;
        for i in (start + 1)..end {
            let ap = chain[i] - a;
            let d = if len2 <= 1e-12 {
                ap.length()
            } else {
                let t = (ap.dot(ab) / len2).clamp(0.0, 1.0);
                (ap - ab * t).length()
            };
            if d > max_d {
                max_d = d;
                max_i = i;
            }
        }
        if max_d > tolerance {
            keep[max_i] = true;
            stack.push((start, max_i));
            stack.push((max_i, end));
        }
    }
    chain
        .iter()
        .zip(keep.iter())
        .filter(|(_, k)| **k)
        .map(|(p, _)| *p)
        .collect()
}

/// LineArt (kernel K-GP14): projects mesh edges (contour / crease /
/// material border / per-edge `edge_marks` + face tags / mesh intersections)
/// into GP strokes from `camera_eye`, accelerating triangle lookups with
/// [`GpLineArtBvh`] and analytically splitting edges by occlusion depth
/// `[level_start, level_end]`.
pub fn gp_lineart_strokes(
    mesh: &geometry::core::PolyMesh,
    camera_eye: [f32; 3],
    params: &GpLineArtParams,
    template: &GpStroke,
) -> Vec<GpStroke> {
    let eye = glam::Vec3::from_array(camera_eye);
    let vert = |i: usize| -> glam::Vec3 {
        let v = mesh.verts[i];
        glam::Vec3::new(v.x as f32, v.y as f32, v.z as f32)
    };
    let face_normal = |fi: usize| -> Option<glam::Vec3> {
        let face = &mesh.faces[fi];
        if face.verts.len() < 3 {
            return None;
        }
        let a = vert(face.verts[0]);
        let b = vert(face.verts[1]);
        let c = vert(face.verts[2]);
        let n = (b - a).cross(c - a);
        if n.length_squared() < 1e-24 {
            None
        } else {
            Some(n.normalize())
        }
    };

    let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    let mut tris: Vec<LineArtTri> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let n = face.verts.len();
        for i in 0..n {
            let (a, b) = (face.verts[i], face.verts[(i + 1) % n]);
            let key = (a.min(b), a.max(b));
            edge_faces.entry(key).or_default().push(fi);
        }
        for i in 1..n.saturating_sub(1) {
            let idx = [face.verts[0], face.verts[i], face.verts[i + 1]];
            let tv = [vert(idx[0]), vert(idx[1]), vert(idx[2])];
            let bmin = tv[0].min(tv[1]).min(tv[2]);
            let bmax = tv[0].max(tv[1]).max(tv[2]);
            let centroid = (tv[0] + tv[1] + tv[2]) * (1.0 / 3.0);
            tris.push(LineArtTri {
                verts: tv,
                indices: idx,
                bmin,
                bmax,
                centroid,
            });
        }
    }

    let bvh = GpLineArtBvh::build(tris);
    let crease_cos = (std::f32::consts::PI - params.crease_deg.clamp(0.0, 180.0).to_radians()).cos();
    let mut raw_segments: Vec<(glam::Vec3, glam::Vec3)> = Vec::new();

    for (&(a, b), faces) in &edge_faces {
        let mid = (vert(a) + vert(b)) * 0.5;
        let to_eye = eye - mid;
        let edge_marked = params.edge_marks.contains(&(a, b))
            || faces
                .iter()
                .any(|&fi| mesh.faces[fi].tags.iter().any(|t| t == "lineart" || t == "edge_mark"));
        let mut include = false;
        if faces.len() == 1 {
            include = params.contour;
        } else {
            let normals: Vec<Option<glam::Vec3>> = faces.iter().map(|&fi| face_normal(fi)).collect();
            if params.contour {
                let signs: Vec<bool> = normals
                    .iter()
                    .map(|n| n.is_some_and(|nv| nv.dot(to_eye) > 0.0))
                    .collect();
                if signs.iter().any(|s| *s) && signs.iter().any(|s| !*s) {
                    include = true;
                }
            }
            if params.crease {
                'pairs: for i in 0..normals.len() {
                    for j in (i + 1)..normals.len() {
                        if let (Some(n1), Some(n2)) = (normals[i], normals[j]) {
                            if n1.dot(n2) < crease_cos {
                                include = true;
                                break 'pairs;
                            }
                        }
                    }
                }
            }
            if params.material_border {
                let first = mesh.faces[faces[0]].mat_id;
                if faces.iter().any(|&fi| mesh.faces[fi].mat_id != first) {
                    include = true;
                }
            }
        }
        if params.edge_mark && edge_marked {
            include = true;
        }
        if include {
            raw_segments.push((vert(a), vert(b)));
        }
    }

    let mut scratch: Vec<usize> = Vec::new();
    if params.intersections {
        for i in 0..bvh.tris.len() {
            let t1 = &bvh.tris[i];
            bvh.query_aabb(t1.bmin, t1.bmax, &mut scratch);
            for &j in &scratch {
                if j <= i {
                    continue;
                }
                let t2 = &bvh.tris[j];
                if t1.indices.iter().any(|v| t2.indices.contains(v)) {
                    continue;
                }
                if let Some((p0, p1)) = gp_tri_tri_intersection(t1.verts, t2.verts) {
                    raw_segments.push((p0, p1));
                }
            }
        }
    }

    let mut segments: Vec<(glam::Vec3, glam::Vec3)> = Vec::new();
    for (p0, p1) in raw_segments {
        segments.extend(gp_clip_edge_analytical(
            eye,
            p0,
            p1,
            &bvh,
            params.level_start,
            params.level_end,
            &mut scratch,
        ));
    }

    // Stitch segments into polylines by quantized 3D position key.
    let qkey = |v: glam::Vec3| -> (i64, i64, i64) {
        (
            (v.x * 1e4).round() as i64,
            (v.y * 1e4).round() as i64,
            (v.z * 1e4).round() as i64,
        )
    };
    let mut by_start: BTreeMap<(i64, i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, &(a, b)) in segments.iter().enumerate() {
        by_start.entry(qkey(a)).or_default().push(i);
        by_start.entry(qkey(b)).or_default().push(i);
    }
    let mut used = vec![false; segments.len()];
    let mut strokes: Vec<GpStroke> = Vec::new();
    for s in 0..segments.len() {
        if used[s] {
            continue;
        }
        used[s] = true;
        let mut chain: Vec<glam::Vec3> = vec![segments[s].0, segments[s].1];
        loop {
            let end = *chain.last().unwrap();
            let ek = qkey(end);
            let Some(next) = by_start
                .get(&ek)
                .and_then(|v| v.iter().copied().find(|&i| !used[i]))
            else {
                break;
            };
            used[next] = true;
            let (a, b) = segments[next];
            chain.push(if qkey(a) == ek { b } else { a });
            if chain.len() > segments.len() + 1 {
                break;
            }
        }
        loop {
            let start = chain[0];
            let sk = qkey(start);
            let Some(next) = by_start
                .get(&sk)
                .and_then(|v| v.iter().copied().find(|&i| !used[i]))
            else {
                break;
            };
            used[next] = true;
            let (a, b) = segments[next];
            chain.insert(0, if qkey(a) == sk { b } else { a });
            if chain.len() > segments.len() + 1 {
                break;
            }
        }
        if params.chain_smooth_tolerance > 0.0 {
            chain = rdp_smooth_chain(&chain, params.chain_smooth_tolerance);
        }
        if chain.len() >= 2 {
            if chain.len() >= 4 && qkey(chain[0]) == qkey(*chain.last().unwrap()) {
                let ring_len = chain.len() - 1;
                if let Some((min_i, _)) = (0..ring_len)
                    .map(|i| (i, qkey(chain[i])))
                    .min_by_key(|&(_, k)| k)
                {
                    let mut rot: Vec<glam::Vec3> = (0..ring_len)
                        .map(|k| chain[(min_i + k) % ring_len])
                        .collect();
                    if ring_len >= 3 && qkey(rot[ring_len - 1]) < qkey(rot[1]) {
                        rot[1..].reverse();
                    }
                    rot.push(rot[0]);
                    chain = rot;
                }
            }
            let chain_len: f32 = chain.windows(2).map(|w| w[0].distance(w[1])).sum();
            if params.min_chain_length > 0.0 && chain_len < params.min_chain_length {
                continue;
            }
            let pts: Vec<[f32; 3]> = chain.iter().map(|v| v.to_array()).collect();
            strokes.push(gp_convert_points_to_stroke(&pts, false, template));
        }
    }
    strokes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grease_pencil::GpPoint;

    #[test]
    fn analytical_partial_occlusion_splits_edge_precisely() {
        // Edge along X from -2 to +2 at z=0, occluded in the center by a narrow
        // quad at z=2 spanning x in [-0.1, 0.1] (which is only 5% of the edge
        // and would be missed by coarse 8-sample quantization).
        let template = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0)]);
        let mut mesh = geometry::core::PolyMesh::new();
        mesh.verts = vec![
            // Back edge quad (z=0, y in [-1, 1], x in [-2, 2]) -> top edge at y=1 or edge-marked.
            geometry::core::math::Vec3::new(-2.0, 0.0, 0.0),
            geometry::core::math::Vec3::new(2.0, 0.0, 0.0),
            geometry::core::math::Vec3::new(2.0, -1.0, 0.0),
            geometry::core::math::Vec3::new(-2.0, -1.0, 0.0),
            // Front occluder quad at z=2 spanning x in [-0.1, 0.1], y in [-0.5, 0.5]
            geometry::core::math::Vec3::new(-0.1, -0.5, 2.0),
            geometry::core::math::Vec3::new(0.1, -0.5, 2.0),
            geometry::core::math::Vec3::new(0.1, 0.5, 2.0),
            geometry::core::math::Vec3::new(-0.1, 0.5, 2.0),
        ];
        mesh.faces = vec![
            geometry::core::model::mesh::Face::new([0, 1, 2, 3], 0, 0),
            geometry::core::model::mesh::Face::new([4, 5, 6, 7], 0, 0),
        ];
        let mut marks = HashSet::new();
        marks.insert((0, 1));
        let params = GpLineArtParams {
            contour: false,
            crease: false,
            material_border: false,
            edge_mark: true,
            intersections: false,
            edge_marks: marks,
            level_start: 0,
            level_end: 0,
            ..Default::default()
        };
        let strokes = gp_lineart_strokes(&mesh, [0.0, 0.0, 4.0], &params, &template);
        // Edge (0,1) should be analytically split into 2 visible pieces: [-2, -0.2] and [0.2, 2].
        assert_eq!(strokes.len(), 2, "expected 2 split segments, got {}", strokes.len());
        let mut xs: Vec<(f32, f32)> = strokes
            .iter()
            .map(|s| {
                let a = s.points[0].co[0];
                let b = s.points.last().unwrap().co[0];
                (a.min(b), a.max(b))
            })
            .collect();
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!((xs[0].0 - (-2.0)).abs() < 1e-3 && (xs[0].1 - (-0.2)).abs() < 1e-3, "left={:?}", xs[0]);
        assert!((xs[1].0 - 0.2).abs() < 1e-3 && (xs[1].1 - 2.0).abs() < 1e-3, "right={:?}", xs[1]);

        // Occlusion range level_start=1, level_end=1 extracts ONLY the hidden middle [-0.2, 0.2].
        let hidden_params = GpLineArtParams {
            level_start: 1,
            level_end: 1,
            ..params
        };
        let hidden = gp_lineart_strokes(&mesh, [0.0, 0.0, 4.0], &hidden_params, &template);
        assert_eq!(hidden.len(), 1);
        let h0 = hidden[0].points[0].co[0];
        let h1 = hidden[0].points.last().unwrap().co[0];
        assert!((h0.min(h1) - (-0.2)).abs() < 1e-3);
        assert!((h0.max(h1) - 0.2).abs() < 1e-3);
    }

    #[test]
    fn bvh_and_chain_min_length_filter() {
        let template = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0)]);
        let bx = geometry::core::primitives::make_box(2.0, 2.0, 2.0, 0);
        let strict = GpLineArtParams {
            min_chain_length: 100.0,
            ..Default::default()
        };
        let empty = gp_lineart_strokes(&bx, [5.0, 5.0, 5.0], &strict, &template);
        assert!(empty.is_empty(), "min_chain_length=100 filters out 2m box edges");
    }
}
