//! Dynamic-topology sculpt support (`geometry::core::dyntopo`, roadmap M28).
//!
//! Blender dyntopo retessellates continuously while sculpting so detail can be added
//! anywhere. This module provides the deterministic core of that workflow on top of the
//! existing sculpt deformers: after a stroke, topology is updated locally inside the
//! brush region only — short edges collapse onto a kept endpoint (link-condition,
//! flip and duplicate-face guards) and over-long edges are split at their midpoint
//! (`bmesh_update_topology` in Blender's PBVH at the pinned revision, which runs
//! collapse before subdivision with `min_edge = max_edge * 0.4`). Splitting inserts
//! points exactly on existing edges and collapse keeps an existing endpoint, so
//! geometry outside the region is preserved exactly. `dyntopo_retessellate` remains
//! the explicit whole-mesh voxel-remesh entry point; the stroke path no longer
//! falls back to it.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::core::math::Vec3;
use crate::core::mesh::PolyMesh;
use crate::core::shaping::deform::{deform_sculpt, SculptMode};
use crate::core::shaping::remesh::remesh_voxel;

/// Retessellation target for dyntopo strokes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DyntopoSettings {
    /// Retessellate when an edge inside the brush region exceeds this length.
    pub max_edge_length: f64,
    /// Voxel size for the retessellation remesh (clamped to `max_edge_length`).
    pub voxel_size: f64,
}

impl Default for DyntopoSettings {
    fn default() -> Self {
        Self {
            max_edge_length: 0.5,
            voxel_size: 0.35,
        }
    }
}

fn collect_edges(mesh: &PolyMesh) -> Vec<(usize, usize)> {
    let mut edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for face in &mesh.faces {
        let n = face.verts.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % n];
            if a != b {
                edges.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
    edges.into_iter().collect()
}

/// Returns `true` when edges in the given mode may run dynamic topology
/// retessellation (Blender `BKE_brush_supports_dyntopo`).
pub fn brush_supports_dyntopo(mode: SculptMode) -> bool {
    !matches!(
        mode,
        SculptMode::Grab
            | SculptMode::ElasticDeform
            | SculptMode::Pose
            | SculptMode::Mask
            | SculptMode::SmoothMask
            | SculptMode::Paint
            | SculptMode::FaceSets
            | SculptMode::Rotate
            | SculptMode::Thumb
            | SculptMode::ClayThumb
            | SculptMode::Cloth
            | SculptMode::ClothFold
            | SculptMode::Boundary
            | SculptMode::SlideRelax
            | SculptMode::MultiresDisplacementEraser
            | SculptMode::MultiresDisplacementSmear
            | SculptMode::SceneProject
            | SculptMode::Blur
            | SculptMode::Smear
            | SculptMode::Trim
            | SculptMode::Simplify
    )
}

#[inline]
fn edge_in_region(va: Vec3, vb: Vec3, center: Vec3, radius: f64) -> bool {
    if !radius.is_finite() {
        return true;
    }
    segment_center_distance(va, vb, center) <= radius
}

/// Longest edge intersecting `radius` of `center` (whole mesh when `radius` is infinite).
pub fn longest_edge_in_region(mesh: &PolyMesh, center: Vec3, radius: f64) -> f64 {
    let mut longest = 0.0f64;
    for (a, b) in collect_edges(mesh) {
        let (va, vb) = (mesh.verts[a], mesh.verts[b]);
        if edge_in_region(va, vb, center, radius) {
            longest = longest.max((vb - va).len());
        }
    }
    longest
}

/// Distance from `center` to the closest point on segment `p`-`q`.
fn segment_center_distance(p: Vec3, q: Vec3, center: Vec3) -> f64 {
    let ab = q - p;
    let len_sq = ab.len_sq();
    if len_sq <= f64::EPSILON {
        return (p - center).len();
    }
    let t = ((center - p).dot(ab) / len_sq).clamp(0.0, 1.0);
    (p + ab * t - center).len()
}

/// Splits every edge longer than `max_edge_length` whose segment intersects the
/// brush sphere (`center`, `radius`) by inserting its midpoint and triangulating
/// every modified face into true triangles (no collinear n-gons; untouched
/// faces outside the brush region keep their exact original loop).
/// Push the aligned named-layer entries for an untouched (cloned) face
/// during dyntopo split rebuilding.
fn push_untouched_layer_entries<T: Clone>(
    dst_layers: &mut BTreeMap<String, Vec<Vec<T>>>,
    src_layers: &BTreeMap<String, Vec<Vec<T>>>,
    layer_names: &[String],
    fi: usize,
    arity: usize,
) {
    for name in layer_names {
        let entry = match src_layers.get(name).and_then(|l| l.get(fi)) {
            Some(vals) if vals.len() == arity => vals.clone(),
            _ => Vec::new(),
        };
        dst_layers
            .get_mut(name)
            .expect("layer seeded by caller")
            .push(entry);
    }
}

pub fn split_long_edges(
    mesh: &PolyMesh,
    center: Vec3,
    radius: f64,
    max_edge_length: f64,
    op_id: u32,
) -> PolyMesh {
    let mut midpoints: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut verts = mesh.verts.clone();
    // Per-vertex layer rows for appended midpoint verts, in creation order
    // (audit residual: split left vertex_normals/skin at pre-split length).
    let vn_aligned = mesh.vertex_normals.len() == mesh.verts.len();
    let skin_aligned = mesh.skin_vertices.len() == mesh.verts.len();
    let mask_aligned = mesh.sculpt_mask.len() == mesh.verts.len();
    let mut mid_normals: Vec<Vec3> = Vec::new();
    let mut mid_skin: Vec<crate::core::mesh::SkinVertex> = Vec::new();
    let mut mid_masks: Vec<f32> = Vec::new();
    let mut mid_vcreases: Vec<Option<f32>> = Vec::new();
    let mut mid_pairs: Vec<(usize, usize)> = Vec::new();
    for (a, b) in collect_edges(mesh) {
        let (va, vb) = (mesh.verts[a], mesh.verts[b]);
        if segment_center_distance(va, vb, center) <= radius
            && (vb - va).len() > max_edge_length
        {
            midpoints.insert((a, b), verts.len());
            verts.push((va + vb) * 0.5);
            mid_pairs.push((a, b));
            mid_normals.push(if vn_aligned {
                let n = mesh.vertex_normals[a] + mesh.vertex_normals[b];
                if n.len_sq() > 1e-24 {
                    n.normalized()
                } else {
                    mesh.vertex_normals[a]
                }
            } else {
                Vec3::ZERO
            });
            mid_skin.push(if skin_aligned {
                let (sa, sb) = (&mesh.skin_vertices[a], &mesh.skin_vertices[b]);
                crate::core::mesh::SkinVertex {
                    radius: [
                        0.5 * (sa.radius[0] + sb.radius[0]),
                        0.5 * (sa.radius[1] + sb.radius[1]),
                    ],
                    root: false,
                }
            } else {
                crate::core::mesh::SkinVertex {
                    radius: [0.3, 0.3],
                    root: false,
                }
            });
            if mask_aligned {
                mid_masks.push(0.5 * (mesh.sculpt_mask[a] + mesh.sculpt_mask[b]));
            }
            let cw = 0.5 * (mesh.vertex_crease(a) + mesh.vertex_crease(b));
            mid_vcreases.push((cw > 1e-6).then_some(cw));
        }
    }
    if midpoints.is_empty() {
        return mesh.clone();
    }
    let mut out = mesh.clone();
    out.verts = verts;
    out.faces.clear();
    out.sharp_faces.clear();
    // Audit residual: named UV & color layers are rebuilt aligned with the rebuilt
    // face list below (the clone kept the pre-split face count).
    let mut layer_names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
    layer_names.sort();
    for name in &layer_names {
        if let Some(l) = out.uv_layers.get_mut(name) {
            l.clear();
        }
    }
    let mut color_names: Vec<String> = mesh.color_layers.keys().cloned().collect();
    color_names.sort();
    for name in &color_names {
        if let Some(l) = out.color_layers.get_mut(name) {
            l.clear();
        }
    }

    let mut face_corner_bases = Vec::with_capacity(mesh.faces.len());
    let mut cbase_acc = 0usize;
    for f in &mesh.faces {
        face_corner_bases.push(cbase_acc);
        cbase_acc += f.verts.len();
    }
    let mut emitted_src_faces: Vec<usize> = Vec::with_capacity(mesh.faces.len() * 2);
    type CornerOrigin = smallvec::SmallVec<[(usize, f64); 2]>;
    let mut emitted_corner_origins: Vec<CornerOrigin> = Vec::new();
    let has_fc_named = mesh.named_attributes.attributes.values().any(|a| {
        a.domain == crate::core::model::attributes::AttributeDomain::FaceCorner
            && !matches!(a.storage, crate::core::model::attributes::AttributeStorage::Single(_))
    });

    let push_tri = |out: &mut PolyMesh,
                    emitted_src_faces: &mut Vec<usize>,
                    emitted_corner_origins: &mut Vec<CornerOrigin>,
                    fi: usize,
                    template: &crate::core::mesh::Face,
                    a: usize,
                    b: usize,
                    c: usize,
                    uv_lookup: &BTreeMap<usize, [f32; 2]>,
                    col_lookup: &BTreeMap<usize, [f32; 4]>,
                    cn_lookup: &BTreeMap<usize, Vec3>,
                    named_lookups: &[BTreeMap<usize, [f32; 2]>],
                    color_lookups: &[BTreeMap<usize, [f32; 4]>],
                    fc_lookup: &BTreeMap<usize, CornerOrigin>| {
        if a == b || b == c || a == c {
            return;
        }
        let mut nf = template.clone();
        nf.verts = smallvec::smallvec![a, b, c];
        if !uv_lookup.is_empty() {
            nf.uvs = [a, b, c]
                .into_iter()
                .map(|vi| uv_lookup.get(&vi).copied().unwrap_or([0.0, 0.0]))
                .collect();
        } else {
            nf.uvs.clear();
        }
        if !col_lookup.is_empty() {
            nf.colors = [a, b, c]
                .into_iter()
                .map(|vi| col_lookup.get(&vi).copied().unwrap_or([1.0, 1.0, 1.0, 1.0]))
                .collect();
        } else {
            nf.colors.clear();
        }
        // Audit residual: cloned template corner_normals kept the source
        // face arity against the new triangle — rebuild from lookup.
        if !cn_lookup.is_empty() {
            nf.corner_normals = [a, b, c]
                .into_iter()
                .map(|vi| cn_lookup.get(&vi).copied().unwrap_or(Vec3::ZERO))
                .collect();
        } else {
            nf.corner_normals.clear();
        }
        nf.op_id = op_id;
        let out_fi = out.faces.len();
        out.faces.push(nf);
        if mesh.sharp_faces.contains(&fi) {
            out.sharp_faces.insert(out_fi);
        }
        emitted_src_faces.push(fi);
        if has_fc_named {
            for vi in [a, b, c] {
                emitted_corner_origins.push(fc_lookup.get(&vi).cloned().unwrap_or_default());
            }
        }
        for (li, name) in layer_names.iter().enumerate() {
            let entry: Vec<[f32; 2]> = if named_lookups[li].is_empty() {
                Vec::new()
            } else {
                [a, b, c]
                    .into_iter()
                    .map(|vi| named_lookups[li].get(&vi).copied().unwrap_or([0.0, 0.0]))
                    .collect()
            };
            out.uv_layers
                .get_mut(name)
                .expect("uv layer seeded above")
                .push(entry);
        }
        for (ci, name) in color_names.iter().enumerate() {
            let entry: Vec<[f32; 4]> = if color_lookups[ci].is_empty() {
                Vec::new()
            } else {
                [a, b, c]
                    .into_iter()
                    .map(|vi| color_lookups[ci].get(&vi).copied().unwrap_or([1.0, 1.0, 1.0, 1.0]))
                    .collect()
            };
            out.color_layers
                .get_mut(name)
                .expect("color layer seeded above")
                .push(entry);
        }
    };

    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        if m < 3 {
            let out_fi = out.faces.len();
            out.faces.push(face.clone());
            if mesh.sharp_faces.contains(&fi) {
                out.sharp_faces.insert(out_fi);
            }
            emitted_src_faces.push(fi);
            if has_fc_named {
                let base = face_corner_bases[fi];
                for i in 0..m {
                    emitted_corner_origins.push(smallvec::smallvec![(base + i, 1.0)]);
                }
            }
            push_untouched_layer_entries(&mut out.uv_layers, &mesh.uv_layers, &layer_names, fi, m);
            push_untouched_layer_entries(&mut out.color_layers, &mesh.color_layers, &color_names, fi, m);
            continue;
        }
        let mut edge_mids: Vec<Option<usize>> = Vec::with_capacity(m);
        let mut split_count = 0usize;
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            let key = if a < b { (a, b) } else { (b, a) };
            let mid = midpoints.get(&key).copied();
            if mid.is_some() {
                split_count += 1;
            }
            edge_mids.push(mid);
        }
        if split_count == 0 {
            let out_fi = out.faces.len();
            out.faces.push(face.clone());
            if mesh.sharp_faces.contains(&fi) {
                out.sharp_faces.insert(out_fi);
            }
            emitted_src_faces.push(fi);
            if has_fc_named {
                let base = face_corner_bases[fi];
                for i in 0..m {
                    emitted_corner_origins.push(smallvec::smallvec![(base + i, 1.0)]);
                }
            }
            push_untouched_layer_entries(&mut out.uv_layers, &mesh.uv_layers, &layer_names, fi, m);
            push_untouched_layer_entries(&mut out.color_layers, &mesh.color_layers, &color_names, fi, m);
            continue;
        }
        let mut uv_lookup: BTreeMap<usize, [f32; 2]> = BTreeMap::new();
        if face.uvs.len() == m {
            for i in 0..m {
                uv_lookup.insert(face.verts[i], face.uvs[i]);
                if let Some(mid) = edge_mids[i] {
                    let u0 = face.uvs[i];
                    let u1 = face.uvs[(i + 1) % m];
                    uv_lookup.insert(mid, [0.5 * (u0[0] + u1[0]), 0.5 * (u0[1] + u1[1])]);
                }
            }
        }
        let mut col_lookup: BTreeMap<usize, [f32; 4]> = BTreeMap::new();
        if face.colors.len() == m {
            for i in 0..m {
                col_lookup.insert(face.verts[i], face.colors[i]);
                if let Some(mid) = edge_mids[i] {
                    let c0 = face.colors[i];
                    let c1 = face.colors[(i + 1) % m];
                    col_lookup.insert(
                        mid,
                        [
                            0.5 * (c0[0] + c1[0]),
                            0.5 * (c0[1] + c1[1]),
                            0.5 * (c0[2] + c1[2]),
                            0.5 * (c0[3] + c1[3]),
                        ],
                    );
                }
            }
        }
        let mut cn_lookup: BTreeMap<usize, Vec3> = BTreeMap::new();
        if face.corner_normals.len() == m {
            for i in 0..m {
                cn_lookup.insert(face.verts[i], face.corner_normals[i]);
                if let Some(mid) = edge_mids[i] {
                    let n = face.corner_normals[i] + face.corner_normals[(i + 1) % m];
                    cn_lookup.insert(
                        mid,
                        if n.len_sq() > 1e-24 {
                            n.normalized()
                        } else {
                            face.corner_normals[i]
                        },
                    );
                }
            }
        }
        let named_lookups: Vec<BTreeMap<usize, [f32; 2]>> = layer_names
            .iter()
            .map(|name| {
                let mut lk: BTreeMap<usize, [f32; 2]> = BTreeMap::new();
                if let Some(uvs) = mesh.uv_layers.get(name).and_then(|l| l.get(fi)) {
                    if uvs.len() == m {
                        for i in 0..m {
                            lk.insert(face.verts[i], uvs[i]);
                            if let Some(mid) = edge_mids[i] {
                                let u0 = uvs[i];
                                let u1 = uvs[(i + 1) % m];
                                lk.insert(mid, [0.5 * (u0[0] + u1[0]), 0.5 * (u0[1] + u1[1])]);
                            }
                        }
                    }
                }
                lk
            })
            .collect();
        let color_lookups: Vec<BTreeMap<usize, [f32; 4]>> = color_names
            .iter()
            .map(|name| {
                let mut lk: BTreeMap<usize, [f32; 4]> = BTreeMap::new();
                if let Some(cols) = mesh.color_layers.get(name).and_then(|l| l.get(fi)) {
                    if cols.len() == m {
                        for i in 0..m {
                            lk.insert(face.verts[i], cols[i]);
                            if let Some(mid) = edge_mids[i] {
                                let c0 = cols[i];
                                let c1 = cols[(i + 1) % m];
                                lk.insert(
                                    mid,
                                    [
                                        0.5 * (c0[0] + c1[0]),
                                        0.5 * (c0[1] + c1[1]),
                                        0.5 * (c0[2] + c1[2]),
                                        0.5 * (c0[3] + c1[3]),
                                    ],
                                );
                            }
                        }
                    }
                }
                lk
            })
            .collect();
        let mut fc_lookup: BTreeMap<usize, CornerOrigin> = BTreeMap::new();
        if has_fc_named {
            let base = face_corner_bases[fi];
            for i in 0..m {
                fc_lookup.insert(face.verts[i], smallvec::smallvec![(base + i, 1.0)]);
                if let Some(mid) = edge_mids[i] {
                    fc_lookup.insert(mid, smallvec::smallvec![(base + i, 0.5), (base + (i + 1) % m, 0.5)]);
                }
            }
        }
        if m == 3 {
            let (v0, v1, v2) = (face.verts[0], face.verts[1], face.verts[2]);
            match (edge_mids[0], edge_mids[1], edge_mids[2]) {
                (Some(m0), Some(m1), Some(m2)) => {
                    // 3 split edges -> 4 Loop sub-triangles
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, v0, m0, m2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m0, v1, m1, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m2, m1, v2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m0, m1, m2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                }
                (Some(m0), None, None) => {
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, v0, m0, v2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m0, v1, v2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                }
                (None, Some(m1), None) => {
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, v1, m1, v0, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m1, v2, v0, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                }
                (None, None, Some(m2)) => {
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, v2, m2, v1, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m2, v0, v1, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                }
                (Some(m0), Some(m1), None) => {
                    // Shared corner is v1; remaining quad is (m0, m1, v2, v0)
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m0, v1, m1, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    let d_m0_v2 = (out.verts[m0] - out.verts[v2]).len_sq();
                    let d_m1_v0 = (out.verts[m1] - out.verts[v0]).len_sq();
                    if d_m0_v2 <= d_m1_v0 {
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, v0, m0, v2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m0, m1, v2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    } else {
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, v0, m0, m1, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, v0, m1, v2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    }
                }
                (None, Some(m1), Some(m2)) => {
                    // Shared corner is v2; remaining quad is (v0, v1, m1, m2)
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m1, v2, m2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    let d_m1_v0 = (out.verts[m1] - out.verts[v0]).len_sq();
                    let d_m2_v1 = (out.verts[m2] - out.verts[v1]).len_sq();
                    if d_m1_v0 <= d_m2_v1 {
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, v0, v1, m1, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, v0, m1, m2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    } else {
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, v1, m1, m2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, v0, v1, m2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    }
                }
                (Some(m0), None, Some(m2)) => {
                    // Shared corner is v0; remaining quad is (m0, v1, v2, m2)
                    push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m2, v0, m0, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    let d_m0_v2 = (out.verts[m0] - out.verts[v2]).len_sq();
                    let d_m2_v1 = (out.verts[m2] - out.verts[v1]).len_sq();
                    if d_m0_v2 <= d_m2_v1 {
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m0, v1, v2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m0, v2, m2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    } else {
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m0, v1, m2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                        push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, m2, v1, v2, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
                    }
                }
                (None, None, None) => unreachable!(),
            }
        } else {
            // Quad / n-gon: ear-clip directly over the ordered perimeter loop
            // (originals + edge midpoints) so concave faces never spawn centroids
            // outside the polygon (`D10`, Blender `pbvh_bmesh.cc`).
            let mut loop_verts = Vec::with_capacity(m + split_count);
            for i in 0..m {
                loop_verts.push(face.verts[i]);
                if let Some(mid) = edge_mids[i] {
                    loop_verts.push(mid);
                }
            }
            for [ta, tb, tc] in ear_clip_loop_tris(&out.verts, &loop_verts) {
                push_tri(&mut out, &mut emitted_src_faces, &mut emitted_corner_origins, fi, face, ta, tb, tc, &uv_lookup, &col_lookup, &cn_lookup, &named_lookups, &color_lookups, &fc_lookup);
            }
        }
    }
    // Per-vertex layers: originals + midpoint rows in exact append order.
    if vn_aligned {
        out.vertex_normals = mesh.vertex_normals.clone();
        out.vertex_normals.extend(mid_normals);
    } else {
        out.vertex_normals.clear();
    }
    if skin_aligned {
        out.skin_vertices = mesh.skin_vertices.clone();
        out.skin_vertices.extend(mid_skin);
    } else {
        out.skin_vertices.clear();
    }
    if mask_aligned {
        out.sculpt_mask = mesh.sculpt_mask.clone();
        out.sculpt_mask.extend(mid_masks);
    } else {
        out.sculpt_mask.clear();
    }
    let orig_nv = mesh.verts.len();
    for (idx, w_opt) in mid_vcreases.iter().enumerate() {
        if let Some(w) = *w_opt {
            out.set_vertex_crease(orig_nv + idx, w);
        }
    }
    for (&ek, &mid) in &midpoints {
        if out.sharp_edges.remove(&ek) {
            out.sharp_edges.insert(if ek.0 < mid { (ek.0, mid) } else { (mid, ek.0) });
            out.sharp_edges.insert(if mid < ek.1 { (mid, ek.1) } else { (ek.1, mid) });
        }
        if out.uv_seams.remove(&ek) {
            out.uv_seams.insert(if ek.0 < mid { (ek.0, mid) } else { (mid, ek.0) });
            out.uv_seams.insert(if mid < ek.1 { (mid, ek.1) } else { (ek.1, mid) });
        }
        if let Some(w) = out.edge_creases.remove(&ek) {
            out.set_edge_crease(ek.0, mid, w);
            out.set_edge_crease(mid, ek.1, w);
        }
    }
    if !mesh.named_attributes.is_empty() {
        use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
        let src_edge_idx: BTreeMap<(usize, usize), usize> =
            crate::core::model::attributes::mesh_edge_list(mesh)
                .into_iter()
                .enumerate()
                .map(|(i, k)| (k, i))
                .collect();
        let mut child_to_parent_edge: BTreeMap<(usize, usize), usize> = src_edge_idx.clone();
        for (&(a, b), &mid) in &midpoints {
            if let Some(&old_ei) = src_edge_idx.get(&(a, b)) {
                child_to_parent_edge.insert(if a < mid { (a, mid) } else { (mid, a) }, old_ei);
                child_to_parent_edge.insert(if mid < b { (mid, b) } else { (b, mid) }, old_ei);
            }
        }
        let dst_edges = crate::core::model::attributes::mesh_edge_list(&out);
        let mut pending = Vec::new();
        for (name, attr) in mesh.named_attributes.iter() {
            if matches!(&attr.storage, AttributeStorage::Single(_)) {
                pending.push(attr.clone());
                continue;
            }
            match attr.domain {
                AttributeDomain::Point => {
                    let mut s = attr.storage.clone();
                    for &(a, b) in &mid_pairs {
                        s.push_weighted_from(&attr.storage, &[a, b], &[0.5, 0.5]);
                    }
                    pending.push(NamedAttribute::new(name.clone(), AttributeDomain::Point, s));
                }
                AttributeDomain::Edge => {
                    let mut s = attr.storage.empty_like();
                    for ek in &dst_edges {
                        if let Some(&old_ei) = child_to_parent_edge.get(ek) {
                            s.push_weighted_from(&attr.storage, &[old_ei], &[1.0]);
                        } else {
                            s.push_default(1);
                        }
                    }
                    pending.push(NamedAttribute::new(name.clone(), AttributeDomain::Edge, s));
                }
                AttributeDomain::Face => {
                    let s = attr.storage.reindex(&emitted_src_faces);
                    pending.push(NamedAttribute::new(name.clone(), AttributeDomain::Face, s));
                }
                AttributeDomain::FaceCorner => {
                    let mut s = attr.storage.empty_like();
                    for origs in &emitted_corner_origins {
                        if origs.len() == 1 {
                            s.push_weighted_from(&attr.storage, &[origs[0].0], &[origs[0].1]);
                        } else if origs.len() == 2 {
                            s.push_weighted_from(
                                &attr.storage,
                                &[origs[0].0, origs[1].0],
                                &[origs[0].1, origs[1].1],
                            );
                        } else {
                            s.push_default(1);
                        }
                    }
                    pending.push(NamedAttribute::new(name.clone(), AttributeDomain::FaceCorner, s));
                }
                _ => {}
            }
        }
        for attr in pending {
            let _ = out.set_named_attribute(attr);
        }
    }
    out
}

fn ear_clip_loop_tris(verts: &[Vec3], loop_verts: &[usize]) -> Vec<[usize; 3]> {
    let n_pts = loop_verts.len();
    if n_pts < 3 {
        return Vec::new();
    }
    if n_pts == 3 {
        return vec![[loop_verts[0], loop_verts[1], loop_verts[2]]];
    }
    let mut poly_n = Vec3::ZERO;
    for i in 0..n_pts {
        let a = verts[loop_verts[i]];
        let b = verts[loop_verts[(i + 1) % n_pts]];
        poly_n.x += (a.y - b.y) * (a.z + b.z);
        poly_n.y += (a.z - b.z) * (a.x + b.x);
        poly_n.z += (a.x - b.x) * (a.y + b.y);
    }
    if poly_n.len_sq() <= 1e-24 {
        return (1..n_pts - 1)
            .map(|k| [loop_verts[0], loop_verts[k], loop_verts[k + 1]])
            .collect();
    }
    poly_n = poly_n.normalized();
    let h = if poly_n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let u = h.cross(poly_n).normalized();
    let mut v = poly_n.cross(u).normalized();
    let proj = |p: Vec3, v_axis: Vec3| -> [f64; 2] { [p.dot(u), p.dot(v_axis)] };
    let area2 = |pts: &[[f64; 2]]| -> f64 {
        let mut s = 0.0;
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            s += a[0] * b[1] - a[1] * b[0];
        }
        s
    };
    let mut pts2d: Vec<[f64; 2]> = loop_verts.iter().map(|&vi| proj(verts[vi], v)).collect();
    if area2(&pts2d) < 0.0 {
        v = v * -1.0;
        pts2d = loop_verts.iter().map(|&vi| proj(verts[vi], v)).collect();
    }
    let cross2 = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| -> f64 {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let in_tri = |p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]| -> bool {
        let c1 = cross2(a, b, p);
        let c2 = cross2(b, c, p);
        let c3 = cross2(c, a, p);
        c1 >= -1e-12 && c2 >= -1e-12 && c3 >= -1e-12
    };
    let mut rem: Vec<usize> = (0..n_pts).collect();
    let mut tris = Vec::with_capacity(n_pts - 2);
    while rem.len() > 3 {
        let k_len = rem.len();
        let mut clipped = None;
        for idx in 0..k_len {
            let ip = rem[(idx + k_len - 1) % k_len];
            let ic = rem[idx];
            let inx = rem[(idx + 1) % k_len];
            let (a, b, c) = (pts2d[ip], pts2d[ic], pts2d[inx]);
            if cross2(a, b, c) <= 1e-12 {
                continue;
            }
            let blocked = rem
                .iter()
                .any(|&other| other != ip && other != ic && other != inx && in_tri(pts2d[other], a, b, c));
            if !blocked {
                clipped = Some(idx);
                tris.push([loop_verts[ip], loop_verts[ic], loop_verts[inx]]);
                break;
            }
        }
        if let Some(idx) = clipped {
            rem.remove(idx);
        } else {
            let mut best = 0usize;
            let mut best_area = f64::NEG_INFINITY;
            for idx in 0..k_len {
                let ip = rem[(idx + k_len - 1) % k_len];
                let ic = rem[idx];
                let inx = rem[(idx + 1) % k_len];
                let cr = cross2(pts2d[ip], pts2d[ic], pts2d[inx]);
                if cr > best_area {
                    best_area = cr;
                    best = idx;
                }
            }
            let ip = rem[(best + k_len - 1) % k_len];
            let ic = rem[best];
            let inx = rem[(best + 1) % k_len];
            tris.push([loop_verts[ip], loop_verts[ic], loop_verts[inx]]);
            rem.remove(best);
        }
    }
    if rem.len() == 3 {
        tris.push([loop_verts[rem[0]], loop_verts[rem[1]], loop_verts[rem[2]]]);
    }
    tris
}

/// Blender PBVH collapse threshold factor: `min_edge_len = max_edge_len * 0.4`
/// (`EDGE_LENGTH_MIN_FACTOR` in `sculpt_dyntopo.hh` at the pinned revision).
const EDGE_LENGTH_MIN_FACTOR: f64 = 0.4;

/// Longest edge whose segment intersects the brush sphere (0 when none).
fn longest_edge_intersecting_region(mesh: &PolyMesh, center: Vec3, radius: f64) -> f64 {
    let mut longest = 0.0f64;
    for (a, b) in collect_edges(mesh) {
        let (va, vb) = (mesh.verts[a], mesh.verts[b]);
        if segment_center_distance(va, vb, center) <= radius {
            longest = longest.max((vb - va).len());
        }
    }
    longest
}

/// A vertex is on the mesh boundary when any incident edge has exactly one
/// incident face.
fn boundary_verts(mesh: &PolyMesh) -> Vec<bool> {
    let mut edge_faces: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for face in &mesh.faces {
        let n = face.verts.len();
        for i in 0..n {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % n];
            if a != b {
                *edge_faces.entry(if a < b { (a, b) } else { (b, a) }).or_insert(0) += 1;
            }
        }
    }
    let mut boundary = vec![false; mesh.verts.len()];
    for ((a, b), count) in &edge_faces {
        if *count == 1 {
            boundary[*a] = true;
            boundary[*b] = true;
        }
    }
    boundary
}

/// Attempts one shortest-first local edge collapse. Returns `Some` with the
/// kept/deleted endpoints when a candidate passes every guard:
/// link condition, no face flip, and no duplicate faces after the merge.
/// The kept vertex is the boundary endpoint when exactly one end is on the
/// boundary (Blender PBVH keeps the boundary vertex); otherwise the lower
/// index (Blender's mask preference has no counterpart in this API).
fn try_collapse_one(
    mesh: &PolyMesh,
    center: Vec3,
    radius: f64,
    min_edge_length: f64,
) -> Option<(usize, usize)> {
    // Topologies recomputed per attempt: strokes are small and correctness of
    // the guards matters more than incremental bookkeeping here.
    let edges = collect_edges(mesh);
    let mut neighbors: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); mesh.verts.len()];
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
    let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let n = face.verts.len();
        for i in 0..n {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % n];
            vert_faces[a].push(fi);
            if a != b {
                let key = if a < b { (a, b) } else { (b, a) };
                edge_faces.entry(key).or_default().push(fi);
            }
        }
    }
    for &(a, b) in &edges {
        neighbors[a].insert(b);
        neighbors[b].insert(a);
    }
    let boundary = boundary_verts(mesh);

    let mut candidates: Vec<(f64, usize, usize)> = edges
        .iter()
        .filter_map(|&(a, b)| {
            let (va, vb) = (mesh.verts[a], mesh.verts[b]);
            let len = (vb - va).len();
            if len < min_edge_length && edge_in_region(va, vb, center, radius) {
                Some((len, a, b))
            } else {
                None
            }
        })
        .collect();
    candidates.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));

    for &(_, a, b) in &candidates {
        let (kept, del) = match (boundary[a], boundary[b]) {
            (true, false) => (a, b),
            (false, true) => (b, a),
            _ => (a.min(b), a.max(b)),
        };
        let key = if a < b { (a, b) } else { (b, a) };
        let incident = &edge_faces[&key];
        // Link condition: common neighbors may only be opposite verts of
        // faces that already contain the edge.
        let allowed: BTreeSet<usize> = incident
            .iter()
            .flat_map(|&fi| mesh.faces[fi].verts.iter().copied())
            .filter(|&v| v != a && v != b)
            .collect();
        let common: BTreeSet<usize> =
            neighbors[a].intersection(&neighbors[b]).copied().collect();
        if !common.is_subset(&allowed) {
            continue;
        }
        // Faces touched by the merge: incident faces of either endpoint.
        let mut affected: BTreeSet<usize> = BTreeSet::new();
        affected.extend(vert_faces[a].iter().copied());
        affected.extend(vert_faces[b].iter().copied());
        let remapped = |fi: usize| -> Vec<usize> {
            let has_kept = mesh.faces[fi].verts.contains(&kept);
            mesh.faces[fi]
                .verts
                .iter()
                .filter_map(|&v| {
                    if v == del {
                        if has_kept { None } else { Some(kept) }
                    } else {
                        Some(v)
                    }
                })
                .collect()
        };
        let mut ok = true;
        // Flip guard: every surviving affected face keeps its old normal side.
        for &fi in &affected {
            let new_verts = remapped(fi);
            if new_verts.len() < 3 {
                continue; // flap faces die in the collapse
            }
            let old_n = mesh.face_normal(fi);
            if old_n.len_sq() <= 1e-24 {
                continue;
            }
            let e1 = mesh.verts[new_verts[1]] - mesh.verts[new_verts[0]];
            let mut new_n = Vec3::ZERO;
            for i in 1..new_verts.len() - 1 {
                let e2 = mesh.verts[new_verts[i + 1]] - mesh.verts[new_verts[0]];
                new_n += e1.cross(e2);
            }
            if new_n.len_sq() > 1e-24
                && new_n.dot(old_n) < -1e-6 * old_n.len() * new_n.len()
            {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        // Duplicate-face guard: no two surviving affected faces may coincide
        // with each other or with an untouched face. Register untouched
        // faces first so the guard is symmetric in face order (audit BD-N7:
        // previously an affected face earlier in the list could hide a
        // duplicate of a later untouched face).
        let mut seen: BTreeSet<Vec<usize>> = BTreeSet::new();
        for (fi, face) in mesh.faces.iter().enumerate() {
            if !affected.contains(&fi) {
                let mut set: Vec<usize> = face.verts.iter().copied().collect();
                set.sort_unstable();
                set.dedup();
                seen.insert(set);
            }
        }
        if ok {
            for &fi in affected.iter() {
                let mut set: Vec<usize> = remapped(fi);
                if set.len() < 3 {
                    continue;
                }
                set.sort_unstable();
                set.dedup();
                if !seen.insert(set) {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            return Some((kept, del));
        }
    }
    None
}

/// Collapses every edge shorter than `min_edge_length` with both endpoints
/// inside the brush sphere, shortest first, subject to the link/flip/
/// duplicate guards of [`try_collapse_one`]. The kept endpoint retains its
/// exact position; vertices outside the region are untouched. Returns the
/// resulting mesh (a clone when nothing collapses).
pub fn collapse_short_edges(
    mesh: &PolyMesh,
    center: Vec3,
    radius: f64,
    min_edge_length: f64,
    op_id: u32,
) -> PolyMesh {
    let mut work = mesh.clone();
    // Audit residual: track per-face `(orig_fi, Vec<(orig_fi, orig_ci)>)` across collapses so all
    // face/corner channels (`uv_layers`, `color_layers`, `sharp_faces`, `Face`/`FaceCorner` attrs)
    // remap via canonical helpers after vertex compaction.
    let mut face_origins: Vec<(usize, Vec<(usize, usize)>)> = (0..work.faces.len())
        .map(|fi| (fi, (0..work.faces[fi].verts.len()).map(|c| (fi, c)).collect()))
        .collect();
    let mut deleted: BTreeSet<usize> = BTreeSet::new();
    loop {
        let Some((kept, del)) = try_collapse_one(&work, center, radius, min_edge_length) else {
            break;
        };
        for (fi, face) in work.faces.iter_mut().enumerate() {
            if face.verts.contains(&del) {
                face.op_id = op_id;
                let keep_uv = face.uvs.len() == face.verts.len();
                let keep_col = face.colors.len() == face.verts.len();
                let keep_cn = face.corner_normals.len() == face.verts.len();
                let has_kept = face.verts.contains(&kept);
                let arity = face.verts.len();
                let mut new_verts: Vec<usize> = Vec::with_capacity(arity);
                let mut new_uvs: Vec<[f32; 2]> = Vec::new();
                let mut new_cols: Vec<[f32; 4]> = Vec::new();
                let mut new_cns: Vec<Vec3> = Vec::new();
                let mut new_corig: Vec<(usize, usize)> = Vec::with_capacity(arity);
                let old_corig = &face_origins[fi].1;
                for (ci, &v) in face.verts.iter().enumerate() {
                    if v == del {
                        if !has_kept {
                            new_verts.push(kept);
                            new_corig.push(old_corig[ci]);
                            if keep_uv {
                                new_uvs.push(face.uvs[ci]);
                            }
                            if keep_col {
                                new_cols.push(face.colors[ci]);
                            }
                            if keep_cn {
                                new_cns.push(face.corner_normals[ci]);
                            }
                        }
                    } else {
                        new_verts.push(v);
                        new_corig.push(old_corig[ci]);
                        if keep_uv {
                            new_uvs.push(face.uvs[ci]);
                        }
                        if keep_col {
                            new_cols.push(face.colors[ci]);
                        }
                        if keep_cn {
                            new_cns.push(face.corner_normals[ci]);
                        }
                    }
                }
                face.verts = new_verts.into_iter().collect();
                face_origins[fi].1 = new_corig;
                if keep_uv {
                    face.uvs = new_uvs;
                }
                if keep_col {
                    face.colors = new_cols;
                }
                if keep_cn {
                    face.corner_normals = new_cns;
                }
            }
        }
        // Drop degenerate faces and their origin rows in lockstep.
        {
            let mut i = work.faces.len();
            while i > 0 {
                i -= 1;
                if work.faces[i].verts.len() < 3 {
                    work.faces.remove(i);
                    face_origins.remove(i);
                }
            }
        }
        deleted.insert(del);
    }
    if deleted.is_empty() {
        return work;
    }
    // Compact away collapsed vertices, preserving the order (and positions)
    // of every surviving vertex.
    let mut remap = vec![usize::MAX; work.verts.len()];
    let mut verts = Vec::with_capacity(work.verts.len() - deleted.len());
    for (i, &p) in work.verts.iter().enumerate() {
        if !deleted.contains(&i) {
            remap[i] = verts.len();
            verts.push(p);
        }
    }
    work.verts = verts;
    for face in &mut work.faces {
        for v in face.verts.iter_mut() {
            *v = remap[*v];
        }
    }
    let mut old_of_new: Vec<usize> = vec![usize::MAX; work.verts.len()];
    for (old, &new_i) in remap.iter().enumerate() {
        if new_i != usize::MAX {
            old_of_new[new_i] = old;
        }
    }
    PolyMesh::remap_face_corner_attrs_from_corner_origins(mesh, &mut work, &face_origins);
    PolyMesh::remap_vertex_attrs(mesh, &mut work, &old_of_new);
    PolyMesh::remap_edge_attrs(mesh, &mut work, &remap);
    work
}

/// True local dyntopo retessellation inside the brush sphere: collapse short
/// edges (`< max_edge_length * 0.4`, Blender's `EDGE_LENGTH_MIN_FACTOR`), then
/// split over-long edges, repeating until stable (bounded iterations). This is
/// the stroke-path replacement for the former global voxel-remesh fallback:
/// geometry outside the region is preserved exactly. Returns
/// `(mesh, changed_topology)`.
pub fn dyntopo_retessellate_local(
    mesh: &PolyMesh,
    center: Vec3,
    radius: f64,
    settings: &DyntopoSettings,
    op_id: u32,
) -> Result<(PolyMesh, bool), String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] dyntopo: empty mesh".into());
    }
    if !(settings.max_edge_length > 0.0 && settings.max_edge_length.is_finite())
        || !(settings.voxel_size > 0.0 && settings.voxel_size.is_finite())
    {
        return Err("[CHECK] dyntopo: edge length and voxel size must be positive and finite".into());
    }
    if !(radius > 0.0) {
        return Err("[CHECK] dyntopo: brush radius must be positive".into());
    }
    let mut current = mesh.clone();
    let mut changed = false;
    let min_edge = settings.max_edge_length * EDGE_LENGTH_MIN_FACTOR;
    for _ in 0..64 {
        let collapsed = collapse_short_edges(&current, center, radius, min_edge, op_id);
        let mut did = false;
        if collapsed.verts.len() != current.verts.len() {
            current = collapsed;
            changed = true;
            did = true;
        }
        if longest_edge_intersecting_region(&current, center, radius) > settings.max_edge_length {
            current = split_long_edges(&current, center, radius, settings.max_edge_length, op_id);
            changed = true;
            did = true;
        }
        if !did {
            break;
        }
    }
    Ok((current, changed))
}

/// Whether any edge in the region exceeds `settings.max_edge_length`.
pub fn needs_retessellation(
    mesh: &PolyMesh,
    center: Vec3,
    radius: f64,
    settings: &DyntopoSettings,
) -> bool {
    longest_edge_in_region(mesh, center, radius) > settings.max_edge_length
}

/// Transfer per-corner UVs/colors and per-vertex skin data from `orig`
/// to a remeshed `out` by
/// nearest-source-vertex lookup (GEO-05). Seam-exact attribution is not
/// possible through a voxel remesh; nearest-vertex transfer keeps the
/// attributes present and approximately positioned. Skin/crease data is
/// not transferred (topology changed).
fn transfer_nearest_attributes(orig: &PolyMesh, out: &mut PolyMesh) {
    out.transfer_attributes_nearest_barycentric(orig);
}

/// Retessellates `mesh` when it has over-long edges anywhere; otherwise returns a clone.
pub fn dyntopo_retessellate(
    mesh: &PolyMesh,
    settings: &DyntopoSettings,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] dyntopo: empty mesh".into());
    }
    if !(settings.max_edge_length > 0.0 && settings.max_edge_length.is_finite())
        || !(settings.voxel_size > 0.0 && settings.voxel_size.is_finite())
    {
        return Err("[CHECK] dyntopo: edge length and voxel size must be positive and finite".into());
    }
    let center = mesh
        .verts
        .iter()
        .fold(Vec3::new(0.0, 0.0, 0.0), |acc, v| acc + *v)
        * (1.0 / mesh.verts.len() as f64);
    if !needs_retessellation(mesh, center, f64::INFINITY, settings) {
        return Ok(mesh.clone());
    }
    let voxel = settings.voxel_size.min(settings.max_edge_length);
    let mut out = remesh_voxel(mesh, voxel, op_id)?;
    transfer_nearest_attributes(mesh, &mut out);
    // D22: verify convergence after voxel step and refine any residual over-long edges.
    if needs_retessellation(&out, center, f64::INFINITY, settings) {
        let (refined, _) = dyntopo_retessellate_local(&out, center, f64::INFINITY, settings, op_id)?;
        out = refined;
    }
    Ok(out)
}

/// One dyntopo sculpt stroke: apply the sculpt deformer, then retessellate
/// locally inside the brush sphere if `brush_supports_dyntopo(mode)` is true.
pub fn sculpt_dyntopo(
    mesh: &PolyMesh,
    mode: SculptMode,
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    settings: &DyntopoSettings,
    op_id: u32,
) -> Result<(PolyMesh, bool), String> {
    let current = deform_sculpt(mesh, mode, center, radius, strength, dir, 0, op_id)?;
    if !brush_supports_dyntopo(mode) {
        return Ok((current, false));
    }
    dyntopo_retessellate_local(&current, center, radius, settings, op_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::primitives::{make_box, make_sphere};

    fn bounds(mesh: &PolyMesh) -> (Vec3, Vec3) {
        let mut min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for v in &mesh.verts {
            min.x = min.x.min(v.x);
            min.y = min.y.min(v.y);
            min.z = min.z.min(v.z);
            max.x = max.x.max(v.x);
            max.y = max.y.max(v.y);
            max.z = max.z.max(v.z);
        }
        (min, max)
    }

    #[test]
    fn coarse_mesh_needs_retessellation_and_gains_detail() {
        let coarse = make_box(4.0, 4.0, 4.0, 1);
        let center = Vec3::new(0.0, 2.0, 0.0);
        let settings = DyntopoSettings {
            max_edge_length: 0.5,
            voxel_size: 0.35,
        };
        assert!(needs_retessellation(&coarse, center, 10.0, &settings));

        let (sculpted, retessellated) = sculpt_dyntopo(
            &coarse,
            SculptMode::Draw,
            center,
            3.0,
            0.5,
            Vec3::new(0.0, 1.0, 0.0),
            &settings,
            2,
        )
        .unwrap();
        assert!(retessellated, "coarse box Draw stroke must trigger retessellation");
        assert!(
            sculpted.verts.len() > coarse.verts.len() * 4,
            "retessellated verts {} vs coarse {}",
            sculpted.verts.len(),
            coarse.verts.len()
        );
        let (mn, mx) = bounds(&sculpted);
        // Draw pushes +Y along top normals; overall extent lifts at top.
        assert!(mx.y > 2.0, "Draw must lift the top: max y={}", mx.y);
        assert!(mn.y > -2.6 && mx.x < 2.6 && mn.x > -2.6);

        // D20: Non-dyntopo brushes (e.g. Grab, Mask, Pose) do not retessellate.
        let (grab_out, grab_retess) = sculpt_dyntopo(
            &coarse,
            SculptMode::Grab,
            center,
            3.0,
            0.5,
            Vec3::Y,
            &settings,
            3,
        )
        .unwrap();
        assert!(!grab_retess, "D20: Grab must be excluded from dyntopo retessellation");
        assert_eq!(grab_out.verts.len(), coarse.verts.len());
    }

    #[test]
    fn fine_mesh_skips_retessellation() {
        let fine = make_sphere(1.0, 48, 24, 1);
        let settings = DyntopoSettings {
            max_edge_length: 0.5,
            voxel_size: 0.35,
        };
        let center = Vec3::new(0.0, 1.0, 0.0);
        assert!(!needs_retessellation(&fine, center, 10.0, &settings));
        let out = dyntopo_retessellate(&fine, &settings, 2).unwrap();
        assert_eq!(out.verts.len(), fine.verts.len(), "no-op retessellation returns a clone");

        assert!(dyntopo_retessellate(&PolyMesh::new(), &settings, 1).is_err());
        assert!(dyntopo_retessellate(
            &fine,
            &DyntopoSettings { max_edge_length: 0.0, voxel_size: 0.1 },
            1
        )
        .is_err());
    }

    fn tri_mesh(verts: &[(f64, f64, f64)], faces: &[[usize; 3]]) -> PolyMesh {
        let mut m = PolyMesh::new();
        for &(x, y, z) in verts {
            m.add_vert(Vec3::new(x, y, z));
        }
        for f in faces {
            let sv: smallvec::SmallVec<[usize; 4]> = f.iter().copied().collect();
            m.add_face(sv, 1, None);
        }
        m
    }

    fn with_layers(mut m: PolyMesh) -> PolyMesh {
        let mut named = Vec::new();
        for (fi, f) in m.faces.iter_mut().enumerate() {
            f.uvs = (0..f.verts.len()).map(|c| [fi as f32, c as f32]).collect();
            f.corner_normals = (0..f.verts.len())
                .map(|c| Vec3::new(c as f64, fi as f64, 0.0))
                .collect();
            named.push((0..f.verts.len()).map(|c| [50.0 + c as f32, fi as f32]).collect());
        }
        m.uv_layers.insert("UVMap".to_string(), named);
        m.vertex_normals = m
            .verts
            .iter()
            .enumerate()
            .map(|(i, _)| Vec3::new(i as f64, 0.0, 0.0))
            .collect();
        m.skin_vertices = m
            .verts
            .iter()
            .map(|_| crate::core::mesh::SkinVertex {
                radius: [0.4, 0.4],
                root: false,
            })
            .collect();
        m
    }

    #[test]
    fn split_long_edges_dyntopo_layers_aligned() {
        // Audit residual: split rebuilt faces from stale template clones —
        // corner_normals kept original arity, uv_layers kept the original
        // face count, and midpoint verts had no per-vertex layer rows.
        let mesh = with_layers(tri_mesh(
            &[
                (0.0, 0.0, 0.0),
                (2.0, 0.0, 0.0),
                (2.0, 2.0, 0.0),
                (0.0, 2.0, 0.0),
            ],
            &[[0, 1, 2], [0, 2, 3]],
        ));
        let out = split_long_edges(&mesh, Vec3::new(1.0, 1.0, 0.0), 10.0, 0.5, 7);
        assert!(out.verts.len() > mesh.verts.len(), "edges split");
        assert!(out.faces.len() > mesh.faces.len(), "faces split");
        for f in &out.faces {
            assert_eq!(f.uvs.len(), f.verts.len());
            assert_eq!(
                f.corner_normals.len(),
                f.verts.len(),
                "corner_normals misaligned after split"
            );
        }
        let layers = &out.uv_layers["UVMap"];
        assert_eq!(layers.len(), out.faces.len(), "named uv layer misaligned after split");
        for (l, f) in layers.iter().zip(&out.faces) {
            assert_eq!(l.len(), f.verts.len());
        }
        assert_eq!(out.vertex_normals.len(), out.verts.len());
        assert_eq!(out.skin_vertices.len(), out.verts.len());
    }

    #[test]
    fn collapse_short_edges_dyntopo_layers_aligned() {
        // Audit residual: collapse remapped verts/uvs/colors only —
        // corner_normals went stale, uv_layers kept entries for dropped
        // faces, and per-vertex layers/creases kept pre-compaction indices.
        let mut verts = Vec::new();
        for y in 0..4 {
            for x in 0..4 {
                verts.push((x as f64, y as f64, 0.0));
            }
        }
        verts[5] = (1.9, 1.0, 0.0);
        let mut faces = Vec::new();
        for y in 0..3 {
            for x in 0..3 {
                let a = y * 4 + x;
                let (b, c, d) = (a + 1, a + 5, a + 4);
                faces.push([a, b, c]);
                faces.push([a, c, d]);
            }
        }
        let mut mesh = with_layers(tri_mesh(&verts, &faces));
        mesh.edge_creases.insert((0, 1), 0.5);
        mesh.edge_creases.insert((5, 6), 0.9);
        let out = collapse_short_edges(&mesh, Vec3::new(2.0, 1.0, 0.0), 0.5, 0.2, 7);
        assert_eq!(out.verts.len(), 15);
        for f in &out.faces {
            assert_eq!(f.uvs.len(), f.verts.len());
            assert_eq!(
                f.corner_normals.len(),
                f.verts.len(),
                "corner_normals misaligned after collapse"
            );
        }
        let layers = &out.uv_layers["UVMap"];
        assert_eq!(layers.len(), out.faces.len(), "named uv layer misaligned after collapse");
        for (l, f) in layers.iter().zip(&out.faces) {
            assert_eq!(l.len(), f.verts.len());
        }
        assert_eq!(out.vertex_normals.len(), out.verts.len());
        assert_eq!(out.skin_vertices.len(), out.verts.len());
        assert!(
            out.edge_creases
                .keys()
                .all(|&(a, b)| a < b && b < out.verts.len()),
            "edge crease keys not remapped: {:?}",
            out.edge_creases.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn collapse_short_edge_keeps_endpoint_and_preserves_outside() {
        // 4x4 triangulated grid, spacing 1, with vert (1,1) moved to
        // (1.9, 1, 0): edge to (2,1) is 0.1 long (< 0.2 threshold).
        let mut verts = Vec::new();
        for y in 0..4 {
            for x in 0..4 {
                verts.push((x as f64, y as f64, 0.0));
            }
        }
        verts[5] = (1.9, 1.0, 0.0); // idx 5 == (1,1)
        let mut faces = Vec::new();
        for y in 0..3 {
            for x in 0..3 {
                let a = y * 4 + x;
                let (b, c, d) = (a + 1, a + 5, a + 4);
                faces.push([a, b, c]);
                faces.push([a, c, d]);
            }
        }
        let mesh = tri_mesh(&verts, &faces);
        let out = collapse_short_edges(&mesh, Vec3::new(2.0, 1.0, 0.0), 0.5, 0.2, 7);
        // Kept endpoint is the lower index (5, the moved vert) at its exact
        // position; the (2,1) vert is gone; exactly one vertex removed.
        assert_eq!(out.verts.len(), 15);
        assert!(out.verts.iter().any(|p| *p == Vec3::new(1.9, 1.0, 0.0)));
        assert!(!out.verts.iter().any(|p| *p == Vec3::new(2.0, 1.0, 0.0)));
        // Far corner (outside the region) preserved exactly.
        assert!(out.verts.iter().any(|p| *p == Vec3::ZERO));
        // No face flipped: every normal still points +z.
        for fi in 0..out.faces.len() {
            assert!(out.face_normal(fi).z > 0.0, "face {fi} flipped");
        }
    }

    #[test]
    fn collapse_rejected_when_it_would_flip_a_face() {
        // Short edge 0-1; collapsing 1->0 flips face (1,2,3) because the
        // line through verts 2,3 (x=0.05) separates 0 and 1.
        let mesh = tri_mesh(
            &[(0.0, 0.0, 0.0), (0.1, 0.0, 0.0), (0.05, 1.0, 0.0), (0.05, -1.0, 0.0)],
            &[[0, 1, 2], [1, 0, 3], [1, 2, 3]],
        );
        let out = collapse_short_edges(&mesh, Vec3::new(0.05, 0.0, 0.0), 1.0, 0.2, 7);
        assert_eq!(out.verts.len(), 4, "flip-guarded collapse must not happen");
        assert_eq!(out.faces.len(), 3);
    }

    #[test]
    fn collapse_rejected_on_tetrahedron_duplicate_guard() {
        // Collapsing any tetrahedron edge duplicates the opposite face.
        let mesh = tri_mesh(
            &[(0.0, 0.0, 0.0), (0.1, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0)],
            &[[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
        );
        let out = collapse_short_edges(&mesh, Vec3::new(0.05, 0.0, 0.0), 2.0, 0.2, 7);
        assert_eq!(out.verts.len(), 4);
        assert_eq!(out.faces.len(), 4);
    }

    #[test]
    fn local_retessellation_preserves_geometry_outside_region() {
        let mesh = make_box(4.0, 4.0, 4.0, 1);
        let center = Vec3::new(2.0, 2.0, 0.0); // midpoint of one vertical edge
        let settings = DyntopoSettings { max_edge_length: 0.5, voxel_size: 0.35 };
        let (out, changed) = dyntopo_retessellate_local(&mesh, center, 1.5, &settings, 3).unwrap();
        assert!(changed);
        assert!(out.verts.len() > mesh.verts.len(), "region edge must subdivide");
        // Every edge intersecting the region is now within the detail size.
        assert!(
            longest_edge_intersecting_region(&out, center, 1.5) <= 0.5 + 1e-9,
            "longest intersecting edge {}",
            longest_edge_intersecting_region(&out, center, 1.5)
        );
        // Gate: original corners outside the region keep exact positions, and
        // the bottom face (z=-2, untouched by the sphere) is identical.
        for p in &mesh.verts {
            assert!(out.verts.contains(p), "lost original vert {p:?}");
        }
        let face_loops = |m: &PolyMesh| -> Vec<Vec<Vec3>> {
            m.faces
                .iter()
                .map(|f| f.verts.iter().map(|&i| m.verts[i]).collect())
                .collect()
        };
        let bottom_orig: Vec<Vec3> = mesh.faces[1].verts.iter().map(|&i| mesh.verts[i]).collect();
        assert!(
            face_loops(&out).contains(&bottom_orig),
            "bottom face outside region must be unchanged"
        );
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        // Validation errors carry [CHECK].
        let err = dyntopo_retessellate_local(&mesh, center, 0.0, &settings, 1).unwrap_err();
        assert!(err.contains("[CHECK]"), "{err}");
    }

    #[test]
    fn dyntopo_split_produces_triangles_not_ngons() {
        // 1) Box mesh (quads) retessellated locally: every newly split face is strictly a triangle.
        let box_mesh = make_box(4.0, 4.0, 4.0, 1);
        let center = Vec3::new(2.0, 2.0, 0.0);
        let settings = DyntopoSettings { max_edge_length: 0.5, voxel_size: 0.35 };
        let (out_box, changed) = dyntopo_retessellate_local(&box_mesh, center, 1.5, &settings, 5).unwrap();
        assert!(changed);
        for f in &out_box.faces {
            if f.op_id == 5 {
                assert_eq!(f.verts.len(), 3, "split quad must produce triangles, got {}-gon", f.verts.len());
            }
        }
        let inv_box = crate::invariants::MeshInvariants::compute(&out_box);
        assert!(inv_box.watertight && inv_box.non_manifold_edges == 0, "{inv_box:?}");

        // 2) Triangulated plane (mixed 1, 2, 3 split edges across boundary): zero n-gons produced.
        let mut verts = Vec::new();
        for y in 0..4 {
            for x in 0..4 {
                verts.push((x as f64 * 2.0, y as f64 * 2.0, 0.0));
            }
        }
        let mut faces = Vec::new();
        for y in 0..3 {
            for x in 0..3 {
                let a = y * 4 + x;
                let (b, c, d) = (a + 1, a + 5, a + 4);
                faces.push([a, b, c]);
                faces.push([a, c, d]);
            }
        }
        let tri = tri_mesh(&verts, &faces);
        let (out_tri, changed_tri) =
            dyntopo_retessellate_local(&tri, Vec3::new(3.0, 3.0, 0.0), 2.5, &DyntopoSettings { max_edge_length: 0.75, voxel_size: 0.5 }, 9).unwrap();
        assert!(changed_tri);
        assert!(out_tri.faces.len() > tri.faces.len());
        assert!(out_tri.faces.iter().all(|f| f.verts.len() == 3), "every triangle split must remain strictly triangular");
    }

    #[test]
    fn dyntopo_preserves_and_interpolates_uvs_and_colors() {
        let mut cube = make_box(4.0, 4.0, 4.0, 1);
        crate::core::uv::cube_project_ex(&mut cube, 1.0, None, 0.0, false).unwrap();
        for f in &mut cube.faces {
            f.colors = vec![[0.2, 0.6, 0.9, 1.0]; f.verts.len()];
        }
        let settings = DyntopoSettings { max_edge_length: 0.6, voxel_size: 0.4 };
        let (out, changed) = dyntopo_retessellate_local(&cube, Vec3::new(2.0, 2.0, 0.0), 1.6, &settings, 11).unwrap();
        assert!(changed);
        assert!(
            out.faces.iter().all(|f| f.uvs.len() == f.verts.len() && f.colors.len() == f.verts.len()),
            "dyntopo split/collapse must retain matching per-corner UVs and vertex colors"
        );
    }

    #[test]
    fn geo05_global_voxel_retessellate_transfers_uvs_and_colors() {
        // GEO-05: the legacy global voxel path now carries UVs/colors
        // through by nearest-source-vertex transfer instead of dropping them.
        let mut cube = make_box(4.0, 4.0, 4.0, 1);
        crate::core::uv::cube_project_ex(&mut cube, 1.0, None, 0.0, false).unwrap();
        for f in &mut cube.faces {
            f.colors = vec![[0.2, 0.6, 0.9, 1.0]; f.verts.len()];
        }
        cube.skin_vertices = vec![
            crate::mesh::SkinVertex {
                radius: [0.1, 0.2],
                root: false,
            };
            cube.verts.len()
        ];
        let settings = DyntopoSettings { max_edge_length: 0.6, voxel_size: 0.4 };
        let out = dyntopo_retessellate(&cube, &settings, 11).unwrap();
        assert!(!out.faces.is_empty());
        assert!(
            out.faces.iter().all(|f| f.uvs.len() == f.verts.len() && f.colors.len() == f.verts.len()),
            "global voxel path must transfer per-corner UVs/colors (GEO-05)"
        );
        assert!(
            out.faces.iter().flat_map(|f| &f.colors).all(|c| *c == [0.2, 0.6, 0.9, 1.0]),
            "transferred colors must equal the constant source color"
        );
        assert_eq!(
            out.skin_vertices.len(),
            out.verts.len(),
            "skin layer must be transferred aligned with remeshed verts"
        );
        assert!(
            out.skin_vertices.iter().all(|s| *s == crate::mesh::SkinVertex { radius: [0.1, 0.2], root: false }),
            "transferred skin entries must equal the constant source entry"
        );
    }

    #[test]
    fn dyntopo_concave_ngon_earclip_and_degenerate_collapse() {
        // D10: L-shaped concave hexagon must triangulate inside the concavity
        // without creating a centroid vertex outside the polygon.
        let mut concave = PolyMesh::new();
        for p in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(4.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(1.0, 4.0, 0.0),
            Vec3::new(0.0, 4.0, 0.0),
        ] {
            concave.add_vert(p);
        }
        concave.add_face(vec![0, 1, 2, 3, 4, 5], 1, None);
        let out = split_long_edges(&concave, Vec3::new(2.0, 0.0, 0.0), 1.5, 1.5, 42);
        assert!(out.faces.iter().all(|f| f.verts.len() == 3));
        let total_area: f64 = (0..out.faces.len()).map(|fi| out.face_area(fi)).sum();
        assert!((total_area - 7.0).abs() < 1e-6, "concave L area must stay 7.0, got {total_area}");
        // No vertex may lie strictly in the empty top-right quadrant (x>1.01 && y>1.01).
        assert!(out.verts.iter().all(|v| !(v.x > 1.01 && v.y > 1.01)));
    }
}
