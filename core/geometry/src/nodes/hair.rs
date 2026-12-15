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
    /// Per-point selection weights (0..1), aligned with `points`
    /// (Selection Paint brush writes these; shorter vecs read as 0).
    pub selection: Vec<f64>,
}

impl HairStrand {
    pub fn new(points: Vec<Vec3>, radii: Vec<f64>) -> Self {
        let handles_left = points.clone();
        let handles_right = points.clone();
        let selection = vec![0.0; points.len()];
        Self {
            points,
            radii,
            handles_left,
            handles_right,
            root_face: None,
            parent_guide: None,
            selection,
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

// ============================================================================
// K-SIM3: grooming brushes (16-tool family) + procedural modifier stack (21)
// ============================================================================

fn dot3(a: Vec3, b: Vec3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

fn check_radius(name: &str, value: f64) -> Result<f64, String> {
    check_factor(name, value)?;
    if value <= 0.0 {
        return Err(format!("[CHECK] {name} must be > 0 (got {value})"));
    }
    Ok(value)
}

/// Linear brush falloff: 1 at center → 0 at `radius`.
pub fn brush_falloff(p: Vec3, center: Vec3, radius: f64) -> f64 {
    (1.0 - (p - center).len() / radius).clamp(0.0, 1.0)
}

fn rot_axis(v: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    // Rodrigues rotation (axis assumed unit).
    let c = angle.cos();
    let s = angle.sin();
    v * c + axis.cross(v) * s + axis * (dot3(axis, v) * (1.0 - c))
}

fn closest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    // Ericson closest-point-on-triangle (per-region test is replaced by
    // clamp of barycentric-style projection onto the triangle plane
    // followed by edge clamping — exact for our test-scale geometries).
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = dot3(ab, ap);
    let d2 = dot3(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = dot3(ab, bp);
    let d4 = dot3(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1e-30);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = dot3(ab, cp);
    let d6 = dot3(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1e-30);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-30);
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc).max(1e-30);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// Closest point on any triangle of `mesh` (and its face index).
pub fn closest_point_on_mesh(mesh: &PolyMesh, p: Vec3) -> Result<(Vec3, usize), String> {
    let mut best: Option<(f64, Vec3, usize)> = None;
    for fi in 0..mesh.faces.len() {
        for tri in mesh.triangulate_face(fi) {
            let (a, b, c) = (
                mesh.verts[tri[0] as usize],
                mesh.verts[tri[1] as usize],
                mesh.verts[tri[2] as usize],
            );
            let q = closest_on_triangle(p, a, b, c);
            let d = (p - q).len_sq();
            if best.is_none() || d < best.unwrap().0 {
                best = Some((d, q, fi));
            }
        }
    }
    best.map(|(_, q, fi)| (q, fi))
        .ok_or_else(|| "[CHECK] closest_point_on_mesh: empty mesh".to_string())
}

fn resample_equal(points: &[Vec3], count: usize) -> Vec<Vec3> {
    let n = count.max(2);
    if points.len() < 2 {
        return points.to_vec();
    }
    let total: f64 = points.windows(2).map(|w| (w[1] - w[0]).len()).sum();
    if total <= 1e-30 {
        return vec![points[0]; n];
    }
    let mut out = Vec::with_capacity(n);
    let mut seg = 0usize;
    let mut acc = 0.0f64;
    for i in 0..n {
        let target = total * i as f64 / (n - 1) as f64;
        while seg + 1 < points.len() {
            let seglen = (points[seg + 1] - points[seg]).len();
            if acc + seglen >= target || seg + 2 >= points.len() {
                break;
            }
            acc += seglen;
            seg += 1;
        }
        let seglen = (points[seg + 1] - points[seg]).len().max(1e-30);
        let t = ((target - acc) / seglen).clamp(0.0, 1.0);
        out.push(points[seg] + (points[seg + 1] - points[seg]) * t);
    }
    out
}

fn arc_positions(points: &[Vec3]) -> Vec<f64> {
    let mut arc = vec![0.0f64; points.len()];
    for i in 1..points.len() {
        arc[i] = arc[i - 1] + (points[i] - points[i - 1]).len();
    }
    arc
}

/// Brush **Add**: appends `count` straight strands around `center`
/// (disc offsets in the plane ⊥ `normal`), deterministic per seed.
pub fn brush_add(
    set: &mut HairCurveSet,
    center: Vec3,
    normal: Vec3,
    count: usize,
    length: f64,
    disc_radius: f64,
    segments: usize,
    seed: u64,
) -> Result<(), String> {
    check_factor("add length", length)?;
    check_factor("add disc radius", disc_radius)?;
    if !normal.is_finite() || normal.len_sq() <= 1e-24 {
        return Err("[CHECK] brush_add: normal must be finite and nonzero".into());
    }
    let n = normal.normalized();
    let (u, v) = orthonormal_frame(n);
    let segs = segments.clamp(2, 32);
    let mut state = seed ^ (set.strands.len() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for _ in 0..count {
        let ang = rand01(&mut state) * std::f64::consts::TAU;
        let rad = disc_radius * rand01(&mut state).sqrt();
        let root = center + (u * ang.cos() + v * ang.sin()) * rad;
        let points: Vec<Vec3> = (0..segs)
            .map(|i| root + n * (length * i as f64 / (segs - 1) as f64))
            .collect();
        let radii = vec![0.01; segs];
        set.strands.push(HairStrand::new(points, radii));
    }
    Ok(())
}

/// Brush **Comb** (local): drags in-radius points along `dir`,
/// weight = falloff × root→tip fraction; roots pinned.
pub fn brush_comb(set: &mut HairCurveSet, center: Vec3, radius: f64, dir: Vec3, strength: f64) -> Result<(), String> {
    check_radius("comb radius", radius)?;
    check_factor("comb strength", strength)?;
    if !dir.is_finite() || dir.len_sq() <= 1e-24 {
        return Err("[CHECK] brush_comb: dir must be finite and nonzero".into());
    }
    for strand in &mut set.strands {
        let n = strand.points.len();
        if n < 2 {
            continue;
        }
        for i in 1..n {
            let f = brush_falloff(strand.points[i], center, radius);
            if f <= 0.0 {
                continue;
            }
            let t = i as f64 / (n - 1) as f64;
            let off = dir * (strength * f * t);
            strand.points[i] += off;
            if i < strand.handles_left.len() { strand.handles_left[i] += off; }
            if i < strand.handles_right.len() { strand.handles_right[i] += off; }
        }
    }
    Ok(())
}

/// Brush **Cut**: truncates strands at the brush sphere boundary
/// (points outside `radius` from center are removed; strands reduced
/// below 2 points are deleted).
pub fn brush_cut(set: &mut HairCurveSet, center: Vec3, radius: f64) -> Result<(), String> {
    check_radius("cut radius", radius)?;
    set.strands.retain_mut(|strand| {
        let mut keep = 0usize;
        for (i, p) in strand.points.iter().enumerate() {
            if (*p - center).len() <= radius {
                keep = i + 1;
            }
        }
        if keep < 2 {
            return false;
        }
        strand.points.truncate(keep);
        strand.handles_left.truncate(keep.min(strand.handles_left.len()));
        strand.handles_right.truncate(keep.min(strand.handles_right.len()));
        strand.selection.truncate(keep.min(strand.selection.len()));
        strand.radii.truncate(keep);
        true
    });
    Ok(())
}

/// Brush **Delete**: removes strands with any point inside the brush.
pub fn brush_delete(set: &mut HairCurveSet, center: Vec3, radius: f64) -> Result<(), String> {
    check_radius("delete radius", radius)?;
    set.strands.retain(|s| s.points.iter().all(|p| (*p - center).len() > radius));
    Ok(())
}

/// Brush **Density**: adjusts strand count with roots inside `radius`
/// toward `target` (adds along `normal`, removes farthest-first).
pub fn brush_density(
    set: &mut HairCurveSet,
    center: Vec3,
    normal: Vec3,
    radius: f64,
    target: usize,
    length: f64,
    seed: u64,
) -> Result<(), String> {
    check_radius("density radius", radius)?;
    check_factor("density length", length)?;
    let inside: Vec<usize> = set
        .strands
        .iter()
        .enumerate()
        .filter(|(_, s)| s.root().is_some_and(|r| (r - center).len() <= radius))
        .map(|(i, _)| i)
        .collect();
    if inside.len() < target {
        let add = target - inside.len();
        brush_add(set, center, normal, add, length, radius * 0.8, 6, seed)?;
    } else if inside.len() > target {
        let mut sorted = inside.clone();
        sorted.sort_by(|&a, &b| {
            let da = (set.strands[a].root().unwrap() - center).len();
            let db = (set.strands[b].root().unwrap() - center).len();
            db.total_cmp(&da)
        });
        let mut remove: std::collections::HashSet<usize> =
            sorted.iter().take(inside.len() - target).copied().collect();
        let mut idx = 0usize;
        set.strands.retain(|_| {
            let hit = remove.remove(&idx);
            idx += 1;
            !hit
        });
    }
    Ok(())
}

/// Brush **Grow/Shrink**: scales in-radius strands about their roots.
pub fn brush_grow_shrink(set: &mut HairCurveSet, center: Vec3, radius: f64, factor: f64) -> Result<(), String> {
    check_radius("grow radius", radius)?;
    check_factor("grow factor", factor)?;
    if factor <= 0.0 {
        return Err(format!("[CHECK] brush_grow_shrink: factor must be > 0 (got {factor})"));
    }
    for strand in &mut set.strands {
        let Some(root) = strand.root() else { continue };
        if (root - center).len() > radius {
            continue;
        }
        transform_strand(strand, &|p: Vec3, _i: usize| root + (p - root) * factor);
    }
    Ok(())
}

/// Brush **Pinch**: pulls in-radius points toward the brush center.
pub fn brush_pinch(set: &mut HairCurveSet, center: Vec3, radius: f64, strength: f64) -> Result<(), String> {
    check_radius("pinch radius", radius)?;
    check_factor("pinch strength", strength)?;
    for strand in &mut set.strands {
        for i in 0..strand.points.len() {
            let f = brush_falloff(strand.points[i], center, radius);
            if f <= 0.0 {
                continue;
            }
            let off = (center - strand.points[i]) * (strength.clamp(0.0, 1.0) * f);
            strand.points[i] += off;
            if i < strand.handles_left.len() { strand.handles_left[i] += off; }
            if i < strand.handles_right.len() { strand.handles_right[i] += off; }
        }
    }
    Ok(())
}

/// Brush **Puff**: pushes points away from their strand axis and
/// thickens radii, weighted by falloff.
pub fn brush_puff(set: &mut HairCurveSet, center: Vec3, radius: f64, strength: f64) -> Result<(), String> {
    check_radius("puff radius", radius)?;
    check_factor("puff strength", strength)?;
    for strand in &mut set.strands {
        let n = strand.points.len();
        if n < 2 {
            continue;
        }
        let (root, tip) = (strand.points[0], strand.points[n - 1]);
        let axis = tip - root;
        let alen2 = axis.len_sq().max(1e-30);
        for i in 0..n {
            let f = brush_falloff(strand.points[i], center, radius);
            if f <= 0.0 {
                continue;
            }
            let t = (dot3(strand.points[i] - root, axis) / alen2).clamp(0.0, 1.0);
            let on_axis = root + axis * t;
            let off = (strand.points[i] - on_axis) * (strength * f)
                + (strand.points[i] - root).normalized() * (0.02 * strength * f * t);
            strand.points[i] += off;
            if i < strand.handles_left.len() { strand.handles_left[i] += off; }
            if i < strand.handles_right.len() { strand.handles_right[i] += off; }
            if i < strand.radii.len() {
                strand.radii[i] *= 1.0 + strength * f * 0.5;
            }
        }
    }
    Ok(())
}

/// Brush **Slide**: translates whole strands (roots slide along the
/// surface toward the brush) by `dir * falloff(root) * strength`.
pub fn brush_slide(set: &mut HairCurveSet, center: Vec3, radius: f64, dir: Vec3, strength: f64) -> Result<(), String> {
    check_radius("slide radius", radius)?;
    check_factor("slide strength", strength)?;
    if !dir.is_finite() || dir.len_sq() <= 1e-24 {
        return Err("[CHECK] brush_slide: dir must be finite and nonzero".into());
    }
    for strand in &mut set.strands {
        let Some(root) = strand.root() else { continue };
        let f = brush_falloff(root, center, radius);
        if f <= 0.0 {
            continue;
        }
        let off = dir * (strength * f);
        transform_strand(strand, &|p: Vec3, _i: usize| p + off);
    }
    Ok(())
}

/// Brush **Smooth** (local): Laplacian relaxation restricted to the brush.
pub fn brush_smooth(set: &mut HairCurveSet, center: Vec3, radius: f64, iterations: usize, strength: f64) -> Result<(), String> {
    check_radius("smooth radius", radius)?;
    check_factor("smooth strength", strength)?;
    let s = strength.clamp(0.0, 1.0);
    for _ in 0..iterations.max(1) {
        for strand in &mut set.strands {
            let prev = strand.points.clone();
            if prev.len() < 3 {
                continue;
            }
            for i in 1..prev.len() - 1 {
                let f = brush_falloff(prev[i], center, radius);
                if f <= 0.0 {
                    continue;
                }
                let off = ((prev[i - 1] + prev[i + 1]) * 0.5 - prev[i]) * s * f;
                strand.points[i] += off;
                if i < strand.handles_left.len() { strand.handles_left[i] += off; }
                if i < strand.handles_right.len() { strand.handles_right[i] += off; }
            }
        }
    }
    Ok(())
}

/// Brush **Snake Hook**: grabs the strand point nearest `center` and
/// pulls its tail (points from the grab index on) along `dir`;
/// other in-radius strands get a half-strength pull.
pub fn brush_snake_hook(set: &mut HairCurveSet, center: Vec3, radius: f64, dir: Vec3, strength: f64) -> Result<(), String> {
    check_radius("snake radius", radius)?;
    check_factor("snake strength", strength)?;
    if !dir.is_finite() || dir.len_sq() <= 1e-24 {
        return Err("[CHECK] brush_snake_hook: dir must be finite and nonzero".into());
    }
    let mut best: Option<(f64, usize, usize)> = None;
    for (si, strand) in set.strands.iter().enumerate() {
        for (pi, p) in strand.points.iter().enumerate() {
            let d = (*p - center).len();
            if d <= radius && best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, si, pi));
            }
        }
    }
    let Some((_, grab_si, grab_pi)) = best else { return Ok(()) };
    for (si, strand) in set.strands.iter_mut().enumerate() {
        for i in 0..strand.points.len() {
            let f = brush_falloff(strand.points[i], center, radius);
            // Grabbed-strand tail moves even outside the falloff radius
            // (weight floor 0.4); other strands stay falloff-limited.
            let pull = if si == grab_si {
                if i >= grab_pi { dir * (strength * (0.4 + 0.6 * f)) } else { Vec3::ZERO }
            } else {
                dir * (strength * f * 0.5)
            };
            if pull.len_sq() <= 1e-30 {
                continue;
            }
            strand.points[i] += pull;
            if i < strand.handles_left.len() { strand.handles_left[i] += pull; }
            if i < strand.handles_right.len() { strand.handles_right[i] += pull; }
        }
    }
    Ok(())
}

/// Brush **Selection Paint**: writes per-point selection weights
/// (`selection = value * falloff`).
pub fn brush_selection_paint(set: &mut HairCurveSet, center: Vec3, radius: f64, value: f64) -> Result<(), String> {
    check_radius("selection radius", radius)?;
    check_factor("selection value", value)?;
    for strand in &mut set.strands {
        if strand.selection.len() != strand.points.len() {
            strand.selection.resize(strand.points.len(), 0.0);
        }
        for i in 0..strand.points.len() {
            strand.selection[i] = value.clamp(0.0, 1.0) * brush_falloff(strand.points[i], center, radius);
        }
    }
    Ok(())
}

/// **Symmetry X**: appends mirrored copies of every strand across x=0.
pub fn mirror_hair_x(set: &mut HairCurveSet) -> Result<(), String> {
    let copies: Vec<HairStrand> = set
        .strands
        .iter()
        .map(|s| {
            let m = |v: Vec3| Vec3::new(-v.x, v.y, v.z);
            HairStrand {
                points: s.points.iter().map(|&p| m(p)).collect(),
                radii: s.radii.clone(),
                handles_left: s.handles_left.iter().map(|&p| m(p)).collect(),
                handles_right: s.handles_right.iter().map(|&p| m(p)).collect(),
                root_face: s.root_face,
                parent_guide: s.parent_guide,
                selection: s.selection.clone(),
            }
        })
        .collect();
    set.strands.extend(copies);
    Ok(())
}

/// Root-direction helper shared by several procedural ops.
fn strand_frame_at(strand: &HairStrand, i: usize) -> (Vec3, Vec3, Vec3) {
    let n = strand.points.len();
    let prev = strand.points[i.saturating_sub(1)];
    let next = strand.points[(i + 1).min(n - 1)];
    let tangent = next - prev;
    let tangent = if tangent.len_sq() > 1e-24 { tangent.normalized() } else { Vec3::Z };
    let (n1, n2) = orthonormal_frame(tangent);
    (tangent, n1, n2)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HairProfileKind {
    /// Flat-ish strands: radii taper hard toward the tip.
    Ribbon,
    /// Round strands: gentle taper.
    Cylinder,
}

/// The 21 procedural hair modifier ops (Blender Curves hair asset stack).
#[derive(Debug, Clone)]
pub enum HairModifierOp {
    Generate { count: usize, length: f64, seed: u64 },
    AttachToSurface,
    DeformOnSurface { displacement: Vec3 },
    Interpolate { params: HairInterpolateParams },
    Duplicate { offset: Vec3, copies: usize },
    Clump { strength: f64, radius: f64 },
    Curl { turns_per_unit: f64, helix_radius: f64 },
    /// Pairwise helical interlacing of adjacent guide/child strands (Blender curve interlace/plait parity).
    Interlace { turns_per_unit: f64 },
    Frizz { amount: f64, seed: u64 },
    Noise { amount: f64, scale: f64, seed: u64 },
    Roll { angle_deg: f64 },
    Rotate { angle_deg: f64 },
    Shrinkwrap,
    Smooth { iterations: usize, strength: f64 },
    Straighten { strength: f64 },
    Trim { max_length: f64 },
    Blend { other: HairCurveSet, factor: f64 },
    Displace { direction: Vec3, amount: f64 },
    Redistribute { points_per_strand: usize },
    RestoreSegmentLength,
    SetProfile { profile: HairProfileKind },
}

/// Names of the 21 procedural ops, in spec order.
pub fn hair_modifier_op_names() -> [&'static str; 21] {
    [
        "Generate", "AttachToSurface", "DeformOnSurface", "Interpolate", "Duplicate",
        "Clump", "Curl", "Interlace", "Frizz", "Noise", "Roll", "Rotate", "Shrinkwrap",
        "Smooth", "Straighten", "Trim", "Blend", "Displace", "Redistribute",
        "RestoreSegmentLength", "SetProfile",
    ]
}

fn require_surface<'a>(surface: Option<&'a PolyMesh>, op: &str) -> Result<&'a PolyMesh, String> {
    surface.ok_or_else(|| format!("[CHECK] hair modifier {op} requires a surface mesh"))
}

/// Applies one procedural hair modifier op. `surface` is required for
/// Generate/AttachToSurface/Shrinkwrap.
pub fn apply_hair_modifier(
    set: &mut HairCurveSet,
    op: &HairModifierOp,
    surface: Option<&PolyMesh>,
) -> Result<(), String> {
    match op {
        HairModifierOp::Generate { count, length, seed } => {
            let mesh = require_surface(surface, "Generate")?;
            check_factor("generate length", *length)?;
            if *length <= 0.0 {
                return Err("[CHECK] hair Generate: length must be > 0".into());
            }
            let samples = distribute_hair_roots(mesh, *count, *seed);
            set.strands.clear();
            for s in samples {
                let segs = 6usize;
                let points: Vec<Vec3> = (0..segs)
                    .map(|i| s.pos + s.normal * (*length * i as f64 / (segs - 1) as f64))
                    .collect();
                set.strands.push(HairStrand::new(points, vec![0.01; segs]));
            }
            Ok(())
        }
        HairModifierOp::AttachToSurface => {
            let mesh = require_surface(surface, "AttachToSurface")?;
            for strand in &mut set.strands {
                let Some(root) = strand.root() else { continue };
                let (q, fi) = closest_point_on_mesh(mesh, root)?;
                let off = q - root;
                transform_strand(strand, &|p: Vec3, _i: usize| p + off);
                strand.root_face = Some(fi);
            }
            Ok(())
        }
        HairModifierOp::DeformOnSurface { displacement } => {
            check_factor("deform displacement", displacement.x)?;
            // Root-weighted deformation: roots follow fully, tips lag (facial deform semantics:
            // the surface under the root moves the whole strand; free tips keep inertia).
            for strand in &mut set.strands {
                let n = strand.points.len();
                if n == 0 {
                    continue;
                }
                for i in 0..n {
                    let w = 1.0 - 0.6 * (i as f64 / (n - 1).max(1) as f64);
                    let off = *displacement * w;
                    strand.points[i] += off;
                    if i < strand.handles_left.len() { strand.handles_left[i] += off; }
                    if i < strand.handles_right.len() { strand.handles_right[i] += off; }
                }
            }
            Ok(())
        }
        HairModifierOp::Interpolate { params } => {
            let children = interpolate_hair_curves(set, params)?;
            set.strands.extend(children.strands);
            Ok(())
        }
        HairModifierOp::Duplicate { offset, copies } => {
            if !offset.is_finite() {
                return Err("[CHECK] hair Duplicate: offset must be finite".into());
            }
            let n_copies = (*copies).max(1).min(8);
            let mut add = Vec::new();
            for _ in 0..n_copies {
                for s in &set.strands {
                    let mut c = s.clone();
                    transform_strand(&mut c, &|p: Vec3, _i: usize| p + *offset);
                    add.push(c);
                }
            }
            set.strands.extend(add);
            Ok(())
        }
        HairModifierOp::Clump { strength, radius } => {
            check_factor("clump strength", *strength)?;
            check_radius("clump radius", *radius)?;
            let s = strength.clamp(0.0, 1.0);
            let roots: Vec<Vec3> = set.strands.iter().map(|x| x.root().unwrap_or(Vec3::ZERO)).collect();
            for (si, strand) in set.strands.iter_mut().enumerate() {
                // Clump target: nearest other root within radius (pairwise).
                let mut best: Option<(f64, Vec3)> = None;
                for (oi, r) in roots.iter().enumerate() {
                    if oi == si {
                        continue;
                    }
                    let d = (*r - roots[si]).len();
                    if d <= *radius && best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, *r));
                    }
                }
                let Some((_, target_root)) = best else { continue };
                // Pair clump center: midpoint of the two roots (both strands
                // converge there instead of swapping positions).
                let clump_root = (roots[si] + target_root) * 0.5;
                let n = strand.points.len();
                for i in 1..n {
                    let t = i as f64 / (n - 1).max(1) as f64;
                    let target = strand.points[i] + (clump_root - roots[si]) * t;
                    let off = (target - strand.points[i]) * s;
                    strand.points[i] += off;
                    if i < strand.handles_left.len() { strand.handles_left[i] += off; }
                    if i < strand.handles_right.len() { strand.handles_right[i] += off; }
                }
            }
            Ok(())
        }
        HairModifierOp::Curl { turns_per_unit, helix_radius } => {
            check_factor("curl turns", *turns_per_unit)?;
            check_factor("curl helix radius", *helix_radius)?;
            for strand in &mut set.strands {
                let arc = arc_positions(&strand.points);
                let snapshot = strand.points.clone();
                for i in 1..snapshot.len() {
                    let (_t, n1, n2) = strand_frame_at(strand, i);
                    let phase = std::f64::consts::TAU * turns_per_unit * arc[i];
                    let frac = arc[i] / arc[arc.len() - 1].max(1e-30);
                    let off = (n1 * phase.cos() + n2 * phase.sin()) * (*helix_radius * frac);
                    strand.points[i] = snapshot[i] + off;
                }
            }
            Ok(())
        }
        HairModifierOp::Interlace { turns_per_unit } => {
            check_factor("interlace turns", *turns_per_unit)?;
            // Rotate consecutive strand *pairs* around their shared axis midline.
            let mut si = 0usize;
            while si + 1 < set.strands.len() {
                let (a_pts, b_pts) = {
                    let a = set.strands[si].points.clone();
                    let b = set.strands[si + 1].points.clone();
                    (a, b)
                };
                let n = a_pts.len().min(b_pts.len());
                if n >= 2 {
                    let arc = arc_positions(&a_pts[..n]);
                    for i in 1..n {
                        let mid = (a_pts[i] + b_pts[i]) * 0.5;
                        let axis = (a_pts[i] - a_pts[i - 1]).normalized();
                        if axis.len_sq() < 1e-24 {
                            continue;
                        }
                        let ang = std::f64::consts::TAU * turns_per_unit * arc[i];
                        let ra = rot_axis(a_pts[i] - mid, axis, ang);
                        let rb = rot_axis(b_pts[i] - mid, axis, ang);
                        set.strands[si].points[i] = mid + ra;
                        set.strands[si + 1].points[i] = mid + rb;
                    }
                }
                si += 2;
            }
            Ok(())
        }
        HairModifierOp::Frizz { amount, seed } => {
            check_factor("frizz amount", *amount)?;
            let mut state = *seed;
            for strand in &mut set.strands {
                for i in 1..strand.points.len() {
                    let off = Vec3::new(
                        rand01(&mut state) * 2.0 - 1.0,
                        rand01(&mut state) * 2.0 - 1.0,
                        rand01(&mut state) * 2.0 - 1.0,
                    ) * (*amount / strand.points.len().max(1) as f64);
                    strand.points[i] += off;
                    if i < strand.handles_left.len() { strand.handles_left[i] += off; }
                    if i < strand.handles_right.len() { strand.handles_right[i] += off; }
                }
            }
            Ok(())
        }
        HairModifierOp::Noise { amount, scale, seed } => {
            check_factor("noise amount", *amount)?;
            check_factor("noise scale", *scale)?;
            // Smooth deterministic field: sin products seeded by strand/arc position.
            for (si, strand) in set.strands.iter_mut().enumerate() {
                let arc = arc_positions(&strand.points);
                for i in 1..strand.points.len() {
                    let x = arc[i] * scale * std::f64::consts::TAU + (si as f64) * 1.7 + *seed as f64;
                    let off = Vec3::new(x.sin(), (x * 1.31).sin(), (x * 0.77).cos()) * *amount;
                    strand.points[i] += off;
                    if i < strand.handles_left.len() { strand.handles_left[i] += off; }
                    if i < strand.handles_right.len() { strand.handles_right[i] += off; }
                }
            }
            Ok(())
        }
        HairModifierOp::Roll { angle_deg } => {
            check_factor("roll angle", *angle_deg)?;
            for strand in &mut set.strands {
                let n = strand.points.len();
                if n < 2 {
                    continue;
                }
                let axis = (strand.points[1] - strand.points[0]).normalized();
                if axis.len_sq() < 1e-24 {
                    continue;
                }
                let root = strand.points[0];
                let snapshot = strand.points.clone();
                for i in 1..n {
                    let t = i as f64 / (n - 1) as f64;
                    let ang = angle_deg.to_radians() * t;
                    strand.points[i] = root + rot_axis(snapshot[i] - root, axis, ang);
                }
            }
            Ok(())
        }
        HairModifierOp::Rotate { angle_deg } => {
            check_factor("rotate angle", *angle_deg)?;
            for strand in &mut set.strands {
                let n = strand.points.len();
                if n < 2 {
                    continue;
                }
                let root = strand.points[0];
                let axis = (strand.points[n - 1] - root).normalized();
                if axis.len_sq() < 1e-24 {
                    continue;
                }
                let snapshot = strand.points.clone();
                for i in 1..n {
                    let t = i as f64 / (n - 1) as f64;
                    let ang = angle_deg.to_radians() * t;
                    strand.points[i] = root + rot_axis(snapshot[i] - root, axis, ang);
                }
            }
            Ok(())
        }
        HairModifierOp::Shrinkwrap => {
            let mesh = require_surface(surface, "Shrinkwrap")?;
            for strand in &mut set.strands {
                for i in 0..strand.points.len() {
                    let (q, _) = closest_point_on_mesh(mesh, strand.points[i])?;
                    strand.points[i] = q;
                }
            }
            Ok(())
        }
        HairModifierOp::Smooth { iterations, strength } => smooth_hair(set, *iterations, *strength),
        HairModifierOp::Straighten { strength } => straighten_hair(set, *strength),
        HairModifierOp::Trim { max_length } => clamp_hair_length(set, *max_length),
        HairModifierOp::Blend { other, factor } => {
            check_factor("blend factor", *factor)?;
            let f = factor.clamp(0.0, 1.0);
            let m = set.strands.len().min(other.strands.len());
            for i in 0..m {
                let a = &mut set.strands[i];
                let b = &other.strands[i];
                let n = a.points.len().min(b.points.len());
                for j in 0..n {
                    a.points[j] = a.points[j].lerp(b.points[j], f);
                    if j < a.handles_left.len() && j < b.handles_left.len() {
                        a.handles_left[j] = a.handles_left[j].lerp(b.handles_left[j], f);
                    }
                    if j < a.handles_right.len() && j < b.handles_right.len() {
                        a.handles_right[j] = a.handles_right[j].lerp(b.handles_right[j], f);
                    }
                }
            }
            Ok(())
        }
        HairModifierOp::Displace { direction, amount } => {
            check_factor("displace amount", *amount)?;
            if !direction.is_finite() || direction.len_sq() <= 1e-24 {
                return Err("[CHECK] hair Displace: direction must be finite and nonzero".into());
            }
            for strand in &mut set.strands {
                for i in 1..strand.points.len() {
                    let p = strand.points[i];
                    let w = (3.0 * p.x + 2.0 * p.y + p.z).sin() * *amount;
                    let off = *direction * w;
                    strand.points[i] += off;
                    if i < strand.handles_left.len() { strand.handles_left[i] += off; }
                    if i < strand.handles_right.len() { strand.handles_right[i] += off; }
                }
            }
            Ok(())
        }
        HairModifierOp::Redistribute { points_per_strand } => {
            let count = (*points_per_strand).clamp(2, 64);
            for strand in &mut set.strands {
                if strand.points.len() < 2 {
                    continue;
                }
                let pts = resample_equal(&strand.points, count);
                strand.points = pts;
                strand.handles_left = strand.points.clone();
                strand.handles_right = strand.points.clone();
                strand.selection.resize(strand.points.len(), 0.0);
                strand.radii.resize(strand.points.len(), *strand.radii.last().unwrap_or(&0.01));
            }
            Ok(())
        }
        HairModifierOp::RestoreSegmentLength => {
            // Equalize segment lengths along the existing polyline (endpoints fixed):
            // resampling at equal arc with the same point count restores uniform segments.
            for strand in &mut set.strands {
                if strand.points.len() < 2 {
                    continue;
                }
                let count = strand.points.len();
                let pts = resample_equal(&strand.points, count);
                strand.points = pts;
                strand.handles_left = strand.points.clone();
                strand.handles_right = strand.points.clone();
            }
            Ok(())
        }
        HairModifierOp::SetProfile { profile } => {
            for strand in &mut set.strands {
                let n = strand.points.len();
                if n == 0 || strand.radii.is_empty() {
                    continue;
                }
                for i in 0..strand.radii.len() {
                    let t = if n > 1 { i as f64 / (n - 1) as f64 } else { 0.0 };
                    let f = match profile {
                        HairProfileKind::Ribbon => 1.0 - 0.75 * t,
                        HairProfileKind::Cylinder => 1.0 - 0.3 * t,
                    };
                    strand.radii[i] *= f;
                }
            }
            Ok(())
        }
    }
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

    #[test]
    fn kmot_sim3_brush_ops() {
        // Add strands in a disc.
        let mut set = HairCurveSet::default();
        brush_add(&mut set, Vec3::ZERO, Vec3::Z, 5, 2.0, 0.1, 4, 7).unwrap();
        assert_eq!(set.strand_count(), 5);
        for s in &set.strands {
            assert_eq!(s.points.len(), 4);
            let r = s.points[0];
            assert!((r.x * r.x + r.y * r.y).sqrt() <= 0.1 + 1e-12);
            assert!((s.arc_length() - 2.0).abs() < 1e-12);
        }
        // Selection paint at the strand midpoint.
        let mut set = HairCurveSet::new(vec![straight_strand()]);
        brush_selection_paint(&mut set, Vec3::new(0.0, 0.0, 1.0), 1.5, 1.0).unwrap();
        assert!(set.strands[0].selection[1] > 0.5, "midpoint selected: {:?}", set.strands[0].selection);
        assert_eq!(set.strands[0].selection[3], 0.0);
        // Pinch pulls the tip toward the center.
        let tip_before = set.strands[0].points[3];
        brush_pinch(&mut set, Vec3::ZERO, 10.0, 0.5).unwrap();
        assert!(set.strands[0].points[3].len() < tip_before.len());
        // Cut keeps only the in-radius prefix.
        let mut set = HairCurveSet::new(vec![straight_strand()]);
        brush_cut(&mut set, Vec3::ZERO, 1.5).unwrap();
        assert_eq!(set.strands[0].points.len(), 2, "cut keeps z=0,1 prefix: {:?}", set.strands[0].points);
        // Delete removes strands touching the brush.
        let mut set = HairCurveSet::new(vec![straight_strand(), {
            let mut s = straight_strand();
            transform_strand(&mut s, &|p: Vec3, _i: usize| p + Vec3::new(10.0, 0.0, 0.0));
            s
        }]);
        brush_delete(&mut set, Vec3::ZERO, 0.5).unwrap();
        assert_eq!(set.strand_count(), 1);
        assert!(set.strands[0].points[0].x > 5.0);
        // Density grows toward target inside the brush.
        let mut set = HairCurveSet::new(vec![straight_strand()]);
        brush_density(&mut set, Vec3::ZERO, Vec3::Z, 1.0, 4, 1.0, 3).unwrap();
        assert_eq!(set.strand_count(), 4);
        // Grow about roots inside the brush.
        let mut set = HairCurveSet::new(vec![straight_strand()]);
        brush_grow_shrink(&mut set, Vec3::ZERO, 1.0, 2.0).unwrap();
        assert!((set.strands[0].arc_length() - 6.0).abs() < 1e-12);
        // Mirror X duplicates with negated x.
        let mut set = HairCurveSet::new(vec![{
            let mut s = straight_strand();
            transform_strand(&mut s, &|p: Vec3, _i: usize| p + Vec3::new(0.7, 0.0, 0.0));
            s
        }]);
        mirror_hair_x(&mut set).unwrap();
        assert_eq!(set.strand_count(), 2);
        assert_eq!(set.strands[1].points[0].x, -0.7);
        // Snake hook pulls the grabbed strand tail along dir.
        let mut set = HairCurveSet::new(vec![straight_strand()]);
        brush_snake_hook(&mut set, Vec3::new(0.0, 0.0, 1.0), 1.2, Vec3::X, 0.6).unwrap();
        assert!(set.strands[0].points[3].x > 0.2, "tail pulled: {:?}", set.strands[0].points[3]);
        assert_eq!(set.strands[0].points[0], Vec3::ZERO, "root before grab index unmoved");
        // Validation errors carry [CHECK].
        assert!(brush_comb(&mut set, Vec3::ZERO, 0.0, Vec3::X, 1.0).unwrap_err().contains("[CHECK]"));
        assert!(brush_pinch(&mut set, Vec3::ZERO, -1.0, 0.5).unwrap_err().contains("[CHECK]"));
    }

    #[test]
    fn kmot_sim3_procedural_ops() {
        assert_eq!(hair_modifier_op_names().len(), 21);
        // Generate on a box scalp.
        let scalp = make_box(4.0, 4.0, 4.0, 1);
        let mut set = HairCurveSet::default();
        apply_hair_modifier(&mut set, &HairModifierOp::Generate { count: 8, length: 0.5, seed: 5 }, Some(&scalp)).unwrap();
        assert_eq!(set.strand_count(), 8);
        for s in &set.strands {
            assert!((s.arc_length() - 0.5).abs() < 1e-9, "generated length {}", s.arc_length());
        }
        // Generate without surface is a [CHECK] error.
        assert!(apply_hair_modifier(&mut set, &HairModifierOp::Generate { count: 1, length: 1.0, seed: 1 }, None)
            .unwrap_err()
            .contains("[CHECK]"));
        // AttachToSurface snaps roots onto the box.
        let mut set = HairCurveSet::new(vec![HairStrand::new(
            vec![Vec3::new(2.3, 0.0, 0.0), Vec3::new(2.3, 0.0, 1.0)],
            vec![0.01; 2],
        )]);
        apply_hair_modifier(&mut set, &HairModifierOp::AttachToSurface, Some(&scalp)).unwrap();
        assert!((set.strands[0].points[0].x - 2.0).abs() < 1e-9, "root attached: {:?}", set.strands[0].points[0]);
        // Clump pulls parallel strands together.
        let mk = |xoff: f64| {
            let mut s = straight_strand();
            transform_strand(&mut s, &|p: Vec3, _i: usize| p + Vec3::new(xoff, 0.0, 0.0));
            s
        };
        let mut set = HairCurveSet::new(vec![mk(0.0), mk(0.2)]);
        let before = (set.strands[0].points[3] - set.strands[1].points[3]).len();
        apply_hair_modifier(&mut set, &HairModifierOp::Clump { strength: 1.0, radius: 1.0 }, None).unwrap();
        let after = (set.strands[0].points[3] - set.strands[1].points[3]).len();
        assert!(after < before * 0.4, "clump must converge tips: {before} -> {after}");
        // Curl deviates a straight strand off-axis.
        let mut set = HairCurveSet::new(vec![straight_strand()]);
        apply_hair_modifier(&mut set, &HairModifierOp::Curl { turns_per_unit: 1.0, helix_radius: 0.2 }, None).unwrap();
        let dev = set.strands[0].points.iter().map(|p| (p.x * p.x + p.y * p.y).sqrt()).fold(0.0f64, f64::max);
        assert!(dev > 0.05, "curl deviation {dev}");
        // Interlace swaps pair offsets after a half turn.
        let mut set = HairCurveSet::new(vec![mk(-0.1), mk(0.1)]);
        apply_hair_modifier(&mut set, &HairModifierOp::Interlace { turns_per_unit: 1.0 / 6.0 }, None).unwrap();
        // Half-turn interlace: the pair swaps sides (a: -0.1 -> +0.1, b: +0.1 -> -0.1).
        assert!(set.strands[0].points[3].x > 0.05, "interlace a tip crossed: {:?}", set.strands[0].points[3]);
        assert!(set.strands[1].points[3].x < -0.05, "interlace b tip crossed: {:?}", set.strands[1].points[3]);
        // Blend midpoint exactness.
        let mut set = HairCurveSet::new(vec![straight_strand()]);
        let mut other_s = straight_strand();
        transform_strand(&mut other_s, &|p: Vec3, _i: usize| p + Vec3::new(2.0, 0.0, 0.0));
        let other = HairCurveSet::new(vec![other_s]);
        apply_hair_modifier(&mut set, &HairModifierOp::Blend { other, factor: 0.5 }, None).unwrap();
        assert_eq!(set.strands[0].points[0].x, 1.0);
        // Redistribute equalizes segment lengths.
        let mut set = HairCurveSet::new(vec![HairStrand::new(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 0.1),
                Vec3::new(0.0, 0.0, 0.2),
                Vec3::new(0.0, 0.0, 2.0),
            ],
            vec![0.01; 4],
        )]);
        apply_hair_modifier(&mut set, &HairModifierOp::Redistribute { points_per_strand: 5 }, None).unwrap();
        let lens: Vec<f64> = set.strands[0].points.windows(2).map(|w| (w[1] - w[0]).len()).collect();
        assert_eq!(lens.len(), 4);
        assert!(lens.iter().all(|l| (*l - 0.5).abs() < 1e-9), "equal segments {lens:?}");
        // Trim + profile.
        let mut set = HairCurveSet::new(vec![straight_strand()]);
        apply_hair_modifier(&mut set, &HairModifierOp::Trim { max_length: 1.5 }, None).unwrap();
        assert!((set.strands[0].arc_length() - 1.5).abs() < 1e-12);
        let mut ribbon = HairCurveSet::new(vec![straight_strand()]);
        apply_hair_modifier(&mut ribbon, &HairModifierOp::SetProfile { profile: HairProfileKind::Ribbon }, None).unwrap();
        let mut cyl = HairCurveSet::new(vec![straight_strand()]);
        apply_hair_modifier(&mut cyl, &HairModifierOp::SetProfile { profile: HairProfileKind::Cylinder }, None).unwrap();
        assert!(ribbon.strands[0].radii[3] < cyl.strands[0].radii[3], "ribbon tip thinner");
        // Frizz determinism.
        let run_frizz = |seed: u64| {
            let mut s = HairCurveSet::new(vec![straight_strand()]);
            apply_hair_modifier(&mut s, &HairModifierOp::Frizz { amount: 0.3, seed }, None).unwrap();
            s
        };
        assert_eq!(run_frizz(9), run_frizz(9));
        assert_ne!(run_frizz(9), run_frizz(10));
        // Shrinkwrap onto the scalp box.
        let mut set = HairCurveSet::new(vec![HairStrand::new(
            vec![Vec3::new(3.0, 0.0, 0.0), Vec3::new(3.0, 0.0, 1.0)],
            vec![0.01; 2],
        )]);
        apply_hair_modifier(&mut set, &HairModifierOp::Shrinkwrap, Some(&scalp)).unwrap();
        assert!((set.strands[0].points[0].x - 2.0).abs() < 1e-9);
        // Restore segment length on uneven strand keeps endpoints.
        let mut set = HairCurveSet::new(vec![HairStrand::new(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 0.1),
                Vec3::new(0.0, 0.0, 2.0),
            ],
            vec![0.01; 3],
        )]);
        apply_hair_modifier(&mut set, &HairModifierOp::RestoreSegmentLength, None).unwrap();
        let l0 = (set.strands[0].points[1] - set.strands[0].points[0]).len();
        let l1 = (set.strands[0].points[2] - set.strands[0].points[1]).len();
        assert!((l0 - l1).abs() < 1e-9 && (l0 - 1.0).abs() < 1e-9, "restored segs {l0} {l1}");
        assert_eq!(set.strands[0].points[0], Vec3::ZERO);
        assert_eq!(set.strands[0].points[2], Vec3::new(0.0, 0.0, 2.0));
    }
}
