//! Wavefront (.obj + companion .mtl) export.
use crate::mesh::PolyMesh;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Engine Z-up -> OBJ file space (audit F2): Blender's OBJ exporter
/// defaults are forward=-Z, up=+Y, mapping `(x, y, z)` to
/// `(x, z, -y)` (proper rotation; verified against Blender 5.3.1).
fn engine_to_obj(v: crate::math::Vec3) -> (f64, f64, f64) {
    (v.x, v.z, -v.y)
}

fn sanitize_name(raw: &str, fallback: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect();
    if s.is_empty() {
        fallback.to_owned()
    } else {
        s
    }
}

fn has_non_default_materials(mesh: &PolyMesh) -> bool {
    !mesh.materials.is_empty()
        && (mesh.materials.len() > 1 || mesh.materials[0].name != "default")
}

fn write_mtl_materials_bytes(materials: &[crate::mesh::Material]) -> Result<Option<Vec<u8>>, String> {
    if materials.is_empty() || (materials.len() == 1 && materials[0].name == "default") {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(materials.len() * 128);
    writeln!(out, "# Material library exported by Aetheria").map_err(|e| e.to_string())?;
    for (idx, mat) in materials.iter().enumerate() {
        let name = sanitize_name(&mat.name, &format!("mat_{idx}"));
        writeln!(out, "newmtl {name}").map_err(|e| e.to_string())?;
        writeln!(out, "Kd {:.6} {:.6} {:.6}", mat.color[0], mat.color[1], mat.color[2])
            .map_err(|e| e.to_string())?;
        writeln!(out, "d {:.6}", mat.color[3]).map_err(|e| e.to_string())?;
        if mat.has_emissive() {
            writeln!(
                out,
                "Ke {:.6} {:.6} {:.6}",
                mat.emissive[0] * mat.emissive_strength,
                mat.emissive[1] * mat.emissive_strength,
                mat.emissive[2] * mat.emissive_strength
            )
            .map_err(|e| e.to_string())?;
        }
        writeln!(out, "Pm {:.6}", mat.metallic).map_err(|e| e.to_string())?;
        writeln!(out, "Pr {:.6}", mat.roughness).map_err(|e| e.to_string())?;
        writeln!(out, "Ni {:.6}", mat.ior).map_err(|e| e.to_string())?;
    }
    Ok(Some(out))
}

fn collect_vert_colors(mesh: &PolyMesh) -> Vec<Option<[f32; 4]>> {
    let has_vcols = !mesh.faces.is_empty()
        && mesh
            .faces
            .iter()
            .all(|f| !f.colors.is_empty() && f.colors.len() == f.verts.len());
    let mut vert_colors: Vec<Option<[f32; 4]>> = vec![None; mesh.verts.len()];
    if has_vcols {
        for f in &mesh.faces {
            for (&vi, &col) in f.verts.iter().zip(&f.colors) {
                vert_colors[vi].get_or_insert(col);
            }
        }
    }
    vert_colors
}

/// Build companion `.mtl` bytes for `mesh` materials (or `None` when empty/only default).
pub fn write_mtl_bytes(mesh: &PolyMesh) -> Result<Option<Vec<u8>>, String> {
    if !has_non_default_materials(mesh) {
        return Ok(None);
    }
    write_mtl_materials_bytes(&mesh.materials)
}

fn write_obj_bytes_inner(mesh: &PolyMesh, mtllib: Option<&str>) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(mesh.verts.len() * 48 + mesh.faces.len() * 40);
    writeln!(out, "# Exported by sculta-core 0.4").map_err(|e| e.to_string())?;
    if let Some(mtl) = mtllib {
        writeln!(out, "mtllib {mtl}").map_err(|e| e.to_string())?;
    }
    let vert_colors = collect_vert_colors(mesh);
    for (vi, v) in mesh.verts.iter().enumerate() {
        let (ox, oy, oz) = engine_to_obj(*v);
        if let Some(c) = vert_colors[vi] {
            writeln!(
                out,
                "v {:.6} {:.6} {:.6} {:.6} {:.6} {:.6}",
                ox, oy, oz, c[0], c[1], c[2]
            )
            .map_err(|e| e.to_string())?;
        } else {
            writeln!(out, "v {:.6} {:.6} {:.6}", ox, oy, oz).map_err(|e| e.to_string())?;
        }
    }

    // Deduplicate UVs (`vt`) while collecting per-face normal (`vn`) entries.
    let mut uv_map: BTreeMap<[i32; 2], usize> = BTreeMap::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut face_vt: Vec<Vec<usize>> = Vec::with_capacity(mesh.faces.len());
    for f in &mesh.faces {
        if f.uvs.len() == f.verts.len() && !f.uvs.is_empty() {
            let mut ids = Vec::with_capacity(f.uvs.len());
            for &uv in &f.uvs {
                let key = [(uv[0] * 1e6).round() as i32, (uv[1] * 1e6).round() as i32];
                let idx = *uv_map.entry(key).or_insert_with(|| {
                    uvs.push(uv);
                    uvs.len()
                });
                ids.push(idx);
            }
            face_vt.push(ids);
        } else {
            face_vt.push(Vec::new());
        }
    }
    for uv in &uvs {
        writeln!(out, "vt {:.6} {:.6}", uv[0], uv[1]).map_err(|e| e.to_string())?;
    }
    // Audit F6: per-corner split normals when stored (deduplicated by
    // value like UVs); otherwise the flat face normal per corner.
    let mut vn_map: BTreeMap<[i32; 3], usize> = BTreeMap::new();
    let mut vns: Vec<(f64, f64, f64)> = Vec::new();
    let mut face_vn: Vec<Vec<usize>> = Vec::with_capacity(mesh.faces.len());
    for fi in 0..mesh.faces.len() {
        let f = &mesh.faces[fi];
        let src: Vec<crate::math::Vec3> =
            if f.corner_normals.len() == f.verts.len() && !f.corner_normals.is_empty() {
                f.corner_normals.clone()
            } else {
                vec![mesh.face_normal(fi); f.verts.len()]
            };
        let mut ids = Vec::with_capacity(src.len());
        for n in src {
            let (ox, oy, oz) = engine_to_obj(n);
            let key = [
                (ox * 1e6).round() as i32,
                (oy * 1e6).round() as i32,
                (oz * 1e6).round() as i32,
            ];
            let idx = *vn_map.entry(key).or_insert_with(|| {
                vns.push((ox, oy, oz));
                vns.len()
            });
            ids.push(idx);
        }
        face_vn.push(ids);
    }
    for (ox, oy, oz) in &vns {
        writeln!(out, "vn {:.6} {:.6} {:.6}", ox, oy, oz).map_err(|e| e.to_string())?;
    }

    let emit_mats = has_non_default_materials(mesh);
    let track_smooth = !mesh.sharp_faces.is_empty() || mesh.smooth_angle_deg.is_some();
    let mut last_mat: Option<u16> = None;
    let mut last_smooth: Option<bool> = None;
    for (fi, face) in mesh.faces.iter().enumerate() {
        if emit_mats && last_mat != Some(face.mat_id) {
            let mname = mesh
                .materials
                .get(face.mat_id as usize)
                .map(|m| sanitize_name(&m.name, &format!("mat_{}", face.mat_id)))
                .unwrap_or_else(|| format!("mat_{}", face.mat_id));
            writeln!(out, "usemtl {mname}").map_err(|e| e.to_string())?;
            last_mat = Some(face.mat_id);
        }
        if track_smooth {
            let is_sm = !mesh.is_face_sharp(fi);
            if last_smooth != Some(is_sm) {
                writeln!(out, "s {}", if is_sm { "1" } else { "off" }).map_err(|e| e.to_string())?;
                last_smooth = Some(is_sm);
            }
        }
        let vt_ids = &face_vt[fi];
        write!(out, "f").map_err(|e| e.to_string())?;
        for (ci, &vi) in face.verts.iter().enumerate() {
            let vn_idx = face_vn[fi][ci];
            if let Some(&vt_idx) = vt_ids.get(ci) {
                write!(out, " {}/{}/{}", vi + 1, vt_idx, vn_idx).map_err(|e| e.to_string())?;
            } else {
                write!(out, " {}//{}", vi + 1, vn_idx).map_err(|e| e.to_string())?;
            }
        }
        writeln!(out).map_err(|e| e.to_string())?;
    }
    for &(a, b) in &mesh.loose_edges {
        if a < mesh.verts.len() && b < mesh.verts.len() && a != b {
            writeln!(out, "l {} {}", a + 1, b + 1).map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}

/// Export to Wavefront `.obj` bytes with companion `mtllib model.mtl` header when materials exist (`F14`).
pub fn write_obj_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    let mtllib = if has_non_default_materials(mesh) { Some("model.mtl") } else { None };
    write_obj_bytes_inner(mesh, mtllib)
}

/// Export `(obj_bytes, optional_mtl_bytes)` pair with synchronized `mtllib model.mtl` header (`F14`).
pub fn write_obj_with_mtl_bytes(mesh: &PolyMesh) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
    let mtl = write_mtl_bytes(mesh)?;
    let obj = write_obj_bytes_inner(mesh, mtl.as_ref().map(|_| "model.mtl"))?;
    Ok((obj, mtl))
}

/// Export a multi-object named scene to `(obj_bytes, optional_mtl_bytes)` with
/// synchronized `mtllib model.mtl`, `usemtl`, vertex colors, `s` smoothing groups,
/// `vt`, `vn`, and `l` loose edges (`G-F-IO-02`).
pub fn write_scene_obj_with_mtl_bytes(parts: &[(&str, &PolyMesh)]) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
    if parts.is_empty() {
        return Err("cannot export empty scene to OBJ".into());
    }
    let total_v: usize = parts.iter().map(|(_, m)| m.verts.len()).sum();
    let total_f: usize = parts.iter().map(|(_, m)| m.faces.len()).sum();
    if total_v == 0 || (total_f == 0 && parts.iter().all(|(_, m)| m.loose_edges.is_empty())) {
        return Err("scene had no non-empty meshes to export".into());
    }
    let mut scene_mats: Vec<crate::mesh::Material> = Vec::new();
    let mut mat_name_to_id: BTreeMap<String, usize> = BTreeMap::new();
    for &(_, mesh) in parts {
        if !has_non_default_materials(mesh) {
            continue;
        }
        for (idx, m) in mesh.materials.iter().enumerate() {
            let sname = sanitize_name(&m.name, &format!("mat_{idx}"));
            if !mat_name_to_id.contains_key(&sname) {
                mat_name_to_id.insert(sname, scene_mats.len());
                scene_mats.push(m.clone());
            }
        }
    }
    let mtl = write_mtl_materials_bytes(&scene_mats)?;

    let mut out = Vec::with_capacity(total_v * 40 + total_f * 32 + parts.len() * 24);
    writeln!(out, "# Exported by sculta-core 0.4 (multi-object scene)")
        .map_err(|e| e.to_string())?;
    if mtl.is_some() {
        writeln!(out, "mtllib model.mtl").map_err(|e| e.to_string())?;
    }
    let mut v_offset = 0usize;
    let mut vt_offset = 0usize;
    let mut vn_offset = 0usize;
    for &(name, mesh) in parts {
        if mesh.verts.is_empty() || (mesh.faces.is_empty() && mesh.loose_edges.is_empty()) {
            continue;
        }
        let clean_name = sanitize_name(name, "part");
        writeln!(out, "o {clean_name}").map_err(|e| e.to_string())?;
        let vert_colors = collect_vert_colors(mesh);
        for (vi, v) in mesh.verts.iter().enumerate() {
            let (ox, oy, oz) = engine_to_obj(*v);
            if let Some(c) = vert_colors[vi] {
                writeln!(
                    out,
                    "v {:.6} {:.6} {:.6} {:.6} {:.6} {:.6}",
                    ox, oy, oz, c[0], c[1], c[2]
                )
                .map_err(|e| e.to_string())?;
            } else {
                writeln!(out, "v {:.6} {:.6} {:.6}", ox, oy, oz).map_err(|e| e.to_string())?;
            }
        }
        let mut part_uvs = 0usize;
        for f in &mesh.faces {
            if f.uvs.len() == f.verts.len() {
                for &uv in &f.uvs {
                    writeln!(out, "vt {:.6} {:.6}", uv[0], uv[1]).map_err(|e| e.to_string())?;
                }
            }
        }
        // Audit F6: per-corner split normals when stored (part-local dedup).
        let mut part_vn_map: BTreeMap<[i32; 3], usize> = BTreeMap::new();
        let mut part_vns: Vec<(f64, f64, f64)> = Vec::new();
        let mut part_face_vn: Vec<Vec<usize>> = Vec::with_capacity(mesh.faces.len());
        for fi in 0..mesh.faces.len() {
            let f = &mesh.faces[fi];
            let src: Vec<crate::math::Vec3> =
                if f.corner_normals.len() == f.verts.len() && !f.corner_normals.is_empty() {
                    f.corner_normals.clone()
                } else {
                    vec![mesh.face_normal(fi); f.verts.len()]
                };
            let mut ids = Vec::with_capacity(src.len());
            for n in src {
                let (ox, oy, oz) = engine_to_obj(n);
                let key = [
                    (ox * 1e6).round() as i32,
                    (oy * 1e6).round() as i32,
                    (oz * 1e6).round() as i32,
                ];
                let idx = *part_vn_map.entry(key).or_insert_with(|| {
                    part_vns.push((ox, oy, oz));
                    part_vns.len()
                });
                ids.push(idx);
            }
            part_face_vn.push(ids);
        }
        for (ox, oy, oz) in &part_vns {
            writeln!(out, "vn {:.6} {:.6} {:.6}", ox, oy, oz).map_err(|e| e.to_string())?;
        }
        let emit_mats = has_non_default_materials(mesh);
        let track_smooth = !mesh.sharp_faces.is_empty() || mesh.smooth_angle_deg.is_some();
        let mut last_mat: Option<String> = None;
        let mut last_smooth: Option<bool> = None;
        for (fi, face) in mesh.faces.iter().enumerate() {
            if emit_mats {
                let mname = mesh
                    .materials
                    .get(face.mat_id as usize)
                    .map(|m| sanitize_name(&m.name, &format!("mat_{}", face.mat_id)))
                    .unwrap_or_else(|| format!("mat_{}", face.mat_id));
                if last_mat.as_deref() != Some(mname.as_str()) {
                    writeln!(out, "usemtl {mname}").map_err(|e| e.to_string())?;
                    last_mat = Some(mname);
                }
            }
            if track_smooth {
                let is_sm = !mesh.is_face_sharp(fi);
                if last_smooth != Some(is_sm) {
                    writeln!(out, "s {}", if is_sm { "1" } else { "off" }).map_err(|e| e.to_string())?;
                    last_smooth = Some(is_sm);
                }
            }
            let has_uv = face.uvs.len() == face.verts.len() && !face.uvs.is_empty();
            write!(out, "f").map_err(|e| e.to_string())?;
            for (ci, &vi) in face.verts.iter().enumerate() {
                let vn_idx = vn_offset + part_face_vn[fi][ci];
                if has_uv {
                    part_uvs += 1;
                    write!(out, " {}/{}/{}", v_offset + vi + 1, vt_offset + part_uvs, vn_idx)
                        .map_err(|e| e.to_string())?;
                } else {
                    write!(out, " {}//{}", v_offset + vi + 1, vn_idx)
                        .map_err(|e| e.to_string())?;
                }
            }
            writeln!(out).map_err(|e| e.to_string())?;
        }
        for &(a, b) in &mesh.loose_edges {
            if a < mesh.verts.len() && b < mesh.verts.len() && a != b {
                writeln!(out, "l {} {}", v_offset + a + 1, v_offset + b + 1)
                    .map_err(|e| e.to_string())?;
            }
        }
        v_offset += mesh.verts.len();
        vt_offset += part_uvs;
        vn_offset += part_vns.len();
    }
    Ok((out, mtl))
}

/// Export a multi-object named scene to Wavefront `.obj` bytes with `o <name>`, `mtllib`/`usemtl`, vertex colors, `vt`, and `vn`.
pub fn write_scene_obj_bytes(parts: &[(&str, &PolyMesh)]) -> Result<Vec<u8>, String> {
    write_scene_obj_with_mtl_bytes(parts).map(|(obj, _)| obj)
}

pub fn write_obj(mesh: &PolyMesh, path: &Path) -> Result<(), String> {
    let mtl_data = write_mtl_bytes(mesh)?;
    let mtl_filename = mtl_data.as_ref().and_then(|_| {
        let stem = path.file_stem()?.to_str()?;
        Some(format!("{stem}.mtl"))
    });
    let bytes = write_obj_bytes_inner(mesh, mtl_filename.as_deref())?;
    let f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut w = BufWriter::new(f);
    w.write_all(&bytes).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())?;
    if let (Some(mtl_bytes), Some(mtl_name)) = (mtl_data, mtl_filename) {
        let mtl_path = path.with_file_name(mtl_name);
        std::fs::write(&mtl_path, mtl_bytes)
            .map_err(|e| format!("write {}: {e}", mtl_path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_obj_preserves_mtl_colors_smoothing_and_loose_edges() {
        let mut m = crate::core::primitives::make_box(1.0, 1.0, 1.0, 1);
        m.materials.push(crate::mesh::Material {
            name: "RedMat".into(),
            color: [0.9, 0.1, 0.1, 1.0],
            ..Default::default()
        });
        m.faces[0].mat_id = 1;
        m.sharp_faces.insert(0);
        for f in &mut m.faces {
            f.colors = vec![[0.2, 0.4, 0.6, 1.0]; f.verts.len()];
        }
        m.loose_edges.insert((0, 1));
        let (obj_bytes, mtl_opt) = write_scene_obj_with_mtl_bytes(&[("BoxPart", &m)]).unwrap();
        let obj = String::from_utf8(obj_bytes).unwrap();
        let mtl = String::from_utf8(mtl_opt.expect("mtl bytes")).unwrap();
        assert!(obj.contains("mtllib model.mtl"));
        assert!(obj.contains("usemtl RedMat"));
        assert!(obj.contains("s off") && obj.contains("s 1"));
        assert!(obj.contains("\nl 1 2\n") || obj.ends_with("\nl 1 2\n"));
        assert!(obj.contains("0.200000 0.400000 0.600000"));
        assert!(mtl.contains("newmtl RedMat"));
    }
}
