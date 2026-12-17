//! Pure-Rust, zero-external-crate 3D asset importers
//! (`.glb`, `.obj` + `.mtl`, `.ply`, `.stl`, `.fbx`, `.usd`/`.usda`/`.usdc`, `.abc`, `.3mf`, `.step`/`.stp`).
//! Designed for fast, deterministic headless server item processing & CAD round-tripping.

use super::alembic::read_alembic_ogawa_bytes;
use super::fbx::read_fbx_bytes_with_limits;
use super::ply::read_ply_bytes_with_limits;
use super::usd::{read_usd_bytes_with_limits, read_usd_bytes_with_options};
use crate::math::{Aabb, Vec3};
use crate::mesh::{Face, Material, PolyMesh};
use serde_json::Value;
use smallvec::SmallVec;
use std::collections::{HashMap, HashSet};
use std::path::Path;

const MAX_IMPORT_BYTES: usize = 256 * 1024 * 1024;
const MAX_IMPORT_FACES: usize = 5_000_000;

/// Configurable resource limits and axis options for mesh asset imports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportOptions {
    pub max_bytes: usize,
    pub max_faces: usize,
    pub yup: Option<bool>,
    /// Alembic/USD sample index to import (`0` = first sample, clamped
    /// to the last available).
    pub sample_index: usize,
    /// Automatically invert closed shells whose signed volume is negative (`F4`).
    /// Defaults to `false` to preserve imported face winding faithfully (Blender parity).
    pub fix_winding: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            max_bytes: MAX_IMPORT_BYTES,
            max_faces: MAX_IMPORT_FACES,
            yup: None,
            sample_index: 0,
            fix_winding: false,
        }
    }
}

fn ensure_outward_winding_if_closed(mesh: &mut PolyMesh) {
    let inv = crate::invariants::MeshInvariants::compute(mesh);
    if inv.boundary_edges == 0 && inv.signed_volume < 0.0 {
        mesh.flip_winding();
    }
}

/// Compute a scale-adaptive quantization multiplier from mesh bounds so micro-scale (`um`) imports
/// never collapse vertices while normal/large meshes keep the `1e5` quantization grid.
fn weld_quant_from_aabb(bb: &Aabb) -> f64 {
    if !bb.is_valid() {
        return 1e5;
    }
    let extent = bb.size().len();
    if !extent.is_finite() || extent <= 0.0 {
        return 1e5;
    }
    let scale = extent.clamp(1e-12, 1.0);
    (1e5 / scale).min(1e12)
}

fn weld_key_q(v: Vec3, quant: f64) -> (i64, i64, i64) {
    (
        (v.x * quant).round() as i64,
        (v.y * quant).round() as i64,
        (v.z * quant).round() as i64,
    )
}

fn resolve_obj_idx(raw: isize, len: usize, kind: &str) -> Result<usize, String> {
    let idx = if raw > 0 {
        (raw - 1) as usize
    } else if raw < 0 {
        let abs = raw.unsigned_abs();
        if abs > len {
            return Err(format!("OBJ negative {kind} index {raw} out of range"));
        }
        len - abs
    } else {
        return Err(format!("OBJ {kind} index 0 is invalid"));
    };
    if idx >= len {
        return Err(format!("OBJ {kind} index {raw} out of range"));
    }
    Ok(idx)
}

/// OBJ file space -> engine Z-up space (audit F2). Blender's OBJ
/// importer defaults are forward=-Z, up=+Y (`IO_wavefront_obj.hh`):
/// OBJ `(x, y, z)` maps to engine `(x, -z, y)` — a proper rotation
/// (det +1) verified against Blender 5.3.1 export of vertex
/// `(3,5,7)` -> `v 3 7 -5`. Export uses the inverse `(x, z, -y)`.
fn obj_to_engine(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, -z, y)
}

/// Parse Wavefront `.mtl` material definitions into a name -> `Material` lookup (`F14`).
pub fn parse_mtl_str(mtl_text: &str) -> HashMap<String, Material> {
    let mut map: HashMap<String, Material> = HashMap::new();
    let mut cur: Option<Material> = None;
    let flush = |cur: &mut Option<Material>, map: &mut HashMap<String, Material>| {
        if let Some(m) = cur.take() {
            if !m.name.is_empty() {
                map.insert(m.name.clone(), m);
            }
        }
    };
    for line in mtl_text.lines() {
        let l = line.split('#').next().unwrap_or("").trim();
        if l.is_empty() {
            continue;
        }
        let mut parts = l.split_whitespace();
        let Some(tag) = parts.next() else { continue };
        match tag {
            "newmtl" => {
                flush(&mut cur, &mut map);
                let name = parts.collect::<Vec<_>>().join(" ");
                cur = Some(Material {
                    name,
                    ..Material::default()
                });
            }
            "Kd" => {
                if let Some(m) = cur.as_mut() {
                    if let (Some(r), Some(g), Some(b)) = (
                        parts.next().and_then(|s| s.parse::<f32>().ok()),
                        parts.next().and_then(|s| s.parse::<f32>().ok()),
                        parts.next().and_then(|s| s.parse::<f32>().ok()),
                    ) {
                        m.color[0] = r.clamp(0.0, 1.0);
                        m.color[1] = g.clamp(0.0, 1.0);
                        m.color[2] = b.clamp(0.0, 1.0);
                    }
                }
            }
            "Ke" => {
                if let Some(m) = cur.as_mut() {
                    if let (Some(r), Some(g), Some(b)) = (
                        parts.next().and_then(|s| s.parse::<f32>().ok()),
                        parts.next().and_then(|s| s.parse::<f32>().ok()),
                        parts.next().and_then(|s| s.parse::<f32>().ok()),
                    ) {
                        let peak = r.max(g).max(b);
                        if peak > 1.0 {
                            m.emissive = [r / peak, g / peak, b / peak];
                            m.emissive_strength = peak;
                        } else {
                            m.emissive = [r.max(0.0), g.max(0.0), b.max(0.0)];
                            m.emissive_strength = 1.0;
                        }
                    }
                }
            }
            "d" => {
                if let Some(m) = cur.as_mut() {
                    if let Some(alpha) = parts.next().and_then(|s| s.parse::<f32>().ok()) {
                        m.color[3] = alpha.clamp(0.0, 1.0);
                    }
                }
            }
            "Tr" => {
                if let Some(m) = cur.as_mut() {
                    if let Some(tr) = parts.next().and_then(|s| s.parse::<f32>().ok()) {
                        m.color[3] = (1.0 - tr).clamp(0.0, 1.0);
                    }
                }
            }
            "Ns" => {
                if let Some(m) = cur.as_mut() {
                    if let Some(ns) = parts.next().and_then(|s| s.parse::<f32>().ok()) {
                        m.roughness = (1.0 - (ns.clamp(0.0, 1000.0) / 1000.0).sqrt()).clamp(0.04, 1.0);
                    }
                }
            }
            "Pm" => {
                if let Some(m) = cur.as_mut() {
                    if let Some(pm) = parts.next().and_then(|s| s.parse::<f32>().ok()) {
                        m.metallic = pm.clamp(0.0, 1.0);
                    }
                }
            }
            "Pr" => {
                if let Some(m) = cur.as_mut() {
                    if let Some(pr) = parts.next().and_then(|s| s.parse::<f32>().ok()) {
                        m.roughness = pr.clamp(0.0, 1.0);
                    }
                }
            }
            "Ni" => {
                if let Some(m) = cur.as_mut() {
                    if let Some(ni) = parts.next().and_then(|s| s.parse::<f32>().ok()) {
                        if ni.is_finite() && ni > 0.0 {
                            m.ior = ni;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    flush(&mut cur, &mut map);
    map
}

/// Import a Wavefront `.obj` mesh from bytes (supports `v [r g b]`, `vt`, `vn`, `usemtl`,
/// `o`/`g`, negative indices, and n-gons) with default limits (`256 MiB`, `5M` faces).
pub fn read_obj_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    read_obj_bytes_with_limits(bytes, MAX_IMPORT_BYTES, MAX_IMPORT_FACES)
}

/// Import a Wavefront `.obj` mesh from bytes paired with an optional `.mtl` byte buffer (`F14`).
pub fn read_obj_with_mtl_bytes(
    obj_bytes: &[u8],
    mtl_bytes: Option<&[u8]>,
    max_bytes: usize,
    max_faces: usize,
) -> Result<PolyMesh, String> {
    let mtl_map = match mtl_bytes {
        Some(b) => std::str::from_utf8(b).ok().map(parse_mtl_str).unwrap_or_default(),
        None => HashMap::new(),
    };
    read_obj_bytes_inner(obj_bytes, &mtl_map, max_bytes, max_faces)
}

/// Import a Wavefront `.obj` mesh from bytes with explicit size and face limits.
pub fn read_obj_bytes_with_limits(
    bytes: &[u8],
    max_bytes: usize,
    max_faces: usize,
) -> Result<PolyMesh, String> {
    read_obj_bytes_inner(bytes, &HashMap::new(), max_bytes, max_faces)
}

fn read_obj_bytes_inner(
    bytes: &[u8],
    mtl_map: &HashMap<String, Material>,
    max_bytes: usize,
    max_faces: usize,
) -> Result<PolyMesh, String> {
    if bytes.len() > max_bytes {
        return Err(format!("OBJ exceeds max size ({max_bytes} bytes)"));
    }
    let text = std::str::from_utf8(bytes).map_err(|e| format!("OBJ invalid UTF-8: {e}"))?;
    let mut raw_verts: Vec<Vec3> = Vec::new();
    let mut raw_vcols: Vec<Option<[f32; 4]>> = Vec::new();
    let mut raw_uvs: Vec<[f32; 2]> = Vec::new();
    let mut raw_normals: Vec<Vec3> = Vec::new();
    let mut raw_bb = Aabb::empty();

    struct ObjRawFace {
        corners: SmallVec<[(usize, Option<usize>, Option<usize>); 4]>,
        mat_id: u16,
        group: Option<String>,
    }
    let mut raw_faces: Vec<ObjRawFace> = Vec::new();
    let mut mat_names: Vec<String> = vec!["default".to_owned()];
    let mut mat_index: HashMap<String, u16> = HashMap::from([("default".to_owned(), 0)]);
    let mut cur_mat_id: u16 = 0;
    let mut cur_group: Option<String> = None;

    for line in text.lines() {
        let l = line.split('#').next().unwrap_or("").trim();
        if l.is_empty() {
            continue;
        }
        let mut parts = l.split_whitespace();
        let Some(tag) = parts.next() else { continue };
        match tag {
            "v" => {
                let x: f64 = parts.next().ok_or("OBJ v missing x")?.parse().map_err(|e| format!("OBJ v x: {e}"))?;
                let y: f64 = parts.next().ok_or("OBJ v missing y")?.parse().map_err(|e| format!("OBJ v y: {e}"))?;
                let z: f64 = parts.next().ok_or("OBJ v missing z")?.parse().map_err(|e| format!("OBJ v z: {e}"))?;
                if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return Err("OBJ contains non-finite vertex coordinate".into());
                }
                let vcol = match (parts.next(), parts.next(), parts.next()) {
                    (Some(rs), Some(gs), Some(bs)) => {
                        let r = rs.parse::<f32>().ok().filter(|v| v.is_finite());
                        let g = gs.parse::<f32>().ok().filter(|v| v.is_finite());
                        let b = bs.parse::<f32>().ok().filter(|v| v.is_finite());
                        match (r, g, b) {
                            (Some(r), Some(g), Some(b)) => Some([r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), 1.0]),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                let p = obj_to_engine(x, y, z);
                raw_bb.include(p);
                raw_verts.push(p);
                raw_vcols.push(vcol);
            }
            "vt" => {
                let u: f32 = parts.next().ok_or("OBJ vt missing u")?.parse().map_err(|e| format!("OBJ vt u: {e}"))?;
                let v: f32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                if !u.is_finite() || !v.is_finite() {
                    return Err("OBJ contains non-finite UV coordinate".into());
                }
                raw_uvs.push([u, v]);
            }
            "vn" => {
                let nx: f64 = parts.next().ok_or("OBJ vn missing x")?.parse().map_err(|e| format!("OBJ vn x: {e}"))?;
                let ny: f64 = parts.next().ok_or("OBJ vn missing y")?.parse().map_err(|e| format!("OBJ vn y: {e}"))?;
                let nz: f64 = parts.next().ok_or("OBJ vn missing z")?.parse().map_err(|e| format!("OBJ vn z: {e}"))?;
                if !nx.is_finite() || !ny.is_finite() || !nz.is_finite() {
                    return Err("OBJ contains non-finite normal".into());
                }
                raw_normals.push(obj_to_engine(nx, ny, nz));
            }
            "usemtl" => {
                let name = parts.collect::<Vec<_>>().join(" ");
                if !name.is_empty() {
                    cur_mat_id = if let Some(&id) = mat_index.get(&name) {
                        id
                    } else {
                        let id = u16::try_from(mat_names.len()).unwrap_or(0);
                        if id as usize == mat_names.len() {
                            mat_names.push(name.clone());
                            mat_index.insert(name, id);
                            id
                        } else {
                            0
                        }
                    };
                }
            }
            "o" | "g" => {
                let name = parts.next().unwrap_or("").trim();
                cur_group = (!name.is_empty()).then(|| name.to_owned());
            }
            "f" => {
                if raw_faces.len() >= max_faces {
                    return Err(format!("OBJ exceeds max face budget ({max_faces})"));
                }
                let mut corners: SmallVec<[(usize, Option<usize>, Option<usize>); 4]> = SmallVec::new();
                for tok in parts {
                    let mut segs = tok.split('/');
                    let idx_str = segs.next().unwrap_or("");
                    if idx_str.is_empty() {
                        continue;
                    }
                    let raw_vi: isize = idx_str.parse().map_err(|e| format!("OBJ face index '{tok}': {e}"))?;
                    let vi = resolve_obj_idx(raw_vi, raw_verts.len(), "vertex")?;
                    let vt = match segs.next() {
                        Some(s) if !s.is_empty() => {
                            let r: isize = s.parse().map_err(|e| format!("OBJ texcoord index '{tok}': {e}"))?;
                            Some(resolve_obj_idx(r, raw_uvs.len(), "texcoord")?)
                        }
                        _ => None,
                    };
                    let vn = match segs.next() {
                        Some(s) if !s.is_empty() => {
                            let r: isize = s.parse().map_err(|e| format!("OBJ normal index '{tok}': {e}"))?;
                            Some(resolve_obj_idx(r, raw_normals.len(), "normal")?)
                        }
                        _ => None,
                    };
                    corners.push((vi, vt, vn));
                }
                if corners.len() >= 3 {
                    raw_faces.push(ObjRawFace {
                        corners,
                        mat_id: cur_mat_id,
                        group: cur_group.clone(),
                    });
                }
            }
            _ => {}
        }
    }
    let quant = weld_quant_from_aabb(&raw_bb);
    let mut mesh = PolyMesh::new();
    mesh.materials = mat_names
        .into_iter()
        .map(|name| {
            mtl_map
                .get(&name)
                .cloned()
                .unwrap_or_else(|| Material { name, ..Material::default() })
        })
        .collect();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(raw_verts.len());
    let mut normal_acc: Vec<Vec3> = Vec::new();
    let mut normal_cnt: Vec<u32> = Vec::new();
    let mut normal_first: Vec<Option<Vec3>> = Vec::new();
    let mut normal_smooth: Vec<bool> = Vec::new();
    for raw_face in raw_faces {
        let has_uvs = raw_face.corners.iter().all(|c| c.1.is_some());
        let has_cols = raw_face.corners.iter().all(|c| raw_vcols[c.0].is_some());
        let has_ns = raw_face.corners.iter().all(|c| c.2.is_some());
        let mut face_verts: SmallVec<[usize; 4]> = SmallVec::with_capacity(raw_face.corners.len());
        let mut face_uvs: Vec<[f32; 2]> = Vec::new();
        let mut face_cols: Vec<[f32; 4]> = Vec::new();
        let mut face_cns: Vec<Vec3> = Vec::new();
        for (vi, vt, vn) in raw_face.corners {
            let p = raw_verts[vi];
            let mapped = *weld.entry(weld_key_q(p, quant)).or_insert_with(|| mesh.add_vert(p));
            if let Some(vni) = vn {
                if normal_acc.len() <= mapped {
                    normal_acc.resize(mapped + 1, Vec3::ZERO);
                    normal_cnt.resize(mapped + 1, 0);
                    normal_first.resize(mapped + 1, None);
                    normal_smooth.resize(mapped + 1, true);
                }
                let rn = raw_normals[vni];
                let rn_unit = if rn.len_sq() > 1e-18 { rn.normalized() } else { Vec3::ZERO };
                if let Some(first) = normal_first[mapped] {
                    if rn_unit.len_sq() > 1e-18 && first.len_sq() > 1e-18 && first.dot(rn_unit) < 0.999 {
                        normal_smooth[mapped] = false;
                    }
                } else if rn_unit.len_sq() > 1e-18 {
                    normal_first[mapped] = Some(rn_unit);
                }
                normal_acc[mapped] = normal_acc[mapped] + rn;
                normal_cnt[mapped] += 1;
            }
            if face_verts.last().copied() != Some(mapped) {
                face_verts.push(mapped);
                if has_uvs {
                    face_uvs.push(raw_uvs[vt.unwrap()]);
                }
                if has_cols {
                    face_cols.push(raw_vcols[vi].unwrap());
                }
                if has_ns {
                    // Audit F6: keep the per-corner split normal verbatim.
                    face_cns.push(raw_normals[vn.unwrap()]);
                }
            }
        }
        if face_verts.len() >= 3 && face_verts.first() == face_verts.last() {
            face_verts.pop();
            face_uvs.pop();
            face_cols.pop();
            face_cns.pop();
        }
        if face_verts.len() >= 3 {
            let mut face = Face::new(face_verts, mesh.alloc_lineage(), 0).with_tag("imported");
            face.mat_id = raw_face.mat_id;
            if let Some(grp) = raw_face.group {
                face.add_tag(format!("obj:{grp}"));
            }
            if face_uvs.len() == face.verts.len() {
                face.uvs = face_uvs;
            }
            if face_cols.len() == face.verts.len() {
                face.colors = face_cols;
            }
            if face_cns.len() == face.verts.len() {
                face.corner_normals = face_cns;
            }
            mesh.faces.push(face);
        }
    }
    if mesh.faces.is_empty() {
        return Err("OBJ contained no valid faces".into());
    }
    // Populate smooth vertex_normals ONLY on vertices whose incident corners agree;
    // split corners keep `face.corner_normals` authoritative without diagonal
    // averaging across sharp edges (`E18`), and mark split-normal seams in
    // `mesh.sharp_edges` (`E16`).
    let any_smooth = normal_cnt
        .iter()
        .enumerate()
        .any(|(i, &c)| c > 0 && normal_smooth.get(i).copied().unwrap_or(false));
    if any_smooth {
        mesh.vertex_normals = (0..mesh.verts.len())
            .map(|i| {
                if !normal_smooth.get(i).copied().unwrap_or(false) {
                    return Vec3::ZERO;
                }
                let a = normal_acc.get(i).copied().unwrap_or(Vec3::ZERO);
                if a.len_sq() > 1e-18 { a.normalized() } else { Vec3::ZERO }
            })
            .collect();
    }
    if normal_cnt.iter().any(|&c| c > 0) {
        let mut edge_corner_ns: HashMap<(usize, usize), Vec<[Vec3; 2]>> = HashMap::new();
        for f in &mesh.faces {
            if f.corner_normals.len() != f.verts.len() {
                continue;
            }
            let n = f.verts.len();
            for k in 0..n {
                let va = f.verts[k];
                let vb = f.verts[(k + 1) % n];
                let na = f.corner_normals[k];
                let nb = f.corner_normals[(k + 1) % n];
                let pair = if va <= vb { [na, nb] } else { [nb, na] };
                let key = if va <= vb { (va, vb) } else { (vb, va) };
                edge_corner_ns.entry(key).or_default().push(pair);
            }
        }
        for (edge, pairs) in edge_corner_ns {
            if pairs.len() >= 2 {
                let ref_pair = pairs[0];
                let differs = pairs[1..].iter().any(|p| {
                    (ref_pair[0].len_sq() > 1e-18 && p[0].len_sq() > 1e-18 && ref_pair[0].dot(p[0]) < 0.999)
                        || (ref_pair[1].len_sq() > 1e-18 && p[1].len_sq() > 1e-18 && ref_pair[1].dot(p[1]) < 0.999)
                });
                if differs {
                    mesh.sharp_edges.insert(edge);
                }
            }
        }
    }
    drop_unused_default_slot(&mut mesh);
    Ok(mesh)
}

/// Import a binary or ASCII `.stl` mesh from bytes with automatic vertex welding.
pub fn read_stl_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(format!("STL exceeds max size ({MAX_IMPORT_BYTES} bytes)"));
    }
    // Check binary STL exact length match
    if bytes.len() >= 84 {
        let n_tris = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if n_tris > 0 && n_tris <= MAX_IMPORT_FACES && 84 + n_tris * 50 == bytes.len() {
            let mut raw_pts: Vec<([Vec3; 3], Option<Vec3>)> = Vec::with_capacity(n_tris);
            let mut bb = Aabb::empty();
            for i in 0..n_tris {
                // Audit F23 residual: facet normal (12 bytes before the
                // vertices) was previously skipped. Finite nonzero
                // normals persist as per-corner split normals; zero or
                // non-finite normals (common exporter placeholders)
                // stay absent so shading derives from geometry.
                let n_off = 84 + i * 50;
                let (nx, ny, nz) = (
                    f32::from_le_bytes([bytes[n_off], bytes[n_off + 1], bytes[n_off + 2], bytes[n_off + 3]]) as f64,
                    f32::from_le_bytes([bytes[n_off + 4], bytes[n_off + 5], bytes[n_off + 6], bytes[n_off + 7]]) as f64,
                    f32::from_le_bytes([bytes[n_off + 8], bytes[n_off + 9], bytes[n_off + 10], bytes[n_off + 11]]) as f64,
                );
                let facet_n = if nx.is_finite() && ny.is_finite() && nz.is_finite() {
                    let n = Vec3::new(nx, ny, nz);
                    if n.len_sq() > 1e-24 { Some(n.normalized()) } else { None }
                } else {
                    None
                };
                let base = n_off + 12;
                let mut tri_pts = [Vec3::ZERO; 3];
                for (k, slot) in tri_pts.iter_mut().enumerate() {
                    let off = base + k * 12;
                    let x = f32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]) as f64;
                    let y = f32::from_le_bytes([bytes[off + 4], bytes[off + 5], bytes[off + 6], bytes[off + 7]]) as f64;
                    let z = f32::from_le_bytes([bytes[off + 8], bytes[off + 9], bytes[off + 10], bytes[off + 11]]) as f64;
                    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                        return Err("STL contains non-finite vertex".into());
                    }
                    let p = Vec3::new(x, y, z);
                    bb.include(p);
                    *slot = p;
                }
                raw_pts.push((tri_pts, facet_n));
            }
            let quant = weld_quant_from_aabb(&bb);
            let mut mesh = PolyMesh::new();
            let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(n_tris);
            for (tri_pts, facet_n) in raw_pts {
                let mut tri = [0usize; 3];
                for (k, p) in tri_pts.into_iter().enumerate() {
                    tri[k] = *weld.entry(weld_key_q(p, quant)).or_insert_with(|| mesh.add_vert(p));
                }
                if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
                    let fi = mesh.add_face(SmallVec::from_slice(&tri), 0, Some("imported"));
                    if let Some(n) = facet_n {
                        mesh.faces[fi].corner_normals = vec![n; 3];
                    }
                }
            }
            if mesh.faces.is_empty() {
                return Err("binary STL contained no valid triangles".into());
            }
            return Ok(mesh);
        }
    }

    // Fallback: ASCII STL
    let text = std::str::from_utf8(bytes).map_err(|_| "STL is neither valid binary nor UTF-8 ASCII".to_string())?;
    let mut raw_tris: Vec<([Vec3; 3], Option<Vec3>)> = Vec::new();
    let mut bb = Aabb::empty();
    let mut cur: Vec<Vec3> = Vec::with_capacity(3);
    let mut cur_normal: Option<Vec3> = None;
    for line in text.lines() {
        let l = line.trim();
        // Audit F23 residual: ASCII facet normals were ignored.
        // Malformed/zero/non-finite normals stay absent (vertices
        // remain authoritative) instead of failing the import.
        if let Some(rest) = l.strip_prefix("facet normal") {
            let mut nums = rest.split_whitespace();
            cur_normal = (|| {
                let x: f64 = nums.next()?.parse().ok()?;
                let y: f64 = nums.next()?.parse().ok()?;
                let z: f64 = nums.next()?.parse().ok()?;
                let n = Vec3::new(x, y, z);
                if x.is_finite() && y.is_finite() && z.is_finite() && n.len_sq() > 1e-24 {
                    Some(n.normalized())
                } else {
                    None
                }
            })();
            continue;
        }
        if let Some(rest) = l.strip_prefix("vertex") {
            let mut nums = rest.split_whitespace();
            let x: f64 = nums.next().ok_or("ASCII STL vertex x")?.parse().map_err(|e| format!("STL x: {e}"))?;
            let y: f64 = nums.next().ok_or("ASCII STL vertex y")?.parse().map_err(|e| format!("STL y: {e}"))?;
            let z: f64 = nums.next().ok_or("ASCII STL vertex z")?.parse().map_err(|e| format!("STL z: {e}"))?;
            if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                return Err("ASCII STL contains non-finite vertex".into());
            }
            let p = Vec3::new(x, y, z);
            bb.include(p);
            cur.push(p);
            if cur.len() == 3 {
                if raw_tris.len() >= MAX_IMPORT_FACES {
                    return Err(format!("STL exceeds max face budget ({MAX_IMPORT_FACES})"));
                }
                raw_tris.push(([cur[0], cur[1], cur[2]], cur_normal.take()));
                cur.clear();
            }
        }
    }
    let quant = weld_quant_from_aabb(&bb);
    let mut mesh = PolyMesh::new();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(raw_tris.len());
    for (tri_pts, facet_n) in raw_tris {
        let mut tri = [0usize; 3];
        for (k, p) in tri_pts.into_iter().enumerate() {
            tri[k] = *weld.entry(weld_key_q(p, quant)).or_insert_with(|| mesh.add_vert(p));
        }
        if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
            let fi = mesh.add_face(SmallVec::from_slice(&tri), 0, Some("imported"));
            if let Some(n) = facet_n {
                mesh.faces[fi].corner_normals = vec![n; 3];
            }
        }
    }
    if mesh.faces.is_empty() {
        return Err("STL contained no valid triangles".into());
    }
    Ok(mesh)
}

fn mat4_identity() -> [[f64; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn mat4_mul(a: &[[f64; 4]; 4], b: &[[f64; 4]; 4]) -> [[f64; 4]; 4] {
    let mut out = [[0.0; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c] + a[r][3] * b[3][c];
        }
    }
    out
}

fn mat4_transform_pt(m: &[[f64; 4]; 4], p: Vec3) -> Vec3 {
    Vec3::new(
        m[0][0] * p.x + m[0][1] * p.y + m[0][2] * p.z + m[0][3],
        m[1][0] * p.x + m[1][1] * p.y + m[1][2] * p.z + m[1][3],
        m[2][0] * p.x + m[2][1] * p.y + m[2][2] * p.z + m[2][3],
    )
}

fn mat4_det3(m: &[[f64; 4]; 4]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// Apply the inverse-transpose of `m`'s upper 3x3 to a direction vector
/// (correct normal transform under non-uniform scale; audit F5).
fn mat4_transform_normal(m: &[[f64; 4]; 4], n: Vec3) -> Vec3 {
    let det = mat4_det3(m);
    if det.abs() < 1e-300 {
        return Vec3::new(
            m[0][0] * n.x + m[0][1] * n.y + m[0][2] * n.z,
            m[1][0] * n.x + m[1][1] * n.y + m[1][2] * n.z,
            m[2][0] * n.x + m[2][1] * n.y + m[2][2] * n.z,
        );
    }
    // Cofactor matrix of the upper 3x3 (inverse-transpose = cofactor / det).
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = -(m[1][0] * m[2][2] - m[1][2] * m[2][0]);
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let c10 = -(m[0][1] * m[2][2] - m[0][2] * m[2][1]);
    let c11 = m[0][0] * m[2][2] - m[0][2] * m[2][0];
    let c12 = -(m[0][0] * m[2][1] - m[0][1] * m[2][0]);
    let c20 = m[0][1] * m[1][2] - m[0][2] * m[1][1];
    let c21 = -(m[0][0] * m[1][2] - m[0][2] * m[1][0]);
    let c22 = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    Vec3::new(
        (c00 * n.x + c01 * n.y + c02 * n.z) / det,
        (c10 * n.x + c11 * n.y + c12 * n.z) / det,
        (c20 * n.x + c21 * n.y + c22 * n.z) / det,
    )
}

fn mat4_transform_vec(m: &[[f64; 4]; 4], v: Vec3) -> Vec3 {
    Vec3::new(
        m[0][0] * v.x + m[0][1] * v.y + m[0][2] * v.z,
        m[1][0] * v.x + m[1][1] * v.y + m[1][2] * v.z,
        m[2][0] * v.x + m[2][1] * v.y + m[2][2] * v.z,
    )
}

/// Read a whole float/normalized-int accessor of `expected_count` rows of
/// `N` components (audit F5). Layout mismatches are errors (audit EF-N2:
/// silently dropping a present-but-unreadable attribute hid data loss;
/// absent attributes are the caller's `None` case and stay graceful).
fn glb_read_f64_accessor<const N: usize>(
    bin: &[u8],
    accessors: &[Value],
    buffer_views: &[Value],
    acc_i: u64,
    expected_count: usize,
    expected_type: &str,
    what: &str,
) -> Result<Option<Vec<[f64; N]>>, String> {
    let acc = accessors
        .get(acc_i as usize)
        .ok_or_else(|| format!("GLB {what} accessor OOB"))?;
    if acc.get("type").and_then(|v| v.as_str()) != Some(expected_type) {
        return Err(format!("GLB {what} accessor type is not {expected_type}"));
    }
    let count = usize::try_from(acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0))
        .map_err(|_| format!("GLB {what} count overflow"))?;
    if count != expected_count {
        return Err(format!(
            "GLB {what} count {count} does not match POSITION count {expected_count}"
        ));
    }
    let ctype = acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(5126);
    let comp_sz: usize = match ctype {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5126 => 4,
        _ => return Err(format!("GLB {what} unsupported componentType {ctype}")),
    };
    let normalized = acc.get("normalized").and_then(|v| v.as_bool()).unwrap_or(false);
    let bv_i = acc
        .get("bufferView")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| format!("GLB {what} missing bufferView"))? as usize;
    let bv = buffer_views
        .get(bv_i)
        .ok_or_else(|| format!("GLB {what} bufferView OOB"))?;
    let bv_off = usize::try_from(bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
        .map_err(|_| format!("GLB {what} bufferView offset overflow"))?;
    let acc_off = usize::try_from(acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
        .map_err(|_| format!("GLB {what} accessor offset overflow"))?;
    let off = bv_off
        .checked_add(acc_off)
        .ok_or_else(|| format!("GLB {what} offset overflow"))?;
    let elem_sz = N * comp_sz;
    let stride = usize::try_from(bv.get("byteStride").and_then(|v| v.as_u64()).unwrap_or(elem_sz as u64))
        .map_err(|_| format!("GLB {what} stride overflow"))?;
    let end_ok = count
        .checked_sub(1)
        .and_then(|last| last.checked_mul(stride))
        .and_then(|span| off.checked_add(span))
        .and_then(|e| e.checked_add(elem_sz))
        .is_some_and(|e| e <= bin.len());
    if stride < elem_sz || !end_ok {
        return Err(format!("GLB {what} accessor buffer out of bounds"));
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = off + i * stride;
        let mut row = [0.0f64; N];
        for k in 0..N {
            let o = base + k * comp_sz;
            row[k] = match ctype {
                5120 => {
                    let v = bin[o] as i8 as f64;
                    if normalized { (v / 127.0).max(-1.0) } else { v }
                }
                5121 => {
                    let v = bin[o] as f64;
                    if normalized { v / 255.0 } else { v }
                }
                5122 => {
                    let v = i16::from_le_bytes([bin[o], bin[o + 1]]) as f64;
                    if normalized { (v / 32767.0).max(-1.0) } else { v }
                }
                5123 => {
                    let v = u16::from_le_bytes([bin[o], bin[o + 1]]) as f64;
                    if normalized { v / 65535.0 } else { v }
                }
                _ => f32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]]) as f64,
            };
        }
        out.push(row);
    }
    Ok(Some(out))
}

/// Normalize accumulated per-vertex normals in place (zeros stay zero).
/// Re-audit residual: pad/truncate to vertex count first — a later
/// primitive without NORMAL can grow `verts` past the accumulated
/// normals, which must not leave the vector misaligned.
fn normalize_vertex_normals(out: &mut PolyMesh) {
    if out.vertex_normals.is_empty() {
        return;
    }
    out.vertex_normals.resize(out.verts.len(), Vec3::ZERO);
    for n in &mut out.vertex_normals {
        *n = if n.len_sq() > 1e-18 { n.normalized() } else { Vec3::ZERO };
    }
}

fn node_local_matrix(node: &Value) -> [[f64; 4]; 4] {
    if let Some(arr) = node.get("matrix").and_then(|v| v.as_array()) {
        if arr.len() == 16 {
            // glTF column-major matrix
            let mut m = mat4_identity();
            for c in 0..4 {
                for r in 0..4 {
                    m[r][c] = arr[c * 4 + r].as_f64().unwrap_or(if r == c { 1.0 } else { 0.0 });
                }
            }
            return m;
        }
    }
    let t = node
        .get("translation")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() == 3)
        .map(|a| [a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0), a[2].as_f64().unwrap_or(0.0)])
        .unwrap_or([0.0, 0.0, 0.0]);
    let s = node
        .get("scale")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() == 3)
        .map(|a| [a[0].as_f64().unwrap_or(1.0), a[1].as_f64().unwrap_or(1.0), a[2].as_f64().unwrap_or(1.0)])
        .unwrap_or([1.0, 1.0, 1.0]);
    let q = node
        .get("rotation")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() == 4)
        .map(|a| [a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0), a[2].as_f64().unwrap_or(0.0), a[3].as_f64().unwrap_or(1.0)])
        .unwrap_or([0.0, 0.0, 0.0, 1.0]);
    trs_matrix(t, q, s)
}

fn trs_matrix(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> [[f64; 4]; 4] {
    let qlen = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let (qx, qy, qz, qw) = if qlen > 1e-12 {
        (q[0] / qlen, q[1] / qlen, q[2] / qlen, q[3] / qlen)
    } else {
        (0.0, 0.0, 0.0, 1.0)
    };
    let r00 = 1.0 - 2.0 * (qy * qy + qz * qz);
    let r01 = 2.0 * (qx * qy - qz * qw);
    let r02 = 2.0 * (qx * qz + qy * qw);
    let r10 = 2.0 * (qx * qy + qz * qw);
    let r11 = 1.0 - 2.0 * (qx * qx + qz * qz);
    let r12 = 2.0 * (qy * qz - qx * qw);
    let r20 = 2.0 * (qx * qz - qy * qw);
    let r21 = 2.0 * (qy * qz + qx * qw);
    let r22 = 1.0 - 2.0 * (qx * qx + qy * qy);
    [
        [r00 * s[0], r01 * s[1], r02 * s[2], t[0]],
        [r10 * s[0], r11 * s[1], r12 * s[2], t[1]],
        [r20 * s[0], r21 * s[1], r22 * s[2], t[2]],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// Expand a GPU batch before the ordinary world-space mesh import and welding steps.
fn gpu_instance_matrices(
    extension: &Value,
    accessors: &[Value],
    views: &[Value],
    bin: &[u8],
    remaining: usize,
) -> Result<Vec<[[f64; 4]; 4]>, String> {
    let attrs = extension["attributes"]
        .as_object()
        .ok_or("missing GPU instance attributes")?;
    let mut transforms = Vec::new();
    for (semantic, index) in attrs {
        let index = index
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or("invalid instance accessor")?;
        let acc = accessors.get(index).ok_or("missing instance accessor")?;
        let count = acc["count"]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or("invalid instance count")?;
        if count == 0 || count > remaining {
            return Err("GLB instance count outside import budget".into());
        }
        if transforms.is_empty() {
            transforms.resize(count, ([0.0; 3], [0.0, 0.0, 0.0, 1.0], [1.0; 3]));
        } else if transforms.len() != count {
            return Err("inconsistent GPU instance counts".into());
        }
        let rotation = semantic == "ROTATION";
        if !rotation && semantic != "TRANSLATION" && semantic != "SCALE" {
            continue; // Custom attributes still determine the batch count.
        }
        let component = acc["componentType"].as_u64().ok_or("missing instance component type")?;
        let width = match component {
            5126 => 4,
            5120 if rotation && acc["normalized"] == true => 1,
            5122 if rotation && acc["normalized"] == true => 2,
            _ => return Err(format!("unsupported {semantic} component type")),
        };
        let lanes = if rotation { 4 } else { 3 };
        if acc["type"] != (if rotation { "VEC4" } else { "VEC3" }) || acc.get("sparse").is_some() {
            return Err(format!("unsupported {semantic} accessor layout"));
        }
        let number = |v: &Value| {
            v.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("invalid instance accessor offset")
        };
        let view = views
            .get(number(&acc["bufferView"])?)
            .ok_or("missing instance buffer view")?;
        if view["buffer"] != 0 {
            return Err("external instance buffer is unsupported".into());
        }
        let start = view.get("byteOffset").map(number).transpose()?.unwrap_or(0);
        let length = number(&view["byteLength"])?;
        let bytes = start
            .checked_add(length)
            .and_then(|end| bin.get(start..end))
            .ok_or("instance buffer view out of bounds")?;
        let stride = view.get("byteStride").map(number).transpose()?.unwrap_or(lanes * width);
        let offset = acc.get("byteOffset").map(number).transpose()?.unwrap_or(0);
        let span = (count - 1)
            .checked_mul(stride)
            .and_then(|n| n.checked_add(lanes * width));
        if stride < lanes * width
            || span
                .and_then(|n| n.checked_add(offset))
                .is_none_or(|end| end > bytes.len())
        {
            return Err("instance accessor out of bounds".into());
        }
        for (i, (translation, quaternion, scale)) in transforms.iter_mut().enumerate() {
            let values: &mut [f64] = match semantic.as_str() {
                "TRANSLATION" => translation,
                "ROTATION" => quaternion,
                _ => scale,
            };
            let row = &bytes[offset + i * stride..];
            for (value, raw) in values.iter_mut().zip(row.chunks_exact(width)) {
                *value = match component {
                    5120 => (f64::from(raw[0] as i8) / 127.0).max(-1.0),
                    5122 => (f64::from(i16::from_le_bytes([raw[0], raw[1]])) / 32767.0).max(-1.0),
                    _ => f64::from(f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]])),
                };
                if !value.is_finite() {
                    return Err("non-finite GPU instance transform".into());
                }
            }
        }
    }
    if transforms.is_empty() {
        return Err("empty GPU instance attributes".into());
    }
    Ok(transforms.into_iter().map(|(t, q, s)| trs_matrix(t, q, s)).collect())
}

/// Import a glTF 2.0 binary `.glb` mesh from bytes (positions, triangle indices, node transforms, PBR materials).
/// By default (`yup_override = None`), converts glTF 2.0 Y-up coordinates into Sculta's Z-up convention
/// `(x, y, z) -> (x, -z, y)`, while auto-detecting legacy `sculta-core 0.2`/`0.4` Z-up exports.
pub fn read_glb_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    read_glb_bytes_with_opts(bytes, None)
}

/// Import a glTF 2.0 binary `.glb` mesh from bytes with an optional explicit `yup` axis override.
pub fn read_glb_bytes_with_opts(bytes: &[u8], yup_override: Option<bool>) -> Result<PolyMesh, String> {
    read_glb_geometry(bytes, yup_override, false)?
        .pop()
        .map(|(_, mesh)| mesh)
        .ok_or_else(|| "GLB contained no triangle meshes".into())
}

/// Read the active glTF scene as named static geometry in world coordinates.
/// Collision and lower-detail nodes are excluded from the CAD view.
pub fn read_glb_parts(bytes: &[u8], yup_override: Option<bool>) -> Result<Vec<(String, PolyMesh)>, String> {
    read_glb_geometry(bytes, yup_override, true)
}

fn is_helper_node(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    name.starts_with("UCX_") || name.rsplit('_').next().is_some_and(|suffix| {
        suffix.strip_prefix("LOD").and_then(|level| level.parse::<u32>().ok()).is_some_and(|level| level > 0)
    })
}

fn read_glb_geometry(
    bytes: &[u8],
    yup_override: Option<bool>,
    separate_parts: bool,
) -> Result<Vec<(String, PolyMesh)>, String> {
    if bytes.len() < 20 {
        return Err("GLB too short".into());
    }
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(format!("GLB exceeds max size ({MAX_IMPORT_BYTES} bytes)"));
    }
    let magic = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if magic != 0x4654_6C67 {
        return Err("GLB invalid magic header (expected 'glTF')".into());
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return Err(format!("unsupported GLB version {version} (expected 2)"));
    }
    let mut off = 12usize;
    let mut json_slice: Option<&[u8]> = None;
    let mut bin_slice: Option<&[u8]> = None;
    while bytes.len().saturating_sub(off) >= 8 {
        let clen = u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]) as usize;
        let ctype = u32::from_le_bytes([bytes[off + 4], bytes[off + 5], bytes[off + 6], bytes[off + 7]]);
        off += 8;
        let end = off.checked_add(clen).ok_or("GLB chunk length overflow")?;
        if end > bytes.len() {
            return Err("GLB chunk length out of bounds".into());
        }
        let chunk = &bytes[off..end];
        if ctype == 0x4E4F_534A {
            json_slice = Some(chunk);
        } else if ctype == 0x004E_4942 {
            bin_slice = Some(chunk);
        }
        off = end;
    }
    let json_bytes = json_slice.ok_or("GLB missing JSON chunk")?;
    let bin = bin_slice.ok_or("GLB missing BIN chunk")?;
    let gltf: Value = serde_json::from_slice(json_bytes).map_err(|e| format!("GLB JSON parse: {e}"))?;

    // Determine whether to convert glTF Y-up -> Sculta Z-up: (x, y, z) -> (x, -z, y).
    // Standard glTF 2.0 is strictly Y-up; legacy sculta-core 0.2/0.4 GLBs without `asset.extras.sculta_yup`
    // were emitted Z-up and are preserved transparently for backwards compatibility.
    let convert_yup = if let Some(explicit) = yup_override {
        explicit
    } else if let Some(flag) = gltf
        .get("asset")
        .and_then(|a| a.get("extras"))
        .and_then(|e| e.get("sculta_yup"))
        .and_then(|v| v.as_bool())
    {
        flag
    } else {
        let gen = gltf
            .get("asset")
            .and_then(|a| a.get("generator"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        !(gen.starts_with("sculta-core 0.2") || gen.starts_with("sculta-core 0.4"))
    };

    let accessors = gltf.get("accessors").and_then(|v| v.as_array()).ok_or("GLB missing accessors")?;
    let buffer_views = gltf.get("bufferViews").and_then(|v| v.as_array()).ok_or("GLB missing bufferViews")?;
    let meshes_arr = gltf.get("meshes").and_then(|v| v.as_array()).ok_or("GLB missing meshes")?;
    let mats_arr = gltf.get("materials").and_then(|v| v.as_array());

    // Build node world transforms -> (mesh_idx, world_matrix) starting from active scene roots
    let mut mesh_instances = Vec::new();
    let active_scene_idx = gltf.get("scene").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let active_scene = gltf
        .get("scenes")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.get(active_scene_idx).or_else(|| arr.first()));
    if let Some(nodes) = gltf.get("nodes").and_then(|v| v.as_array()) {
        let mut stack: Vec<(usize, [[f64; 4]; 4], usize)> = Vec::new();
        if let Some(root_nodes) = active_scene
            .and_then(|sc| sc.get("nodes"))
            .and_then(|v| v.as_array())
        {
            for rn in root_nodes.iter().rev() {
                if let Some(ri) = rn.as_u64().map(|x| x as usize) {
                    if ri < nodes.len() {
                        stack.push((ri, mat4_identity(), 0));
                    }
                }
            }
        }
        if active_scene.is_none() {
            let mut has_parent = vec![false; nodes.len()];
            for n in nodes {
                if let Some(ch) = n.get("children").and_then(|v| v.as_array()) {
                    for c in ch {
                        if let Some(ci) = c.as_u64().map(|x| x as usize) {
                            if ci < has_parent.len() {
                                has_parent[ci] = true;
                            }
                        }
                    }
                }
            }
            for (i, &hp) in has_parent.iter().enumerate() {
                if !hp {
                    stack.push((i, mat4_identity(), 0));
                }
            }
        }
        const MAX_GLB_NODE_VISITS: usize = 16_384;
        const MAX_GLB_MESH_INSTANCES: usize = 4_096;
        let mut visits = 0usize;
        while let Some((ni, parent_m, depth)) = stack.pop() {
            if depth > 64 || ni >= nodes.len() {
                continue;
            }
            visits += 1;
            if visits > MAX_GLB_NODE_VISITS {
                return Err(format!(
                    "GLB node hierarchy exceeds max traversal budget ({MAX_GLB_NODE_VISITS}; possible cycle or DAG blowup)"
                ));
            }
            let local = node_local_matrix(&nodes[ni]);
            let world = mat4_mul(&parent_m, &local);
            if let Some(mi) = nodes[ni].get("mesh").and_then(|v| v.as_u64()) {
                if mesh_instances.len() >= MAX_GLB_MESH_INSTANCES {
                    return Err(format!(
                        "GLB exceeds max mesh instance budget ({MAX_GLB_MESH_INSTANCES})"
                    ));
                }
                let mesh_idx = mi as usize;
                let name = nodes[ni].get("name").and_then(Value::as_str)
                    .or_else(|| meshes_arr.get(mesh_idx)?.get("name")?.as_str());
                if let Some(ext) = nodes[ni]["extensions"].get("EXT_mesh_gpu_instancing") {
                    let remaining = MAX_GLB_MESH_INSTANCES - mesh_instances.len();
                    for transform in gpu_instance_matrices(ext, accessors, buffer_views, bin, remaining)? {
                        mesh_instances.push((mesh_idx, mat4_mul(&world, &transform), name));
                    }
                } else {
                    mesh_instances.push((mesh_idx, world, name));
                }
            }
            if let Some(ch) = nodes[ni].get("children").and_then(|v| v.as_array()) {
                for c in ch {
                    if let Some(ci) = c.as_u64() {
                        if let Ok(ci_usize) = usize::try_from(ci) {
                            stack.push((ci_usize, world, depth + 1));
                        }
                    }
                }
            }
        }
    }
    if mesh_instances.is_empty() {
        if active_scene.is_some() {
            return Err("selected GLB scene contains no triangle meshes".into());
        }
        for (i, mesh) in meshes_arr.iter().enumerate() {
            mesh_instances.push((i, mat4_identity(), mesh.get("name").and_then(Value::as_str)));
        }
    }

    let mut out = PolyMesh::new();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut weld_quant: Option<f64> = None;
    let mut mat_map: HashMap<usize, u16> = HashMap::new();

    let mut parts = Vec::new();
    let mut names = HashSet::new();
    let mut face_count = 0;
    let mut vertex_count = 0;
    for (mesh_idx, world_m, name) in mesh_instances {
        if separate_parts && name.is_some_and(is_helper_node) {
            continue;
        }
        let Some(mobj) = meshes_arr.get(mesh_idx) else { continue };
        let Some(prims) = mobj.get("primitives").and_then(|v| v.as_array()) else { continue };
        let flip_winding = mat4_det3(&world_m) < 0.0;
        for prim in prims {
            // Mode defaults to 4 (TRIANGLES)
            let mode = prim.get("mode").and_then(|v| v.as_u64()).unwrap_or(4);
            if mode != 4 {
                continue;
            }
            let Some(pos_acc_i) = prim.get("attributes").and_then(|a| a.get("POSITION")).and_then(|v| v.as_u64()) else {
                continue;
            };
            let pos_acc = accessors.get(pos_acc_i as usize).ok_or("GLB POSITION accessor OOB")?;
            let pos_bv_i = pos_acc.get("bufferView").and_then(|v| v.as_u64()).ok_or("GLB POSITION missing bufferView")? as usize;
            let pos_bv = buffer_views.get(pos_bv_i).ok_or("GLB POSITION bufferView OOB")?;
            let pos_count = usize::try_from(pos_acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0))
                .map_err(|_| "GLB POSITION count overflow")?;
            let pos_bv_off = usize::try_from(pos_bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                .map_err(|_| "GLB POSITION bufferView offset overflow")?;
            let pos_acc_off = usize::try_from(pos_acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                .map_err(|_| "GLB POSITION accessor offset overflow")?;
            let pos_off = pos_bv_off.checked_add(pos_acc_off).ok_or("GLB POSITION offset overflow")?;
            // KHR_mesh_quantization stores positions as (normalized) 8- or 16-bit integers.
            let pos_ctype = pos_acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(5126);
            let pos_normalized = pos_acc.get("normalized").and_then(|v| v.as_bool()).unwrap_or(false);
            let pos_comp = match pos_ctype {
                5126 => 4usize,
                5122 | 5123 => 2,
                5120 | 5121 => 1,
                other => return Err(format!("GLB unsupported POSITION componentType {other}")),
            };
            let pos_elem = 3 * pos_comp;
            let pos_stride = usize::try_from(pos_bv.get("byteStride").and_then(|v| v.as_u64()).unwrap_or(pos_elem as u64))
                .map_err(|_| "GLB POSITION stride overflow")?;
            let pos_end = pos_count
                .checked_sub(1)
                .and_then(|last| last.checked_mul(pos_stride))
                .and_then(|span| pos_off.checked_add(span))
                .and_then(|end| end.checked_add(pos_elem));
            if pos_stride < pos_elem || pos_count == 0 || pos_end.is_none_or(|end| end > bin.len()) {
                return Err("GLB POSITION buffer slice out of bounds".into());
            }
            if pos_count > MAX_IMPORT_FACES * 3 {
                return Err(format!("GLB POSITION vertex count ({pos_count}) exceeds budget"));
            }

            if separate_parts {
                vertex_count += pos_count;
                if vertex_count > MAX_IMPORT_FACES * 3 {
                    return Err("GLB scene exceeds total position budget".into());
                }
            }

            let mut world_pts: Vec<Vec3> = Vec::with_capacity(pos_count);
            let mut prim_bb = Aabb::empty();
            for i in 0..pos_count {
                let p_off = pos_off + i * pos_stride;
                let [x, y, z] = [0, 1, 2].map(|k| {
                    let raw = &bin[p_off + k * pos_comp..];
                    // Normalized integers decode per the glTF 2.0 accessor rules.
                    let (value, max) = match pos_ctype {
                        5120 => (f64::from(raw[0] as i8), 127.0),
                        5121 => (f64::from(raw[0]), 255.0),
                        5122 => (f64::from(i16::from_le_bytes([raw[0], raw[1]])), 32767.0),
                        5123 => (f64::from(u16::from_le_bytes([raw[0], raw[1]])), 65535.0),
                        _ => return f64::from(f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]])),
                    };
                    if pos_normalized { (value / max).max(-1.0) } else { value }
                });
                if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return Err("GLB contains non-finite vertex".into());
                }
                let wp_raw = mat4_transform_pt(&world_m, Vec3::new(x, y, z));
                let wp = if convert_yup {
                    Vec3::new(wp_raw.x, -wp_raw.z, wp_raw.y)
                } else {
                    wp_raw
                };
                prim_bb.include(wp);
                world_pts.push(wp);
            }
            let quant = *weld_quant.get_or_insert_with(|| weld_quant_from_aabb(&prim_bb));
            let mut local_v: Vec<usize> = Vec::with_capacity(pos_count);
            for wp in world_pts {
                let vi = *weld.entry(weld_key_q(wp, quant)).or_insert_with(|| out.add_vert(wp));
                local_v.push(vi);
            }

            // Optional per-vertex COLOR_0 (glTF 2.0 linear VEC3/VEC4 in FLOAT/UNSIGNED_SHORT/UNSIGNED_BYTE)
            let local_colors: Option<Vec<[f32; 4]>> = if let Some(col_acc_i) =
                prim.get("attributes").and_then(|a| a.get("COLOR_0")).and_then(|v| v.as_u64())
            {
                let col_acc = accessors.get(col_acc_i as usize).ok_or("GLB COLOR_0 accessor OOB")?;
                let col_bv_i = col_acc
                    .get("bufferView")
                    .and_then(|v| v.as_u64())
                    .ok_or("GLB COLOR_0 missing bufferView")? as usize;
                let col_bv = buffer_views.get(col_bv_i).ok_or("GLB COLOR_0 bufferView OOB")?;
                let col_count = usize::try_from(col_acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0))
                    .map_err(|_| "GLB COLOR_0 count overflow")?;
                let ctype = col_acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(5126);
                let num_comps: usize = match col_acc.get("type").and_then(|v| v.as_str()) {
                    Some("VEC3") => 3,
                    Some("VEC4") => 4,
                    _ => 0,
                };
                let comp_sz: usize = match ctype {
                    5121 => 1,
                    5123 => 2,
                    5126 => 4,
                    _ => 0,
                };
                if col_count == pos_count && num_comps >= 3 && comp_sz > 0 {
                    let elem_sz = num_comps * comp_sz;
                    let bv_off = usize::try_from(col_bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                        .map_err(|_| "GLB COLOR_0 bufferView offset overflow")?;
                    let acc_off = usize::try_from(col_acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                        .map_err(|_| "GLB COLOR_0 accessor offset overflow")?;
                    let off = bv_off.checked_add(acc_off).ok_or("GLB COLOR_0 offset overflow")?;
                    let stride = usize::try_from(col_bv.get("byteStride").and_then(|v| v.as_u64()).unwrap_or(elem_sz as u64))
                        .map_err(|_| "GLB COLOR_0 stride overflow")?;
                    let end_opt = col_count
                        .checked_sub(1)
                        .and_then(|last| last.checked_mul(stride))
                        .and_then(|span| off.checked_add(span))
                        .and_then(|e| e.checked_add(elem_sz));
                    if stride >= elem_sz && end_opt.is_some_and(|e| e <= bin.len()) {
                        let mut cols = Vec::with_capacity(col_count);
                        for i in 0..col_count {
                            let base = off + i * stride;
                            let mut lin = [1.0f32; 4];
                            for (k, ch) in lin.iter_mut().enumerate().take(num_comps) {
                                let o = base + k * comp_sz;
                                *ch = match ctype {
                                    5121 => bin[o] as f32 / 255.0,
                                    5123 => u16::from_le_bytes([bin[o], bin[o + 1]]) as f32 / 65535.0,
                                    5126 => {
                                        let v = f32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]]);
                                        if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 }
                                    }
                                    _ => 1.0,
                                };
                            }
                            cols.push(crate::export::linear_rgba_to_srgb(lin));
                        }
                        Some(cols)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            // Optional extra COLOR_1..3 layers (`F22`), TANGENT (`F5`), JOINTS_0/WEIGHTS_0 (`F5`),
            // morph targets (`F5`), and custom _* Point attributes (`F21`).
            let mut extra_colors: Vec<(usize, Vec<[f32; 4]>)> = Vec::new();
            for ck in 1..=3usize {
                let ckey = format!("COLOR_{ck}");
                if let Some(cacc_i) = prim
                    .get("attributes")
                    .and_then(|a| a.get(&ckey))
                    .and_then(|v| v.as_u64())
                {
                    if let Ok(Some(rows)) = glb_read_f64_accessor::<4>(bin, accessors, buffer_views, cacc_i, pos_count, "VEC4", &ckey) {
                        extra_colors.push((
                            ck,
                            rows.into_iter()
                                .map(|c| crate::export::linear_rgba_to_srgb([c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32]))
                                .collect(),
                        ));
                    } else if let Ok(Some(rows)) = glb_read_f64_accessor::<3>(bin, accessors, buffer_views, cacc_i, pos_count, "VEC3", &ckey) {
                        extra_colors.push((
                            ck,
                            rows.into_iter()
                                .map(|c| crate::export::linear_rgba_to_srgb([c[0] as f32, c[1] as f32, c[2] as f32, 1.0]))
                                .collect(),
                        ));
                    }
                }
            }
            if let Some(t_acc_i) = prim.get("attributes").and_then(|a| a.get("TANGENT")).and_then(|v| v.as_u64()) {
                if let Some(rows) = glb_read_f64_accessor::<4>(bin, accessors, buffer_views, t_acc_i, pos_count, "VEC4", "TANGENT")? {
                    let entry = out.named_attributes.attributes.entry("tangent".into()).or_insert_with(|| {
                        crate::core::model::attributes::NamedAttribute::new(
                            "tangent",
                            crate::core::model::attributes::AttributeDomain::Point,
                            crate::core::model::attributes::AttributeStorage::Quaternion(Vec::new()),
                        )
                    });
                    if let crate::core::model::attributes::AttributeStorage::Quaternion(ref mut q) = entry.storage {
                        q.resize(out.verts.len(), [1.0, 1.0, 0.0, 0.0]);
                        for (li, &wn) in local_v.iter().enumerate() {
                            let tv = mat4_transform_vec(&world_m, Vec3::new(rows[li][0], rows[li][1], rows[li][2]));
                            let conv_t = if convert_yup { Vec3::new(tv.x, -tv.z, tv.y) } else { tv };
                            let u = if conv_t.len_sq() > 1e-18 { conv_t.normalized() } else { Vec3::X };
                            if wn < q.len() {
                                q[wn] = [rows[li][3], u.x, u.y, u.z];
                            }
                        }
                    }
                }
            }
            if let Some(j_acc_i) = prim.get("attributes").and_then(|a| a.get("JOINTS_0")).and_then(|v| v.as_u64()) {
                if let Some(rows) = glb_read_f64_accessor::<4>(bin, accessors, buffer_views, j_acc_i, pos_count, "VEC4", "JOINTS_0")? {
                    let entry = out.named_attributes.attributes.entry("gltf_joints_0".into()).or_insert_with(|| {
                        crate::core::model::attributes::NamedAttribute::new(
                            "gltf_joints_0",
                            crate::core::model::attributes::AttributeDomain::Point,
                            crate::core::model::attributes::AttributeStorage::Quaternion(Vec::new()),
                        )
                    });
                    if let crate::core::model::attributes::AttributeStorage::Quaternion(ref mut q) = entry.storage {
                        q.resize(out.verts.len(), [0.0; 4]);
                        for (li, &wn) in local_v.iter().enumerate() {
                            if wn < q.len() {
                                q[wn] = rows[li];
                            }
                        }
                    }
                }
            }
            if let Some(w_acc_i) = prim.get("attributes").and_then(|a| a.get("WEIGHTS_0")).and_then(|v| v.as_u64()) {
                if let Some(rows) = glb_read_f64_accessor::<4>(bin, accessors, buffer_views, w_acc_i, pos_count, "VEC4", "WEIGHTS_0")? {
                    let entry = out.named_attributes.attributes.entry("gltf_weights_0".into()).or_insert_with(|| {
                        crate::core::model::attributes::NamedAttribute::new(
                            "gltf_weights_0",
                            crate::core::model::attributes::AttributeDomain::Point,
                            crate::core::model::attributes::AttributeStorage::Quaternion(Vec::new()),
                        )
                    });
                    if let crate::core::model::attributes::AttributeStorage::Quaternion(ref mut q) = entry.storage {
                        q.resize(out.verts.len(), [0.0; 4]);
                        for (li, &wn) in local_v.iter().enumerate() {
                            if wn < q.len() {
                                q[wn] = rows[li];
                            }
                        }
                    }
                }
            }
            if let Some(targets_arr) = prim.get("targets").and_then(|v| v.as_array()) {
                for (ti, tval) in targets_arr.iter().enumerate() {
                    if let Some(p_acc_i) = tval.get("POSITION").and_then(|v| v.as_u64()) {
                        if let Some(rows) = glb_read_f64_accessor::<3>(bin, accessors, buffer_views, p_acc_i, pos_count, "VEC3", "TARGET_POSITION")? {
                            let mname = format!("morph_target_{ti}");
                            let entry = out.named_attributes.attributes.entry(mname.clone()).or_insert_with(|| {
                                crate::core::model::attributes::NamedAttribute::new(
                                    mname,
                                    crate::core::model::attributes::AttributeDomain::Point,
                                    crate::core::model::attributes::AttributeStorage::Float3(Vec::new()),
                                )
                            });
                            if let crate::core::model::attributes::AttributeStorage::Float3(ref mut vecs) = entry.storage {
                                vecs.resize(out.verts.len(), Vec3::ZERO);
                                for (li, &wn) in local_v.iter().enumerate() {
                                    let dv = mat4_transform_vec(&world_m, Vec3::new(rows[li][0], rows[li][1], rows[li][2]));
                                    let conv_d = if convert_yup { Vec3::new(dv.x, -dv.z, dv.y) } else { dv };
                                    if wn < vecs.len() {
                                        vecs[wn] = conv_d;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(attr_obj) = prim.get("attributes").and_then(|v| v.as_object()) {
                for (key, acc_val) in attr_obj {
                    if !key.starts_with('_') {
                        continue;
                    }
                    let Some(acc_i) = acc_val.as_u64() else { continue };
                    let acc_type = accessors.get(acc_i as usize).and_then(|a| a.get("type")).and_then(|t| t.as_str()).unwrap_or("");
                    match acc_type {
                        "SCALAR" => {
                            if let Ok(Some(rows)) = glb_read_f64_accessor::<1>(bin, accessors, buffer_views, acc_i, pos_count, "SCALAR", key) {
                                let entry = out.named_attributes.attributes.entry(key.clone()).or_insert_with(|| {
                                    crate::core::model::attributes::NamedAttribute::new(
                                        key.clone(),
                                        crate::core::model::attributes::AttributeDomain::Point,
                                        crate::core::model::attributes::AttributeStorage::Float(Vec::new()),
                                    )
                                });
                                if let crate::core::model::attributes::AttributeStorage::Float(ref mut vals) = entry.storage {
                                    vals.resize(out.verts.len(), 0.0);
                                    for (li, &wn) in local_v.iter().enumerate() {
                                        if wn < vals.len() {
                                            vals[wn] = rows[li][0];
                                        }
                                    }
                                }
                            }
                        }
                        "VEC3" => {
                            if let Ok(Some(rows)) = glb_read_f64_accessor::<3>(bin, accessors, buffer_views, acc_i, pos_count, "VEC3", key) {
                                let entry = out.named_attributes.attributes.entry(key.clone()).or_insert_with(|| {
                                    crate::core::model::attributes::NamedAttribute::new(
                                        key.clone(),
                                        crate::core::model::attributes::AttributeDomain::Point,
                                        crate::core::model::attributes::AttributeStorage::Float3(Vec::new()),
                                    )
                                });
                                if let crate::core::model::attributes::AttributeStorage::Float3(ref mut vals) = entry.storage {
                                    vals.resize(out.verts.len(), Vec3::ZERO);
                                    for (li, &wn) in local_v.iter().enumerate() {
                                        let v = mat4_transform_vec(&world_m, Vec3::new(rows[li][0], rows[li][1], rows[li][2]));
                                        let cv = if convert_yup { Vec3::new(v.x, -v.z, v.y) } else { v };
                                        if wn < vals.len() {
                                            vals[wn] = cv;
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }

            // Optional TEXCOORD_0 (audit F5): per-POSITION UVs with V
            // flipped back (glTF V-down -> engine V-up, mirroring exporter).
            let local_uvs: Option<Vec<[f32; 2]>> = match prim
                .get("attributes")
                .and_then(|a| a.get("TEXCOORD_0"))
                .and_then(|v| v.as_u64())
            {
                Some(uv_acc_i) => glb_read_f64_accessor::<2>(bin, accessors, buffer_views, uv_acc_i, pos_count, "VEC2", "TEXCOORD_0")?
                    .map(|rows| {
                        rows.into_iter()
                            .map(|uv| [
                                if uv[0].is_finite() { uv[0] as f32 } else { 0.0 },
                                if uv[1].is_finite() { (1.0 - uv[1]) as f32 } else { 0.0 },
                            ])
                            .collect()
                    }),
                None => None,
            };

            // Audit F20 residual: extra UV sets TEXCOORD_1..7 import
            // as named uv_layers "UVMap.k" (glTF carries no names).
            let mut extra_uvs: Vec<(usize, Vec<[f32; 2]>)> = Vec::new();
            for k in 1..=7usize {
                let key = format!("TEXCOORD_{k}");
                if let Some(acc_i) = prim
                    .get("attributes")
                    .and_then(|a| a.get(&key))
                    .and_then(|v| v.as_u64())
                {
                    if let Some(rows) = glb_read_f64_accessor::<2>(
                        bin,
                        accessors,
                        buffer_views,
                        acc_i,
                        pos_count,
                        "VEC2",
                        &key,
                    )? {
                        extra_uvs.push((
                            k,
                            rows.into_iter()
                                .map(|uv| [
                                    if uv[0].is_finite() { uv[0] as f32 } else { 0.0 },
                                    if uv[1].is_finite() { (1.0 - uv[1]) as f32 } else { 0.0 },
                                ])
                                .collect(),
                        ));
                    }
                }
            }

            // Optional NORMAL (audit F5): inverse-transpose world transform,
            // then the same Y-up conversion as positions; accumulated per
            // welded vertex and normalized at part finalization.
            let local_normals: Option<Vec<Vec3>> = match prim
                .get("attributes")
                .and_then(|a| a.get("NORMAL"))
                .and_then(|v| v.as_u64())
            {
                Some(n_acc_i) => glb_read_f64_accessor::<3>(bin, accessors, buffer_views, n_acc_i, pos_count, "VEC3", "NORMAL")?
                    .map(|rows| {
                        rows.into_iter()
                            .map(|rn| {
                                let n = Vec3::new(rn[0], rn[1], rn[2]);
                                if !n.x.is_finite() || !n.y.is_finite() || !n.z.is_finite() || n.len_sq() < 1e-18 {
                                    return Vec3::ZERO;
                                }
                                let t = mat4_transform_normal(&world_m, n);
                                let t = if convert_yup { Vec3::new(t.x, -t.z, t.y) } else { t };
                                if t.len_sq() > 1e-18 { t.normalized() } else { Vec3::ZERO }
                            })
                            .collect()
                    }),
                None => None,
            };
            if let Some(ref normals) = local_normals {
                if out.vertex_normals.len() < out.verts.len() {
                    out.vertex_normals.resize(out.verts.len(), Vec3::ZERO);
                }
                for (li, &wn) in local_v.iter().enumerate() {
                    let n = normals[li];
                    if n.len_sq() > 0.0 && wn < out.vertex_normals.len() {
                        out.vertex_normals[wn] = out.vertex_normals[wn] + n;
                    }
                }
            }

            // Optional PBR material
            let mat_slot: Option<u16> = prim
                .get("material")
                .and_then(|v| v.as_u64())
                .map(|mi| mi as usize)
                .and_then(|mi| {
                    if let Some(&slot) = mat_map.get(&mi) {
                        return Some(slot);
                    }
                    let mval = mats_arr?.get(mi)?;
                    let pbr = mval.get("pbrMetallicRoughness");
                    // glTF 2.0: alpha is ignored unless alphaMode is BLEND or MASK (default OPAQUE).
                    let uses_alpha = matches!(mval.get("alphaMode").and_then(|v| v.as_str()), Some("BLEND" | "MASK"));
                    let col = pbr
                        .and_then(|p| p.get("baseColorFactor"))
                        .and_then(|v| v.as_array())
                        .filter(|a| a.len() >= 3)
                        .map(|a| {
                            crate::export::linear_rgba_to_srgb([
                                a[0].as_f64().unwrap_or(0.7) as f32,
                                a[1].as_f64().unwrap_or(0.7) as f32,
                                a[2].as_f64().unwrap_or(0.7) as f32,
                                a.get(3).and_then(|x| x.as_f64()).filter(|_| uses_alpha).unwrap_or(1.0) as f32,
                            ])
                        })
                        .unwrap_or([1.0; 4]);
                    let metallic = pbr.and_then(|p| p.get("metallicFactor")).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                    let roughness = pbr.and_then(|p| p.get("roughnessFactor")).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                    let emissive = mval
                        .get("emissiveFactor")
                        .and_then(|v| v.as_array())
                        .filter(|a| a.len() >= 3)
                        .map(|a| [
                            crate::export::linear_to_srgb(a[0].as_f64().unwrap_or(0.0) as f32),
                            crate::export::linear_to_srgb(a[1].as_f64().unwrap_or(0.0) as f32),
                            crate::export::linear_to_srgb(a[2].as_f64().unwrap_or(0.0) as f32),
                        ])
                        .unwrap_or([0.0, 0.0, 0.0]);
                    let exts = mval.get("extensions");
                    let emissive_strength = exts
                        .and_then(|e| e.get("KHR_materials_emissive_strength"))
                        .and_then(|e| e.get("emissiveStrength"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.0) as f32;
                    let transmission = exts
                        .and_then(|e| e.get("KHR_materials_transmission"))
                        .and_then(|e| e.get("transmissionFactor"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0) as f32;
                    let ior = exts
                        .and_then(|e| e.get("KHR_materials_ior"))
                        .and_then(|e| e.get("ior"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.5) as f32;
                    let double_sided = mval
                        .get("doubleSided")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    // K-MAT18: KHR extension factors round-trip into Material.
                    let ext_f = |ext: &str, field: &str| -> f32 {
                        exts.and_then(|e| e.get(ext))
                            .and_then(|e| e.get(field))
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0) as f32
                    };
                    let clearcoat = ext_f("KHR_materials_clearcoat", "clearcoatFactor");
                    let clearcoat_roughness =
                        ext_f("KHR_materials_clearcoat", "clearcoatRoughnessFactor");
                    // KHR sheen has no strength factor: presence implies the
                    // layer is active (strength 1.0 round-trip approximation).
                    let sheen = if exts.and_then(|e| e.get("KHR_materials_sheen")).is_some() {
                        1.0
                    } else {
                        0.0
                    };
                    let sheen_roughness = ext_f("KHR_materials_sheen", "sheenRoughnessFactor");
                    let sheen_color = exts
                        .and_then(|e| e.get("KHR_materials_sheen"))
                        .and_then(|e| e.get("sheenColorFactor"))
                        .and_then(|v| v.as_array())
                        .filter(|a| a.len() >= 3)
                        .map(|a| [
                            crate::export::linear_to_srgb(a[0].as_f64().unwrap_or(0.0) as f32),
                            crate::export::linear_to_srgb(a[1].as_f64().unwrap_or(0.0) as f32),
                            crate::export::linear_to_srgb(a[2].as_f64().unwrap_or(0.0) as f32),
                        ])
                        .unwrap_or([1.0, 1.0, 1.0]);
                    let iridescence = ext_f("KHR_materials_iridescence", "iridescenceFactor");
                    let anisotropy = ext_f("KHR_materials_anisotropy", "anisotropyStrength");
                    let mtoon = exts
                        .and_then(|e| e.get("VRMC_materials_mtoon"))
                        .map(|mt| {
                            let lin3 = |key: &str, fallback: [f32; 3]| -> [f32; 3] {
                                mt.get(key)
                                    .and_then(|v| v.as_array())
                                    .filter(|a| a.len() >= 3)
                                    .map(|a| [
                                        crate::export::linear_to_srgb(a[0].as_f64().unwrap_or(0.0) as f32),
                                        crate::export::linear_to_srgb(a[1].as_f64().unwrap_or(0.0) as f32),
                                        crate::export::linear_to_srgb(a[2].as_f64().unwrap_or(0.0) as f32),
                                    ])
                                    .unwrap_or(fallback)
                            };
                            crate::mesh::MtoonParams {
                                shade_color: lin3("shadeColorFactor", [0.0, 0.0, 0.0]),
                                outline_width: mt
                                    .get("outlineWidthFactor")
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.0) as f32,
                                outline_color: lin3("outlineColorFactor", [0.0, 0.0, 0.0]),
                            }
                        });

                    let name = mval.get("name").and_then(|v| v.as_str()).unwrap_or("imported_mat").to_string();
                    // Slot 0 stays the default material so primitives without one keep it (#187).
                    if out.materials.is_empty() {
                        out.materials.push(Material::default());
                    }
                    let slot = out.materials.len() as u16;
                    out.materials.push(Material {
                        name,
                        color: col,
                        metallic,
                        roughness,
                        emissive,
                        emissive_strength,
                        transmission,
                        ior,
                        double_sided,
                        clearcoat,
                        clearcoat_roughness,
                        sheen,
                        sheen_color,
                        sheen_roughness,
                        iridescence,
                        anisotropy,
                        mtoon,
                    });
                    mat_map.insert(mi, slot);
                    Some(slot)
                });

            // Read triangle local indices (0..pos_count) so both vertices and COLOR_0 align.
            let local_indices: Vec<usize> = if let Some(idx_acc_i) = prim.get("indices").and_then(|v| v.as_u64()) {
                let idx_acc = accessors.get(idx_acc_i as usize).ok_or("GLB indices accessor OOB")?;
                let idx_bv_i = idx_acc.get("bufferView").and_then(|v| v.as_u64()).ok_or("GLB indices missing bufferView")? as usize;
                let idx_bv = buffer_views.get(idx_bv_i).ok_or("GLB indices bufferView OOB")?;
                let count = usize::try_from(idx_acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0))
                    .map_err(|_| "GLB indices count overflow")?;
                let ctype = idx_acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(5123);
                let idx_bv_off = usize::try_from(idx_bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                    .map_err(|_| "GLB indices bufferView offset overflow")?;
                let idx_acc_off = usize::try_from(idx_acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                    .map_err(|_| "GLB indices accessor offset overflow")?;
                let ioff = idx_bv_off.checked_add(idx_acc_off).ok_or("GLB indices offset overflow")?;
                let elem_sz = match ctype {
                    5121 => 1usize,
                    5123 => 2usize,
                    5125 => 4usize,
                    other => return Err(format!("GLB unsupported index componentType {other}")),
                };
                let iend = count.checked_mul(elem_sz).and_then(|n| ioff.checked_add(n));
                if iend.is_none_or(|end| end > bin.len()) {
                    return Err("GLB indices buffer out of bounds".into());
                }
                if count > MAX_IMPORT_FACES * 3 + 3 {
                    return Err(format!("GLB exceeds max face budget ({MAX_IMPORT_FACES})"));
                }
                let mut v = Vec::with_capacity(count);
                for i in 0..count {
                    let o = ioff + i * elem_sz;
                    let ix = match ctype {
                        5121 => bin[o] as usize,
                        5123 => u16::from_le_bytes([bin[o], bin[o + 1]]) as usize,
                        5125 => u32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]]) as usize,
                        _ => 0,
                    };
                    if ix >= local_v.len() {
                        return Err("GLB index exceeds POSITION count".into());
                    }
                    v.push(ix);
                }
                v
            } else {
                (0..local_v.len()).collect()
            };

            for tri_local in local_indices.chunks_exact(3) {
                if face_count >= MAX_IMPORT_FACES {
                    return Err(format!("GLB exceeds max face budget ({MAX_IMPORT_FACES})"));
                }
                let tri = [local_v[tri_local[0]], local_v[tri_local[1]], local_v[tri_local[2]]];
                if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
                    let (ordered, col_ord) = if flip_winding {
                        ([tri[0], tri[2], tri[1]], [tri_local[0], tri_local[2], tri_local[1]])
                    } else {
                        ([tri[0], tri[1], tri[2]], [tri_local[0], tri_local[1], tri_local[2]])
                    };
                    face_count += 1;
                    let fi = out.add_face(SmallVec::from_slice(&ordered), 0, Some("imported"));
                    if let Some(slot) = mat_slot {
                        out.faces[fi].mat_id = slot;
                    }
                    if let Some(ref cols) = local_colors {
                        out.faces[fi].colors = vec![cols[col_ord[0]], cols[col_ord[1]], cols[col_ord[2]]];
                    }
                    if let Some(ref uvs) = local_uvs {
                        out.faces[fi].uvs = vec![uvs[col_ord[0]], uvs[col_ord[1]], uvs[col_ord[2]]];
                    }
                    for (k, rows) in &extra_uvs {
                        out.uv_layers
                            .entry(format!("UVMap.{k}"))
                            .or_default()
                            .push(vec![
                                rows[col_ord[0]],
                                rows[col_ord[1]],
                                rows[col_ord[2]],
                            ]);
                    }
                    for (ck, rows) in &extra_colors {
                        out.color_layers
                            .entry(format!("Color.{ck}"))
                            .or_default()
                            .push(vec![
                                rows[col_ord[0]],
                                rows[col_ord[1]],
                                rows[col_ord[2]],
                            ]);
                    }
                    // Audit F6: keep glTF split normals per corner
                    // (weld averaging into vertex_normals remains as the
                    // legacy channel).
                    if let Some(ref normals) = local_normals {
                        out.faces[fi].corner_normals =
                            vec![normals[col_ord[0]], normals[col_ord[1]], normals[col_ord[2]]];
                    }
                }
            }
        }
        if separate_parts {
            if !out.faces.is_empty() {
                let fallback = format!("part_{}", parts.len() + 1);
                let base = name.filter(|name| !name.is_empty()).unwrap_or(&fallback);
                let mut unique = base.to_owned();
                let mut suffix = 2;
                while !names.insert(unique.clone()) {
                    unique = format!("{base}_{suffix}");
                    suffix += 1;
                }
                drop_unused_default_slot(&mut out);
                normalize_vertex_normals(&mut out);
                parts.push((unique, std::mem::take(&mut out)));
            } else {
                out = PolyMesh::new();
            }
            weld.clear();
            weld_quant = None;
            mat_map.clear();
        }
    }
    if !separate_parts && !out.faces.is_empty() {
        drop_unused_default_slot(&mut out);
        normalize_vertex_normals(&mut out);
        parts.push((String::new(), out));
    }
    if parts.is_empty() {
        return Err(if separate_parts { "GLB contained no visual triangle meshes" } else { "GLB contained no triangle meshes" }.into());
    }
    Ok(parts)
}

/// Load the active scene as named CAD parts from a binary glTF file.
/// Drop the reserved default material slot (#187) when every face has a real material.
fn drop_unused_default_slot(out: &mut PolyMesh) {
    if !out.materials.is_empty() && out.faces.iter().all(|f| f.mat_id != 0) {
        out.materials.remove(0);
        for f in &mut out.faces {
            f.mat_id -= 1;
        }
    }
}

pub fn read_glb_parts_file(path: &Path, yup: Option<bool>) -> Result<Vec<(String, PolyMesh)>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(MAX_IMPORT_BYTES as u64 + 1).read_to_end(&mut bytes)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    read_glb_parts(&bytes, yup)
}

/// Convert named static geometry into the explicit boolean union of its solids.
/// Verified multi-shell parts (including cavities) can be used as a single operand.
pub fn union_glb_parts(parts: Vec<(String, PolyMesh)>) -> Result<PolyMesh, String> {
    use crate::boolean::{boolean_op, check_overlapping_components, BoolOp, OverlapCheck};
    use crate::invariants::MeshInvariants;

    const MAX_OPERANDS: usize = 128;
    let mut operands = Vec::new();
    for (name, mesh) in parts {
        match check_overlapping_components(&mesh) {
            OverlapCheck::Clear => operands.push(mesh),
            OverlapCheck::Unverified => return Err(format!("cannot verify shells in '{name}'")),
            OverlapCheck::Overlap => {
                let groups = crate::boolean::connected_face_groups(&mesh);
                if operands.len() + groups.len() > MAX_OPERANDS {
                    return Err(format!("solid conversion exceeds {MAX_OPERANDS} operands"));
                }
                for group in groups {
                    let mut shell = PolyMesh::new();
                    let mut indices = HashMap::new();
                    for fi in group {
                        let src = &mesh.faces[fi];
                        let ring = src.verts.iter().map(|&v| {
                            *indices.entry(v).or_insert_with(|| shell.add_vert(mesh.verts[v]))
                        }).collect::<SmallVec<[usize; 4]>>();
                        let fi = shell.add_face(ring, src.op_id, Some("imported"));
                        shell.faces[fi].mat_id = src.mat_id;
                        if src.corner_normals.len() == src.verts.len() {
                            shell.faces[fi].corner_normals = src.corner_normals.clone();
                        }
                    }
                    if shell.signed_volume() <= 0.0 {
                        return Err(format!("cannot union inward or volume-less shell in '{name}'"));
                    }
                    shell.materials.clone_from(&mesh.materials);
                    operands.push(shell);
                }
            }
        }
        if operands.len() > MAX_OPERANDS {
            return Err(format!("solid conversion exceeds {MAX_OPERANDS} operands"));
        }
    }
    for operand in &operands {
        let inv = MeshInvariants::compute(operand);
        if !inv.watertight || !inv.consistent_winding || inv.has_negligible_volume() {
            return Err("solid conversion requires closed, consistently wound operands".into());
        }
    }
    let mut operands = operands.into_iter();
    let first = operands.next().ok_or("no visual solids to union")?;
    operands.try_fold(first, |out, shell| boolean_op(&out, &shell, BoolOp::Union, None, 0))
}

/// Import a `.ply` mesh from bytes (`ascii`, `binary_little_endian`, or `binary_big_endian`).
pub fn read_ply_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    read_ply_bytes_with_limits(bytes, MAX_IMPORT_BYTES, MAX_IMPORT_FACES)
}

/// Import a binary (v7100–v7700) or ASCII `.fbx` mesh from bytes.
pub fn read_fbx_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    read_fbx_bytes_with_limits(bytes, MAX_IMPORT_BYTES, MAX_IMPORT_FACES)
}

/// Import a USD (`.usda` ASCII or `.usdc` PXR-USDC) mesh from bytes.
pub fn read_usd_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    read_usd_bytes_with_limits(bytes, MAX_IMPORT_BYTES, MAX_IMPORT_FACES)
}

fn read_abc_bytes_with_limits(
    bytes: &[u8],
    max_bytes: usize,
    max_faces: usize,
    yup: Option<bool>,
    sample_index: usize,
) -> Result<PolyMesh, String> {
    if bytes.len() > max_bytes {
        return Err(format!("ABC exceeds max size ({max_bytes} bytes)"));
    }
    let archive = read_alembic_ogawa_bytes(bytes)?;
    let y_up = yup.unwrap_or(true);
    let mut mesh = PolyMesh::new();
    for obj in archive.objects {
        let sidx = sample_index.min(obj.point_samples.len().saturating_sub(1));
        let Some(pts0) = obj.point_samples.get(sidx) else { continue };
        // F13: independently clamp per-property sample indices so mixed-cadence caches decode consistently.
        let ns_idx = sample_index.min(obj.normal_samples.len().saturating_sub(1));
        let uv_sidx = sample_index.min(obj.uv_samples.len().saturating_sub(1));
        let fc_sidx = sample_index.min(obj.face_count_samples.len().saturating_sub(1));
        let fi_sidx = sample_index.min(obj.face_index_samples.len().saturating_sub(1));
        let face_counts: &[i32] = obj
            .face_count_samples
            .get(fc_sidx)
            .map(Vec::as_slice)
            .unwrap_or(&obj.face_counts);
        let face_indices: &[i32] = obj
            .face_index_samples
            .get(fi_sidx)
            .map(Vec::as_slice)
            .unwrap_or(&obj.face_indices);
        // GEO-03: apply the selected sample's xform (column-major 4x4,
        // same convention as the writer) in file space before the
        // Y-up -> Z-up conversion; stored normals get the same transform.
        let xf = obj
            .xform_samples
            .get(sample_index.min(obj.xform_samples.len().saturating_sub(1)))
            .or_else(|| obj.xform_samples.first())
            .copied();
        // Direction transform shared by stored normals (xform + Y-up).
        let xf_dir = |n: [f32; 3]| -> Vec3 {
            let tn = match xf {
                Some(m) => Vec3::new(
                    m[0] * n[0] as f64 + m[4] * n[1] as f64 + m[8] * n[2] as f64,
                    m[1] * n[0] as f64 + m[5] * n[1] as f64 + m[9] * n[2] as f64,
                    m[2] * n[0] as f64 + m[6] * n[1] as f64 + m[10] * n[2] as f64,
                ),
                None => Vec3::new(n[0] as f64, n[1] as f64, n[2] as f64),
            };
            if y_up { Vec3::new(tn.x, -tn.z, tn.y) } else { tn }
        };
        let base = mesh.verts.len();
        for &p in pts0 {
            let sp = match xf {
                Some(m) => [
                    m[0] * p[0] as f64 + m[4] * p[1] as f64 + m[8] * p[2] as f64 + m[12],
                    m[1] * p[0] as f64 + m[5] * p[1] as f64 + m[9] * p[2] as f64 + m[13],
                    m[2] * p[0] as f64 + m[6] * p[1] as f64 + m[10] * p[2] as f64 + m[14],
                ],
                None => [p[0] as f64, p[1] as f64, p[2] as f64],
            };
            let v = if y_up {
                Vec3::new(sp[0], -sp[2], sp[1])
            } else {
                Vec3::new(sp[0], sp[1], sp[2])
            };
            mesh.add_vert(v);
        }
        // GEO-03: carry the stored per-vertex normals of the selected
        // sample through the same xform + Y-up conversion as the points.
        if let Some(ns) = obj.normal_samples.get(ns_idx).filter(|ns| ns.len() == pts0.len()) {
            mesh.vertex_normals.resize(mesh.verts.len(), Vec3::ZERO);
            for (j, n) in ns.iter().enumerate() {
                let tn = xf_dir(*n);
                mesh.vertex_normals[base + j] = if tn.len_sq() > 1e-18 { tn.normalized() } else { Vec3::ZERO };
            }
        }
        // Audit F12: face-varying (per-corner) normals — when the sample
        // is corner-count sized (Blender writes N with geoScope=fvr),
        // average per vertex through the same xform + Y-up conversion.
        let total_corners: usize = face_counts.iter().map(|&c| c.max(0) as usize).sum();
        let ns_fvr = obj.normal_samples.get(ns_idx).filter(|ns| {
            ns.len() == total_corners && total_corners > 0 && ns.len() != pts0.len()
        });
        if mesh.vertex_normals.len() < base + pts0.len() {
            if let Some(ns) = ns_fvr {
                mesh.vertex_normals.resize(base + pts0.len(), Vec3::ZERO);
                let mut ccursor = 0usize;
                for &cnt_i in face_counts {
                    let cnt = cnt_i.max(0) as usize;
                    for k in 0..cnt {
                        let vi = face_indices
                            .get(ccursor + k)
                            .copied()
                            .unwrap_or(0)
                            .max(0) as usize;
                        let n = ns[ccursor + k];
                        let tn = xf_dir(n);
                        if base + vi < mesh.vertex_normals.len() {
                            mesh.vertex_normals[base + vi] += tn;
                        }
                    }
                    ccursor += cnt;
                }
                for j in 0..pts0.len() {
                    let n = mesh.vertex_normals[base + j];
                    mesh.vertex_normals[base + j] =
                        if n.len_sq() > 1e-18 { n.normalized() } else { Vec3::ZERO };
                }
            }
        }
        let uv_vals = obj.uv_samples.get(uv_sidx);
        let mut cursor = 0usize;
        for &cnt_i in face_counts {
            let cnt = cnt_i.max(0) as usize;
            if cursor + cnt > face_indices.len() {
                return Err("ABC face_indices shorter than face_counts sum".into());
            }
            if cnt >= 3 {
                if mesh.faces.len() >= max_faces {
                    return Err(format!("ABC exceeds max face budget ({max_faces})"));
                }
                let ring: SmallVec<[usize; 4]> = face_indices[cursor..cursor + cnt]
                    .iter()
                    .map(|&i| base + i.max(0) as usize)
                    .collect();
                let nf = mesh.add_face(ring, 0, Some("imported"));
                // Audit F12: per-corner UVs from the `uv` GeomParam
                // (direct corner order or via `.indices` remap).
                if let Some(vals) = uv_vals {
                    let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(cnt);
                    let mut complete = true;
                    for k in 0..cnt {
                        let uv = if !obj.uv_indices.is_empty() {
                            obj.uv_indices
                                .get(cursor + k)
                                .and_then(|&ix| vals.get(ix.max(0) as usize).copied())
                        } else {
                            vals.get(cursor + k).copied()
                        };
                        match uv {
                            Some(u) => uvs.push(u),
                            None => {
                                complete = false;
                                break;
                            }
                        }
                    }
                    if complete && uvs.len() == cnt {
                        mesh.faces[nf].uvs = uvs;
                    }
                }
                // Audit F20: populate extra named UV GeomParams into mesh.uv_layers.
                for (lname, extra_samples, extra_indices) in &obj.extra_uv_layers {
                    if let Some(vals) = extra_samples.get(sample_index.min(extra_samples.len().saturating_sub(1))) {
                        let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(cnt);
                        let mut complete = true;
                        for k in 0..cnt {
                            let uv = if !extra_indices.is_empty() {
                                extra_indices
                                    .get(cursor + k)
                                    .and_then(|&ix| vals.get(ix.max(0) as usize).copied())
                            } else {
                                vals.get(cursor + k).copied()
                            };
                            match uv {
                                Some(u) => uvs.push(u),
                                None => {
                                    complete = false;
                                    break;
                                }
                            }
                        }
                        if complete && uvs.len() == cnt {
                            mesh.uv_layers.entry(lname.clone()).or_default().push(uvs);
                        }
                    }
                }
                // Audit F6: face-varying normals stored per corner.
                // File order is CW; the reader reversed face_indices to
                // CCW, so imported corner k maps to file corner cnt-1-k.
                if let Some(ns) = ns_fvr {
                    mesh.faces[nf].corner_normals = (0..cnt)
                        .map(|k| xf_dir(ns[cursor + (cnt - 1 - k)]))
                        .collect();
                }
                // Populate vertex/corner colors from Alembic `.arbGeomParams`.
                for (li, (cname, csamps, cidxs)) in obj.color_layers.iter().enumerate() {
                    if let Some(cvals) = csamps.get(sample_index.min(csamps.len().saturating_sub(1))) {
                        let mut fcols: Vec<[f32; 4]> = Vec::with_capacity(cnt);
                        for k in 0..cnt {
                            let c = if !cidxs.is_empty() {
                                cidxs.get(cursor + k).and_then(|&ix| cvals.get(ix.max(0) as usize).copied())
                            } else if cvals.len() == total_corners {
                                cvals.get(cursor + (cnt - 1 - k)).copied()
                            } else {
                                face_indices
                                    .get(cursor + k)
                                    .and_then(|&vi| cvals.get(vi.max(0) as usize).copied())
                            };
                            if let Some(cv) = c {
                                fcols.push(cv);
                            }
                        }
                        if fcols.len() == cnt {
                            if li == 0 {
                                mesh.faces[nf].colors = fcols.clone();
                            }
                            mesh.color_layers.entry(cname.clone()).or_default().push(fcols);
                            if mesh.active_color_layer.is_none() {
                                mesh.active_color_layer = Some(cname.clone());
                            }
                        }
                    }
                }
            }
            cursor += cnt;
        }
    }
    if !mesh.faces.is_empty() && mesh.faces.iter().all(|f| !f.uvs.is_empty()) {
        let uvs: Vec<Vec<[f32; 2]>> = mesh.faces.iter().map(|f| f.uvs.clone()).collect();
        mesh.uv_layers.entry("UVMap".into()).or_insert(uvs);
        mesh.active_uv_layer.get_or_insert_with(|| "UVMap".into());
    }
    if mesh.faces.is_empty() {
        return Err("ABC contained no valid polygon faces".into());
    }
    Ok(mesh)
}

fn xml_attr_val<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    for quote in ['"', '\''] {
        let needle = format!("{name}={quote}");
        if let Some(pos) = tag.find(&needle) {
            let rest = &tag[pos + needle.len()..];
            if let Some(end) = rest.find(quote) {
                return Some(&rest[..end]);
            }
        }
    }
    None
}

fn hex_rgba_3mf(s: &str) -> Option<[f32; 4]> {
    let h = s.trim().trim_start_matches('#');
    if h.len() == 6 || h.len() == 8 {
        let r = u8::from_str_radix(&h[0..2], 16).ok()? as f32 / 255.0;
        let g = u8::from_str_radix(&h[2..4], 16).ok()? as f32 / 255.0;
        let b = u8::from_str_radix(&h[4..6], 16).ok()? as f32 / 255.0;
        let a = if h.len() == 8 { u8::from_str_radix(&h[6..8], 16).ok()? as f32 / 255.0 } else { 1.0 };
        return Some([r, g, b, a]);
    }
    None
}

/// Pure-Rust 3MF (`.3mf`) importer supporting OPC ZIP Store/Deflate packages, `<vertex>`, `<triangle>`,
/// `<basematerials>/<base displaycolor=...>`, and `<model unit=...>` (`F24`).
pub fn read_3mf_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(format!("3MF exceeds max size ({MAX_IMPORT_BYTES} bytes)"));
    }
    let mut off = 0usize;
    let mut model_xml: Option<String> = None;
    while off + 30 <= bytes.len() {
        let sig = u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        if sig != 0x0403_4B50 {
            if let Some(next_off) = bytes[off..].windows(4).position(|w| w == 0x0403_4B50u32.to_le_bytes()) {
                off += next_off;
                continue;
            }
            break;
        }
        let method = u16::from_le_bytes([bytes[off + 8], bytes[off + 9]]);
        let comp_sz = u32::from_le_bytes([bytes[off + 18], bytes[off + 19], bytes[off + 20], bytes[off + 21]]) as usize;
        let uncomp_sz = u32::from_le_bytes([bytes[off + 22], bytes[off + 23], bytes[off + 24], bytes[off + 25]]) as usize;
        let name_len = u16::from_le_bytes([bytes[off + 26], bytes[off + 27]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[off + 28], bytes[off + 29]]) as usize;
        let data_start = off + 30 + name_len + extra_len;
        if data_start > bytes.len() {
            break;
        }
        let name = String::from_utf8_lossy(&bytes[off + 30..off + 30 + name_len]).to_ascii_lowercase();
        let data_end = if comp_sz > 0 {
            data_start.saturating_add(comp_sz).min(bytes.len())
        } else {
            bytes[data_start..]
                .windows(4)
                .position(|w| w == 0x0403_4B50u32.to_le_bytes() || w == 0x0201_4B50u32.to_le_bytes())
                .map(|p| data_start + p)
                .unwrap_or(bytes.len())
        };
        if name.ends_with(".model") {
            let raw = &bytes[data_start..data_end];
            let decoded = match method {
                0 => raw.to_vec(),
                8 => crate::nodes::io_formats::inflate_deflate_limited(
                    raw,
                    Some(uncomp_sz.max(MAX_IMPORT_BYTES.min(64 * 1024 * 1024))),
                )
                .map_err(|e| format!("3MF deflate failed: {e}"))?,
                _ => return Err(format!("3MF unsupported ZIP compression method {method}")),
            };
            model_xml = Some(String::from_utf8(decoded).map_err(|e| format!("3MF model UTF-8: {e}"))?);
            break;
        }
        off = data_end.max(data_start + 1);
    }
    let xml = model_xml.ok_or("3MF archive contained no .model entry")?;
    let mut mesh = PolyMesh::new();
    let mut base_groups: HashMap<String, Vec<Material>> = HashMap::new();
    let mut cur_bm_id: Option<String> = None;
    let mut mat_slot_map: HashMap<(String, usize), u16> = HashMap::new();
    let mut object_vert_offset: usize = 0;

    let mut pos = 0usize;
    while let Some(lt) = xml[pos..].find('<') {
        let abs_lt = pos + lt;
        let Some(gt) = xml[abs_lt..].find('>') else { break };
        let tag = xml[abs_lt + 1..abs_lt + gt].trim();
        pos = abs_lt + gt + 1;
        if tag.starts_with("basematerials") {
            cur_bm_id = xml_attr_val(tag, "id").map(str::to_string);
            if let Some(ref bid) = cur_bm_id {
                base_groups.entry(bid.clone()).or_default();
            }
        } else if tag.starts_with("/basematerials") {
            cur_bm_id = None;
        } else if tag.starts_with("base ") || tag == "base" {
            if let Some(ref bid) = cur_bm_id {
                let name = xml_attr_val(tag, "name").unwrap_or("3mf_mat").to_string();
                let color = xml_attr_val(tag, "displaycolor")
                    .and_then(hex_rgba_3mf)
                    .unwrap_or([0.8, 0.8, 0.8, 1.0]);
                base_groups.entry(bid.clone()).or_default().push(Material {
                    name,
                    color,
                    ..Material::default()
                });
            }
        } else if tag.starts_with("object") {
            object_vert_offset = mesh.verts.len();
        } else if tag.starts_with("vertex") {
            let x: f64 = xml_attr_val(tag, "x").and_then(|s| s.parse().ok()).unwrap_or(0.0);
            let y: f64 = xml_attr_val(tag, "y").and_then(|s| s.parse().ok()).unwrap_or(0.0);
            let z: f64 = xml_attr_val(tag, "z").and_then(|s| s.parse().ok()).unwrap_or(0.0);
            if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                return Err("3MF contains non-finite vertex".into());
            }
            mesh.add_vert(Vec3::new(x, y, z));
        } else if tag.starts_with("triangle") {
            if mesh.faces.len() >= MAX_IMPORT_FACES {
                return Err(format!("3MF exceeds max face budget ({MAX_IMPORT_FACES})"));
            }
            let v1 = xml_attr_val(tag, "v1").and_then(|s| s.parse::<usize>().ok());
            let v2 = xml_attr_val(tag, "v2").and_then(|s| s.parse::<usize>().ok());
            let v3 = xml_attr_val(tag, "v3").and_then(|s| s.parse::<usize>().ok());
            if let (Some(a), Some(b), Some(c)) = (v1, v2, v3) {
                let va = object_vert_offset + a;
                let vb = object_vert_offset + b;
                let vc = object_vert_offset + c;
                if va < mesh.verts.len() && vb < mesh.verts.len() && vc < mesh.verts.len() && va != vb && vb != vc && va != vc {
                    let fi = mesh.add_face(SmallVec::from_slice(&[va, vb, vc]), 0, Some("imported"));
                    if let (Some(pid), Some(p1)) = (xml_attr_val(tag, "pid"), xml_attr_val(tag, "p1").and_then(|s| s.parse::<usize>().ok())) {
                        if let Some(m) = base_groups.get(pid).and_then(|list| list.get(p1)) {
                            let slot = *mat_slot_map.entry((pid.to_string(), p1)).or_insert_with(|| {
                                mesh.add_material(m.clone())
                            });
                            mesh.faces[fi].mat_id = slot;
                        }
                    }
                }
            }
        }
    }
    if mesh.faces.is_empty() {
        return Err("3MF contained no valid triangles".into());
    }
    Ok(mesh)
}

fn step_split_top_args(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut start = 0usize;
    let bytes = body.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => in_str = !in_str,
            b'(' if !in_str => depth += 1,
            b')' if !in_str => depth = (depth - 1).max(0),
            b',' if !in_str && depth == 0 => {
                out.push(body[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(body[start..].trim().to_string());
    out
}

fn step_parse_refs(expr: &str) -> Vec<usize> {
    expr.split(|c: char| c == ',' || c == '(' || c == ')' || c.is_whitespace())
        .filter_map(|t| t.strip_prefix('#').and_then(|n| n.parse::<usize>().ok()))
        .collect()
}

/// Pure-Rust faceted/B-Rep ISO 10303-21 STEP importer (`CLOSED_SHELL` & `OPEN_SHELL` `ADVANCED_FACE`s) (`F24`).
pub fn read_step_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(format!("STEP exceeds max size ({MAX_IMPORT_BYTES} bytes)"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "STEP must be valid UTF-8 ASCII".to_string())?;
    let mut entities: HashMap<usize, (String, String)> = HashMap::new();
    let mut merged = String::with_capacity(text.len());
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            merged.push_str(trimmed);
            merged.push(' ');
        }
    }
    for stmt in merged.split(';') {
        let s = stmt.trim();
        if !s.starts_with('#') {
            continue;
        }
        let Some(eq) = s.find('=') else { continue };
        let Ok(id) = s[1..eq].trim().parse::<usize>() else { continue };
        let rhs = s[eq + 1..].trim();
        let Some(open) = rhs.find('(') else { continue };
        let Some(close) = rhs.rfind(')') else { continue };
        if close <= open {
            continue;
        }
        let etype = rhs[..open].trim().to_ascii_uppercase();
        let args = rhs[open + 1..close].trim().to_string();
        entities.insert(id, (etype, args));
    }

    let mut cartesian: HashMap<usize, Vec3> = HashMap::new();
    let mut vertex_pt: HashMap<usize, usize> = HashMap::new();
    let mut edge_curve: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut oriented_edge: HashMap<usize, (usize, bool)> = HashMap::new();
    let mut edge_loops: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut poly_loops: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut face_outer_bounds: HashMap<usize, usize> = HashMap::new();
    let mut advanced_faces: Vec<usize> = Vec::new();
    let mut bb = Aabb::empty();

    for (&id, (etype, args)) in &entities {
        let parts = step_split_top_args(args);
        match etype.as_str() {
            "CARTESIAN_POINT" if parts.len() >= 2 => {
                let coords: Vec<f64> = parts[1]
                    .trim_matches(|c| c == '(' || c == ')')
                    .split(',')
                    .filter_map(|v| v.trim().parse::<f64>().ok())
                    .collect();
                if coords.len() == 3 && coords.iter().all(|v| v.is_finite()) {
                    let p = Vec3::new(coords[0], coords[1], coords[2]);
                    bb.include(p);
                    cartesian.insert(id, p);
                }
            }
            "VERTEX_POINT" if parts.len() >= 2 => {
                if let Some(&cp) = step_parse_refs(&parts[1]).first() {
                    vertex_pt.insert(id, cp);
                }
            }
            "EDGE_CURVE" if parts.len() >= 3 => {
                if let (Some(&v0), Some(&v1)) = (step_parse_refs(&parts[1]).first(), step_parse_refs(&parts[2]).first()) {
                    edge_curve.insert(id, (v0, v1));
                }
            }
            "ORIENTED_EDGE" if parts.len() >= 5 => {
                if let Some(&eid) = step_parse_refs(&parts[3]).first() {
                    let sense = !parts[4].contains(".F.");
                    oriented_edge.insert(id, (eid, sense));
                }
            }
            "EDGE_LOOP" if parts.len() >= 2 => {
                edge_loops.insert(id, step_parse_refs(&parts[1]));
            }
            "POLY_LOOP" if parts.len() >= 2 => {
                poly_loops.insert(id, step_parse_refs(&parts[1]));
            }
            "FACE_OUTER_BOUND" | "FACE_BOUND" if parts.len() >= 2 => {
                if let Some(&lid) = step_parse_refs(&parts[1]).first() {
                    face_outer_bounds.insert(id, lid);
                }
            }
            "ADVANCED_FACE" => {
                if let Some(fb) = parts.get(1).and_then(|s| step_parse_refs(s).into_iter().next()) {
                    advanced_faces.push(fb);
                }
            }
            _ => {}
        }
    }

    let quant = weld_quant_from_aabb(&bb);
    let mut mesh = PolyMesh::new();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::new();
    for fb_id in advanced_faces {
        if mesh.faces.len() >= MAX_IMPORT_FACES {
            return Err(format!("STEP exceeds max face budget ({MAX_IMPORT_FACES})"));
        }
        let Some(&loop_id) = face_outer_bounds.get(&fb_id) else { continue };
        let mut ring_pts: Vec<Vec3> = Vec::new();
        if let Some(cp_refs) = poly_loops.get(&loop_id) {
            for r in cp_refs {
                if let Some(&p) = cartesian.get(r) {
                    ring_pts.push(p);
                }
            }
        } else if let Some(oe_refs) = edge_loops.get(&loop_id) {
            for &oe_id in oe_refs {
                let Some(&(ec_id, sense)) = oriented_edge.get(&oe_id) else { continue };
                let Some(&(vp0, vp1)) = edge_curve.get(&ec_id) else { continue };
                let start_vp = if sense { vp0 } else { vp1 };
                if let Some(&cp) = vertex_pt.get(&start_vp) {
                    if let Some(&p) = cartesian.get(&cp) {
                        ring_pts.push(p);
                    }
                }
            }
        }
        let mut ring: SmallVec<[usize; 4]> = SmallVec::new();
        for p in ring_pts {
            let vi = *weld.entry(weld_key_q(p, quant)).or_insert_with(|| mesh.add_vert(p));
            if ring.last().copied() != Some(vi) {
                ring.push(vi);
            }
        }
        if ring.len() >= 3 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() >= 3 {
            mesh.add_face(ring, 0, Some("imported"));
        }
    }
    if mesh.faces.is_empty() {
        return Err("STEP contained no triangulated/BREP faces".into());
    }
    Ok(mesh)
}

/// Import mesh bytes by format extension
/// (`glb`, `obj`, `ply`, `stl`, `fbx`, `usd`, `usda`, `usdc`, `abc`, `3mf`, `step`, `stp`)
/// with explicit resource limits and options.
pub fn import_mesh_bytes_with_options(
    bytes: &[u8],
    ext: &str,
    opts: &ImportOptions,
) -> Result<PolyMesh, String> {
    let mut mesh = match ext.trim_start_matches('.').to_lowercase().as_str() {
        "glb" => {
            if bytes.len() > opts.max_bytes {
                return Err(format!("GLB exceeds max size ({} bytes)", opts.max_bytes));
            }
            read_glb_bytes_with_opts(bytes, opts.yup)?
        }
        "obj" => read_obj_bytes_with_limits(bytes, opts.max_bytes, opts.max_faces)?,
        "ply" => read_ply_bytes_with_limits(bytes, opts.max_bytes, opts.max_faces)?,
        "fbx" => read_fbx_bytes_with_limits(bytes, opts.max_bytes, opts.max_faces)?,
        "usd" | "usda" | "usdc" => read_usd_bytes_with_options(bytes, opts.max_bytes, opts.max_faces, opts.sample_index)?,
        "abc" => read_abc_bytes_with_limits(bytes, opts.max_bytes, opts.max_faces, opts.yup, opts.sample_index)?,
        "3mf" => {
            if bytes.len() > opts.max_bytes {
                return Err(format!("3MF exceeds max size ({} bytes)", opts.max_bytes));
            }
            read_3mf_bytes(bytes)?
        }
        "step" | "stp" => {
            if bytes.len() > opts.max_bytes {
                return Err(format!("STEP exceeds max size ({} bytes)", opts.max_bytes));
            }
            read_step_bytes(bytes)?
        }
        "stl" => {
            if bytes.len() > opts.max_bytes {
                return Err(format!("STL exceeds max size ({} bytes)", opts.max_bytes));
            }
            read_stl_bytes(bytes)?
        }
        other => {
            return Err(format!(
                "unsupported import extension '.{other}' (supported: .glb, .obj, .ply, .stl, .fbx, .usd, .usda, .usdc, .abc, .3mf, .step, .stp)"
            ));
        }
    };
    if opts.fix_winding {
        ensure_outward_winding_if_closed(&mut mesh);
    }
    Ok(mesh)
}

/// Import mesh bytes by format extension (`glb`, `obj`, `ply`, `stl`, `fbx`, `usd`, `usda`, `usdc`, `abc`, `3mf`, `step`, `stp`)
/// with optional `yup` override for `.glb`.
pub fn import_mesh_bytes_with_opts(bytes: &[u8], ext: &str, yup: Option<bool>) -> Result<PolyMesh, String> {
    import_mesh_bytes_with_options(
        bytes,
        ext,
        &ImportOptions {
            yup,
            ..ImportOptions::default()
        },
    )
}

/// Import mesh bytes by format extension.
pub fn import_mesh_bytes(bytes: &[u8], ext: &str) -> Result<PolyMesh, String> {
    import_mesh_bytes_with_opts(bytes, ext, None)
}

/// Import mesh file from disk by extension (loading companion `.mtl` for `.obj` when referenced by `mtllib`).
pub fn import_mesh_with_opts(path: &Path, yup: Option<bool>) -> Result<PolyMesh, String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if ext.eq_ignore_ascii_case("obj") {
        if let Ok(text) = std::str::from_utf8(&bytes) {
            let mut combined_mtl = String::new();
            for line in text.lines() {
                let l = line.split('#').next().unwrap_or("").trim();
                if let Some(rest) = l.strip_prefix("mtllib") {
                    let rel = rest.trim();
                    if !rel.is_empty() {
                        if let Some(dir) = path.parent() {
                            if let Ok(m) = std::fs::read_to_string(dir.join(rel)) {
                                combined_mtl.push_str(&m);
                                combined_mtl.push('\n');
                            }
                        }
                    }
                }
            }
            if !combined_mtl.is_empty() {
                return read_obj_with_mtl_bytes(&bytes, Some(combined_mtl.as_bytes()), MAX_IMPORT_BYTES, MAX_IMPORT_FACES);
            }
        }
    }
    import_mesh_bytes_with_opts(&bytes, ext, yup)
}

/// Import mesh file from disk by extension (`.glb`, `.obj`, `.stl`).
pub fn import_mesh(path: &Path) -> Result<PolyMesh, String> {
    import_mesh_with_opts(path, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abc_xform_sample_offsets_imported_points() {
        // GEO-03: the wrapper must apply the object's first xform sample
        // (column-major) instead of discarding it.
        let mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let mut xf = [0.0f64; 16];
        xf[0] = 1.0;
        xf[5] = 1.0;
        xf[10] = 1.0;
        xf[15] = 1.0;
        xf[12] = 10.0;
        let sample = crate::core::io::alembic::AlembicObjectSample {
            name: "box",
            xform_frames: vec![xf],
            mesh_frames: vec![&mesh],
        };
        let bytes = crate::core::io::alembic::write_alembic_ogawa_bytes(
            &[sample],
            crate::core::io::alembic::AlembicExportOptions::default(),
        )
        .unwrap();
        let back = import_mesh_bytes_with_options(&bytes, "abc", &ImportOptions::default()).unwrap();
        let bb = back.aabb();
        assert!(
            (bb.min.x - 9.0).abs() < 1e-6 && (bb.max.x - 11.0).abs() < 1e-6,
            "xform +10 x must shift box to [9, 11], got min={} max={}",
            bb.min.x,
            bb.max.x
        );
    }

    #[test]
    fn obj_import_stores_vertex_normals() {
        let obj = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvn 0 0 2\nf 1//1 2//1 3//1 4//1\n";
        let m = read_obj_bytes_with_limits(obj.as_bytes(), 1024 * 1024, 1000).unwrap();
        assert_eq!(m.vertex_normals.len(), m.verts.len());
        // Audit F2: OBJ +Z normal maps to engine -Y ((x,-z,y) o 0,0,2).
        assert!(
            m.vertex_normals.iter().all(|n| (n.len() - 1.0).abs() < 1e-12 && n.y < -0.999 && n.z.abs() < 1e-12),
            "normalized stored normals expected: {:?}",
            m.vertex_normals
        );
    }

    #[test]
    fn obj_split_normals_survive_roundtrip_per_corner() {
        // Audit F6 regression: two triangles share welded vertices but
        // carry distinct per-corner normals; the split must survive
        // import, export, and re-import (not averaged away).
        let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\nvn 0 0 1\nvn 0 1 0\nf 1//1 2//1 3//1\nf 2//2 4//2 3//2\n";
        let m = read_obj_bytes_with_limits(obj.as_bytes(), 1024 * 1024, 1000).unwrap();
        assert_eq!(m.faces.len(), 2);
        // OBJ vn (0,0,1) -> engine (0,-1,0); OBJ vn (0,1,0) -> engine (0,0,1).
        assert!(
            m.faces[0]
                .corner_normals
                .iter()
                .all(|n| (n.y + 1.0).abs() < 1e-9 && n.x.abs() < 1e-9 && n.z.abs() < 1e-9),
            "face0 split normals: {:?}",
            m.faces[0].corner_normals
        );
        assert!(
            m.faces[1]
                .corner_normals
                .iter()
                .all(|n| (n.z - 1.0).abs() < 1e-9 && n.x.abs() < 1e-9 && n.y.abs() < 1e-9),
            "face1 split normals: {:?}",
            m.faces[1].corner_normals
        );
        let bytes = crate::core::io::export::write_obj_bytes(&m).unwrap();
        let m2 = read_obj_bytes_with_limits(&bytes, 1024 * 1024, 1000).unwrap();
        assert_eq!(m2.faces.len(), 2);
        assert!(
            m2.faces[0]
                .corner_normals
                .iter()
                .all(|n| (n.y + 1.0).abs() < 1e-5),
            "roundtrip face0 split normals: {:?}",
            m2.faces[0].corner_normals
        );
        assert!(
            m2.faces[1]
                .corner_normals
                .iter()
                .all(|n| (n.z - 1.0).abs() < 1e-5),
            "roundtrip face1 split normals: {:?}",
            m2.faces[1].corner_normals
        );
    }

    #[test]
    fn obj_axes_convert_to_blender_zup_on_import_and_export() {
        // Audit F2 regression: Blender 5.3.1 exports engine vertex
        // (3,5,7) as OBJ `v 3 7 -5` (forward=-Z, up=+Y defaults).
        let obj = "v 3 7 -5\nv 4 7 -5\nv 4 8 -5\nv 3 8 -5\nf 1 2 3 4\n";
        let m = read_obj_bytes_with_limits(obj.as_bytes(), 1024 * 1024, 1000).unwrap();
        assert!(
            m.verts.iter().any(|v| (v.x - 3.0).abs() < 1e-12 && (v.y - 5.0).abs() < 1e-12 && (v.z - 7.0).abs() < 1e-12),
            "OBJ (3,7,-5) must land at engine (3,5,7): {:?}",
            m.verts
        );
        let bytes = crate::core::io::export::write_obj_bytes(&m).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(
            text.contains("v 3.000000 7.000000 -5.000000"),
            "export must emit Blender-default OBJ axes, got:\n{text}"
        );
    }

    #[test]
    fn abc_blender_fixture_imports_mesh_uvs_and_averaged_normals() {
        // Audit F12 regression (import side): Blender 5.3.1 cube export
        // imports as an 8-vert/6-face solid with per-face UVs and
        // per-vertex normals averaged from face-varying N.
        let bytes = include_bytes!("test_fixtures/blender_cube.abc");
        let m = import_mesh_bytes_with_options(bytes, "abc", &ImportOptions::default()).unwrap();
        assert_eq!(m.verts.len(), 8, "cube verts");
        assert_eq!(m.faces.len(), 6, "cube faces");
        let inv = crate::invariants::MeshInvariants::compute(&m);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        assert!((inv.volume - 8.0).abs() < 1e-4, "cube volume 8, got {}", inv.volume);
        assert!(
            m.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
            "every face must carry per-corner UVs"
        );
        assert!(
            m.faces.iter().all(|f| f.corner_normals.len() == f.verts.len()),
            "F6: every face must carry per-corner split normals"
        );
        assert_eq!(m.vertex_normals.len(), 8, "averaged per-vertex normals");
        assert!(
            m.vertex_normals.iter().all(|n| (n.len() - 1.0).abs() < 1e-3),
            "unit averaged normals: {:?}",
            m.vertex_normals
        );
    }

    #[test]
    fn abc_sample_index_selects_point_sample() {
        let m0 = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let mut m1 = m0.clone();
        for v in &mut m1.verts {
            v.x *= 3.0;
        }
        let sample = crate::core::io::alembic::AlembicObjectSample {
            name: "box",
            xform_frames: vec![],
            mesh_frames: vec![&m0, &m1],
        };
        let bytes = crate::core::io::alembic::write_alembic_ogawa_bytes(
            &[sample],
            crate::core::io::alembic::AlembicExportOptions::default(),
        )
        .unwrap();
        let back0 = import_mesh_bytes_with_options(&bytes, "abc", &ImportOptions::default()).unwrap();
        assert!((back0.aabb().size().x - 2.0).abs() < 1e-6, "sample 0 span {}", back0.aabb().size().x);
        let opts1 = ImportOptions {
            sample_index: 1,
            ..ImportOptions::default()
        };
        let back1 = import_mesh_bytes_with_options(&bytes, "abc", &opts1).unwrap();
        assert!((back1.aabb().size().x - 6.0).abs() < 1e-6, "sample 1 span {}", back1.aabb().size().x);
        assert_eq!(back1.vertex_normals.len(), back1.verts.len(), "stored normals follow the selected sample");
    }

    #[test]
    fn glb_roundtrip_preserves_uvs_and_normals() {
        // Audit F5 regression: TEXCOORD_0 and NORMAL must survive import.
        let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        for f in &mut m.faces {
            f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        }
        let bytes = crate::core::export::export_mesh_bytes(&m, "glb").unwrap();
        let back = read_glb_bytes(&bytes).unwrap();
        assert!(
            back.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
            "F5: GLB roundtrip must preserve per-corner UVs"
        );
        assert_eq!(back.vertex_normals.len(), back.verts.len(), "F5: GLB NORMAL must be stored per-vertex");
        assert!(
            back.vertex_normals.iter().all(|n| n.len_sq() < 1e-12 || ((n.len() - 1.0).abs() < 1e-4)),
            "stored GLB normals must be unit length: {:?}",
            back.vertex_normals
        );
        // Audit F6: split normals also persist per corner (box faces
        // triangulate to 3 verts each in GLB).
        assert!(
            back.faces
                .iter()
                .all(|f| f.corner_normals.len() == f.verts.len()),
            "F6: GLB roundtrip must preserve per-corner normals"
        );
    }

    #[test]
    fn glb_roundtrip_preserves_second_uv_layer_as_texcoord_1() {
        // Audit F20 residual: named UV layers never reached IO.
        // Extra aligned layers export as TEXCOORD_1.. and import
        // back as uv_layers["UVMap.1"] (glTF has no layer names).
        let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        for f in &mut m.faces {
            f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        }
        m.uv_layers.insert(
            "LightMap".to_string(),
            m.faces
                .iter()
                .map(|f| f.uvs.iter().map(|uv| [1.0 - uv[0], uv[1]]).collect())
                .collect(),
        );
        let bytes = crate::core::export::export_mesh_bytes(&m, "glb").unwrap();
        let back = read_glb_bytes(&bytes).unwrap();
        assert!(
            back.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
            "TEXCOORD_0 survives"
        );
        let layer = back
            .uv_layers
            .get("UVMap.1")
            .expect("second layer imported as UVMap.1");
        assert_eq!(layer.len(), back.faces.len());
        assert!(layer.iter().all(|row| row.len() == 3));
        for (fi, f) in back.faces.iter().enumerate() {
            for ci in 0..f.verts.len() {
                assert!(
                    ((f.uvs[ci][0] + layer[fi][ci][0]) - 1.0).abs() < 1e-6,
                    "layer uv complements active uv at face {fi} corner {ci}"
                );
                assert!((f.uvs[ci][1] - layer[fi][ci][1]).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn stl_import_preserves_facet_normals_per_corner() {
        // Audit F23 residual: STL facet normals were discarded
        // (binary reader skipped the 12 normal bytes; ASCII parser
        // ignored facet lines). Finite nonzero normals persist as
        // per-corner split normals; zero normals (common exporter
        // placeholder) stay absent.
        fn tri_bytes(normal: [f32; 3], pts: [[f32; 3]; 3]) -> Vec<u8> {
            let mut v = Vec::new();
            for c in normal {
                v.extend_from_slice(&c.to_le_bytes());
            }
            for p in pts {
                for c in p {
                    v.extend_from_slice(&c.to_le_bytes());
                }
            }
            v.extend_from_slice(&0u16.to_le_bytes());
            v
        }
        let mut bytes = vec![0u8; 80];
        bytes.extend_from_slice(&2u32.to_le_bytes());
        bytes.extend(tri_bytes(
            [1.0, 0.0, 0.0],
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
        ));
        bytes.extend(tri_bytes(
            [0.0, 0.0, 0.0],
            [[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
        ));
        let m = read_stl_bytes(&bytes).unwrap();
        assert_eq!(m.faces.len(), 2);
        assert_eq!(m.faces[0].corner_normals.len(), 3);
        assert!(
            m.faces[0]
                .corner_normals
                .iter()
                .all(|n| (n.x - 1.0).abs() < 1e-12 && n.y.abs() < 1e-12 && n.z.abs() < 1e-12),
            "{:?}",
            m.faces[0].corner_normals
        );
        assert!(
            m.faces[1].corner_normals.is_empty(),
            "zero facet normal means absent: {:?}",
            m.faces[1].corner_normals
        );

        let ascii = "solid t\n facet normal 0 2 0\n  outer loop\n   vertex 0 0 0\n   vertex 1 0 0\n   vertex 0 1 0\n  endloop\n endfacet\nendsolid t\n";
        let m2 = read_stl_bytes(ascii.as_bytes()).unwrap();
        assert_eq!(m2.faces.len(), 1);
        assert_eq!(m2.faces[0].corner_normals.len(), 3);
        assert!(
            m2.faces[0]
                .corner_normals
                .iter()
                .all(|n| (n.y - 1.0).abs() < 1e-12),
            "{:?}",
            m2.faces[0].corner_normals
        );
    }

    #[test]
    fn obj_import_preserves_split_normals_and_marks_sharp_edges() {
        // E16/E18: two perpendicular quads sharing an edge with split OBJ normals
        // preserve per-corner normals and mark the sharp seam in `sharp_edges`
        // instead of synthesizing a blurred 45-deg vertex normal at shared corners.
        let obj = "\
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 0 0 1
v 0 1 1
vn 0 0 1
vn 1 0 0
f 1//1 2//1 3//1 4//1
f 1//2 4//2 6//2 5//2
";
        let m = import_mesh_bytes(obj.as_bytes(), "obj").unwrap();
        assert_eq!(m.faces.len(), 2);
        // OBJ Y-up -> engine Z-up converts vn (0,0,1) to (0,-1,0) and (1,0,0) to (1,0,0).
        assert!(m.faces[0].corner_normals.iter().all(|n| (n.y + 1.0).abs() < 1e-6));
        assert!(m.faces[1].corner_normals.iter().all(|n| (n.x - 1.0).abs() < 1e-6));
        assert!(!m.sharp_edges.is_empty(), "E16: split-normal crease must populate sharp_edges");
        assert!(
            m.vertex_normals.is_empty() || m.vertex_normals.iter().any(|n| n.len_sq() < 1e-12),
            "E18: shared sharp corners must not synthesize diagonal averaged vertex_normals"
        );
    }

    #[test]
    fn f4_import_preserves_inward_winding_unless_fix_winding_enabled() {
        let mut flipped = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        flipped.flip_winding();
        assert!(flipped.signed_volume() < -7.9);
        let obj = crate::core::io::export::write_obj_bytes(&flipped).unwrap();

        let kept = import_mesh_bytes_with_options(&obj, "obj", &ImportOptions::default()).unwrap();
        assert!(
            kept.signed_volume() < -7.9,
            "F4: default import must preserve intentional inward winding, got {}",
            kept.signed_volume()
        );

        let fixed = import_mesh_bytes_with_options(
            &obj,
            "obj",
            &ImportOptions {
                fix_winding: true,
                ..ImportOptions::default()
            },
        )
        .unwrap();
        assert!(
            fixed.signed_volume() > 7.9,
            "F4: fix_winding=true flips closed negative-volume shell outward, got {}",
            fixed.signed_volume()
        );
    }

    #[test]
    fn f5_f20_f21_f22_glb_roundtrips_tangent_joints_morph_color_layers_and_custom_attrs() {
        use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
        let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let nv = m.verts.len();
        m.set_named_attribute(NamedAttribute::new(
            "tangent",
            AttributeDomain::Point,
            AttributeStorage::Quaternion(vec![[-1.0, 1.0, 0.0, 0.0]; nv]),
        ))
        .unwrap();
        m.set_named_attribute(NamedAttribute::new(
            "gltf_joints_0",
            AttributeDomain::Point,
            AttributeStorage::Quaternion(vec![[1.0, 2.0, 0.0, 0.0]; nv]),
        ))
        .unwrap();
        m.set_named_attribute(NamedAttribute::new(
            "gltf_weights_0",
            AttributeDomain::Point,
            AttributeStorage::Quaternion(vec![[0.75, 0.25, 0.0, 0.0]; nv]),
        ))
        .unwrap();
        m.set_named_attribute(NamedAttribute::new(
            "morph_target_0",
            AttributeDomain::Point,
            AttributeStorage::Float3(vec![Vec3::new(0.0, 0.0, 0.5); nv]),
        ))
        .unwrap();
        m.set_named_attribute(NamedAttribute::new(
            "heat",
            AttributeDomain::Point,
            AttributeStorage::Float((0..nv).map(|i| i as f64 * 0.1).collect()),
        ))
        .unwrap();
        for f in &mut m.faces {
            f.colors = vec![[1.0, 0.2, 0.2, 1.0]; f.verts.len()];
        }
        m.color_layers.insert(
            "MaskCol".into(),
            m.faces
                .iter()
                .map(|f| vec![[0.1, 0.8, 0.3, 1.0]; f.verts.len()])
                .collect(),
        );

        let glb = crate::core::io::export::export_mesh_bytes(&m, "glb").unwrap();
        let back = import_mesh_bytes(&glb, "glb").unwrap();
        assert!(back.named_attributes.get("tangent").is_some(), "F5: TANGENT imported");
        assert!(back.named_attributes.get("gltf_joints_0").is_some(), "F5: JOINTS_0 imported");
        assert!(back.named_attributes.get("gltf_weights_0").is_some(), "F5: WEIGHTS_0 imported");
        assert!(back.named_attributes.get("morph_target_0").is_some(), "F5: morph target imported");
        assert!(back.named_attributes.get("_heat").is_some(), "F21: custom scalar attribute roundtripped");
        assert!(!back.color_layers.is_empty(), "F22: extra COLOR_1 color_layer preserved");
    }

    #[test]
    fn f14_f23_f24_obj_mtl_stl_ascii_3mf_and_open_step_roundtrip() {
        // F14: OBJ + MTL material roundtrip
        let mut cube = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        cube.materials.push(Material {
            name: "copper".into(),
            color: [0.85, 0.45, 0.25, 0.9],
            metallic: 0.92,
            roughness: 0.22,
            ..Material::default()
        });
        let (obj_b, mtl_opt) = crate::core::io::export::write_obj_with_mtl_bytes(&cube).unwrap();
        let mtl_b = mtl_opt.expect("companion mtl");
        let obj_txt = std::str::from_utf8(&obj_b).unwrap();
        assert!(obj_txt.contains("mtllib model.mtl"));
        let obj_re = read_obj_with_mtl_bytes(&obj_b, Some(&mtl_b), MAX_IMPORT_BYTES, MAX_IMPORT_FACES).unwrap();
        assert_eq!(obj_re.materials[0].name, "copper");
        assert!((obj_re.materials[0].color[0] - 0.85).abs() < 1e-3);
        assert!((obj_re.materials[0].metallic - 0.92).abs() < 1e-3);

        // F23: ASCII STL roundtrip with per-subtri normals on a non-planar quad
        let mut twist = PolyMesh::new();
        twist.add_vert(Vec3::new(0.0, 0.0, 0.0));
        twist.add_vert(Vec3::new(1.0, 0.0, 0.0));
        twist.add_vert(Vec3::new(1.0, 1.0, 0.5));
        twist.add_vert(Vec3::new(0.0, 1.0, 0.0));
        twist.add_face(SmallVec::from_slice(&[0, 1, 2, 3]), 0, None);
        let stl_ascii = crate::core::io::export::write_stl_ascii_bytes(&twist).unwrap();
        let stl_txt = std::str::from_utf8(&stl_ascii).unwrap();
        assert!(stl_txt.contains("solid aetheria_mesh") && stl_txt.contains("facet normal"));
        let stl_back = read_stl_bytes(&stl_ascii).unwrap();
        assert_eq!(stl_back.faces.len(), 2);
        let n0 = stl_back.faces[0].corner_normals[0];
        let n1 = stl_back.faces[1].corner_normals[0];
        assert!((n0 - n1).len() > 0.05, "F23: non-planar sub-tris keep distinct normals: {n0:?} vs {n1:?}");

        // F24: 3MF material roundtrip + open STEP export/import roundtrip
        let mf_bytes = crate::core::io::export::write_3mf_bytes_with_unit(&cube, crate::units::Unit::Millimeter).unwrap();
        let mf_back = import_mesh_bytes(&mf_bytes, "3mf").unwrap();
        assert_eq!(mf_back.verts.len(), 8);
        assert_eq!(mf_back.faces.len(), 12);
        assert!(!mf_back.materials.is_empty(), "F24: 3MF basematerials restored");

        let step_open = crate::core::io::export::write_step_bytes(&twist).unwrap();
        let step_txt = std::str::from_utf8(&step_open).unwrap();
        assert!(step_txt.contains("OPEN_SHELL") && step_txt.contains("SHELL_BASED_SURFACE_MODEL"));
        let step_back = import_mesh_bytes(&step_open, "step").unwrap();
        assert_eq!(step_back.faces.len(), 2, "F24: non-planar quad triangulates into 2 planar STEP faces");
        assert_eq!(step_back.verts.len(), 4);
    }

    #[test]
    fn f21_geonodes_named_attributes_sync_with_polymesh() {
        use crate::nodes::{FieldExpr, GeoNodeKind, GeometryNodeGraph};
        use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
        let mut cube = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        cube.set_named_attribute(NamedAttribute::new(
            "pre_attr",
            AttributeDomain::Point,
            AttributeStorage::Float(vec![2.5; cube.verts.len()]),
        ))
        .unwrap();
        let mut nodes = std::collections::BTreeMap::new();
        nodes.insert("in".to_string(), GeoNodeKind::ExternalMesh { input_key: "m".into() });
        nodes.insert(
            "store".to_string(),
            GeoNodeKind::StoreNamedAttribute {
                input: "in".into(),
                name: "post_attr".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::Const { value: 4.0 }),
            },
        );
        let g = GeometryNodeGraph {
            nodes,
            output_node: "store".into(),
        };
        let mut ext = std::collections::BTreeMap::new();
        ext.insert("m".into(), cube);
        let out_mesh = g.evaluate_mesh(&ext).unwrap();
        assert!(out_mesh.named_attributes.get("pre_attr").is_some(), "F21: input mesh named_attributes preserved");
        assert!(out_mesh.named_attributes.get("post_attr").is_some(), "F21: GeoNodes attribute synced to PolyMesh");
    }
}
