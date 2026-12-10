//! Geometry set (`geometry::core::geometry_set`, geometry-parity G2) — the multi-component
//! geometry container mirroring Blender's `BKE_geometry_set.hh`: an owned/read-only bundle
//! of Mesh, Curve, PointCloud, Volume, and Instance components, each with its own named
//! attribute storage. Grease Pencil components live in `scene-core` datablocks (M14) and
//! are intentionally not duplicated here (geometry must not depend on scene-core).

use serde::{Deserialize, Serialize};

use crate::core::math::Vec3;
use crate::core::mesh::PolyMesh;
use crate::core::model::attributes::{AttributeDomain, GeometryAttributes, NamedAttribute};
use crate::core::model::pointcloud::PointCloud;

/// Ownership semantics (Blender `GeometryOwnershipType` equivalent, simplified):
/// `Owned`/`Editable` components may be mutated through the set; `ReadOnly` cannot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GeometryOwnership {
    Owned,
    Editable,
    ReadOnly,
}

/// One instanced reference: a transform applied to a referenced component by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeometryInstance {
    /// Name of the referenced component (e.g. `"mesh"` for the set's mesh component).
    pub reference: String,
    pub translation: Vec3,
    /// Row-major 3×3 rotation.
    pub rotation: [[f64; 3]; 3],
    pub scale: Vec3,
}

impl GeometryInstance {
    pub fn new(reference: impl Into<String>, translation: Vec3) -> Self {
        Self {
            reference: reference.into(),
            translation,
            rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
    }

    pub fn apply(&self, point: Vec3) -> Vec3 {
        let scaled = Vec3::new(point.x * self.scale.x, point.y * self.scale.y, point.z * self.scale.z);
        let rotated = Vec3::new(
            self.rotation[0][0] * scaled.x + self.rotation[0][1] * scaled.y + self.rotation[0][2] * scaled.z,
            self.rotation[1][0] * scaled.x + self.rotation[1][1] * scaled.y + self.rotation[1][2] * scaled.z,
            self.rotation[2][0] * scaled.x + self.rotation[2][1] * scaled.y + self.rotation[2][2] * scaled.z,
        );
        rotated + self.translation
    }
}

/// Regular voxel density volume (component payload; file IO is roadmap M39).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeGrid {
    pub origin: Vec3,
    pub voxel_size: f64,
    /// Grid dimensions `(nx, ny, nz)` in cells.
    pub dims: [usize; 3],
    /// Density per cell, row-major `x + nx * (y + ny * z)`.
    pub density: Vec<f32>,
}

impl VolumeGrid {
    pub fn new(origin: Vec3, voxel_size: f64, dims: [usize; 3], density: Vec<f32>) -> Result<Self, String> {
        if !(voxel_size > 0.0 && voxel_size.is_finite()) {
            return Err("[CHECK] Volume voxel size must be positive and finite".into());
        }
        let expected = dims[0] * dims[1] * dims[2];
        if density.len() != expected {
            return Err(format!(
                "[CHECK] Volume density length {} != grid cells {}",
                density.len(),
                expected
            ));
        }
        if density.iter().any(|v| !v.is_finite()) {
            return Err("[CHECK] Volume density contains NaN/Inf".into());
        }
        Ok(Self {
            origin,
            voxel_size,
            dims,
            density,
        })
    }

    /// Trilinear density sample, clamped to the grid extent.
    pub fn sample(&self, p: Vec3) -> f32 {
        let to_grid = |v: f64, lo: f64, max: usize| -> (usize, f64) {
            let g = ((v - lo) / self.voxel_size - 0.5).clamp(0.0, (max - 1) as f64);
            let lo_i = g.floor() as usize;
            (lo_i.min(max - 1), if max <= 1 { 0.0 } else { g - lo_i as f64 })
        };
        if self.dims.iter().any(|&d| d == 0) {
            return 0.0;
        }
        let (x0, fx) = to_grid(p.x, self.origin.x, self.dims[0]);
        let (y0, fy) = to_grid(p.y, self.origin.y, self.dims[1]);
        let (z0, fz) = to_grid(p.z, self.origin.z, self.dims[2]);
        let (x1, y1, z1) = (
            (x0 + 1).min(self.dims[0] - 1),
            (y0 + 1).min(self.dims[1] - 1),
            (z0 + 1).min(self.dims[2] - 1),
        );
        let at = |x: usize, y: usize, z: usize| self.density[x + self.dims[0] * (y + self.dims[1] * z)];
        let lerp = |a: f32, b: f32, t: f64| a + (b - a) * t as f32;
        let bottom = lerp(
            lerp(at(x0, y0, z0), at(x1, y0, z0), fx),
            lerp(at(x0, y1, z0), at(x1, y1, z0), fx),
            fy,
        );
        let top = lerp(
            lerp(at(x0, y0, z1), at(x1, y0, z1), fx),
            lerp(at(x0, y1, z1), at(x1, y1, z1), fx),
            fy,
        );
        lerp(bottom, top, fz)
    }
}

/// Multi-component geometry bundle (Blender `GeometrySet` equivalent).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GeometrySet {
    pub ownership: GeometryOwnership,
    pub mesh: Option<PolyMesh>,
    pub mesh_attributes: GeometryAttributes,
    /// Each spline is a polyline of points (evaluated curve geometry).
    pub curves: Vec<Vec<Vec3>>,
    pub curve_attributes: GeometryAttributes,
    pub pointcloud: Option<PointCloud>,
    pub pointcloud_attributes: GeometryAttributes,
    pub volume: Option<VolumeGrid>,
    pub instances: Vec<GeometryInstance>,
    pub instance_attributes: GeometryAttributes,
}

impl GeometrySet {
    pub fn new() -> Self {
        Self {
            ownership: GeometryOwnership::Owned,
            ..Default::default()
        }
    }

    pub fn with_mesh(mesh: PolyMesh) -> Self {
        Self {
            mesh: Some(mesh),
            ..Self::new()
        }
    }

    pub fn with_pointcloud(pointcloud: PointCloud) -> Self {
        Self {
            pointcloud: Some(pointcloud),
            ..Self::new()
        }
    }

    pub fn has_mesh(&self) -> bool {
        self.mesh.is_some()
    }

    pub fn has_pointcloud(&self) -> bool {
        self.pointcloud.is_some()
    }

    pub fn has_curves(&self) -> bool {
        !self.curves.is_empty()
    }

    pub fn has_volume(&self) -> bool {
        self.volume.is_some()
    }

    pub fn has_instances(&self) -> bool {
        !self.instances.is_empty()
    }

    fn curve_count(&self) -> usize {
        self.curves.len()
    }

    fn point_count(&self) -> usize {
        self.pointcloud.as_ref().map(|p| p.len()).unwrap_or(0)
    }

    fn validate_for_component(
        &self,
        attribute: &NamedAttribute,
        component: &str,
    ) -> Result<(), String> {
        let expected = match (component, attribute.domain) {
            ("mesh", AttributeDomain::Point) => self.mesh.as_ref().map(|m| m.verts.len()),
            ("mesh", AttributeDomain::Face) => self.mesh.as_ref().map(|m| m.faces.len()),
            ("mesh", AttributeDomain::Edge) => self
                .mesh
                .as_ref()
                .map(|m| crate::core::attributes::mesh_edge_list(m).len()),
            ("mesh", AttributeDomain::FaceCorner) => self
                .mesh
                .as_ref()
                .map(|m| m.faces.iter().map(|f| f.verts.len()).sum()),
            ("pointcloud", AttributeDomain::Point) => Some(self.point_count()),
            ("curve", AttributeDomain::Curve) => Some(self.curve_count()),
            ("curve", AttributeDomain::Point) => {
                // Point-domain curve attributes are per evaluated point.
                Some(self.curves.iter().map(|c| c.len()).sum())
            }
            ("instance", AttributeDomain::Instance) => Some(self.instances.len()),
            _ => None,
        };
        let Some(expected) = expected else {
            return Err(format!(
                "[CHECK] Domain {:?} is not valid on component '{component}'",
                attribute.domain
            ));
        };
        if matches!(attribute.storage, crate::core::attributes::AttributeStorage::Single(_)) {
            return Ok(());
        }
        if attribute.storage.len() != expected {
            return Err(format!(
                "[CHECK] Attribute '{}' has {} values but component '{component}' domain needs {}",
                attribute.name,
                attribute.storage.len(),
                expected
            ));
        }
        Ok(())
    }

    pub fn set_mesh_attribute(&mut self, attribute: NamedAttribute) -> Result<(), String> {
        if self.mesh.is_none() {
            return Err("[CHECK] Geometry set has no mesh component".into());
        }
        self.validate_for_component(&attribute, "mesh")?;
        let mesh = self.mesh.clone().unwrap();
        self.mesh_attributes.set(&mesh, self.instances.len(), attribute)
    }

    pub fn set_pointcloud_attribute(&mut self, attribute: NamedAttribute) -> Result<(), String> {
        if self.pointcloud.is_none() {
            return Err("[CHECK] Geometry set has no pointcloud component".into());
        }
        self.validate_for_component(&attribute, "pointcloud")?;
        self.pointcloud_attributes
            .attributes
            .insert(attribute.name.clone(), attribute);
        Ok(())
    }

    pub fn set_curve_attribute(&mut self, attribute: NamedAttribute) -> Result<(), String> {
        self.validate_for_component(&attribute, "curve")?;
        self.curve_attributes
            .attributes
            .insert(attribute.name.clone(), attribute);
        Ok(())
    }

    pub fn set_instance_attribute(&mut self, attribute: NamedAttribute) -> Result<(), String> {
        self.validate_for_component(&attribute, "instance")?;
        self.instance_attributes
            .attributes
            .insert(attribute.name.clone(), attribute);
        Ok(())
    }

    /// Merges `other` into this set: meshes append, points/curves/instances concatenate,
    /// volume keeps the existing grid when both define one (documented v1 semantics).
    pub fn join(&mut self, mut other: GeometrySet) {
        match (&mut self.mesh, &other.mesh) {
            (Some(dst), Some(src)) => dst.append_mesh(src),
            (None, Some(src)) => self.mesh = Some(src.clone()),
            _ => {}
        }
        // Re-key merged attributes by name (other wins on conflicts per mesh validation skipped:
        // counts changed after append, so merged attributes are dropped rather than kept stale).
        self.mesh_attributes = GeometryAttributes::new();
        if let Some(pc) = other.pointcloud.take() {
            match &mut self.pointcloud {
                Some(dst) => {
                    dst.positions.extend(pc.positions);
                    dst.colors.clear();
                    dst.radii.clear();
                }
                None => self.pointcloud = Some(pc),
            }
            self.pointcloud_attributes = GeometryAttributes::new();
        }
        self.curves.append(&mut other.curves);
        self.instances.append(&mut other.instances);
        if self.volume.is_none() {
            self.volume = other.volume;
        }
    }

    /// Realizes instances referencing the `"mesh"` component into one merged mesh.
    pub fn realize_mesh_instances(&self) -> Result<PolyMesh, String> {
        let Some(source) = &self.mesh else {
            return Err("[CHECK] Geometry set has no mesh component to instance".into());
        };
        let mut out = PolyMesh::new();
        for instance in &self.instances {
            if instance.reference != "mesh" {
                continue;
            }
            let mut copy = source.clone();
            for v in copy.verts.iter_mut() {
                *v = instance.apply(*v);
            }
            out.append_mesh(&copy);
        }
        Ok(out)
    }

    /// Component bounds union over mesh vertices, points, curve points, and volume extent.
    /// Instances are not expanded in v1 (use `realize_mesh_instances` first).
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut seen = false;
        let mut extend = |p: Vec3| {
            seen = true;
            min.x = min.x.min(p.x);
            min.y = min.y.min(p.y);
            min.z = min.z.min(p.z);
            max.x = max.x.max(p.x);
            max.y = max.y.max(p.y);
            max.z = max.z.max(p.z);
        };
        if let Some(mesh) = &self.mesh {
            for v in &mesh.verts {
                extend(*v);
            }
        }
        if let Some(pc) = &self.pointcloud {
            for p in &pc.positions {
                extend(*p);
            }
        }
        for curve in &self.curves {
            for p in curve {
                extend(*p);
            }
        }
        if let Some(vol) = &self.volume {
            extend(vol.origin);
            extend(Vec3::new(
                vol.origin.x + vol.dims[0] as f64 * vol.voxel_size,
                vol.origin.y + vol.dims[1] as f64 * vol.voxel_size,
                vol.origin.z + vol.dims[2] as f64 * vol.voxel_size,
            ));
        }
        seen.then_some((min, max))
    }
}

impl Default for GeometryOwnership {
    fn default() -> Self {
        GeometryOwnership::Owned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::attributes::AttributeStorage;
    use crate::core::model::primitives::make_box;

    #[test]
    fn join_merges_components_and_realize_instances() {
        let mut a = GeometrySet::with_mesh(make_box(1.0, 1.0, 1.0, 1));
        a.instances.push(GeometryInstance::new("mesh", Vec3::new(5.0, 0.0, 0.0)));
        let b = GeometrySet::with_mesh(make_box(1.0, 1.0, 1.0, 2));
        let verts_before = a.mesh.as_ref().unwrap().verts.len();
        a.join(b);
        assert_eq!(a.mesh.as_ref().unwrap().verts.len(), verts_before * 2);

        let mut set = GeometrySet::with_mesh(make_box(1.0, 1.0, 1.0, 1));
        set.instances.push(GeometryInstance::new("mesh", Vec3::new(0.0, 0.0, 0.0)));
        set.instances.push(GeometryInstance::new("mesh", Vec3::new(10.0, 0.0, 0.0)));
        let realized = set.realize_mesh_instances().unwrap();
        assert_eq!(realized.verts.len(), set.mesh.as_ref().unwrap().verts.len() * 2);
        let (min, max) = set.bounds().unwrap();
        assert!(max.x > 0.4 && min.x < -0.4);
    }

    #[test]
    fn component_attributes_validate_against_component_counts() {
        let mut set = GeometrySet::with_pointcloud(
            PointCloud::new(vec![Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)]).unwrap(),
        );
        set.curves = vec![vec![Vec3::ZERO, Vec3::X], vec![Vec3::Y]];
        set.set_pointcloud_attribute(NamedAttribute::new(
            "w",
            AttributeDomain::Point,
            AttributeStorage::Float(vec![1.0, 2.0, 3.0]),
        ))
        .unwrap();
        assert!(set
            .set_pointcloud_attribute(NamedAttribute::new(
                "bad",
                AttributeDomain::Point,
                AttributeStorage::Float(vec![1.0]),
            ))
            .is_err());
        set.set_curve_attribute(NamedAttribute::new(
            "curve_w",
            AttributeDomain::Curve,
            AttributeStorage::Float(vec![1.0, 2.0]),
        ))
        .unwrap();
        assert!(set
            .set_curve_attribute(NamedAttribute::new(
                "curve_wrong",
                AttributeDomain::Curve,
                AttributeStorage::Float(vec![1.0]),
            ))
            .is_err());
        assert!(set
            .set_mesh_attribute(NamedAttribute::new(
                "m",
                AttributeDomain::Point,
                AttributeStorage::Float(vec![1.0]),
            ))
            .is_err());
    }

    #[test]
    fn volume_sampling_and_bounds() {
        let volume = VolumeGrid::new(
            Vec3::new(-1.0, -1.0, -1.0),
            1.0,
            [2, 2, 2],
            vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
        )
        .unwrap();
        // Center of the grid interpolates all corners -> mean 3.5.
        let center = volume.sample(Vec3::ZERO);
        assert!((center - 3.5).abs() < 0.75, "center sample {center}");
        let mut set = GeometrySet::new();
        set.volume = Some(volume);
        let (min, max) = set.bounds().unwrap();
        assert_eq!(min, Vec3::new(-1.0, -1.0, -1.0));
        assert_eq!(max, Vec3::new(1.0, 1.0, 1.0));
        assert!(VolumeGrid::new(Vec3::ZERO, 1.0, [2, 2, 2], vec![0.0]).is_err());
    }
}
