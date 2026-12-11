//! Hair curves & declarative grooming (`geometry::nodes::hair`, kernel
//! parity §5): hair strands as curve-domain data — points with per-point
//! radius and Bezier handles, roots distributed on a scalp mesh and
//! referencing their source face, children interpolated from guide strands
//! with seeded curl, and grooming operations (comb-direction, smooth,
//! straighten, length scale/clamp) as pure geometry ops over the strand
//! data. This is the headless counterpart of Blender's Curves hair
//! datablock + grooming tools + Interpolate Curves node at the pinned
//! revision; interactive tool surfaces are out of scope by design.
//!
//! Integration exports (no loss of radius): per-strand
//! [`GeoValue::AttributedCurve`] graph values (radius as the `radius`
//! point attribute), motion strand point data (root/points/segment
//! length for `core/motion` particle hair), and tube meshes through
//! `make_curve_tube` with per-point radii for rendering.

use super::curve::CurveSplineType;
use super::graph::distribute_points_on_mesh;
use super::value::{GeoValue, PointSample};
use crate::core::attributes::{AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute};
use crate::core::math::Vec3;
use crate::core::mesh::PolyMesh;
use crate::core::shaping::curves::{make_curve_tube, CurveBevelSpec};

/// One hair strand: ordered points from root to tip with a radius and a
/// Bezier handle position per point (handles default to the points).
#[derive(Debug, Clone, PartialEq)]
pub struct HairStrand {
    pub points: Vec<Vec3>,
    /// Per-point radius, aligned with `points` (short vecs pad with the last value).
    pub radii: Vec<f64>,
    pub handles_left: Vec<Vec3>,
    pub handles_right: Vec<Vec3>,
    /// Face of the guiding scalp mesh the root sits on, when known.
    pub root_face: Option<usize>,
    /// Index of the guide strand this strand was interpolated from.
    pub parent_guide: Option<usize>,
}

impl HairStrand {
    pub fn new(points: Vec<Vec3>, radii: Vec<f64>) -> Self {
        let handles_left = points.clone();
        let handles_right = points.clone();
        Self {
            points,
            radii,
            handles_left,
            handles_right,
            root_face: None,
            parent_guide: None,
        }
    }

    pub fn root(&self) -> Option<Vec3> {
        self.points.first().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Radius at point `i` (pads with the last radius, 0.0 when empty).
    pub fn radius_at(&self, i: usize) -> f64 {
        if self.radii.is_empty() {
            0.0
        } else {
            self.radii[i.min(self.radii.len() - 1)]
        }
    }

    /// Total polyline arc length root→tip.
    pub fn arc_length(&self) -> f64 {
        self.points.windows(2).map(|w| (w[1] - w[0]).len()).sum()
    }

    /// This strand as a graph curve value (single spline; radius rides as
    /// the per-point `radius` float attribute, Blender curve convention).
    pub fn to_attributed_curve(&self, spline_type: CurveSplineType) -> GeoValue {
        let n = self.points.len();
        let radii: Vec<f64> = (0..n).map(|i| self.radius_at(i)).collect();
        let mut attributes = GeometryAttributes::new();
        attributes.attributes.insert(
            "radius".to_string(),
            NamedAttribute::new(
                "radius",
                AttributeDomain::Point,
                AttributeStorage::Float(radii),
            ),
        );
        GeoValue::AttributedCurve {
            points: self.points.clone(),
            handles_left: self.handles_left.clone(),
            handles_right: self.handles_right.clone(),
            spline_type,
            attributes,
        }
    }

    /// Motion-simulation handoff data: `(root, points, rest_segment_length)`.
    /// `core/motion` particle hair consumes exactly this shape (its
    /// `HairStrand` carries the same fields in motion's Vec3); geometry
    /// stays decoupled from the motion crate.
    pub fn motion_points(&self) -> Option<(Vec3, Vec<Vec3>, f64)> {
        let root = self.root()?;
        let seg_len = if self.points.len() > 1 {
            self.arc_length() / (self.points.len() - 1) as f64
        } else {
            0.0
        };
        Some((root, self.points.clone(), seg_len))
    }
}

/// A set of hair strands (guides and/or interpolated children).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HairCurveSet {
    pub strands: Vec<HairStrand>,
}

impl HairCurveSet {
    pub fn new(strands: Vec<HairStrand>) -> Self {
        Self { strands }
    }

    pub fn strand_count(&self) -> usize {
        self.strands.len()
    }

    pub fn total_points(&self) -> usize {
        self.strands.iter().map(|s| s.points.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.strands.is_empty()
    }
}

/// Distributes hair roots over a scalp mesh (area-weighted, seeded — the
/// same sampler the Distribute Points node uses).
pub fn distribute_hair_roots(mesh: &PolyMesh, count: usize, seed: u64) -> Vec<PointSample> {
    distribute_points_on_mesh(mesh, count, seed, None)
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn rand01(state: &mut u64) -> f64 {
    (splitmix64(state) >> 11) as f64 / (1u64 << 53) as f64
}

/// Parameters for [`interpolate_hair_curves`] (Blender Interpolate Curves
/// node subset: children per guide, curl radius/turns, length variation).
#[derive(Debug, Clone, PartialEq)]
pub struct HairInterpolateParams {
    pub children_per_guide: usize,
    /// Maximum lateral offset of a child from its guide, in world units.
    pub curl_radius: f64,
    /// Helix turns per unit of guide arc length.
    pub curl_turns_per_unit: f64,
    pub length_scale_min: f64,
    pub length_scale_max: f64,
    /// Child radius relative to the guide radius (before per-child variation).
    pub radius_scale: f64,
    pub seed: u64,
}

impl Default for HairInterpolateParams {
    fn default() -> Self {
        Self {
            children_per_guide: 10,
            curl_radius: 0.02,
            curl_turns_per_unit: 2.0,
            length_scale_min: 0.8,
            length_scale_max: 1.2,
            radius_scale: 0.9,
            seed: 1,
        }
    }
}

fn orthonormal_frame(tangent: Vec3) -> (Vec3, Vec3) {
    let reference = if tangent.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let n1 = tangent.cross(reference).normalized();
    let n2 = tangent.cross(n1).normalized();
    (n1, n2)
}

/// Generates interpolated child strands around each guide strand
/// (deterministic per seed): children inherit the guide shape rescaled
/// about the root, jittered within `curl_radius`, wound into a helix of
/// `curl_turns_per_unit` turns along the guide arc, with per-child length
/// and radius variation. Guides themselves are not copied to the output.
pub fn interpolate_hair_curves(
    guides: &HairCurveSet,
    params: &HairInterpolateParams,
) -> Result<HairCurveSet, String> {
    if guides.is_empty() {
        return Err("[CHECK] interpolate_hair_curves: guide set is empty".into());
    }
    if !(params.curl_radius.is_finite() && params.curl_radius >= 0.0)
        || !(params.curl_turns_per_unit.is_finite() && params.curl_turns_per_unit >= 0.0)
        || !(params.length_scale_min.is_finite()
            && params.length_scale_max.is_finite()
            && params.length_scale_min >= 0.0
            && params.length_scale_max >= params.length_scale_min)
        || !(params.radius_scale.is_finite() && params.radius_scale >= 0.0)
    {
        return Err(
            "[CHECK] interpolate_hair_curves: curl/length/radius parameters must be finite and in range"
                .into(),
        );
    }
    let mut out: Vec<HairStrand> = Vec::new();
    for (gi, guide) in guides.strands.iter().enumerate() {
        if guide.points.len() < 2 {
            continue;
        }
        let root = guide.points[0];
        let root_tangent = guide.points[1] - root;
        let (rn1, rn2) = orthonormal_frame(if root_tangent.len_sq() > 1e-24 {
            root_tangent.normalized()
        } else {
            Vec3::Z
        });
        // Arc length along the guide at every point.
        let mut arc = vec![0.0f64; guide.points.len()];
        for i in 1..guide.points.len() {
            arc[i] = arc[i - 1] + (guide.points[i] - guide.points[i - 1]).len();
        }
        for c in 0..params.children_per_guide {
            let mut rng = params.seed
                ^ (gi as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (c as u64 + 1).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
            let length_factor =
                params.length_scale_min + (params.length_scale_max - params.length_scale_min) * rand01(&mut rng);
            let radius_factor = params.radius_scale * (0.8 + 0.4 * rand01(&mut rng));
            let jitter_angle = rand01(&mut rng) * std::f64::consts::TAU;
            let jitter_len = params.curl_radius * rand01(&mut rng).sqrt();
            let child_root = root
                + (rn1 * jitter_angle.cos() + rn2 * jitter_angle.sin()) * jitter_len;
            let phase0 = rand01(&mut rng) * std::f64::consts::TAU;
            let mut points: Vec<Vec3> = Vec::with_capacity(guide.points.len());
            for (i, &gp) in guide.points.iter().enumerate() {
                let base = child_root + (gp - root) * length_factor;
                if i == 0 {
                    points.push(base);
                    continue;
                }
                let prev = guide.points[(i - 1).max(0)];
                let next = guide.points[(i + 1).min(guide.points.len() - 1)];
                let tangent = next - prev;
                let tangent = if tangent.len_sq() > 1e-24 {
                    tangent.normalized()
                } else {
                    Vec3::Z
                };
                let (n1, n2) = orthonormal_frame(tangent);
                let t = arc[i] / arc[arc.len() - 1].max(1e-12);
                let phase = phase0 + std::f64::consts::TAU * params.curl_turns_per_unit * arc[i];
                let offset =
                    (n1 * phase.cos() + n2 * phase.sin()) * (params.curl_radius * t);
                points.push(base + offset);
            }
            let radii: Vec<f64> = (0..guide.points.len())
                .map(|i| guide.radius_at(i) * radius_factor)
                .collect();
            let mut child = HairStrand::new(points, radii);
            child.root_face = guide.root_face;
            child.parent_guide = Some(gi);
            out.push(child);
        }
    }
    Ok(HairCurveSet { strands: out })
}

fn check_factor(name: &str, value: f64) -> Result<f64, String> {
    if !value.is_finite() {
        return Err(format!("[CHECK] {name} must be finite (got {value})"));
    }
    Ok(value)
}

/// Applies a per-index point transform to a strand's points and handles.
fn transform_strand(strand: &mut HairStrand, f: &dyn Fn(Vec3, usize) -> Vec3) {
    // Handles share the transform of the point at the same index.
    for i in 0..strand.points.len() {
        let p = strand.points[i];
        let offset = f(p, i) - p;
        strand.points[i] = p + offset;
        if i < strand.handles_left.len() {
            strand.handles_left[i] += offset;
        }
        if i < strand.handles_right.len() {
            strand.handles_right[i] += offset;
        }
    }
}

/// Declarative comb: drags points along `dir` with weight growing from the
/// pinned root (0) to the tip (1), `strength` scaling the tip displacement.
pub fn comb_hair_direction(
    set: &mut HairCurveSet,
    dir: Vec3,
    strength: f64,
) -> Result<(), String> {
    check_factor("comb strength", strength)?;
    if !dir.is_finite() || dir.len_sq() <= 1e-24 {
        return Err("[CHECK] comb_hair_direction: direction must be finite and nonzero".into());
    }
    for strand in &mut set.strands {
        let n = strand.points.len();
        if n < 2 {
            continue;
        }
        transform_strand(strand, &|p: Vec3, i: usize| {
            let w = i as f64 / (n - 1) as f64;
            p + dir * (strength * w)
        });
    }
    Ok(())
}

/// Declarative smooth: Laplacian relaxation along each strand; roots and
/// tips are pinned, interior points move toward their neighbor average.
pub fn smooth_hair(set: &mut HairCurveSet, iterations: usize, strength: f64) -> Result<(), String> {
    check_factor("smooth strength", strength)?;
    let s = strength.clamp(0.0, 1.0);
    for _ in 0..iterations.max(1) {
        for strand in &mut set.strands {
            let prev = strand.points.clone();
            if prev.len() < 3 {
                continue;
            }
            let deltas: Vec<Vec3> = (1..prev.len() - 1)
                .map(|i| (prev[i - 1] + prev[i + 1]) * 0.5 - prev[i])
                .collect();
            for (k, delta) in deltas.into_iter().enumerate() {
                let i = k + 1;
                let off = delta * s;
                strand.points[i] += off;
                if i < strand.handles_left.len() {
                    strand.handles_left[i] += off;
                }
                if i < strand.handles_right.len() {
                    strand.handles_right[i] += off;
                }
            }
        }
    }
    Ok(())
}

/// Declarative straighten: lerps every point toward the straight
/// root→tip segment (at the point's index fraction); endpoints stay fixed.
pub fn straighten_hair(set: &mut HairCurveSet, strength: f64) -> Result<(), String> {
    check_factor("straighten strength", strength)?;
    let s = strength.clamp(0.0, 1.0);
    for strand in &mut set.strands {
        let n = strand.points.len();
        if n < 2 {
            continue;
        }
        let (root, tip) = (strand.points[0], strand.points[n - 1]);
        if (tip - root).len_sq() <= 1e-24 {
            continue;
        }
        transform_strand(strand, &|p: Vec3, i: usize| {
            let target = root + (tip - root) * (i as f64 / (n - 1) as f64);
            p + (target - p) * s
        });
    }
    Ok(())
}

/// Rescales every strand about its root by `factor`.
pub fn scale_hair_length(set: &mut HairCurveSet, factor: f64) -> Result<(), String> {
    check_factor("length factor", factor)?;
    if factor <= 0.0 {
        return Err(format!("[CHECK] scale_hair_length: factor must be > 0 (got {factor})"));
    }
    for strand in &mut set.strands {
        let Some(root) = strand.root() else { continue };
        transform_strand(strand, &|p: Vec3, _i: usize| root + (p - root) * factor);
    }
    Ok(())
}

/// Clamps every strand's arc length to at most `max_length` by uniform
/// scaling about the root (strands already shorter are untouched).
pub fn clamp_hair_length(set: &mut HairCurveSet, max_length: f64) -> Result<(), String> {
    check_factor("max length", max_length)?;
    if max_length <= 0.0 {
        return Err(format!(
            "[CHECK] clamp_hair_length: max_length must be > 0 (got {max_length})"
        ));
    }
    for strand in &mut set.strands {
        let len = strand.arc_length();
        if len > max_length {
            let root = strand.points[0];
            let k = max_length / len;
            transform_strand(strand, &|p: Vec3, _i: usize| root + (p - root) * k);
        }
    }
    Ok(())
}

/// Converts the strand set to renderable tube meshes (one closed tube per
/// strand, per-point radii preserved through `make_curve_tube`).
pub fn hair_strands_to_tube_mesh(
    set: &HairCurveSet,
    radial_segments: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if set.is_empty() {
        return Err("[CHECK] hair_strands_to_tube_mesh: strand set is empty".into());
    }
    let radial = radial_segments.clamp(3, 32);
    let profile: Vec<(f64, f64)> = (0..radial)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / radial as f64;
            (a.cos(), a.sin())
        })
        .collect();
    let spec = CurveBevelSpec {
        bevel_depth: 1.0,
        bevel_resolution: 0,
        taper_curve: Vec::new(),
        scale_end: 1.0,
        twist_deg: 0.0,
        fill_caps: true,
    };
    let mut merged = PolyMesh::new();
    for strand in &set.strands {
        if strand.points.len() < 2 {
            continue;
        }
        let radii: Vec<f64> = (0..strand.points.len()).map(|i| strand.radius_at(i)).collect();
        let tube = make_curve_tube(&strand.points, &radii, &profile, &spec, false, op_id)
            .map_err(|e| format!("[CHECK] hair_strands_to_tube_mesh: {e}"))?;
        let voff = merged.verts.len();
        merged.verts.extend_from_slice(&tube.verts);
        for face in &tube.faces {
            let mut nf = face.clone();
            for v in nf.verts.iter_mut() {
                *v += voff;
            }
            merged.faces.push(nf);
        }
        if merged.materials.is_empty() {
            merged.materials = tube.materials.clone();
        }
    }
    if merged.faces.is_empty() {
        return Err("[CHECK] hair_strands_to_tube_mesh: no strand had >= 2 points".into());
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::primitives::make_box;

    fn straight_strand() -> HairStrand {
        HairStrand::new(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::new(0.0, 0.0, 2.0),
                Vec3::new(0.0, 0.0, 3.0),
            ],
            vec![0.01; 4],
        )
    }

    #[test]
    fn interpolate_children_counts_radii_and_determinism() {
        let mut guide = straight_strand();
        guide.root_face = Some(7);
        let guides = HairCurveSet::new(vec![guide]);
        let params = HairInterpolateParams {
            children_per_guide: 3,
            curl_radius: 0.05,
            curl_turns_per_unit: 2.0,
            length_scale_min: 0.8,
            length_scale_max: 1.2,
            radius_scale: 0.9,
            seed: 42,
        };
        let out = interpolate_hair_curves(&guides, &params).unwrap();
        assert_eq!(out.strand_count(), 3);
        for (ci, child) in out.strands.iter().enumerate() {
            assert_eq!(child.root_face, Some(7));
            assert_eq!(child.parent_guide, Some(0));
            // Root stays within the curl radius of the guide root.
            assert!(
                (child.points[0] - Vec3::ZERO).len() <= 0.05 + 1e-12,
                "child {ci} root drifted: {:?}",
                child.points[0]
            );
            // Radii: guide radius * 0.9 * per-child factor in [0.8, 1.2],
            // constant along the strand.
            let ratios: Vec<f64> = child.radii.iter().map(|r| r / 0.01).collect();
            assert!(ratios.iter().all(|&r| (0.72..=1.08).contains(&r)), "ratios {ratios:?}");
            assert!(ratios.iter().all(|&r| (r - ratios[0]).abs() < 1e-15));
            // Curl makes the child deviate from the straight guide axis.
            let dev = child
                .points
                .iter()
                .map(|p| (p.x * p.x + p.y * p.y).sqrt())
                .fold(0.0f64, f64::max);
            assert!(dev > 0.01, "child {ci} should curl off axis, dev={dev}");
            let _ = ci;
        }
        // Deterministic: same seed identical, different seed differs.
        let again = interpolate_hair_curves(&guides, &params).unwrap();
        assert_eq!(out, again);
        let other = interpolate_hair_curves(
            &guides,
            &HairInterpolateParams { seed: 43, ..params.clone() },
        )
        .unwrap();
        assert_ne!(out, other);
        // Validation.
        let err = interpolate_hair_curves(&HairCurveSet::default(), &params).unwrap_err();
        assert!(err.contains("[CHECK]"), "{err}");
    }

    #[test]
    fn grooming_ops_match_analytic_expectations() {
        // Straighten: quarter-circle strand collapses onto the chord.
        let mut set = HairCurveSet::new(vec![HairStrand::new(
            vec![
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(std::f64::consts::SQRT_2, std::f64::consts::SQRT_2, 0.0),
                Vec3::new(0.0, 2.0, 0.0),
            ],
            vec![0.01; 3],
        )]);
        straighten_hair(&mut set, 1.0).unwrap();
        assert_eq!(set.strands[0].points[0], Vec3::new(2.0, 0.0, 0.0));
        assert_eq!(set.strands[0].points[2], Vec3::new(0.0, 2.0, 0.0));
        assert!(
            (set.strands[0].points[1] - Vec3::new(1.0, 1.0, 0.0)).len() < 1e-12,
            "straightened midpoint {:?}",
            set.strands[0].points[1]
        );

        // Smooth: zigzag interior points land exactly on neighbor averages.
        let mut set = HairCurveSet::new(vec![HairStrand::new(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.3, 0.0, 1.0),
                Vec3::new(0.0, 0.0, 2.0),
                Vec3::new(-0.3, 0.0, 3.0),
                Vec3::new(0.0, 0.0, 4.0),
            ],
            vec![0.01; 5],
        )]);
        smooth_hair(&mut set, 1, 1.0).unwrap();
        assert_eq!(set.strands[0].points[0], Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(set.strands[0].points[1], Vec3::new(0.0, 0.0, 1.0));
        assert_eq!(set.strands[0].points[3], Vec3::new(0.0, 0.0, 3.0));
        assert_eq!(set.strands[0].points[4], Vec3::new(0.0, 0.0, 4.0));

        // Comb: root pinned, displacement grows root→tip along dir only.
        let mut set = HairCurveSet::new(vec![straight_strand()]);
        comb_hair_direction(&mut set, Vec3::new(1.0, 0.0, 0.0), 0.5).unwrap();
        let pts = &set.strands[0].points;
        assert_eq!(pts[0], Vec3::ZERO);
        for i in 0..4 {
            assert!((pts[i].x - 0.5 * i as f64 / 3.0).abs() < 1e-12, "comb x[{i}]={}", pts[i].x);
            assert_eq!(pts[i].y, 0.0);
            assert_eq!(pts[i].z, i as f64);
        }
        let err = comb_hair_direction(&mut set, Vec3::ZERO, 0.5).unwrap_err();
        assert!(err.contains("[CHECK]"), "{err}");

        // Length scale/clamp about the root.
        let mut set = HairCurveSet::new(vec![straight_strand()]);
        scale_hair_length(&mut set, 2.0).unwrap();
        assert_eq!(set.strands[0].points[0], Vec3::ZERO);
        assert!((set.strands[0].arc_length() - 6.0).abs() < 1e-12);
        clamp_hair_length(&mut set, 1.5).unwrap();
        assert!((set.strands[0].arc_length() - 1.5).abs() < 1e-12);
        assert_eq!(set.strands[0].points[0], Vec3::ZERO);
        assert!(scale_hair_length(&mut set, 0.0).is_err());
    }

    #[test]
    fn strand_exports_and_tube_mesh() {
        let strand = straight_strand();
        match strand.to_attributed_curve(CurveSplineType::Bezier) {
            GeoValue::AttributedCurve {
                points,
                spline_type,
                attributes,
                ..
            } => {
                assert_eq!(points, strand.points);
                assert_eq!(spline_type, CurveSplineType::Bezier);
                match &attributes.get("radius").unwrap().storage {
                    AttributeStorage::Float(v) => assert_eq!(v.len(), 4),
                    other => panic!("radius storage {other:?}"),
                }
            }
            other => panic!("expected AttributedCurve, got {:?}", std::mem::discriminant(&other)),
        }
        let (root, pts, seg_len) = strand.motion_points().unwrap();
        assert_eq!(root, Vec3::ZERO);
        assert_eq!(pts.len(), 4);
        assert!((seg_len - 1.0).abs() < 1e-12);

        let set = HairCurveSet::new(vec![straight_strand(), straight_strand()]);
        let mesh = hair_strands_to_tube_mesh(&set, 6, 3).unwrap();
        assert!(!mesh.faces.is_empty() && !mesh.verts.is_empty());
        let inv = crate::invariants::MeshInvariants::compute(&mesh);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
    }

    #[test]
    fn roots_distributed_on_scalp_surface() {
        let scalp = make_box(4.0, 4.0, 4.0, 1);
        let roots = distribute_hair_roots(&scalp, 16, 7);
        assert_eq!(roots.len(), 16);
        for r in &roots {
            let m = r.pos.x.abs().max(r.pos.y.abs()).max(r.pos.z.abs());
            assert!((m - 2.0).abs() < 1e-9, "root off surface: {:?}", r.pos);
        }
        let again = distribute_hair_roots(&scalp, 16, 7);
        assert_eq!(roots, again);
    }
}
