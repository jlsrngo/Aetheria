use crate::mesh::PolyMesh;
use serde::{Deserialize, Serialize};

use super::anchor::{mesh_centroid, MeasureAxis};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegularityReport {
    pub axis: MeasureAxis,
    pub count: usize,
    pub mean_spacing: f64,
    pub std_dev: f64,
    pub cv: f64,
    pub spacings: Vec<f64>,
}

pub fn measure_spacing_regularity(
    meshes: &[&PolyMesh],
    axis: MeasureAxis,
) -> Result<RegularityReport, String> {
    if meshes.len() < 2 {
        return Err("regularity requires at least 2 parts".into());
    }
    let mut coords: Vec<f64> = Vec::with_capacity(meshes.len());
    for m in meshes {
        let c = mesh_centroid(m)?;
        coords.push(axis.coord(c));
    }
    coords.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    let mut spacings = Vec::with_capacity(coords.len() - 1);
    for w in coords.windows(2) {
        spacings.push((w[1] - w[0]).max(0.0));
    }
    let n = spacings.len() as f64;
    let mean = spacings.iter().sum::<f64>() / n;
    if mean <= 1e-9 {
        return Err(format!(
            "cannot compute spacing CV when mean spacing along {} is ~0",
            axis.as_str()
        ));
    }
    let var = spacings
        .iter()
        .map(|&s| {
            let d = s - mean;
            d * d
        })
        .sum::<f64>()
        / n;
    let std_dev = var.sqrt();
    let cv = std_dev / mean;

    Ok(RegularityReport {
        axis,
        count: meshes.len(),
        mean_spacing: mean,
        std_dev,
        cv,
        spacings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;
    use crate::math::Vec3;

    #[test]
    fn spacing_regularity_matches_analytic_cv_within_1e6() {
        let mut parts = Vec::new();
        for i in 0..5 {
            let mut b = make_box(0.2, 0.2, 0.05, 1);
            b.translate(Vec3::new(0.0, 0.0, i as f64 * 0.25));
            parts.push(b);
        }
        let refs: Vec<&PolyMesh> = parts.iter().collect();
        let rep = measure_spacing_regularity(&refs, MeasureAxis::Z).unwrap();
        assert_eq!(rep.count, 5);
        assert!((rep.mean_spacing - 0.25).abs() <= 1e-6);
        assert!(rep.cv <= 1e-6);

        let mut uneven = Vec::new();
        for &z in &[0.0_f64, 0.10, 0.40, 0.50] {
            let mut b = make_box(0.2, 0.2, 0.05, 1);
            b.translate(Vec3::new(0.0, 0.0, z));
            uneven.push(b);
        }
        let urefs: Vec<&PolyMesh> = uneven.iter().collect();
        let urep = measure_spacing_regularity(&urefs, MeasureAxis::Z).unwrap();
        let expected_mean: f64 = (0.10 + 0.30 + 0.10) / 3.0;
        let expected_var: f64 = ((0.10 - expected_mean).powi(2)
            + (0.30 - expected_mean).powi(2)
            + (0.10 - expected_mean).powi(2))
            / 3.0;
        let expected_cv = expected_var.sqrt() / expected_mean;
        assert!((urep.cv - expected_cv).abs() <= 1e-6);
    }
}
