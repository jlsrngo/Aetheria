use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::SmallVec;

const CC0_HEAD_OBJ: &str = include_str!("../../../../assets/cc0_head.obj");

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadBaseMeshParams {
    pub scale: f64,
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

fn gauss3(p: Vec3, c: Vec3, r: Vec3) -> f64 {
    let dx = (p.x - c.x) / r.x;
    let dy = (p.y - c.y) / r.y;
    let dz = (p.z - c.z) / r.z;
    (-0.5 * (dx * dx + dy * dy + dz * dz)).exp()
}

fn apply_morphs(mut p: Vec3, params: &HeadBaseMeshParams) -> Vec3 {
    let ax = p.x.abs();
    let sx = if p.x < 0.0 { -1.0 } else { 1.0 };
    let sym = Vec3::new(ax, p.y, p.z);

    let jaw_d = params.jaw_width - 1.0;
    if jaw_d.abs() > 1e-6 {
        let w = gauss3(sym, Vec3::new(0.052, -0.095, 0.095), Vec3::new(0.036, 0.048, 0.034));
        p.x += sx * jaw_d * 0.020 * w;
    }

    let chin_d = params.chin_proj - 1.0;
    if chin_d.abs() > 1e-6 {
        let w = gauss3(sym, Vec3::new(0.0, -0.145, 0.072), Vec3::new(0.028, 0.030, 0.022));
        p.y -= chin_d * 0.018 * w;
    }

    let cheek_d = params.cheek_width - 1.0;
    if cheek_d.abs() > 1e-6 {
        let w = gauss3(sym, Vec3::new(0.056, -0.118, 0.142), Vec3::new(0.032, 0.034, 0.026));
        p.x += sx * cheek_d * 0.016 * w;
        p.y -= cheek_d * 0.008 * w;
    }

    let brow_d = params.brow_prominence - 1.0;
    if brow_d.abs() > 1e-6 {
        let w = gauss3(sym, Vec3::new(0.028, -0.138, 0.178), Vec3::new(0.036, 0.026, 0.016));
        p.y -= brow_d * 0.012 * w;
    }

    let nose_p_d = params.nose_proj - 1.0;
    let nose_w_d = params.nose_width - 1.0;
    let nose_l_d = params.nose_length - 1.0;
    if nose_p_d.abs() > 1e-6 || nose_w_d.abs() > 1e-6 || nose_l_d.abs() > 1e-6 {
        let w_nose = gauss3(sym, Vec3::new(0.0, -0.155, 0.130), Vec3::new(0.022, 0.028, 0.026));
        p.y -= nose_p_d * 0.018 * w_nose;
        p.x += sx * nose_w_d * 0.010 * w_nose * (ax / 0.020).clamp(0.0, 1.0);
        p.z -= nose_l_d * 0.014 * w_nose;
    }

    let eye_s_d = params.eye_spacing - 1.0;
    let eye_d_d = params.eye_depth - 1.0;
    if eye_s_d.abs() > 1e-6 || eye_d_d.abs() > 1e-6 {
        let w_eye = gauss3(sym, Vec3::new(0.032, -0.132, 0.160), Vec3::new(0.022, 0.022, 0.016));
        p.x += sx * eye_s_d * 0.012 * w_eye;
        p.y += eye_d_d * 0.012 * w_eye;
    }

    let lip_d = params.lip_fullness - 1.0;
    let mouth_w_d = params.mouth_width - 1.0;
    if lip_d.abs() > 1e-6 || mouth_w_d.abs() > 1e-6 {
        let w_lip = gauss3(sym, Vec3::new(0.0, -0.145, 0.098), Vec3::new(0.030, 0.022, 0.016));
        p.y -= lip_d * 0.010 * w_lip;
        p.x += sx * mouth_w_d * 0.014 * w_lip * (ax / 0.028).clamp(0.0, 1.0);
    }

    let neck_d = params.neck_width - 1.0;
    if neck_d.abs() > 1e-6 {
        let w_neck = gauss3(sym, Vec3::new(0.0, -0.068, 0.042), Vec3::new(0.095, 0.080, 0.046));
        p.x += sx * neck_d * 0.018 * w_neck * (ax / 0.055).clamp(0.0, 1.0);
    }

    let ear_d = params.ear_size - 1.0;
    if ear_d.abs() > 1e-6 {
        let w_ear = gauss3(sym, Vec3::new(0.082, -0.045, 0.156), Vec3::new(0.024, 0.028, 0.034));
        p.x += sx * ear_d * 0.016 * w_ear;
        p.z += (p.z - 0.156) * ear_d * 0.35 * w_ear;
    }

    if params.smile.abs() > 1e-6 {
        let sm = params.smile;
        let w_corner = gauss3(sym, Vec3::new(0.030, -0.140, 0.098), Vec3::new(0.018, 0.022, 0.014));
        p.x += sx * sm * 0.012 * w_corner;
        p.z += sm * 0.0085 * w_corner;
        p.y += sm * 0.0055 * w_corner;

        let w_cheek = gauss3(sym, Vec3::new(0.042, -0.128, 0.130), Vec3::new(0.026, 0.026, 0.022));
        p.z += sm * 0.007 * w_cheek;
        p.y -= sm * 0.006 * w_cheek;
        p.x += sx * sm * 0.005 * w_cheek;

        let w_fold = gauss3(sym, Vec3::new(0.028, -0.142, 0.114), Vec3::new(0.010, 0.018, 0.016));
        p.y += sm * 0.0038 * w_fold;
    }

    if params.eyes_closed.abs() > 1e-6 {
        let ec = params.eyes_closed.clamp(0.0, 1.0);
        let w_lid = gauss3(sym, Vec3::new(0.032, -0.134, 0.165), Vec3::new(0.016, 0.020, 0.009));
        p.z -= ec * 0.0055 * w_lid;
        p.y -= ec * 0.0028 * w_lid;
    }

    if params.chin_square.abs() > 1e-6 {
        let cs = params.chin_square;
        let w_cs = gauss3(sym, Vec3::new(0.022, -0.132, 0.072), Vec3::new(0.020, 0.026, 0.018));
        p.x += sx * cs * 0.011 * w_cs;
        p.y -= cs * 0.006 * w_cs;
        let w_mid = gauss3(sym, Vec3::new(0.0, -0.146, 0.068), Vec3::new(0.020, 0.022, 0.014));
        p.z -= cs * 0.0035 * w_mid;
    }

    if params.cheek_hollow.abs() > 1e-6 {
        let ch = params.cheek_hollow;
        let w_ch = gauss3(sym, Vec3::new(0.052, -0.112, 0.114), Vec3::new(0.020, 0.026, 0.018));
        p.x -= sx * ch * 0.0075 * w_ch;
        p.y += ch * 0.0045 * w_ch;
    }

    p * params.scale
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
    let mut mesh = load_obj_subset(CC0_HEAD_OBJ, op_id, |v| apply_morphs(v, params))?;
    mesh.smooth_angle_deg = Some(85.0);
    mesh.weighted_normals = true;
    let levels = params.subsurf_levels.min(2);
    let out = if levels > 0 {
        let mut sub = crate::core::ops::subsurf_catmull_clark(&mesh, levels, op_id);
        sub.smooth_angle_deg = Some(85.0);
        sub.weighted_normals = true;
        sub
    } else {
        mesh
    };
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_base_mesh_loads_cc0_quads_and_morphs() {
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
            nose_proj: 1.45,
            jaw_width: 1.35,
            subsurf_levels: 0,
            ..HeadBaseMeshParams::default()
        };
        let mw = make_head_base_mesh(&wide_p, 2).expect("morphed cc0 head");
        let base_min_y = m.verts.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
        let wide_min_y = mw.verts.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
        assert!(wide_min_y < base_min_y - 0.004, "nose_proj must extend nose tip");
    }
}
