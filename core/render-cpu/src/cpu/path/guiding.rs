//! Surface path guiding field (kernel K-REN3, OpenPGL-style): a spatial grid
//! of directional distributions learned from indirect-bounce radiance, sampled
//! for guided bounce directions with a consistent pdf.
//!
//! Storage is a uniform spatial grid (default 4×4×4 over the scene AABB) of
//! octahedral direction bins (default 8×16). Radiance samples are merged with
//! cosine weighting exactly like OpenPGL's `add_sample` (weight = radiance ×
//! cosine at the shading point). Sampling picks a bin by weight then a uniform
//! direction inside that bin; the pdf mixes the guiding pdf with the uniform
//! sphere pdf by `guiding_weight` (1 = pure guiding), matching Cycles' mixture
//! with BSDF sampling at the integrator level.
//!
//! Integrator sampling integration (biasing bounce directions in `trace.rs`)
//! is a follow-up; this module provides the field, its pdf/sampling math, and
//! the config surface (`RenderConfig::guiding_*`).

use crate::ir::Vec3;
use std::collections::HashMap;

/// Octahedral encoding of a unit direction into `(u, v)` in `[0, 1]^2`.
pub fn octahedral_encode(d: Vec3) -> (f32, f32) {
    let d = d.normalize();
    let denom = d.x.abs() + d.y.abs() + d.z.abs();
    let (mut u, mut v) = (d.x / denom, d.y / denom);
    if d.z < 0.0 {
        let (ou, ov) = (u, v);
        u = (1.0 - ov.abs()) * ou.signum();
        v = (1.0 - ou.abs()) * ov.signum();
    }
    (u * 0.5 + 0.5, v * 0.5 + 0.5)
}

/// Inverse octahedral encoding ((0,0) corner = -Z pole direction).
pub fn octahedral_decode(u: f32, v: f32) -> Vec3 {
    let mut x = 2.0 * u - 1.0;
    let mut y = 2.0 * v - 1.0;
    let z = 1.0 - x.abs() - y.abs();
    if z < 0.0 {
        let (ox, oy) = (x, y);
        x = (1.0 - oy.abs()) * ox.signum();
        y = (1.0 - ox.abs()) * oy.signum();
    }
    Vec3::new(x, y, if z < 0.0 { z } else { z }).normalize()
}

/// Learned directional distribution over one spatial cell.
#[derive(Debug, Clone)]
pub struct DirectionalDistribution {
    pub bins_u: usize,
    pub bins_v: usize,
    /// Accumulated cosine-weighted radiance per bin.
    pub weights: Vec<f64>,
    pub total: f64,
    /// True solid angle (sr) of each bin.
    pub bin_areas: Vec<f64>,
}

/// Solid angle of each octahedral bin via numeric Jacobian integration
/// (octahedral bins are not equal-area; pdf must use true bin areas).
fn compute_bin_areas(bins_u: usize, bins_v: usize) -> Vec<f64> {
    let sub = 4usize;
    let mut areas = vec![0.0f64; bins_u * bins_v];
    let eps = 1e-3f32;
    for iv in 0..bins_v {
        for iu in 0..bins_u {
            let mut area = 0.0f64;
            for sy in 0..sub {
                for sx in 0..sub {
                    let u = (iu as f32 + (sx as f32 + 0.5) / sub as f32) / bins_u as f32;
                    let v = (iv as f32 + (sy as f32 + 0.5) / sub as f32) / bins_v as f32;
                    let d_du = (octahedral_decode((u + eps).min(1.0), v)
                        - octahedral_decode((u - eps).max(0.0), v))
                        / ((u + eps).min(1.0) - (u - eps).max(0.0));
                    let d_dv = (octahedral_decode(u, (v + eps).min(1.0))
                        - octahedral_decode(u, (v - eps).max(0.0)))
                        / ((v + eps).min(1.0) - (v - eps).max(0.0));
                    let jac = d_du.cross(d_dv).len() as f64;
                    area += jac;
                }
            }
            // Cell uv area = (1/bins_u)(1/bins_v); subcells average the Jacobian.
            areas[iv * bins_u + iu] = area / (sub * sub) as f64 / (bins_u * bins_v) as f64;
        }
    }
    areas
}

impl DirectionalDistribution {
    pub fn new(bins_u: usize, bins_v: usize) -> Self {
        let (bu, bv) = (bins_u.max(1), bins_v.max(1));
        Self {
            bins_u: bu,
            bins_v: bv,
            weights: vec![0.0; bu * bv],
            total: 0.0,
            bin_areas: compute_bin_areas(bu, bv),
        }
    }

    pub fn bin_index(&self, dir: Vec3) -> usize {
        let (u, v) = octahedral_encode(dir);
        let iu = ((u * self.bins_u as f32) as usize).min(self.bins_u - 1);
        let iv = ((v * self.bins_v as f32) as usize).min(self.bins_v - 1);
        iv * self.bins_u + iu
    }

    /// Adds a sample: `weight = radiance_luminance * max(cos, 0)` at `normal`.
    pub fn add_sample(&mut self, dir: Vec3, radiance_lum: f64, normal: Vec3) {
        if !radiance_lum.is_finite() || radiance_lum <= 0.0 {
            return;
        }
        let cos = dir.normalize().dot(normal.normalize()).max(0.0) as f64;
        let w = radiance_lum * cos;
        if w <= 0.0 {
            return;
        }
        let idx = self.bin_index(dir);
        self.weights[idx] += w;
        self.total += w;
    }

    /// Merges another distribution of the same binning (parallel tiles).
    pub fn merge(&mut self, other: &DirectionalDistribution) {
        if other.bins_u != self.bins_u || other.bins_v != self.bins_v {
            return;
        }
        for (a, b) in self.weights.iter_mut().zip(other.weights.iter()) {
            *a += *b;
        }
        self.total += other.total;
    }

    pub fn is_empty(&self) -> bool {
        self.total <= 1e-12
    }

    /// Guiding pdf (per steradian) of `dir` under pure guidance (uniform when empty).
    pub fn pdf(&self, dir: Vec3) -> f64 {
        let uniform = 1.0 / (4.0 * std::f64::consts::PI);
        if self.is_empty() {
            return uniform;
        }
        let idx = self.bin_index(dir);
        let bin_area = self.bin_areas.get(idx).copied().unwrap_or(0.0);
        if bin_area <= 1e-12 {
            return uniform;
        }
        self.weights[idx] / self.total / bin_area
    }

    /// Samples a direction: pick a bin by weight, uniform inside the bin.
    /// Returns `(direction, pdf)` with pdf from [`Self::pdf`].
    pub fn sample(&self, u_bin: f32, u_in_bin: (f32, f32)) -> (Vec3, f64) {
        if self.is_empty() {
            // Uniform sphere via z/phi (u_in_bin.0 = cos theta uniform).
            let z = 1.0 - 2.0 * (u_in_bin.0.clamp(0.0, 1.0));
            let phi = 2.0 * std::f32::consts::PI * u_in_bin.1;
            let r = (1.0 - z * z).max(0.0).sqrt();
            return (Vec3::new(r * phi.cos(), r * phi.sin(), z), 1.0 / (4.0 * std::f64::consts::PI));
        }
        let target = (u_bin.clamp(0.0, 0.999_999) as f64) * self.total;
        let mut acc = 0.0f64;
        let mut bin = self.weights.len() - 1;
        for (i, w) in self.weights.iter().enumerate() {
            acc += *w;
            if acc >= target {
                bin = i;
                break;
            }
        }
        let iu = (bin % self.bins_u) as f32;
        let iv = (bin / self.bins_u) as f32;
        let u = (iu + u_in_bin.0) / self.bins_u as f32;
        let v = (iv + u_in_bin.1) / self.bins_v as f32;
        let dir = octahedral_decode(u, v);
        (dir, self.pdf(dir))
    }
}

/// Spatial guiding field: uniform grid of directional distributions.
#[derive(Debug, Clone)]
pub struct GuidingField {
    pub resolution: usize,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    cells: HashMap<(i32, i32, i32), DirectionalDistribution>,
}

impl GuidingField {
    pub fn new(resolution: usize, bounds_min: Vec3, bounds_max: Vec3) -> Self {
        Self {
            resolution: resolution.max(1),
            bounds_min,
            bounds_max,
            cells: HashMap::new(),
        }
    }

    fn cell_of(&self, p: Vec3) -> (i32, i32, i32) {
        let ext = (self.bounds_max - self.bounds_min).max(Vec3::splat(1e-4));
        let q = |a: f32, lo: f32, e: f32| {
            (((a - lo) / e) * self.resolution as f32).floor() as i32
        };
        (
            q(p.x, self.bounds_min.x, ext.x),
            q(p.y, self.bounds_min.y, ext.y),
            q(p.z, self.bounds_min.z, ext.z),
        )
    }

    pub fn add_sample(&mut self, pos: Vec3, dir: Vec3, radiance_lum: f64, normal: Vec3) {
        let key = self.cell_of(pos);
        let cell = self
            .cells
            .entry(key)
            .or_insert_with(|| DirectionalDistribution::new(8, 16));
        cell.add_sample(dir, radiance_lum, normal);
    }

    pub fn distribution_at(&self, pos: Vec3) -> Option<&DirectionalDistribution> {
        self.cells.get(&self.cell_of(pos))
    }

    /// Mixture pdf: `(1 - w) * uniform + w * guiding_pdf` (w clamped 0..=1).
    pub fn mixture_pdf(&self, pos: Vec3, dir: Vec3, guiding_weight: f32) -> f64 {
        let uniform = 1.0 / (4.0 * std::f64::consts::PI);
        let w = guiding_weight.clamp(0.0, 1.0) as f64;
        match self.distribution_at(pos) {
            Some(d) => (1.0 - w) * uniform + w * d.pdf(dir),
            None => uniform,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn integrate_pdf<F: Fn(Vec3) -> f64>(f: F) -> f64 {
        // Numeric sphere integral via lat/long grid (midpoint rule).
        let (n_lat, n_lon) = (180usize, 360usize);
        let d_theta = std::f64::consts::PI / n_lat as f64;
        let d_phi = 2.0 * std::f64::consts::PI / n_lon as f64;
        let mut sum = 0.0f64;
        for i in 0..n_lat {
            let theta = (i as f64 + 0.5) * d_theta;
            for j in 0..n_lon {
                let phi = (j as f64 + 0.5) * d_phi;
                let d = Vec3::new(
                    (theta.sin() * phi.cos()) as f32,
                    (theta.sin() * phi.sin()) as f32,
                    theta.cos() as f32,
                );
                sum += f(d) * theta.sin() * d_theta * d_phi;
            }
        }
        sum
    }

    #[test]
    fn kmot_ren3_guiding_pdf_normalizes_and_learns_dominant_direction() {
        // Octahedral round-trip.
        for d in [
            Vec3::Z,
            -Vec3::Z,
            Vec3::X,
            Vec3::new(0.3, -0.5, 0.8).normalize(),
            Vec3::new(-0.7, 0.2, -0.4).normalize(),
        ] {
            let (u, v) = octahedral_encode(d);
            let back = octahedral_decode(u, v);
            assert!(back.dot(d.normalize()) > 0.999, "roundtrip {d:?} -> {back:?}");
        }

        let mut dist = DirectionalDistribution::new(8, 16);
        assert!(dist.is_empty());
        assert!((dist.pdf(Vec3::X) - 1.0 / (4.0 * std::f64::consts::PI)).abs() < 1e-12);

        // Train strongly toward +Z-up hemisphere around dir (0.2, 0.3, 0.93).
        let dominant = Vec3::new(0.2, 0.3, 0.93).normalize();
        for i in 0..200 {
            let a = i as f32 / 200.0 * std::f32::consts::TAU;
            let jitter = Vec3::new(0.05 * a.cos(), 0.05 * a.sin(), 0.0);
            let dir = (dominant + jitter).normalize();
            dist.add_sample(dir, 10.0, Vec3::Z);
        }
        assert!(!dist.is_empty());

        // Pdf integrates to ~1 over the sphere (bin-constant approximation).
        let total = integrate_pdf(|d| dist.pdf(d));
        assert!((total - 1.0).abs() < 0.05, "guiding pdf integral={total}");

        // Pdf at the dominant direction far exceeds the opposite.
        let p_dom = dist.pdf(dominant);
        let p_opp = dist.pdf(-dominant);
        assert!(p_dom > 5.0 * p_opp.max(1e-9), "p_dom={p_dom} p_opp={p_opp}");

        // Samples concentrate near the dominant direction; pdf consistent.
        let (dir, pdf) = dist.sample(0.5, (0.5, 0.5));
        assert!(dir.dot(dominant) > 0.7, "sample={dir:?}");
        assert!((pdf - dist.pdf(dir)).abs() < 1e-9);

        // Field: spatial cells are independent; mixture pdf falls back uniform.
        let mut field = GuidingField::new(4, Vec3::splat(-1.0), Vec3::splat(1.0));
        field.add_sample(Vec3::new(-0.5, 0.0, 0.0), Vec3::Z, 5.0, Vec3::Z);
        let mix = field.mixture_pdf(Vec3::new(-0.5, 0.0, 0.0), Vec3::Z, 1.0);
        assert!(mix > 1.0 / (4.0 * std::f64::consts::PI));
        let far = field.mixture_pdf(Vec3::new(0.9, 0.9, 0.9), Vec3::Z, 1.0);
        assert!((far - 1.0 / (4.0 * std::f64::consts::PI)).abs() < 1e-12);
    }
}
