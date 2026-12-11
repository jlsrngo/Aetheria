//! Topology/surface modifiers (triangulate, edge split, shrinkwrap, multires, wireframe, decimate).
use crate::core::math::Vec3;
use crate::core::ops::subsurf_catmull_clark_creased;
use crate::core::PolyMesh;
use smallvec::smallvec;

use super::helpers::{closest_point_on_mesh, closest_point_on_triangle, local_vertex_normals};
use super::types::MultiresLayer;

pub(crate) fn apply_triangulate(mesh: &PolyMesh) -> PolyMesh {
    let mut out = mesh.clone();
    out.faces.clear();
    for face in &mesh.faces {
        if face.verts.len() <= 3 {
            out.faces.push(face.clone());
            continue;
        }
        for i in 1..face.verts.len() - 1 {
            let mut tri = face.clone();
            tri.verts = smallvec![face.verts[0], face.verts[i], face.verts[i + 1]];
            out.faces.push(tri);
        }
    }
    out
}

pub(crate) fn apply_edge_split(mesh: &PolyMesh, split_angle_deg: f64) -> PolyMesh {
    let normals = local_vertex_normals(mesh);
    let face_normal = |fi: usize| -> Vec3 {
        let face = &mesh.faces[fi];
        if face.verts.len() < 3 {
            return Vec3::Z;
        }
        let a = mesh.verts[face.verts[0]];
        let b = mesh.verts[face.verts[1]];
        let c = mesh.verts[face.verts[2]];
        let n = (b - a).cross(c - a);
        let len = n.len();
        if len > 1e-12 {
            n * (1.0 / len)
        } else {
            Vec3::Z
        }
    };
    // Corner ids in face-major order.
    let mut corner_offset = Vec::with_capacity(mesh.faces.len() + 1);
    let mut total = 0usize;
    for face in &mesh.faces {
        corner_offset.push(total);
        total += face.verts.len();
    }
    corner_offset.push(total);
    let mut parent: Vec<usize> = (0..total).collect();
    fn find(parent: &mut [usize], mut a: usize) -> usize {
        while parent[a] != a {
            let next = parent[a];
            parent[a] = parent[next];
            a = next;
        }
        a
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let (ra, rb) = (find(parent, a), find(parent, b));
        if ra != rb {
            parent[rb] = ra;
        }
    }
    // Map undirected edge -> corners at its endpoints.
    let mut edge_corners: std::collections::BTreeMap<(usize, usize), Vec<(usize, usize)>> =
        std::collections::BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        for ci in 0..m {
            let a = face.verts[ci];
            let b = face.verts[(ci + 1) % m];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_corners
                .entry(key)
                .or_default()
                .push((fi, corner_offset[fi] + ci));
        }
    }
    let threshold = split_angle_deg.to_radians().cos();
    for ((a, b), corners) in &edge_corners {
        if corners.len() != 2 {
            continue;
        }
        let (f1, c1) = corners[0];
        let (f2, c2) = corners[1];
        let dot = face_normal(f1).dot(face_normal(f2)).clamp(-1.0, 1.0);
        if dot >= threshold {
            // Smooth enough: weld the corner pairs at both endpoints.
            let next1 =
                corner_offset[f1] + (c1 - corner_offset[f1] + 1) % mesh.faces[f1].verts.len();
            let next2 =
                corner_offset[f2] + (c2 - corner_offset[f2] + 1) % mesh.faces[f2].verts.len();
            let _ = (a, b);
            union(&mut parent, c1, c2);
            union(&mut parent, next1, next2);
        }
    }
    let mut remap: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut out = mesh.clone();
    out.verts.clear();
    out.faces.clear();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let mut nf = face.clone();
        nf.verts = face
            .verts
            .iter()
            .enumerate()
            .map(|(ci, &vi)| {
                let corner = corner_offset[fi] + ci;
                let root = find(&mut parent, corner);
                *remap.entry(root).or_insert_with(|| {
                    verts.push(mesh.verts[vi]);
                    verts.len() - 1
                })
            })
            .collect();
        out.faces.push(nf);
    }
    out.verts = verts;
    let _ = normals;
    out
}

pub(crate) fn apply_shrinkwrap(mesh: &PolyMesh, target: &PolyMesh, offset: f64) -> PolyMesh {
    let mut out = mesh.clone();
    for v in out.verts.iter_mut() {
        if let Some(cp) = closest_point_on_mesh(target, *v) {
            let away = *v - cp;
            let dir = if away.len() > 1e-12 {
                away.normalized()
            } else {
                Vec3::Z
            };
            *v = cp + dir * offset.max(0.0);
        }
    }
    out
}

/// Multires with stored displacement layers (parity G35): Catmull-Clark to
/// `levels`, then add the matching layer's displacements × `strength`.
/// A layer whose length mismatches the subdivided vertex count is a
/// `[CHECK]` error (explicit failure for headless/LLM consumers, never silent).
pub(crate) fn apply_multires(
    mesh: &PolyMesh,
    layers: &[MultiresLayer],
    levels: usize,
    strength: f64,
    apply_displacements: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let lvl = levels.clamp(1, 3);
    let mut out = subsurf_catmull_clark_creased(mesh, lvl, None, op_id);
    if apply_displacements {
        if let Some(layer) = layers.iter().rev().find(|l| l.level == lvl) {
            if layer.displacements.len() != out.verts.len() {
                return Err(format!(
                    "[CHECK] Multires displacement layer level {lvl} has {} displacements but subdivided mesh has {} verts",
                    layer.displacements.len(),
                    out.verts.len()
                ));
            }
            let s = if strength.is_finite() { strength } else { 0.0 };
            for (v, d) in out.verts.iter_mut().zip(layer.displacements.iter()) {
                *v = *v + *d * s;
            }
        }
    }
    Ok(out)
}

/// Surface follow with a per-evaluation target snapshot (parity G35):
/// each vertex moves toward the closest point on the target surface plus
/// `offset` along that face's normal, blended by `factor` in [0, 1].
pub(crate) fn apply_surface(
    mesh: &PolyMesh,
    target: &PolyMesh,
    offset: f64,
    factor: f64,
) -> PolyMesh {
    let f = if factor.is_finite() {
        factor.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut out = mesh.clone();
    if f <= 0.0 {
        return out;
    }
    let off = if offset.is_finite() { offset } else { 0.0 };
    for v in out.verts.iter_mut() {
        let mut best: Option<(f64, Vec3, Vec3)> = None;
        for face in &target.faces {
            let m = face.verts.len();
            if m < 3 {
                continue;
            }
            let a0 = target.verts[face.verts[0]];
            let n_raw = (target.verts[face.verts[1]] - a0).cross(target.verts[face.verts[2]] - a0);
            let n = if n_raw.len() > 1e-15 {
                n_raw.normalized()
            } else {
                Vec3::Z
            };
            for i in 1..m - 1 {
                let a = target.verts[face.verts[0]];
                let b = target.verts[face.verts[i]];
                let c = target.verts[face.verts[i + 1]];
                let cp = closest_point_on_triangle(*v, a, b, c);
                let d = (*v - cp).len();
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, cp, n));
                }
            }
        }
        if let Some((_, cp, n)) = best {
            let desired = cp + n * off;
            *v = *v + (desired - *v) * f;
        }
    }
    out
}

/// Per-corner edited normals for NormalEdit modes (parity G35). Unknown
/// modes are a `[CHECK]` error; degenerate directions fall back to the
/// face normal (radial) or +Z (flatten axis).
pub(crate) fn normal_edit_corner_normals(
    mesh: &PolyMesh,
    mode: &str,
    center: [f64; 3],
    axis: [f64; 3],
) -> Result<Vec<Vec3>, String> {
    let mode_lc = mode.trim().to_ascii_lowercase();
    if !matches!(mode_lc.as_str(), "radial" | "flatten" | "face") {
        return Err(format!(
            "[CHECK] NormalEdit unknown mode '{mode}' (expected radial, flatten, or face)"
        ));
    }
    let axis_v = Vec3::new(axis[0], axis[1], axis[2]);
    let flat_dir = if axis_v.len() > 1e-15 {
        axis_v.normalized()
    } else {
        Vec3::Z
    };
    let center_v = Vec3::new(center[0], center[1], center[2]);
    let mut out = Vec::with_capacity(mesh.faces.iter().map(|f| f.verts.len()).sum());
    for face in &mesh.faces {
        let face_normal = if face.verts.len() >= 3 {
            let a = mesh.verts[face.verts[0]];
            let n = (mesh.verts[face.verts[1]] - a).cross(mesh.verts[face.verts[2]] - a);
            if n.len() > 1e-15 {
                n.normalized()
            } else {
                Vec3::Z
            }
        } else {
            Vec3::Z
        };
        for &vi in &face.verts {
            let n = match mode_lc.as_str() {
                "flatten" => flat_dir,
                "face" => face_normal,
                _ => {
                    let d = mesh.verts[vi] - center_v;
                    if d.len() > 1e-15 {
                        d.normalized()
                    } else {
                        face_normal
                    }
                }
            };
            out.push(n);
        }
    }
    Ok(out)
}

pub(crate) fn apply_wireframe(
    mesh: &PolyMesh,
    thickness: f64,
    offset: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !(thickness > 0.0 && thickness.is_finite()) || !offset.is_finite() {
        return Err("[CHECK] wireframe thickness must be positive/finite and offset finite".into());
    }
    use crate::core::model::primitives::make_box;
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    let normals = local_vertex_normals(mesh);
    for (a, b) in crate::core::attributes::mesh_edge_list(mesh) {
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        let dir = pb - pa;
        let len = dir.len();
        if len <= 1e-12 {
            continue;
        }
        let diru = dir * (1.0 / len);
        let reference = if diru.z.abs() > 0.9 { Vec3::X } else { Vec3::Z };
        let u = diru.cross(reference).normalized();
        let v = diru.cross(u);
        let center = (pa + pb) * 0.5 + (normals[a] + normals[b]) * (offset * thickness * 0.5);
        let mut beam = make_box(len, thickness, thickness, op_id);
        for vert in beam.verts.iter_mut() {
            *vert = center + diru * vert.x + u * vert.y + v * vert.z;
        }
        out.append_mesh(&beam);
    }
    Ok(out)
}

pub(crate) fn apply_decimate(mesh: &PolyMesh, ratio: f64, op_id: u32) -> PolyMesh {
    if mesh.verts.is_empty() || !(ratio > 0.0) {
        return mesh.clone();
    }
    let ratio = ratio.clamp(0.0, 1.0);
    if ratio >= 1.0 {
        return mesh.clone();
    }
    let (min, max) = {
        let mut mn = mesh.verts[0];
        let mut mx = mesh.verts[0];
        for v in &mesh.verts {
            mn.x = mn.x.min(v.x);
            mn.y = mn.y.min(v.y);
            mn.z = mn.z.min(v.z);
            mx.x = mx.x.max(v.x);
            mx.y = mx.y.max(v.y);
            mx.z = mx.z.max(v.z);
        }
        (mn, mx)
    };
    let span = (max - min).len().max(1e-9);
    let target = ((mesh.verts.len() as f64 * ratio).floor() as usize).max(4);
    let cell = span / (target as f64).cbrt();
    let mut cells: std::collections::BTreeMap<(i64, i64, i64), Vec<Vec3>> =
        std::collections::BTreeMap::new();
    let mut cluster_of: Vec<usize> = Vec::with_capacity(mesh.verts.len());
    let mut cluster_index: std::collections::BTreeMap<(i64, i64, i64), usize> =
        std::collections::BTreeMap::new();
    for v in &mesh.verts {
        let key = (
            ((v.x - min.x) / cell).floor() as i64,
            ((v.y - min.y) / cell).floor() as i64,
            ((v.z - min.z) / cell).floor() as i64,
        );
        let idx = *cluster_index.entry(key).or_insert_with(|| {
            cells.insert(key, Vec::new());
            // Compute index from map size would drift; use entry insertion order via len before insert.
            cells.len() - 1
        });
        // BTreeMap entry API gives no order index; cluster ids come from insertion sequence:
        // (recomputed below by storing per-key vector; ids assigned in first-seen order here)
        cluster_of.push(idx);
        cells.get_mut(&key).unwrap().push(*v);
    }
    // NOTE: cluster ids from BTreeMap entry order are not first-seen sequential in all cases;
    // rebuild deterministically: remap keys sorted (BTreeMap iteration order) to sequential ids.
    let sorted_keys: Vec<(i64, i64, i64)> = cells.keys().copied().collect();
    let mut remap_key: std::collections::BTreeMap<(i64, i64, i64), usize> =
        std::collections::BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    for (new_id, key) in sorted_keys.iter().enumerate() {
        remap_key.insert(*key, new_id);
        let members = &cells[key];
        let mut avg = Vec3::ZERO;
        for m in members {
            avg = avg + *m;
        }
        verts.push(avg * (1.0 / members.len() as f64));
    }
    // Recompute per-vertex cluster via the sorted remap.
    let cluster_of: Vec<usize> = mesh
        .verts
        .iter()
        .map(|v| {
            let key = (
                ((v.x - min.x) / cell).floor() as i64,
                ((v.y - min.y) / cell).floor() as i64,
                ((v.z - min.z) / cell).floor() as i64,
            );
            remap_key[&key]
        })
        .collect();
    let _ = cluster_of.len();

    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.verts = verts;
    let mut seen_faces: std::collections::BTreeSet<Vec<usize>> = std::collections::BTreeSet::new();
    for face in &mesh.faces {
        let mut mapped: Vec<usize> = Vec::new();
        for &vi in &face.verts {
            let ci = cluster_of[vi];
            if mapped.last() != Some(&ci) {
                mapped.push(ci);
            }
        }
        if mapped.len() >= 3 {
            // Drop degenerate wrap duplicates.
            if mapped.first() == mapped.last() {
                mapped.pop();
            }
        }
        if mapped.len() < 3 {
            continue;
        }
        let mut signature = mapped.clone();
        signature.sort_unstable();
        signature.dedup();
        if signature.len() < 3 || !seen_faces.insert(mapped.clone()) {
            continue;
        }
        let mut nf = face.clone();
        nf.verts = mapped.into_iter().collect();
        nf.op_id = op_id;
        out.faces.push(nf);
    }
    out
}

pub(crate) fn apply_explode(mesh: &PolyMesh, factor: f64) -> PolyMesh {
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let (_, normal) = {
            let a = mesh.verts[face.verts[0]];
            let b = mesh.verts[face.verts[1.min(face.verts.len() - 1)]];
            let c = mesh.verts[face.verts[2.min(face.verts.len() - 1)]];
            let n = (b - a).cross(c - a);
            let len = n.len();
            (
                a,
                if len > 1e-12 {
                    n * (1.0 / len)
                } else {
                    Vec3::Z
                },
            )
        };
        let hash = ((fi as u32).wrapping_mul(2654435761) % 1000) as f64 / 1000.0;
        let amount = factor * (0.25 + 0.75 * hash);
        let base = out.verts.len();
        let mut nf = face.clone();
        nf.verts = face
            .verts
            .iter()
            .map(|&vi| {
                out.verts.push(mesh.verts[vi] + normal * amount);
                base + out.verts.len() - base - 1
            })
            .collect();
        // Fix indices: pushed sequentially from base.
        let start = base;
        nf.verts = (0..face.verts.len()).map(|k| start + k).collect();
        out.faces.push(nf);
    }
    out
}

pub(crate) fn apply_skin(mesh: &PolyMesh, radius: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(radius > 0.0 && radius.is_finite()) {
        return Err("[CHECK] skin radius must be positive and finite".into());
    }
    use crate::core::model::primitives::make_sphere;
    let beams = apply_wireframe(mesh, radius * 2.0, 0.0, op_id)?;
    let mut out = beams;
    for v in &mesh.verts {
        let mut joint = make_sphere(radius, 12, 8, op_id);
        for vert in joint.verts.iter_mut() {
            *vert = *vert + *v;
        }
        out.append_mesh(&joint);
    }
    Ok(out)
}
