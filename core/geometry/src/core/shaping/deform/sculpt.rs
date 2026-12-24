
use super::*;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptFalloff {
    #[default]
    WendlandC2,
    Smooth,
    Smoothstep,
    Smoother,
    Root,
    Quadratic,
    Sharp,
    Pow4,
    InvSquare,
    Linear,
    Sphere,
    Cosine,
    Constant,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptBoundaryDeform {
    #[default]
    Bend,
    Expand,
    Twist,
    Inflate,
    Grab,
    Smooth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptElasticDeform {
    #[default]
    Grab,
    GrabBiscale,
    GrabTriscale,
    Scale,
    Twist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptTrimMode {
    #[default]
    Difference,
    Union,
    Join,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptClothDeform {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SculptPoseOrigin {
    #[default]
    Topology,
    FaceSets,
    FaceSetsFk,
}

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
    pub mask: Option<&'a [f32]>,
    pub restrict_seed: Option<Vec3>,
    pub cavity_automask: f64,
    pub cavity_invert: bool,
    pub boundary_deform: SculptBoundaryDeform,
    pub elastic_deform: SculptElasticDeform,
    pub pose_mode: SculptPoseMode,
    pub pose_target: Option<Vec3>,
    pub project_target: Option<&'a PolyMesh>,
    pub vector_displacement: Option<&'a [Vec3]>,
    pub base_positions: Option<&'a [Vec3]>,
    pub topology_automask: bool,
    pub view_normal: Option<Vec3>,
    pub view_normal_automask: f64,
    pub scrape_angle_deg: f64,
    pub crease_pinch_factor: f64,
    pub rest_verts: Option<&'a [Vec3]>,
    pub rest_normals: Option<&'a [Vec3]>,
    pub trim_mode: SculptTrimMode,
    pub trim_depth: f64,
    pub brush_color: Option<[f32; 4]>,
    pub color_domain: bool,
    pub cloth_deform: SculptClothDeform,
    pub cloth_sim_steps: usize,
    pub cloth_damping: f64,
    pub cloth_pin_boundary: bool,
    pub plane_height: f64,
    pub plane_depth: f64,
    pub automask_flags: SculptAutomaskFlags,
    pub cavity_blur_steps: usize,
    pub automask_start_normal: Option<Vec3>,
    pub automask_area_normal_limit: f64,
    pub direction: f64,
    pub hardness: f64,
    pub frontface_only: bool,
    pub symmetry: [bool; 3],
    pub autosmooth: f64,
    pub gravity: f64,
    pub gravity_dir: Option<Vec3>,
    pub simplify_detail_size: f64,
    pub pose_origin: SculptPoseOrigin,
}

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
    if let Some(&last) = path.last() {
        if centers.last() != Some(&last) {
            centers.push(last);
        }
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

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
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

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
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

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
#[path = "sculpt_modes.rs"]
mod sculpt_modes;
pub(crate) use self::sculpt_modes::*;

#[cfg(test)]
#[path = "sculpt_tests.rs"]
mod tests;
