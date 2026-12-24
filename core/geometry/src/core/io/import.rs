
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportOptions {
    pub max_bytes: usize,
    pub max_faces: usize,
    pub yup: Option<bool>,
    pub sample_index: usize,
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

fn obj_to_engine(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, -z, y)
}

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

pub fn read_obj_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    read_obj_bytes_with_limits(bytes, MAX_IMPORT_BYTES, MAX_IMPORT_FACES)
}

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
                    if let Some(ti) = vt {
                        face_uvs.push(raw_uvs[ti]);
                    }
                }
                if has_cols {
                    if let Some(c) = raw_vcols[vi] {
                        face_cols.push(c);
                    }
                }
                if has_ns {
                    if let Some(ni) = vn {
                        face_cns.push(raw_normals[ni]);
                    }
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

pub fn read_stl_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(format!("STL exceeds max size ({MAX_IMPORT_BYTES} bytes)"));
    }
    if bytes.len() >= 84 {
        let n_tris = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if n_tris > 0 && n_tris <= MAX_IMPORT_FACES && 84 + n_tris * 50 == bytes.len() {
            let mut raw_pts: Vec<([Vec3; 3], Option<Vec3>)> = Vec::with_capacity(n_tris);
            let mut bb = Aabb::empty();
            for i in 0..n_tris {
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

    let text = std::str::from_utf8(bytes).map_err(|_| "STL is neither valid binary nor UTF-8 ASCII".to_string())?;
    let mut raw_tris: Vec<([Vec3; 3], Option<Vec3>)> = Vec::new();
    let mut bb = Aabb::empty();
    let mut cur: Vec<Vec3> = Vec::with_capacity(3);
    let mut cur_normal: Option<Vec3> = None;
    for line in text.lines() {
        let l = line.trim();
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

fn mat4_transform_normal(m: &[[f64; 4]; 4], n: Vec3) -> Vec3 {
    let det = mat4_det3(m);
    if det.abs() < 1e-300 {
        return Vec3::new(
            m[0][0] * n.x + m[0][1] * n.y + m[0][2] * n.z,
            m[1][0] * n.x + m[1][1] * n.y + m[1][2] * n.z,
            m[2][0] * n.x + m[2][1] * n.y + m[2][2] * n.z,
        );
    }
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
            continue;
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

#[path = "import_glb.rs"]
mod import_glb;
pub use self::import_glb::*;

#[cfg(test)]
#[path = "import_tests.rs"]
mod tests;
