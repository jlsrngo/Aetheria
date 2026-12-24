use super::GpStroke;

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
pub(super) fn gp_noise_stroke_blender(
    stroke: &GpStroke,
    scale: f32,
    pos_strength: f32,
    radius_strength: f32,
    opacity_strength: f32,
    uv_rotation_strength: f32,
    seed: f32,
    seed_salt: u32,
    frame: i32,
    step: i32,
) -> GpStroke {
    let mut out = stroke.clone();
    let n = stroke.points.len();
    if n == 0 {
        return out;
    }
    let plane_n = {
        let mut pn = glam::Vec3::ZERO;
        for i in 0..n {
            let a = glam::Vec3::from_array(stroke.points[i].co);
            let b = glam::Vec3::from_array(stroke.points[(i + 1) % n].co);
            pn += a.cross(b);
        }
        if pn.length_squared() < 1e-12 {
            glam::Vec3::new(0.0, 1.0, 0.0)
        } else {
            pn.normalize()
        }
    };
    let noise_scale = scale.clamp(0.0, 1.0);
    let qframe = if step > 1 { frame.div_euclid(step) } else { 0 };
    let base_seed = (seed as i32 as u32)
        .wrapping_add(seed_salt)
        .wrapping_add(qframe as u32);
    let table_len = ((n as f32) * noise_scale).ceil() as usize + 2;
    let build_table = |s: u32| -> Vec<f32> {
        (0..table_len)
            .map(|i| material::bli_hash_int_01(material::bli_hash_int_2d(s, (i + 1) as u32)))
            .collect()
    };
    let sample_table = |table: &[f32], value: f32| -> f32 {
        let lo = value.floor() as usize;
        let hi = value.ceil() as usize;
        let f = value.fract();
        let a = table[lo.min(table.len() - 1)];
        let b = table[hi.min(table.len() - 1)];
        a + (b - a) * f
    };
    let t_pos = if pos_strength > 0.0 {
        Some(build_table(base_seed.wrapping_add(2)))
    } else {
        None
    };
    let t_rad = if radius_strength > 0.0 {
        Some(build_table(base_seed))
    } else {
        None
    };
    let t_opa = if opacity_strength > 0.0 {
        Some(build_table(base_seed.wrapping_add(3)))
    } else {
        None
    };
    let t_uv = if uv_rotation_strength > 0.0 {
        Some(build_table(base_seed.wrapping_add(4)))
    } else {
        None
    };
    for i in 0..n {
        let coord = (i as f32) * noise_scale;
        if let Some(ref table) = t_pos {
            let p = glam::Vec3::from_array(stroke.points[i].co);
            let (prev, next) = if stroke.cyclic && n >= 3 {
                (
                    glam::Vec3::from_array(stroke.points[(i + n - 1) % n].co),
                    glam::Vec3::from_array(stroke.points[(i + 1) % n].co),
                )
            } else {
                (
                    glam::Vec3::from_array(stroke.points[i.saturating_sub(1)].co),
                    glam::Vec3::from_array(stroke.points[(i + 1).min(n - 1)].co),
                )
            };
            let tangent = (next - prev).normalize_or(glam::Vec3::X);
            let binormal = tangent.cross(plane_n).normalize_or(glam::Vec3::Z);
            let noise = sample_table(table, coord);
            out.points[i].co =
                (p + binormal * ((noise * 2.0 - 1.0) * pos_strength * 0.1)).to_array();
        }
        if let Some(ref table) = t_rad {
            let noise = sample_table(table, coord);
            let rad_mul = (1.0 + (noise * 2.0 - 1.0) * radius_strength).max(0.0);
            out.points[i].pressure = (out.points[i].pressure * rad_mul).max(0.0);
            if out.points[i].radius > 0.0 {
                out.points[i].radius = (out.points[i].radius * rad_mul).max(0.0);
            }
        }
        if let Some(ref table) = t_opa {
            let noise = sample_table(table, coord);
            out.points[i].color[3] =
                (out.points[i].color[3] * (1.0 - noise * opacity_strength).max(0.0)).clamp(0.0, 1.0);
        }
        if let Some(ref table) = t_uv {
            let noise = sample_table(table, coord);
            let delta = (noise * 2.0 - 1.0) * uv_rotation_strength * std::f32::consts::FRAC_PI_2;
            out.points[i].uv_rotation = (out.points[i].uv_rotation + delta)
                .clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grease_pencil::GpPoint;

    #[test]
    fn gp_noise_blender_matches_5_3_1_ground_truth_exact() {
        let gt_dz: [f32; 17] = [
            -0.01581148, 0.01589595, -0.00828118, 0.01187146, -0.01735415, 0.00302630,
            0.00061623, 0.00954434, 0.01280689, -0.01368935, 0.02019744, -0.00386418,
            0.01953089, 0.01144887, 0.00205665, -0.01856408, 0.00802310,
        ];
        let gt_dr: [f32; 17] = [
            0.00812207, 0.00345300, -0.01065897, -0.01379194, 0.00183301, 0.00500589,
            0.00027303, -0.00123936, 0.00700214, -0.01342489, 0.01425791, -0.00682589,
            -0.00142725, 0.00840767, 0.00302688, 0.00274135, 0.00778165,
        ];
        let mut s = GpStroke::default();
        for i in 0..17 {
            let mut p = GpPoint::new(-0.7 + 1.4 * i as f32 / 16.0, 0.0, 0.0);
            p.radius = 0.05;
            p.pressure = 1.0;
            s.points.push(p);
        }
        let salt = material::bli_hash_string("GP").wrapping_add(material::bli_hash_string("Noise"));
        let out = gp_noise_stroke_blender(&s, 2.0, 0.25, 0.3, 0.0, 0.0, 7.0, salt, 1, 1);
        let mut max_pos_err = 0.0f32;
        let mut max_rad_err = 0.0f32;
        for i in 0..17 {
            max_pos_err = max_pos_err.max((out.points[i].co[2] - gt_dz[i]).abs());
            max_rad_err = max_rad_err.max(((out.points[i].radius - 0.05) - gt_dr[i]).abs());
        }
        assert!(
            max_pos_err <= 1e-6,
            "max_pos_err={max_pos_err:.9} exceeded 1e-6"
        );
        assert!(
            max_rad_err <= 1e-6,
            "max_rad_err={max_rad_err:.9} exceeded 1e-6"
        );
    }
}
