use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::SmallVec;
use std::collections::HashMap;
use std::sync::OnceLock;

const CC0_HEAD_OBJ: &str = include_str!("../../../../assets/cc0_head.obj");
const CC0_HEAD_TARGETS: &str = include_str!("../../../../assets/cc0_head_targets.txt");

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadBaseMeshParams {
    pub scale: f64,
    pub male: f64,
    pub jaw_width: f64,
    pub chin_proj: f64,
    pub cheek_width: f64,
    pub brow_prominence: f64,
    pub nose_length: f64,
    pub nose_width: f64,
    pub nose_proj: f64,
    pub eye_spacing: f64,
    pub eye_depth: f64,
    pub lip_fullness: f64,
    pub mouth_width: f64,
    pub neck_width: f64,
    pub ear_size: f64,
    pub smile: f64,
    pub eyes_closed: f64,
    pub chin_square: f64,
    pub cheek_hollow: f64,
    pub subsurf_levels: usize,
}

impl Default for HeadBaseMeshParams {
    fn default() -> Self {
        Self {
            scale: 1.0,
            male: 0.0,
            jaw_width: 1.0,
            chin_proj: 1.0,
            cheek_width: 1.0,
            brow_prominence: 1.0,
            nose_length: 1.0,
            nose_width: 1.0,
            nose_proj: 1.0,
            eye_spacing: 1.0,
            eye_depth: 1.0,
            lip_fullness: 1.0,
            mouth_width: 1.0,
            neck_width: 1.0,
            ear_size: 1.0,
            smile: 0.0,
            eyes_closed: 0.0,
            chin_square: 0.0,
            cheek_hollow: 0.0,
            subsurf_levels: 1,
        }
    }
}

fn parsed_targets() -> &'static HashMap<&'static str, Vec<(usize, Vec3)>> {
    static CACHE: OnceLock<HashMap<&'static str, Vec<(usize, Vec3)>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut map: HashMap<&'static str, Vec<(usize, Vec3)>> = HashMap::new();
        let mut cur_key: Option<&'static str> = None;
        for line in CC0_HEAD_TARGETS.lines() {
            let mut it = line.split_whitespace();
            match it.next() {
                Some("T") => {
                    let Some(name) = it.next() else {
                        cur_key = None;
                        continue;
                    };
                    let cap: usize = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                    map.entry(name).or_insert_with(|| Vec::with_capacity(cap));
                    cur_key = Some(name);
                }
                Some(idx_s) => {
                    let Some(name) = cur_key else { continue };
                    let Ok(idx) = idx_s.parse::<usize>() else { continue };
                    let (Some(xs), Some(ys), Some(zs)) = (it.next(), it.next(), it.next()) else {
                        continue;
                    };
                    let (Ok(dx), Ok(dy), Ok(dz)) = (xs.parse::<f64>(), ys.parse::<f64>(), zs.parse::<f64>()) else {
                        continue;
                    };
                    if let Some(list) = map.get_mut(name) {
                        list.push((idx, Vec3::new(dx, dy, dz)));
                    }
                }
                None => {}
            }
        }
        map
    })
}

fn apply_target(verts: &mut [Vec3], name: &str, weight: f64) {
    if weight.abs() < 1e-5 {
        return;
    }
    if let Some(deltas) = parsed_targets().get(name) {
        let n = verts.len();
        for &(idx, delta) in deltas {
            if idx < n {
                verts[idx] = verts[idx] + delta * weight;
            }
        }
    }
}

fn gauss3(p: Vec3, c: Vec3, r: Vec3) -> f64 {
    let dx = (p.x - c.x) / r.x;
    let dy = (p.y - c.y) / r.y;
    let dz = (p.z - c.z) / r.z;
    (-0.5 * (dx * dx + dy * dy + dz * dz)).exp()
}

fn apply_fallback_morphs(mut p: Vec3, params: &HeadBaseMeshParams) -> Vec3 {
    let ax = p.x.abs();
    let sx = if p.x < 0.0 { -1.0 } else { 1.0 };
    let sym = Vec3::new(ax, p.y, p.z);

    let brow_d = params.brow_prominence - 1.0;
    if brow_d.abs() > 1e-6 {
        let w = gauss3(sym, Vec3::new(0.028, -0.138, 0.178), Vec3::new(0.036, 0.026, 0.016));
        p.y -= brow_d * 0.010 * w;
    }

    let eye_s_d = params.eye_spacing - 1.0;
    let eye_d_d = params.eye_depth - 1.0;
    if eye_s_d.abs() > 1e-6 || eye_d_d.abs() > 1e-6 {
        let w_eye = gauss3(sym, Vec3::new(0.032, -0.132, 0.160), Vec3::new(0.022, 0.022, 0.016));
        p.x += sx * eye_s_d * 0.010 * w_eye;
        p.y += eye_d_d * 0.010 * w_eye;
    }

    let neck_d = params.neck_width - 1.0;
    if neck_d.abs() > 1e-6 {
        let w_neck = gauss3(sym, Vec3::new(0.0, -0.068, 0.042), Vec3::new(0.095, 0.080, 0.046));
        p.x += sx * neck_d * 0.016 * w_neck * (ax / 0.055).clamp(0.0, 1.0);
    }

    if params.cheek_hollow.abs() > 1e-6 {
        let ch = params.cheek_hollow;
        let w_ch = gauss3(sym, Vec3::new(0.052, -0.112, 0.114), Vec3::new(0.020, 0.026, 0.018));
        p.x -= sx * ch * 0.007 * w_ch;
        p.y += ch * 0.004 * w_ch;
    }

    p
}

pub(crate) fn load_obj_subset(
    obj_text: &str,
    op_id: u32,
    mut map_vert: impl FnMut(Vec3) -> Vec3,
) -> Result<PolyMesh, String> {
    let mut mesh = PolyMesh::new();
    for line in obj_text.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let x: f64 = it
                    .next()
                    .ok_or("invalid cc0 obj vertex x")?
                    .parse()
                    .map_err(|_| "bad cc0 obj vertex x")?;
                let y: f64 = it
                    .next()
                    .ok_or("invalid cc0 obj vertex y")?
                    .parse()
                    .map_err(|_| "bad cc0 obj vertex y")?;
                let z: f64 = it
                    .next()
                    .ok_or("invalid cc0 obj vertex z")?
                    .parse()
                    .map_err(|_| "bad cc0 obj vertex z")?;
                mesh.add_vert(map_vert(Vec3::new(x, y, z)));
            }
            Some("f") => {
                let mut fverts: SmallVec<[usize; 4]> = SmallVec::new();
                for tok in it {
                    let idx_s = tok.split('/').next().unwrap_or(tok);
                    let one_based: usize = idx_s
                        .parse()
                        .map_err(|_| "bad cc0 obj face index")?;
                    if one_based == 0 || one_based > mesh.verts.len() {
                        return Err("cc0 obj face index out of range".into());
                    }
                    fverts.push(one_based - 1);
                }
                if fverts.len() >= 3 {
                    mesh.add_face(fverts, op_id, None);
                }
            }
            _ => {}
        }
    }
    Ok(mesh)
}

pub fn make_head_base_mesh(params: &HeadBaseMeshParams, op_id: u32) -> Result<PolyMesh, String> {
    if !params.scale.is_finite() || params.scale <= 1e-4 {
        return Err("head_base_mesh requires positive finite scale".into());
    }
    let mut mesh = load_obj_subset(CC0_HEAD_OBJ, op_id, |v| v)?;

    apply_target(&mut mesh.verts, "male", params.male.clamp(-1.0, 1.5));
    apply_target(&mut mesh.verts, "jaw_width", (params.jaw_width - 1.0) * 1.4);
    apply_target(&mut mesh.verts, "chin_square", params.chin_square);
    apply_target(&mut mesh.verts, "chin_proj", (params.chin_proj - 1.0) * 1.4);
    apply_target(&mut mesh.verts, "cheek_width", (params.cheek_width - 1.0) * 1.4);
    apply_target(&mut mesh.verts, "nose_width", (params.nose_width - 1.0) * 1.2);
    apply_target(&mut mesh.verts, "nose_proj", (params.nose_proj - 1.0) * 1.4);
    apply_target(&mut mesh.verts, "nose_length", (params.nose_length - 1.0) * 1.4);
    apply_target(&mut mesh.verts, "mouth_width", (params.mouth_width - 1.0) * 1.2);
    apply_target(&mut mesh.verts, "lip_fullness", (params.lip_fullness - 1.0) * 1.2);
    apply_target(&mut mesh.verts, "smile", params.smile.clamp(0.0, 1.5));
    apply_target(&mut mesh.verts, "eyes_closed", params.eyes_closed.clamp(0.0, 1.2));
    apply_target(&mut mesh.verts, "ear_size", (params.ear_size - 1.0) * 1.2);

    for v in &mut mesh.verts {
        *v = apply_fallback_morphs(*v, params) * params.scale;
    }

    mesh.smooth_angle_deg = Some(85.0);
    mesh.weighted_normals = true;
    let levels = params.subsurf_levels.min(2);
    let mut out = if levels > 0 {
        let mut sub = crate::core::ops::subsurf_catmull_clark(&mesh, levels, op_id);
        sub.smooth_angle_deg = Some(85.0);
        sub.weighted_normals = true;
        sub
    } else {
        mesh
    };
    crate::core::primitives::head_zones::apply_anatomical_face_tint(&mut out);
    crate::core::primitives::head_zones::assign_head_facial_uvs(&mut out);
    Ok(out)
}

pub fn trim_head_bust_base(mesh: &PolyMesh, cut_frac: f64, op_id: u32) -> Result<PolyMesh, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("head_bust_trim requires non-empty mesh".into());
    }
    if !cut_frac.is_finite() {
        return Err("head_bust_trim requires finite cut_frac".into());
    }
    let orig_frame = crate::core::primitives::head_zones::HeadZoneFrame::from_mesh(mesh);
    let aabb = mesh.aabb();
    let h = (aabb.max.z - aabb.min.z).max(1e-6);
    let frac = cut_frac.clamp(0.02, 0.20);
    let z_cut = aabb.min.z + frac * h;
    let cx = 0.5 * (aabb.min.x + aabb.max.x);
    let cy = 0.5 * (aabb.min.y + aabb.max.y);
    let (mut trimmed, _cuts) = crate::core::ops::bisect_plane_ex(
        mesh,
        Vec3::new(cx, cy, z_cut),
        Vec3::new(0.0, 0.0, 1.0),
        1e-6,
        true,
        false,
        true,
        op_id,
    )?;
    for (fi, f) in trimmed.faces.iter().enumerate() {
        if f.verts.len() >= 3 && f.verts.iter().all(|&vi| (trimmed.verts[vi].z - z_cut).abs() <= 1e-4) {
            trimmed.sharp_faces.insert(fi);
        }
    }
    crate::core::primitives::head_zones::assign_head_facial_uvs_with_frame(&mut trimmed, &orig_frame);
    trimmed.vertex_normals.clear();
    trimmed.smooth_angle_deg = mesh.smooth_angle_deg.or(Some(85.0));
    trimmed.weighted_normals = true;
    Ok(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_base_mesh_loads_cc0_quads_and_morphs() {
        let targets = parsed_targets();
        assert!(targets.len() >= 13, "expected 13 real CC0 morph targets, got {}", targets.len());
        assert!(targets.contains_key("smile"));
        assert!(targets.contains_key("eyes_closed"));
        assert!(targets.contains_key("male"));

        let base_p = HeadBaseMeshParams {
            subsurf_levels: 0,
            ..HeadBaseMeshParams::default()
        };
        let m = make_head_base_mesh(&base_p, 1).expect("cc0 head base mesh");
        assert_eq!(m.verts.len(), 4387);
        assert_eq!(m.faces.len(), 4358);
        assert!(m.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));

        let min_x = m.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
        let max_x = m.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        assert!((min_x + max_x).abs() < 1e-4, "expected bilateral X symmetry: {min_x} vs {max_x}");

        let wide_p = HeadBaseMeshParams {
            male: 1.0,
            smile: 1.0,
            eyes_closed: 1.0,
            nose_proj: 1.45,
            subsurf_levels: 0,
            ..HeadBaseMeshParams::default()
        };
        let mw = make_head_base_mesh(&wide_p, 2).expect("morphed cc0 head");
        let moved = m
            .verts
            .iter()
            .zip(mw.verts.iter())
            .filter(|(a, b)| (**a - **b).len() > 1e-3)
            .count();
        assert!(moved > 1000, "real CC0 targets must deform >1000 vertices, got {moved}");
    }
}
