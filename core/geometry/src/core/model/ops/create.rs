//! BMesh-style operators: create (`geometry::core::model::ops::create`, parity G39 split).

use super::*;

/// Appends new vertices and faces built from them (Blender BMesh `create`).
/// Face indices refer to the `verts` slice; faces need ≥3 distinct indices.
pub fn create_geometry(
    mesh: &PolyMesh,
    verts: &[Vec3],
    faces: &[Vec<usize>],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let base = mesh.verts.len();
    let mut out = mesh.clone();
    for v in verts {
        out.verts.push(*v);
    }
    for (fi, f) in faces.iter().enumerate() {
        if f.len() < 3 {
            return Err(format!("[CHECK] create_geometry face {fi} has fewer than 3 verts"));
        }
        let mut mapped: Vec<usize> = Vec::new();
        for &vi in f {
            if vi >= verts.len() {
                return Err(format!(
                    "[CHECK] create_geometry face {fi} index {vi} out of range ({} new verts)",
                    verts.len()
                ));
            }
            mapped.push(base + vi);
        }
        let Some(clean) = op_clean_loop(mapped) else {
            return Err(format!("[CHECK] create_geometry face {fi} is degenerate"));
        };
        out.add_face(clean, op_id, None);
    }
    Ok(out)
}
/// Appends a regular grid surface spanning `origin`, `origin + u_span`,
/// `origin + v_span` (Blender BMesh `fill_grid` region equivalent).
pub fn fill_grid(
    mesh: &PolyMesh,
    origin: Vec3,
    u_span: Vec3,
    v_span: Vec3,
    res_x: usize,
    res_y: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let rx = res_x.clamp(1, 256);
    let ry = res_y.clamp(1, 256);
    let mut out = mesh.clone();
    let base = out.verts.len();
    for iy in 0..=ry {
        for ix in 0..=rx {
            let p = origin
                + u_span * (ix as f64 / rx as f64)
                + v_span * (iy as f64 / ry as f64);
            out.verts.push(p);
        }
    }
    let idx = |ix: usize, iy: usize| base + iy * (rx + 1) + ix;
    for iy in 0..ry {
        for ix in 0..rx {
            out.add_face(
                smallvec![idx(ix, iy), idx(ix + 1, iy), idx(ix + 1, iy + 1), idx(ix, iy + 1)],
                op_id,
                None,
            );
        }
    }
    Ok(out)
}
/// Creates a primitive mesh (Blender BMesh `primitive`): "cube", "uv_sphere",
/// "ico_sphere" (true icosahedral sphere, Blender default subdivisions=2), "cylinder",
/// "cone", "torus", "plane" (grid), "circle" (fan disc). `size` is the
/// overall size/diameter scale; `segments` is the radial/grid resolution
/// (for "ico_sphere" it is the Blender subdivisions level, clamped 1..=6).
pub fn primitive_mesh(
    kind: &str,
    size: f64,
    segments: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    primitive_mesh_ex(kind, size, segments, true, false, false, op_id)
}

/// Primitive mesh with Blender cap/UV options (audit A27 residual):
/// cap_ends/cap_tris apply to cylinder/cone; calc_uvs generates
/// per-corner UVs (ico_sphere gets spherical UVs from positions).
/// Legacy primitive_mesh delegates with Blender cap defaults and no UVs
/// to preserve existing consumer behavior.
pub fn primitive_mesh_ex(
    kind: &str,
    size: f64,
    segments: usize,
    cap_ends: bool,
    cap_tris: bool,
    calc_uvs: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    use crate::core::model::primitives::{
        make_box_ex, make_cone_ex, make_sphere_ex, make_torus_ex,
    };
    // Audit A27 residual: invalid size previously defaulted to 1.0 and
    // segments 0 clamped up — both masked caller bugs as geometry.
    if !size.is_finite() || size <= 0.0 {
        return Err(format!(
            "[CHECK] primitive_mesh size must be finite and > 0 (got {size})"
        ));
    }
    if segments == 0 {
        return Err("[CHECK] primitive_mesh segments must be at least 1".into());
    }
    let segs = segments.clamp(3, 256);
    match kind.trim().to_ascii_lowercase().as_str() {
        "cube" | "box" => make_box_ex(size, size, size, calc_uvs, op_id),
        "uv_sphere" | "uvsphere" | "sphere" => {
            make_sphere_ex(size * 0.5, segs, (segs / 2).max(2), calc_uvs, op_id)
        }
        // Audit A27: `segments` is the Blender subdivisions level here
        // (1 = base icosahedron, 2 = 42 verts, ...); the GeoNodes helper
        // counts refinement iterations (0-based), hence level-1 (capped 5).
        "ico_sphere" | "icosphere" => {
            let level = segments.clamp(1, 6);
            let mut m = crate::nodes::graph::icosphere_mesh(size * 0.5, level - 1);
            if calc_uvs {
                let r = size * 0.5;
                for f in &mut m.faces {
                    f.uvs = f
                        .verts
                        .iter()
                        .map(|&vi| {
                            let p = m.verts[vi];
                            if p.len_sq() < 1e-24 || r <= 1e-12 {
                                [0.5, 0.5]
                            } else {
                                let u = (p.y.atan2(p.x) / std::f64::consts::TAU).rem_euclid(1.0);
                                let v = (p.z / r).clamp(-1.0, 1.0).acos() / std::f64::consts::PI;
                                [u as f32, (1.0 - v) as f32]
                            }
                        })
                        .collect();
                }
            }
            Ok(m)
        }
        "cylinder" => {
            make_cone_ex(size * 0.5, size * 0.5, size, segs, cap_ends, cap_tris, calc_uvs, op_id)
        }
        "cone" => make_cone_ex(size * 0.5, 0.0, size, segs, cap_ends, cap_tris, calc_uvs, op_id),
        "torus" => make_torus_ex(size * 0.35, size * 0.15, segs, (segs / 2).max(3), calc_uvs, op_id),
        "plane" => {
            let mut out = PolyMesh::new();
            let base = 0usize;
            for iy in 0..=segs {
                for ix in 0..=segs {
                    let u = ix as f64 / segs as f64 - 0.5;
                    let v = iy as f64 / segs as f64 - 0.5;
                    out.verts.push(Vec3::new(u * size, v * size, 0.0));
                }
            }
            let idx = |ix: usize, iy: usize| base + iy * (segs + 1) + ix;
            for iy in 0..segs {
                for ix in 0..segs {
                    let fi = out.add_face(
                        smallvec![idx(ix, iy), idx(ix + 1, iy), idx(ix + 1, iy + 1), idx(ix, iy + 1)],
                        op_id,
                        None,
                    );
                    if calc_uvs {
                        let u0 = ix as f32 / segs as f32;
                        let u1 = (ix + 1) as f32 / segs as f32;
                        let v0 = iy as f32 / segs as f32;
                        let v1 = (iy + 1) as f32 / segs as f32;
                        out.faces[fi].uvs = vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
                    }
                }
            }
            Ok(out)
        }
        "circle" | "disc" => {
            let mut out = PolyMesh::new();
            out.verts.push(Vec3::ZERO);
            for i in 0..segs {
                let a = std::f64::consts::TAU * i as f64 / segs as f64;
                out.verts
                    .push(Vec3::new(size * 0.5 * a.cos(), size * 0.5 * a.sin(), 0.0));
            }
            for i in 0..segs {
                let a = 1 + i;
                let b = 1 + (i + 1) % segs;
                let fi = out.add_face(smallvec![0, a, b], op_id, None);
                if calc_uvs {
                    let ring_uv = |k: usize| -> [f32; 2] {
                        let ang = std::f64::consts::TAU * ((k - 1) as f64) / segs as f64;
                        [0.5 + 0.5 * ang.cos() as f32, 0.5 + 0.5 * ang.sin() as f32]
                    };
                    out.faces[fi].uvs = vec![[0.5, 0.5], ring_uv(a), ring_uv(b)];
                }
            }
            Ok(out)
        }
        other => Err(format!("[CHECK] primitive_mesh kind '{other}' unsupported")),
    }
}
/// Duplicates selected faces translated by `offset` (Blender BMesh `dupe`).
pub fn dupe_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    offset: Vec3,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    for &fi in &selected {
        let face = mesh.faces[fi].clone();
        let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
        let mut new_verts: Vec<usize> = Vec::new();
        for &vi in &face.verts {
            let ni = *remap.entry(vi).or_insert_with(|| {
                out.verts.push(mesh.verts[vi] + offset);
                out.verts.len() - 1
            });
            new_verts.push(ni);
        }
        let uv_map = op_uv_map(&face);
        // New verts inherit source UVs through the map keyed by old indices:
        // rebuild map by position instead.
        let mut nf = face.clone();
        nf.verts = new_verts.into_iter().collect();
        nf.op_id = op_id;
        if face.uvs.len() == face.verts.len() {
            nf.uvs = face.uvs.clone();
        }
        out.faces.push(nf);
        let _ = uv_map;
    }
    Ok(out)
}
/// Builds the convex hull of the given vertices as a new appended shell
/// (Blender BMesh `hull`): extremal triangles whose plane keeps every
/// selected point on the inner side. Selected set is capped for the
/// O(n⁴) extremal test.
pub fn hull_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if vert_indices.len() < 4 {
        return Err("[CHECK] hull_verts needs at least 4 vertices".into());
    }
    if vert_indices.len() > 200 {
        return Err("[CHECK] hull_verts selection exceeds 200 verts (extremal hull cap)".into());
    }
    let mut verts: Vec<usize> = vert_indices.to_vec();
    verts.sort_unstable();
    verts.dedup();
    for &vi in &verts {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] hull_verts index {vi} out of range"));
        }
    }
    let mut out = mesh.clone();
    let mut added: BTreeSet<[usize; 3]> = BTreeSet::new();
    let n = verts.len();
    for i in 0..n {
        for j in (i + 1)..n {
            for k in (j + 1)..n {
                let (a, b, c) = (verts[i], verts[j], verts[k]);
                let pa = mesh.verts[a];
                let pb = mesh.verts[b];
                let pc = mesh.verts[c];
                let n_raw = (pb - pa).cross(pc - pa);
                if n_raw.len() <= 1e-15 {
                    continue;
                }
                let mut all_inner = true;
                let mut all_outer = true;
                for &vi in &verts {
                    if vi == a || vi == b || vi == c {
                        continue;
                    }
                    let d = (mesh.verts[vi] - pa).dot(n_raw);
                    if d > 1e-9 {
                        all_inner = false;
                    }
                    if d < -1e-9 {
                        all_outer = false;
                    }
                }
                if all_inner || all_outer {
                    let mut tri = [a, b, c];
                    if all_outer {
                        tri.swap(1, 2);
                    }
                    let mut sorted = tri;
                    sorted.sort_unstable();
                    if added.insert(sorted) {
                        out.add_face(smallvec![tri[0], tri[1], tri[2]], op_id, None);
                    }
                }
            }
        }
    }
    if added.is_empty() {
        return Err("[CHECK] hull_verts found no extremal faces (degenerate selection)".into());
    }
    Ok(out)
}
