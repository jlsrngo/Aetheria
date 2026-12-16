//! Cascaded Shadow Maps (3-split CSM) and dynamic Point/Spot light shadow projection math (`render-gpu::csm_shadows`).

use crate::camera::Camera3D;
use crate::render_settings::{GpuExtraLight, GpuLightKind};
use glam::{Mat4, Vec3};

pub const CSM_CASCADE_COUNT: usize = 3;
pub const MAX_EXTRA_SHADOW_LIGHTS: usize = 5;
pub const SHADOW_ARRAY_LAYERS: u32 = (CSM_CASCADE_COUNT + MAX_EXTRA_SHADOW_LIGHTS) as u32;
pub const SHADOW_ARRAY_SIZE: u32 = 1024;

/// Computes 3 directional orthographic light view-projection matrices and far view-space split planes
/// using a practical logarithmic/uniform split scheme with texel-grid snapping to minimize shimmer.
pub fn compute_csm_cascades(
    camera: &Camera3D,
    aspect: f32,
    light_dir: Vec3,
    csm_far_m: f32,
) -> ([Mat4; CSM_CASCADE_COUNT], [f32; CSM_CASCADE_COUNT]) {
    let near = camera.near.max(0.05);
    let far = csm_far_m.max(near + 2.0).min(camera.far.max(near + 2.0));
    let lambda = 0.65f32;

    let mut splits = [0.0f32; CSM_CASCADE_COUNT];
    for i in 0..CSM_CASCADE_COUNT {
        let p = (i + 1) as f32 / CSM_CASCADE_COUNT as f32;
        let log_s = near * (far / near).powf(p);
        let uni_s = near + (far - near) * p;
        splits[i] = log_s * lambda + uni_s * (1.0 - lambda);
    }

    let l_norm = light_dir.normalize_or_zero();
    let l_dir = if l_norm.length_squared() > 1e-6 {
        l_norm
    } else {
        Vec3::new(0.4, 0.8, 0.5).normalize()
    };
    let shadow_up = if l_dir.y.abs() > 0.96 {
        Vec3::Z
    } else {
        Vec3::Y
    };

    let view = Mat4::look_at_rh(camera.eye, camera.target, camera.up);
    let inv_view = view.inverse();
    let tan_half_fov = (camera.fov_deg.to_radians() * 0.5).tan().max(0.05);

    let mut vps = [Mat4::IDENTITY; CSM_CASCADE_COUNT];
    let mut prev_z = near;
    for (c_idx, &split_z) in splits.iter().enumerate() {
        let h_n = prev_z * tan_half_fov;
        let w_n = h_n * aspect.max(0.1);
        let h_f = split_z * tan_half_fov;
        let w_f = h_f * aspect.max(0.1);

        let corners_view = [
            Vec3::new(-w_n, -h_n, -prev_z),
            Vec3::new(w_n, -h_n, -prev_z),
            Vec3::new(w_n, h_n, -prev_z),
            Vec3::new(-w_n, h_n, -prev_z),
            Vec3::new(-w_f, -h_f, -split_z),
            Vec3::new(w_f, -h_f, -split_z),
            Vec3::new(w_f, h_f, -split_z),
            Vec3::new(-w_f, h_f, -split_z),
        ];

        let mut center = Vec3::ZERO;
        let mut corners_world = [Vec3::ZERO; 8];
        for (i, cv) in corners_view.iter().enumerate() {
            let cw = inv_view.transform_point3(*cv);
            corners_world[i] = cw;
            center += cw;
        }
        center /= 8.0;

        let mut radius = 0.25f32;
        for cw in &corners_world {
            radius = radius.max(cw.distance(center));
        }
        radius = (radius * 16.0).ceil() / 16.0;

        let light_view = Mat4::look_at_rh(center + l_dir * (radius * 2.5), center, shadow_up);
        let texel_size = (radius * 2.0) / SHADOW_ARRAY_SIZE as f32;
        let c_ls = light_view.transform_point3(center);
        let snapped_x = (c_ls.x / texel_size).round() * texel_size;
        let snapped_y = (c_ls.y / texel_size).round() * texel_size;
        let dx = snapped_x - c_ls.x;
        let dy = snapped_y - c_ls.y;

        let ortho = Mat4::orthographic_rh(
            -radius + dx,
            radius + dx,
            -radius + dy,
            radius + dy,
            0.05,
            radius * 6.0,
        );
        vps[c_idx] = ortho * light_view;
        prev_z = split_z;
    }

    (vps, splits)
}

/// Builds a perspective shadow projection matrix for a shadow-casting Spot or Point light.
pub fn compute_extra_light_shadow_vp(light: &GpuExtraLight, fallback_target: Vec3) -> Mat4 {
    let pos = Vec3::from_array(light.position);
    let far = light.range.max(0.5);
    match light.kind {
        GpuLightKind::Spot | GpuLightKind::AreaRect | GpuLightKind::AreaDisk => {
            let dir = Vec3::from_array(light.direction).normalize_or_zero();
            let dir = if dir.length_squared() > 1e-6 {
                dir
            } else {
                (fallback_target - pos).normalize_or_zero()
            };
            let dir = if dir.length_squared() > 1e-6 {
                dir
            } else {
                Vec3::NEG_Y
            };
            let up = if dir.y.abs() > 0.96 { Vec3::Z } else { Vec3::Y };
            let half_angle = light.spot_outer_cos.clamp(0.1, 0.985).acos();
            let fov_y = (half_angle * 2.15).clamp(0.25, std::f32::consts::PI * 0.78);
            let view = Mat4::look_at_rh(pos, pos + dir, up);
            let proj = Mat4::perspective_rh(fov_y, 1.0, 0.08, far);
            proj * view
        }
        GpuLightKind::Point => {
            let to_target = (fallback_target - pos).normalize_or_zero();
            let dir = if to_target.length_squared() > 1e-6 {
                to_target
            } else {
                Vec3::NEG_Y
            };
            let up = if dir.y.abs() > 0.96 { Vec3::Z } else { Vec3::Y };
            let view = Mat4::look_at_rh(pos, pos + dir, up);
            let proj = Mat4::perspective_rh(110.0f32.to_radians(), 1.0, 0.08, far);
            proj * view
        }
    }
}

/// Builds 6-face (`+X, -X, +Y, -Y, +Z, -Z`) 90° perspective view-projection matrices
/// for omnidirectional point-light cube shadow maps (`REN-06`).
pub fn compute_point_light_cube_vps(pos: Vec3, range: f32) -> [Mat4; 6] {
    let far = range.max(0.5);
    let proj = Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1.0, 0.08, far);
    let faces = [
        (Vec3::X, Vec3::NEG_Y),
        (Vec3::NEG_X, Vec3::NEG_Y),
        (Vec3::Y, Vec3::Z),
        (Vec3::NEG_Y, Vec3::NEG_Z),
        (Vec3::Z, Vec3::NEG_Y),
        (Vec3::NEG_Z, Vec3::NEG_Y),
    ];
    let mut out = [Mat4::IDENTITY; 6];
    for (i, (dir, up)) in faces.into_iter().enumerate() {
        out[i] = proj * Mat4::look_at_rh(pos, pos + dir, up);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ren06_point_light_cube_vps_cover_all_6_axes() {
        let pos = Vec3::new(1.0, 2.0, 3.0);
        let vps = compute_point_light_cube_vps(pos, 10.0);
        let targets = [
            pos + Vec3::X * 2.0,
            pos - Vec3::X * 2.0,
            pos + Vec3::Y * 2.0,
            pos - Vec3::Y * 2.0,
            pos + Vec3::Z * 2.0,
            pos - Vec3::Z * 2.0,
        ];
        for (vp, t) in vps.iter().zip(targets.iter()) {
            let clip = *vp * t.extend(1.0);
            assert!(clip.w > 0.0, "face target must be in front of cube camera");
            let ndc = clip.truncate() / clip.w;
            assert!(ndc.x.abs() < 1e-4 && ndc.y.abs() < 1e-4, "target must project to face center: {ndc:?}");
        }
    }
}
