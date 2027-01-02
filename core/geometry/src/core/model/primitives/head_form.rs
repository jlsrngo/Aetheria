use super::make_quadsphere;
use crate::math::Vec3;
use crate::mesh::PolyMesh;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HeadFormParams {
    pub height: f64,
    pub width_ratio: f64,
    pub depth_ratio: f64,
    pub cranium_ratio: f64,
    pub jaw_width: f64,
    pub chin_width: f64,
    pub chin_height: f64,
    pub jaw_angle_z: f64,
    pub cheek_fullness: f64,
    pub face_flatness: f64,
    pub brow_prominence: f64,
    pub eye_line: f64,
    pub eye_spacing: f64,
    pub socket_depth: f64,
    pub socket_width: f64,
    pub socket_height: f64,
    pub nose_length: f64,
    pub nose_projection: f64,
    pub nose_width: f64,
    pub mouth_line: f64,
    pub mouth_width: f64,
    pub lip_fullness: f64,
    pub mouth_curve: f64,
    pub ear_line: f64,
    pub sculpt_features: bool,
    pub sub: usize,
}

impl Default for HeadFormParams {
    fn default() -> Self {
        Self {
            height: 0.24,
            width_ratio: 0.74,
            depth_ratio: 0.80,
            cranium_ratio: 0.62,
            jaw_width: 0.70,
            chin_width: 0.36,
            chin_height: 0.16,
            jaw_angle_z: 0.26,
            cheek_fullness: 0.16,
            face_flatness: 0.24,
            brow_prominence: 0.032,
            eye_line: 0.50,
            eye_spacing: 0.33,
            socket_depth: 0.055,
            socket_width: 0.22,
            socket_height: 0.078,
            nose_length: 0.21,
            nose_projection: 0.072,
            nose_width: 0.16,
            mouth_line: 0.19,
            mouth_width: 0.28,
            lip_fullness: 0.020,
            mouth_curve: 0.0,
            ear_line: 0.44,
            sculpt_features: true,
            sub: 5,
        }
    }
}

#[inline]
fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let d = e1 - e0;
    if d.abs() < 1e-12 {
        return if x >= e1 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / d).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn gauss(x: f64, mu: f64, sigma: f64) -> f64 {
    let inv = 1.0 / sigma.max(1e-5);
    let q = (x - mu) * inv;
    (-q * q).exp()
}

pub fn deform_head_unit_point(p: Vec3, params: &HeadFormParams) -> Vec3 {
    let len = p.len();
    let unit = if len > 1e-12 {
        p * (1.0 / len)
    } else {
        return Vec3::ZERO;
    };

    let h = params.height.max(1e-4);
    let hz = h * 0.5;
    let hx = hz * params.width_ratio.clamp(0.45, 1.30);
    let hy = hz * params.depth_ratio.clamp(0.50, 1.30);

    let u = unit.x;
    let au = u.abs();
    let sx = if u >= 0.0 { 1.0 } else { -1.0 };
    let f = -unit.y;
    let s = unit.z;
    let th = (s + 1.0) * 0.5;

    let front_mask = smoothstep(-0.18, 0.48, f);
    let strict_front = smoothstep(-0.04, 0.56, f);
    let back_mask = smoothstep(0.14, -0.52, f);

    let cran = params.cranium_ratio.clamp(0.25, 0.90);
    let jw = params.jaw_width.clamp(0.40, 1.05);
    let cw = params.chin_width.clamp(0.12, 0.85);
    let jaw_z = params.jaw_angle_z.clamp(0.12, 0.42);
    let chin_h = params.chin_height.clamp(0.06, 0.30);
    let eye_t = params.eye_line.clamp(0.30, 0.66);

    let parietal_w = 1.0 + 0.09 * cran * gauss(th, 0.66, 0.28) * (0.55 + 0.45 * back_mask);

    let lower_t = smoothstep(eye_t + 0.08, jaw_z, th);
    let jaw_scale = 0.80 + 0.34 * jw;
    let mut w_scale = parietal_w * (1.0 - lower_t * front_mask * 0.55)
        + (jaw_scale) * (lower_t * front_mask * 0.55);

    let chin_taper_env = (1.0 - smoothstep(0.0, jaw_z + 0.04, th)) * front_mask;
    let chin_target_w = 0.56 + 0.62 * cw;
    w_scale = w_scale * (1.0 - chin_taper_env * 0.65) + chin_target_w * (chin_taper_env * 0.65);

    let rear_nape = back_mask * (1.0 - smoothstep(0.02, 0.34, th));
    w_scale *= 1.0 - 0.16 * rear_nape;

    let tempo_flat = gauss(th, 0.64, 0.22) * smoothstep(-0.22, 0.55, f) * smoothstep(0.55, 0.96, au);
    w_scale *= 1.0 - 0.048 * tempo_flat;

    let mut x_base = u * hx * w_scale;

    let gonion_flare = gauss(th, jaw_z, 0.15) * smoothstep(-0.08, 0.50, f) * gauss(au, 0.72, 0.32);
    x_base += sx * hx * (jw - 0.68) * 0.18 * gonion_flare;

    let chin_zone = 1.0 - smoothstep(0.0, chin_h + 0.16, th);
    let chin_side_fill = chin_zone * smoothstep(0.0, 0.55, f) * gauss(au, 0.44, 0.36);
    x_base += sx * hx * (cw - 0.32) * 0.24 * chin_side_fill;

    let adult_fac = ((eye_t - 0.34) / 0.22).clamp(0.0, 1.0);

    let back_base = 1.0 - back_mask * (0.22 - 0.04 * cran);
    let rear_taper = back_mask * (1.0 - smoothstep(0.04, 0.62, th)) * (-f).max(0.0);
    let low_env = 1.0 - smoothstep(0.0, 0.42, th);
    let mandible_fwd = low_env * (0.04 + 0.05 * adult_fac) * smoothstep(-0.75, 0.25, f);

    let face_flat_amp = params.face_flatness.clamp(0.0, 0.55);
    let face_plane_env = strict_front * smoothstep(0.08, 0.28, th) * (1.0 - smoothstep(0.72, 0.94, th));
    let plane_flatten = face_flat_amp * 0.06 * face_plane_env * (1.0 - 0.30 * au * au);
    let forehead_fill = strict_front
        * smoothstep(0.45, 0.76, th)
        * (1.0 - smoothstep(0.80, 0.98, th))
        * 0.075;
    let crown_fwd = smoothstep(0.65, 1.0, th) * 0.04;

    let mut y_front = f * hy * back_base - hy * plane_flatten
        + hy * (forehead_fill + crown_fwd + mandible_fwd + (0.16 + 0.08 * adult_fac) * rear_taper);

    let cheek_f = params.cheek_fullness.clamp(0.0, 0.80);
    let cheek_t = (eye_t - 0.14).clamp(0.20, 0.56);
    let zygoma_env = gauss(th, eye_t - 0.08, 0.13) * gauss(au, 0.52, 0.30) * front_mask;
    let buccal_env = gauss(th, cheek_t - 0.03, 0.18) * gauss(au, 0.48, 0.36) * front_mask;
    x_base += sx * hx * (0.02 + 0.14 * cheek_f) * buccal_env;
    y_front += hy * (0.028 * zygoma_env + 0.072 * cheek_f * buccal_env);

    let mut z_out = s * hz;

    let subocc_lift = (1.0 - smoothstep(0.0, 0.48, th))
        * smoothstep(0.20, -0.55, f)
        * (0.05 + 0.06 * adult_fac);
    let submental = (1.0 - smoothstep(0.0, 0.18, th))
        * smoothstep(-0.20, 0.42, f)
        * (0.025 + 0.025 * adult_fac);
    z_out += hz * (subocc_lift + submental);

    let chin_pad = gauss(th, 0.085, 0.085) * gauss(au, 0.0, 0.32 + 0.34 * cw) * strict_front;
    y_front += hy * (0.024 + 0.032 * cw) * chin_pad;

    let broad_chin_flat = (cw - 0.28).max(0.0) * 0.028 * gauss(th, 0.04, 0.08) * smoothstep(0.22, 0.68, au) * front_mask;
    z_out -= hz * broad_chin_flat;

    if params.sculpt_features {
        let eye_u = params.eye_spacing.clamp(0.18, 0.52);
        let sock_w = params.socket_width.clamp(0.10, 0.36);
        let sock_h = params.socket_height.clamp(0.035, 0.14);
        let sock_d = params.socket_depth.clamp(0.0, 0.18);

        let sock_tilt = th - eye_t + 0.035 * (au - eye_u);
        let sock_dx = (au - eye_u) / (sock_w * 1.15);
        let sock_dy = sock_tilt / (sock_h * 1.25);
        let sock_q = sock_dx * sock_dx + sock_dy * sock_dy;
        let w_sock = (-0.85 * sock_q).exp() * strict_front;
        y_front -= hy * 1.05 * sock_d * w_sock;

        let brow_prom = params.brow_prominence.clamp(0.0, 0.12);
        let brow_t = eye_t + sock_h * 1.28;
        let brow_arch = gauss(th, brow_t - 0.012 * au * au, 0.072)
            * (1.0 - smoothstep(0.46, 0.84, au))
            * strict_front;
        let glabella_soft = 1.0 - 0.16 * gauss(au, 0.0, 0.19);
        y_front += hy * 1.35 * brow_prom * brow_arch * glabella_soft;

        let nose_len = params.nose_length.clamp(0.08, 0.34);
        let nose_proj = params.nose_projection.clamp(0.0, 0.16);
        let nose_w = params.nose_width.clamp(0.07, 0.30);
        let nasion_t = (eye_t + 0.015).clamp(0.28, 0.72);
        let tip_t = (eye_t - nose_len).clamp(0.14, nasion_t - 0.06);
        let base_t = tip_t - 0.032;

        let nasion_dip = gauss(th, nasion_t, 0.048) * gauss(au, 0.0, nose_w * 0.78) * strict_front;
        y_front -= hy * 0.016 * nasion_dip;

        let t_seg = ((nasion_t - th) / (nasion_t - tip_t).max(0.05)).clamp(0.0, 1.0);
        let ridge_env = smoothstep(nasion_t + 0.035, nasion_t - 0.025, th)
            * smoothstep(base_t - 0.025, tip_t + 0.010, th);
        let w_bridge = nose_w * (0.48 + 0.42 * t_seg);
        let bridge = ridge_env * (0.28 + 0.72 * t_seg.powf(0.85)) * gauss(au, 0.0, w_bridge);
        let tip = gauss(th, tip_t, 0.046) * gauss(au, 0.0, nose_w * 0.72);
        let alae = gauss(th, tip_t - 0.014, 0.036) * gauss(au, nose_w * 0.54, nose_w * 0.46);
        let under_cut = gauss(th, base_t - 0.010, 0.028) * gauss(au, 0.0, nose_w * 0.78);
        y_front += h * nose_proj * (0.76 * bridge + 0.46 * tip + 0.22 * alae) * strict_front;
        y_front -= h * nose_proj * 0.16 * under_cut * strict_front;

        let mouth_t = params.mouth_line.clamp(0.10, tip_t - 0.045);
        let mw = params.mouth_width.clamp(0.14, 0.46);
        let lip_f = params.lip_fullness.clamp(0.0, 0.07);
        let m_curve = params.mouth_curve.clamp(-1.0, 1.0);

        let barrel = gauss(th, mouth_t + 0.01, 0.13) * gauss(au, 0.0, mw * 1.65) * strict_front;
        y_front += hy * 0.032 * barrel;

        let u_rel = (au / mw).clamp(0.0, 1.6);
        let smile_t = mouth_t + m_curve * 0.034 * u_rel * u_rel * (1.0 - smoothstep(0.9, 1.5, u_rel));
        let m_env = 1.0 - smoothstep(mw * 0.65, mw * 1.25, au);

        let philtrum = gauss(th, (base_t + smile_t) * 0.5, 0.038) * gauss(au, 0.0, 0.075) * strict_front;
        y_front -= h * 0.005 * philtrum;

        let cupid = 1.0 - 0.12 * gauss(au, 0.0, 0.070);
        let upper_lip = gauss(th, smile_t + 0.026, 0.028) * m_env * cupid;
        let lower_lip = gauss(th, smile_t - 0.028, 0.032) * (1.0 - smoothstep(mw * 0.58, mw * 1.12, au));
        let lip_groove = gauss(th, smile_t, 0.022) * m_env;
        let labiomental = gauss(th, mouth_t - 0.062, 0.034) * gauss(au, 0.0, mw * 0.95);

        y_front += h * lip_f * (0.85 * upper_lip + 0.98 * lower_lip) * strict_front;
        y_front -= h * (0.006 + 0.24 * lip_f) * lip_groove * strict_front;
        y_front -= h * (0.008 + 0.14 * lip_f) * labiomental * strict_front;

        let ear_t = params.ear_line.clamp(0.28, 0.58);
        let ear_flat = gauss(th, ear_t, 0.11) * gauss(f, -0.06, 0.28) * smoothstep(0.84, 0.99, au);
        x_base -= sx * hx * 0.026 * ear_flat;
    }

    Vec3::new(x_base, -y_front, z_out)
}

fn landmark_unit_point(name: &str, params: &HeadFormParams) -> Result<Vec3, String> {
    let eye_t = params.eye_line.clamp(0.30, 0.66);
    let eye_u = params.eye_spacing.clamp(0.18, 0.52);
    let sock_h = params.socket_height.clamp(0.035, 0.14);
    let nose_len = params.nose_length.clamp(0.08, 0.34);
    let nasion_t = (eye_t + 0.012).clamp(0.28, 0.72);
    let tip_t = (eye_t - nose_len).clamp(0.14, nasion_t - 0.06);
    let base_t = tip_t - 0.028;
    let mouth_t = params.mouth_line.clamp(0.10, tip_t - 0.045);
    let mw = params.mouth_width.clamp(0.14, 0.46);
    let jaw_z = params.jaw_angle_z.clamp(0.12, 0.42);
    let ear_t = params.ear_line.clamp(0.28, 0.58);

    let from_ut = |u: f64, th: f64, sign_front: f64| -> Vec3 {
        let s = (th * 2.0 - 1.0).clamp(-0.999, 0.999);
        let r_xy = (1.0 - s * s).max(0.0).sqrt();
        let uc = u.clamp(-r_xy * 0.99, r_xy * 0.99);
        let f = sign_front * (r_xy * r_xy - uc * uc).max(0.0).sqrt();
        Vec3::new(uc, -f, s)
    };

    match name.trim().to_ascii_lowercase().as_str() {
        "eye_l" => Ok(from_ut(eye_u, eye_t, 1.0)),
        "eye_r" => Ok(from_ut(-eye_u, eye_t, 1.0)),
        "brow_l" => Ok(from_ut(eye_u * 0.95, (eye_t + sock_h * 1.35).min(0.88), 1.0)),
        "brow_r" => Ok(from_ut(-eye_u * 0.95, (eye_t + sock_h * 1.35).min(0.88), 1.0)),
        "nasion" => Ok(from_ut(0.0, nasion_t, 1.0)),
        "nose_tip" => Ok(from_ut(0.0, tip_t, 1.0)),
        "nose_base" => Ok(from_ut(0.0, base_t, 1.0)),
        "mouth_center" => Ok(from_ut(0.0, mouth_t, 1.0)),
        "mouth_l" => Ok(from_ut(mw * 0.85, mouth_t + params.mouth_curve * 0.032, 1.0)),
        "mouth_r" => Ok(from_ut(-mw * 0.85, mouth_t + params.mouth_curve * 0.032, 1.0)),
        "chin" => Ok(from_ut(0.0, 0.05, 1.0)),
        "crown" => Ok(Vec3::new(0.0, 0.0, 1.0)),
        "occiput" => Ok(from_ut(0.0, 0.60, -1.0)),
        "jaw_l" => Ok(from_ut(0.76, jaw_z, 0.45)),
        "jaw_r" => Ok(from_ut(-0.76, jaw_z, 0.45)),
        "ear_l" => Ok(Vec3::new((1.0 - (ear_t * 2.0 - 1.0).powi(2)).max(0.0).sqrt(), 0.08, ear_t * 2.0 - 1.0).normalized()),
        "ear_r" => Ok(Vec3::new(-(1.0 - (ear_t * 2.0 - 1.0).powi(2)).max(0.0).sqrt(), 0.08, ear_t * 2.0 - 1.0).normalized()),
        "neck_base" => Ok(Vec3::new(0.0, 0.24, -0.97).normalized()),
        other => Err(format!(
            "[CHECK] unknown head landmark '{other}' (expected eye_l|eye_r|brow_l|brow_r|nasion|nose_tip|nose_base|mouth_center|mouth_l|mouth_r|chin|crown|occiput|jaw_l|jaw_r|ear_l|ear_r|neck_base)"
        )),
    }
}

pub fn head_landmark(params: &HeadFormParams, name: &str) -> Result<Vec3, String> {
    let u = landmark_unit_point(name, params)?;
    Ok(deform_head_unit_point(u, params))
}

pub fn make_head_form(params: &HeadFormParams, op_id: u32) -> Result<PolyMesh, String> {
    if !params.height.is_finite() || params.height <= 1e-4 {
        return Err("[CHECK] head_form: height must be positive and finite".into());
    }
    let sub = params.sub.clamp(3, 5);
    let mut mesh = make_quadsphere(1.0, sub, op_id)?;
    for v in &mut mesh.verts {
        *v = deform_head_unit_point(*v, params);
    }
    mesh.ensure_outward_winding();
    mesh.smooth_angle_deg = Some(80.0);
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::MeshInvariants;

    #[test]
    fn head_form_is_watertight_symmetric_and_parametric() {
        let p_oval = HeadFormParams::default();
        let m_oval = make_head_form(&p_oval, 1).expect("oval head");
        let inv = MeshInvariants::compute(&m_oval);
        assert!(inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0);
        assert!(m_oval.faces.iter().all(|f| f.verts.len() == 4));

        let p_wide = HeadFormParams {
            jaw_width: 0.88,
            chin_width: 0.62,
            cheek_fullness: 0.35,
            nose_projection: 0.04,
            mouth_curve: 0.8,
            ..Default::default()
        };
        let m_wide = make_head_form(&p_wide, 2).expect("wide jaw head");
        assert!(MeshInvariants::compute(&m_wide).watertight);

        let j_oval = head_landmark(&p_oval, "jaw_l").expect("jaw_l");
        let j_wide = head_landmark(&p_wide, "jaw_l").expect("jaw_l wide");
        assert!(j_wide.x > j_oval.x, "wider jaw_width must widen jaw_l: {} vs {}", j_wide.x, j_oval.x);

        let nt_oval = head_landmark(&p_oval, "nose_tip").expect("nose_tip");
        let nt_wide = head_landmark(&p_wide, "nose_tip").expect("nose_tip wide");
        assert!(nt_oval.y < nt_wide.y, "larger nose_projection must push tip further forward (-Y): {} vs {}", nt_oval.y, nt_wide.y);
    }
}
