//! Mesh-wide spatial barycentric and corner-exact attribute transfer (`PolyMesh` extension,
//! audits A16 / D4 / D11 / E16 / F20 / F21).
//!
//! Provides two canonical pathways so rebuild ops (Boolean, Subsurf, Remesh, Dyntopo, Trim,
//! Join, Extrude, Inset, Knife) never reinvent attribute copying:
//! - [`PolyMesh::copy_face_corner_data`]: exact face-corner copying for local topology splits.
//! - [`PolyMesh::transfer_attributes_nearest_barycentric`]: spatially accelerated closest-triangle
//!   barycentric interpolation across rebuilt topologies for all per-vertex, per-edge, per-face,
//!   and per-corner channels (`uvs`, `colors`, `uv_layers`, `named_attributes`, `sculpt_mask`,
//!   `vertex_creases`, `sharp_faces`, `sharp_edges`, `uv_seams`, `edge_creases`).

use crate::core::model::attributes::{
    mesh_edge_list, AttributeDomain, AttributeStorage, NamedAttribute,
};
use crate::core::model::mesh::{edge_key, PolyMesh};
use crate::math::{Aabb, Vec3};
use std::collections::HashMap;

struct SrcTri {
    src_fi: usize,
    corners: [usize; 3],
    verts: [usize; 3],
    pts: [Vec3; 3],
    bounds: Aabb,
}

struct TriGrid {
    tris: Vec<SrcTri>,
    face_tris: Vec<Vec<usize>>,
    min: Vec3,
    inv_cell: Vec3,
    dims: [usize; 3],
    cells: HashMap<(i32, i32, i32), Vec<usize>>,
}

impl TriGrid {
    fn build(src: &PolyMesh) -> Option<Self> {
        let mut tris = Vec::new();
        let mut face_tris = vec![Vec::new(); src.faces.len()];
        let mut bounds = Aabb::empty();
        for fi in 0..src.faces.len() {
            let fv = &src.faces[fi].verts;
            for [ca, cb, cc] in src.triangulate_face_corners(fi) {
                let va = fv[ca];
                let vb = fv[cb];
                let vc = fv[cc];
                let pa = src.verts[va];
                let pb = src.verts[vb];
                let pc = src.verts[vc];
                let mut tb = Aabb::empty();
                tb.include(pa);
                tb.include(pb);
                tb.include(pc);
                bounds.include(pa);
                bounds.include(pb);
                bounds.include(pc);
                let ti = tris.len();
                face_tris[fi].push(ti);
                tris.push(SrcTri {
                    src_fi: fi,
                    corners: [ca, cb, cc],
                    verts: [va, vb, vc],
                    pts: [pa, pb, pc],
                    bounds: tb,
                });
            }
        }
        if tris.is_empty() {
            return None;
        }
        let extent = bounds.max - bounds.min;
        let max_ext = extent.x.max(extent.y).max(extent.z).max(1e-6);
        let n = (tris.len() as f64).cbrt().clamp(4.0, 24.0).round() as usize;
        let cell_size = (max_ext / n as f64).max(1e-6);
        let inv = 1.0 / cell_size;
        let dims = [
            ((extent.x * inv).ceil() as usize).clamp(1, 32),
            ((extent.y * inv).ceil() as usize).clamp(1, 32),
            ((extent.z * inv).ceil() as usize).clamp(1, 32),
        ];
        let min = bounds.min;
        let inv_cell = Vec3::new(inv, inv, inv);
        let mut cells: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
        for (ti, tri) in tris.iter().enumerate() {
            let lo = cell_coord(tri.bounds.min, min, inv_cell);
            let hi = cell_coord(tri.bounds.max, min, inv_cell);
            for ix in lo.0..=hi.0 {
                for iy in lo.1..=hi.1 {
                    for iz in lo.2..=hi.2 {
                        cells.entry((ix, iy, iz)).or_default().push(ti);
                    }
                }
            }
        }
        Some(Self {
            tris,
            face_tris,
            min,
            inv_cell,
            dims,
            cells,
        })
    }

    fn closest_for_face(&self, src_fi: usize, p: Vec3) -> (usize, [f64; 3], f64) {
        if let Some(ft) = self.face_tris.get(src_fi) {
            if !ft.is_empty() {
                let mut best_ti = ft[0];
                let mut best_w = [1.0, 0.0, 0.0];
                let mut best_d2 = f64::INFINITY;
                for &ti in ft {
                    let t = &self.tris[ti];
                    let (w, d2) = closest_point_tri_barycentric(p, t.pts[0], t.pts[1], t.pts[2]);
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_ti = ti;
                        best_w = w;
                    }
                }
                if best_d2 < f64::INFINITY {
                    return (best_ti, best_w, best_d2);
                }
            }
        }
        self.closest(p)
    }

    fn closest(&self, p: Vec3) -> (usize, [f64; 3], f64) {
        let base = cell_coord(p, self.min, self.inv_cell);
        let cx = base.0.clamp(0, self.dims[0] as i32 - 1);
        let cy = base.1.clamp(0, self.dims[1] as i32 - 1);
        let cz = base.2.clamp(0, self.dims[2] as i32 - 1);

        let mut best_ti = 0usize;
        let mut best_w = [1.0, 0.0, 0.0];
        let mut best_d2 = f64::INFINITY;

        // Expand rings until a hit or max grid span, then fall back to exact linear scan if empty.
        let max_r = self.dims[0].max(self.dims[1]).max(self.dims[2]).min(4) as i32;
        for r in 0..=max_r {
            for ix in (cx - r)..=(cx + r) {
                for iy in (cy - r)..=(cy + r) {
                    for iz in (cz - r)..=(cz + r) {
                        if r > 0 && (ix - cx).abs() < r && (iy - cy).abs() < r && (iz - cz).abs() < r {
                            continue;
                        }
                        if let Some(bucket) = self.cells.get(&(ix, iy, iz)) {
                            for &ti in bucket {
                                let t = &self.tris[ti];
                                let (w, d2) = closest_point_tri_barycentric(p, t.pts[0], t.pts[1], t.pts[2]);
                                if d2 < best_d2 {
                                    best_d2 = d2;
                                    best_ti = ti;
                                    best_w = w;
                                }
                            }
                        }
                    }
                }
            }
            if best_d2 < f64::INFINITY && r >= 1 {
                return (best_ti, best_w, best_d2);
            }
        }
        if best_d2 == f64::INFINITY {
            for (ti, t) in self.tris.iter().enumerate() {
                let (w, d2) = closest_point_tri_barycentric(p, t.pts[0], t.pts[1], t.pts[2]);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_ti = ti;
                    best_w = w;
                }
            }
        }
        (best_ti, best_w, best_d2)
    }
}

#[inline]
fn cell_coord(p: Vec3, min: Vec3, inv_cell: Vec3) -> (i32, i32, i32) {
    (
        ((p.x - min.x) * inv_cell.x).floor() as i32,
        ((p.y - min.y) * inv_cell.y).floor() as i32,
        ((p.z - min.z) * inv_cell.z).floor() as i32,
    )
}

/// Real-Time Collision Detection (Christer Ericson) closest point & barycentric coords on `(a, b, c)`.
pub(crate) fn closest_point_tri_barycentric(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> ([f64; 3], f64) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return ([1.0, 0.0, 0.0], (p - a).len_sq());
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return ([0.0, 1.0, 0.0], (p - b).len_sq());
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1e-30);
        let q = a + ab * v;
        return ([1.0 - v, v, 0.0], (p - q).len_sq());
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return ([0.0, 0.0, 1.0], (p - c).len_sq());
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1e-30);
        let q = a + ac * w;
        return ([1.0 - w, 0.0, w], (p - q).len_sq());
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-30);
        let q = b + (c - b) * w;
        return ([0.0, 1.0 - w, w], (p - q).len_sq());
    }

    let denom = 1.0 / (va + vb + vc).max(1e-30);
    let v = vb * denom;
    let w = vc * denom;
    let u = 1.0 - v - w;
    let q = a * u + b * v + c * w;
    ([u, v, w], (p - q).len_sq())
}

fn lerp_uv3(a: [f32; 2], b: [f32; 2], c: [f32; 2], w: [f64; 3]) -> [f32; 2] {
    [
        (a[0] as f64 * w[0] + b[0] as f64 * w[1] + c[0] as f64 * w[2]) as f32,
        (a[1] as f64 * w[0] + b[1] as f64 * w[1] + c[1] as f64 * w[2]) as f32,
    ]
}

fn lerp_col3(a: [f32; 4], b: [f32; 4], c: [f32; 4], w: [f64; 3]) -> [f32; 4] {
    [
        (a[0] as f64 * w[0] + b[0] as f64 * w[1] + c[0] as f64 * w[2]) as f32,
        (a[1] as f64 * w[0] + b[1] as f64 * w[1] + c[1] as f64 * w[2]) as f32,
        (a[2] as f64 * w[0] + b[2] as f64 * w[1] + c[2] as f64 * w[2]) as f32,
        (a[3] as f64 * w[0] + b[3] as f64 * w[1] + c[3] as f64 * w[2]) as f32,
    ]
}

fn lerp_normal3(a: Vec3, b: Vec3, c: Vec3, w: [f64; 3], fallback: Vec3) -> Vec3 {
    let n = a * w[0] + b * w[1] + c * w[2];
    if n.len_sq() > 1e-18 && n.is_finite() {
        n.normalized()
    } else if fallback.len_sq() > 1e-18 && fallback.is_finite() {
        fallback.normalized()
    } else {
        Vec3::Y
    }
}

/// Returns `true` when `mesh` carries any vertex, edge, generic, or (optionally)
/// face/corner attribute channels beyond bare positions/materials.
pub(crate) fn mesh_has_transferable_attrs(mesh: &PolyMesh, check_face_corner: bool) -> bool {
    let has_vert_edge_named = mesh.sculpt_mask.len() == mesh.verts.len()
        || !mesh.skin_vertices.is_empty()
        || !mesh.vertex_creases.is_empty()
        || !mesh.sharp_edges.is_empty()
        || !mesh.uv_seams.is_empty()
        || !mesh.edge_creases.is_empty()
        || !mesh.named_attributes.is_empty();
    if has_vert_edge_named {
        return true;
    }
    if !check_face_corner {
        return false;
    }
    mesh.active_uv_layer.is_some()
        || !mesh.uv_layers.is_empty()
        || mesh.active_color_layer.is_some()
        || !mesh.color_layers.is_empty()
        || !mesh.sharp_faces.is_empty()
        || mesh.faces.iter().any(|f| {
            f.uvs.len() == f.verts.len()
                || f.colors.len() == f.verts.len()
                || f.corner_normals.len() == f.verts.len()
                || f.face_set != 0
        })
}

/// Concatenate non-empty operands into one attribute lookup source when transferring
/// attributes after CSG operations.
pub(crate) fn combine_attribute_sources(sources: &[&PolyMesh]) -> PolyMesh {
    let mut combined = PolyMesh::new();
    for &src in sources {
        if !src.verts.is_empty() && !src.faces.is_empty() {
            combined.append_mesh(src);
        }
    }
    combined
}

fn dist_sq_point_segment(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b - a;
    let l2 = ab.len_sq();
    if l2 <= 1e-24 {
        return (p - a).len_sq();
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    (p - (a + ab * t)).len_sq()
}

impl PolyMesh {
    /// Copies per-face metadata and per-corner data (`uvs`, `colors`, `corner_normals`, `uv_layers`)
    /// from `src.faces[src_fi]` using caller-provided corner indices `src_corners` aligned with
    /// `dst.faces[dst_fi].verts`.
    pub fn copy_face_corner_data(
        src: &PolyMesh,
        src_fi: usize,
        src_corners: &[usize],
        dst: &mut PolyMesh,
        dst_fi: usize,
    ) {
        let Some(sf) = src.faces.get(src_fi) else {
            return;
        };
        let Some(df) = dst.faces.get_mut(dst_fi) else {
            return;
        };
        let s_len = sf.verts.len();
        df.mat_id = sf.mat_id;
        df.face_set = sf.face_set;
        if sf.uvs.len() == s_len {
            df.uvs = src_corners.iter().map(|&c| sf.uvs[c]).collect();
        }
        if sf.colors.len() == s_len {
            df.colors = src_corners.iter().map(|&c| sf.colors[c]).collect();
        }
        if sf.corner_normals.len() == s_len {
            df.corner_normals = src_corners.iter().map(|&c| sf.corner_normals[c]).collect();
        }
        if src.sharp_faces.contains(&src_fi) {
            dst.sharp_faces.insert(dst_fi);
        }
        let dst_faces_len = dst.faces.len();
        for (layer_name, src_rows) in &src.uv_layers {
            let dst_rows = dst
                .uv_layers
                .entry(layer_name.clone())
                .or_insert_with(|| vec![Vec::new(); dst_faces_len]);
            if dst_rows.len() < dst_faces_len {
                dst_rows.resize_with(dst_faces_len, Vec::new);
            }
            if let Some(srow) = src_rows.get(src_fi) {
                if srow.len() == s_len {
                    dst_rows[dst_fi] = src_corners.iter().map(|&c| srow[c]).collect();
                }
            }
        }
        for (layer_name, src_rows) in &src.color_layers {
            let dst_rows = dst
                .color_layers
                .entry(layer_name.clone())
                .or_insert_with(|| vec![Vec::new(); dst_faces_len]);
            if dst_rows.len() < dst_faces_len {
                dst_rows.resize_with(dst_faces_len, Vec::new);
            }
            if let Some(srow) = src_rows.get(src_fi) {
                if srow.len() == s_len {
                    dst_rows[dst_fi] = src_corners.iter().map(|&c| srow[c]).collect();
                }
            }
        }
    }

    /// Transfers all mesh attribute domains from `src` onto `self` by closest-point barycentric
    /// projection onto `src`'s surface. Intended for topology-rebuilding passes (Remesh, Boolean,
    /// Dyntopo, Subsurf fallback, Trim).
    pub fn transfer_attributes_nearest_barycentric(&mut self, src: &PolyMesh) {
        self.transfer_attributes_with_policy(src, true, true);
    }

    /// Policy-controlled attribute transfer:
    /// - `transfer_materials`: overwrite `mat_id` & seed empty `materials`
    /// - `transfer_face_corner`: transfer `uvs`, `uv_layers`, `colors`, `corner_normals`,
    ///   `sharp_faces`, `face_set`, and `active_uv_layer`.
    pub(crate) fn transfer_attributes_with_policy(
        &mut self,
        src: &PolyMesh,
        transfer_materials: bool,
        transfer_face_corner: bool,
    ) {
        if self.verts.is_empty() || src.verts.is_empty() {
            return;
        }
        if transfer_materials && self.materials.is_empty() && !src.materials.is_empty() {
            self.materials = src.materials.clone();
        }
        if transfer_face_corner && self.active_uv_layer.is_none() && src.active_uv_layer.is_some() {
            self.active_uv_layer = src.active_uv_layer.clone();
        }
        let Some(grid) = TriGrid::build(src) else {
            return;
        };

        // 1. Per-vertex continuous sample (points + mask + vertex creases + Point named attrs).
        let mut vert_hits: Vec<(usize, [f64; 3])> = Vec::with_capacity(self.verts.len());
        for &p in &self.verts {
            let (ti, w, _) = grid.closest(p);
            vert_hits.push((ti, w));
        }

        if src.sculpt_mask.len() == src.verts.len() {
            self.sculpt_mask = vert_hits
                .iter()
                .map(|&(ti, w)| {
                    let vs = grid.tris[ti].verts;
                    let m = src.sculpt_mask[vs[0]] as f64 * w[0]
                        + src.sculpt_mask[vs[1]] as f64 * w[1]
                        + src.sculpt_mask[vs[2]] as f64 * w[2];
                    (m as f32).clamp(0.0, 1.0)
                })
                .collect();
        }
        if !src.vertex_creases.is_empty() {
            self.vertex_creases.clear();
            for (vi, &(ti, w)) in vert_hits.iter().enumerate() {
                let vs = grid.tris[ti].verts;
                let c = src.vertex_crease(vs[0]) as f64 * w[0]
                    + src.vertex_crease(vs[1]) as f64 * w[1]
                    + src.vertex_crease(vs[2]) as f64 * w[2];
                if c > 1e-4 {
                    self.set_vertex_crease(vi, c as f32);
                }
            }
        }
        if src.skin_vertices.len() == src.verts.len() && !src.skin_vertices.is_empty() {
            self.skin_vertices = vert_hits
                .iter()
                .map(|&(ti, w)| {
                    let vs = grid.tris[ti].verts;
                    let s0 = &src.skin_vertices[vs[0]];
                    let s1 = &src.skin_vertices[vs[1]];
                    let s2 = &src.skin_vertices[vs[2]];
                    let dom = if w[0] >= w[1] && w[0] >= w[2] {
                        0
                    } else if w[1] >= w[2] {
                        1
                    } else {
                        2
                    };
                    crate::core::mesh::SkinVertex {
                        radius: [
                            (s0.radius[0] as f64 * w[0] + s1.radius[0] as f64 * w[1] + s2.radius[0] as f64 * w[2]) as f32,
                            (s0.radius[1] as f64 * w[0] + s1.radius[1] as f64 * w[1] + s2.radius[1] as f64 * w[2]) as f32,
                        ],
                        root: src.skin_vertices[vs[dom]].root,
                    }
                })
                .collect();
        }

        // 2. Per-face and per-corner projection (seam-safe via closest triangle inside hit face).
        let src_has_uv = src.faces.iter().any(|f| f.uvs.len() == f.verts.len());
        let src_has_col = src.faces.iter().any(|f| f.colors.len() == f.verts.len());
        let src_has_cn = src
            .faces
            .iter()
            .any(|f| f.corner_normals.len() == f.verts.len());
        let layer_names: Vec<String> = src.uv_layers.keys().cloned().collect();
        let mut out_layers: Vec<Vec<Vec<[f32; 2]>>> = layer_names
            .iter()
            .map(|_| Vec::with_capacity(self.faces.len()))
            .collect();
        let col_layer_names: Vec<String> = src.color_layers.keys().cloned().collect();
        let mut out_col_layers: Vec<Vec<Vec<[f32; 4]>>> = col_layer_names
            .iter()
            .map(|_| Vec::with_capacity(self.faces.len()))
            .collect();
        let mut face_hits: Vec<(usize, usize)> = Vec::with_capacity(self.faces.len());
        let mut corner_src_hits: Vec<(usize, [f64; 3])> = Vec::new();

        for fi in 0..self.faces.len() {
            let cent = self.face_centroid(fi);
            let f_norm = self.face_normal(fi);
            let (f_ti, _, _) = grid.closest(cent);
            let src_fi = grid.tris[f_ti].src_fi;
            face_hits.push((src_fi, f_ti));

            let sf = &src.faces[src_fi];
            let face_verts: Vec<usize> = self.faces[fi].verts.iter().copied().collect();
            let k = face_verts.len();
            if transfer_materials {
                self.faces[fi].mat_id = sf.mat_id;
            }
            if transfer_face_corner {
                if self.faces[fi].face_set == 0 {
                    self.faces[fi].face_set = sf.face_set;
                }
                if src.sharp_faces.contains(&src_fi) {
                    self.sharp_faces.insert(fi);
                }
            }

            let mut f_uvs = if transfer_face_corner && src_has_uv {
                Vec::with_capacity(k)
            } else {
                Vec::new()
            };
            let mut f_cols = if transfer_face_corner && src_has_col {
                Vec::with_capacity(k)
            } else {
                Vec::new()
            };
            let mut f_cns = if transfer_face_corner && src_has_cn {
                Vec::with_capacity(k)
            } else {
                Vec::new()
            };
            let mut f_layer_rows: Vec<Vec<[f32; 2]>> = if transfer_face_corner {
                layer_names
                    .iter()
                    .map(|_| Vec::with_capacity(k))
                    .collect()
            } else {
                Vec::new()
            };
            let mut f_col_layer_rows: Vec<Vec<[f32; 4]>> = if transfer_face_corner {
                col_layer_names
                    .iter()
                    .map(|_| Vec::with_capacity(k))
                    .collect()
            } else {
                Vec::new()
            };

            let src_norm = src.face_normal(src_fi);
            let align_sign = if f_norm.dot(src_norm) < 0.0 { -1.0 } else { 1.0 };

            for &vi in &face_verts {
                let (ti, w, _) = grid.closest_for_face(src_fi, self.verts[vi]);
                corner_src_hits.push((ti, w));
                if transfer_face_corner {
                    let tri = &grid.tris[ti];
                    let hit_face = &src.faces[tri.src_fi];
                    if src_has_uv {
                        if hit_face.uvs.len() == hit_face.verts.len() {
                            f_uvs.push(lerp_uv3(
                                hit_face.uvs[tri.corners[0]],
                                hit_face.uvs[tri.corners[1]],
                                hit_face.uvs[tri.corners[2]],
                                w,
                            ));
                        } else {
                            f_uvs.push([0.0, 0.0]);
                        }
                    }
                    if src_has_col {
                        if hit_face.colors.len() == hit_face.verts.len() {
                            f_cols.push(lerp_col3(
                                hit_face.colors[tri.corners[0]],
                                hit_face.colors[tri.corners[1]],
                                hit_face.colors[tri.corners[2]],
                                w,
                            ));
                        } else {
                            f_cols.push([1.0, 1.0, 1.0, 1.0]);
                        }
                    }
                    if src_has_cn {
                        if hit_face.corner_normals.len() == hit_face.verts.len() {
                            let cn = lerp_normal3(
                                hit_face.corner_normals[tri.corners[0]],
                                hit_face.corner_normals[tri.corners[1]],
                                hit_face.corner_normals[tri.corners[2]],
                                w,
                                src_norm,
                            );
                            f_cns.push(cn * align_sign);
                        } else {
                            f_cns.push(f_norm);
                        }
                    }
                    for (li, lname) in layer_names.iter().enumerate() {
                        if let Some(row) = src.uv_layers.get(lname).and_then(|l| l.get(tri.src_fi))
                        {
                            if row.len() == hit_face.verts.len() {
                                f_layer_rows[li].push(lerp_uv3(
                                    row[tri.corners[0]],
                                    row[tri.corners[1]],
                                    row[tri.corners[2]],
                                    w,
                                ));
                            } else {
                                f_layer_rows[li].push([0.0, 0.0]);
                            }
                        } else {
                            f_layer_rows[li].push([0.0, 0.0]);
                        }
                    }
                    for (li, lname) in col_layer_names.iter().enumerate() {
                        if let Some(row) = src.color_layers.get(lname).and_then(|l| l.get(tri.src_fi))
                        {
                            if row.len() == hit_face.verts.len() {
                                f_col_layer_rows[li].push(lerp_col3(
                                    row[tri.corners[0]],
                                    row[tri.corners[1]],
                                    row[tri.corners[2]],
                                    w,
                                ));
                            } else {
                                f_col_layer_rows[li].push([1.0, 1.0, 1.0, 1.0]);
                            }
                        } else {
                            f_col_layer_rows[li].push([1.0, 1.0, 1.0, 1.0]);
                        }
                    }
                }
            }
            if transfer_face_corner {
                if src_has_uv {
                    self.faces[fi].uvs = f_uvs;
                }
                if src_has_col {
                    self.faces[fi].colors = f_cols;
                }
                if src_has_cn {
                    self.faces[fi].corner_normals = f_cns;
                }
                for (li, row) in f_layer_rows.into_iter().enumerate() {
                    out_layers[li].push(row);
                }
                for (li, row) in f_col_layer_rows.into_iter().enumerate() {
                    out_col_layers[li].push(row);
                }
            }
        }
        if transfer_face_corner {
            for (li, lname) in layer_names.into_iter().enumerate() {
                self.uv_layers.insert(lname, out_layers[li].clone());
            }
            for (li, lname) in col_layer_names.into_iter().enumerate() {
                self.color_layers.insert(lname, out_col_layers[li].clone());
            }
            if self.active_color_layer.is_none() {
                self.active_color_layer = src.active_color_layer.clone();
            }
        }

        // 3. Edge marks (`sharp_edges`, `uv_seams`, `edge_creases`) by midpoint/endpoint proximity.
        if !src.sharp_edges.is_empty() || !src.uv_seams.is_empty() || !src.edge_creases.is_empty() {
            let mut src_edges: Vec<((usize, usize), Vec3, Vec3)> = Vec::new();
            let mut mark_set: Vec<(usize, usize)> = src
                .sharp_edges
                .iter()
                .chain(src.uv_seams.iter())
                .chain(src.edge_creases.keys())
                .copied()
                .collect();
            mark_set.sort_unstable();
            mark_set.dedup();
            let mut mean_len = 0.0;
            for (a, b) in mark_set {
                if a < src.verts.len() && b < src.verts.len() {
                    let pa = src.verts[a];
                    let pb = src.verts[b];
                    mean_len += (pb - pa).len();
                    src_edges.push((edge_key(a, b), pa, pb));
                }
            }
            if !src_edges.is_empty() {
                let tol = ((mean_len / src_edges.len() as f64) * 0.02).clamp(1e-5, 1e-2);
                let tol2 = tol * tol;
                for (ea, eb) in mesh_edge_list(self) {
                    let pa = self.verts[ea];
                    let pb = self.verts[eb];
                    let mid = (pa + pb) * 0.5;
                    let mut best: Option<((usize, usize), f64)> = None;
                    for &(ek, sa, sb) in &src_edges {
                        let d2 = dist_sq_point_segment(mid, sa, sb)
                            .max(dist_sq_point_segment(pa, sa, sb))
                            .max(dist_sq_point_segment(pb, sa, sb));
                        if d2 <= tol2 && best.map_or(true, |(_, bd)| d2 < bd) {
                            best = Some((ek, d2));
                        }
                    }
                    if let Some((ek, _)) = best {
                        if src.sharp_edges.contains(&ek) {
                            self.sharp_edges.insert(edge_key(ea, eb));
                        }
                        if src.uv_seams.contains(&ek) {
                            self.uv_seams.insert(edge_key(ea, eb));
                        }
                        if let Some(&w) = src.edge_creases.get(&ek) {
                            self.set_edge_crease(ea, eb, w);
                        }
                    }
                }
            }
        }

        // 4. Generic NamedAttributes (Point, Face, FaceCorner).
        if !src.named_attributes.is_empty() {
            // Prefix corner offsets on `src` so we can map `(src_fi, corner)` -> flat index.
            let mut src_corner_offsets = Vec::with_capacity(src.faces.len());
            let mut acc = 0usize;
            for sf in &src.faces {
                src_corner_offsets.push(acc);
                acc += sf.verts.len();
            }
            let mut pending: Vec<NamedAttribute> = Vec::new();
            for (name, sattr) in src.named_attributes.iter() {
                if let AttributeStorage::Single(_) = &sattr.storage {
                    pending.push(sattr.clone());
                    continue;
                }
                match sattr.domain {
                    AttributeDomain::Point => {
                        let mut out_s = sattr.storage.empty_like();
                        for &(ti, w) in &vert_hits {
                            out_s.push_barycentric_from(&sattr.storage, grid.tris[ti].verts, w);
                        }
                        pending.push(NamedAttribute::new(name.clone(), AttributeDomain::Point, out_s));
                    }
                    AttributeDomain::Face => {
                        let old_idx: Vec<usize> = face_hits.iter().map(|&(sfi, _)| sfi).collect();
                        let out_s = sattr.storage.reindex(&old_idx);
                        pending.push(NamedAttribute::new(name.clone(), AttributeDomain::Face, out_s));
                    }
                    AttributeDomain::FaceCorner => {
                        let mut out_s = sattr.storage.empty_like();
                        for &(ti, w) in &corner_src_hits {
                            let tri = &grid.tris[ti];
                            let base = src_corner_offsets[tri.src_fi];
                            let c_idx = [
                                base + tri.corners[0],
                                base + tri.corners[1],
                                base + tri.corners[2],
                            ];
                            out_s.push_barycentric_from(&sattr.storage, c_idx, w);
                        }
                        pending.push(NamedAttribute::new(
                            name.clone(),
                            AttributeDomain::FaceCorner,
                            out_s,
                        ));
                    }
                    AttributeDomain::Edge | AttributeDomain::Instance | AttributeDomain::Curve | AttributeDomain::Layer => {}
                }
            }
            for attr in pending {
                let _ = self.set_named_attribute(attr);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::attributes::AttributeStorage;
    use crate::core::model::primitives::make_box;

    #[test]
    fn barycentric_transfer_preserves_uvs_colors_masks_and_named_attrs() {
        let mut src = make_box(2.0, 2.0, 2.0, 1);
        for (fi, f) in src.faces.iter_mut().enumerate() {
            f.uvs = (0..f.verts.len()).map(|c| [c as f32 * 0.25, fi as f32 * 0.1]).collect();
            f.colors = (0..f.verts.len()).map(|c| [c as f32 * 0.2, 0.5, 0.25, 1.0]).collect();
            f.face_set = (fi as u32) + 1;
        }
        let rows: Vec<Vec<[f32; 2]>> = src
            .faces
            .iter()
            .map(|f| (0..f.verts.len()).map(|c| [0.1 + c as f32 * 0.2, 0.9]).collect())
            .collect();
        src.uv_layers.insert("DetailUV".to_string(), rows);
        src.active_uv_layer = Some("DetailUV".to_string());
        src.sculpt_mask = (0..src.verts.len()).map(|i| i as f32 / 8.0).collect();
        src.set_vertex_crease(0, 0.65);
        src.mark_sharp_faces(&[1]);
        src.mark_sharp_edges(&[(0, 1)]);
        src.mark_uv_seams(&[(0, 1)]);
        src.set_edge_crease(0, 1, 0.8);
        let p_vals: Vec<f64> = src.verts.iter().map(|v| v.z + 3.0).collect();
        src.set_named_attribute(NamedAttribute::new(
            "height_z",
            AttributeDomain::Point,
            AttributeStorage::Float(p_vals),
        ))
        .unwrap();

        let mut dst = src.triangulated();
        // Clear destination attributes so transfer must genuinely populate them from `src`.
        for f in &mut dst.faces {
            f.uvs.clear();
            f.colors.clear();
            f.face_set = 0;
        }
        dst.uv_layers.clear();
        dst.sculpt_mask.clear();
        dst.vertex_creases.clear();
        dst.sharp_faces.clear();
        dst.sharp_edges.clear();
        dst.uv_seams.clear();
        dst.edge_creases.clear();
        dst.named_attributes.clear();

        dst.transfer_attributes_nearest_barycentric(&src);

        assert_eq!(dst.sculpt_mask.len(), dst.verts.len());
        assert!((dst.vertex_crease(0) - 0.65).abs() < 1e-4);
        assert!(dst.is_sharp_edge(0, 1));
        assert!(dst.is_uv_seam(0, 1));
        assert!((dst.edge_crease(0, 1) - 0.8).abs() < 1e-4);
        assert!(dst.faces.iter().all(|f| f.uvs.len() == 3 && f.colors.len() == 3 && f.face_set > 0));
        assert!(dst.uv_layers.get("DetailUV").is_some_and(|l| l.len() == dst.faces.len()));
        assert!(!dst.sharp_faces.is_empty());
        let attr = dst.named_attributes.get("height_z").unwrap();
        if let AttributeStorage::Float(vals) = &attr.storage {
            for (i, &val) in vals.iter().enumerate() {
                assert!((val - (dst.verts[i].z + 3.0)).abs() < 1e-6);
            }
        } else {
            panic!("expected Float height_z");
        }
    }
}
