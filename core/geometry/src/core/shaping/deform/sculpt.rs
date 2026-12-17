//! Declarative sculpt brushes (\geometry::core::shaping::deform::sculpt\, parity G40 split).

use super::*;

/// Declarative field-based localized sculpting modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SculptMode {
    Inflate,
    Grab,
    Pinch,
    Flatten,
    Crease,
    Smooth,
    ClayStrips,
    Layer,
    ClothFold,
    MultiplaneScrape,
    SnakeHook,
    Thumb,
    Pose,
    SlideRelax,
    DrawSharp,
    Rotate,
    Boundary,
    Fill,
    Draw,
    ElasticDeform,
    Nudge,
    Mask,
    FaceSets,
    Clay,
    ClayThumb,
    TopologyRake,
    DrawVectorDisplacement,
    EnhanceDetails,
    MultiresDisplacementEraser,
    MultiresDisplacementSmear,
    SceneProject,
    SmoothMask,
    SurfaceSmooth,
    TopologySlide,
    // GEO-05 additions (Blender brush types not previously present):
    Blur,
    Blob,
    Plane,
    Smear,
    Scrape,
    Trim,
    Simplify,
    Paint,
    Cloth,
}

pub(super) fn compute_area_weighted_vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; mesh.verts.len()];
    for fi in 0..mesh.faces.len() {
        let n = mesh.face_normal(fi);
        let a = mesh.face_area(fi).max(1e-12);
        let wn = n * a;
        for &vi in &mesh.faces[fi].verts {
            if vi < normals.len() {
                normals[vi] = normals[vi] + wn;
            }
        }
    }
    for n in &mut normals {
        *n = n.normalized();
    }
    normals
}

#[inline]
fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor() as i32 % 6;
    let f = h - h.floor();
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

fn wendland_c2_falloff(dist: f64, radius: f64) -> f64 {
    let u = (dist / radius).clamp(0.0, 1.0);
    let om = 1.0 - u;
    om * om * om * om * (4.0 * u + 1.0)
}

/// Brush falloff curve family (kernel parity K5 / D14; Blender's editable
/// falloff presets evaluated from normalized distance `d / radius`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptFalloff {
    /// Wendland C2 `(1-u)^4 (4u+1)` — historical Aetheria default.
    #[default]
    WendlandC2,
    /// Blender Smooth (`1 - (3u^2 - 2u^3)`).
    Smooth,
    /// Smoothstep alias (`1 - (3u^2 - 2u^3)`).
    Smoothstep,
    /// Blender Smoother (`1 - u^3 (10 - 15u + 6u^2)`).
    Smoother,
    /// Blender Root (`1 - sqrt(u)`).
    Root,
    /// Quadratic `(1-u)^2`.
    Quadratic,
    /// Blender Sharp (`(1-u)^2`).
    Sharp,
    /// Blender Pow4 (`(1-u)^4`).
    Pow4,
    /// Blender Inverse Square (`1 / (1 + 4u^2)` zeroed smoothly at `u=1`).
    InvSquare,
    /// Linear `1-u`.
    Linear,
    /// Sphere `sqrt(1-u^2)`.
    Sphere,
    /// Cosine `(1 + cos(pi u)) / 2`.
    Cosine,
    /// Constant `1` inside the radius.
    Constant,
    /// Custom curve preset (currently smooth-cubic fallback).
    Custom,
}

impl SculptFalloff {
    pub fn evaluate(self, dist: f64, radius: f64) -> f64 {
        if !(radius > 0.0) {
            return 0.0;
        }
        let u = (dist / radius).clamp(0.0, 1.0);
        match self {
            SculptFalloff::WendlandC2 => wendland_c2_falloff(dist, radius),
            SculptFalloff::Smooth | SculptFalloff::Smoothstep | SculptFalloff::Custom => {
                1.0 - u * u * (3.0 - 2.0 * u)
            }
            SculptFalloff::Smoother => 1.0 - u * u * u * (10.0 - 15.0 * u + 6.0 * u * u),
            SculptFalloff::Root => 1.0 - u.sqrt(),
            SculptFalloff::Quadratic | SculptFalloff::Sharp => {
                let om = 1.0 - u;
                om * om
            }
            SculptFalloff::Pow4 => {
                let om = 1.0 - u;
                let om2 = om * om;
                om2 * om2
            }
            SculptFalloff::InvSquare => {
                let raw = 1.0 / (1.0 + 4.0 * u * u);
                ((raw - 0.2) / 0.8).clamp(0.0, 1.0)
            }
            SculptFalloff::Linear => 1.0 - u,
            SculptFalloff::Sphere => (1.0 - u * u).max(0.0).sqrt(),
            SculptFalloff::Cosine => 0.5 * (1.0 + (std::f64::consts::PI * u).cos()),
            SculptFalloff::Constant => 1.0,
        }
    }

    /// Evaluates the falloff with Blender's brush `hardness` plateau in `[0, 1)`.
    pub fn evaluate_hardness(self, dist: f64, radius: f64, hardness: f64) -> f64 {
        if !(radius > 0.0) {
            return 0.0;
        }
        let h = hardness.clamp(0.0, 0.9999);
        if h <= 1e-6 || matches!(self, SculptFalloff::Constant) {
            return self.evaluate(dist, radius);
        }
        let u = (dist / radius).clamp(0.0, 1.0);
        let u_eff = ((u - h) / (1.0 - h)).clamp(0.0, 1.0);
        self.evaluate(u_eff, 1.0)
    }
}

/// Extra sculpt evaluation parameters (kernel parity K5): falloff family plus
/// automask restrictions (mask layer, face-set restriction, and cavity
/// automask), applied as a per-vertex displacement weight in `[0, 1]` after
/// the brush displacement.
/// Boundary-brush deformation family (kernel parity K11; Blender
/// `BRUSH_BOUNDARY_DEFORM_*` in `sculpt_boundary.cc`): `Bend` (default),
/// `Expand` (slide toward the boundary), `Twist`, `Inflate`, `Grab`, and
/// `Smooth`. Selected via [`SculptParams::boundary_deform`]; the
/// `Boundary` sculpt mode dispatches on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptBoundaryDeform {
    /// Rotate assigned verts around their boundary pivot.
    #[default]
    Bend,
    /// Slide assigned verts toward their boundary vertex.
    Expand,
    /// Rotate assigned verts around the boundary-centroid axis.
    Twist,
    /// Displace assigned verts along their vertex normals.
    Inflate,
    /// Displace assigned verts along the stroke direction.
    Grab,
    /// Pull assigned verts toward the average of their neighbours.
    Smooth,
}

/// Elastic-deform Kelvinlet family (kernel parity K11; Blender
/// `BRUSH_ELASTIC_DEFORM_*` in `elastic_deform.cc` / `kelvinlet.cc`):
/// `Grab` (default), `GrabBiscale`, `GrabTriscale`, `Scale`, `Twist`.
/// Selected via [`SculptParams::elastic_deform`]; the `ElasticDeform`
/// sculpt mode dispatches on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptElasticDeform {
    /// Single-scale Kelvinlet grab (formula 6).
    #[default]
    Grab,
    /// Two-scale Kelvinlet grab (formula 6 at rs and 2*rs).
    GrabBiscale,
    /// Three-scale Kelvinlet grab (formula 6 at rs, 2*rs, 4*rs).
    GrabTriscale,
    /// Radial Kelvinlet scale (formula 16, RK4-integrated).
    Scale,
    /// Tangential Kelvinlet twist (formula 15, RK4-integrated).
    Twist,
}

/// Trim boolean mode (`SculptMode::Trim`, Blender `sculpt_trim.cc`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptTrimMode {
    #[default]
    Difference,
    Union,
    Join,
}

/// Cloth brush deformation type (`SculptMode::Cloth` / `SculptMode::ClothFold`;
/// Blender `BrushClothDeformType` in `DNA_brush_enums.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptClothDeform {
    /// Sinusoidal pleat fold (historical `ClothFold` default).
    #[default]
    Pleat,
    Drag,
    Push,
    PinchPoint,
    PinchPerpendicular,
    Inflate,
    Grab,
    Expand,
    SnakeHook,
}

/// Pose-brush origin calculation mode (`SculptMode::Pose`, Blender
/// `DNA_brush_enums.h` `eBrushPoseOriginType`, D21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptPoseOrigin {
    #[default]
    Topology,
    FaceSets,
    FaceSetsFk,
}

/// Blender 11-flag automasking bitset equivalent (`eAutomasking_flag`, D16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SculptAutomaskFlags {
    pub topology: bool,
    pub face_sets: bool,
    pub boundary_edges: bool,
    pub boundary_face_sets: bool,
    pub cavity: bool,
    pub cavity_inverted: bool,
    pub cavity_use_curve: bool,
    pub view_normal: bool,
    pub view_occlusion: bool,
    pub start_normal: bool,
    pub area_normal: bool,
}

/// Pose-brush deformation mode (`SculptMode::Pose`, Blender `sculpt_pose.cc`):
/// `RotateTwist` (default, rotational IK/FK chain), `ScaleTranslate` (uniform
/// scale/translate along limb), or `SquashStretch` (volume-preserving squash).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptPoseMode {
    #[default]
    RotateTwist,
    ScaleTranslate,
    SquashStretch,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SculptParams<'a> {
    pub falloff: SculptFalloff,
    /// Per-vertex mask in `[0, 1]` (1 = fully protected), aligned with the
    /// (possibly subdivided) mesh evaluated by the brush.
    pub mask: Option<&'a [f32]>,
    /// Restrict sculpting to the connected face component (shared edges)
    /// containing the face nearest this seed point (Aetheria FaceSets mode
    /// semantics); vertices outside the component get weight 0.
    pub restrict_seed: Option<Vec3>,
    /// Cavity automask factor in `[0, 1]`: when `> 0`, suppresses sculpting in
    /// concave crevices (or suppresses ridges when `cavity_invert` is true).
    pub cavity_automask: f64,
    /// Invert cavity automask so strokes target concave crevices instead of
    /// convex peaks/ridges.
    pub cavity_invert: bool,
    /// Boundary-brush deformation family (`SculptMode::Boundary` only;
    /// default `Bend`, Blender's default).
    pub boundary_deform: SculptBoundaryDeform,
    /// Elastic-deform Kelvinlet family (`SculptMode::ElasticDeform`
    /// only; default `Grab`, Blender's default).
    pub elastic_deform: SculptElasticDeform,
    /// Pose-brush deformation family (`SculptMode::Pose` only; default
    /// `RotateTwist`).
    pub pose_mode: SculptPoseMode,
    /// Optional 3D target point for target-driven CCD IKChain posing
    /// (`SculptMode::Pose`, Blender `sculpt_pose.cc`); when `None`, falls
    /// back to forward angle distribution driven by `strength`.
    pub pose_target: Option<Vec3>,
    /// Optional scene obstacle mesh for `SculptMode::SceneProject` raycasting
    /// along the brush/view direction (Blender `sculpt_scene_project`).
    pub project_target: Option<&'a PolyMesh>,
    /// Optional per-vertex local-tangent-space vector displacement `[tangent,
    /// bitangent, normal]` for `SculptMode::DrawVectorDisplacement` (Blender
    /// VDM brush); aligned with the evaluated mesh vertices.
    pub vector_displacement: Option<&'a [Vec3]>,
    /// Optional un-displaced multires base cage positions aligned with the
    /// evaluated mesh vertices (`MultiresDisplacementEraser` /
    /// `MultiresDisplacementSmear`).
    pub base_positions: Option<&'a [Vec3]>,
    /// Topological automask (Blender `automasking_topology`): restrict sculpting
    /// inside the brush sphere to the topological connected component containing
    /// the vertex nearest `center` (protects nearby separate islands/sheets).
    pub topology_automask: bool,
    /// Optional view normal (`+Z` camera look vector in object space) used by
    /// `view_normal_automask` (Blender `automasking_view_normal`).
    pub view_normal: Option<Vec3>,
    /// View-normal automask strength in `[0, 1]`: suppresses sculpting on
    /// vertices facing away from `view_normal`.
    pub view_normal_automask: f64,
    /// Custom bevel angle in degrees for `SculptMode::MultiplaneScrape`
    /// (`<= 0` uses default ~26.7° / `0.45` sine tilt).
    pub scrape_angle_deg: f64,
    /// Crease-brush pinch factor in `[0, 1]` (Blender
    /// `crease_pinch_factor`, default 0.5; audit D24). `0` selects
    /// the Blender default 0.5, following the scrape_angle_deg
    /// sentinel convention above. Previously hardcoded to 0.40.
    pub crease_pinch_factor: f64,
    /// Optional persistent stroke-base vertex positions for `Layer` / `Clay`
    /// height clamping across consecutive dabs (auto-populated by `SculptSession`
    /// and `deform_sculpt_stroke`).
    pub rest_verts: Option<&'a [Vec3]>,
    /// Optional persistent stroke-base vertex normals aligned with `rest_verts`.
    pub rest_normals: Option<&'a [Vec3]>,
    /// Boolean trim mode (`SculptMode::Trim`, Blender `sculpt_trim.cc`).
    pub trim_mode: SculptTrimMode,
    /// Optional cutter depth along trim plane normal (`<= 0` auto-fits AABB).
    pub trim_depth: f64,
    /// Brush RGBA color for `SculptMode::Paint` (defaults to `[1.0, 0.0, 0.0, 1.0]`).
    pub brush_color: Option<[f32; 4]>,
    /// Run `Blur` / `Smear` in the vertex-color domain instead of geometry.
    pub color_domain: bool,
    /// Cloth brush deformation type (`SculptMode::Cloth` / `SculptMode::ClothFold`).
    pub cloth_deform: SculptClothDeform,
    /// Cloth solver iterations per dab (`0` uses default 16).
    pub cloth_sim_steps: usize,
    /// Velocity damping in `[0, 1]` across cloth stroke steps.
    pub cloth_damping: f64,
    /// Pin mesh boundary edges during cloth brush simulation.
    pub cloth_pin_boundary: bool,
    /// Asymmetric plane height limit above center (`> 0`, D15).
    pub plane_height: f64,
    /// Asymmetric plane depth limit below center (`> 0`, D15).
    pub plane_depth: f64,
    /// Full 11-flag Blender automasking toggles (D16).
    pub automask_flags: SculptAutomaskFlags,
    /// Cavity blur propagation passes (D16; `0` = single unblurred pass).
    pub cavity_blur_steps: usize,
    /// Explicit start normal for `automask_flags.start_normal` (D16).
    pub automask_start_normal: Option<Vec3>,
    /// Cosine limit for `automask_flags.area_normal` (`0.0` defaults to `0.5`, D16).
    pub automask_area_normal_limit: f64,
    /// Brush sign multiplier (`< 0` inverts brush direction, D17).
    pub direction: f64,
    /// Brush falloff plateau hardness in `[0, 1)` (D17).
    pub hardness: f64,
    /// Only sculpt vertices facing `view_normal` / stroke normal (`dot > 0`, D17).
    pub frontface_only: bool,
    /// X / Y / Z axis symmetry mirror toggles (D17).
    pub symmetry: [bool; 3],
    /// Post-dab tangential autosmooth factor in `[0, 1]` (D17).
    pub autosmooth: f64,
    /// Gravity pull factor added per dab along `gravity_dir` (default `-Z`, D17).
    pub gravity: f64,
    /// Optional gravity direction (defaults to `-Z` when `None`, D17).
    pub gravity_dir: Option<Vec3>,
    /// Explicit detail edge size threshold for `SculptMode::Simplify` (`<= 0` uses radius ratio, D20).
    pub simplify_detail_size: f64,
    /// Origin chain calculation mode for `SculptMode::Pose` (D21).
    pub pose_origin: SculptPoseOrigin,
}

/// Vertex adjacency (unique neighbors via shared face edges) for sculpt
/// modes. Audit BD-N10: duplicates are removed so neighbor averages are
/// not weighted by incident-face multiplicity.
pub(super) fn sculpt_adjacency(mesh: &PolyMesh) -> Vec<Vec<usize>> {
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a < adjacency.len() && b < adjacency.len() && a != b {
                adjacency[a].push(b);
                adjacency[b].push(a);
            }
        }
    }
    for nbrs in &mut adjacency {
        nbrs.sort_unstable();
        nbrs.dedup();
    }
    adjacency
}

pub(super) fn orthogonal_tangent(n: Vec3, hint: Vec3) -> Vec3 {
    let proj = hint - n * hint.dot(n);
    if proj.len_sq() > 1e-10 {
        proj.normalized()
    } else {
        let h = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
        let alt = h - n * h.dot(n);
        if alt.len_sq() > 1e-12 {
            alt.normalized()
        } else {
            Vec3::Z.cross(n).normalized()
        }
    }
}

#[inline]
pub(super) fn plane_within_bounds(signed_dist: f64, params: &SculptParams<'_>) -> bool {
    if params.plane_height > 0.0 && signed_dist > params.plane_height {
        return false;
    }
    if params.plane_depth > 0.0 && signed_dist < -params.plane_depth {
        return false;
    }
    true
}

pub(super) fn symmetry_mirror_passes(sym: [bool; 3]) -> Vec<[f64; 3]> {
    let xs: &[f64] = if sym[0] { &[1.0, -1.0] } else { &[1.0] };
    let ys: &[f64] = if sym[1] { &[1.0, -1.0] } else { &[1.0] };
    let zs: &[f64] = if sym[2] { &[1.0, -1.0] } else { &[1.0] };
    let mut out = Vec::with_capacity(xs.len() * ys.len() * zs.len());
    for &x in xs {
        for &y in ys {
            for &z in zs {
                out.push([x, y, z]);
            }
        }
    }
    out
}

#[inline]
pub(super) fn mirror_vec(v: Vec3, s: [f64; 3]) -> Vec3 {
    Vec3::new(v.x * s[0], v.y * s[1], v.z * s[2])
}

pub(super) fn compute_cavity_factors_field(
    verts: &[Vec3],
    normals: &[Vec3],
    adjacency: &[Vec<usize>],
    blur_steps: usize,
    invert: bool,
    use_curve: bool,
    blender_scale: bool,
) -> Vec<f64> {
    let nv = verts.len();
    let gain = if blender_scale { 50.0 } else { 2.0 };
    let mut vals = vec![1.0f64; nv];
    for i in 0..nv {
        if adjacency[i].is_empty() {
            continue;
        }
        let mut lap = Vec3::ZERO;
        let mut edge_sum = 0.0;
        let n = adjacency[i].len() as f64;
        for &nb in &adjacency[i] {
            let d = verts[nb] - verts[i];
            lap += d;
            edge_sum += d.len();
        }
        lap = lap * (1.0 / n);
        let avg_elen = (edge_sum / n).max(1e-9);
        let concavity = (lap.dot(normals[i]) / avg_elen).clamp(-1.0, 1.0);
        let f_raw = 0.5 - 0.5 * (concavity * gain).clamp(-1.0, 1.0);
        let f = if invert { 1.0 - f_raw } else { f_raw };
        vals[i] = if use_curve {
            let t = f.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        } else {
            f
        };
    }
    for _ in 0..blur_steps.min(16) {
        let prev = vals.clone();
        for i in 0..nv {
            if adjacency[i].is_empty() {
                continue;
            }
            let sum: f64 = adjacency[i].iter().map(|&nb| prev[nb]).sum();
            vals[i] = 0.5 * prev[i] + 0.5 * (sum / adjacency[i].len() as f64);
        }
    }
    vals
}

pub(super) fn compute_sculpt_automask_weights(
    base: &PolyMesh,
    mode: SculptMode,
    center: Vec3,
    radius: f64,
    dir: Vec3,
    params: &SculptParams<'_>,
    topology_preserved: bool,
    active_mask: Option<&[f32]>,
) -> Vec<f64> {
    let nv = base.verts.len();
    let mut weights = vec![1.0f64; nv];
    if let Some(mask) = active_mask {
        for (i, &m) in mask.iter().enumerate() {
            weights[i] *= 1.0 - (m as f64).clamp(0.0, 1.0);
        }
    }
    let flags = &params.automask_flags;
    let use_cavity = params.cavity_automask > 0.0 || flags.cavity;
    let use_topo = params.topology_automask || flags.topology;
    let needs_normals = use_cavity
        || flags.view_normal
        || (params.view_normal.is_some() && params.view_normal_automask > 0.0)
        || params.frontface_only
        || flags.start_normal
        || flags.area_normal;
    let normals_opt = if needs_normals {
        Some(compute_area_weighted_vertex_normals(base))
    } else {
        None
    };
    let adj_opt = if use_cavity || use_topo {
        Some(sculpt_adjacency(base))
    } else {
        None
    };
    if let (Some(normals), Some(adjacency)) = (&normals_opt, &adj_opt) {
        if use_cavity && topology_preserved {
            let cavity_s = if params.cavity_automask > 0.0 {
                params.cavity_automask.clamp(0.0, 1.0)
            } else {
                1.0
            };
            let invert = params.cavity_invert || flags.cavity_inverted;
            let field = compute_cavity_factors_field(
                &base.verts,
                normals,
                adjacency,
                params.cavity_blur_steps,
                invert,
                flags.cavity_use_curve,
                params.cavity_automask == 0.0 && flags.cavity,
            );
            for (i, w) in weights.iter_mut().enumerate() {
                *w *= 1.0 - cavity_s * (1.0 - field[i]);
            }
        }
    }
    if let Some(normals) = &normals_opt {
        let view_s = if params.view_normal.is_some() && params.view_normal_automask > 0.0 {
            params.view_normal_automask.clamp(0.0, 1.0)
        } else if flags.view_normal {
            1.0
        } else {
            0.0
        };
        let eff_view = params.view_normal.or_else(|| {
            if dir.len_sq() > 1e-12 {
                Some(dir.normalized())
            } else {
                None
            }
        });
        if view_s > 0.0 && eff_view.is_some() {
            for (i, w) in weights.iter_mut().enumerate() {
                *w *= compute_view_normal_weight(normals[i], eff_view, view_s);
            }
        }
        if params.frontface_only {
            let query_r = if mode == SculptMode::SnakeHook {
                radius * 1.5
            } else {
                radius
            };
            let affected = sculpt_affected_indices(&base.verts, center, query_r);
            let front_ref = params
                .view_normal
                .filter(|v| v.len_sq() > 1e-12)
                .map(|v| v.normalized())
                .unwrap_or_else(|| {
                    sculpt_avg_normal(&base.verts, normals, &affected, center, radius, params.falloff)
                });
            for (i, w) in weights.iter_mut().enumerate() {
                if normals[i].dot(front_ref) <= 0.0 {
                    *w = 0.0;
                }
            }
        }
        if flags.start_normal || flags.area_normal {
            let query_r = if mode == SculptMode::SnakeHook {
                radius * 1.5
            } else {
                radius
            };
            let affected = sculpt_affected_indices(&base.verts, center, query_r);
            let area_n = sculpt_avg_normal(
                &base.verts,
                normals,
                &affected,
                center,
                radius,
                params.falloff,
            );
            if flags.start_normal {
                let sn = params
                    .automask_start_normal
                    .filter(|n| n.len_sq() > 1e-12)
                    .map(|n| n.normalized())
                    .unwrap_or(area_n);
                for (i, w) in weights.iter_mut().enumerate() {
                    let dot = normals[i].dot(sn);
                    *w *= dot.clamp(0.0, 1.0);
                }
            }
            if flags.area_normal {
                let lim = if params.automask_area_normal_limit > 0.0 {
                    params.automask_area_normal_limit.clamp(0.05, 1.0)
                } else {
                    0.5
                };
                for (i, w) in weights.iter_mut().enumerate() {
                    let dot = normals[i].dot(area_n);
                    let f = ((dot - (1.0 - lim * 2.0)) / (lim * 2.0)).clamp(0.0, 1.0);
                    *w *= f;
                }
            }
        }
    }
    if flags.view_occlusion {
        if let Some(vn) = params
            .view_normal
            .filter(|v| v.len_sq() > 1e-12)
            .map(|v| v.normalized())
        {
            for (i, w) in weights.iter_mut().enumerate() {
                if *w > 0.0 && (base.verts[i] - center).len() <= radius * 1.5 {
                    let origin = base.verts[i] + vn * 1e-4;
                    if let Some((dist, _)) = sculpt_ray_hit_mesh(base, origin, vn) {
                        if dist > 1e-4 {
                            *w = 0.0;
                        }
                    }
                }
            }
        }
    }
    if use_topo {
        if let Some(adjacency) = &adj_opt {
            let query_r = if mode == SculptMode::SnakeHook {
                radius * 1.5
            } else {
                radius
            };
            let affected = sculpt_affected_indices(&base.verts, center, query_r);
            let allowed = compute_topology_automask_set(&base.verts, adjacency, &affected, center);
            for (i, w) in weights.iter_mut().enumerate() {
                if !allowed[i] {
                    *w = 0.0;
                }
            }
        }
    }
    if flags.boundary_edges || flags.boundary_face_sets || flags.face_sets {
        let mut edge_faces: std::collections::BTreeMap<(usize, usize), usize> =
            std::collections::BTreeMap::new();
        let mut vert_sets: Vec<std::collections::BTreeSet<u32>> =
            vec![std::collections::BTreeSet::new(); nv];
        let mut best_fi = 0usize;
        let mut best_d = f64::INFINITY;
        for (fi, face) in base.faces.iter().enumerate() {
            let m = face.verts.len();
            let centroid = face
                .verts
                .iter()
                .map(|&vi| base.verts[vi])
                .fold(Vec3::ZERO, |acc, p| acc + p)
                * (1.0 / m.max(1) as f64);
            let d = (centroid - center).len();
            if d < best_d {
                best_d = d;
                best_fi = fi;
            }
            for k in 0..m {
                let (a, b) = (face.verts[k], face.verts[(k + 1) % m]);
                if a < nv && b < nv {
                    vert_sets[a].insert(face.face_set);
                    let key = if a < b { (a, b) } else { (b, a) };
                    *edge_faces.entry(key).or_insert(0) += 1;
                }
            }
        }
        if flags.boundary_edges {
            for (&(a, b), &cnt) in &edge_faces {
                if cnt < 2 {
                    weights[a] = 0.0;
                    weights[b] = 0.0;
                }
            }
        }
        if flags.boundary_face_sets {
            for (i, sets) in vert_sets.iter().enumerate() {
                if sets.len() > 1 {
                    weights[i] = 0.0;
                }
            }
        }
        if flags.face_sets && !base.faces.is_empty() {
            let fs_ids = super::face_sets::face_set_ids(base);
            let seed_fs = fs_ids[best_fi];
            let mut in_fs = vec![false; nv];
            for (fi, face) in base.faces.iter().enumerate() {
                if fs_ids[fi] == seed_fs {
                    for &vi in &face.verts {
                        if vi < nv {
                            in_fs[vi] = true;
                        }
                    }
                }
            }
            for (i, w) in weights.iter_mut().enumerate() {
                if !in_fs[i] {
                    *w = 0.0;
                }
            }
        }
    }
    if let Some(seed) = params.restrict_seed {
        let mut seed_face = 0usize;
        let mut best = f64::INFINITY;
        for (fi, face) in base.faces.iter().enumerate() {
            let centroid = face
                .verts
                .iter()
                .map(|&vi| base.verts[vi])
                .fold(Vec3::ZERO, |acc, p| acc + p)
                * (1.0 / face.verts.len().max(1) as f64);
            let d = (centroid - seed).len();
            if d < best {
                best = d;
                seed_face = fi;
            }
        }
        let mut edge_faces: std::collections::BTreeMap<(usize, usize), Vec<usize>> =
            std::collections::BTreeMap::new();
        for (fi, face) in base.faces.iter().enumerate() {
            let m = face.verts.len();
            for i in 0..m {
                let (a, b) = (face.verts[i], face.verts[(i + 1) % m]);
                let key = if a < b { (a, b) } else { (b, a) };
                edge_faces.entry(key).or_default().push(fi);
            }
        }
        let mut component: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
        let mut stack = vec![seed_face];
        component.insert(seed_face);
        while let Some(fi) = stack.pop() {
            let face = &base.faces[fi];
            let m = face.verts.len();
            for i in 0..m {
                let (a, b) = (face.verts[i], face.verts[(i + 1) % m]);
                let key = if a < b { (a, b) } else { (b, a) };
                if let Some(neighbors) = edge_faces.get(&key) {
                    for &nb in neighbors {
                        if component.insert(nb) {
                            stack.push(nb);
                        }
                    }
                }
            }
        }
        let mut in_component = vec![false; nv];
        for &fi in &component {
            for &v in &base.faces[fi].verts {
                if v < in_component.len() {
                    in_component[v] = true;
                }
            }
        }
        for (i, w) in weights.iter_mut().enumerate() {
            if !in_component[i] {
                *w = 0.0;
            }
        }
    }
    weights
}

/// Per-vertex cavity automask weight in `[0, 1]` (Blender `automasking_cavity`):
/// measures signed normal projection of the neighbor-average Laplacian (`> 0` in
/// concave valleys, `< 0` on convex ridges), protecting crevices by default or
/// targeting them when `invert` is true.
pub(super) fn compute_cavity_weight(
    verts: &[Vec3],
    normals: &[Vec3],
    adjacency: &[Vec<usize>],
    i: usize,
    cavity_automask: f64,
    invert: bool,
) -> f64 {
    let strength = cavity_automask.clamp(0.0, 1.0);
    if strength <= 0.0 || adjacency[i].is_empty() {
        return 1.0;
    }
    let mut lap = Vec3::ZERO;
    let mut edge_sum = 0.0;
    let n = adjacency[i].len() as f64;
    for &nb in &adjacency[i] {
        let d = verts[nb] - verts[i];
        lap += d;
        edge_sum += d.len();
    }
    lap = lap * (1.0 / n);
    let avg_elen = (edge_sum / n).max(1e-9);
    let concavity = (lap.dot(normals[i]) / avg_elen).clamp(-1.0, 1.0);
    let f_raw = 0.5 - 0.5 * (concavity * 2.0).clamp(-1.0, 1.0);
    let f = if invert { 1.0 - f_raw } else { f_raw };
    1.0 - strength * (1.0 - f)
}

#[inline]
pub(super) fn compute_view_normal_weight(
    vert_normal: Vec3,
    view_normal: Option<Vec3>,
    strength: f64,
) -> f64 {
    let s = strength.clamp(0.0, 1.0);
    if s <= 0.0 {
        return 1.0;
    }
    let Some(vn) = view_normal else {
        return 1.0;
    };
    if vn.len_sq() <= 1e-12 {
        return 1.0;
    }
    let dot = vert_normal.dot(vn.normalized());
    let f = (dot * 2.0 + 0.5).clamp(0.0, 1.0);
    1.0 - s * (1.0 - f)
}

pub(super) fn compute_topology_automask_set(
    verts: &[Vec3],
    adjacency: &[Vec<usize>],
    affected: &[usize],
    center: Vec3,
) -> Vec<bool> {
    let mut allowed = vec![false; verts.len()];
    if affected.is_empty() {
        return allowed;
    }
    let mut in_aff = vec![false; verts.len()];
    let mut seed = affected[0];
    let mut best_d2 = f64::INFINITY;
    for &vi in affected {
        in_aff[vi] = true;
        let d2 = (verts[vi] - center).len_sq();
        if d2 < best_d2 {
            best_d2 = d2;
            seed = vi;
        }
    }
    let mut stack = vec![seed];
    allowed[seed] = true;
    while let Some(u) = stack.pop() {
        if u < adjacency.len() {
            for &nb in &adjacency[u] {
                if nb < in_aff.len() && in_aff[nb] && !allowed[nb] {
                    allowed[nb] = true;
                    stack.push(nb);
                }
            }
        }
    }
    allowed
}

/// Uniform-grid lookup of vertices affected by a sculpt brush (kernel parity
/// §9): indices of all vertices with `(v - center).len() < radius` — the exact
/// predicate the brush loops use — found via a dense counting-sort cell grid
/// (cell size = `radius`) instead of a whole-mesh distance scan. The grid is a
/// superset filter (one-cell margin) followed by the exact predicate, so the
/// result set is identical to brute force; for small meshes or non-finite
/// inputs it falls back to that brute-force filter directly.
pub(super) fn sculpt_affected_indices(verts: &[Vec3], center: Vec3, radius: f64) -> Vec<usize> {
    let brute_force = |verts: &[Vec3]| -> Vec<usize> {
        (0..verts.len())
            .filter(|&i| (verts[i] - center).len() < radius)
            .collect()
    };
    if verts.len() < 4096 || !center.is_finite() || !(radius > 0.0) || !radius.is_finite() {
        return brute_force(verts);
    }
    let cell = radius;
    let (mut mn, mut mx) = (Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY), Vec3::ZERO - Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY));
    for &v in verts {
        if !v.is_finite() {
            return brute_force(verts);
        }
        mn.x = mn.x.min(v.x);
        mn.y = mn.y.min(v.y);
        mn.z = mn.z.min(v.z);
        mx.x = mx.x.max(v.x);
        mx.y = mx.y.max(v.y);
        mx.z = mx.z.max(v.z);
    }
    let dims = [
        ((mx.x - mn.x) / cell).floor() as usize + 1,
        ((mx.y - mn.y) / cell).floor() as usize + 1,
        ((mx.z - mn.z) / cell).floor() as usize + 1,
    ];
    let total_cells = dims[0].checked_mul(dims[1]).and_then(|n| n.checked_mul(dims[2]));
    let Some(total_cells) = total_cells else {
        return brute_force(verts);
    };
    if total_cells > verts.len().saturating_mul(8).max(1 << 16) {
        return brute_force(verts);
    }
    let cell_of = |p: Vec3| -> usize {
        let ix = ((p.x - mn.x) / cell).floor() as usize;
        let iy = ((p.y - mn.y) / cell).floor() as usize;
        let iz = ((p.z - mn.z) / cell).floor() as usize;
        (ix.min(dims[0] - 1) * dims[1] + iy.min(dims[1] - 1)) * dims[2] + iz.min(dims[2] - 1)
    };
    let mut starts = vec![0usize; total_cells + 1];
    for &v in verts {
        starts[cell_of(v) + 1] += 1;
    }
    for i in 0..total_cells {
        starts[i + 1] += starts[i];
    }
    let mut order = vec![0usize; verts.len()];
    let mut cursor = starts.clone();
    for (i, &v) in verts.iter().enumerate() {
        let c = cell_of(v);
        order[cursor[c]] = i;
        cursor[c] += 1;
    }
    // Cells overlapped by the brush box, expanded by one cell of margin so
    // f64 rounding in cell coordinates can never drop a true candidate.
    let lo = [
        (((center.x - radius - mn.x) / cell).floor() as i64 - 1).max(-1),
        (((center.y - radius - mn.y) / cell).floor() as i64 - 1).max(-1),
        (((center.z - radius - mn.z) / cell).floor() as i64 - 1).max(-1),
    ];
    let hi = [
        (((center.x + radius - mn.x) / cell).floor() as i64 + 1).min(dims[0] as i64),
        (((center.y + radius - mn.y) / cell).floor() as i64 + 1).min(dims[1] as i64),
        (((center.z + radius - mn.z) / cell).floor() as i64 + 1).min(dims[2] as i64),
    ];
    let mut out: Vec<usize> = Vec::new();
    for ix in lo[0].max(0)..hi[0].min(dims[0] as i64) {
        for iy in lo[1].max(0)..hi[1].min(dims[1] as i64) {
            for iz in lo[2].max(0)..hi[2].min(dims[2] as i64) {
                let c = (ix as usize * dims[1] + iy as usize) * dims[2] + iz as usize;
                for &i in &order[starts[c]..starts[c + 1]] {
                    if (verts[i] - center).len() < radius {
                        out.push(i);
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out
}

/// Weighted average brush normal (falloff-weighted sum of vertex normals in radius).
/// `indices` are the affected-set from [`sculpt_affected_indices`] for the same
/// center/radius (kernel parity §9); the exact distance predicate is retained.
pub(super) fn sculpt_avg_normal(
    verts: &[Vec3],
    normals: &[Vec3],
    indices: &[usize],
    center: Vec3,
    radius: f64,
    falloff: SculptFalloff,
) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for &i in indices {
        let d = (verts[i] - center).len();
        if d < radius {
            sum = sum + normals[i] * falloff.evaluate(d, radius);
        }
    }
    if sum.len_sq() > 1e-12 {
        sum.normalized()
    } else {
        Vec3::Z
    }
}

/// Declarative localized sculpting & proportional deformation around `center`
/// within `radius` (historical defaults: Wendland C2 falloff, no mask).
pub fn deform_sculpt(
    mesh: &PolyMesh,
    mode: SculptMode,
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    subdivs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    deform_sculpt_ex(
        mesh,
        mode,
        center,
        radius,
        strength,
        dir,
        subdivs,
        SculptParams::default(),
        op_id,
    )
}

/// [`deform_sculpt`] with explicit falloff/automask parameters (kernel parity
/// K5): the brush runs on the (possibly subdivided) base mesh, then vertex
/// displacements are blended by the mask / face-set restriction weights.
pub fn deform_sculpt_ex(
    mesh: &PolyMesh,
    mode: SculptMode,
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    subdivs: usize,
    params: SculptParams<'_>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    // Audit residual: subdivs honored as requested (the subsurf kernel
    // caps levels at 6 / 2M faces); previously silently clamped to 2.
    let base = if subdivs > 0 {
        crate::ops::subsurf_catmull_clark(mesh, subdivs, op_id)
    } else {
        mesh.clone()
    };
    if !params.cavity_automask.is_finite() || !params.view_normal_automask.is_finite() {
        return Err("[CHECK] sculpt automask factor must be finite".into());
    }
    if let Some(rv) = params.rest_verts {
        if rv.len() != base.verts.len() {
            return Err(format!(
                "[CHECK] sculpt rest_verts has {} entries but mesh has {} vertices",
                rv.len(),
                base.verts.len()
            ));
        }
    }
    if let Some(rn) = params.rest_normals {
        if rn.len() != base.verts.len() {
            return Err(format!(
                "[CHECK] sculpt rest_normals has {} entries but mesh has {} vertices",
                rn.len(),
                base.verts.len()
            ));
        }
    }
    if let Some(mask) = params.mask {
        if mask.len() != base.verts.len() {
            return Err(format!(
                "[CHECK] sculpt mask has {} entries but mesh has {} vertices",
                mask.len(),
                base.verts.len()
            ));
        }
        if mask.iter().any(|m| !m.is_finite()) {
            return Err("[CHECK] sculpt mask entries must be finite".into());
        }
    }
    validate_sculpt_mode_inputs(base.verts.len(), mode, &params)?;
    if params.symmetry.iter().any(|&b| b) {
        let passes = symmetry_mirror_passes(params.symmetry);
        if mode == SculptMode::FaceSets {
            let mut cur = base;
            if !cur.faces.is_empty() {
                let new_id = cur.faces.iter().map(|f| f.face_set).max().unwrap_or(0) + 1;
                let hue = (new_id as f64 * 0.618_033_988_75).fract();
                let (r, g, b) = hsv_to_rgb(hue, 0.75, 0.95);
                let sym_centers: Vec<Vec3> = passes.iter().map(|&s| mirror_vec(center, s)).collect();
                for face in &mut cur.faces {
                    let centroid = face
                        .verts
                        .iter()
                        .fold(Vec3::ZERO, |acc, &vi| acc + cur.verts[vi])
                        * (1.0 / face.verts.len().max(1) as f64);
                    if sym_centers.iter().any(|&c| (centroid - c).len() < radius) {
                        face.face_set = new_id;
                        face.colors = vec![[r as f32, g as f32, b as f32, 1.0]; face.verts.len()];
                    }
                }
            }
            return Ok(cur);
        }
        let mut cur = base;
        for signs in passes {
            let sym_center = mirror_vec(center, signs);
            let sym_dir = mirror_vec(dir, signs);
            let mut pass_params = params;
            pass_params.symmetry = [false; 3];
            pass_params.pose_target = params.pose_target.map(|t| mirror_vec(t, signs));
            pass_params.view_normal = params.view_normal.map(|v| mirror_vec(v, signs));
            pass_params.automask_start_normal =
                params.automask_start_normal.map(|n| mirror_vec(n, signs));
            cur = deform_sculpt_ex(
                &cur,
                mode,
                sym_center,
                radius,
                strength,
                sym_dir,
                0,
                pass_params,
                op_id,
            )?;
        }
        return Ok(cur);
    }
    let eff_strength = if params.direction < 0.0 { -strength } else { strength };
    let mut result = deform_sculpt_inner(
        &base,
        mode,
        center,
        radius,
        eff_strength,
        dir,
        0,
        &params,
        op_id,
    )?;
    let topology_preserved = result.verts.len() == base.verts.len()
        && !matches!(mode, SculptMode::Trim | SculptMode::Simplify);
    if topology_preserved && !matches!(mode, SculptMode::Mask | SculptMode::SmoothMask | SculptMode::Paint | SculptMode::FaceSets) {
        if params.gravity.is_finite() && params.gravity != 0.0 {
            let g_dir = params
                .gravity_dir
                .filter(|g| g.len_sq() > 1e-12)
                .map(|g| g.normalized())
                .unwrap_or(Vec3::new(0.0, 0.0, -1.0));
            let query_r = if mode == SculptMode::SnakeHook { radius * 1.5 } else { radius };
            let affected = sculpt_affected_indices(&base.verts, center, query_r);
            for &i in &affected {
                let d = (base.verts[i] - center).len();
                if d < radius {
                    let w = params.falloff.evaluate_hardness(d, radius, params.hardness);
                    result.verts[i] = result.verts[i] + g_dir * (params.gravity * w);
                }
            }
        }
        if params.autosmooth.is_finite() && params.autosmooth > 0.0 {
            let s_auto = params.autosmooth.clamp(0.0, 1.0);
            let adj = sculpt_adjacency(&base);
            let snap = result.verts.clone();
            let query_r = if mode == SculptMode::SnakeHook { radius * 1.5 } else { radius };
            let affected = sculpt_affected_indices(&base.verts, center, query_r);
            for &i in &affected {
                if adj[i].is_empty() {
                    continue;
                }
                let d = (base.verts[i] - center).len();
                if d < radius {
                    let w = params.falloff.evaluate_hardness(d, radius, params.hardness);
                    let avg = adj[i].iter().map(|&ni| snap[ni]).fold(Vec3::ZERO, |acc, v| acc + v)
                        * (1.0 / adj[i].len() as f64);
                    result.verts[i] = snap[i] + (avg - snap[i]) * (s_auto * w);
                }
            }
        }
    }
    let persistent_mask = if params.mask.is_none()
        && topology_preserved
        && !matches!(
            mode,
            SculptMode::Mask | SculptMode::SmoothMask | SculptMode::Paint | SculptMode::FaceSets
        )
        && base.sculpt_mask.len() == base.verts.len()
    {
        Some(base.sculpt_mask.as_slice())
    } else {
        None
    };
    let active_mask = params.mask.or(persistent_mask);
    let flags = &params.automask_flags;
    let has_automask = active_mask.is_some()
        || params.restrict_seed.is_some()
        || params.cavity_automask > 0.0
        || params.topology_automask
        || params.frontface_only
        || flags.topology
        || flags.face_sets
        || flags.boundary_edges
        || flags.boundary_face_sets
        || flags.cavity
        || flags.view_normal
        || flags.view_occlusion
        || flags.start_normal
        || flags.area_normal
        || (params.view_normal.is_some() && params.view_normal_automask > 0.0);
    if has_automask && topology_preserved {
        let weights = compute_sculpt_automask_weights(
            &base,
            mode,
            center,
            radius,
            dir,
            &params,
            topology_preserved,
            active_mask,
        );
        for i in 0..result.verts.len() {
            result.verts[i] = base.verts[i] + (result.verts[i] - base.verts[i]) * weights[i];
        }
    }
    Ok(result)
}

/// Stroke sculpting along a path (kernel parity K5): dabs are placed along the
/// polyline at `radius * 0.25` spacing and applied sequentially, so a curved
/// stroke deforms continuously instead of as discrete dots. Subdivision (if
/// requested) is applied once up front; `params.mask` aligns with that mesh.
pub fn deform_sculpt_stroke(
    mesh: &PolyMesh,
    mode: SculptMode,
    path: &[Vec3],
    radius: f64,
    strength: f64,
    dir: Vec3,
    subdivs: usize,
    params: SculptParams<'_>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if path.is_empty() {
        return Err("[CHECK] sculpt stroke path must not be empty".into());
    }
    if path.iter().any(|p| !p.is_finite()) {
        return Err("[CHECK] sculpt stroke path points must be finite".into());
    }
    if !radius.is_finite() || radius <= 1e-6 {
        return Err(format!(
            "sculpt: radius must be finite and > 0 (got {radius})"
        ));
    }
    let spacing = radius * 0.25;
    let mut centers: Vec<Vec3> = vec![path[0]];
    let mut carry = 0.0f64;
    for seg in path.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let len = (b - a).len();
        if len < 1e-15 {
            continue;
        }
        let dirv = (b - a) / len;
        let mut d = spacing - carry;
        while d < len {
            centers.push(a + (b - a) * (d / len));
            d += spacing;
        }
        carry = len - (d - spacing);
        let _ = dirv;
    }
    if centers.last() != path.last() {
        centers.push(*path.last().unwrap());
    }
    if centers.len() > 512 {
        return Err("[CHECK] sculpt stroke exceeds 512 dabs; increase radius or shorten path".into());
    }
    let mut cur = if subdivs > 0 {
        crate::ops::subsurf_catmull_clark(mesh, subdivs, op_id)
    } else {
        mesh.clone()
    };
    let is_cloth = matches!(mode, SculptMode::Cloth | SculptMode::ClothFold);
    let mut cloth_edges = if is_cloth {
        collect_cloth_rest_edges(&cur)
    } else {
        Vec::new()
    };
    let mut cloth_vel = if is_cloth {
        vec![Vec3::ZERO; cur.verts.len()]
    } else {
        Vec::new()
    };
    let rest_pos = if params.rest_verts.is_none() && matches!(mode, SculptMode::Layer | SculptMode::Clay) {
        Some(cur.verts.clone())
    } else {
        None
    };
    let rest_nrm = if params.rest_normals.is_none() && matches!(mode, SculptMode::Layer | SculptMode::Clay) {
        Some(compute_area_weighted_vertex_normals(&cur))
    } else {
        None
    };
    let mut stroke_params = params;
    if let Some(ref rv) = rest_pos {
        stroke_params.rest_verts = Some(rv.as_slice());
    }
    if let Some(ref rn) = rest_nrm {
        stroke_params.rest_normals = Some(rn.as_slice());
    }
    for c in centers {
        // Audit BD-N2: topology-changing dabs (Trim/Simplify) invalidate
        // index-aligned mask/rest slices; drop stale alignments instead
        // of erroring from dab 2 onward (dab 1 still validates strictly).
        let mut dab_params = stroke_params;
        if dab_params.mask.is_some_and(|m| m.len() != cur.verts.len()) {
            dab_params.mask = None;
        }
        if dab_params.rest_verts.is_some_and(|r| r.len() != cur.verts.len()) {
            dab_params.rest_verts = None;
        }
        if dab_params.rest_normals.is_some_and(|r| r.len() != cur.verts.len()) {
            dab_params.rest_normals = None;
        }
        if is_cloth {
            validate_sculpt_mode_inputs(cur.verts.len(), mode, &dab_params)?;
            let normals = compute_area_weighted_vertex_normals(&cur);
            let q_r = if dab_params.cloth_deform == SculptClothDeform::SnakeHook {
                radius * 1.5
            } else {
                radius
            };
            let affected = sculpt_affected_indices(&cur.verts, c, q_r);
            let mut in_aff = vec![false; cur.verts.len()];
            for &i in &affected {
                in_aff[i] = true;
            }
            let deform_kind = resolve_cloth_deform(mode, dab_params.cloth_deform);
            if cloth_vel.len() != cur.verts.len() {
                cloth_vel = vec![Vec3::ZERO; cur.verts.len()];
                cloth_edges = collect_cloth_rest_edges(&cur);
            }
            let solved = cloth_deform_solve_stateful(
                &cur,
                &normals,
                &in_aff,
                c,
                radius,
                strength,
                dir,
                dab_params.falloff,
                deform_kind,
                dab_params.cloth_sim_steps,
                dab_params.cloth_damping,
                dab_params.cloth_pin_boundary,
                &cloth_edges,
                Some(&mut cloth_vel),
            );
            let active_mask = dab_params.mask.or_else(|| {
                (cur.sculpt_mask.len() == cur.verts.len()).then_some(cur.sculpt_mask.as_slice())
            });
            if let Some(mask) = active_mask {
                for i in 0..cur.verts.len() {
                    let w = 1.0 - (mask[i] as f64).clamp(0.0, 1.0);
                    cur.verts[i] = cur.verts[i] + (solved[i] - cur.verts[i]) * w;
                }
            } else {
                cur.verts = solved;
            }
        } else {
            cur = deform_sculpt_ex(&cur, mode, c, radius, strength, dir, 0, dab_params, op_id)?;
        }
    }
    Ok(cur)
}

fn weld_vert(
    out: &mut PolyMesh,
    weld: &mut std::collections::HashMap<(i64, i64, i64), usize>,
    p: Vec3,
    quant: f64,
) -> usize {
    let key = ((p.x * quant).round() as i64, (p.y * quant).round() as i64, (p.z * quant).round() as i64);
    *weld.entry(key).or_insert_with(|| out.add_vert(p))
}

/// Topology plane trim (GEO-05): clips every face whose centroid is within
/// `radius * 1.5` of `center` against the half-space
/// `dot(p - center, plane_n) <= 0` (Sutherland–Hodgman per face, with
/// per-corner UV/color interpolation at cut points), welding coincident
/// cut vertices across faces. Faces fully beyond the plane are dropped.
/// The cut section is left open (no cap fill) — Blender fills the trim
/// surface; that fill is the remaining deviation.
fn trim_mesh_plane(
    mesh: &PolyMesh,
    center: Vec3,
    plane_n: Vec3,
    radius: f64,
    op_id: u32,
) -> PolyMesh {
    let bb = mesh.aabb();
    let extent = bb.size().len();
    let quant = if bb.is_valid() && extent.is_finite() && extent > 0.0 {
        (1e5 / extent.clamp(1e-12, 1.0)).min(1e12)
    } else {
        1e5
    };
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.pivot = mesh.pivot;
    // Audit residuals: named UV layers and per-corner normals ride through
    // the clip like uvs/colors (interpolated at cut points, aligned per
    // kept corner) instead of being dropped / stale-cloned.
    let layer_names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
    for name in &layer_names {
        out.uv_layers.insert(name.clone(), Vec::new());
    }
    let mut weld: std::collections::HashMap<(i64, i64, i64), usize> = std::collections::HashMap::new();

    type Corner = (
        Vec3,
        Option<[f32; 2]>,
        Option<[f32; 4]>,
        Option<Vec3>,
        Vec<Option<[f32; 2]>>,
    );
    for (fi, face) in mesh.faces.iter().enumerate() {
        let has_uv = face.uvs.len() == face.verts.len();
        let has_col = face.colors.len() == face.verts.len();
        let has_cn = face.corner_normals.len() == face.verts.len();
        let named_for_face: Vec<Vec<[f32; 2]>> = layer_names
            .iter()
            .map(|name| match mesh.uv_layers.get(name).and_then(|layers| layers.get(fi)) {
                Some(uvs) if uvs.len() == face.verts.len() => uvs.clone(),
                _ => Vec::new(),
            })
            .collect();
        let has_named: Vec<bool> = named_for_face.iter().map(|v| !v.is_empty()).collect();
        let corners: Vec<Corner> = face
            .verts
            .iter()
            .enumerate()
            .map(|(ci, &vi)| {
                (
                    mesh.verts[vi],
                    has_uv.then(|| face.uvs[ci]),
                    has_col.then(|| face.colors[ci]),
                    has_cn.then(|| face.corner_normals[ci]),
                    (0..layer_names.len())
                        .map(|li| has_named[li].then(|| named_for_face[li][ci]))
                        .collect(),
                )
            })
            .collect();
        if corners.len() < 3 {
            continue;
        }
        let signed = |p: Vec3| (p - center).dot(plane_n);
        // Audit BD-N8: clip based on closest approach of the face (corners
        // and edge segments) to the brush center, not the centroid — a
        // large face crossing the plane with a far centroid must still cut.
        let min_dist = corners
            .iter()
            .map(|c| (c.0 - center).len())
            .fold(f64::INFINITY, f64::min)
            .min(
                (0..corners.len())
                    .map(|i| {
                        let a = corners[i].0;
                        let b = corners[(i + 1) % corners.len()].0;
                        let ab = b - a;
                        let t = if ab.len_sq() < 1e-24 {
                            0.0
                        } else {
                            ((center - a).dot(ab) / ab.len_sq()).clamp(0.0, 1.0)
                        };
                        (a + ab * t - center).len()
                    })
                    .fold(f64::INFINITY, f64::min),
            );
        let clip_needed = min_dist <= radius * 1.5 && corners.iter().any(|c| signed(c.0) > 0.0);
        let ring: Vec<Corner> = if clip_needed {
            let lerp = |a: &Corner, b: &Corner, t: f64| -> Corner {
                (
                    a.0 + (b.0 - a.0) * t,
                    match (a.1, b.1) {
                        (Some(u0), Some(u1)) => Some([u0[0] + (u1[0] - u0[0]) * t as f32, u0[1] + (u1[1] - u0[1]) * t as f32]),
                        _ => None,
                    },
                    match (a.2, b.2) {
                        (Some(c0), Some(c1)) => Some([
                            c0[0] + (c1[0] - c0[0]) * t as f32,
                            c0[1] + (c1[1] - c0[1]) * t as f32,
                            c0[2] + (c1[2] - c0[2]) * t as f32,
                            c0[3] + (c1[3] - c0[3]) * t as f32,
                        ]),
                        _ => None,
                    },
                    match (a.3, b.3) {
                        (Some(n0), Some(n1)) => {
                            let n = n0 + (n1 - n0) * t;
                            Some(if n.len_sq() > 1e-24 { n.normalized() } else { n0 })
                        }
                        _ => None,
                    },
                    a.4.iter()
                        .zip(&b.4)
                        .map(|(u0, u1)| match (*u0, *u1) {
                            (Some(p0), Some(p1)) => Some([
                                p0[0] + (p1[0] - p0[0]) * t as f32,
                                p0[1] + (p1[1] - p0[1]) * t as f32,
                            ]),
                            _ => None,
                        })
                        .collect(),
                )
            };
            let mut clipped: Vec<Corner> = Vec::new();
            for i in 0..corners.len() {
                let cur = &corners[i];
                let prev = &corners[(i + corners.len() - 1) % corners.len()];
                let (dc, dp) = (signed(cur.0), signed(prev.0));
                match (dp <= 1e-12, dc <= 1e-12) {
                    (true, true) => clipped.push(cur.clone()),
                    (true, false) => clipped.push(lerp(prev, cur, dp / (dp - dc))),
                    (false, true) => {
                        clipped.push(lerp(prev, cur, dp / (dp - dc)));
                        clipped.push(cur.clone());
                    }
                    (false, false) => {}
                }
            }
            clipped
        } else {
            corners
        };
        if ring.len() < 3 {
            continue;
        }
        let mut nf = face.clone();
        nf.verts.clear();
        if has_uv {
            nf.uvs.clear();
        }
        if has_col {
            nf.colors.clear();
        }
        // Cloned corner normals are stale-length against the clipped ring;
        // always rebuild (stays empty when the source face had none).
        nf.corner_normals.clear();
        nf.op_id = op_id;
        let mut named_out: Vec<Vec<[f32; 2]>> = vec![Vec::new(); layer_names.len()];
        for (pos, uv, col, cn, named) in &ring {
            let mapped = weld_vert(&mut out, &mut weld, *pos, quant);
            if nf.verts.last() == Some(&mapped) {
                continue;
            }
            nf.verts.push(mapped);
            if has_uv {
                nf.uvs.push(uv.unwrap_or([0.0, 0.0]));
            }
            if has_col {
                nf.colors.push(col.unwrap_or([1.0, 1.0, 1.0, 1.0]));
            }
            if has_cn {
                nf.corner_normals.push(cn.unwrap_or(Vec3::Z));
            }
            for (li, nv) in named.iter().enumerate() {
                if has_named[li] {
                    named_out[li].push(nv.unwrap_or([0.0, 0.0]));
                }
            }
        }
        if nf.verts.len() >= 3 {
            out.faces.push(nf);
            for (li, name) in layer_names.iter().enumerate() {
                out.uv_layers
                    .get_mut(name)
                    .expect("uv layer seeded above")
                    .push(std::mem::take(&mut named_out[li]));
            }
        }
    }
    out
}

/// Local XPBD cloth-fold solve shared by the stateless brush and
/// [`super::sculpt_session::SculptSession`] (kernel parity K11; Blender
/// `sculpt_cloth.cc` simulation: deformation anchors + structural
/// length constraints solved iteratively). The directional sinusoidal
/// pleat field becomes the deformation-anchor target; structural XPBD
/// distance constraints (rest lengths from the input mesh, inverse
/// masses from the brush falloff, verts outside the brush pinned) are
/// then projected Gauss-Seidel style so folds form without stretching
/// edges. Gravity and collision objects from Blender's stroke
/// simulation are not available in the dab API and are not simulated.
pub(super) fn validate_sculpt_mode_inputs(
    nv: usize,
    mode: SculptMode,
    params: &SculptParams<'_>,
) -> Result<(), String> {
    if !params.cloth_damping.is_finite() || !params.trim_depth.is_finite() {
        return Err("[CHECK] sculpt numeric params (cloth_damping/trim_depth) must be finite".into());
    }
    match mode {
        SculptMode::DrawVectorDisplacement => {
            let vd = params.vector_displacement.ok_or_else(|| {
                "[CHECK] sculpt DrawVectorDisplacement requires vector_displacement data".to_string()
            })?;
            if vd.len() != nv {
                return Err(format!(
                    "[CHECK] sculpt DrawVectorDisplacement requires {} vector entries, got {}",
                    nv,
                    vd.len()
                ));
            }
        }
        SculptMode::MultiresDisplacementEraser | SculptMode::MultiresDisplacementSmear => {
            let bp = params.base_positions.ok_or_else(|| {
                format!("[CHECK] sculpt {mode:?} requires aligned base_positions")
            })?;
            if bp.len() != nv {
                return Err(format!(
                    "[CHECK] sculpt {mode:?} requires {} base_positions entries, got {}",
                    nv,
                    bp.len()
                ));
            }
        }
        SculptMode::SceneProject => {
            if params.project_target.is_none() {
                return Err("[CHECK] sculpt SceneProject requires project_target mesh".into());
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn resolve_cloth_deform(
    mode: SculptMode,
    deform: SculptClothDeform,
) -> SculptClothDeform {
    if mode == SculptMode::Cloth && deform == SculptClothDeform::Pleat {
        SculptClothDeform::Drag
    } else {
        deform
    }
}

pub(super) fn collect_cloth_rest_edges(mesh: &PolyMesh) -> Vec<(usize, usize, f64)> {
    let nv = mesh.verts.len();
    let mut edge_set = std::collections::BTreeSet::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        for k in 0..m {
            let a = face.verts[k];
            let b = face.verts[(k + 1) % m];
            if a != b && a < nv && b < nv {
                edge_set.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
    edge_set
        .into_iter()
        .map(|(a, b)| (a, b, (mesh.verts[a] - mesh.verts[b]).len()))
        .collect()
}

/// Blender `sculpt_cloth.cc` XPBD cloth deformation & stroke solver covering
/// all 8 Blender deform families (`Drag`, `Push`, `PinchPoint`,
/// `PinchPerpendicular`, `Inflate`, `Grab`, `Expand`, `SnakeHook`) plus `Pleat`,
/// optional boundary pinning, and stroke velocity persistence.
#[allow(clippy::too_many_arguments)]
pub(super) fn cloth_deform_solve_stateful(
    mesh: &PolyMesh,
    normals: &[Vec3],
    in_affected: &[bool],
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    falloff: SculptFalloff,
    deform: SculptClothDeform,
    sim_steps: usize,
    damping: f64,
    pin_boundary: bool,
    edges: &[(usize, usize, f64)],
    velocities: Option<&mut [Vec3]>,
) -> Vec<Vec3> {
    let verts = &mesh.verts;
    let nv = verts.len();
    let eff_radius = if deform == SculptClothDeform::SnakeHook {
        radius * 1.5
    } else {
        radius
    };
    let n_dir = if dir.len_sq() > 1e-12 {
        dir.normalized()
    } else {
        Vec3::Z
    };
    let delta_dir = if dir.len_sq() > 1e-12 { dir } else { Vec3::Z };
    let tangent = if n_dir.z.abs() < 0.9 {
        n_dir.cross(Vec3::Z).normalized()
    } else {
        n_dir.cross(Vec3::X).normalized()
    };
    let freq = std::f64::consts::TAU * 2.5 / radius.max(1e-6);
    let mut boundary_pinned = vec![false; nv];
    if pin_boundary {
        let mut ecounts: std::collections::HashMap<(usize, usize), usize> =
            std::collections::HashMap::new();
        for f in &mesh.faces {
            let m = f.verts.len();
            for k in 0..m {
                let (a, b) = (f.verts[k], f.verts[(k + 1) % m]);
                let key = if a < b { (a, b) } else { (b, a) };
                *ecounts.entry(key).or_insert(0) += 1;
            }
        }
        for (&(a, b), &c) in &ecounts {
            if c < 2 {
                if a < nv {
                    boundary_pinned[a] = true;
                }
                if b < nv {
                    boundary_pinned[b] = true;
                }
            }
        }
    }

    let mut avg_n = Vec3::ZERO;
    for i in 0..nv {
        if !in_affected[i] {
            continue;
        }
        let d = (verts[i] - center).len();
        if d < eff_radius {
            avg_n = avg_n + normals[i] * falloff.evaluate(d, eff_radius);
        }
    }
    let avg_n = if avg_n.len_sq() > 1e-12 {
        avg_n.normalized()
    } else {
        Vec3::Z
    };

    let mut weights = vec![0.0f64; nv];
    let mut anchors = verts.to_vec();
    for i in 0..nv {
        if !in_affected[i] || boundary_pinned[i] {
            continue;
        }
        let d = (verts[i] - center).len();
        if d < eff_radius {
            let w = falloff.evaluate(d, eff_radius);
            weights[i] = w;
            let disp = match deform {
                SculptClothDeform::Pleat => {
                    let phase = (verts[i] - center).dot(tangent) * freq;
                    normals[i] * (phase.sin() * strength * w)
                }
                SculptClothDeform::Drag | SculptClothDeform::Grab | SculptClothDeform::SnakeHook => {
                    delta_dir * (strength * w)
                }
                SculptClothDeform::Push => avg_n * (strength * w),
                SculptClothDeform::Inflate => normals[i] * (strength * w),
                SculptClothDeform::PinchPoint => (center - verts[i]) * (strength.clamp(-0.95, 0.95) * w),
                SculptClothDeform::PinchPerpendicular => {
                    let rel = verts[i] - center;
                    let perp = rel - n_dir * rel.dot(n_dir);
                    -perp * (strength.clamp(-0.95, 0.95) * w)
                }
                SculptClothDeform::Expand => {
                    let rel = verts[i] - center;
                    let out_d = if rel.len_sq() > 1e-12 {
                        rel.normalized()
                    } else {
                        tangent
                    };
                    out_d * (strength * w)
                }
            };
            anchors[i] = verts[i] + disp;
        }
    }

    let mut pos = verts.to_vec();
    let damp = (1.0 - damping.clamp(0.0, 0.99)).clamp(0.01, 1.0);
    if let Some(ref vel) = velocities {
        if vel.len() == nv {
            for i in 0..nv {
                if weights[i] > 0.0 && !boundary_pinned[i] {
                    pos[i] = pos[i] + vel[i] * (0.25 * damp);
                }
            }
        }
    }
    let steps = if sim_steps == 0 { 16 } else { sim_steps.min(64) };
    for _ in 0..steps {
        for i in 0..nv {
            let w = weights[i];
            if w > 0.0 {
                pos[i] = pos[i] + (anchors[i] - pos[i]) * (0.25 * w);
            }
        }
        for &(a, b, rest) in edges {
            if a >= nv || b >= nv {
                continue;
            }
            let wa = weights[a];
            let wb = weights[b];
            let wsum = wa + wb;
            if wsum <= 1e-12 || rest <= 1e-12 {
                continue;
            }
            let delta = pos[b] - pos[a];
            let dist = delta.len();
            if dist <= 1e-12 {
                continue;
            }
            let diff = (dist - rest) / dist;
            if wa > 0.0 {
                pos[a] = pos[a] + delta * (diff * (wa / wsum));
            }
            if wb > 0.0 {
                pos[b] = pos[b] - delta * (diff * (wb / wsum));
            }
        }
    }
    if let Some(vel) = velocities {
        if vel.len() == nv {
            for i in 0..nv {
                if weights[i] > 0.0 && !boundary_pinned[i] {
                    vel[i] = (pos[i] - verts[i]) * damp;
                } else {
                    vel[i] = Vec3::ZERO;
                }
            }
        }
    }
    pos
}

pub(super) fn sculpt_vdm_displacements(
    verts: &[Vec3],
    normals: &[Vec3],
    affected: &[usize],
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    falloff: SculptFalloff,
    vdisp: &[Vec3],
) -> Vec<(usize, Vec3)> {
    let ref_dir = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
    let mut updates = Vec::new();
    for &i in affected {
        let d = (verts[i] - center).len();
        if d < radius {
            let w = falloff.evaluate(d, radius);
            let n = normals[i];
            let t1_raw = ref_dir - n * ref_dir.dot(n);
            let t1 = if t1_raw.len_sq() > 1e-12 {
                t1_raw.normalized()
            } else {
                let h = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
                h.cross(n).normalized()
            };
            let t2 = n.cross(t1).normalized();
            let dv = vdisp[i];
            let world_delta = t1 * dv.x + t2 * dv.y + n * dv.z;
            updates.push((i, world_delta * (strength * w)));
        }
    }
    updates
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sculpt_multires_displacements(
    verts: &[Vec3],
    affected: &[usize],
    adj: &[Vec<usize>],
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    falloff: SculptFalloff,
    bp: &[Vec3],
    smear: bool,
) -> Vec<(usize, Vec3)> {
    let sign = if strength < 0.0 { -1.0 } else { 1.0 };
    let s = strength.clamp(-1.0, 1.0);
    let s_abs = strength.abs().clamp(0.0, 1.0);
    let stroke = (if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X }) * sign;
    let mut updates = Vec::new();
    for &i in affected {
        let d = (verts[i] - center).len();
        if d >= radius {
            continue;
        }
        let w = falloff.evaluate(d, radius);
        if !smear {
            updates.push((i, (bp[i] - verts[i]) * (s * w)));
        } else if !adj[i].is_empty() {
            let cur_disp = verts[i] - bp[i];
            let mut wsum = 0.0f64;
            let mut dsum = Vec3::ZERO;
            for &nb in &adj[i] {
                let diff = verts[i] - verts[nb];
                let edge = if diff.len_sq() > 1e-24 {
                    diff.normalized()
                } else {
                    Vec3::ZERO
                };
                let upwind = edge.dot(stroke).max(0.05);
                wsum += upwind;
                dsum = dsum + (verts[nb] - bp[nb]) * upwind;
            }
            if wsum > 1e-12 {
                let target_disp = dsum * (1.0 / wsum);
                updates.push((i, (bp[i] + cur_disp + (target_disp - cur_disp) * (s_abs * w)) - verts[i]));
            }
        }
    }
    updates
}

pub(super) fn sculpt_scene_project_displacements(
    verts: &[Vec3],
    normals: &[Vec3],
    affected: &[usize],
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    falloff: SculptFalloff,
    target: &PolyMesh,
) -> Vec<(usize, Vec3)> {
    let ray_dir = if dir.len_sq() > 1e-12 {
        dir.normalized()
    } else {
        sculpt_avg_normal(verts, normals, affected, center, radius, falloff)
    };
    let s = strength.clamp(-1.0, 1.0);
    let mut updates = Vec::new();
    for &i in affected {
        let v = verts[i];
        let d = (v - center).len();
        if d < radius {
            let w = falloff.evaluate(d, radius);
            let h_pos = sculpt_ray_hit_mesh(target, v, ray_dir);
            let h_neg = sculpt_ray_hit_mesh(target, v, ray_dir * -1.0);
            let hit = match (h_pos, h_neg) {
                (Some(a), Some(b)) => Some(if a.0 <= b.0 { a.1 } else { b.1 }),
                (Some(a), None) => Some(a.1),
                (None, Some(b)) => Some(b.1),
                (None, None) => None,
            };
            if let Some(hp) = hit {
                updates.push((i, (hp - v) * (s * w)));
            }
        }
    }
    updates
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sculpt_pose_displacements(
    verts: &[Vec3],
    faces: &[crate::core::mesh::Face],
    normals: &[Vec3],
    affected: &[usize],
    in_affected: &[bool],
    adj: &[Vec<usize>],
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    falloff: SculptFalloff,
    hardness: f64,
    pose_mode: SculptPoseMode,
    pose_target: Option<Vec3>,
    pose_origin: SculptPoseOrigin,
) -> Vec<(usize, Vec3)> {
    let mut sum_n = Vec3::ZERO;
    let mut root_vi: Option<(usize, f64)> = None;
    for &i in affected {
        let d = (verts[i] - center).len();
        if d < radius {
            sum_n = sum_n + normals[i] * falloff.evaluate_hardness(d, radius, hardness);
            if root_vi.is_none_or(|(_, bd)| d < bd) {
                root_vi = Some((i, d));
            }
        }
    }
    let avg_axis = if sum_n.len_sq() > 1e-12 { sum_n.normalized() } else { Vec3::Z };
    let limb = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
    let bend_axis = limb.cross(avg_axis);
    let axis = if bend_axis.len_sq() > 1e-12 { bend_axis.normalized() } else { avg_axis };
    let max_angle = strength.clamp(-1.5, 1.5);
    let nv = verts.len();
    let mut geo_dist = vec![f64::INFINITY; nv];
    if let Some((start_vi, _)) = root_vi {
        let mut q = std::collections::VecDeque::new();
        geo_dist[start_vi] = 0.0;
        q.push_back(start_vi);
        while let Some(u) = q.pop_front() {
            let du = geo_dist[u];
            for &w in &adj[u] {
                if !in_affected[w] {
                    continue;
                }
                let nd = du + (verts[w] - verts[u]).len();
                if nd <= radius * 1.5 && nd < geo_dist[w] {
                    geo_dist[w] = nd;
                    q.push_back(w);
                }
            }
        }
    }
    let seg_len = radius * 0.33;
    let g_of = |i: usize, p: Vec3| -> f64 {
        let limb_proj = (p - center).dot(limb);
        if limb_proj <= radius * 0.05 {
            0.0
        } else if geo_dist[i].is_finite() {
            geo_dist[i].min(limb_proj.max(0.0))
        } else {
            (p - center).len()
        }
    };
    let (nseg, mut pivots, vert_tier_map) = if pose_origin != SculptPoseOrigin::Topology && !faces.is_empty() {
        let mut seed_fs = 0u32;
        let mut best_fs_d = f64::INFINITY;
        for f in faces {
            if f.verts.is_empty() {
                continue;
            }
            let c = f.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + verts[vi])
                * (1.0 / f.verts.len() as f64);
            let d = (c - center).len();
            if d < best_fs_d {
                best_fs_d = d;
                seed_fs = f.face_set;
            }
        }
        let mut vert_fs: Vec<u32> = vec![seed_fs; nv];
        let mut fs_order: Vec<u32> = vec![seed_fs];
        for &i in affected {
            if (verts[i] - center).len() >= radius {
                continue;
            }
            for f in faces {
                if f.verts.contains(&i) {
                    vert_fs[i] = f.face_set;
                    if !fs_order.contains(&f.face_set) {
                        fs_order.push(f.face_set);
                    }
                    break;
                }
            }
        }
        if fs_order.len() > 1 {
            fs_order[1..].sort_by(|a, b| {
                let ca = affected
                    .iter()
                    .filter(|&&i| vert_fs[i] == *a && (verts[i] - center).len() < radius)
                    .map(|&i| g_of(i, verts[i]))
                    .fold(0.0f64, |acc, x| acc + x)
                    / affected
                        .iter()
                        .filter(|&&i| vert_fs[i] == *a && (verts[i] - center).len() < radius)
                        .count()
                        .max(1) as f64;
                let cb = affected
                    .iter()
                    .filter(|&&i| vert_fs[i] == *b && (verts[i] - center).len() < radius)
                    .map(|&i| g_of(i, verts[i]))
                    .fold(0.0f64, |acc, x| acc + x)
                    / affected
                        .iter()
                        .filter(|&&i| vert_fs[i] == *b && (verts[i] - center).len() < radius)
                        .count()
                        .max(1) as f64;
                ca.total_cmp(&cb)
            });
            let nseg = if pose_origin == SculptPoseOrigin::FaceSetsFk {
                fs_order.len().clamp(1, 16)
            } else {
                1
            };
            let mut pivs = vec![center; nseg];
            for (k, &fs_id) in fs_order.iter().take(nseg).enumerate() {
                if k == 0 {
                    pivs[k] = center;
                } else {
                    let mut sum = Vec3::ZERO;
                    let mut cnt = 0usize;
                    for &i in affected {
                        if vert_fs[i] == fs_id && (verts[i] - center).len() < radius {
                            sum = sum + verts[i];
                            cnt += 1;
                        }
                    }
                    pivs[k] = if cnt > 0 { sum * (1.0 / cnt as f64) } else { center };
                }
            }
            let mut vtier = vec![0usize; nv];
            if pose_origin == SculptPoseOrigin::FaceSetsFk {
                for &i in affected {
                    if let Some(pos) = fs_order.iter().position(|&id| id == vert_fs[i]) {
                        vtier[i] = pos.min(nseg - 1);
                    }
                }
            }
            (nseg, pivs, Some(vtier))
        } else {
            let max_g = affected
                .iter()
                .map(|&i| g_of(i, verts[i]))
                .fold(0.0f64, f64::max);
            let nseg = ((max_g / seg_len).floor() as usize + 1).clamp(1, 16);
            let mut pivs = vec![center; nseg];
            let mut counts = vec![0usize; nseg];
            let mut sums = vec![Vec3::ZERO; nseg];
            for &i in affected {
                if (verts[i] - center).len() >= radius {
                    continue;
                }
                let tier = ((g_of(i, verts[i]) / seg_len) as usize).min(nseg - 1);
                sums[tier] = sums[tier] + verts[i];
                counts[tier] += 1;
            }
            for k in 0..nseg {
                if counts[k] > 0 {
                    pivs[k] = sums[k] * (1.0 / counts[k] as f64);
                } else if k > 0 {
                    pivs[k] = pivs[k - 1] + limb * seg_len;
                }
            }
            pivs[0] = center;
            (nseg, pivs, None)
        }
    } else {
        let max_g = affected
            .iter()
            .map(|&i| g_of(i, verts[i]))
            .fold(0.0f64, f64::max);
        let nseg = ((max_g / seg_len).floor() as usize + 1).clamp(1, 16);
        let mut pivs = vec![center; nseg];
        let mut counts = vec![0usize; nseg];
        let mut sums = vec![Vec3::ZERO; nseg];
        for &i in affected {
            if (verts[i] - center).len() >= radius {
                continue;
            }
            let tier = ((g_of(i, verts[i]) / seg_len) as usize).min(nseg - 1);
            sums[tier] = sums[tier] + verts[i];
            counts[tier] += 1;
        }
        for k in 0..nseg {
            if counts[k] > 0 {
                pivs[k] = sums[k] * (1.0 / counts[k] as f64);
            } else if k > 0 {
                pivs[k] = pivs[k - 1] + limb * seg_len;
            }
        }
        pivs[0] = center;
        (nseg, pivs, None)
    };
    pivots[0] = center;
    let tier_of = |i: usize| -> usize {
        if let Some(ref vt) = vert_tier_map {
            vt[i].min(nseg - 1)
        } else {
            ((g_of(i, verts[i]) / seg_len) as usize).min(nseg - 1)
        }
    };
    let rotate_about = |p: Vec3, piv: Vec3, ax: Vec3, ang: f64| -> Vec3 {
        let rel = p - piv;
        let (s, c) = ang.sin_cos();
        piv + rel * c + ax.cross(rel) * s + ax * (rel.dot(ax) * (1.0 - c))
    };
    let mut updates = Vec::new();
    match pose_mode {
        SculptPoseMode::RotateTwist => {
            if let Some(target) = pose_target {
                let q_mul = |a: [f64; 4], b: [f64; 4]| -> [f64; 4] {
                    [
                        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
                        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
                        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
                        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
                    ]
                };
                let q_axis_angle = |ax: Vec3, ang: f64| -> [f64; 4] {
                    let (s, c) = (ang * 0.5).sin_cos();
                    [c, ax.x * s, ax.y * s, ax.z * s]
                };
                let q_rotate = |q: [f64; 4], v: Vec3| -> Vec3 {
                    let u = Vec3::new(q[1], q[2], q[3]);
                    let t = u.cross(v) * 2.0;
                    v + t * q[0] + u.cross(t)
                };
                let q_pow = |q: [f64; 4], w: f64| -> [f64; 4] {
                    let sin_h = (q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
                    if sin_h < 1e-12 {
                        return [1.0, 0.0, 0.0, 0.0];
                    }
                    let half = sin_h.atan2(q[0]);
                    let ax = Vec3::new(q[1] / sin_h, q[2] / sin_h, q[3] / sin_h);
                    q_axis_angle(ax, 2.0 * half * w)
                };
                let mut seg_q: Vec<[f64; 4]> = vec![[1.0, 0.0, 0.0, 0.0]; nseg];
                let tip_rest = affected
                    .iter()
                    .filter(|&&i| (verts[i] - center).len() < radius)
                    .max_by(|&&ia, &&ib| g_of(ia, verts[ia]).total_cmp(&g_of(ib, verts[ib])))
                    .map(|&i| verts[i])
                    .unwrap_or(*pivots.last().unwrap_or(&center));
                let eval_fk = |p_rest: Vec3, tier: usize, sq: &[[f64; 4]]| -> Vec3 {
                    let mut p = p_rest;
                    for k in (0..=tier).rev() {
                        p = pivots[k] + q_rotate(sq[k], p - pivots[k]);
                    }
                    p
                };
                for _iter in 0..8 {
                    for k in (0..nseg).rev() {
                        let piv_cur = if k == 0 {
                            pivots[0]
                        } else {
                            eval_fk(pivots[k], k - 1, &seg_q)
                        };
                        let tip_cur = eval_fk(tip_rest, nseg - 1, &seg_q);
                        let to_tip = tip_cur - piv_cur;
                        let to_tgt = target - piv_cur;
                        let lt = to_tip.len();
                        let lg = to_tgt.len();
                        if lt < 1e-9 || lg < 1e-9 {
                            continue;
                        }
                        let u = to_tip * (1.0 / lt);
                        let v = to_tgt * (1.0 / lg);
                        let c = u.cross(v);
                        let cl = c.len();
                        if cl < 1e-12 {
                            continue;
                        }
                        let rot_ax = c * (1.0 / cl);
                        let ang = u.dot(v).clamp(-1.0, 1.0).acos().min(0.6);
                        let mut parent_q = [1.0, 0.0, 0.0, 0.0];
                        for &sq in &seg_q[..k] {
                            parent_q = q_mul(parent_q, sq);
                        }
                        let parent_inv = [parent_q[0], -parent_q[1], -parent_q[2], -parent_q[3]];
                        let local_ax = q_rotate(parent_inv, rot_ax);
                        seg_q[k] = q_mul(q_axis_angle(local_ax, ang), seg_q[k]);
                    }
                }
                for &i in affected {
                    let d = (verts[i] - center).len();
                    if d < radius {
                        let w = falloff.evaluate_hardness(d, radius, hardness);
                        let tier = tier_of(i);
                        let mut pos = verts[i];
                        for k in (0..=tier).rev() {
                            let qk = q_pow(seg_q[k], w);
                            pos = pivots[k] + q_rotate(qk, pos - pivots[k]);
                        }
                        updates.push((i, pos - verts[i]));
                    }
                }
            } else {
                let seg_share = 1.0 / nseg as f64;
                for &i in affected {
                    let d = (verts[i] - center).len();
                    if d < radius {
                        let w = falloff.evaluate_hardness(d, radius, hardness);
                        let ang = max_angle * w;
                        let tier = tier_of(i);
                        let mut pos = verts[i];
                        for &piv in &pivots[..=tier] {
                            pos = rotate_about(pos, piv, axis, ang * seg_share);
                        }
                        updates.push((i, pos - verts[i]));
                    }
                }
            }
        }
        SculptPoseMode::ScaleTranslate => {
            let s_fac = 1.0 + max_angle * 0.5;
            for &i in affected {
                let d = (verts[i] - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, hardness);
                    let rel = verts[i] - center;
                    let np = center + rel * (1.0 + (s_fac - 1.0) * w) + limb * (max_angle * radius * 0.25 * w);
                    updates.push((i, np - verts[i]));
                }
            }
        }
        SculptPoseMode::SquashStretch => {
            let stretch = (1.0 + max_angle * 0.5).max(0.2);
            let squash = 1.0 / stretch.sqrt();
            for &i in affected {
                let d = (verts[i] - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, hardness);
                    let rel = verts[i] - center;
                    let along = limb * rel.dot(limb);
                    let perp = rel - along;
                    let s_a = 1.0 + (stretch - 1.0) * w;
                    let s_p = 1.0 + (squash - 1.0) * w;
                    let np = center + along * s_a + perp * s_p;
                    updates.push((i, np - verts[i]));
                }
            }
        }
    }
    updates
}

fn sculpt_trim_boolean(
    mesh: &PolyMesh,
    center: Vec3,
    plane_n: Vec3,
    radius: f64,
    trim_mode: SculptTrimMode,
    trim_depth: f64,
    op_id: u32,
) -> PolyMesh {
    let n = if plane_n.len_sq() > 1e-12 {
        plane_n.normalized()
    } else {
        Vec3::Z
    };
    let max_ahead = mesh
        .verts
        .iter()
        .map(|p| (*p - center).dot(n))
        .fold(0.0f64, f64::max);
    let depth = if trim_depth.is_finite() && trim_depth > 1e-6 {
        trim_depth
    } else {
        (max_ahead + radius.max(0.25) + 0.1).max(0.1)
    };
    let helper = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let u = helper.cross(n).normalized();
    let v = n.cross(u).normalized();
    let mut cutter = PolyMesh::new();
    let segs = 24usize;
    let r_poly = radius / (std::f64::consts::PI / segs as f64).cos();
    let mut bot_ring = Vec::with_capacity(segs);
    let mut top_ring = Vec::with_capacity(segs);
    for k in 0..segs {
        let th = std::f64::consts::TAU * (k as f64) / (segs as f64);
        let radial = u * (r_poly * th.cos()) + v * (r_poly * th.sin());
        bot_ring.push(cutter.add_vert(center + radial));
    }
    for k in 0..segs {
        let th = std::f64::consts::TAU * (k as f64) / (segs as f64);
        let radial = u * (r_poly * th.cos()) + v * (r_poly * th.sin());
        top_ring.push(cutter.add_vert(center + radial + n * depth));
    }
    let bot_rev: Vec<usize> = bot_ring.iter().copied().rev().collect();
    cutter.add_face(bot_rev, op_id, None);
    cutter.add_face(top_ring.clone(), op_id, None);
    for k in 0..segs {
        let kn = (k + 1) % segs;
        cutter.add_face(vec![bot_ring[k], bot_ring[kn], top_ring[kn], top_ring[k]], op_id, None);
    }

    if trim_mode == SculptTrimMode::Join {
        let mut out = mesh.clone();
        out.append_mesh(&cutter);
        return out;
    }
    let op = match trim_mode {
        SculptTrimMode::Difference => crate::core::csg::boolean::BoolOp::Difference,
        SculptTrimMode::Union => crate::core::csg::boolean::BoolOp::Union,
        SculptTrimMode::Join => unreachable!(),
    };
    let opts = crate::core::csg::boolean::BoolOptions {
        solver: crate::core::csg::boolean::BoolSolver::Auto,
        hole_tolerant: true,
        ..Default::default()
    };
    match crate::core::csg::boolean::boolean_op_opts(mesh, &cutter, op, None, op_id, opts) {
        Ok(res) if !res.faces.is_empty() => res,
        _ => {
            if trim_mode == SculptTrimMode::Difference {
                trim_mesh_plane(mesh, center, n, radius, op_id)
            } else {
                let mut out = mesh.clone();
                out.append_mesh(&cutter);
                out
            }
        }
    }
}

fn sync_sculpt_active_color_layer(out: &mut PolyMesh) {
    if let Some(ref active) = out.active_color_layer.clone() {
        let rows: Vec<Vec<[f32; 4]>> = out.faces.iter().map(|f| f.colors.clone()).collect();
        out.color_layers.insert(active.clone(), rows);
    }
}

fn sculpt_paint_colors(
    out: &mut PolyMesh,
    in_affected: &[bool],
    center: Vec3,
    radius: f64,
    strength: f64,
    falloff: SculptFalloff,
    hardness: f64,
    color: [f32; 4],
) {
    let nv = out.verts.len();
    let eff_color = if strength < 0.0 {
        [1.0 - color[0], 1.0 - color[1], 1.0 - color[2], color[3]]
    } else {
        color
    };
    let s = strength.abs().clamp(0.0, 1.0);
    let mut vw = vec![0.0f32; nv];
    for i in 0..nv {
        if !in_affected[i] {
            continue;
        }
        let d = (out.verts[i] - center).len();
        if d < radius {
            vw[i] = (falloff.evaluate_hardness(d, radius, hardness) * s).clamp(0.0, 1.0) as f32;
        }
    }
    for face in &mut out.faces {
        if face.colors.len() != face.verts.len() {
            face.colors = vec![[1.0, 1.0, 1.0, 1.0]; face.verts.len()];
        }
        for (ci, &vi) in face.verts.iter().enumerate() {
            if vi < nv && vw[vi] > 0.0 {
                let t = vw[vi];
                for ch in 0..4 {
                    face.colors[ci][ch] = face.colors[ci][ch] + (eff_color[ch] - face.colors[ci][ch]) * t;
                }
            }
        }
    }
    sync_sculpt_active_color_layer(out);
}

fn sculpt_color_blur_smear(
    out: &mut PolyMesh,
    in_affected: &[bool],
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    falloff: SculptFalloff,
    hardness: f64,
    smear: bool,
) {
    let nv = out.verts.len();
    let sign = if strength < 0.0 { -1.0 } else { 1.0 };
    let s = strength.abs().clamp(0.0, 1.0);
    let mut vcol = vec![[0.0f64; 4]; nv];
    let mut vcnt = vec![0.0f64; nv];
    for face in &out.faces {
        let has_cols = face.colors.len() == face.verts.len();
        for (ci, &vi) in face.verts.iter().enumerate() {
            if vi < nv {
                let c = if has_cols {
                    face.colors[ci]
                } else {
                    [1.0, 1.0, 1.0, 1.0]
                };
                for ch in 0..4 {
                    vcol[vi][ch] += c[ch] as f64;
                }
                vcnt[vi] += 1.0;
            }
        }
    }
    for i in 0..nv {
        if vcnt[i] > 0.0 {
            for ch in 0..4 {
                vcol[i][ch] /= vcnt[i];
            }
        } else {
            vcol[i] = [1.0, 1.0, 1.0, 1.0];
        }
    }
    let adj = sculpt_adjacency(out);
    let stroke = (if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X }) * sign;
    let mut next_col = vcol.clone();
    for i in 0..nv {
        if !in_affected[i] || adj[i].is_empty() {
            continue;
        }
        let d = (out.verts[i] - center).len();
        if d >= radius {
            continue;
        }
        let w = falloff.evaluate_hardness(d, radius, hardness);
        let mut avg = [0.0f64; 4];
        let mut wsum = 0.0f64;
        for &nb in &adj[i] {
            let wt = if smear {
                let diff = out.verts[i] - out.verts[nb];
                let edge = if diff.len_sq() > 1e-24 { diff.normalized() } else { Vec3::ZERO };
                edge.dot(stroke).max(0.05)
            } else {
                1.0
            };
            wsum += wt;
            for ch in 0..4 {
                avg[ch] += vcol[nb][ch] * wt;
            }
        }
        if wsum > 1e-12 {
            let t = s * w;
            for ch in 0..4 {
                let target = avg[ch] / wsum;
                next_col[i][ch] = (vcol[i][ch] + (target - vcol[i][ch]) * t).clamp(0.0, 1.0);
            }
        }
    }
    for face in &mut out.faces {
        if face.colors.len() != face.verts.len() {
            face.colors = vec![[1.0, 1.0, 1.0, 1.0]; face.verts.len()];
        }
        for (ci, &vi) in face.verts.iter().enumerate() {
            if vi < nv && in_affected[vi] && (out.verts[vi] - center).len() < radius {
                for ch in 0..4 {
                    face.colors[ci][ch] = next_col[vi][ch] as f32;
                }
            }
        }
    }
    sync_sculpt_active_color_layer(out);
}

fn sculpt_ray_hit_mesh(target: &PolyMesh, origin: Vec3, dir: Vec3) -> Option<(f64, Vec3)> {
    let mut best: Option<(f64, Vec3)> = None;
    for face in &target.faces {
        let m = face.verts.len();
        if m < 3 {
            continue;
        }
        for k in 1..m - 1 {
            let (a, b, c) = (
                target.verts[face.verts[0]],
                target.verts[face.verts[k]],
                target.verts[face.verts[k + 1]],
            );
            let e1 = b - a;
            let e2 = c - a;
            let pvec = dir.cross(e2);
            let det = e1.dot(pvec);
            if det.abs() < 1e-15 {
                continue;
            }
            let inv = 1.0 / det;
            let tvec = origin - a;
            let u = tvec.dot(pvec) * inv;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let qvec = tvec.cross(e1);
            let v = dir.dot(qvec) * inv;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = e2.dot(qvec) * inv;
            if t >= 0.0 && t.is_finite() && best.as_ref().is_none_or(|(bd, _)| t < *bd) {
                best = Some((t, origin + dir * t));
            }
        }
    }
    best
}

fn deform_sculpt_inner(
    mesh: &PolyMesh,
    mode: SculptMode,
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    subdivs: usize,
    params: &SculptParams<'_>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let falloff = params.falloff;
    let boundary_deform = params.boundary_deform;
    let elastic_deform = params.elastic_deform;
    let pose_mode = params.pose_mode;
    let pose_target = params.pose_target;
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("sculpt: empty mesh".into());
    }
    if !radius.is_finite() || radius <= 1e-6 {
        return Err(format!(
            "sculpt: radius must be finite and > 0 (got {radius})"
        ));
    }
    if !strength.is_finite() {
        return Err(format!("sculpt: strength must be finite (got {strength})"));
    }
    // Audit D24: 0 selects the Blender default pinch factor 0.5;
    // any other value must be finite and within [0, 1].
    let crease_pinch = match params.crease_pinch_factor {
        pf if pf.is_nan() => {
            return Err("[CHECK] sculpt crease_pinch_factor must be finite".into());
        }
        pf if pf < 0.0 || pf > 1.0 => {
            return Err(format!(
                "[CHECK] sculpt crease_pinch_factor {pf} must be within 0..=1 (0 selects the Blender default 0.5)"
            ));
        }
        pf if pf == 0.0 => 0.5,
        pf => pf,
    };
    let mut out = if subdivs > 0 {
        crate::ops::subsurf_catmull_clark(mesh, subdivs, op_id)
    } else {
        mesh.clone()
    };

    let normals = compute_area_weighted_vertex_normals(&out);
    // Local affected-set lookup (kernel parity §9): brush loops below skip
    // vertices outside the affected set instead of rescanning the whole mesh
    // per dab. SnakeHook reaches 1.5x radius, so it queries the larger sphere.
    // Elastic deform still relaxes globally by design (its displacement field
    // propagates beyond the radius, as in Blender).
    let query_radius = if mode == SculptMode::SnakeHook
        || (matches!(mode, SculptMode::Cloth | SculptMode::ClothFold)
            && resolve_cloth_deform(mode, params.cloth_deform) == SculptClothDeform::SnakeHook)
    {
        radius * 1.5
    } else {
        radius
    };
    let affected = sculpt_affected_indices(&out.verts, center, query_radius);
    let mut in_affected = vec![false; out.verts.len()];
    for &i in &affected {
        in_affected[i] = true;
    }
    match mode {
        SculptMode::Inflate => {
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    *v = *v + normals[i] * (strength * w);
                }
            }
        }
        SculptMode::Grab => {
            let delta = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    *v = *v + delta * (strength * w);
                }
            }
        }
        SculptMode::Pinch => {
            let s = strength.clamp(-0.95, 0.95);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    *v = *v + (center - *v) * (s * w);
                }
            }
        }
        SculptMode::Flatten => {
            let plane_n = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                let mut sum = Vec3::ZERO;
                for (i, v) in out.verts.iter().enumerate() {
                    if !in_affected[i] {
                        continue;
                    }
                    let d = (*v - center).len();
                    if d < radius {
                        sum = sum + normals[i] * falloff.evaluate_hardness(d, radius, params.hardness);
                    }
                }
                if sum.len_sq() > 1e-12 {
                    sum.normalized()
                } else {
                    Vec3::Z
                }
            };
            let s = strength.clamp(-1.0, 1.0);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let signed = (*v - center).dot(plane_n);
                    if plane_within_bounds(signed, params) {
                        *v = *v - plane_n * (signed * s * w);
                    }
                }
            }
        }
        SculptMode::Crease => {
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let pinch = (center - *v) * (crease_pinch * strength.abs().min(0.85) * w);
                    let indent = normals[i] * (-strength * w);
                    *v = *v + pinch + indent;
                }
            }
        }
        SculptMode::Smooth => {
            if strength < 0.0 {
                // Blender dispatch: inverted Smooth = Enhance Details
                // (audit D3: negative strength must not still smooth).
                let orig = out.verts.clone();
                let adjacency = sculpt_adjacency(&out);
                let s = (-strength).clamp(0.0, 1.0);
                for i in 0..out.verts.len() {
                    if !in_affected[i] || adjacency[i].is_empty() {
                        continue;
                    }
                    let d = (orig[i] - center).len();
                    if d >= radius {
                        continue;
                    }
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let mut avg = Vec3::ZERO;
                    for &ni in &adjacency[i] {
                        avg = avg + orig[ni];
                    }
                    avg = avg * (1.0 / adjacency[i].len() as f64);
                    out.verts[i] = orig[i] + (orig[i] - avg) * (s * w);
                }
            } else {
                // Localized Taubin smooth over `affected` vertices only (`G-D-02`, O(|affected|)).
                let s = strength.clamp(0.0, 1.0);
                let count = (s * 4.0) as usize;
                let last = 4.0 * (s - count as f64 / 4.0);
                let mut factors: Vec<f64> = vec![1.0; count];
                factors.push(last);
                let adjacency = sculpt_adjacency(&out);
                for f in factors {
                    if f <= 0.0 {
                        continue;
                    }
                    let orig = out.verts.clone();
                    let mut mid = orig.clone();
                    for &i in &affected {
                        if adjacency[i].is_empty() {
                            continue;
                        }
                        let mut avg = Vec3::ZERO;
                        for &ni in &adjacency[i] {
                            avg = avg + orig[ni];
                        }
                        avg = avg * (1.0 / adjacency[i].len() as f64);
                        mid[i] = orig[i] + (avg - orig[i]) * 0.5;
                    }
                    for &i in &affected {
                        if adjacency[i].is_empty() {
                            continue;
                        }
                        let d = (orig[i] - center).len();
                        let w = falloff.evaluate_hardness(d, radius, params.hardness);
                        let mut avg = Vec3::ZERO;
                        for &ni in &adjacency[i] {
                            avg = avg + mid[ni];
                        }
                        avg = avg * (1.0 / adjacency[i].len() as f64);
                        let taubin = mid[i] + (avg - mid[i]) * (-0.53);
                        out.verts[i] = orig[i] + (taubin - orig[i]) * (w * f);
                    }
                }
            }
        }
        SculptMode::ClayStrips => {
            // Compute weighted brush plane normal + fill shallow plateau with squared falloff
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * falloff.evaluate(d, radius);
                }
            }
            let plane_n = if sum_n.len_sq() > 1e-12 {
                sum_n.normalized()
            } else {
                Vec3::Z
            };
            let target_h = strength;
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    let cur_h = (*v - center).dot(plane_n);
                    let delta = (target_h - cur_h) * (0.65 * w);
                    *v = *v + plane_n * delta;
                }
            }
        }
        SculptMode::Layer => {
            // Clamped height-step plateau relative to persistent base when available.
            let max_h = strength.abs();
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let ref_p = params.rest_verts.map(|rv| rv[i]).unwrap_or(*v);
                let d = (ref_p - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    let target_h = (strength * w).clamp(-max_h, max_h);
                    let n_use = params.rest_normals.map(|rn| rn[i]).unwrap_or(normals[i]);
                    if let Some(rv) = params.rest_verts {
                        let cur_h = (*v - rv[i]).dot(n_use);
                        let next_h = if strength >= 0.0 {
                            cur_h.max(target_h)
                        } else {
                            cur_h.min(target_h)
                        };
                        *v = rv[i] + n_use * next_h;
                    } else {
                        *v = *v + n_use * target_h;
                    }
                }
            }
        }
        SculptMode::Cloth | SculptMode::ClothFold => {
            let deform_kind = resolve_cloth_deform(mode, params.cloth_deform);
            let edges = collect_cloth_rest_edges(&out);
            let solved = cloth_deform_solve_stateful(
                &out,
                &normals,
                &in_affected,
                center,
                radius,
                strength,
                dir,
                falloff,
                deform_kind,
                params.cloth_sim_steps,
                params.cloth_damping,
                params.cloth_pin_boundary,
                &edges,
                None,
            );
            out.verts = solved;
        }
        SculptMode::MultiplaneScrape => {
            // Dual-plane bevel/scrape around a ridge angle around stroke direction
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * falloff.evaluate(d, radius);
                }
            }
            let base_n = if sum_n.len_sq() > 1e-12 {
                sum_n.normalized()
            } else {
                Vec3::Z
            };
            let axis = if dir.len_sq() > 1e-12 {
                orthogonal_tangent(base_n, dir)
            } else {
                orthogonal_tangent(base_n, Vec3::Z)
            };
            let side_dir = base_n.cross(axis).normalized();
            let s = strength.abs().clamp(0.0, 1.0);
            let tilt = if params.scrape_angle_deg > 0.0 {
                params.scrape_angle_deg.clamp(1.0, 85.0).to_radians().sin()
            } else {
                0.45
            };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    let rel = *v - center;
                    let side = rel.dot(side_dir);
                    let plane_n = (base_n + side_dir * (tilt * side.signum())).normalized();
                    let signed = rel.dot(plane_n);
                    if signed > 0.0 {
                        *v = *v - plane_n * (signed * s * w);
                    }
                }
            }
        }
        SculptMode::SnakeHook => {
            // Extended-falloff pull along normalized stroke direction (D14/D26).
            let delta = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
            let eff_radius = radius * 1.5;
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < eff_radius {
                    let w = falloff.evaluate_hardness(d, eff_radius, params.hardness);
                    *v = *v + delta * (strength * w);
                }
            }
        }
        SculptMode::Thumb => {
            // Push perpendicular to the stroke direction, around the average normal.
            let stroke_dir = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                Vec3::X
            };
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * falloff.evaluate(d, radius);
                }
            }
            let avg_n = if sum_n.len_sq() > 1e-12 {
                sum_n.normalized()
            } else {
                Vec3::Z
            };
            let push_dir = avg_n.cross(stroke_dir);
            let push_dir = if push_dir.len_sq() > 1e-12 {
                push_dir.normalized()
            } else {
                Vec3::Y
            };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    *v = *v + push_dir * (strength * w);
                }
            }
        }
        SculptMode::Pose => {
            let adj = sculpt_adjacency(&out);
            let updates = sculpt_pose_displacements(
                &out.verts,
                &out.faces,
                &normals,
                &affected,
                &in_affected,
                &adj,
                center,
                radius,
                strength,
                dir,
                falloff,
                params.hardness,
                pose_mode,
                pose_target,
                params.pose_origin,
            );
            for (i, disp) in updates {
                out.verts[i] = out.verts[i] + disp;
            }
        }
        SculptMode::SlideRelax => {
            // Tangential relaxation: neighbor-average displacement projected off the normal.
            let orig = out.verts.clone();
            let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); orig.len()];
            for face in &out.faces {
                let m = face.verts.len();
                for i in 0..m {
                    adjacency[face.verts[i]].push(face.verts[(i + 1) % m]);
                    adjacency[face.verts[(i + 1) % m]].push(face.verts[i]);
                }
            }
            for i in 0..out.verts.len() {
                if !in_affected[i] {
                    continue;
                }
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let avg: Vec3 = adjacency[i]
                    .iter()
                    .map(|&ni| orig[ni])
                    .fold(Vec3::ZERO, |a, b| a + b)
                    * (1.0 / adjacency[i].len() as f64);
                let delta = avg - orig[i];
                let tangential = delta - normals[i] * delta.dot(normals[i]);
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                out.verts[i] = orig[i] + tangential * (strength.clamp(-1.0, 1.0) * w);
            }
        }
        SculptMode::DrawSharp => {
            // Inflate plus a center pinch for a sharp ridge, honoring `falloff` (D14).
            let s = strength.clamp(-0.95, 0.95);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let pinch = (center - *v) * (0.35 * s * w);
                    *v = *v + normals[i] * (s * w) + pinch;
                }
            }
        }
        SculptMode::Rotate => {
            // Rotate the falloff region around the stroke-direction axis (Rotate brush).
            let axis = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                Vec3::Z
            };
            let max_angle = strength.clamp(-1.5, 1.5);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    let angle = max_angle * w;
                    let rel = *v - center;
                    let (s, c) = angle.sin_cos();
                    *v =
                        center + rel * c + axis.cross(rel) * s + axis * (rel.dot(axis) * (1.0 - c));
                }
            }
        }
        SculptMode::Boundary => {
            // Blender boundary brush, Bend deformation (`sculpt_boundary.cc`,
            // kernel parity K11): find the closest boundary vertex to the
            // brush seed (topological flood fill), propagate along the
            // boundary ring with Blender's stop rules (corners where a
            // vertex has >2 boundary neighbors, or ≤2 neighbors total, stop
            // expansion), assign every affected vertex to its nearest ring
            // vertex, then bend interior vertices around their assigned
            // boundary pivot: axis = normalize(cross(pos[orig]-pos[i],
            // normal[i])), angle = π · (strength/radius) · falloff.
            // Ring vertices are pivots and stay fixed. No boundary within
            // the brush radius -> mesh unchanged (Blender: "No active
            // boundary under the cursor").
            let nv = out.verts.len();
            let orig = out.verts.clone();
            let mut edge_faces: std::collections::BTreeMap<(usize, usize), usize> =
                std::collections::BTreeMap::new();
            let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); nv];
            for face in &out.faces {
                let m = face.verts.len();
                for i in 0..m {
                    let a = face.verts[i];
                    let b = face.verts[(i + 1) % m];
                    let key = if a < b { (a, b) } else { (b, a) };
                    *edge_faces.entry(key).or_insert(0) += 1;
                    adjacency[a].push(b);
                    adjacency[b].push(a);
                }
            }
            for adj in adjacency.iter_mut() {
                adj.sort_unstable();
                adj.dedup();
            }
            let mut is_boundary = vec![false; nv];
            for ((a, b), count) in &edge_faces {
                if *count == 1 {
                    is_boundary[*a] = true;
                    is_boundary[*b] = true;
                }
            }
            // Seed: affected vertex nearest the brush center.
            let seed = (0..nv)
                .filter(|&i| in_affected[i])
                .min_by(|&a, &b| {
                    (orig[a] - center)
                        .len_sq()
                        .total_cmp(&(orig[b] - center).len_sq())
                });
            if let Some(seed) = seed {
                // Closest boundary vertex by topological steps (BFS),
                // expanding only within brush radius of the seed position.
                let seed_pos = orig[seed];
                let radius_sq = radius * radius;
                let mut steps = vec![usize::MAX; nv];
                let mut queue = std::collections::VecDeque::new();
                steps[seed] = 0;
                queue.push_back(seed);
                let mut closest_boundary: Option<usize> = if is_boundary[seed] {
                    Some(seed)
                } else {
                    None
                };
                while let Some(v) = queue.pop_front() {
                    for &nb in &adjacency[v] {
                        if steps[nb] != usize::MAX {
                            continue;
                        }
                        if (orig[nb] - seed_pos).len_sq() >= radius_sq {
                            continue;
                        }
                        steps[nb] = steps[v] + 1;
                        if is_boundary[nb]
                            && closest_boundary.is_none_or(|cb| steps[nb] < steps[cb])
                        {
                            closest_boundary = Some(nb);
                        }
                        queue.push_back(nb);
                    }
                }
                if let Some(bseed) = closest_boundary {
                    let editable = |v: usize| -> bool {
                        // Blender check_counts: >2 neighbors and <=2 of
                        // them boundary, else propagation stops here.
                        let ncount = adjacency[v].len();
                        let bcount = adjacency[v].iter().filter(|&&nb| is_boundary[nb]).count();
                        ncount > 2 && bcount <= 2
                    };
                    // Ring propagation along boundary verts only.
                    let mut in_ring = vec![false; nv];
                    let mut ring: Vec<usize> = Vec::new();
                    let mut queue = std::collections::VecDeque::new();
                    in_ring[bseed] = true;
                    ring.push(bseed);
                    queue.push_back(bseed);
                    while let Some(v) = queue.pop_front() {
                        if !editable(v) {
                            continue;
                        }
                        for &nb in &adjacency[v] {
                            if is_boundary[nb] && !in_ring[nb] {
                                in_ring[nb] = true;
                                ring.push(nb);
                                queue.push_back(nb);
                            }
                        }
                    }
                    // Assignment: multi-source BFS from the ring (nearest
                    // ring vertex by topological steps) over affected verts.
                    let mut assigned = vec![usize::MAX; nv];
                    let mut queue = std::collections::VecDeque::new();
                    for &rv in &ring {
                        assigned[rv] = rv;
                        queue.push_back(rv);
                    }
                    while let Some(v) = queue.pop_front() {
                        for &nb in &adjacency[v] {
                            if assigned[nb] == usize::MAX && in_affected[nb] {
                                assigned[nb] = assigned[v];
                                queue.push_back(nb);
                            }
                        }
                    }
                    let angle_scale = std::f64::consts::PI * (strength / radius.max(1e-9));
                    if boundary_deform == SculptBoundaryDeform::Bend {
                    for i in 0..nv {
                        let o = assigned[i];
                        if o == usize::MAX || o == i || !in_affected[i] {
                            continue;
                        }
                        let d = (orig[i] - center).len();
                        if d >= radius {
                            continue;
                        }
                        let dir_to_orig = orig[o] - orig[i];
                        if dir_to_orig.len_sq() < 1e-24 {
                            continue;
                        }
                        let axis_raw = dir_to_orig.cross(normals[i]);
                        if axis_raw.len_sq() < 1e-24 {
                            continue;
                        }
                        let axis = axis_raw.normalized();
                        let angle = angle_scale * falloff.evaluate(d, radius);
                        let rel = orig[i] - orig[o];
                        let (s, c) = angle.sin_cos();
                        out.verts[i] = orig[o] + rel * c + axis.cross(rel) * s
                            + axis * (rel.dot(axis) * (1.0 - c));
                    }
                    } else {
                        // Expand / Inflate / Grab / Twist / Smooth: Blender's
                        // `calc_*_position` deformations (`sculpt_boundary.cc`)
                        // applied to assigned non-ring affected verts with the
                        // dab falloff as the per-vertex factor (ring pivots stay
                        // fixed, as in the Bend path above).
                        let mut twist_pivot = Vec3::ZERO;
                        for &rv in &ring {
                            twist_pivot = twist_pivot + orig[rv];
                        }
                        if !ring.is_empty() {
                            twist_pivot = twist_pivot * (1.0 / ring.len() as f64);
                        }
                        let twist_axis_raw = twist_pivot - orig[bseed];
                        let twist_ok = twist_axis_raw.len_sq() > 1e-24;
                        let twist_axis = if twist_ok { twist_axis_raw.normalized() } else { Vec3::Z };
                        let smooth_blend = strength.clamp(0.0, 1.0);
                        for i in 0..nv {
                            let o = assigned[i];
                            if o == usize::MAX || o == i || !in_affected[i] {
                                continue;
                            }
                            let d = (orig[i] - center).len();
                            if d >= radius {
                                continue;
                            }
                            let w = falloff.evaluate(d, radius);
                            if boundary_deform == SculptBoundaryDeform::Twist {
                                if !twist_ok {
                                    continue;
                                }
                                let angle = std::f64::consts::PI * (strength / radius.max(1e-9)) * w;
                                let rel = orig[i] - twist_pivot;
                                let (s, c) = angle.sin_cos();
                                out.verts[i] = twist_pivot + rel * c + twist_axis.cross(rel) * s
                                    + twist_axis * (rel.dot(twist_axis) * (1.0 - c));
                                continue;
                            }
                            let disp = match boundary_deform {
                                SculptBoundaryDeform::Expand => {
                                    let to_pivot = orig[o] - orig[i];
                                    if to_pivot.len_sq() < 1e-24 {
                                        Vec3::ZERO
                                    } else {
                                        to_pivot.normalized() * (strength * w)
                                    }
                                }
                                SculptBoundaryDeform::Inflate => normals[i] * (strength * w),
                                SculptBoundaryDeform::Grab => {
                                    let gdir = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
                                    gdir * (strength * w)
                                }
                                SculptBoundaryDeform::Smooth => {
                                    let mut avg = Vec3::ZERO;
                                    let mut cnt = 0usize;
                                    for &nb in &adjacency[i] {
                                        avg = avg + orig[nb];
                                        cnt += 1;
                                    }
                                    if cnt == 0 {
                                        Vec3::ZERO
                                    } else {
                                        (avg * (1.0 / cnt as f64) - orig[i]) * (smooth_blend * w)
                                    }
                                }
                                _ => Vec3::ZERO,
                            };
                            out.verts[i] = orig[i] + disp;
                        }
                    }
                }
            }
        }
        SculptMode::Fill => {
            // Build up toward an absolute target height along the average brush normal.
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * falloff.evaluate(d, radius);
                }
            }
            let plane_n = if sum_n.len_sq() > 1e-12 {
                sum_n.normalized()
            } else {
                Vec3::Z
            };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let cur_h = (*v - center).dot(plane_n);
                    let delta = strength - cur_h;
                    if delta > 0.0 && plane_within_bounds(cur_h, params) {
                        *v = *v + plane_n * (delta * 0.65 * w);
                    }
                }
            }
        }
        SculptMode::Draw => {
            // Draw: inflate along normals honoring `falloff` (D14).
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    *v = *v + normals[i] * (strength * w);
                }
            }
        }
        SculptMode::ElasticDeform => {
            let delta = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
            let nu = 0.4f64;
            let ka = 1.0f64;
            let kb = ka / (4.0 * (1.0 - nu));
            let rs = radius.max(1e-12);
            // Regularized Kelvinlet (formula 6) at regularization `rs_i`.
            let kelvin_at = |r: f64, rs_i: f64| -> f64 {
                let re = (r * r + rs_i * rs_i).sqrt();
                (ka - kb) / re + (kb * r * r) / re.powi(3) + (ka * rs_i * rs_i) / (2.0 * re.powi(3))
            };
            let orig = out.verts.clone();
            match elastic_deform {
                SculptElasticDeform::Grab
                | SculptElasticDeform::GrabBiscale
                | SculptElasticDeform::GrabTriscale => {
                    // Blender `BKE_kelvinlet_init_params`: radius_scaled
                    // cumulative factors 1, 2, 2. The fade is normalized
                    // by its center value so the dab center displaces by
                    // exactly `strength` along `dir` (mu and the `c`
                    // factor cancel under this normalization, as before).
                    let rs_scaled = [rs, rs * 2.0, rs * 4.0];
                    let kc = 2.0 * (3.0 * ka - 2.0 * kb);
                    let fade = |r: f64| -> f64 {
                        match elastic_deform {
                            SculptElasticDeform::GrabBiscale => {
                                let u = kelvin_at(r, rs_scaled[0]) - kelvin_at(r, rs_scaled[1]);
                                u * kc / (1.0 / rs_scaled[0] - 1.0 / rs_scaled[1])
                            }
                            SculptElasticDeform::GrabTriscale => {
                                let sq = |i: usize| rs_scaled[i] * rs_scaled[i];
                                let w1 = -((sq(2) - sq(0)) / (sq(2) - sq(1)));
                                let w2 = (sq(1) - sq(0)) / (sq(2) - sq(1));
                                let u = kelvin_at(r, rs_scaled[0])
                                    + w1 * kelvin_at(r, rs_scaled[1])
                                    + w2 * kelvin_at(r, rs_scaled[2]);
                                let denom = 1.0 / rs_scaled[0] + w1 / rs_scaled[1] + w2 / rs_scaled[2];
                                u * kc / denom
                            }
                            _ => kelvin_at(r, rs_scaled[0]),
                        }
                    };
                    let f0 = fade(0.0);
                    for i in 0..out.verts.len() {
                        let r = (orig[i] - center).len();
                        let f = if f0 > 0.0 { fade(r) / f0 } else { 0.0 };
                        out.verts[i] = orig[i] + delta * (strength * f);
                    }
                }
                SculptElasticDeform::Scale | SculptElasticDeform::Twist => {
                    // Blender mu = 1 (`BKE_kelvinlet_init_params`):
                    // a = 1/(4*pi), b = a/(4*(1-nu)), c = 2*(3a-2b).
                    // Our dab `strength` maps to Blender's force f
                    // directly (Blender: |grab_delta| * mouse-dir sign *
                    // bstrength); negative strength inverts the field.
                    let a = 1.0 / (4.0 * std::f64::consts::PI);
                    let b = a / (4.0 * (1.0 - nu));
                    let c = 2.0 * (3.0 * a - 2.0 * b);
                    let brush_normal =
                        sculpt_avg_normal(&orig, &normals, &affected, center, radius, falloff);
                    let field = |p: Vec3| -> Vec3 {
                        let rv = p - center;
                        let re = (rv.len_sq() + rs * rs).sqrt();
                        let re3 = re * re * re;
                        let re5 = re3 * re * re;
                        if elastic_deform == SculptElasticDeform::Scale {
                            let u = (2.0 * b - a) / re3 + (3.0 * rs * rs) / (2.0 * re5);
                            rv * (u * c * strength)
                        } else {
                            let u = -a / re3 + (3.0 * rs * rs) / (2.0 * re5);
                            brush_normal.cross(rv) * (u * c * strength)
                        }
                    };
                    for i in 0..out.verts.len() {
                        let p0 = orig[i];
                        // RK4 integration over the displacement field
                        // (Blender `sculpt_kelvinet_integrate`; note our k4
                        // stage uses the standard step p0 + k3 where
                        // Blender subtracts the brush location again).
                        let k1 = field(p0);
                        let k2 = field(p0 + k1 * 0.5);
                        let k3 = field(p0 + k2 * 0.5);
                        let k4 = field(p0 + k3);
                        let disp = (k1 + k2 * 2.0 + k3 * 2.0 + k4) * (1.0 / 6.0);
                        out.verts[i] = p0 + disp;
                    }
                }
            }
        }
        SculptMode::Nudge => {
            // Tangential grab: normalized stroke direction projected onto tangent plane.
            let stroke = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let tangential = stroke - normals[i] * stroke.dot(normals[i]);
                    *v = *v + tangential * (strength * w);
                }
            }
        }
        SculptMode::Mask => {
            // Blender `brushes/mask.cc`: additive per-vertex mask stored in
            // persistent `.sculpt_mask` (`PolyMesh::sculpt_mask`), clamped 0..1;
            // negative strength erases gradually.
            let nv = out.verts.len();
            if out.sculpt_mask.len() != nv {
                out.sculpt_mask.resize(nv, 0.0);
            }
            let amount = strength.clamp(-1.0, 1.0);
            for i in 0..nv {
                if !in_affected[i] {
                    continue;
                }
                let d = (out.verts[i] - center).len();
                if d < radius {
                    let w = (falloff.evaluate(d, radius) * amount) as f32;
                    out.sculpt_mask[i] = (out.sculpt_mask[i] + w).clamp(0.0, 1.0);
                }
            }
        }
        SculptMode::FaceSets => {
            // Audit D5 residual: paint only faces whose centroid lies
            // within the brush radius, assigning a fresh persistent id
            // (max stored + 1) with a deterministic color per id.
            // Previously the whole connected component of the seed
            // face was recolored and no id was stored.
            if !out.faces.is_empty() {
                let new_id = out.faces.iter().map(|f| f.face_set).max().unwrap_or(0) + 1;
                let hue = (new_id as f64 * 0.618_033_988_75).fract();
                let (r, g, b) = hsv_to_rgb(hue, 0.75, 0.95);
                for face in &mut out.faces {
                    let centroid = face
                        .verts
                        .iter()
                        .fold(Vec3::ZERO, |acc, &vi| acc + out.verts[vi])
                        * (1.0 / face.verts.len().max(1) as f64);
                    if (centroid - center).len() < radius {
                        face.face_set = new_id;
                        face.colors = vec![[r as f32, g as f32, b as f32, 1.0]; face.verts.len()];
                    }
                }
            }
        }
        SculptMode::Clay => {
            // Smooth incremental build-up along vertex normals, squared falloff (Clay),
            // clamped against persistent base when provided so overlapping dabs stay smooth.
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    let inc = strength * w * w;
                    if let Some(rv) = params.rest_verts {
                        let n_use = params.rest_normals.map(|rn| rn[i]).unwrap_or(normals[i]);
                        let cur_h = (*v - rv[i]).dot(n_use);
                        let cap = strength.abs() * 1.5;
                        let target = if strength >= 0.0 {
                            (cur_h + inc).min(cap)
                        } else {
                            (cur_h + inc).max(-cap)
                        };
                        *v = rv[i] + n_use * target;
                    } else {
                        *v = *v + normals[i] * inc;
                    }
                }
            }
        }
        SculptMode::ClayThumb => {
            // Thumb-print push perpendicular to the stroke direction (Clay Thumb):
            // direction is avg-normal × stroke, applied with squared falloff.
            let stroke_dir = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                Vec3::X
            };
            let avg_n = sculpt_avg_normal(&out.verts, &normals, &affected, center, radius, falloff);
            let push_dir = avg_n.cross(stroke_dir);
            let push_dir = if push_dir.len_sq() > 1e-12 {
                push_dir.normalized()
            } else {
                Vec3::Y
            };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    *v = *v + push_dir * (strength * w * w);
                }
            }
        }
        SculptMode::TopologyRake => {
            // Rake topology along the stroke: slide each vertex toward its
            // neighbor most aligned with the stroke direction (BMesh topology rake).
            let stroke = if dir.len_sq() > 1e-12 {
                dir.normalized() * if strength < 0.0 { -1.0 } else { 1.0 }
            } else {
                Vec3::X * if strength < 0.0 { -1.0 } else { 1.0 }
            };
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            let s = strength.abs().clamp(0.0, 1.0);
            for i in 0..out.verts.len() {
                if !in_affected[i] {
                    continue;
                }
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                let tangential = stroke - normals[i] * stroke.dot(normals[i]);
                let tlen = tangential.len();
                if tlen <= 1e-12 {
                    continue;
                }
                let tdir = tangential * (1.0 / tlen);
                let mut best: Option<(f64, Vec3)> = None;
                for &ni in &adjacency[i] {
                    let edge = orig[ni] - orig[i];
                    let elen = edge.len();
                    if elen <= 1e-12 {
                        continue;
                    }
                    let align = edge.dot(tdir) / elen;
                    if best.is_none_or(|(ba, _)| align > ba) {
                        best = Some((align, edge));
                    }
                }
                if let Some((align, edge)) = best {
                    if align > 0.0 {
                        out.verts[i] = orig[i] + edge * (s * w * align.min(1.0));
                    }
                }
            }
        }
        SculptMode::DrawVectorDisplacement => {
            let vd = params
                .vector_displacement
                .filter(|v| v.len() == out.verts.len())
                .ok_or_else(|| {
                    "[CHECK] sculpt DrawVectorDisplacement requires aligned vector_displacement"
                        .to_string()
                })?;
            let updates = sculpt_vdm_displacements(
                &out.verts,
                &normals,
                &affected,
                center,
                radius,
                strength,
                dir,
                falloff,
                vd,
            );
            for (i, disp) in updates {
                out.verts[i] = out.verts[i] + disp;
            }
        }
        SculptMode::EnhanceDetails => {
            // Unsharp-mask detail: amplify (or smooth when negative) deviation from the neighbor average.
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            let s = strength.clamp(-1.0, 1.0);
            for i in 0..out.verts.len() {
                if !in_affected[i] {
                    continue;
                }
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                let mut avg = Vec3::ZERO;
                for &ni in &adjacency[i] {
                    avg = avg + orig[ni];
                }
                avg = avg * (1.0 / adjacency[i].len() as f64);
                out.verts[i] = orig[i] + (orig[i] - avg) * (s * w);
            }
        }
        SculptMode::MultiresDisplacementEraser => {
            let bp = params
                .base_positions
                .filter(|b| b.len() == out.verts.len())
                .ok_or_else(|| {
                    "[CHECK] sculpt MultiresDisplacementEraser requires aligned base_positions"
                        .to_string()
                })?;
            let adj = sculpt_adjacency(&out);
            let updates = sculpt_multires_displacements(
                &out.verts,
                &affected,
                &adj,
                center,
                radius,
                strength,
                dir,
                falloff,
                bp,
                false,
            );
            for (i, disp) in updates {
                out.verts[i] = out.verts[i] + disp;
            }
        }
        SculptMode::MultiresDisplacementSmear => {
            let bp = params
                .base_positions
                .filter(|b| b.len() == out.verts.len())
                .ok_or_else(|| {
                    "[CHECK] sculpt MultiresDisplacementSmear requires aligned base_positions"
                        .to_string()
                })?;
            let adj = sculpt_adjacency(&out);
            let updates = sculpt_multires_displacements(
                &out.verts,
                &affected,
                &adj,
                center,
                radius,
                strength,
                dir,
                falloff,
                bp,
                true,
            );
            for (i, disp) in updates {
                out.verts[i] = out.verts[i] + disp;
            }
        }
        SculptMode::SceneProject => {
            let tgt = params.project_target.ok_or_else(|| {
                "[CHECK] sculpt SceneProject requires project_target mesh".to_string()
            })?;
            let updates = sculpt_scene_project_displacements(
                &out.verts,
                &normals,
                &affected,
                center,
                radius,
                strength,
                dir,
                falloff,
                tgt,
            );
            for (i, disp) in updates {
                out.verts[i] = out.verts[i] + disp;
            }
        }
        SculptMode::SmoothMask => {
            // Vertex-mask blur over persistent `PolyMesh::sculpt_mask`
            // (Blender `smooth_mask.cc`, kernel parity K11).
            let s = strength.abs().clamp(0.0, 1.0);
            let nv = out.verts.len();
            if out.sculpt_mask.len() != nv {
                out.sculpt_mask.resize(nv, 0.0);
            }
            let adjacency = sculpt_adjacency(&out);
            let orig_mask = out.sculpt_mask.clone();
            for i in 0..nv {
                if !in_affected[i] {
                    continue;
                }
                let d = (out.verts[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                let mut seen = std::collections::BTreeSet::new();
                let mut sum = 0.0f64;
                let mut n = 0.0f64;
                for &ni in &adjacency[i] {
                    if seen.insert(ni) {
                        sum += orig_mask[ni] as f64;
                        n += 1.0;
                    }
                }
                if n > 0.0 {
                    out.sculpt_mask[i] =
                        (orig_mask[i] as f64 + (sum / n - orig_mask[i] as f64) * s * w)
                            .clamp(0.0, 1.0) as f32;
                }
            }
        }
        SculptMode::SurfaceSmooth => {
            // Tangential-only smoothing with angle masking (kernel parity K11,
            // Blender surface_smooth): move toward the neighbor average
            // projected onto the tangent plane, weighted by how much the
            // vertex normal faces the brush average normal.
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            let brush_avg = sculpt_avg_normal(&orig, &normals, &affected, center, radius, falloff);
            let s = strength.abs().clamp(0.0, 1.0);
            for i in 0..out.verts.len() {
                if !in_affected[i] {
                    continue;
                }
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                let mut avg = Vec3::ZERO;
                for &ni in &adjacency[i] {
                    avg = avg + orig[ni];
                }
                avg = avg * (1.0 / adjacency[i].len() as f64);
                let delta = avg - orig[i];
                let tangential = delta - normals[i] * delta.dot(normals[i]);
                let facing_raw = normals[i].dot(brush_avg).clamp(0.0, 1.0);
                let facing_t = ((facing_raw - 0.2) / 0.6).clamp(0.0, 1.0);
                let facing = facing_t * facing_t * (3.0 - 2.0 * facing_t);
                out.verts[i] = orig[i] + tangential * (s * w * 0.5 * facing);
            }
        }
        SculptMode::Blur => {
            if params.color_domain {
                sculpt_color_blur_smear(
                    &mut out,
                    &in_affected,
                    center,
                    radius,
                    strength,
                    dir,
                    falloff,
                    params.hardness,
                    false,
                );
            } else {
                // Local neighbor-average smoothing (negative strength enhances).
                let s = strength.clamp(-1.0, 1.0);
                let orig = out.verts.clone();
                let adj = sculpt_adjacency(&out);
                for i in 0..out.verts.len() {
                    if !in_affected[i] || adj[i].is_empty() {
                        continue;
                    }
                    let d = (orig[i] - center).len();
                    if d >= radius {
                        continue;
                    }
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let avg = adj[i].iter().map(|&ni| orig[ni]).fold(Vec3::ZERO, |acc, v| acc + v)
                        * (1.0 / adj[i].len() as f64);
                    out.verts[i] = orig[i] + (avg - orig[i]) * (s * w);
                }
            }
        }
        SculptMode::Blob => {
            // Volume inflation honoring `falloff` (D14).
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    *v = *v + normals[i] * (strength * w);
                }
            }
        }
        SculptMode::Plane => {
            // Project verts toward center plane honoring `plane_height`/`plane_depth` (D15).
            let plane_n = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                let mut sum = Vec3::ZERO;
                for (i, v) in out.verts.iter().enumerate() {
                    if !in_affected[i] {
                        continue;
                    }
                    let d = (*v - center).len();
                    if d < radius {
                        sum = sum + normals[i] * falloff.evaluate_hardness(d, radius, params.hardness);
                    }
                }
                if sum.len_sq() > 1e-12 { sum.normalized() } else { Vec3::Z }
            };
            let s = strength.clamp(-1.0, 1.0);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let signed = (*v - center).dot(plane_n);
                    if plane_within_bounds(signed, params) {
                        *v = *v - plane_n * (signed * s * w);
                    }
                }
            }
        }
        SculptMode::Smear => {
            if params.color_domain {
                sculpt_color_blur_smear(
                    &mut out,
                    &in_affected,
                    center,
                    radius,
                    strength,
                    dir,
                    falloff,
                    params.hardness,
                    true,
                );
            } else {
                let delta = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
                let orig = out.verts.clone();
                let adj = sculpt_adjacency(&out);
                let mut disp = vec![Vec3::ZERO; out.verts.len()];
                for i in 0..out.verts.len() {
                    if !in_affected[i] {
                        continue;
                    }
                    let d = (orig[i] - center).len();
                    if d < radius {
                        disp[i] = delta * (strength * falloff.evaluate_hardness(d, radius, params.hardness));
                    }
                }
                for i in 0..out.verts.len() {
                    if !in_affected[i] {
                        continue;
                    }
                    let mut sum = disp[i];
                    let mut cnt = 1.0f64;
                    for &ni in &adj[i] {
                        sum = sum + disp[ni];
                        cnt += 1.0;
                    }
                    out.verts[i] = orig[i] + sum * (1.0 / cnt);
                }
            }
        }
        SculptMode::Scrape => {
            // One-sided plane scrape honoring `plane_height`/`plane_depth` (D15).
            let plane_n = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                let mut sum = Vec3::ZERO;
                for (i, v) in out.verts.iter().enumerate() {
                    if !in_affected[i] {
                        continue;
                    }
                    let d = (*v - center).len();
                    if d < radius {
                        sum = sum + normals[i] * falloff.evaluate_hardness(d, radius, params.hardness);
                    }
                }
                if sum.len_sq() > 1e-12 { sum.normalized() } else { Vec3::Z }
            };
            let s = strength.clamp(-1.0, 1.0);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let signed = (*v - center).dot(plane_n);
                    if signed > 0.0 && plane_within_bounds(signed, params) {
                        *v = *v - plane_n * (signed * s * w);
                    }
                }
            }
        }
        SculptMode::Trim => {
            // Blender `sculpt_trim.cc`: extruded watertight CSG cutter
            // (Difference/Union/Join).
            let plane_n = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                let mut sum = Vec3::ZERO;
                for (i, v) in out.verts.iter().enumerate() {
                    if !in_affected[i] {
                        continue;
                    }
                    let d = (*v - center).len();
                    if d < radius {
                        sum = sum + normals[i] * falloff.evaluate_hardness(d, radius, params.hardness);
                    }
                }
                if sum.len_sq() > 1e-12 { sum.normalized() } else { Vec3::Z }
            };
            out = sculpt_trim_boolean(
                &out,
                center,
                plane_n,
                radius,
                params.trim_mode,
                params.trim_depth,
                op_id,
            );
        }
        SculptMode::Simplify => {
            // Topology simplification in the brush region (`detail_size` when > 0, else radius ratio; D20).
            let s = strength.abs().clamp(0.0, 1.0);
            if s > 0.0 {
                let min_edge = if params.simplify_detail_size.is_finite()
                    && params.simplify_detail_size > 0.0
                {
                    params.simplify_detail_size * s
                } else {
                    radius * (0.05 + 0.30 * s)
                };
                out = crate::core::shaping::dyntopo::collapse_short_edges(
                    &out,
                    center,
                    radius,
                    min_edge,
                    op_id,
                );
            }
        }
        SculptMode::TopologySlide => {
            // Topology slide (kernel parity K11): slide each vertex along the
            // surface toward its neighbor most aligned with the stroke
            // direction (or reversed when inverted).
            let stroke_dir = (if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                Vec3::X
            }) * if strength < 0.0 { -1.0 } else { 1.0 };
            let s = strength.abs().clamp(0.0, 1.0);
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            for i in 0..out.verts.len() {
                if !in_affected[i] {
                    continue;
                }
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                let tangential = stroke_dir - normals[i] * stroke_dir.dot(normals[i]);
                let tlen = tangential.len();
                if tlen <= 1e-12 {
                    continue;
                }
                let tdir = tangential * (1.0 / tlen);
                let mut best: Option<(f64, Vec3)> = None;
                for &ni in &adjacency[i] {
                    let edge = orig[ni] - orig[i];
                    let elen = edge.len();
                    if elen <= 1e-12 {
                        continue;
                    }
                    let align = edge.dot(tdir) / elen;
                    if best.is_none_or(|(ba, _)| align > ba) {
                        best = Some((align, edge));
                    }
                }
                if let Some((align, edge)) = best {
                    if align > 0.0 {
                        out.verts[i] = orig[i] + edge * (s * w);
                    }
                }
            }
        }
        SculptMode::Paint => {
            sculpt_paint_colors(
                &mut out,
                &in_affected,
                center,
                radius,
                strength,
                falloff,
                params.hardness,
                params.brush_color.unwrap_or([1.0, 0.0, 0.0, 1.0]),
            );
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::primitives::{make_box, make_sphere};

    #[test]
    fn affected_indices_match_brute_force() {
        // >= 4096 verts so the grid path (not the small-mesh fallback) runs.
        let mesh = make_sphere(1.0, 128, 64, 1);
        assert!(mesh.verts.len() >= 4096, "verts={}", mesh.verts.len());
        for (center, radius) in [
            (Vec3::new(0.0, 1.0, 0.0), 0.1),
            (Vec3::new(0.0, 1.0, 0.0), 0.35),
            (Vec3::new(0.3, 0.4, 0.5), 0.75),
            (Vec3::new(0.0, 0.0, 0.0), 2.0),
            (Vec3::new(5.0, 5.0, 5.0), 0.5),
            (Vec3::new(0.0, -1.0, 0.0), 0.001),
        ] {
            let grid = sculpt_affected_indices(&mesh.verts, center, radius);
            let brute: Vec<usize> = (0..mesh.verts.len())
                .filter(|&i| (mesh.verts[i] - center).len() < radius)
                .collect();
            assert_eq!(grid, brute, "center={center:?} radius={radius}");
        }
    }

    #[test]
    fn grab_result_identical_with_grid_lookup() {
        let base = make_sphere(1.0, 128, 64, 1);
        let center = Vec3::new(0.0, 1.0, 0.0);
        let radius = 0.35;
        let dir = Vec3::new(0.0, 2.0, 0.0);
        let strength = 0.5;
        let out = deform_sculpt(
            &base,
            SculptMode::Grab,
            center,
            radius,
            strength,
            dir,
            0,
            1,
        )
        .unwrap();
        let dir_u = dir.normalized();
        let falloff = SculptFalloff::WendlandC2;
        let mut displaced = 0usize;
        for (i, v) in base.verts.iter().enumerate() {
            let d = (*v - center).len();
            let want = if d < radius {
                displaced += 1;
                *v + dir_u * (strength * falloff.evaluate(d, radius))
            } else {
                *v
            };
            assert!(
                (out.verts[i] - want).len() < 1e-12,
                "vert {i}: got {:?} want {want:?} (d={d})",
                out.verts[i]
            );
        }
        assert!(displaced > 50, "expected a real affected region, got {displaced}");
    }

    #[test]
    fn trim_preserves_named_uv_layers_and_corner_normals() {
        // Audit residuals: Trim dropped named UV layers wholesale and left
        // cloned corner_normals at stale length against clipped rings.
        let mut m = make_box(2.0, 2.0, 2.0, 1);
        let mut named: Vec<Vec<[f32; 2]>> = Vec::new();
        for (fi, f) in m.faces.iter_mut().enumerate() {
            f.uvs = (0..f.verts.len()).map(|c| [fi as f32, c as f32]).collect();
            f.corner_normals = (0..f.verts.len())
                .map(|c| Vec3::new(c as f64, fi as f64, 0.0))
                .collect();
            named.push((0..f.verts.len()).map(|c| [100.0 + c as f32, fi as f32]).collect());
        }
        m.uv_layers.insert("UVMap".to_string(), named);
        m.pivot = Some(crate::mesh::Pivot::default());
        let out = trim_mesh_plane(&m, Vec3::ZERO, Vec3::Z, 10.0, 1);
        assert!(!out.faces.is_empty());
        assert!(out.pivot.is_some(), "trim dropped the mesh pivot");
        for f in &out.faces {
            assert_eq!(f.uvs.len(), f.verts.len());
            assert_eq!(
                f.corner_normals.len(),
                f.verts.len(),
                "corner_normals stale after trim"
            );
        }
        let layers = out
            .uv_layers
            .get("UVMap")
            .expect("named uv layer dropped by trim");
        assert_eq!(layers.len(), out.faces.len());
        for (layer, f) in layers.iter().zip(&out.faces) {
            assert_eq!(layer.len(), f.verts.len());
        }
    }

    #[test]
    fn sculpt_subdivs_above_two_are_respected_not_silently_clamped() {
        // Audit residual: deform_sculpt* silently clamped subdivs to 2, so
        // a request for 3+ pre-subdivisions delivered a coarser mesh than
        // asked (mask/rest lengths then validated against the clamped mesh).
        let base = make_sphere(1.0, 12, 8, 1);
        let center = Vec3::new(0.0, 1.0, 0.0);
        let dir = Vec3::new(0.0, 1.0, 0.0);
        let expected3 = crate::ops::subsurf_catmull_clark(&base, 3, 1);
        let out3 = deform_sculpt(
            &base,
            SculptMode::Grab,
            center,
            0.5,
            0.5,
            dir,
            3,
            1,
        )
        .unwrap();
        assert_eq!(out3.verts.len(), expected3.verts.len());
        assert_eq!(out3.faces.len(), expected3.faces.len());
        // Stroke entry point behaves the same.
        let expected4 = crate::ops::subsurf_catmull_clark(&base, 4, 1);
        let out4 = deform_sculpt_stroke(
            &base,
            SculptMode::Grab,
            &[center],
            0.5,
            0.5,
            dir,
            4,
            SculptParams::default(),
            1,
        )
        .unwrap();
        assert_eq!(out4.verts.len(), expected4.verts.len());
        assert_eq!(out4.faces.len(), expected4.faces.len());
    }

    #[test]
    fn snake_hook_reaches_extended_radius() {
        let base = make_sphere(1.0, 128, 64, 1);
        let center = Vec3::new(0.0, 1.0, 0.0);
        let radius = 0.2; // effective reach 0.3
        let dir = Vec3::new(0.0, 2.0, 0.0);
        let strength = 0.4;
        let out = deform_sculpt(
            &base,
            SculptMode::SnakeHook,
            center,
            radius,
            strength,
            dir,
            0,
            1,
        )
        .unwrap();
        let eff = radius * 1.5;
        let dir_u = dir.normalized();
        let mut in_extended_only = 0usize;
        for (i, v) in base.verts.iter().enumerate() {
            let d = (*v - center).len();
            let want = if d < eff {
                if d >= radius {
                    in_extended_only += 1;
                }
                let w = SculptFalloff::WendlandC2.evaluate(d, eff);
                *v + dir_u * (strength * w)
            } else {
                *v
            };
            assert!(
                (out.verts[i] - want).len() < 1e-12,
                "vert {i}: got {:?} want {want:?} (d={d})",
                out.verts[i]
            );
        }
        assert!(in_extended_only > 0, "extended-radius band must be exercised");
    }

    #[test]
    fn cavity_automask_protects_valleys_and_invert_targets_them() {
        // Build a corrugated V-fold grid along X (valley at x=2 z=-1, ridges at x=0/4 z=+1).
        let mut mesh = PolyMesh::new();
        let xs = [0.0, 1.0, 2.0, 3.0, 4.0];
        let zs = [1.0, 0.0, -1.0, 0.0, 1.0];
        let ys = [-1.0, 0.0, 1.0, 2.0];
        for &y in &ys {
            for (&x, &z) in xs.iter().zip(&zs) {
                mesh.add_vert(Vec3::new(x, y, z));
            }
        }
        for r in 0..ys.len() - 1 {
            for c in 0..xs.len() - 1 {
                let a = r * xs.len() + c;
                mesh.add_face(smallvec::smallvec![a, a + 1, a + xs.len() + 1, a + xs.len()], 1, None);
            }
        }
        let ridge_vi = 1 * xs.len() + 0; // (x=0, y=0, z=+1) -> wait interior vertex better: use 3-row ridge-valley-ridge
        let _ = ridge_vi;
        // Let's test interior ridge (c=2, z=+1) vs interior valley (c=4, z=-1) in a 7-column W-fold so both have full neighbor rings.
        let mut wmesh = PolyMesh::new();
        let wxs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let wzs = [-1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 1.0];
        for &y in &ys {
            for (&x, &z) in wxs.iter().zip(&wzs) {
                wmesh.add_vert(Vec3::new(x, y, z));
            }
        }
        for r in 0..ys.len() - 1 {
            for c in 0..wxs.len() - 1 {
                let a = r * wxs.len() + c;
                wmesh.add_face(smallvec::smallvec![a, a + 1, a + wxs.len() + 1, a + wxs.len()], 1, None);
            }
        }
        let ridge = 1 * wxs.len() + 2; // x=2, y=0, z=+1
        let valley = 1 * wxs.len() + 4; // x=4, y=0, z=-1
        let center = Vec3::new(3.0, 0.5, 0.0);
        let radius = 6.0;

        let out_protect = deform_sculpt_ex(
            &wmesh,
            SculptMode::Grab,
            center,
            radius,
            1.0,
            Vec3::Z,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                cavity_automask: 1.0,
                cavity_invert: false,
                ..Default::default()
            },
            2,
        )
        .unwrap();
        let ridge_disp = (out_protect.verts[ridge] - wmesh.verts[ridge]).z;
        let valley_disp = (out_protect.verts[valley] - wmesh.verts[valley]).z;
        assert!(
            ridge_disp > valley_disp + 0.5,
            "cavity_automask must protect valley: ridge={ridge_disp}, valley={valley_disp}"
        );

        let out_invert = deform_sculpt_ex(
            &wmesh,
            SculptMode::Grab,
            center,
            radius,
            1.0,
            Vec3::Z,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                cavity_automask: 1.0,
                cavity_invert: true,
                ..Default::default()
            },
            3,
        )
        .unwrap();
        let inv_ridge = (out_invert.verts[ridge] - wmesh.verts[ridge]).z;
        let inv_valley = (out_invert.verts[valley] - wmesh.verts[valley]).z;
        assert!(
            inv_valley > inv_ridge + 0.5,
            "inverted cavity_automask must target valley: ridge={inv_ridge}, valley={inv_valley}"
        );
    }

    #[test]
    fn pose_target_driven_ik_and_modes_deform_limb_cleanly() {
        // Build a 6-segment strip along +X (x in [0, 3], y in [-0.2, 0.2], z = 0).
        let mut strip = PolyMesh::new();
        for ix in 0..=6 {
            let x = ix as f64 * 0.5;
            strip.add_vert(Vec3::new(x, -0.2, 0.0));
            strip.add_vert(Vec3::new(x, 0.2, 0.0));
        }
        for ix in 0..6 {
            let b = ix * 2;
            strip.add_face(smallvec::smallvec![b, b + 2, b + 3, b + 1], 1, None);
        }
        let target = Vec3::new(2.0, 0.0, 2.0);
        let posed = deform_sculpt_ex(
            &strip,
            SculptMode::Pose,
            Vec3::new(0.0, 0.0, 0.0),
            3.5,
            0.5,
            Vec3::X,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                pose_mode: SculptPoseMode::RotateTwist,
                pose_target: Some(target),
                ..Default::default()
            },
            2,
        )
        .unwrap();
        // Tip vertices (indices 12, 13 originally at x=3, z=0) must swing sharply toward +Z target!
        let tip_before = strip.verts[12];
        let tip_after = posed.verts[12];
        assert!(tip_after.z > 0.5, "IK pose must swing tip toward +Z target: {tip_after:?}");
        assert!(
            (tip_after - target).len() < (tip_before - target).len(),
            "IK pose must move tip closer to target: before={} after={}",
            (tip_before - target).len(),
            (tip_after - target).len()
        );
        // SquashStretch preserves approximate cross-section vs axial stretch.
        let stretched = deform_sculpt_ex(
            &strip,
            SculptMode::Pose,
            Vec3::ZERO,
            3.5,
            0.8,
            Vec3::X,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                pose_mode: SculptPoseMode::SquashStretch,
                ..Default::default()
            },
            3,
        )
        .unwrap();
        assert!(stretched.verts[12].x > strip.verts[12].x + 0.5, "stretch along limb");
        assert!(stretched.verts[12].y.abs() < strip.verts[12].y.abs(), "squash perpendicular to limb");
    }

    #[test]
    fn sculpt_scene_project_vdm_and_multires_target_modes_work() {
        // 1. SceneProject onto an obstacle sphere below a flat plane.
        let sphere_tgt = make_sphere(1.0, 16, 12, 1);
        let mut grid = PolyMesh::new();
        for &y in &[-0.3, 0.0, 0.3] {
            for &x in &[-0.3, 0.0, 0.3] {
                grid.add_vert(Vec3::new(x, y, 2.0));
            }
        }
        for j in 0..2 {
            for i in 0..2 {
                let a = j * 3 + i;
                grid.add_face(smallvec::smallvec![a, a + 1, a + 4, a + 3], 1, None);
            }
        }
        let proj = deform_sculpt_ex(
            &grid,
            SculptMode::SceneProject,
            Vec3::new(0.0, 0.0, 2.0),
            1.0,
            1.0,
            Vec3::new(0.0, 0.0, -1.0),
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                project_target: Some(&sphere_tgt),
                ..Default::default()
            },
            1,
        )
        .unwrap();
        assert!((proj.verts[4].z - 1.0).abs() < 1e-4, "center must land on sphere pole z=1: {}", proj.verts[4].z);

        // 2. DrawVectorDisplacement with explicit local tangent/normal vector field.
        let vdisp = vec![Vec3::new(0.25, 0.0, 0.5); grid.verts.len()];
        let vdm = deform_sculpt_ex(
            &grid,
            SculptMode::DrawVectorDisplacement,
            Vec3::new(0.0, 0.0, 2.0),
            1.0,
            1.0,
            Vec3::X,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                vector_displacement: Some(&vdisp),
                ..Default::default()
            },
            2,
        )
        .unwrap();
        assert!((vdm.verts[4].x - 0.25).abs() < 1e-9 && (vdm.verts[4].z - 2.5).abs() < 1e-9);

        // 3. MultiresDisplacementEraser restores displaced vertex toward base cage.
        let erased = deform_sculpt_ex(
            &vdm,
            SculptMode::MultiresDisplacementEraser,
            Vec3::new(0.0, 0.0, 2.5),
            2.0,
            1.0,
            Vec3::Z,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                base_positions: Some(&grid.verts),
                ..Default::default()
            },
            3,
        )
        .unwrap();
        assert!((erased.verts[4] - grid.verts[4]).len() < 1e-9);
    }

    #[test]
    fn geo05_new_brush_modes_move_vertices_as_documented() {
        // GEO-05: Blur/Blob/Plane/Smear/Scrape/Trim/Simplify modes exist and
        // displace the brush region in their documented directions.
        let sphere = make_sphere(1.0, 32, 16, 1);
        let pole = sphere
            .verts
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.z.partial_cmp(&b.z).unwrap())
            .map(|(i, _)| i)
            .unwrap();
        let apply = |mode: SculptMode,
                     center: Vec3,
                     radius: f64,
                     strength: f64,
                     dir: Vec3,
                     falloff: SculptFalloff|
         -> PolyMesh {
            deform_sculpt_ex(
                &sphere,
                mode,
                center,
                radius,
                strength,
                dir,
                0,
                SculptParams {
                    falloff,
                    ..Default::default()
                },
                3,
            )
            .unwrap()
        };
        let finite = |m: &PolyMesh| m.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite());

        // Blur: pole pulled toward neighbor average (z decreases).
        let blurred = apply(SculptMode::Blur, Vec3::new(0.0, 0.0, 1.0), 0.6, 1.0, Vec3::Z, SculptFalloff::default());
        assert!(finite(&blurred) && blurred.verts[pole].z < sphere.verts[pole].z, "blur pole z {} vs {}", blurred.verts[pole].z, sphere.verts[pole].z);

        // Blob: spherical-profile normal inflation pushes the pole outward.
        let blobbed = apply(SculptMode::Blob, Vec3::new(0.0, 0.0, 1.0), 0.6, 0.2, Vec3::Z, SculptFalloff::default());
        assert!(finite(&blobbed) && blobbed.verts[pole].z > sphere.verts[pole].z + 0.05, "blob pole z {}", blobbed.verts[pole].z);

        // Plane (constant falloff): verts in radius land on the center plane.
        let planed = apply(SculptMode::Plane, Vec3::new(0.0, 0.0, 0.5), 0.8, 1.0, Vec3::Z, SculptFalloff::Constant);
        assert!(finite(&planed));
        assert!((planed.verts[pole].z - 0.5).abs() < 1e-9, "plane pole z {}", planed.verts[pole].z);

        // Smear: affected verts gain +x displacement along dir.
        let smeared = apply(SculptMode::Smear, Vec3::new(0.0, 0.0, 1.0), 0.6, 0.3, Vec3::X, SculptFalloff::default());
        assert!(finite(&smeared) && smeared.verts[pole].x > 0.01, "smear pole x {}", smeared.verts[pole].x);

        // Scrape: one-sided — verts above the plane move down onto it,
        // verts below stay put.
        let scraped = apply(SculptMode::Scrape, Vec3::new(0.0, 0.0, 0.5), 0.8, 1.0, Vec3::Z, SculptFalloff::Constant);
        assert!(finite(&scraped));
        for (i, v) in sphere.verts.iter().enumerate() {
            if (*v - Vec3::new(0.0, 0.0, 0.5)).len() < 0.8 {
                if v.z > 0.5 {
                    assert!(scraped.verts[i].z <= 0.5 + 1e-9, "scrape vert {i} z {}", scraped.verts[i].z);
                } else {
                    assert!((scraped.verts[i] - *v).len() < 1e-12, "scrape must not move below-plane vert {i}");
                }
            }
        }

        // Trim: watertight boolean Difference cutter — reduces volume, caps the cut
        // watertightly, and leaves no vert inside the brush radius above the plane.
        let trimmed = apply(SculptMode::Trim, Vec3::new(0.0, 0.0, 0.3), 0.9, 1.0, Vec3::Z, SculptFalloff::default());
        assert!(finite(&trimmed));
        let inv = crate::invariants::MeshInvariants::compute(&trimmed);
        assert!(inv.watertight, "boolean Trim on closed sphere must stay watertight: {inv:?}");
        assert!(
            trimmed.signed_volume() < sphere.signed_volume() - 0.1,
            "trim must remove cap volume: {} -> {}",
            sphere.signed_volume(),
            trimmed.signed_volume()
        );
        for v in &trimmed.verts {
            if (*v - Vec3::new(0.0, 0.0, 0.3)).len() < 0.9 {
                assert!(v.z <= 0.3 + 1e-6, "trimmed vert beyond plane: {v:?}");
            }
        }

        // Simplify: topology collapse inside the brush region reduces
        // vertex/face counts (outside verts are preserved by index order
        // only through compaction, so assert region counts, not indices).
        let simplified = apply(SculptMode::Simplify, Vec3::new(0.0, 0.0, 1.0), 0.6, 1.0, Vec3::Z, SculptFalloff::default());
        assert!(finite(&simplified));
        assert!(
            simplified.verts.len() < sphere.verts.len() && simplified.faces.len() < sphere.faces.len(),
            "simplify must collapse topology: verts {} -> {}, faces {} -> {}",
            sphere.verts.len(),
            simplified.verts.len(),
            sphere.faces.len(),
            simplified.faces.len()
        );
    }

    #[test]
    fn trim_with_mask_does_not_panic_on_topology_change() {
        // Audit D1 regression: Trim rebuilds the vertex list (more verts
        // than base); the index-based mask post-blend must be skipped
        // instead of panicking out of bounds.
        let mut tet = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ] {
            tet.add_vert(v);
        }
        for f in [[0usize, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]] {
            tet.add_face(f.iter().copied().collect::<Vec<usize>>(), 1, None);
        }
        let mask = [0.0f32; 4];
        let mut params = SculptParams::default();
        params.mask = Some(&mask);
        let out = deform_sculpt_ex(
            &tet,
            SculptMode::Trim,
            Vec3::new(0.25, 0.25, 0.25),
            10.0,
            1.0,
            Vec3::Z,
            0,
            params,
            1,
        )
        .expect("Trim with mask must not panic or error");
        assert!(!out.faces.is_empty(), "trim result must keep geometry");
    }

    #[test]
    fn mask_brush_accumulates_additively_and_negative_erases_gradually() {
        // Audit D4 residual: Mask overwrote corner alpha absolutely
        // and negative strength hard-reset it to 0 via clamp. Blender
        // mask painting accumulates additively (clamped 0..1);
        // negative strength erases gradually.
        let base = crate::core::model::primitives::make_box(2.0, 2.0, 2.0, 1);
        let center = Vec3::new(0.0, 0.0, 1.0);
        let dab = |mesh: &PolyMesh, strength: f64| {
            deform_sculpt_ex(
                mesh,
                SculptMode::Mask,
                center,
                10.0,
                strength,
                Vec3::Z,
                0,
                SculptParams {
                    falloff: SculptFalloff::Constant,
                    ..Default::default()
                },
                1,
            )
            .unwrap()
        };
        let top_mask = |mesh: &PolyMesh| -> f32 {
            let f = mesh
                .faces
                .iter()
                .find(|f| f.verts.iter().all(|&vi| mesh.verts[vi].z == 1.0))
                .expect("top face");
            assert!(
                f.colors.is_empty(),
                "D4: Mask must store weights in PolyMesh::sculpt_mask, not overwrite face colors"
            );
            assert_eq!(mesh.sculpt_mask.len(), mesh.verts.len());
            mesh.sculpt_mask[f.verts[0]]
        };
        let once = dab(&base, 0.5);
        assert!((top_mask(&once) - 0.5).abs() < 1e-6, "first dab: {}", top_mask(&once));
        let twice = dab(&once, 0.5);
        assert!(
            (top_mask(&twice) - 1.0).abs() < 1e-6,
            "second dab accumulates to 1 (was overwrite 0.5): {}",
            top_mask(&twice)
        );
        let erased = dab(&twice, -0.3);
        assert!(
            (top_mask(&erased) - 0.7).abs() < 1e-6,
            "negative erases gradually (was hard reset 0): {}",
            top_mask(&erased)
        );
    }

    #[test]
    fn facesets_brush_paints_only_faces_within_radius_with_persistent_ids() {
        // Audit D5 residual: the FaceSets brush recolored the whole
        // connected component of the seed face and stored no id.
        // Blender assigns a fresh persistent id to faces within the
        // brush radius only.
        let base = crate::core::model::primitives::make_box(2.0, 2.0, 2.0, 1);
        let dab = |mesh: &PolyMesh, center: Vec3| {
            deform_sculpt_ex(
                mesh,
                SculptMode::FaceSets,
                center,
                0.5,
                1.0,
                Vec3::Z,
                0,
                SculptParams::default(),
                1,
            )
            .unwrap()
        };
        let top = dab(&base, Vec3::new(0.0, 0.0, 1.0));
        let top_idx = top
            .faces
            .iter()
            .position(|f| f.verts.iter().all(|&vi| top.verts[vi].z == 1.0))
            .expect("top face");
        assert_eq!(top.faces[top_idx].face_set, 1, "first brush dab assigns id 1");
        assert!(
            top.faces
                .iter()
                .enumerate()
                .all(|(fi, f)| fi == top_idx || f.face_set == 0),
            "only faces within radius are painted"
        );
        let ids = crate::core::shaping::deform::face_set_ids(&top);
        assert_eq!(ids[top_idx], 1);
        let others: Vec<u32> = ids
            .iter()
            .enumerate()
            .filter(|(fi, _)| *fi != top_idx)
            .map(|(_, &id)| id)
            .collect();
        assert!(
            others.iter().all(|&id| id == others[0]) && others[0] != 1,
            "unpainted faces keep one derived set distinct from painted: {ids:?}"
        );
        // Persistence: ids survive a plain clone (stored, not derived
        // from connectivity alone).
        let cloned = top.clone();
        assert_eq!(crate::core::shaping::deform::face_set_ids(&cloned), ids);
        // Second dab on a side face assigns the next id; first dab's
        // faces keep theirs.
        let side = dab(&top, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(side.faces[top_idx].face_set, 1, "first set id persists");
        assert!(
            side.faces.iter().any(|f| f.face_set == 2),
            "second dab assigns id 2"
        );
    }

    #[test]
    fn smooth_strength_scales_displacement() {
        // Audit D3 regression: strength 0.01 must be a small fractional
        // dab (Blender iteration_strengths), not a full smoothing pass.
        let mut grid = PolyMesh::new();
        let n = 9usize;
        for iy in 0..n {
            for ix in 0..n {
                let z = if ix == 4 && iy == 4 { 0.4 } else { 0.0 };
                grid.add_vert(Vec3::new((ix as f64 - 4.0) * 0.25, (iy as f64 - 4.0) * 0.25, z));
            }
        }
        for iy in 0..n - 1 {
            for ix in 0..n - 1 {
                let a = iy * n + ix;
                grid.add_face(
                    [a, a + 1, a + n + 1, a + n].iter().copied().collect::<Vec<usize>>(),
                    1,
                    None,
                );
            }
        }
        let center_idx = 4 * n + 4;
        let disp = |strength: f64| {
            let out = deform_sculpt_ex(
                &grid,
                SculptMode::Smooth,
                Vec3::new(0.0, 0.0, 0.4),
                1.0,
                strength,
                Vec3::Z,
                0,
                SculptParams::default(),
                1,
            )
            .expect("smooth dab");
            (0.4 - out.verts[center_idx].z).abs()
        };
        let d_small = disp(0.01);
        let d_full = disp(1.0);
        assert!(d_full > 0.0, "full-strength smooth must move the bump");
        assert!(
            d_small < 0.25 * d_full,
            "D3: strength ignored (disp 0.01={d_small:.5} vs 1.0={d_full:.5})"
        );
        // Negative strength enhances instead of smoothing (Blender dispatch):
        // the bump apex must not sink toward the plane.
        let neg = deform_sculpt_ex(
            &grid,
            SculptMode::Smooth,
            Vec3::new(0.0, 0.0, 0.4),
            1.0,
            -1.0,
            Vec3::Z,
            0,
            SculptParams::default(),
            1,
        )
        .expect("negative smooth");
        assert!(
            neg.verts[center_idx].z >= 0.4 - 1e-9,
            "D3: negative smooth must not flatten the bump, z={}",
            neg.verts[center_idx].z
        );
    }

    #[test]
    fn trim_stroke_with_mask_does_not_error_on_later_dabs() {
        // Audit BD-N2 regression: Trim changes vertex count on dab 1;
        // later stroke dabs must drop the stale mask instead of Err.
        let mut tet = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ] {
            tet.add_vert(v);
        }
        for f in [[0usize, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]] {
            tet.add_face(f.iter().copied().collect::<Vec<usize>>(), 1, None);
        }
        let mask = [0.0f32; 4];
        let mut params = SculptParams::default();
        params.mask = Some(&mask);
        let out = deform_sculpt_stroke(
            &tet,
            SculptMode::Trim,
            &[Vec3::new(0.25, 0.25, 0.25), Vec3::new(0.3, 0.3, 0.3)],
            10.0,
            1.0,
            Vec3::Z,
            0,
            params,
            1,
        )
        .expect("Trim stroke with stale mask after dab 1 must not error");
        assert!(!out.faces.is_empty());
    }

    #[test]
    fn trim_clips_large_face_crossing_near_brush() {
        // Audit BD-N8 regression: a large face whose centroid is far from
        // the brush but which crosses the trim region must still be cut.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(-1.0, -1.0, -1.0),
            Vec3::new(1.0, -1.0, 1.0),
            Vec3::new(30.0, 0.0, 1.0),
            Vec3::new(-1.0, 1.0, -1.0),
        ] {
            m.add_vert(v);
        }
        m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
        let out = deform_sculpt_ex(
            &m,
            SculptMode::Trim,
            Vec3::ZERO,
            2.0,
            1.0,
            Vec3::Z,
            0,
            SculptParams::default(),
            1,
        )
        .expect("trim large face");
        for v in &out.verts {
            if v.len() < 2.5 {
                assert!(v.z <= 1e-9, "BD-N8: vert beyond trim plane inside brush: {v:?}");
            }
        }
    }

    #[test]
    fn simplify_with_mask_does_not_panic_on_topology_change() {
        // Audit D1 regression (fewer verts than base after collapse):
        // the index-based post-blend must be skipped, not misapplied.
        let sphere = make_sphere(1.0, 24, 16, 1);
        let mask = vec![0.0f32; sphere.verts.len()];
        let mut params = SculptParams::default();
        params.mask = Some(&mask);
        let out = deform_sculpt_ex(
            &sphere,
            SculptMode::Simplify,
            Vec3::new(0.0, 0.0, 1.0),
            0.6,
            1.0,
            Vec3::Z,
            0,
            params,
            1,
        )
        .expect("Simplify with mask must not panic or error");
        assert!(out.verts.len() <= sphere.verts.len());
    }

    #[test]
    fn crease_pinch_factor_parameterized_with_blender_default() {
        // Audit D24: the Crease pinch factor was hardcoded to 0.40.
        // It is now SculptParams.crease_pinch_factor, where 0 selects
        // the Blender default 0.5 (same sentinel as scrape_angle_deg).
        let mut mesh = PolyMesh::new();
        for y in 0..3 {
            for x in 0..3 {
                mesh.add_vert(Vec3::new(x as f64, y as f64, 0.0));
            }
        }
        for r in 0..2 {
            for c in 0..2 {
                let a = r * 3 + c;
                mesh.add_face(smallvec::smallvec![a, a + 1, a + 4, a + 3], 1, None);
            }
        }
        let run = |pf: f64| {
            deform_sculpt_ex(
                &mesh,
                SculptMode::Crease,
                Vec3::new(1.0, 1.0, 0.0),
                10.0,
                1.0,
                Vec3::Z,
                0,
                SculptParams {
                    falloff: SculptFalloff::Constant,
                    crease_pinch_factor: pf,
                    ..Default::default()
                },
                1,
            )
        };
        // Vert 3 = (0,1,0), one unit left of the brush center: pinch
        // moves it toward the center by eff*0.85 (strength capped),
        // indent moves it -Z by strength. Both scale with falloff 1.
        let default = run(0.0).unwrap();
        assert!(
            (default.verts[3].x - 0.425).abs() < 1e-9
                && (default.verts[3].y - 1.0).abs() < 1e-12
                && (default.verts[3].z + 1.0).abs() < 1e-9,
            "sentinel 0 must select Blender default 0.5: {:?}",
            default.verts[3]
        );
        let explicit = run(0.5).unwrap();
        assert!((explicit.verts[3].x - default.verts[3].x).abs() < 1e-12);
        let quarter = run(0.25).unwrap();
        assert!(
            (quarter.verts[3].x - 0.2125).abs() < 1e-9,
            "factor 0.25 must quarter-pinches: {:?}",
            quarter.verts[3]
        );
        assert!(run(f64::NAN).is_err());
        assert!(run(1.5).is_err());
        assert!(run(-0.5).is_err());
    }

    #[test]
    fn batch_g7_paint_trim_cloth_mask_winding_and_strict_validation() {
        // D4: painted .sculpt_mask protects subsequent Grab dab automatically.
        let box_m = make_box(2.0, 2.0, 2.0, 1);
        let masked = deform_sculpt_ex(
            &box_m,
            SculptMode::Mask,
            Vec3::new(0.0, 0.0, 1.0),
            10.0,
            1.0,
            Vec3::Z,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                ..Default::default()
            },
            1,
        )
        .unwrap();
        let grabbed = deform_sculpt(
            &masked,
            SculptMode::Grab,
            Vec3::new(0.0, 0.0, 1.0),
            10.0,
            0.5,
            Vec3::Z,
            0,
            2,
        )
        .unwrap();
        for (a, b) in box_m.verts.iter().zip(&grabbed.verts) {
            assert!((*a - *b).len() < 1e-12, "full sculpt_mask must freeze Grab");
        }

        // D7: Union and Join Trim keep watertight / joined geometry.
        let trimmed_union = deform_sculpt_ex(
            &box_m,
            SculptMode::Trim,
            Vec3::new(0.0, 0.0, 1.0),
            0.5,
            1.0,
            Vec3::Z,
            0,
            SculptParams {
                trim_mode: SculptTrimMode::Union,
                trim_depth: 0.5,
                ..Default::default()
            },
            3,
        )
        .unwrap();
        let inv_u = crate::invariants::MeshInvariants::compute(&trimmed_union);
        assert!(inv_u.watertight && trimmed_union.signed_volume() > box_m.signed_volume());
        let trimmed_join = deform_sculpt_ex(
            &box_m,
            SculptMode::Trim,
            Vec3::new(0.0, 0.0, 1.0),
            0.5,
            1.0,
            Vec3::Z,
            0,
            SculptParams {
                trim_mode: SculptTrimMode::Join,
                trim_depth: 0.5,
                ..Default::default()
            },
            4,
        )
        .unwrap();
        assert!(trimmed_join.faces.len() > box_m.faces.len());

        // D8: Paint + color-domain Blur and Smear mutate corner colors without moving verts.
        let painted = deform_sculpt_ex(
            &box_m,
            SculptMode::Paint,
            Vec3::new(1.0, 1.0, 1.0),
            0.5,
            1.0,
            Vec3::Z,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                brush_color: Some([0.0, 0.25, 0.5, 1.0]),
                ..Default::default()
            },
            5,
        )
        .unwrap();
        assert_eq!(painted.verts, box_m.verts);
        assert!(painted.faces.iter().any(|f| f.colors.iter().any(|c| c[0] < 0.1 && (c[2] - 0.5).abs() < 1e-5)));
        let blurred = deform_sculpt_ex(
            &painted,
            SculptMode::Blur,
            Vec3::ZERO,
            5.0,
            0.8,
            Vec3::Z,
            0,
            SculptParams {
                color_domain: true,
                falloff: SculptFalloff::Constant,
                ..Default::default()
            },
            6,
        )
        .unwrap();
        assert_eq!(blurred.verts, box_m.verts);
        let smeared = deform_sculpt_ex(
            &painted,
            SculptMode::Smear,
            Vec3::ZERO,
            5.0,
            0.8,
            Vec3::X,
            0,
            SculptParams {
                color_domain: true,
                falloff: SculptFalloff::Constant,
                ..Default::default()
            },
            7,
        )
        .unwrap();
        assert_eq!(smeared.verts, box_m.verts);

        // D9: All 8 Blender SculptClothDeform types run cleanly.
        let sphere = make_sphere(1.0, 20, 10, 1);
        for deform in [
            SculptClothDeform::Drag,
            SculptClothDeform::Push,
            SculptClothDeform::PinchPoint,
            SculptClothDeform::PinchPerpendicular,
            SculptClothDeform::Inflate,
            SculptClothDeform::Grab,
            SculptClothDeform::Expand,
            SculptClothDeform::SnakeHook,
        ] {
            let out = deform_sculpt_ex(
                &sphere,
                SculptMode::Cloth,
                Vec3::new(0.0, 0.0, 1.0),
                0.7,
                0.2,
                Vec3::X,
                0,
                SculptParams {
                    cloth_deform: deform,
                    cloth_pin_boundary: true,
                    ..Default::default()
                },
                8,
            )
            .unwrap();
            assert_eq!(out.verts.len(), sphere.verts.len());
        }

        // D13: Inverted winding mesh stays inverted (not blindly flipped).
        let mut inverted = make_box(1.0, 1.0, 1.0, 1);
        for f in &mut inverted.faces {
            f.verts.reverse();
        }
        assert!(inverted.signed_volume() < 0.0);
        let sculpted_inv = deform_sculpt(&inverted, SculptMode::Grab, Vec3::new(0.5, 0.5, 0.5), 0.6, 0.05, Vec3::Z, 0, 9).unwrap();
        assert!(sculpted_inv.signed_volume() < 0.0, "D13: sculpt must not blindly flip winding");

        // D18: Strict errors when required external slices/meshes are missing.
        assert!(deform_sculpt(&sphere, SculptMode::DrawVectorDisplacement, Vec3::Z, 0.5, 0.2, Vec3::X, 0, 10).is_err());
        assert!(deform_sculpt(&sphere, SculptMode::MultiresDisplacementEraser, Vec3::Z, 0.5, 0.2, Vec3::X, 0, 11).is_err());
        assert!(deform_sculpt(&sphere, SculptMode::MultiresDisplacementSmear, Vec3::Z, 0.5, 0.2, Vec3::X, 0, 12).is_err());
        assert!(deform_sculpt(&sphere, SculptMode::SceneProject, Vec3::Z, 0.5, 0.2, Vec3::Z, 0, 13).is_err());
    }

    #[test]
    fn batch_g8_falloffs_plane_automasks_brush_system_pose_and_basis() {
        let sphere = make_sphere(1.0, 24, 12, 1);

        // D14: All Blender falloff presets evaluate in [0, 1], and Draw/DrawSharp/SnakeHook/Blob honor params.falloff.
        for f in [
            SculptFalloff::Smooth,
            SculptFalloff::Smoother,
            SculptFalloff::Root,
            SculptFalloff::Sharp,
            SculptFalloff::Pow4,
            SculptFalloff::InvSquare,
            SculptFalloff::Custom,
        ] {
            let v0 = f.evaluate(0.0, 1.0);
            let vmid = f.evaluate(0.5, 1.0);
            let v1 = f.evaluate(1.0, 1.0);
            assert!((v0 - 1.0).abs() < 1e-12 && vmid > 0.0 && vmid < 1.0 && v1.abs() < 1e-9, "{f:?}");
        }
        let draw_const = deform_sculpt_ex(
            &sphere,
            SculptMode::Draw,
            Vec3::new(0.0, 0.0, 1.0),
            0.8,
            0.2,
            Vec3::Z,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                ..Default::default()
            },
            1,
        )
        .unwrap();
        let draw_pow4 = deform_sculpt_ex(
            &sphere,
            SculptMode::Draw,
            Vec3::new(0.0, 0.0, 1.0),
            0.8,
            0.2,
            Vec3::Z,
            0,
            SculptParams {
                falloff: SculptFalloff::Pow4,
                ..Default::default()
            },
            1,
        )
        .unwrap();
        assert_ne!(draw_const.verts, draw_pow4.verts, "D14: Draw must honor SculptParams.falloff");

        // D15: Asymmetric plane_height / plane_depth clips only within configured slab.
        let plane_res = deform_sculpt_ex(
            &sphere,
            SculptMode::Plane,
            Vec3::ZERO,
            2.0,
            1.0,
            Vec3::Z,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                plane_height: 0.4,
                plane_depth: 0.4,
                ..Default::default()
            },
            2,
        )
        .unwrap();
        for (orig, now) in sphere.verts.iter().zip(&plane_res.verts) {
            if orig.z > 0.41 {
                assert!((*orig - *now).len() < 1e-12, "D15: vert above plane_height untouched");
            }
        }

        // D16 & D17: Boundary edges automask protects border + symmetry mirrors X + direction inverts + gravity pulls -Z.
        let mut sheet = PolyMesh::new();
        for y in 0..3 {
            for x in 0..3 {
                sheet.add_vert(Vec3::new(x as f64 - 1.0, y as f64 - 1.0, 0.0));
            }
        }
        for y in 0..2 {
            for x in 0..2 {
                let a = y * 3 + x;
                let fs = if x == 0 { 1 } else { 2 };
                let mut f = crate::mesh::Face::new(smallvec::smallvec![a, a + 1, a + 4, a + 3], 1, 1);
                f.face_set = fs;
                sheet.faces.push(f);
            }
        }
        let bm = deform_sculpt_ex(
            &sheet,
            SculptMode::Grab,
            Vec3::ZERO,
            3.0,
            0.5,
            Vec3::Z,
            0,
            SculptParams {
                falloff: SculptFalloff::Constant,
                automask_flags: SculptAutomaskFlags {
                    boundary_edges: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            3,
        )
        .unwrap();
        assert!((bm.verts[0].z).abs() < 1e-12, "D16: boundary vert protected");
        assert!(bm.verts[4].z > 0.4, "D16: interior vert moved");

        let sym = deform_sculpt_ex(
            &sphere,
            SculptMode::Grab,
            Vec3::new(0.8, 0.0, 0.6),
            0.5,
            0.2,
            Vec3::Z,
            0,
            SculptParams {
                symmetry: [true, false, false],
                ..Default::default()
            },
            4,
        )
        .unwrap();
        assert!(
            sym.verts
                .iter()
                .zip(&sphere.verts)
                .any(|(a, b)| b.x < -0.5 && (a.z - b.z).abs() > 1e-3),
            "D17: X-symmetry must displace -X hemisphere"
        );

        let inv_dir = deform_sculpt_ex(
            &sphere,
            SculptMode::Inflate,
            Vec3::new(0.0, 0.0, 1.0),
            0.6,
            0.2,
            Vec3::Z,
            0,
            SculptParams {
                direction: -1.0,
                ..Default::default()
            },
            5,
        )
        .unwrap();
        assert!(
            inv_dir.signed_volume() < sphere.signed_volume(),
            "D17: negative direction must invert Inflate"
        );

        // D21: Pose FaceSetsFk runs cleanly on sheet with multiple face sets.
        let posed = deform_sculpt_ex(
            &sheet,
            SculptMode::Pose,
            Vec3::new(-1.0, 0.0, 0.0),
            3.0,
            0.4,
            Vec3::X,
            0,
            SculptParams {
                pose_origin: SculptPoseOrigin::FaceSetsFk,
                ..Default::default()
            },
            6,
        )
        .unwrap();
        assert!(posed.verts.iter().all(|v| v.is_finite()));

        // D25: MultiplaneScrape with base_n || X and dir || X never produces NaN/zero tangent.
        let box_x = make_box(2.0, 2.0, 2.0, 1);
        let scraped_x = deform_sculpt(
            &box_x,
            SculptMode::MultiplaneScrape,
            Vec3::new(1.0, 0.0, 0.0),
            1.5,
            0.5,
            Vec3::X,
            0,
            7,
        )
        .unwrap();
        assert!(scraped_x.verts.iter().all(|v| v.is_finite()));

        // D26: Grab normalizes dir magnitude (dir=(0,0,5) moves same as dir=(0,0,1)).
        let g1 = deform_sculpt(&sphere, SculptMode::Grab, Vec3::Z, 0.8, 0.25, Vec3::Z, 0, 8).unwrap();
        let g5 = deform_sculpt(&sphere, SculptMode::Grab, Vec3::Z, 0.8, 0.25, Vec3::new(0.0, 0.0, 5.0), 0, 8).unwrap();
        for (a, b) in g1.verts.iter().zip(&g5.verts) {
            assert!((*a - *b).len() < 1e-12, "D26: Grab dir magnitude must normalize");
        }

        // Batch 4 parity: negative direction & hardness in Smooth/Flatten/EnhanceDetails/Paint.
        let mut paint_mesh = make_box(2.0, 2.0, 2.0, 1);
        paint_mesh.color_layers.insert(
            "Col".into(),
            paint_mesh
                .faces
                .iter()
                .map(|f| vec![[0.0, 0.0, 0.0, 1.0]; f.verts.len()])
                .collect(),
        );
        paint_mesh.active_color_layer = Some("Col".into());
        let painted = deform_sculpt_ex(
            &paint_mesh,
            SculptMode::Paint,
            Vec3::new(0.0, 0.0, 1.0),
            2.0,
            0.5,
            Vec3::Z,
            0,
            SculptParams {
                direction: -1.0,
                hardness: 0.75,
                brush_color: Some([1.0, 0.0, 0.0, 1.0]),
                ..Default::default()
            },
            9,
        )
        .unwrap();
        assert_eq!(
            painted.faces[0].colors[0],
            painted.color_layers.get("Col").unwrap()[0][0],
            "Sculpt Paint must sync active color_layer"
        );
        let flat_neg = deform_sculpt_ex(
            &sphere,
            SculptMode::Flatten,
            Vec3::new(0.0, 0.0, 1.0),
            0.7,
            0.4,
            Vec3::Z,
            0,
            SculptParams {
                direction: -1.0,
                hardness: 0.5,
                ..Default::default()
            },
            10,
        )
        .unwrap();
        assert!(
            flat_neg.verts.iter().zip(&sphere.verts).any(|(a, b)| (*a - *b).len() > 1e-4),
            "Flatten with negative direction must move vertices rather than clamping to 0"
        );
        let sm_hard = deform_sculpt_ex(
            &sphere,
            SculptMode::Smooth,
            Vec3::new(0.0, 0.0, 1.0),
            0.7,
            0.5,
            Vec3::Z,
            0,
            SculptParams {
                direction: -1.0,
                hardness: 0.8,
                ..Default::default()
            },
            11,
        )
        .unwrap();
        assert!(
            sm_hard.verts.iter().zip(&sphere.verts).any(|(a, b)| (*a - *b).len() > 1e-4),
            "Smooth with negative direction must apply rather than NO-OP"
        );
    }
}
