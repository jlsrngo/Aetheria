//! Lattice object (`geometry::core::lattice`, roadmap M26) — a control-point lattice
//! volume whose trilinear / cubic B-spline interpolation deforms points/meshes
//! (Blender lattice object equivalent). NOTE: the `Lattice` *modifier* in the
//! modifier stack does NOT delegate here yet — it uses the older 8-corner
//! trilinear bbox deform (`deform_lattice`); wiring this module into the stack
//! is the open C23 gap.
//!
//! Control points sit on a regular grid over `[min, max]`; deforming a point means
//! evaluating the trilinear interpolation of the (possibly displaced) control points at
//! the point's normalized lattice coordinates (clamped to the lattice volume).

use serde::{Deserialize, Serialize};

use crate::core::math::Vec3;
use crate::core::mesh::PolyMesh;

/// Interpolation mode along lattice axes (matches Blender `Lattice::typeu/v/w`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LatticeInterpolation {
    /// Trilinear piecewise linear interpolation (legacy default).
    #[default]
    Linear,
    /// Uniform cubic B-spline interpolation (`KEY_BSPLINE`, Blender 5.x default).
    BSpline,
}

fn cubic_bspline_weights(t: f64) -> [f64; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        (1.0 - 3.0 * t + 3.0 * t2 - t3) / 6.0,
        (4.0 - 6.0 * t2 + 3.0 * t3) / 6.0,
        (1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3) / 6.0,
        t3 / 6.0,
    ]
}

fn axis_bspline_indices_weights(coord: f64, grid_count: usize, res: usize) -> ([usize; 4], [f64; 4]) {
    if grid_count <= 1 || res == 0 {
        return ([0; 4], [1.0, 0.0, 0.0, 0.0]);
    }
    let u = (coord * res as f64).clamp(0.0, res as f64);
    let i0 = (u.floor() as isize).min(res as isize - 1);
    let t = u - i0 as f64;
    let max_idx = (grid_count - 1) as isize;
    let idx = [
        (i0 - 1).clamp(0, max_idx) as usize,
        i0.clamp(0, max_idx) as usize,
        (i0 + 1).clamp(0, max_idx) as usize,
        (i0 + 2).clamp(0, max_idx) as usize,
    ];
    (idx, cubic_bspline_weights(t))
}

/// A deformable lattice volume with a regular control-point grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatticeObject {
    pub name: String,
    /// Segment counts per axis (grid points = segments + 1 per axis).
    pub resolution: [usize; 3],
    pub min_corner: Vec3,
    pub max_corner: Vec3,
    /// Control points displaced from the identity grid, index = `x + gx * (y + gy * z)`.
    pub points: Vec<Vec3>,
    #[serde(default)]
    pub interpolation: LatticeInterpolation,
}

impl LatticeObject {
    /// Creates an identity lattice (control points on the regular grid).
    pub fn new(
        name: impl Into<String>,
        resolution: [usize; 3],
        min_corner: Vec3,
        max_corner: Vec3,
    ) -> Result<Self, String> {
        if resolution.iter().any(|&r| r == 0 || r > 64) {
            return Err("[CHECK] Lattice resolution segments must be in 1..=64 per axis".into());
        }
        if !(max_corner.x > min_corner.x && max_corner.y > min_corner.y && max_corner.z > min_corner.z) {
            return Err("[CHECK] Lattice max corner must exceed min corner on every axis".into());
        }
        let (gu, gv, gw) = (resolution[0] + 1, resolution[1] + 1, resolution[2] + 1);
        let span = max_corner - min_corner;
        let mut points = Vec::with_capacity(gu * gv * gw);
        for iz in 0..gw {
            for iy in 0..gv {
                for ix in 0..gu {
                    points.push(Vec3::new(
                        min_corner.x + span.x * ix as f64 / resolution[0] as f64,
                        min_corner.y + span.y * iy as f64 / resolution[1] as f64,
                        min_corner.z + span.z * iz as f64 / resolution[2] as f64,
                    ));
                }
            }
        }
        Ok(Self {
            name: name.into(),
            resolution,
            min_corner,
            max_corner,
            points,
            interpolation: LatticeInterpolation::default(),
        })
    }

    pub fn with_interpolation(mut self, interpolation: LatticeInterpolation) -> Self {
        self.interpolation = interpolation;
        self
    }

    fn grid_dims(&self) -> (usize, usize, usize) {
        (
            self.resolution[0] + 1,
            self.resolution[1] + 1,
            self.resolution[2] + 1,
        )
    }

    fn index(&self, ix: usize, iy: usize, iz: usize) -> usize {
        let (gu, gv, _) = self.grid_dims();
        ix + gu * (iy + gv * iz)
    }

    /// Moves one control point (validated indices).
    pub fn set_control_point(
        &mut self,
        ix: usize,
        iy: usize,
        iz: usize,
        position: Vec3,
    ) -> Result<(), String> {
        let (gu, gv, gw) = self.grid_dims();
        if ix >= gu || iy >= gv || iz >= gw || !position.x.is_finite() || !position.y.is_finite() || !position.z.is_finite() {
            return Err(format!("[CHECK] Lattice control point ({ix}, {iy}, {iz}) out of range or non-finite"));
        }
        let idx = self.index(ix, iy, iz);
        self.points[idx] = position;
        Ok(())
    }

    /// Deforms one point through the lattice (uses `self.interpolation`, coordinates clamped to volume).
    pub fn deform_point(&self, p: Vec3) -> Vec3 {
        let (gu, gv, gw) = self.grid_dims();
        let span = self.max_corner - self.min_corner;
        let normalized = |v: f64, lo: f64, s: f64| ((v - lo) / s).clamp(0.0, 1.0);
        let nx = normalized(p.x, self.min_corner.x, span.x);
        let ny = normalized(p.y, self.min_corner.y, span.y);
        let nz = normalized(p.z, self.min_corner.z, span.z);

        if self.interpolation == LatticeInterpolation::BSpline {
            let (ixs, wx) = axis_bspline_indices_weights(nx, gu, self.resolution[0]);
            let (iys, wy) = axis_bspline_indices_weights(ny, gv, self.resolution[1]);
            let (izs, wz) = axis_bspline_indices_weights(nz, gw, self.resolution[2]);
            let mut delta = Vec3::ZERO;
            for (kz, &iz) in izs.iter().enumerate() {
                let rz = self.min_corner.z + span.z * (iz as f64) / (self.resolution[2] as f64);
                for (ky, &iy) in iys.iter().enumerate() {
                    let wyz = wy[ky] * wz[kz];
                    if wyz == 0.0 {
                        continue;
                    }
                    let ry = self.min_corner.y + span.y * (iy as f64) / (self.resolution[1] as f64);
                    for (kx, &ix) in ixs.iter().enumerate() {
                        let w = wx[kx] * wyz;
                        if w != 0.0 {
                            let rx = self.min_corner.x + span.x * (ix as f64) / (self.resolution[0] as f64);
                            let cp_delta = self.points[self.index(ix, iy, iz)] - Vec3::new(rx, ry, rz);
                            delta = delta + cp_delta * w;
                        }
                    }
                }
            }
            return p + delta;
        }

        let u = nx * self.resolution[0] as f64;
        let v = ny * self.resolution[1] as f64;
        let w = nz * self.resolution[2] as f64;
        let (x0, y0, z0) = (u.floor() as usize, v.floor() as usize, w.floor() as usize);
        let (x1, y1, z1) = (
            (x0 + 1).min(gu - 1),
            (y0 + 1).min(gv - 1),
            (z0 + 1).min(gw - 1),
        );
        let (fu, fv, fw) = (
            if x1 == x0 { 0.0 } else { u - x0 as f64 },
            if y1 == y0 { 0.0 } else { v - y0 as f64 },
            if z1 == z0 { 0.0 } else { w - z0 as f64 },
        );
        let c = |ix: usize, iy: usize, iz: usize| self.points[self.index(ix, iy, iz)];
        let lerp = |a: Vec3, b: Vec3, t: f64| a + (b - a) * t;
        let bottom = lerp(
            lerp(c(x0, y0, z0), c(x1, y0, z0), fu),
            lerp(c(x0, y1, z0), c(x1, y1, z0), fu),
            fv,
        );
        let top = lerp(
            lerp(c(x0, y0, z1), c(x1, y0, z1), fu),
            lerp(c(x0, y1, z1), c(x1, y1, z1), fu),
            fv,
        );
        lerp(bottom, top, fw)
    }

    /// Deforms every vertex of a mesh in place.
    pub fn deform_mesh(&self, mesh: &mut PolyMesh) {
        for v in mesh.verts.iter_mut() {
            *v = self.deform_point(*v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::primitives::make_box;

    #[test]
    fn identity_lattice_leaves_points_unchanged() {
        let lattice = LatticeObject::new(
            "identity",
            [2, 2, 2],
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 2.0),
        )
        .unwrap();
        for p in [Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.3, 1.7, 0.9), Vec3::new(2.0, 2.0, 2.0)] {
            let deformed = lattice.deform_point(p);
            assert!((deformed.x - p.x).abs() < 1e-9 && (deformed.y - p.y).abs() < 1e-9 && (deformed.z - p.z).abs() < 1e-9);
        }
    }

    #[test]
    fn displaced_control_point_pulls_neighborhood() {
        let mut lattice = LatticeObject::new(
            "bend",
            [2, 2, 2],
            Vec3::new(-1.0, -1.0, -1.0),
            Vec3::new(1.0, 1.0, 1.0),
        )
        .unwrap();
        // Center control point (1,1,1) pushed +1 in X.
        lattice
            .set_control_point(1, 1, 1, Vec3::new(1.0, 0.0, 0.0))
            .unwrap();
        let center = lattice.deform_point(Vec3::ZERO);
        assert!((center.x - 1.0).abs() < 1e-9, "center follows displaced control: {center:?}");
        let corner = lattice.deform_point(Vec3::new(-1.0, -1.0, -1.0));
        assert!((corner.x + 1.0).abs() < 1e-9, "far corner unchanged: {corner:?}");

        let mut mesh = make_box(2.0, 2.0, 2.0, 7);
        mesh.verts.push(Vec3::ZERO); // interior probe vertex at the displaced control point
        let before: Vec<Vec3> = mesh.verts.clone();
        lattice.deform_mesh(&mut mesh);
        assert!(mesh.verts.iter().zip(before.iter()).any(|(a, b)| (a.x - b.x).abs() > 1e-6));
    }

    #[test]
    fn invalid_lattices_are_rejected() {
        assert!(LatticeObject::new("x", [0, 1, 1], Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0)).is_err());
        assert!(LatticeObject::new("x", [1, 1, 1], Vec3::new(1.0, 1.0, 1.0), Vec3::ZERO).is_err());
        let mut lattice = LatticeObject::new("x", [1, 1, 1], Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0)).unwrap();
        assert!(lattice.set_control_point(2, 0, 0, Vec3::ZERO).is_err());
        assert!(lattice.set_control_point(0, 0, 0, Vec3::new(f64::NAN, 0.0, 0.0)).is_err());
    }
}
