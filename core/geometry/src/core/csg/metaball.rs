//! Metaball object (`geometry::core::metaball`, roadmap M25) — organic blob volumes from
//! overlapping spherical elements, meshed through the existing SDF surface-nets extractor
//! (`extract_sdf_field`). Blender metaball elements (`editors/metaball/`) contribute a
//! Wyvill-style polynomial influence field; the `0.5` isosurface (threshold) is the skin.

use serde::{Deserialize, Serialize};

use crate::core::mesh::PolyMesh;
use crate::core::sdf::extract_sdf_field;
use crate::core::math::Vec3;

/// One metaball element (sphere) feeding the influence field.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaballElement {
    pub center: Vec3,
    /// Base radius of the element's core sphere.
    pub radius: f64,
    /// Influence widening (`0..2`, clamped): effective radius = `radius * (1 + stiffness)`.
    pub stiffness: f64,
}

impl MetaballElement {
    pub fn new(center: Vec3, radius: f64) -> Self {
        Self {
            center,
            radius,
            stiffness: 0.0,
        }
    }

    pub fn effective_radius(&self) -> f64 {
        self.radius * (1.0 + self.stiffness.clamp(0.0, 2.0))
    }
}

/// Wyvill polynomial metaball density at `p`: sum of `(1 - (d/R)^2)^2` inside each influence radius.
pub fn metaball_density(elements: &[MetaballElement], p: Vec3) -> f64 {
    let mut sum = 0.0f64;
    for el in elements {
        let r = el.effective_radius();
        if !(r > 0.0) {
            continue;
        }
        let d = (p - el.center).len();
        if d < r {
            let q = 1.0 - (d / r) * (d / r);
            sum += q * q;
        }
    }
    sum
}

/// Builds a watertight metaball mesh via SDF surface nets at `threshold` density.
pub fn build_metaball_mesh(
    elements: &[MetaballElement],
    voxel_size: f64,
    threshold: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if elements.is_empty() {
        return Err("[CHECK] Metaball needs at least one element".into());
    }
    if elements.iter().any(|e| {
        !(e.center.x.is_finite() && e.center.y.is_finite() && e.center.z.is_finite())
            || !(e.radius > 0.0 && e.radius.is_finite())
            || !e.stiffness.is_finite()
    }) {
        return Err("[CHECK] Metaball element has invalid center/radius/stiffness".into());
    }
    if !(threshold > 0.0 && threshold.is_finite()) {
        return Err("[CHECK] Metaball threshold must be positive and finite".into());
    }
    let mut bmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut bmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for el in elements {
        let r = el.effective_radius();
        bmin.x = bmin.x.min(el.center.x - r);
        bmin.y = bmin.y.min(el.center.y - r);
        bmin.z = bmin.z.min(el.center.z - r);
        bmax.x = bmax.x.max(el.center.x + r);
        bmax.y = bmax.y.max(el.center.y + r);
        bmax.z = bmax.z.max(el.center.z + r);
    }
    let owns: Vec<MetaballElement> = elements.to_vec();
    extract_sdf_field(bmin, bmax, voxel_size, move |p| {
        // Sign-correct field for surface nets: negative inside the threshold skin.
        threshold - metaball_density(&owns, p)
    }, 1, op_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(mesh: &PolyMesh) -> (Vec3, Vec3) {
        let mut min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for v in &mesh.verts {
            min.x = min.x.min(v.x);
            min.y = min.y.min(v.y);
            min.z = min.z.min(v.z);
            max.x = max.x.max(v.x);
            max.y = max.y.max(v.y);
            max.z = max.z.max(v.z);
        }
        (min, max)
    }

    #[test]
    fn density_blends_overlapping_spheres_and_stiffness_widens() {
        let a = MetaballElement::new(Vec3::new(-0.7, 0.0, 0.0), 1.0);
        let b = MetaballElement::new(Vec3::new(0.7, 0.0, 0.0), 1.0);
        let elements = vec![a, b];
        let mid = metaball_density(&elements, Vec3::new(0.0, 0.0, 0.0));
        let far = metaball_density(&elements, Vec3::new(0.0, 3.0, 0.0));
        assert!(mid > 0.5, "midpoint density {mid} should be inside the threshold skin");
        assert_eq!(far, 0.0);

        let probe = Vec3::new(0.9, 0.0, 0.0);
        let plain = metaball_density(&[a], probe);
        let stiff = metaball_density(
            &[MetaballElement { stiffness: 1.0, ..a }],
            probe,
        );
        assert!(stiff > plain, "stiffness must widen influence: plain={plain} stiff={stiff}");
    }

    #[test]
    fn builds_merged_blob_wider_than_single_sphere() {
        let a = MetaballElement::new(Vec3::new(-0.7, 0.0, 0.0), 1.0);
        let b = MetaballElement::new(Vec3::new(0.7, 0.0, 0.0), 1.0);
        let merged = build_metaball_mesh(&[a, b], 0.12, 0.5, 1).unwrap();
        assert!(!merged.verts.is_empty() && !merged.faces.is_empty());
        let (mn, mx) = bounds(&merged);
        let width = mx.x - mn.x;
        assert!(width > 2.4, "merged blob width {width} should exceed one sphere diameter 2.0");
        assert!(width < 3.6, "merged blob width {width} overshoots influence extent");

        let single = build_metaball_mesh(&[a], 0.12, 0.5, 1).unwrap();
        let (smn, smx) = bounds(&single);
        assert!((smx.x - smn.x) < width, "single sphere narrower than merged pair");

        assert!(build_metaball_mesh(&[], 0.1, 0.5, 1).is_err());
        assert!(build_metaball_mesh(&[a], 0.1, 0.0, 1).is_err());
        assert!(build_metaball_mesh(
            &[MetaballElement::new(Vec3::ZERO, -1.0)],
            0.1,
            0.5,
            1
        )
        .is_err());
    }
}
