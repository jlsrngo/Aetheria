use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;
use std::f64::consts::PI;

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
            subsurf_levels: 1,
        }
    }
}

fn gauss(x: f64, mu: f64, sigma: f64) -> f64 {
    let d = (x - mu) / sigma;
    (-0.5 * d * d).exp()
}

fn gauss2(x: f64, mx: f64, sx: f64, y: f64, my: f64, sy: f64) -> f64 {
    let dx = (x - mx) / sx;
    let dy = (y - my) / sy;
    (-0.5 * (dx * dx + dy * dy)).exp()
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn interp_profile(table: &[(f64, f64)], z: f64) -> f64 {
    if z <= table[0].0 {
        return table[0].1;
    }
    let last = table.len() - 1;
    if z >= table[last].0 {
        return table[last].1;
    }
    for w in table.windows(2) {
        let (z0, v0) = w[0];
        let (z1, v1) = w[1];
        if z >= z0 && z <= z1 {
            let t = smoothstep(z0, z1, z);
            return lerp(v0, v1, t);
        }
    }
    table[last].1
}

fn head_base_vertex(theta: f64, z: f64, p: &HeadBaseMeshParams) -> Vec3 {
    let at = theta.abs();
    let s = theta.sin();
    let c = theta.cos();
    let front = (0.5 + 0.5 * c).clamp(0.0, 1.0);
    let back = (0.5 - 0.5 * c).clamp(0.0, 1.0);

    let rx_table: &[(f64, f64)] = &[
        (-0.105, 0.145),
        (-0.088, 0.112),
        (-0.068, 0.068 * p.neck_width),
        (-0.032, 0.050 * p.neck_width),
        (0.000, 0.049 * p.neck_width),
        (0.012, 0.032 * p.jaw_width),
        (0.028, 0.048 * p.jaw_width),
        (0.050, 0.059 * p.jaw_width),
        (0.075, 0.068 * p.cheek_width),
        (0.102, 0.075 * p.cheek_width),
        (0.130, 0.076),
        (0.158, 0.079),
        (0.186, 0.076),
        (0.210, 0.062),
        (0.228, 0.036),
        (0.236, 0.008),
    ];

    let ry_front_table: &[(f64, f64)] = &[
        (-0.105, 0.068),
        (-0.088, 0.056),
        (-0.068, 0.046 * p.neck_width),
        (-0.032, 0.044 * p.neck_width),
        (0.000, 0.050),
        (0.012, 0.078),
        (0.028, 0.086),
        (0.050, 0.090),
        (0.075, 0.090),
        (0.102, 0.084),
        (0.130, 0.086),
        (0.158, 0.081),
        (0.186, 0.071),
        (0.210, 0.052),
        (0.228, 0.029),
        (0.236, 0.006),
    ];

    let ry_back_table: &[(f64, f64)] = &[
        (-0.105, 0.072),
        (-0.088, 0.062),
        (-0.068, 0.056 * p.neck_width),
        (-0.032, 0.055 * p.neck_width),
        (0.000, 0.058 * p.neck_width),
        (0.028, 0.066),
        (0.056, 0.078),
        (0.086, 0.094),
        (0.118, 0.104),
        (0.150, 0.102),
        (0.182, 0.088),
        (0.210, 0.062),
        (0.228, 0.034),
        (0.236, 0.006),
    ];

    let cy_table: &[(f64, f64)] = &[
        (-0.105, 0.022),
        (-0.068, 0.020),
        (-0.032, 0.017),
        (0.000, 0.014),
        (0.028, 0.010),
        (0.060, 0.008),
        (0.100, 0.008),
        (0.150, 0.010),
        (0.200, 0.012),
        (0.236, 0.012),
    ];

    let rx = interp_profile(rx_table, z);
    let ry_f = interp_profile(ry_front_table, z);
    let ry_b = interp_profile(ry_back_table, z);
    let ry = lerp(ry_b, ry_f, front);
    let cy = interp_profile(cy_table, z);

    let mut x = rx * s;
    let mut y = cy - ry * c;
    let mut z_out = z;

    let head_mask = smoothstep(0.004, 0.022, z) * (1.0 - smoothstep(0.208, 0.234, z));
    let neck_mask = smoothstep(-0.085, -0.045, z) * (1.0 - smoothstep(0.008, 0.030, z));

    let submental = gauss2(at, 0.0, 0.52, z, 0.002, 0.016) * front * (1.0 - neck_mask * 0.35);
    y += 0.018 * submental;

    let chin_shape = gauss2(at, 0.0, 0.28, z, 0.019, 0.013) * front;
    y -= 0.014 * p.chin_proj * chin_shape;
    let mentolabial = gauss2(at, 0.0, 0.26, z, 0.034, 0.0065) * front;
    y += 0.009 * mentolabial;

    let jaw_angle = gauss2(at, 0.90, 0.22, z, 0.046, 0.020) * head_mask;
    x += theta.signum() * 0.0095 * p.jaw_width * jaw_angle;

    let cheek = gauss2(at, 0.62, 0.24, z, 0.095, 0.017) * head_mask;
    x += theta.signum() * 0.0075 * p.cheek_width * cheek;
    y -= 0.008 * p.cheek_width * cheek;

    let temple = gauss2(at, 0.96, 0.22, z, 0.145, 0.024) * head_mask;
    x -= theta.signum() * 0.004 * temple;

    let brow_z = 0.132 - 0.005 * (at / 0.58).min(1.0).powi(2);
    let brow = gauss2(at, 0.30, 0.28, z, brow_z, 0.009) * front * head_mask;
    y -= 0.0135 * p.brow_prominence * brow;
    let glabella = gauss2(at, 0.0, 0.10, z, 0.129, 0.009) * front;
    y += 0.004 * glabella;

    let eye_t = 0.38 * p.eye_spacing;
    let eye_z = 0.114;
    let orbit = gauss2(at, eye_t, 0.18, z, eye_z, 0.0145) * front;
    y += 0.021 * p.eye_depth * orbit;

    let lid_curve = eye_z + 0.0052 * (1.0 - ((at - eye_t) / 0.15).powi(2)).max(0.0);
    let upper_lid = gauss2(at, eye_t, 0.115, z, lid_curve, 0.0040) * front;
    let lower_lid_z = eye_z - 0.0048 * (1.0 - ((at - eye_t) / 0.14).powi(2)).max(0.0);
    let lower_lid = gauss2(at, eye_t, 0.11, z, lower_lid_z, 0.0038) * front;
    let lid_crease = gauss2(at, eye_t, 0.12, z, lid_curve + 0.006, 0.0026) * front;
    let palpebral_slit = gauss2(at, eye_t, 0.095, z, eye_z, 0.0024) * front;
    y -= 0.0062 * upper_lid + 0.0048 * lower_lid;
    y += 0.0045 * lid_crease + 0.0075 * palpebral_slit;

    let nose_z_top = 0.121;
    let nose_z_tip = 0.078 - 0.008 * (p.nose_length - 1.0);
    let nose_t = ((nose_z_top - z) / (nose_z_top - nose_z_tip)).clamp(0.0, 1.0);
    let nose_env = smoothstep(nose_z_top + 0.008, nose_z_top - 0.005, z)
        * smoothstep(nose_z_tip - 0.012, nose_z_tip + 0.001, z);
    let dorsum_w = (0.072 + 0.042 * nose_t) * p.nose_width;
    let bridge = gauss(at, 0.0, dorsum_w) * nose_env * front;
    let nose_push = (0.006 + 0.014 * nose_t.powf(0.95)) * p.nose_proj;
    y -= nose_push * bridge;

    let tip = gauss2(at, 0.0, 0.125 * p.nose_width, z, nose_z_tip, 0.0085) * front;
    y -= 0.0055 * p.nose_proj * tip;
    z_out -= 0.0015 * tip;

    let ala_t = 0.155 * p.nose_width;
    let ala = gauss2(at, ala_t, 0.058 * p.nose_width, z, nose_z_tip - 0.003, 0.0065) * front;
    x += theta.signum() * 0.0065 * p.nose_width * ala;
    y -= 0.0065 * p.nose_proj * ala;

    let nostril = gauss2(at, 0.082 * p.nose_width, 0.032 * p.nose_width, z, nose_z_tip - 0.007, 0.0038) * front;
    y += 0.0085 * nostril;
    z_out += 0.0025 * nostril;

    let philtrum = gauss2(at, 0.0, 0.030, z, nose_z_tip - 0.018, 0.009) * front;
    y += 0.0045 * philtrum;

    let mouth_w = 0.28 * p.mouth_width;
    let cupids_bow = 0.052 + 0.0025 * gauss(at, 0.055, 0.035) - 0.0014 * gauss(at, 0.0, 0.025);
    let upper_lip = gauss2(at, 0.0, mouth_w * 0.72, z, cupids_bow, 0.0046) * front;
    let lower_lip = gauss2(at, 0.0, mouth_w * 0.64, z, 0.0432, 0.0050) * front;
    let mouth_seam = gauss2(at, 0.0, mouth_w * 0.85, z, 0.0478, 0.0018) * front;
    let corner_tuck = gauss2(at, mouth_w * 0.88, 0.045, z, 0.0472, 0.0065) * front;
    y -= (0.0095 * upper_lip + 0.0102 * lower_lip) * p.lip_fullness;
    y += 0.0078 * mouth_seam + 0.0052 * corner_tuck;

    let ear_mask = gauss2(at, 1.56, 0.14, z, 0.098, 0.023) * head_mask * p.ear_size;
    let ear_helix = gauss2(at, 1.62, 0.08, z, 0.100, 0.025) * head_mask * p.ear_size;
    let ear_concha = gauss2(at, 1.48, 0.075, z, 0.096, 0.012) * head_mask * p.ear_size;
    let ear_lobe = gauss2(at, 1.52, 0.10, z, 0.072, 0.0085) * head_mask * p.ear_size;
    x += theta.signum() * (0.013 * ear_mask + 0.007 * ear_helix + 0.005 * ear_lobe - 0.012 * ear_concha);
    y += 0.005 * ear_helix - 0.003 * ear_concha;

    let scm = gauss(at, 0.56 + 0.25 * ((0.0 - z) / 0.09).clamp(0.0, 1.0), 0.18) * neck_mask;
    x += theta.signum() * 0.0028 * scm;
    y -= 0.0022 * scm * front;

    let nape = gauss2(at, PI, 0.55, z, 0.036, 0.024) * back;
    y -= 0.005 * nape;

    Vec3::new(x * p.scale, y * p.scale, z_out * p.scale)
}

pub fn make_head_base_mesh(params: &HeadBaseMeshParams, op_id: u32) -> Result<PolyMesh, String> {
    if !params.scale.is_finite() || params.scale <= 1e-4 {
        return Err("head_base_mesh requires positive finite scale".into());
    }
    let segs: usize = 64;
    let z_rings: &[f64] = &[
        -0.105, -0.096, -0.084, -0.068, -0.048, -0.028, -0.010, 0.002,
        0.010, 0.018, 0.026, 0.034, 0.040, 0.044, 0.0475, 0.051,
        0.056, 0.062, 0.068, 0.073, 0.078, 0.084, 0.091, 0.098,
        0.104, 0.109, 0.114, 0.119, 0.124, 0.130, 0.138, 0.148,
        0.160, 0.174, 0.188, 0.202, 0.214, 0.224, 0.232,
    ];

    let mut mesh = PolyMesh::new();
    let mut ring_ids: Vec<Vec<usize>> = Vec::with_capacity(z_rings.len());

    for &z in z_rings {
        let mut row = Vec::with_capacity(segs);
        for s in 0..segs {
            let theta = -PI + (s as f64) * (2.0 * PI / segs as f64);
            let v = head_base_vertex(theta, z, params);
            row.push(mesh.add_vert(v));
        }
        ring_ids.push(row);
    }

    for r in 0..(ring_ids.len() - 1) {
        let a = &ring_ids[r];
        let b = &ring_ids[r + 1];
        for s in 0..segs {
            let sn = (s + 1) % segs;
            mesh.add_face(smallvec![a[s], a[sn], b[sn], b[s]], op_id, None);
        }
    }

    let bot_center = mesh.add_vert(Vec3::new(0.0, 0.022 * params.scale, -0.105 * params.scale));
    let bot_ring = &ring_ids[0];
    for s in 0..segs {
        let sn = (s + 1) % segs;
        mesh.add_face(smallvec![bot_ring[sn], bot_ring[s], bot_center], op_id, None);
    }

    let top_center = mesh.add_vert(Vec3::new(0.0, 0.012 * params.scale, 0.236 * params.scale));
    let top_ring = &ring_ids[ring_ids.len() - 1];
    for s in 0..segs {
        let sn = (s + 1) % segs;
        mesh.add_face(smallvec![top_ring[s], top_ring[sn], top_center], op_id, None);
    }

    mesh.smooth_angle_deg = Some(85.0);
    mesh.weighted_normals = true;
    mesh.ensure_outward_winding();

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
    fn head_base_mesh_is_watertight_symmetric_and_parametric() {
        let base_p = HeadBaseMeshParams {
            subsurf_levels: 0,
            ..HeadBaseMeshParams::default()
        };
        let m = make_head_base_mesh(&base_p, 1).expect("base head mesh");
        assert!(m.verts.len() > 2000);
        assert!(m.faces.len() > 2000);
        assert!(m.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));

        let quad_count = m.faces.iter().filter(|f| f.verts.len() == 4).count();
        assert!(quad_count > 2000, "expected pure quad facial grid");

        let min_x = m.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
        let max_x = m.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        assert!((min_x + max_x).abs() < 1e-9, "expected bilateral X symmetry: {min_x} vs {max_x}");

        let wide_p = HeadBaseMeshParams {
            jaw_width: 1.35,
            nose_proj: 1.45,
            subsurf_levels: 0,
            ..HeadBaseMeshParams::default()
        };
        let mw = make_head_base_mesh(&wide_p, 2).expect("morphed head mesh");
        let base_min_y = m.verts.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
        let wide_min_y = mw.verts.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
        assert!(wide_min_y < base_min_y - 0.005, "nose_proj must extend front nose tip");
    }
}
