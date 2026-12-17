//! Mesh operator: subsurf (`geometry::core::model::ops::subsurf`, parity G41 split).

use super::*;
use super::bevel::*;

/// Subdivision algorithm variant matching Blender Subsurf modifier (`CatmullClark` / `Simple`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubsurfType {
    #[default]
    CatmullClark,
    Simple,
}

/// Boundary smoothing rule matching Blender Subsurf modifier (`All` / `KeepCorners`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubsurfBoundarySmooth {
    #[default]
    All,
    KeepCorners,
}

/// UV corner/boundary smoothing policy matching Blender Subsurf `uv_smooth`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubsurfUvSmooth {
    None,
    #[default]
    KeepCorners,
    KeepBoundaries,
    All,
}

/// Full Blender-parity option bundle for [`try_subsurf_with_options`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SubsurfOptions {
    pub subdivision_type: SubsurfType,
    pub levels: usize,
    pub quality: usize,
    pub use_creases: bool,
    pub use_limit_surface: bool,
    pub boundary_smooth: SubsurfBoundarySmooth,
    pub uv_smooth: SubsurfUvSmooth,
    pub auto_crease_deg: Option<f64>,
}

impl Default for SubsurfOptions {
    fn default() -> Self {
        Self {
            subdivision_type: SubsurfType::CatmullClark,
            levels: 1,
            quality: 3,
            use_creases: true,
            use_limit_surface: true,
            boundary_smooth: SubsurfBoundarySmooth::All,
            uv_smooth: SubsurfUvSmooth::KeepCorners,
            auto_crease_deg: None,
        }
    }
}

const SUBSURF_MAX_LEVEL: usize = 10;
const SUBSURF_MAX_FACES_BUDGET: usize = 8_000_000;

/// Exact Catmull-Clark subdivision (`levels` iterations) on closed manifold polyhedral meshes.
pub fn subsurf_catmull_clark(mesh: &PolyMesh, levels: usize, op_id: u32) -> PolyMesh {
    subsurf_catmull_clark_ex(mesh, levels, None, false, op_id)
}

/// Simple / linear midpoint subdivision (`levels` iterations): splits faces/edges while
/// keeping original vertices unsmoothed (matches Blender `Subdivide Mesh` / Simple subsurf).
pub fn subdivide_mesh_linear(mesh: &PolyMesh, levels: usize, op_id: u32) -> PolyMesh {
    let opts = SubsurfOptions {
        subdivision_type: SubsurfType::Simple,
        levels: levels.min(6),
        use_limit_surface: false,
        use_creases: false,
        ..SubsurfOptions::default()
    };
    subsurf_core_bounded(mesh, &opts, op_id)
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
    let mut kept_indices = Vec::with_capacity(mesh.faces.len());
    let mut kept_corners: Vec<usize> = Vec::new();
    let mut corner_base = 0usize;
    let mut layer_rows: std::collections::BTreeMap<String, Vec<Vec<[f32; 2]>>> = mesh
        .uv_layers
        .keys()
        .map(|name| (name.clone(), Vec::new()))
        .collect();
    let mut color_rows: std::collections::BTreeMap<String, Vec<Vec<[f32; 4]>>> = mesh
        .color_layers
        .keys()
        .map(|name| (name.clone(), Vec::new()))
        .collect();
    clean.sharp_faces.clear();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let base_c = corner_base;
        corner_base += face.verts.len();
        if keep[fi] {
            let new_fi = faces.len();
            if mesh.sharp_faces.contains(&fi) {
                clean.sharp_faces.insert(new_fi);
            }
            faces.push(face.clone());
            kept_indices.push(fi);
            kept_corners.extend(base_c..(base_c + face.verts.len()));
            for (name, layer) in &mesh.uv_layers {
                if let Some(out_layer) = layer_rows.get_mut(name) {
                    out_layer.push(layer.get(fi).cloned().unwrap_or_default());
                }
            }
            for (name, layer) in &mesh.color_layers {
                if let Some(out_layer) = color_rows.get_mut(name) {
                    out_layer.push(layer.get(fi).cloned().unwrap_or_default());
                }
            }
        }
    }
    clean.faces = faces;
    for (name, rows) in layer_rows {
        clean.uv_layers.insert(name, rows);
    }
    for (name, rows) in color_rows {
        clean.color_layers.insert(name, rows);
    }
    // Reindex Face & FaceCorner NamedAttributes when invalid faces were dropped.
    let mut reindexed = Vec::new();
    for (_, attr) in clean.named_attributes.iter() {
        match attr.domain {
            crate::core::model::attributes::AttributeDomain::Face => {
                let s = attr.storage.reindex(&kept_indices);
                reindexed.push(crate::core::model::attributes::NamedAttribute::new(
                    attr.name.clone(),
                    attr.domain,
                    s,
                ));
            }
            crate::core::model::attributes::AttributeDomain::FaceCorner => {
                let s = attr.storage.reindex(&kept_corners);
                reindexed.push(crate::core::model::attributes::NamedAttribute::new(
                    attr.name.clone(),
                    attr.domain,
                    s,
                ));
            }
            _ => {}
        }
    }
    for attr in reindexed {
        let _ = clean.set_named_attribute(attr);
    }
    clean
}

fn crease_weight_to_sharpness(w: f32) -> f64 {
    let wc = if w.is_finite() { w.clamp(0.0, 1.0) } else { 0.0 };
    if wc >= 0.999 {
        100.0
    } else {
        (wc as f64) * (wc as f64) * 10.0
    }
}

fn sharpness_to_crease_weight(s: f64) -> f32 {
    if s >= 50.0 {
        1.0
    } else {
        (s / 10.0).sqrt().clamp(0.0, 1.0) as f32
    }
}

/// Fallible Blender-parity subdivision entry point (`C3–C10`):
/// enforces explicit `[CHECK]` validation instead of silently truncating levels or dropping layers.
pub fn try_subsurf_with_options(
    mesh: &PolyMesh,
    opts: &SubsurfOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if opts.quality == 0 || opts.quality > 10 {
        return Err(format!(
            "[CHECK] subsurf: quality must be in 1..=10 (got {})",
            opts.quality
        ));
    }
    if opts.levels > SUBSURF_MAX_LEVEL {
        return Err(format!(
            "[CHECK] subsurf: levels {} exceeds maximum {SUBSURF_MAX_LEVEL}",
            opts.levels
        ));
    }
    if let Some(deg) = opts.auto_crease_deg {
        if !deg.is_finite() || !(0.0..=180.0).contains(&deg) {
            return Err(format!(
                "[CHECK] subsurf: auto_crease_deg must be finite in 0..=180 (got {deg})"
            ));
        }
    }
    if opts.levels == 0 {
        return Ok(sanitize_subsurf_input(mesh));
    }
    let clean = sanitize_subsurf_input(mesh);
    let base_corners: usize = clean.faces.iter().map(|f| f.verts.len()).sum();
    let est_faces = base_corners.saturating_mul(4usize.saturating_pow((opts.levels - 1) as u32));
    if est_faces > SUBSURF_MAX_FACES_BUDGET {
        return Err(format!(
            "[CHECK] subsurf: {} levels would emit ~{est_faces} faces, exceeding safety budget {SUBSURF_MAX_FACES_BUDGET}",
            opts.levels
        ));
    }
    Ok(subsurf_core_sanitized(&clean, opts, op_id))
}

fn subsurf_core_bounded(mesh: &PolyMesh, opts: &SubsurfOptions, op_id: u32) -> PolyMesh {
    let mut safe = *opts;
    safe.levels = safe.levels.min(6);
    let clean = sanitize_subsurf_input(mesh);
    subsurf_core_sanitized(&clean, &safe, op_id)
}

fn subsurf_core_sanitized(clean: &PolyMesh, opts: &SubsurfOptions, op_id: u32) -> PolyMesh {
    let cos_thresh = opts.auto_crease_deg.map(|d| d.to_radians().cos());
    let mut curr = clean.clone();
    let linear = opts.subdivision_type == SubsurfType::Simple;
    let mut edge_sharpness: BTreeMap<(usize, usize), f64> = if opts.use_creases {
        curr.edge_creases
            .iter()
            .map(|(&k, &w)| (k, crease_weight_to_sharpness(w)))
            .collect()
    } else {
        BTreeMap::new()
    };
    let mut vert_sharpness: BTreeMap<usize, f64> = if opts.use_creases {
        curr.vertex_creases
            .iter()
            .map(|(&vi, &w)| (vi, crease_weight_to_sharpness(w)))
            .filter(|&(_, s)| s > 1e-6)
            .collect()
    } else {
        BTreeMap::new()
    };
    let mut applied = 0usize;
    for step_idx in 0..opts.levels {
        if curr.faces.len().saturating_mul(4) > SUBSURF_MAX_FACES_BUDGET {
            break;
        }
        // Only apply dihedral auto-crease on step 0 when opted in, and record it into
        // `edge_sharpness` so sharp seams propagate cleanly into subsequent levels (audit C10).
        let step_cos = if step_idx == 0 { cos_thresh } else { None };
        curr = catmull_clark_step(
            &curr,
            step_cos,
            &mut edge_sharpness,
            &mut vert_sharpness,
            opts,
            linear,
            op_id,
        );
        applied += 1;
    }
    if opts.use_limit_surface && !linear && applied > 0 {
        apply_catmull_clark_limit_surface(&curr, &edge_sharpness, &vert_sharpness, opts)
    } else {
        curr
    }
}

/// Catmull-Clark subdivision with explicit control over OpenSubdiv limit-surface evaluation
/// (`use_limit_surface = true` matches Blender UI default; `false` returns the discrete control cage).
pub fn subsurf_catmull_clark_ex(
    mesh: &PolyMesh,
    levels: usize,
    crease_deg: Option<f64>,
    use_limit_surface: bool,
    op_id: u32,
) -> PolyMesh {
    let opts = SubsurfOptions {
        subdivision_type: SubsurfType::CatmullClark,
        levels,
        use_limit_surface,
        auto_crease_deg: crease_deg,
        ..SubsurfOptions::default()
    };
    subsurf_core_bounded(mesh, &opts, op_id)
}

/// Zero-HashMap, sort-based Catmull-Clark (or linear simple) subdivision step.
fn catmull_clark_step(
    mesh: &PolyMesh,
    crease_cos: Option<f64>,
    sharpness: &mut BTreeMap<(usize, usize), f64>,
    vert_sharpness: &mut BTreeMap<usize, f64>,
    opts: &SubsurfOptions,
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
    let mut v_open_bnd_cnt = vec![0u32; n_verts];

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
        // Audit C10: when opt-in auto-crease flags a sharp dihedral edge on step 0,
        // store its sharpness so it propagates cleanly into finer levels too.
        let effective_s = if run == 2 && dihedral_sharp {
            explicit_s.max(100.0)
        } else {
            explicit_s
        };
        let alpha = if run != 2 || dihedral_sharp {
            1.0
        } else {
            effective_s.clamp(0.0, 1.0)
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
        edge_sharpness.push(effective_s);

        v_edge_sum[u] += mid;
        v_edge_cnt[u] += 1;
        v_edge_sum[v] += mid;
        v_edge_cnt[v] += 1;
        if run != 2 {
            v_open_bnd_cnt[u] += 1;
            v_open_bnd_cnt[v] += 1;
        }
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
    out.name = mesh.name.clone();
    out.active_uv_layer = mesh.active_uv_layer.clone();
    out.active_color_layer = mesh.active_color_layer.clone();
    out.verts.reserve(n_verts + n_faces + n_edges);
    out.faces.reserve(n_faces * 4);

    // 3. Updated original vertices at indices 0..n_verts (DeRose smooth/semi-sharp/sharp/dart + vertex crease rules)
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
        let mut np = if linear {
            p
        } else if opts.boundary_smooth == SubsurfBoundarySmooth::KeepCorners
            && v_open_bnd_cnt[vi] > 0
            && v_face_cnt[vi] <= 1
        {
            // Keep topological corners on open boundaries pinned (C3).
            p
        } else if v_bnd_cnt[vi] <= 1 {
            // 0 or 1 sharp edge = smooth or dart vertex (C6: never freeze 1-crease dart!).
            smooth_np
        } else {
            let crease_np = if v_bnd_cnt[vi] >= 3 {
                p
            } else {
                v_bnd_sum[vi] * 0.25 + p * 0.5
            };
            let alpha = (v_bnd_alpha[vi] / v_bnd_cnt[vi] as f64).clamp(0.0, 1.0);
            smooth_np * (1.0 - alpha) + crease_np * alpha
        };
        if !linear {
            if let Some(&vs) = vert_sharpness.get(&vi) {
                let va = vs.clamp(0.0, 1.0);
                np = np * (1.0 - va) + p * va;
            }
        }
        out.verts.push(np);
    }

    // 4. Face points at n_verts..n_verts+n_faces
    let face_pt_base = out.verts.len();
    out.verts.extend_from_slice(&face_pts);

    // 5. Edge points at edge_pt_base..edge_pt_base+n_edges (already sorted by edge_key!)
    let edge_pt_base = out.verts.len();
    out.verts.extend_from_slice(&edge_pts);

    // Audit C7: per-vertex layers ride through subdivision cleanly.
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
    if mesh.sculpt_mask.len() == n_verts {
        let mut masks = mesh.sculpt_mask.clone();
        for f in &mesh.faces {
            let s: f32 = f.verts.iter().map(|&vi| mesh.sculpt_mask[vi]).sum();
            masks.push((s / f.verts.len().max(1) as f32).clamp(0.0, 1.0));
        }
        for &key in &edge_keys {
            let u = (key >> 32) as usize;
            let v = (key & 0xFFFF_FFFF) as usize;
            masks.push((0.5 * (mesh.sculpt_mask[u] + mesh.sculpt_mask[v])).clamp(0.0, 1.0));
        }
        out.sculpt_mask = masks;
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

    // Propagate edge marks & decremented sharpness into child edges.
    let mut next_sharpness: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for (ei, (&key, &s)) in edge_keys.iter().zip(&edge_sharpness).enumerate() {
        let u = (key >> 32) as usize;
        let v = (key & 0xFFFF_FFFF) as usize;
        let ep_idx = edge_pt_base + ei;
        let k1 = if u < ep_idx { (u, ep_idx) } else { (ep_idx, u) };
        let k2 = if v < ep_idx { (v, ep_idx) } else { (ep_idx, v) };
        let ek = (u, v);
        if mesh.sharp_edges.contains(&ek) {
            out.sharp_edges.insert(k1);
            out.sharp_edges.insert(k2);
        }
        if mesh.uv_seams.contains(&ek) {
            out.uv_seams.insert(k1);
            out.uv_seams.insert(k2);
        }
        if opts.use_creases {
            let next_s = (s - 1.0).max(0.0);
            if next_s > 1e-6 {
                next_sharpness.insert(k1, next_s);
                next_sharpness.insert(k2, next_s);
                let w_out = sharpness_to_crease_weight(next_s);
                out.edge_creases.insert(k1, w_out);
                out.edge_creases.insert(k2, w_out);
            }
        }
    }
    *sharpness = next_sharpness;
    if opts.use_creases {
        let mut next_vsharp = BTreeMap::new();
        for (&vi, &vs) in vert_sharpness.iter() {
            let next_s = (vs - 1.0).max(0.0);
            if next_s > 1e-6 {
                next_vsharp.insert(vi, next_s);
                out.set_vertex_crease(vi, sharpness_to_crease_weight(next_s));
            }
        }
        *vert_sharpness = next_vsharp;
    } else {
        vert_sharpness.clear();
    }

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
    // Audit C7: keep ALL named UV & color layers (including partially populated / unaligned ones).
    let uv_layer_names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
    let mut out_layers: std::collections::BTreeMap<String, Vec<Vec<[f32; 2]>>> = uv_layer_names
        .iter()
        .map(|name| (name.clone(), Vec::with_capacity(n_faces * 4)))
        .collect();
    let color_layer_names: Vec<String> = mesh.color_layers.keys().cloned().collect();
    let mut out_color_layers: std::collections::BTreeMap<String, Vec<Vec<[f32; 4]>>> = color_layer_names
        .iter()
        .map(|name| (name.clone(), Vec::with_capacity(n_faces * 4)))
        .collect();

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

    let active_uv_quads = subdivide_uv_channel(
        mesh,
        |fi| {
            let f = &mesh.faces[fi];
            (f.uvs.len() == f.verts.len() && !f.uvs.is_empty()).then(|| f.uvs.as_slice())
        },
        opts.uv_smooth,
        linear,
    );
    let named_uv_quads: Vec<(String, Vec<Vec<[f32; 2]>>)> = uv_layer_names
        .iter()
        .map(|name| {
            let layer = &mesh.uv_layers[name];
            let quads = subdivide_uv_channel(
                mesh,
                |fi| {
                    layer
                        .get(fi)
                        .filter(|r| r.len() == mesh.faces[fi].verts.len() && !r.is_empty())
                        .map(|r| r.as_slice())
                },
                opts.uv_smooth,
                linear,
            );
            (name.clone(), quads)
        })
        .collect();

    // Track source face/corner provenance per emitted quad for attribute propagation & sharp_faces.
    let mut emitted_src_faces: Vec<usize> = Vec::with_capacity(n_faces * 4);
    let mut emitted_src_corners: Vec<(usize, usize)> = Vec::with_capacity(n_faces * 4);
    let mut face_corner_bases = Vec::with_capacity(n_faces);
    let mut cbase_acc = 0usize;
    for f in &mesh.faces {
        face_corner_bases.push(cbase_acc);
        cbase_acc += f.verts.len();
    }
    let mut corner_global_cursor = 0usize;

    // 6. Emit one quad per face corner using O(log E) binary search in sorted `edge_keys`
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fp_idx = face_pt_base + fi;
        let k = f.verts.len();
        let src_sharp = mesh.sharp_faces.contains(&fi);
        for ci in 0..k {
            let gci = corner_global_cursor;
            corner_global_cursor += 1;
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
            nf.face_set = f.face_set;
            nf.uvs = active_uv_quads[gci].clone();
            nf.surface = f.surface;
            if f.colors.len() == k && k > 0 {
                nf.colors = quad_cols(&f.colors, ci, face_col_avg[fi]);
            }
            if f.corner_normals.len() == k && k > 0 {
                nf.corner_normals = quad_cns(&f.corner_normals, ci, face_cn_avg[fi]);
            }
            for (name, quads) in &named_uv_quads {
                if let Some(out_layer) = out_layers.get_mut(name) {
                    out_layer.push(quads[gci].clone());
                }
            }
            for cname in &color_layer_names {
                let row = if let Some(src) = mesh.color_layers[cname].get(fi).filter(|r| r.len() == k && k > 0) {
                    let mut s = [0.0f32; 4];
                    for col in src.iter() {
                        for idx in 0..4 {
                            s[idx] += col[idx];
                        }
                    }
                    let inv = 1.0 / k as f32;
                    quad_cols(src, ci, [s[0] * inv, s[1] * inv, s[2] * inv, s[3] * inv])
                } else {
                    Vec::new()
                };
                if let Some(out_layer) = out_color_layers.get_mut(cname) {
                    out_layer.push(row);
                }
            }
            let out_fi = out.faces.len();
            if src_sharp {
                out.sharp_faces.insert(out_fi);
            }
            emitted_src_faces.push(fi);
            emitted_src_corners.push((fi, ci));
            out.faces.push(nf);
        }
    }
    let _ = &face_uv_avg;
    // Propagate loose (non-face) edges by inserting midpoints into `out`.
    let mut loose_mid_sources: Vec<(usize, usize)> = Vec::new();
    for &(la, lb) in &mesh.loose_edges {
        if la >= n_verts || lb >= n_verts || la == lb {
            continue;
        }
        let (u, v) = if la < lb { (la, lb) } else { (lb, la) };
        let key = ((u as u64) << 32) | (v as u64);
        let mid_idx = if let Ok(ei) = edge_keys.binary_search(&key) {
            edge_pt_base + ei
        } else {
            let idx = out.add_vert((mesh.verts[u] + mesh.verts[v]) * 0.5);
            if mesh.vertex_normals.len() == n_verts {
                let n = mesh.vertex_normals[u] + mesh.vertex_normals[v];
                out.vertex_normals.push(if n.len_sq() > 1e-24 { n.normalized() } else { Vec3::ZERO });
            }
            if mesh.sculpt_mask.len() == n_verts {
                out.sculpt_mask.push(0.5 * (mesh.sculpt_mask[u] + mesh.sculpt_mask[v]));
            }
            if mesh.skin_vertices.len() == n_verts {
                out.skin_vertices.push(crate::core::mesh::SkinVertex {
                    radius: [
                        0.5 * (mesh.skin_vertices[u].radius[0] + mesh.skin_vertices[v].radius[0]),
                        0.5 * (mesh.skin_vertices[u].radius[1] + mesh.skin_vertices[v].radius[1]),
                    ],
                    root: false,
                });
            }
            loose_mid_sources.push((u, v));
            idx
        };
        out.add_loose_edge(u, mid_idx);
        out.add_loose_edge(mid_idx, v);
    }
    out.uv_layers = out_layers;
    out.active_uv_layer = mesh.active_uv_layer.clone();
    out.color_layers = out_color_layers;
    out.active_color_layer = mesh.active_color_layer.clone();
    out.pivot = mesh.pivot;

    // Subdivide Point, Edge, Face & FaceCorner NamedAttributes.
    if !mesh.named_attributes.is_empty() {
        use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
        let mut pending = Vec::new();
        let src_edge_idx: std::collections::HashMap<(usize, usize), usize> =
            crate::core::model::attributes::mesh_edge_list(mesh)
                .into_iter()
                .enumerate()
                .map(|(i, k)| (k, i))
                .collect();
        let dst_edges = crate::core::model::attributes::mesh_edge_list(&out);
        for (name, attr) in mesh.named_attributes.iter() {
            if matches!(&attr.storage, AttributeStorage::Single(_)) {
                pending.push(attr.clone());
                continue;
            }
            match attr.domain {
                AttributeDomain::Point => {
                    let mut s = attr.storage.empty_like();
                    for vi in 0..n_verts {
                        s.push_weighted_from(&attr.storage, &[vi], &[1.0]);
                    }
                    for f in &mesh.faces {
                        s.push_average_from(&attr.storage, &f.verts);
                    }
                    for &key in &edge_keys {
                        let u = (key >> 32) as usize;
                        let v = (key & 0xFFFF_FFFF) as usize;
                        s.push_weighted_from(&attr.storage, &[u, v], &[0.5, 0.5]);
                    }
                    for &(u, v) in &loose_mid_sources {
                        s.push_weighted_from(&attr.storage, &[u, v], &[0.5, 0.5]);
                    }
                    pending.push(NamedAttribute::new(name.clone(), AttributeDomain::Point, s));
                }
                AttributeDomain::Edge => {
                    let mut s = attr.storage.empty_like();
                    for &(a, b) in &dst_edges {
                        let ep = if a >= edge_pt_base && a < edge_pt_base + n_edges {
                            Some(a - edge_pt_base)
                        } else if b >= edge_pt_base && b < edge_pt_base + n_edges {
                            Some(b - edge_pt_base)
                        } else {
                            None
                        };
                        let mapped = ep.and_then(|ei| {
                            let key = edge_keys[ei];
                            let u = (key >> 32) as usize;
                            let v = (key & 0xFFFF_FFFF) as usize;
                            src_edge_idx.get(&(u, v)).copied()
                        });
                        if let Some(old_ei) = mapped {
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
                    for &(sfi, sci) in &emitted_src_corners {
                        let k = mesh.faces[sfi].verts.len();
                        let base = face_corner_bases[sfi];
                        let c_cur = base + sci;
                        let c_nxt = base + (sci + 1) % k;
                        let c_prv = base + (sci + k - 1) % k;
                        let f_corners: Vec<usize> = (0..k).map(|i| base + i).collect();
                        s.push_weighted_from(&attr.storage, &[c_cur], &[1.0]);
                        s.push_weighted_from(&attr.storage, &[c_cur, c_nxt], &[0.5, 0.5]);
                        s.push_average_from(&attr.storage, &f_corners);
                        s.push_weighted_from(&attr.storage, &[c_prv, c_cur], &[0.5, 0.5]);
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

#[inline]
fn uv_chart_key(vi: usize, uv: [f32; 2]) -> (usize, i64, i64) {
    (
        vi,
        (uv[0] as f64 * 100_000.0).round() as i64,
        (uv[1] as f64 * 100_000.0).round() as i64,
    )
}

fn collect_uv_chart_verts<'a>(
    mesh: &PolyMesh,
    get_face_uvs: &impl Fn(usize) -> Option<&'a [[f32; 2]]>,
) -> (
    Vec<Vec<usize>>,
    Vec<[f64; 2]>,
    Vec<[f64; 2]>,
) {
    let mut key_to_id: std::collections::HashMap<(usize, i64, i64), usize> =
        std::collections::HashMap::new();
    let mut uid_uv: Vec<[f64; 2]> = Vec::new();
    let mut face_uids: Vec<Vec<usize>> = Vec::with_capacity(mesh.faces.len());
    let mut face_avgs: Vec<[f64; 2]> = Vec::with_capacity(mesh.faces.len());
    for (fi, f) in mesh.faces.iter().enumerate() {
        if let Some(uvs) = get_face_uvs(fi) {
            let k = uvs.len();
            let mut row = Vec::with_capacity(k);
            let mut avg = [0.0f64; 2];
            for (ci, &uv) in uvs.iter().enumerate() {
                avg[0] += uv[0] as f64;
                avg[1] += uv[1] as f64;
                let key = uv_chart_key(f.verts[ci], uv);
                let id = *key_to_id.entry(key).or_insert_with(|| {
                    let nid = uid_uv.len();
                    uid_uv.push([uv[0] as f64, uv[1] as f64]);
                    nid
                });
                row.push(id);
            }
            let inv = 1.0 / k.max(1) as f64;
            face_avgs.push([avg[0] * inv, avg[1] * inv]);
            face_uids.push(row);
        } else {
            face_uids.push(Vec::new());
            face_avgs.push([0.0, 0.0]);
        }
    }
    (face_uids, uid_uv, face_avgs)
}

fn subdivide_uv_channel<'a>(
    mesh: &PolyMesh,
    get_face_uvs: impl Fn(usize) -> Option<&'a [[f32; 2]]>,
    uv_smooth: SubsurfUvSmooth,
    linear: bool,
) -> Vec<Vec<[f32; 2]>> {
    let total_corners: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
    if linear || uv_smooth == SubsurfUvSmooth::None {
        let mut out = Vec::with_capacity(total_corners);
        for (fi, f) in mesh.faces.iter().enumerate() {
            if let Some(src) = get_face_uvs(fi) {
                let k = src.len();
                let mut avg = [0.0f32; 2];
                for uv in src {
                    avg[0] += uv[0];
                    avg[1] += uv[1];
                }
                let inv = 1.0 / k.max(1) as f32;
                let favg = [avg[0] * inv, avg[1] * inv];
                for ci in 0..k {
                    let c = src[ci];
                    let n = src[(ci + 1) % k];
                    let p = src[(ci + k - 1) % k];
                    out.push(vec![
                        c,
                        [(c[0] + n[0]) * 0.5, (c[1] + n[1]) * 0.5],
                        favg,
                        [(p[0] + c[0]) * 0.5, (p[1] + c[1]) * 0.5],
                    ]);
                }
            } else {
                out.extend(std::iter::repeat_with(Vec::new).take(f.verts.len()));
            }
        }
        return out;
    }

    let (face_uids, uid_uv, face_avgs) = collect_uv_chart_verts(mesh, &get_face_uvs);
    let nu = uid_uv.len();
    let mut directed: std::collections::HashMap<(usize, usize), Vec<usize>> =
        std::collections::HashMap::new();
    let mut u_face_sum = vec![[0.0f64; 2]; nu];
    let mut u_face_cnt = vec![0u32; nu];
    for (fi, fuids) in face_uids.iter().enumerate() {
        let k = fuids.len();
        for ci in 0..k {
            let a = fuids[ci];
            let b = fuids[(ci + 1) % k];
            u_face_sum[a][0] += face_avgs[fi][0];
            u_face_sum[a][1] += face_avgs[fi][1];
            u_face_cnt[a] += 1;
            directed.entry((a, b)).or_default().push(fi);
        }
    }

    let mut edge_mid_pos: std::collections::HashMap<(usize, usize), [f64; 2]> =
        std::collections::HashMap::new();
    let mut u_edge_sum = vec![[0.0f64; 2]; nu];
    let mut u_edge_cnt = vec![0u32; nu];
    let mut u_bnd_sum = vec![[0.0f64; 2]; nu];
    let mut u_bnd_cnt = vec![0u32; nu];

    for (&(a, b), fs_ab) in &directed {
        if a > b && directed.contains_key(&(b, a)) {
            continue;
        }
        let fs_ba = directed.get(&(b, a));
        let key = if a < b { (a, b) } else { (b, a) };
        let pa = uid_uv[a];
        let pb = uid_uv[b];
        let raw_mid = [(pa[0] + pb[0]) * 0.5, (pa[1] + pb[1]) * 0.5];
        u_edge_sum[a][0] += raw_mid[0];
        u_edge_sum[a][1] += raw_mid[1];
        u_edge_cnt[a] += 1;
        u_edge_sum[b][0] += raw_mid[0];
        u_edge_sum[b][1] += raw_mid[1];
        u_edge_cnt[b] += 1;

        if fs_ab.len() == 1 && fs_ba.is_some_and(|v| v.len() == 1) {
            let f0 = fs_ab[0];
            let f1 = fs_ba.unwrap()[0];
            edge_mid_pos.insert(
                key,
                [
                    0.25 * (pa[0] + pb[0] + face_avgs[f0][0] + face_avgs[f1][0]),
                    0.25 * (pa[1] + pb[1] + face_avgs[f0][1] + face_avgs[f1][1]),
                ],
            );
        } else {
            edge_mid_pos.insert(key, raw_mid);
            u_bnd_sum[a][0] += pb[0];
            u_bnd_sum[a][1] += pb[1];
            u_bnd_cnt[a] += 1;
            u_bnd_sum[b][0] += pa[0];
            u_bnd_sum[b][1] += pa[1];
            u_bnd_cnt[b] += 1;
        }
    }

    let mut new_uid_uv = uid_uv.clone();
    for u in 0..nu {
        let p = uid_uv[u];
        if u_bnd_cnt[u] > 0 {
            let smooth_bnd = match uv_smooth {
                SubsurfUvSmooth::KeepBoundaries => false,
                SubsurfUvSmooth::KeepCorners => u_bnd_cnt[u] == 2 && u_face_cnt[u] >= 2,
                SubsurfUvSmooth::All => u_bnd_cnt[u] == 2,
                SubsurfUvSmooth::None => false,
            };
            if smooth_bnd {
                new_uid_uv[u] = [
                    (u_bnd_sum[u][0] + 6.0 * p[0]) * 0.125,
                    (u_bnd_sum[u][1] + 6.0 * p[1]) * 0.125,
                ];
            }
        } else if u_face_cnt[u] > 0 && u_edge_cnt[u] == u_face_cnt[u] {
            let n = u_face_cnt[u] as f64;
            let inv = 1.0 / n;
            let q = [u_face_sum[u][0] * inv, u_face_sum[u][1] * inv];
            let r = [u_edge_sum[u][0] * inv, u_edge_sum[u][1] * inv];
            new_uid_uv[u] = [
                (q[0] + 2.0 * r[0] + (n - 3.0) * p[0]) * inv,
                (q[1] + 2.0 * r[1] + (n - 3.0) * p[1]) * inv,
            ];
        }
    }

    let mut out = Vec::with_capacity(total_corners);
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fuids = &face_uids[fi];
        if fuids.is_empty() {
            out.extend(std::iter::repeat_with(Vec::new).take(f.verts.len()));
            continue;
        }
        let k = fuids.len();
        let favg = [face_avgs[fi][0] as f32, face_avgs[fi][1] as f32];
        for ci in 0..k {
            let u_cur = fuids[ci];
            let u_nxt = fuids[(ci + 1) % k];
            let u_prv = fuids[(ci + k - 1) % k];
            let kn = if u_cur < u_nxt { (u_cur, u_nxt) } else { (u_nxt, u_cur) };
            let kp = if u_prv < u_cur { (u_prv, u_cur) } else { (u_cur, u_prv) };
            let c = [new_uid_uv[u_cur][0] as f32, new_uid_uv[u_cur][1] as f32];
            let en = edge_mid_pos[&kn];
            let ep = edge_mid_pos[&kp];
            out.push(vec![
                c,
                [en[0] as f32, en[1] as f32],
                favg,
                [ep[0] as f32, ep[1] as f32],
            ]);
        }
    }
    out
}

fn limit_smooth_uv_channel<'a>(
    mesh: &PolyMesh,
    get_face_uvs: impl Fn(usize) -> Option<&'a [[f32; 2]]>,
    uv_smooth: SubsurfUvSmooth,
) -> Vec<Vec<[f32; 2]>> {
    let (face_uids, uid_uv, _) = collect_uv_chart_verts(mesh, &get_face_uvs);
    let nu = uid_uv.len();
    let mut u_diag_sum = vec![[0.0f64; 2]; nu];
    let mut u_diag_cnt = vec![0u32; nu];
    let mut u_face_cnt = vec![0u32; nu];
    let mut directed: std::collections::HashMap<(usize, usize), u32> =
        std::collections::HashMap::new();
    for (fi, fuids) in face_uids.iter().enumerate() {
        let k = fuids.len();
        if k == 0 {
            continue;
        }
        let fc = if k != 4 {
            let mut s = [0.0f64; 2];
            for &u in fuids {
                s[0] += uid_uv[u][0];
                s[1] += uid_uv[u][1];
            }
            [s[0] / k as f64, s[1] / k as f64]
        } else {
            [0.0, 0.0]
        };
        let _ = fi;
        for ci in 0..k {
            let u = fuids[ci];
            let v = fuids[(ci + 1) % k];
            u_face_cnt[u] += 1;
            if k == 4 {
                let d = uid_uv[fuids[(ci + 2) % 4]];
                u_diag_sum[u][0] += d[0];
                u_diag_sum[u][1] += d[1];
            } else {
                u_diag_sum[u][0] += fc[0];
                u_diag_sum[u][1] += fc[1];
            }
            u_diag_cnt[u] += 1;
            *directed.entry((u, v)).or_insert(0) += 1;
        }
    }

    let mut u_nbr_sum = vec![[0.0f64; 2]; nu];
    let mut u_edge_cnt = vec![0u32; nu];
    let mut u_bnd_sum = vec![[0.0f64; 2]; nu];
    let mut u_bnd_cnt = vec![0u32; nu];
    for (&(a, b), &c_ab) in &directed {
        if a > b && directed.contains_key(&(b, a)) {
            continue;
        }
        let c_ba = directed.get(&(b, a)).copied().unwrap_or(0);
        let pa = uid_uv[a];
        let pb = uid_uv[b];
        u_nbr_sum[a][0] += pb[0];
        u_nbr_sum[a][1] += pb[1];
        u_edge_cnt[a] += 1;
        u_nbr_sum[b][0] += pa[0];
        u_nbr_sum[b][1] += pa[1];
        u_edge_cnt[b] += 1;
        if !(c_ab == 1 && c_ba == 1) {
            u_bnd_sum[a][0] += pb[0];
            u_bnd_sum[a][1] += pb[1];
            u_bnd_cnt[a] += 1;
            u_bnd_sum[b][0] += pa[0];
            u_bnd_sum[b][1] += pa[1];
            u_bnd_cnt[b] += 1;
        }
    }

    let mut lim_uv = uid_uv.clone();
    for u in 0..nu {
        let p = uid_uv[u];
        if u_bnd_cnt[u] > 0 {
            let smooth_bnd = match uv_smooth {
                SubsurfUvSmooth::KeepBoundaries => false,
                SubsurfUvSmooth::KeepCorners => u_bnd_cnt[u] == 2 && u_face_cnt[u] >= 2,
                SubsurfUvSmooth::All => u_bnd_cnt[u] == 2,
                SubsurfUvSmooth::None => false,
            };
            if smooth_bnd {
                lim_uv[u] = [
                    (p[0] * 4.0 + u_bnd_sum[u][0]) / 6.0,
                    (p[1] * 4.0 + u_bnd_sum[u][1]) / 6.0,
                ];
            }
        } else if u_diag_cnt[u] >= 3 && u_edge_cnt[u] == u_diag_cnt[u] {
            let n = u_diag_cnt[u] as f64;
            let inv = 1.0 / (n * (n + 5.0));
            lim_uv[u] = [
                (p[0] * n * n + 4.0 * u_nbr_sum[u][0] + u_diag_sum[u][0]) * inv,
                (p[1] * n * n + 4.0 * u_nbr_sum[u][1] + u_diag_sum[u][1]) * inv,
            ];
        }
    }

    face_uids
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|u| [lim_uv[u][0] as f32, lim_uv[u][1] as f32])
                .collect()
        })
        .collect()
}

/// Project vertices of a subdivided quad cage onto their exact OpenSubdiv/Halstead
/// Catmull-Clark Limit Surface positions:
/// - Smooth interior vertex (`valence = n`): `(n^2 * v + 4 * sum(edge_nbrs) + sum(opp_diags)) / (n*(n+5))`
/// - General manifold non-quad faces (audit C5): face centroid approximates diagonal term
/// - Boundary / crease curve (`2` sharp edges): `(n0 + 4*v + n1) / 6` (gated by `boundary_smooth`)
/// - Dart (`1` sharp edge, audit C6): smooth rule (never frozen)
/// - Sharp corner (`>= 3` sharp edges or vertex crease): pinned exact vertex.
fn apply_catmull_clark_limit_surface(
    mesh: &PolyMesh,
    sharpness: &BTreeMap<(usize, usize), f64>,
    vert_sharpness: &BTreeMap<usize, f64>,
    opts: &SubsurfOptions,
) -> PolyMesh {
    let nv = mesh.verts.len();
    let nf = mesh.faces.len();
    if nv == 0 || nf == 0 {
        return mesh.clone();
    }
    let mut half_edges: Vec<(u64, u32)> = Vec::with_capacity(nf * 4);
    let mut v_diag_sum = vec![Vec3::ZERO; nv];
    let mut v_diag_cnt = vec![0u32; nv];
    let mut v_face_cnt = vec![0u32; nv];

    for (fi, f) in mesh.faces.iter().enumerate() {
        let k = f.verts.len();
        let fc = if k != 4 && k > 0 {
            let mut s = Vec3::ZERO;
            for &vi in &f.verts {
                s += mesh.verts[vi];
            }
            s / k as f64
        } else {
            Vec3::ZERO
        };
        for ci in 0..k {
            let vi = f.verts[ci];
            let vj = f.verts[(ci + 1) % k];
            v_face_cnt[vi] += 1;
            if k == 4 {
                let d_opp = f.verts[(ci + 2) % 4];
                v_diag_sum[vi] += mesh.verts[d_opp];
                v_diag_cnt[vi] += 1;
            } else if k > 0 {
                // Audit C5: allow smooth limit on general manifold polygons via face centroid.
                v_diag_sum[vi] += fc;
                v_diag_cnt[vi] += 1;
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
    let mut v_sharp_alpha = vec![0.0f64; nv];
    let mut v_open_bnd_cnt = vec![0u32; nv];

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
        let edge_alpha = if run == 2 {
            sharpness.get(&(u, v)).copied().unwrap_or(0.0).clamp(0.0, 1.0)
        } else {
            v_open_bnd_cnt[u] += 1;
            v_open_bnd_cnt[v] += 1;
            1.0
        };
        v_nbr_sum[u] += mesh.verts[v];
        v_edge_cnt[u] += 1;
        v_nbr_sum[v] += mesh.verts[u];
        v_edge_cnt[v] += 1;
        if edge_alpha > 1e-6 {
            v_sharp_sum[u] += mesh.verts[v];
            v_sharp_cnt[u] += 1;
            v_sharp_alpha[u] += edge_alpha;
            v_sharp_sum[v] += mesh.verts[u];
            v_sharp_cnt[v] += 1;
            v_sharp_alpha[v] += edge_alpha;
        }
        i = j;
    }

    let mut out = mesh.clone();
    for vi in 0..nv {
        let p = mesh.verts[vi];
        let smooth_lim = if v_diag_cnt[vi] >= 3 && v_edge_cnt[vi] == v_diag_cnt[vi] {
            let n = v_diag_cnt[vi] as f64;
            (p * (n * n) + v_nbr_sum[vi] * 4.0 + v_diag_sum[vi]) / (n * (n + 5.0))
        } else {
            p
        };
        let mut lim = if opts.boundary_smooth == SubsurfBoundarySmooth::KeepCorners
            && v_open_bnd_cnt[vi] > 0
            && v_face_cnt[vi] <= 1
        {
            p
        } else if v_sharp_cnt[vi] >= 3 {
            let alpha = (v_sharp_alpha[vi] / v_sharp_cnt[vi] as f64).clamp(0.0, 1.0);
            smooth_lim * (1.0 - alpha) + p * alpha
        } else if v_sharp_cnt[vi] == 2 {
            let crease_lim = (p * 4.0 + v_sharp_sum[vi]) * (1.0 / 6.0);
            let alpha = (v_sharp_alpha[vi] / 2.0).clamp(0.0, 1.0);
            smooth_lim * (1.0 - alpha) + crease_lim * alpha
        } else {
            // 0 or 1 sharp edge (dart vertex, audit C6) uses smooth limit rule!
            smooth_lim
        };
        if let Some(&vs) = vert_sharpness.get(&vi) {
            let va = vs.clamp(0.0, 1.0);
            lim = lim * (1.0 - va) + p * va;
        }
        out.verts[vi] = lim;
    }
    if opts.uv_smooth != SubsurfUvSmooth::None {
        let lim_uvs = limit_smooth_uv_channel(
            mesh,
            |fi| {
                let f = &mesh.faces[fi];
                (f.uvs.len() == f.verts.len() && !f.uvs.is_empty()).then(|| f.uvs.as_slice())
            },
            opts.uv_smooth,
        );
        for (fi, uvs) in lim_uvs.into_iter().enumerate() {
            if !uvs.is_empty() {
                out.faces[fi].uvs = uvs;
            }
        }
        let layer_names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
        for name in layer_names {
            let layer = &mesh.uv_layers[&name];
            let lim_rows = limit_smooth_uv_channel(
                mesh,
                |fi| {
                    layer
                        .get(fi)
                        .filter(|r| r.len() == mesh.faces[fi].verts.len() && !r.is_empty())
                        .map(|r| r.as_slice())
                },
                opts.uv_smooth,
            );
            out.uv_layers.insert(name, lim_rows);
        }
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

