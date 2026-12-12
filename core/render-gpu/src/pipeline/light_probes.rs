//! GPU Light Probes — L2 Spherical Harmonics Irradiance Probe & Planar Reflection
//! helpers (`render-gpu`, roadmap M34 / Blender EEVEE `eevee_lightprobe*`).

use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

/// 9-band L2 Spherical Harmonics RGB irradiance probe (`[R, G, B, 0]` per SH basis function).
/// Evaluated directly on world-space surface normals using the standard Ramamoorthi-Hanrahan
/// orthonormal SH irradiance basis so diffuse shadow sides receive plausible indirect color bounce.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IrradianceProbeSh {
    pub enabled: bool,
    pub intensity: f32,
    /// L0 (0), L1 (-1,0,1), L2 (-2,-1,0,1,2) RGB coefficients packed as `[r, g, b, 0.0]`.
    pub sh_coeffs: [[f32; 4]; 9],
}

impl Default for IrradianceProbeSh {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 1.0,
            sh_coeffs: [[0.0; 4]; 9],
        }
    }
}

impl IrradianceProbeSh {
    /// Synthesizes an analytical L2 SH probe representing a smooth sky-horizon-ground environment
    /// (warm or cool sky dome above `+Y`, rich ground bounce below `-Y`).
    pub fn from_sky_ground(sky: [f32; 3], ground: [f32; 3], intensity: f32) -> Self {
        let mut sh = [[0.0f32; 4]; 9];
        // Monte-Carlo quadrature over 256 Fibonacci sphere directions with exact SH basis weights
        // so CPU and GPU match true cosine-convolved irradiance.
        let n = 256usize;
        let dw = (4.0 * std::f32::consts::PI) / n as f32;
        let golden = std::f32::consts::PI * (3.0 - 5.0f32.sqrt());
        for i in 0..n {
            let y = 1.0 - (i as f32 + 0.5) * (2.0 / n as f32);
            let r = (1.0 - y * y).max(0.0).sqrt();
            let theta = golden * i as f32;
            let dir = Vec3::new(theta.cos() * r, y, theta.sin() * r);
            let t = (y * 0.5 + 0.5).clamp(0.0, 1.0);
            let col = [
                ground[0] * (1.0 - t) + sky[0] * t,
                ground[1] * (1.0 - t) + sky[1] * t,
                ground[2] * (1.0 - t) + sky[2] * t,
            ];
            let basis = sh_basis_l2(dir);
            for (k, &b) in basis.iter().enumerate() {
                sh[k][0] += col[0] * b * dw;
                sh[k][1] += col[1] * b * dw;
                sh[k][2] += col[2] * b * dw;
            }
        }
        Self {
            enabled: true,
            intensity: intensity.max(0.0),
            sh_coeffs: sh,
        }
    }

    /// Adds a directional light lobe (e.g. a colored bounce reflector) into this SH probe.
    pub fn add_directional_lobe(&mut self, dir: Vec3, rgb: [f32; 3], solid_angle_power: f32) {
        let d = dir.normalize_or_zero();
        let basis = sh_basis_l2(d);
        for (k, &b) in basis.iter().enumerate() {
            self.sh_coeffs[k][0] += rgb[0] * b * solid_angle_power;
            self.sh_coeffs[k][1] += rgb[1] * b * solid_angle_power;
            self.sh_coeffs[k][2] += rgb[2] * b * solid_angle_power;
        }
    }

    /// Evaluates L2 cosine-convolved irradiance at normalized world normal `n`.
    pub fn evaluate_irradiance(&self, n: Vec3) -> Vec3 {
        if !self.enabled || self.intensity <= 0.0 {
            return Vec3::ZERO;
        }
        let n = n.normalize_or_zero();
        let basis = sh_basis_l2(n);
        // Cosine lobe convolution factors: A0 = pi, A1 = 2*pi/3, A2 = pi/4 (scaled cleanly by 1/pi -> [1, 2/3, 1/4]).
        const CONV: [f32; 9] = [
            1.0,
            2.0 / 3.0,
            2.0 / 3.0,
            2.0 / 3.0,
            0.25,
            0.25,
            0.25,
            0.25,
            0.25,
        ];
        let mut acc = Vec3::ZERO;
        for k in 0..9 {
            let w = basis[k] * CONV[k];
            acc += Vec3::new(self.sh_coeffs[k][0], self.sh_coeffs[k][1], self.sh_coeffs[k][2]) * w;
        }
        acc.max(Vec3::ZERO) * self.intensity
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.intensity.is_finite() || self.intensity < 0.0 {
            return Err(format!(
                "[CHECK] irradiance_probe.intensity={} must be finite >= 0",
                self.intensity
            ));
        }
        for (i, c) in self.sh_coeffs.iter().enumerate() {
            if !c.iter().all(|v| v.is_finite()) {
                return Err(format!(
                    "[CHECK] irradiance_probe.sh_coeffs[{i}] contains NaN/Inf"
                ));
            }
        }
        Ok(())
    }
}

/// One sphere reflection/irradiance probe (K-REN14): SH9 baked irradiance at a
/// world centre with a smooth influence radius. Up to 4 are blended in the
/// toon shader by inverse-distance falloff (nearest probe wins outright when
/// outside every radius).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SphereProbeDesc {
    pub center: [f32; 3],
    /// Influence radius in meters (`0` = global fallback probe).
    pub radius: f32,
    pub intensity: f32,
    /// L2 SH coefficients packed as `[r, g, b, 0.0]` (same layout as the single probe).
    pub sh_coeffs: [[f32; 4]; 9],
}

impl SphereProbeDesc {
    pub fn from_irradiance_probe(center: [f32; 3], radius: f32, probe: &IrradianceProbeSh) -> Self {
        Self {
            center,
            radius,
            intensity: probe.intensity,
            sh_coeffs: probe.sh_coeffs,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.center.iter().all(|v| v.is_finite()) {
            return Err("[CHECK] sphere_probe.center contains NaN/Inf".into());
        }
        if !self.radius.is_finite() || self.radius < 0.0 {
            return Err(format!("[CHECK] sphere_probe.radius={} must be finite >= 0", self.radius));
        }
        if !self.intensity.is_finite() || self.intensity < 0.0 {
            return Err(format!("[CHECK] sphere_probe.intensity={} must be finite >= 0", self.intensity));
        }
        for (i, c) in self.sh_coeffs.iter().enumerate() {
            if !c.iter().all(|v| v.is_finite()) {
                return Err(format!("[CHECK] sphere_probe.sh_coeffs[{i}] contains NaN/Inf"));
            }
        }
        Ok(())
    }
}

/// Real spherical harmonics basis functions `Y_{l,m}` (l = 0, 1, 2) for unit direction `d`.
#[inline]
pub fn sh_basis_l2(d: Vec3) -> [f32; 9] {
    let x = d.x;
    let y = d.y;
    let z = d.z;
    [
        0.282_094_8,
        0.488_602_5 * y,
        0.488_602_5 * z,
        0.488_602_5 * x,
        1.092_548_4 * x * y,
        1.092_548_4 * y * z,
        0.315_391_6 * (3.0 * z * z - 1.0),
        1.092_548_4 * x * z,
        0.546_274_2 * (x * x - y * y),
    ]
}

/// Real planar mirror reflection configuration (`draw/engines/eevee/eevee_lightprobe_planar.cc`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlanarReflectionDesc {
    pub enabled: bool,
    pub plane_origin: [f32; 3],
    pub plane_normal: [f32; 3],
    /// Mirror reflection blend factor (`0.0..=1.0`).
    pub strength: f32,
    /// Height above/below plane in meters treated as lying on the mirror surface.
    pub plane_tolerance_m: f32,
    /// Clip bias in meters preventing reflected underwater geometry below the plane from bleeding.
    pub clip_bias_m: f32,
}

impl Default for PlanarReflectionDesc {
    fn default() -> Self {
        Self {
            enabled: false,
            plane_origin: [0.0, 0.0, 0.0],
            plane_normal: [0.0, 1.0, 0.0],
            strength: 0.55,
            plane_tolerance_m: 0.06,
            clip_bias_m: 0.005,
        }
    }
}

impl PlanarReflectionDesc {
    pub fn validate(&self) -> Result<(), String> {
        let n = Vec3::from_array(self.plane_normal);
        if !self.plane_origin.iter().all(|v| v.is_finite()) || !n.is_finite() {
            return Err("[CHECK] planar_reflection contains NaN/Inf".into());
        }
        if n.length_squared() <= 1e-8 {
            return Err("[CHECK] planar_reflection.plane_normal must be non-zero".into());
        }
        if !self.strength.is_finite() || !(0.0..=1.0).contains(&self.strength) {
            return Err(format!(
                "[CHECK] planar_reflection.strength={} must be in 0.0..=1.0",
                self.strength
            ));
        }
        if !self.plane_tolerance_m.is_finite() || self.plane_tolerance_m < 0.0 {
            return Err("[CHECK] planar_reflection.plane_tolerance_m must be >= 0".into());
        }
        Ok(())
    }
}

/// Computes the exact 4x4 Euclidean mirror matrix across plane `(origin, normal)`.
pub fn compute_reflection_matrix(origin: Vec3, normal: Vec3) -> Mat4 {
    let n = normal.normalize_or_zero();
    let d = -origin.dot(n);
    Mat4::from_cols_array(&[
        1.0 - 2.0 * n.x * n.x,
        -2.0 * n.x * n.y,
        -2.0 * n.x * n.z,
        0.0,
        -2.0 * n.x * n.y,
        1.0 - 2.0 * n.y * n.y,
        -2.0 * n.y * n.z,
        0.0,
        -2.0 * n.x * n.z,
        -2.0 * n.y * n.z,
        1.0 - 2.0 * n.z * n.z,
        0.0,
        -2.0 * d * n.x,
        -2.0 * d * n.y,
        -2.0 * d * n.z,
        1.0,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sh9_probe_captures_sky_vs_ground_directional_tint() {
        let probe = IrradianceProbeSh::from_sky_ground([0.1, 0.4, 1.0], [1.0, 0.25, 0.05], 1.0);
        let up = probe.evaluate_irradiance(Vec3::Y);
        let down = probe.evaluate_irradiance(Vec3::NEG_Y);
        assert!(up.z > up.x * 2.0, "upward normal must receive blue sky bounce: {up:?}");
        assert!(
            down.x > down.z * 2.0,
            "downward normal must receive warm ground bounce: {down:?}"
        );
    }

    #[test]
    fn reflection_matrix_reflects_point_and_preserves_plane_points() {
        let m = compute_reflection_matrix(Vec3::new(0.0, 0.5, 0.0), Vec3::Y);
        let on_plane = m.transform_point3(Vec3::new(1.2, 0.5, -0.7));
        assert!((on_plane - Vec3::new(1.2, 0.5, -0.7)).length() < 1e-5);
        let above = m.transform_point3(Vec3::new(0.3, 1.5, 0.4));
        assert!((above - Vec3::new(0.3, -0.5, 0.4)).length() < 1e-5);
        // Involution property: R * R = I
        let id = m * m;
        assert!(id.abs_diff_eq(Mat4::IDENTITY, 1e-5));
    }
}
