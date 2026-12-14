//! 3D perspective & orthographic camera for `aetheria-render` (`wgpu`) and `jolteon_bridge`.

use glam::{Mat4, Vec3};

#[derive(Debug, Clone, Copy)]
pub struct Camera3D {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_deg: f32,
    pub roll_deg: f32,
    pub near: f32,
    pub far: f32,
    /// When `Some(h)` (> 0.0), renders using orthographic projection with world vertical span `h` meters.
    pub ortho_height: Option<f32>,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            eye: Vec3::new(0.0, 1.05, 3.6),
            target: Vec3::new(0.0, 0.85, 0.0),
            up: Vec3::Y,
            fov_deg: 38.0,
            roll_deg: 0.0,
            near: 0.05,
            far: 120.0,
            ortho_height: None,
        }
    }
}

impl Camera3D {
    fn projection(&self, aspect: f32) -> Mat4 {
        let safe_aspect = aspect.max(0.1);
        if let Some(oh) = self.ortho_height.filter(|v| v.is_finite() && *v > 0.0) {
            let half_h = oh.max(0.05) * 0.5;
            let half_w = half_h * safe_aspect;
            Mat4::orthographic_rh(-half_w, half_w, -half_h, half_h, self.near, self.far)
        } else {
            Mat4::perspective_rh(
                self.fov_deg.clamp(12.0, 110.0).to_radians(),
                safe_aspect,
                self.near,
                self.far,
            )
        }
    }

    /// Projection matrix `[1][1]` element (Blender `winmat[1][1]`), used
    /// by the GP stroke thickness modulation.
    pub fn proj_11(&self, aspect: f32) -> f32 {
        self.projection(aspect).y_axis.y
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let proj = self.projection(aspect);
        let fwd = (self.target - self.eye).normalize_or_zero();
        let up = if self.roll_deg.abs() > 1e-4 && fwd.length_squared() > 1e-6 {
            let rot = glam::Quat::from_axis_angle(fwd, self.roll_deg.to_radians());
            (rot * self.up).normalize()
        } else {
            self.up
        };
        let view = Mat4::look_at_rh(self.eye, self.target, up);
        proj * view
    }
}
