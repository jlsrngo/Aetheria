//! Pointcloud object (`geometry::core::pointcloud`, roadmap M27) — unstructured point
//! sets with optional per-point colors/radii (Blender pointcloud datablock equivalent):
//! bounds/centroid queries, voxel downsampling, and nearest-point lookup.
//!
//! Pointclouds feed geometry-nodes point domains, scatter/instancing bases, and
//! scan-derived animation reference (e.g. tracking remnants from M10).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::core::math::Vec3;
use crate::core::mesh::PolyMesh;

/// A pointcloud: positions plus optional per-point colors (RGBA) and radii.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PointCloud {
    pub positions: Vec<Vec3>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub radii: Vec<f64>,
}

impl PointCloud {
    pub fn new(positions: Vec<Vec3>) -> Result<Self, String> {
        if positions.iter().any(|p| !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite())) {
            return Err("[CHECK] Pointcloud positions contain NaN/Inf".into());
        }
        Ok(Self {
            positions,
            colors: Vec::new(),
            radii: Vec::new(),
        })
    }

    pub fn with_colors(mut self, colors: Vec<[f32; 4]>) -> Result<Self, String> {
        if colors.len() != self.positions.len() {
            return Err(format!(
                "[CHECK] Pointcloud colors length {} != positions length {}",
                colors.len(),
                self.positions.len()
            ));
        }
        if colors.iter().any(|c| c.iter().any(|v| !v.is_finite())) {
            return Err("[CHECK] Pointcloud colors contain NaN/Inf".into());
        }
        self.colors = colors;
        Ok(self)
    }

    pub fn with_radii(mut self, radii: Vec<f64>) -> Result<Self, String> {
        if radii.len() != self.positions.len() {
            return Err(format!(
                "[CHECK] Pointcloud radii length {} != positions length {}",
                radii.len(),
                self.positions.len()
            ));
        }
        if radii.iter().any(|r| !r.is_finite() || *r < 0.0) {
            return Err("[CHECK] Pointcloud radii must be finite and non-negative".into());
        }
        self.radii = radii;
        Ok(self)
    }

    /// Samples mesh vertices (every `stride`-th vertex) into a pointcloud.
    pub fn from_mesh(mesh: &PolyMesh, stride: usize) -> Self {
        let positions: Vec<Vec3> = mesh
            .verts
            .iter()
            .enumerate()
            .filter(|(i, _)| stride == 0 || i % stride == 0)
            .map(|(_, v)| *v)
            .collect();
        Self {
            positions,
            colors: Vec::new(),
            radii: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Axis-aligned bounds; `None` when empty.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let first = self.positions.first()?;
        let mut min = *first;
        let mut max = *first;
        for p in &self.positions {
            min.x = min.x.min(p.x);
            min.y = min.y.min(p.y);
            min.z = min.z.min(p.z);
            max.x = max.x.max(p.x);
            max.y = max.y.max(p.y);
            max.z = max.z.max(p.z);
        }
        Some((min, max))
    }

    /// Mean position; `None` when empty.
    pub fn centroid(&self) -> Option<Vec3> {
        if self.positions.is_empty() {
            return None;
        }
        let mut sum = Vec3::new(0.0, 0.0, 0.0);
        for p in &self.positions {
            sum = sum + *p;
        }
        Some(sum * (1.0 / self.positions.len() as f64))
    }

    /// Nearest point to `query` as `(index, distance)`; `None` when empty.
    pub fn nearest(&self, query: Vec3) -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64)> = None;
        for (i, p) in self.positions.iter().enumerate() {
            let d = (*p - query).len();
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        best
    }

    /// Voxel downsampling: keeps the first point of every occupied voxel cell,
    /// preserving colors/radii selection. Deterministic in input order.
    pub fn voxel_downsample(&self, voxel_size: f64) -> Result<PointCloud, String> {
        if !(voxel_size > 0.0 && voxel_size.is_finite()) {
            return Err("[CHECK] Pointcloud voxel size must be positive and finite".into());
        }
        let mut seen: BTreeMap<(i64, i64, i64), usize> = BTreeMap::new();
        let mut positions = Vec::new();
        let mut colors = Vec::new();
        let mut radii = Vec::new();
        for (i, p) in self.positions.iter().enumerate() {
            let key = (
                (p.x / voxel_size).floor() as i64,
                (p.y / voxel_size).floor() as i64,
                (p.z / voxel_size).floor() as i64,
            );
            if seen.insert(key, i).is_some() {
                continue;
            }
            positions.push(*p);
            if !self.colors.is_empty() {
                colors.push(self.colors[i]);
            }
            if !self.radii.is_empty() {
                radii.push(self.radii[i]);
            }
        }
        Ok(PointCloud {
            positions,
            colors,
            radii,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::primitives::make_box;

    #[test]
    fn bounds_centroid_and_nearest() {
        let cloud = PointCloud::new(vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(1.0, 3.0, 0.0),
        ])
        .unwrap();
        let (min, max) = cloud.bounds().unwrap();
        assert_eq!(min, Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(max, Vec3::new(2.0, 3.0, 0.0));
        let c = cloud.centroid().unwrap();
        assert!((c.x - 1.0).abs() < 1e-12 && (c.y - 1.0).abs() < 1e-12);
        let (idx, dist) = cloud.nearest(Vec3::new(1.8, 0.4, 0.0)).unwrap();
        assert_eq!(idx, 1);
        assert!(dist < 0.5);
        assert!(PointCloud::new(vec![]).unwrap().nearest(Vec3::ZERO).is_none());
    }

    #[test]
    fn voxel_downsample_keeps_first_point_per_cell() {
        let cloud = PointCloud::new(vec![
            Vec3::new(0.1, 0.1, 0.1),
            Vec3::new(0.2, 0.1, 0.1),
            Vec3::new(1.5, 0.1, 0.1),
            Vec3::new(1.6, 1.5, 0.1),
        ])
        .unwrap()
        .with_colors(vec![[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0], [1.0, 1.0, 0.0, 1.0]])
        .unwrap()
        .with_radii(vec![0.1, 0.2, 0.3, 0.4])
        .unwrap();
        let down = cloud.voxel_downsample(1.0).unwrap();
        assert_eq!(down.len(), 3);
        assert_eq!(down.positions[0], Vec3::new(0.1, 0.1, 0.1));
        assert_eq!(down.colors[0], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(down.radii[0], 0.1);
        assert!(cloud.voxel_downsample(0.0).is_err());
    }

    #[test]
    fn from_mesh_stride_and_validation() {
        let mesh = make_box(2.0, 2.0, 2.0, 3);
        let cloud = PointCloud::from_mesh(&mesh, 2);
        assert!(cloud.len() <= mesh.verts.len());
        assert!(cloud.with_colors(vec![[1.0; 4]]).is_err(), "mismatched colors rejected");
        assert!(PointCloud::new(vec![Vec3::new(f64::NAN, 0.0, 0.0)]).is_err());
        let ok = PointCloud::new(vec![Vec3::ZERO]).unwrap().with_radii(vec![0.5]).unwrap();
        assert_eq!(ok.radii, vec![0.5]);
        assert!(PointCloud::new(vec![Vec3::ZERO]).unwrap().with_radii(vec![-1.0]).is_err());
    }
}
