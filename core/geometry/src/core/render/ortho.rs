//! Orthographic view camera and projected-bounds computation.
use crate::math::Vec3;

#[derive(Clone, Copy)]
pub(crate) struct OrthoCam {
    pub(crate) right: Vec3,
    pub(crate) up: Vec3,
    pub(crate) fwd: Vec3, // pointing from camera toward scene
}

impl OrthoCam {
    pub(crate) fn from_dir(view_dir: Vec3, world_up: Vec3) -> Self {
        let fwd = view_dir.normalized();
        let right = fwd.cross(world_up).normalized();
        let up = right.cross(fwd).normalized();
        Self { right, up, fwd }
    }
}

pub(crate) fn project_view_bounds(
    verts: &[Vec3],
    cam: &OrthoCam,
) -> (f64, f64, f64, f64, f64, f64) {
    let (mut u_min, mut u_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut v_min, mut v_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut d_min, mut d_max) = (f64::INFINITY, f64::NEG_INFINITY);
    for &p in verts {
        let u = p.dot(cam.right);
        let v = p.dot(cam.up);
        let d = p.dot(cam.fwd);
        u_min = u_min.min(u);
        u_max = u_max.max(u);
        v_min = v_min.min(v);
        v_max = v_max.max(v);
        d_min = d_min.min(d);
        d_max = d_max.max(d);
    }
    (u_min, u_max, v_min, v_max, d_min, d_max)
}

pub(crate) type ViewSpec<'a> = (&'a str, OrthoCam, (i32, i32, i32, i32));
