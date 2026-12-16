//! Mesh operator: subsurf (`geometry::core::model::ops::subsurf`, parity G41 split).

use super::*;
use super::bevel::*;

/// Exact Catmull-Clark subdivision (`levels` iterations) on closed manifold polyhedral meshes.
pub fn subsurf_catmull_clark(mesh: &PolyMesh, levels: usize, op_id: u32) -> PolyMesh {
    subsurf_catmull_clark_ex(mesh, levels, None, false, op_id)
}

/// Simple / linear midpoint subdivision (`levels` iterations): splits faces/edges while
/// keeping original vertices unsmoothed (matches Blender `Subdivide Mesh` / Simple subsurf).
pub fn subdivide_mesh_linear(mesh: &PolyMesh, levels: usize, op_id: u32) -> PolyMesh {
    let mut curr = sanitize_subsurf_input(mesh);
    let mut sharpness = BTreeMap::new();
    for _ in 0..levels.min(6) {
        if curr.faces.len().saturating_mul(4) > 2_000_000 {
            break;
        }
        curr = catmull_clark_step(&curr, None, &mut sharpness, true, op_id);
    }
    curr
}

/// Crease-aware Catmull-Clark subdivision: when `crease_deg` is `Some(deg)` (e.g. `Some(55.0)`),
/// edges with dihedral angle >= `deg` act as sharp Hoppe/DeRose semi-sharp creases (preventing
/// rim/dimension shrinkage on bowls, housings, and mechanical solids). Per-edge weights stored
/// in `PolyMesh::edge_creases` (`0.0..=1.0`) are also respected and propagated cleanly.
pub fn subsurf_catmull_clark_creased(
    mesh: &PolyMesh,
    levels: usize,
    crease_deg: Option<f64>,
    op_id: u32,
) -> PolyMesh {
    subsurf_catmull_clark_ex(mesh, levels, crease_deg, false, op_id)
}

/// Drop faces that would panic the step kernel (out-of-range vertex
/// indices or fewer than 3 corners), keeping named-layer rows aligned
/// when present (audit C11). Valid meshes are returned unchanged.
fn sanitize_subsurf_input(mesh: &PolyMesh) -> PolyMesh {
    let keep: Vec<bool> = mesh
        .faces
        .iter()
        .map(|f| f.verts.len() >= 3 && f.verts.iter().all(|&vi| vi < mesh.verts.len()))
        .collect();
    if keep.iter().all(|&k| k) {
        return mesh.clone();
    }
    let mut clean = mesh.clone();
    let mut faces = Vec::with_capacity(mesh.faces.len());
    let mut layer_rows: std::collections::BTreeMap<String, Vec<Vec<[f32; 2]>>> =
        std::collections::BTreeMap::new();
    for (name, layer) in &mesh.uv_layers {
        if layer.len() == mesh.faces.len() {
            layer_rows.insert(name.clone(), Vec::new());
        }
    }
    for (fi, face) in mesh.faces.iter().enumerate() {
        if keep[fi] {
            faces.push(face.clone());
            for (name, layer) in &mesh.uv_layers {
                if let Some(out_layer) = layer_rows.get_mut(name) {
                    out_layer.push(layer[fi].clone());
                }
            }
        }
    }
    clean.faces = faces;
    for (name, rows) in layer_rows {
        clean.uv_layers.insert(name, rows);
    }
    clean
}

/// Catmull-Clark subdivision with explicit control over OpenSubdiv limit-surface evaluation
/// (`use_limit_surface = true` matches Blender UI default; `false` returns the discrete control cage).
/// Supports up to 6 subdivision levels and continuous per-edge `PolyMesh::edge_creases` weights.
pub fn subsurf_catmull_clark_ex(
    mesh: &PolyMesh,
    levels: usize,
    crease_deg: Option<f64>,
    use_limit_surface: bool,
    op_id: u32,
) -> PolyMesh {
    let cos_thresh = crease_deg.map(|d| d.to_radians().cos());
    let mut curr = sanitize_subsurf_input(mesh);
    let mut sharpness: BTreeMap<(usize, usize), f64> = mesh
        .edge_creases
        .iter()
        .map(|(&k, &w)| {
            // Audit C2: Blender maps crease weight to sharpness via
            // `crease * crease * 10` (subdiv_inline.hh), not linear *6.
            // Full weight stays effectively infinite (100) at all levels.
            let wc = if w.is_finite() { w.clamp(0.0, 1.0) } else { 0.0 };
            let s = if wc >= 0.999 { 100.0 } else { (wc as f64) * (wc as f64) * 10.0 };
            (k, s)
        })
        .collect();
    let steps = levels.min(6);
    let mut applied = 0usize;
    for _ in 0..steps {
        if curr.faces.len().saturating_mul(4) > 2_000_000 {
            break;
        }
        curr = catmull_clark_step(&curr, cos_thresh, &mut sharpness, false, op_id);
        applied += 1;
    }
    if use_limit_surface && applied > 0 {
        apply_catmull_clark_limit_surface(&curr, cos_thresh, &sharpness)
    } else {
        curr
    }
}

/// Zero-HashMap, sort-based Catmull-Clark (or linear simple) subdivision step.
fn catmull_clark_step(
    mesh: &PolyMesh,
    crease_cos: Option<f64>,
    sharpness: &mut BTreeMap<(usize, usize), f64>,
    linear: bool,
    op_id: u32,
) -> PolyMesh {
    let n_verts = mesh.verts.len();
    let n_faces = mesh.faces.len();

    let face_normals: Vec<Vec3> = if crease_cos.is_some() {
        (0..n_faces).map(|fi| mesh.face_normal(fi)).collect()
    } else {
        Vec::new()
    };

    // 1. Face points & vertex-face accumulation in a single pass
    let mut face_pts: Vec<Vec3> = Vec::with_capacity(n_faces);
    let mut v_face_sum = vec![Vec3::ZERO; n_verts];
    let mut v_face_cnt = vec![0u32; n_verts];
    let mut half_edges: Vec<(u64, u32)> = Vec::with_capacity(n_faces * 4);

    for (fi, f) in mesh.faces.iter().enumerate() {
        let k = f.verts.len();
        let mut sum = Vec3::ZERO;
        for &vi in &f.verts {
            sum += mesh.verts[vi];
        }
        let fp = if k > 0 { sum / (k as f64) } else { Vec3::ZERO };
        face_pts.push(fp);
        for i in 0..k {
            let vi = f.verts[i];
            let vj = f.verts[(i + 1) % k];
            v_face_sum[vi] += fp;
            v_face_cnt[vi] += 1;
            if vi != vj {
                let (u, v) = if vi < vj { (vi, vj) } else { (vj, vi) };
                half_edges.push((((u as u64) << 32) | (v as u64), fi as u32));
            }
        }
    }

    // 2. Sort half-edges to find unique edges, edge points, and vertex-edge averages (zero HashMaps!)
    half_edges.sort_unstable_by_key(|&(k, _)| k);

    let mut v_edge_sum = vec![Vec3::ZERO; n_verts];
    let mut v_edge_cnt = vec![0u32; n_verts];
    let mut v_bnd_sum = vec![Vec3::ZERO; n_verts];
    let mut v_bnd_cnt = vec![0u32; n_verts];
    let mut v_bnd_alpha = vec![0.0f64; n_verts];

    let mut edge_keys: Vec<u64> = Vec::with_capacity(half_edges.len() / 2 + 1);
    let mut edge_pts: Vec<Vec3> = Vec::with_capacity(half_edges.len() / 2 + 1);
    let mut edge_sharpness: Vec<f64> = Vec::with_capacity(half_edges.len() / 2 + 1);

    let mut i = 0;
    let m = half_edges.len();
    while i < m {
        let key = half_edges[i].0;
        let u = (key >> 32) as usize;
        let v = (key & 0xFFFF_FFFF) as usize;
        let mut j = i + 1;
        while j < m && half_edges[j].0 == key {
            j += 1;
        }
        let run = j - i;
        let mid = (mesh.verts[u] + mesh.verts[v]) * 0.5;
        let dihedral_sharp = if run == 2 {
            if let Some(ct) = crease_cos {
                let f0 = half_edges[i].1 as usize;
                let f1 = half_edges[i + 1].1 as usize;
                face_normals[f0].dot(face_normals[f1]) < ct
            } else {
                false
            }
        } else {
            true
        };
        let explicit_s = sharpness.get(&(u, v)).copied().unwrap_or(0.0);
        let alpha = if run != 2 || dihedral_sharp {
            1.0
        } else {
            explicit_s.clamp(0.0, 1.0)
        };
        let ep = if !linear && run == 2 {
            let smooth_ep = (mesh.verts[u]
                + mesh.verts[v]
                + face_pts[half_edges[i].1 as usize]
                + face_pts[half_edges[i + 1].1 as usize])
                * 0.25;
            smooth_ep * (1.0 - alpha) + mid * alpha
        } else {
            mid
        };
        edge_keys.push(key);
        edge_pts.push(ep);
        edge_sharpness.push(explicit_s);

        v_edge_sum[u] += mid;
        v_edge_cnt[u] += 1;
        v_edge_sum[v] += mid;
        v_edge_cnt[v] += 1;
        if alpha > 1e-6 {
            v_bnd_sum[u] += mid;
            v_bnd_cnt[u] += 1;
            v_bnd_alpha[u] += alpha;
            v_bnd_sum[v] += mid;
            v_bnd_cnt[v] += 1;
            v_bnd_alpha[v] += alpha;
        }
        i = j;
    }

    let n_edges = edge_keys.len();
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.verts.reserve(n_verts + n_faces + n_edges);
    out.faces.reserve(n_faces * 4);

    // 3. Updated original vertices at indices 0..n_verts (DeRose smooth/semi-sharp/sharp rules)
    for vi in 0..n_verts {
        let p = mesh.verts[vi];
        let smooth_np = if v_face_cnt[vi] > 0 && v_edge_cnt[vi] == v_face_cnt[vi] {
            let n = v_face_cnt[vi] as f64;
            let inv_n = 1.0 / n;
            let inv_n2 = inv_n * inv_n;
            (v_face_sum[vi] + v_edge_sum[vi] * 2.0) * inv_n2 + p * ((n - 3.0) * inv_n)
        } else {
            p
        };
        let np = if linear {
            p
        } else if v_bnd_cnt[vi] == 0 {
            smooth_np
        } else {
            let crease_np = if v_bnd_cnt[vi] >= 3 {
                p
            } else if v_bnd_cnt[vi] == 2 {
                v_bnd_sum[vi] * 0.25 + p * 0.5
            } else {
                (v_bnd_sum[vi] + p) * 0.5
            };
            let alpha = (v_bnd_alpha[vi] / v_bnd_cnt[vi] as f64).clamp(0.0, 1.0);
            smooth_np * (1.0 - alpha) + crease_np * alpha
        };
        out.verts.push(np);
    }

    // 4. Face points at n_verts..n_verts+n_faces
    let face_pt_base = out.verts.len();
    out.verts.extend_from_slice(&face_pts);

    // 5. Edge points at edge_pt_base..edge_pt_base+n_edges (already sorted by edge_key!)
    let edge_pt_base = out.verts.len();
    out.verts.extend_from_slice(&edge_pts);

    // Audit C7 residual: per-vertex layers ride through subdivision —
    // original vertices keep their rows; face points average their face
    // corners; edge points average their endpoints.
    if mesh.vertex_normals.len() == n_verts {
        let mut normals: Vec<Vec3> = Vec::with_capacity(out.verts.len());
        normals.extend_from_slice(&mesh.vertex_normals);
        for f in &mesh.faces {
            let mut s = Vec3::ZERO;
            for &vi in &f.verts {
                s += mesh.vertex_normals[vi];
            }
            normals.push(if s.len_sq() > 1e-24 {
                s.normalized()
            } else {
                Vec3::ZERO
            });
        }
        for &key in &edge_keys {
            let u = (key >> 32) as usize;
            let v = (key & 0xFFFF_FFFF) as usize;
            let n = mesh.vertex_normals[u] + mesh.vertex_normals[v];
            normals.push(if n.len_sq() > 1e-24 {
                n.normalized()
            } else {
                Vec3::ZERO
            });
        }
        out.vertex_normals = normals;
    }
    if mesh.skin_vertices.len() == n_verts {
        let mut skins: Vec<crate::core::mesh::SkinVertex> = mesh.skin_vertices.clone();
        for f in &mesh.faces {
            let mut r = [0.0f32; 2];
            for &vi in &f.verts {
                r[0] += mesh.skin_vertices[vi].radius[0];
                r[1] += mesh.skin_vertices[vi].radius[1];
            }
            let inv = 1.0 / f.verts.len().max(1) as f32;
            skins.push(crate::core::mesh::SkinVertex {
                radius: [r[0] * inv, r[1] * inv],
                root: false,
            });
        }
        for &key in &edge_keys {
            let u = (key >> 32) as usize;
            let v = (key & 0xFFFF_FFFF) as usize;
            skins.push(crate::core::mesh::SkinVertex {
                radius: [
                    0.5 * (mesh.skin_vertices[u].radius[0] + mesh.skin_vertices[v].radius[0]),
                    0.5 * (mesh.skin_vertices[u].radius[1] + mesh.skin_vertices[v].radius[1]),
                ],
                root: false,
            });
        }
        out.skin_vertices = skins;
    }

    // Propagate decremented edge sharpness into child edges for subsequent levels.
    let mut next_sharpness: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for (ei, (&key, &s)) in edge_keys.iter().zip(&edge_sharpness).enumerate() {
        let next_s = (s - 1.0).max(0.0);
        if next_s > 1e-6 {
            let u = (key >> 32) as usize;
            let v = (key & 0xFFFF_FFFF) as usize;
            let ep_idx = edge_pt_base + ei;
            let k1 = if u < ep_idx { (u, ep_idx) } else { (ep_idx, u) };
            let k2 = if v < ep_idx { (v, ep_idx) } else { (ep_idx, v) };
            next_sharpness.insert(k1, next_s);
            next_sharpness.insert(k2, next_s);
            // Audit REG-N8: invert the w^2*10 mapping (sqrt(s/10)), not the
            // pre-C2 linear /6, so re-subdividing the output reads back the
            // decremented sharpness it was written with.
            let w_out = if next_s >= 50.0 { 1.0f32 } else { (next_s / 10.0).sqrt().clamp(0.0, 1.0) as f32 };
            out.edge_creases.insert(k1, w_out);
            out.edge_creases.insert(k2, w_out);
        }
    }
    *sharpness = next_sharpness;

    // UV subdivision (audit C7): face point = corner-UV average, edge
    // point = face-local UV midpoint (seam-safe), vertex point = source
    // corner UV. Named uv_layers interpolate identically per layer.
    let face_uv_avg: Vec<[f32; 2]> = mesh
        .faces
        .iter()
        .map(|f| {
            if f.uvs.len() == f.verts.len() && !f.uvs.is_empty() {
                let mut s = [0.0f32; 2];
                for uv in &f.uvs {
                    s[0] += uv[0];
                    s[1] += uv[1];
                }
                let inv = 1.0 / f.uvs.len() as f32;
                [s[0] * inv, s[1] * inv]
            } else {
                [0.0, 0.0]
            }
        })
        .collect();
    let face_col_avg: Vec<[f32; 4]> = mesh
        .faces
        .iter()
        .map(|f| {
            if f.colors.len() == f.verts.len() && !f.colors.is_empty() {
                let mut s = [0.0f32; 4];
                for c in &f.colors {
                    for k in 0..4 {
                        s[k] += c[k];
                    }
                }
                let inv = 1.0 / f.colors.len() as f32;
                [s[0] * inv, s[1] * inv, s[2] * inv, s[3] * inv]
            } else {
                [0.0, 0.0, 0.0, 0.0]
            }
        })
        .collect();
    let face_cn_avg: Vec<Vec3> = mesh
        .faces
        .iter()
        .map(|f| {
            if f.corner_normals.len() == f.verts.len() && !f.corner_normals.is_empty() {
                let mut s = Vec3::ZERO;
                for n in &f.corner_normals {
                    s += *n;
                }
                if s.len_sq() > 1e-24 {
                    s.normalized()
                } else {
                    Vec3::ZERO
                }
            } else {
                Vec3::ZERO
            }
        })
        .collect();
    let mut out_layers: std::collections::BTreeMap<String, Vec<Vec<[f32; 2]>>> = mesh
        .uv_layers
        .iter()
        .filter(|(_, layer)| {
            layer.len() == n_faces
                && layer
                    .iter()
                    .zip(mesh.faces.iter())
                    .all(|(luv, f)| luv.len() == f.verts.len())
        })
        .map(|(name, _)| (name.clone(), Vec::new()))
        .collect();
    let quad_uvs = |src: &[[f32; 2]], ci: usize, avg: [f32; 2]| -> Vec<[f32; 2]> {
        let k = src.len();
        let uv_curr = src[ci];
        let uv_next = src[(ci + 1) % k];
        let uv_prev = src[(ci + k - 1) % k];
        let mid = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        vec![uv_curr, mid(uv_curr, uv_next), avg, mid(uv_prev, uv_curr)]
    };

    let quad_cols = |src: &[[f32; 4]], ci: usize, avg: [f32; 4]| -> Vec<[f32; 4]> {
        let k = src.len();
        let c_curr = src[ci];
        let c_next = src[(ci + 1) % k];
        let c_prev = src[(ci + k - 1) % k];
        let mid = |a: [f32; 4], b: [f32; 4]| [
            (a[0] + b[0]) * 0.5,
            (a[1] + b[1]) * 0.5,
            (a[2] + b[2]) * 0.5,
            (a[3] + b[3]) * 0.5,
        ];
        vec![c_curr, mid(c_curr, c_next), avg, mid(c_prev, c_curr)]
    };
    let quad_cns = |src: &[Vec3], ci: usize, avg: Vec3| -> Vec<Vec3> {
        let k = src.len();
        let n_curr = src[ci];
        let n_next = src[(ci + 1) % k];
        let n_prev = src[(ci + k - 1) % k];
        let mid = |a: Vec3, b: Vec3| {
            let n = a + b;
            if n.len_sq() > 1e-24 {
                n.normalized()
            } else {
                a
            }
        };
        vec![n_curr, mid(n_curr, n_next), avg, mid(n_prev, n_curr)]
    };

    // 6. Emit one quad per face corner using O(log E) binary search in sorted `edge_keys`
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fp_idx = face_pt_base + fi;
        let k = f.verts.len();
        for ci in 0..k {
            let v_curr = f.verts[ci];
            let v_next = f.verts[(ci + 1) % k];
            let v_prev = f.verts[(ci + k - 1) % k];
            let k_next = if v_curr < v_next {
                ((v_curr as u64) << 32) | (v_next as u64)
            } else {
                ((v_next as u64) << 32) | (v_curr as u64)
            };
            let k_prev = if v_prev < v_curr {
                ((v_prev as u64) << 32) | (v_curr as u64)
            } else {
                ((v_curr as u64) << 32) | (v_prev as u64)
            };
            if v_curr == v_next || v_prev == v_curr {
                continue;
            }
            let Ok(idx_next) = edge_keys.binary_search(&k_next) else { continue };
            let Ok(idx_prev) = edge_keys.binary_search(&k_prev) else { continue };
            let e_next = edge_pt_base + idx_next;
            let e_prev = edge_pt_base + idx_prev;
            let mut nf = Face::new(smallvec![v_curr, e_next, fp_idx, e_prev], f.lineage, op_id);
            nf.tags = f.tags.clone();
            nf.mat_id = f.mat_id;
            if f.uvs.len() == k && k > 0 {
                nf.uvs = quad_uvs(&f.uvs, ci, face_uv_avg[fi]);
            }
            nf.surface = f.surface;
            if f.colors.len() == k && k > 0 {
                nf.colors = quad_cols(&f.colors, ci, face_col_avg[fi]);
            }
            if f.corner_normals.len() == k && k > 0 {
                nf.corner_normals = quad_cns(&f.corner_normals, ci, face_cn_avg[fi]);
            }
            for (name, layer) in &mesh.uv_layers {
                if layer.len() == n_faces && layer[fi].len() == k && k > 0 {
                    let src = &layer[fi];
                    let mut s = [0.0f32; 2];
                    for uv in src.iter() {
                        s[0] += uv[0];
                        s[1] += uv[1];
                    }
                    let inv = 1.0 / k as f32;
                    let avg = [s[0] * inv, s[1] * inv];
                    if let Some(out_layer) = out_layers.get_mut(name) {
                        out_layer.push(quad_uvs(src, ci, avg));
                    }
                }
            }
            out.faces.push(nf);
        }
    }
    out.uv_layers = out_layers;
    out.active_uv_layer = mesh.active_uv_layer.clone();
    out.pivot = mesh.pivot;
    out
}

/// Project vertices of a subdivided quad cage onto their exact OpenSubdiv/Halstead
/// Catmull-Clark Limit Surface positions:
/// - Smooth interior vertex (`valence = n`): `(n^2 * v + 4 * sum(edge_nbrs) + sum(opp_diags)) / (n*(n+5))`
/// - Boundary / crease curve (`2` sharp edges): `(n0 + 4*v + n1) / 6`
/// - Sharp corner (`>= 3` sharp edges): pinned exact vertex.
fn apply_catmull_clark_limit_surface(
    mesh: &PolyMesh,
    crease_cos: Option<f64>,
    sharpness: &BTreeMap<(usize, usize), f64>,
) -> PolyMesh {
    let nv = mesh.verts.len();
    let nf = mesh.faces.len();
    if nv == 0 || nf == 0 {
        return mesh.clone();
    }
    let face_normals: Vec<Vec3> = if crease_cos.is_some() {
        (0..nf).map(|fi| mesh.face_normal(fi)).collect()
    } else {
        Vec::new()
    };
    let mut half_edges: Vec<(u64, u32)> = Vec::with_capacity(nf * 4);
    let mut v_diag_sum = vec![Vec3::ZERO; nv];
    let mut v_diag_cnt = vec![0u32; nv];
    let mut all_quads = vec![true; nv];

    for (fi, f) in mesh.faces.iter().enumerate() {
        let k = f.verts.len();
        for ci in 0..k {
            let vi = f.verts[ci];
            let vj = f.verts[(ci + 1) % k];
            if k == 4 {
                let d_opp = f.verts[(ci + 2) % 4];
                v_diag_sum[vi] += mesh.verts[d_opp];
                v_diag_cnt[vi] += 1;
            } else {
                all_quads[vi] = false;
            }
            if vi != vj {
                let (u, v) = if vi < vj { (vi, vj) } else { (vj, vi) };
                half_edges.push((((u as u64) << 32) | (v as u64), fi as u32));
            }
        }
    }
    half_edges.sort_unstable_by_key(|&(k, _)| k);

    let mut v_nbr_sum = vec![Vec3::ZERO; nv];
    let mut v_edge_cnt = vec![0u32; nv];
    let mut v_sharp_sum = vec![Vec3::ZERO; nv];
    let mut v_sharp_cnt = vec![0u32; nv];

    let mut i = 0;
    let m = half_edges.len();
    while i < m {
        let key = half_edges[i].0;
        let u = (key >> 32) as usize;
        let v = (key & 0xFFFF_FFFF) as usize;
        let mut j = i + 1;
        while j < m && half_edges[j].0 == key {
            j += 1;
        }
        let run = j - i;
        let is_sharp = if run == 2 {
            sharpness.get(&(u, v)).copied().unwrap_or(0.0) > 0.5
                || if let Some(ct) = crease_cos {
                    let f0 = half_edges[i].1 as usize;
                    let f1 = half_edges[i + 1].1 as usize;
                    face_normals[f0].dot(face_normals[f1]) < ct
                } else {
                    false
                }
        } else {
            true
        };
        v_nbr_sum[u] += mesh.verts[v];
        v_edge_cnt[u] += 1;
        v_nbr_sum[v] += mesh.verts[u];
        v_edge_cnt[v] += 1;
        if is_sharp {
            v_sharp_sum[u] += mesh.verts[v];
            v_sharp_cnt[u] += 1;
            v_sharp_sum[v] += mesh.verts[u];
            v_sharp_cnt[v] += 1;
        }
        i = j;
    }

    let mut out = mesh.clone();
    for vi in 0..nv {
        let p = mesh.verts[vi];
        out.verts[vi] = if v_sharp_cnt[vi] >= 3 {
            p
        } else if v_sharp_cnt[vi] == 2 {
            (p * 4.0 + v_sharp_sum[vi]) * (1.0 / 6.0)
        } else if v_sharp_cnt[vi] == 0
            && all_quads[vi]
            && v_diag_cnt[vi] >= 3
            && v_edge_cnt[vi] == v_diag_cnt[vi]
        {
            let n = v_diag_cnt[vi] as f64;
            (p * (n * n) + v_nbr_sum[vi] * 4.0 + v_diag_sum[vi]) / (n * (n + 5.0))
        } else {
            p
        };
    }
    out
}

/// Hollow a closed solid with wall thickness `t`, optionally opening the top face
/// (ideal for enclosures, cups, housings).
pub fn shell_solid(
    mesh: &PolyMesh,
    thickness: f64,
    open_top: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !thickness.is_finite() || thickness <= 1e-9 {
        return Err("shell thickness must be positive".into());
    }
    let bb = mesh.aabb();
    let sz = bb.size();
    let sx = (sz.x - 2.0 * thickness) / sz.x.max(1e-9);
    let sy = (sz.y - 2.0 * thickness) / sz.y.max(1e-9);
    if sx <= 0.01 || sy <= 0.01 {
        return Err("shell thickness exceeds part dimensions".into());
    }
    if open_top {
        if thickness >= sz.z * 0.99 {
            return Err("shell thickness exceeds part height".into());
        }
    } else {
        let sz_s = (sz.z - 2.0 * thickness) / sz.z.max(1e-9);
        if sz_s <= 0.01 {
            return Err("shell thickness exceeds part height".into());
        }
    }

    if let Some(ZPrismFootprint { z0, z1, outer, holes }) = extract_z_prism_footprint(mesh) {
        let inner_outer = offset_polygon_2d(&outer, thickness)
            .ok_or_else(|| "shell thickness exceeds wall or notch width".to_string())?;
        let mut inner_holes: Vec<Vec<(f64, f64)>> = Vec::with_capacity(holes.len());
        for hole in &holes {
            let ih = offset_polygon_2d(hole, thickness)
                .ok_or_else(|| "shell thickness exceeds hole offset clearance".to_string())?;
            if !loops_disjoint_and_contained(&inner_outer, &ih) {
                return Err("shell thickness exceeds wall clearance around hole".into());
            }
            for prev in &inner_holes {
                let overlap = prev.iter().any(|&p| point_in_poly_2d(p, &ih))
                    || ih.iter().any(|&p| point_in_poly_2d(p, prev))
                    || (0..prev.len()).any(|i| {
                        let a = prev[i];
                        let b = prev[(i + 1) % prev.len()];
                        (0..ih.len()).any(|j| segs_properly_intersect(a, b, ih[j], ih[(j + 1) % ih.len()]))
                    });
                if overlap {
                    return Err("shell thickness exceeds clearance between adjacent holes".into());
                }
            }
            inner_holes.push(ih);
        }
        let z_floor = z0 + thickness;
        let z_top_ext = if open_top {
            z1 + thickness.max(0.05 * sz.z.max(1e-6))
        } else {
            z1 - thickness
        };
        let mut cavity = if inner_holes.is_empty() {
            make_extrude_2d(&inner_outer, z_floor, z_top_ext, op_id)?
        } else {
            make_extrude_2d_with_holes(&inner_outer, &inner_holes, z_floor, z_top_ext, op_id)?
        };
        // Offset vertical analytic cylinders (outer curved walls, vertical corner fillets, and
        // through-hole bosses) inward by `thickness`. Snap polygon-mitered arc vertices onto the
        // exact analytic offset radius `R ± thickness` (eliminating `t * (sec(theta/2) - 1)` chord
        // miter drift) so shelled enclosures and cups export as 100% exact analytic B-Reps.
        let offset_cyls: Vec<(AnalyticSurface, bool, f64)> = collect_z_cylinder_surfaces(mesh)
            .into_iter()
            .filter_map(|(surf, ss)| {
                let r_orig = match surf {
                    AnalyticSurface::Cylinder { radius, .. } => radius,
                    _ => return None,
                };
                let d = if ss { -thickness } else { thickness };
                surf.offset(d).map(|off| (off, ss, r_orig))
            })
            .collect();
        if !offset_cyls.is_empty() {
            // Collect per-vertex incident vertical side-face normals on `cavity`.
            let nv = cavity.verts.len();
            let mut v_side_normals: Vec<SmallVec<[Vec3; 2]>> = vec![SmallVec::new(); nv];
            for fi in 0..cavity.faces.len() {
                let n = cavity.face_normal(fi);
                if n.len_sq() > 0.5 && n.z.abs() < 0.25 {
                    for &vi in &cavity.faces[fi].verts {
                        v_side_normals[vi].push(n);
                    }
                }
            }
            for (vi, side_normals) in v_side_normals.iter().enumerate() {
                if side_normals.is_empty() {
                    continue;
                }
                let p = cavity.verts[vi];
                for &(surf, ss, r_orig) in &offset_cyls {
                    let AnalyticSurface::Cylinder { origin, radius: r_off, .. } = surf else {
                        continue;
                    };
                    let dx = p.x - origin.x;
                    let dy = p.y - origin.y;
                    let r = dx.hypot(dy);
                    if r < 1e-9 {
                        continue;
                    }
                    // Polygon-edge mitering shifts inscribed arc vertices strictly inward (`r < r_off`
                    // for convex `ss=true`, `r > r_off` for concave `ss=false`). At a flat-wall
                    // tangent point (`r > r_off` for convex), project along the flat wall to the exact
                    // tangent point (`r == r_off`) instead of pulling it off the flat wall!
                    let max_miter = (0.12 * thickness).min(0.25 * r_orig).max(1e-4);
                    if (r - r_off).abs() > max_miter || (r - r_off).abs() < 1e-12 {
                        continue;
                    }
                    let radial = Vec3::new(dx / r, dy / r, 0.0);
                    let expected_n = if ss { radial } else { -radial };
                    let inward_sag = if ss { r < r_off } else { r > r_off };
                    if inward_sag && side_normals.iter().all(|&fnrm| fnrm.dot(expected_n) > 0.85) {
                        cavity.verts[vi].x = origin.x + radial.x * r_off;
                        cavity.verts[vi].y = origin.y + radial.y * r_off;
                        break;
                    } else if !inward_sag && side_normals.len() == 2 {
                        // Tangent transition between a flat wall (normal `n_flat` exact at distance
                        // `r_off` from `origin`) and the first fillet chord: snap strictly along
                        // the flat wall so the flat wall stays planar AND the fillet touches at `r_off`.
                        let mut snapped = false;
                        for &n_flat in side_normals {
                            let d_flat = (p - origin).dot(n_flat);
                            if (d_flat.abs() - r_off).abs() < 1e-6 {
                                let sign = if d_flat >= 0.0 { 1.0 } else { -1.0 };
                                cavity.verts[vi].x = origin.x + n_flat.x * (sign * r_off);
                                cavity.verts[vi].y = origin.y + n_flat.y * (sign * r_off);
                                snapped = true;
                                break;
                            }
                        }
                        if snapped {
                            break;
                        }
                    }
                }
            }
            let cands: Vec<(AnalyticSurface, bool)> =
                offset_cyls.iter().map(|&(s, ss, _)| (s, ss)).collect();
            tag_matching_curved_surfaces(&mut cavity, &cands);
        }
        return boolean_op(mesh, &cavity, BoolOp::Difference, Some("cavity"), op_id);
    }

    crate::deform::solidify_mesh(mesh, thickness, -1.0, open_top, op_id)
}

