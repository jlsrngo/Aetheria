//! Deterministic Geometry Surface Signals (`enhanced::surface_signals`).
//!
//! Pure-CPU, `f64`-precision geometry analysis producing per-vertex surface attributes
//! (`curvature`, `ao`, `boundary_dist`, `axis_height`, `edge_wear`) without modifying
//! Forma-Pipe, Forma-Lang, or upstream `forma_core` dependencies.

use crate::enhanced::bvh::MeshBvh;
use crate::enhanced::transfer::thickness_at;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};
use std::f64::consts::{PI, TAU};

/// Execution & ray-budget limits for [`compute_surface_signals`].
#[derive(Debug, Clone, Copy)]
pub struct SurfaceSignalBudget {
    pub max_faces_per_part: usize,
    pub ao_samples: usize,
    pub max_ao_ray_budget: usize,
}

impl Default for SurfaceSignalBudget {
    fn default() -> Self {
        Self {
            max_faces_per_part: 200_000,
            ao_samples: 32,
            max_ao_ray_budget: 2_000_000,
        }
    }
}

/// Per-vertex geometry-aware surface signals aligned 1:1 with `PolyMesh::verts`.
#[derive(Debug, Clone, Default)]
pub struct VertexSurfaceSignals {
    /// Signed cotangent mean curvature (`1/R` for convex sphere of radius `R`, `1/(2R)` for cylinder).
    pub curvature: Vec<f32>,
    /// Hemisphere ambient occlusion visibility in `[0.0, 1.0]` (`1.0` = completely unoccluded sky).
    pub ao: Vec<f32>,
    /// Shortest geodesic edge-graph distance (meters) to any open boundary edge (`1.0e4` if closed mesh).
    pub boundary_dist: Vec<f32>,
    /// Normalized `[0.0, 1.0]` coordinate along caller-specified axis relative to mesh AABB.
    pub axis_height: Vec<f32>,
    /// Convex ridge/bevel edge sharpness in `[0.0, 1.0]` derived from incident dihedral angles.
    pub edge_wear: Vec<f32>,
    /// Smooth area-weighted vertex normals in `f64` object space.
    pub vertex_normals: Vec<Vec3>,
    /// Normalized average unoccluded hemisphere direction per vertex in `f64` object space.
    pub bent_normals: Vec<Vec3>,
    /// Local inward wall thickness in `[0.0, 1.0]` normalized against scene diagnostic distance.
    pub thickness: Vec<f32>,
    /// Diagnostic budget/approximation warnings (empty under normal budgets).
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
struct DijkEntry {
    dist: f64,
    vert: usize,
}

impl Eq for DijkEntry {}

impl Ord for DijkEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .dist
            .total_cmp(&self.dist)
            .then_with(|| other.vert.cmp(&self.vert))
    }
}

impl PartialOrd for DijkEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[inline]
fn undirected_edge(a: usize, b: usize) -> (usize, usize) {
    if a < b { (a, b) } else { (b, a) }
}

fn orthonormal_basis(n: Vec3) -> (Vec3, Vec3) {
    let ref_ax = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let t = n.cross(ref_ax).normalized();
    let b = n.cross(t).normalized();
    (t, b)
}

/// Computes deterministic per-vertex geometry signals (`curvature`, `ao`, `boundary_dist`,
/// `axis_height`, `edge_wear`) over `mesh`.
pub fn compute_surface_signals(
    mesh: &PolyMesh,
    axis: Vec3,
    budget: &SurfaceSignalBudget,
) -> VertexSurfaceSignals {
    let nv = mesh.verts.len();
    if nv == 0 || mesh.faces.is_empty() {
        return VertexSurfaceSignals::default();
    }

    let mut warnings = Vec::new();
    if mesh.faces.len() > budget.max_faces_per_part {
        warnings.push(format!(
            "surface_signals: face count {} exceeds budget max_faces_per_part={}",
            mesh.faces.len(),
            budget.max_faces_per_part
        ));
    }

    // 1. Axis bounds + smooth area-weighted vertex normals + triangles for BVH & cotangent Laplace-Beltrami
    let ax = if axis.len_sq() > 1e-12 {
        axis.normalized()
    } else {
        Vec3::Z
    };
    let mut bmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut bmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut h_min = f64::INFINITY;
    let mut h_max = f64::NEG_INFINITY;
    for &p in &mesh.verts {
        bmin = bmin.min(p);
        bmax = bmax.max(p);
        let proj = p.dot(ax);
        h_min = h_min.min(proj);
        h_max = h_max.max(proj);
    }
    let diag = (bmax - bmin).len().max(1e-6);
    let h_span = (h_max - h_min).max(1e-8);
    let axis_height: Vec<f32> = mesh
        .verts
        .iter()
        .map(|&p| ((p.dot(ax) - h_min) / h_span).clamp(0.0, 1.0) as f32)
        .collect();

    let mut vert_normals = vec![Vec3::ZERO; nv];
    let mut mixed_area = vec![0.0f64; nv];
    let mut laplacian = vec![Vec3::ZERO; nv];

    let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    let mut vert_nbrs: Vec<Vec<usize>> = vec![Vec::new(); nv];

    for (fi, f) in mesh.faces.iter().enumerate() {
        let fn_len_tris = mesh.triangulate_face(fi);
        let n_fv = f.verts.len();
        for k in 0..n_fv {
            let u = f.verts[k];
            let v = f.verts[(k + 1) % n_fv];
            if u != v && u < nv && v < nv {
                edge_faces.entry(undirected_edge(u, v)).or_default().push(fi);
                vert_nbrs[u].push(v);
                vert_nbrs[v].push(u);
            }
        }
        for [ia, ib, ic] in fn_len_tris {
            if ia >= nv || ib >= nv || ic >= nv {
                continue;
            }
            let pa = mesh.verts[ia];
            let pb = mesh.verts[ib];
            let pc = mesh.verts[ic];
            let cr = (pb - pa).cross(pc - pa);
            let dbl_area = cr.len();
            if dbl_area < 1e-16 {
                continue;
            }
            let tri_area = 0.5 * dbl_area;
            // Area-weighted normal contribution
            vert_normals[ia] += cr;
            vert_normals[ib] += cr;
            vert_normals[ic] += cr;

            // Meyer et al. (2003) cotangent Laplace-Beltrami & Voronoi mixed vertex area
            let cot_at = |tip: Vec3, o1: Vec3, o2: Vec3| -> f64 {
                let u = o1 - tip;
                let v = o2 - tip;
                let s = u.cross(v).len();
                if s < 1e-16 {
                    0.0
                } else {
                    (u.dot(v) / s).clamp(-20.0, 20.0)
                }
            };
            let cot_a = cot_at(pa, pb, pc);
            let cot_b = cot_at(pb, pc, pa);
            let cot_c = cot_at(pc, pa, pb);

            let e_ab = (pa - pb).len_sq();
            let e_bc = (pb - pc).len_sq();
            let e_ca = (pc - pa).len_sq();

            let is_obtuse_a = (pb - pa).dot(pc - pa) < 0.0;
            let is_obtuse_b = (pa - pb).dot(pc - pb) < 0.0;
            let is_obtuse_c = (pa - pc).dot(pb - pc) < 0.0;
            if is_obtuse_a || is_obtuse_b || is_obtuse_c {
                mixed_area[ia] += if is_obtuse_a { tri_area * 0.5 } else { tri_area * 0.25 };
                mixed_area[ib] += if is_obtuse_b { tri_area * 0.5 } else { tri_area * 0.25 };
                mixed_area[ic] += if is_obtuse_c { tri_area * 0.5 } else { tri_area * 0.25 };
            } else {
                mixed_area[ia] += 0.125 * (e_ab * cot_c.max(0.0) + e_ca * cot_b.max(0.0));
                mixed_area[ib] += 0.125 * (e_bc * cot_a.max(0.0) + e_ab * cot_c.max(0.0));
                mixed_area[ic] += 0.125 * (e_ca * cot_b.max(0.0) + e_bc * cot_a.max(0.0));
            }

            let w_ab = 0.5 * cot_c;
            let w_bc = 0.5 * cot_a;
            let w_ca = 0.5 * cot_b;
            laplacian[ia] += (pa - pb) * w_ab + (pa - pc) * w_ca;
            laplacian[ib] += (pb - pa) * w_ab + (pb - pc) * w_bc;
            laplacian[ic] += (pc - pb) * w_bc + (pc - pa) * w_ca;
        }
    }

    for n in &mut vert_normals {
        if n.len_sq() > 1e-18 {
            *n = n.normalized();
        } else {
            *n = Vec3::Z;
        }
    }
    for nbrs in &mut vert_nbrs {
        nbrs.sort_unstable();
        nbrs.dedup();
    }

    let mut curvature = vec![0.0f32; nv];
    for i in 0..nv {
        if mixed_area[i] > 1e-14 {
            // For H = 0.5 * dot(L, n) / A_mixed: sphere R -> 1/R; cylinder R -> 1/(2R)
            let h = 0.5 * laplacian[i].dot(vert_normals[i]) / mixed_area[i];
            if h.is_finite() {
                curvature[i] = h as f32;
            }
        }
    }

    // 2. Geodesic boundary distance via deterministic Dijkstra from open boundary edges
    let mut boundary_dist_f64 = vec![f64::INFINITY; nv];
    let mut heap = BinaryHeap::new();
    for (&(u, v), inc) in &edge_faces {
        if inc.len() == 1 {
            if boundary_dist_f64[u] > 0.0 {
                boundary_dist_f64[u] = 0.0;
                heap.push(DijkEntry { dist: 0.0, vert: u });
            }
            if boundary_dist_f64[v] > 0.0 {
                boundary_dist_f64[v] = 0.0;
                heap.push(DijkEntry { dist: 0.0, vert: v });
            }
        }
    }
    while let Some(DijkEntry { dist, vert }) = heap.pop() {
        if dist > boundary_dist_f64[vert] {
            continue;
        }
        let p = mesh.verts[vert];
        for &nb in &vert_nbrs[vert] {
            let nd = dist + (mesh.verts[nb] - p).len();
            if nd < boundary_dist_f64[nb] {
                boundary_dist_f64[nb] = nd;
                heap.push(DijkEntry { dist: nd, vert: nb });
            }
        }
    }
    let boundary_dist: Vec<f32> = boundary_dist_f64
        .into_iter()
        .map(|d| if d.is_finite() { d as f32 } else { 1.0e4 })
        .collect();

    // 3. Convex ridge sharpness (`edge_wear`) from incident dihedral angles
    let mut edge_wear = vec![0.0f32; nv];
    let face_normals: Vec<Vec3> = (0..mesh.faces.len()).map(|fi| mesh.face_normal(fi)).collect();
    let face_centroids: Vec<Vec3> = (0..mesh.faces.len())
        .map(|fi| mesh.face_centroid(fi))
        .collect();
    for (&(u, v), inc) in &edge_faces {
        if inc.len() != 2 {
            continue;
        }
        let (f0, f1) = (inc[0], inc[1]);
        let n0 = face_normals[f0];
        let n1 = face_normals[f1];
        if n0.len_sq() < 1e-16 || n1.len_sq() < 1e-16 {
            continue;
        }
        let is_convex = (face_centroids[f1] - face_centroids[f0]).dot(n0) <= 1e-10;
        if !is_convex {
            continue;
        }
        let angle = mesh.dihedral_angle(f0, f1);
        // Smooth ramp starting at 12 deg dihedral angle, reaching 1.0 by 60 deg
        let sharpness = ((angle - 12.0f64.to_radians()) / 48.0f64.to_radians()).clamp(0.0, 1.0) as f32;
        if sharpness > 0.0 {
            edge_wear[u] = edge_wear[u].max(sharpness);
            edge_wear[v] = edge_wear[v].max(sharpness);
        }
    }

    // 4. Deterministic Fibonacci-hemisphere BVH AO within ray budget
    let mut eff_samples = budget.ao_samples.max(4);
    let requested_rays = nv.saturating_mul(eff_samples);
    if budget.max_ao_ray_budget > 0 && requested_rays > budget.max_ao_ray_budget {
        eff_samples = (budget.max_ao_ray_budget / nv.max(1)).max(4);
        warnings.push(format!(
            "surface_signals: AO ray budget reduced samples from {} to {} for {} verts",
            budget.ao_samples, eff_samples, nv
        ));
    }

    let bvh = MeshBvh::build(mesh);
    let golden_angle = PI * (3.0 - 5.0f64.sqrt());
    let mut hemi_dirs = Vec::with_capacity(eff_samples);
    for k in 0..eff_samples {
        let z = (k as f64 + 0.5) / eff_samples as f64;
        let r = (1.0 - z * z).max(0.0).sqrt();
        let phi = (k as f64 * golden_angle) % TAU;
        hemi_dirs.push(Vec3::new(r * phi.cos(), r * phi.sin(), z));
    }

    let eps = diag * 1e-4;
    let max_dist = diag * 0.85;
    let mut ao = vec![1.0f32; nv];
    let mut bent_normals = vec![Vec3::Z; nv];
    let mut thickness = vec![1.0f32; nv];
    let mut thick_samples = (eff_samples / 2).clamp(4, 16);
    if budget.max_ao_ray_budget > 0 && nv.saturating_mul(thick_samples) > budget.max_ao_ray_budget {
        thick_samples = (budget.max_ao_ray_budget / nv.max(1)).clamp(1, 16);
    }
    let thick_samples = thick_samples as u32;
    for i in 0..nv {
        let n = vert_normals[i];
        let (t, b) = orthonormal_basis(n);
        let orig = mesh.verts[i] + n * eps;
        let mut unoccluded = 0usize;
        let mut bent_acc = Vec3::ZERO;
        for &d_local in &hemi_dirs {
            let dir = (t * d_local.x + b * d_local.y + n * d_local.z).normalized();
            if !bvh.intersect_any(orig, dir, eps, max_dist) {
                unoccluded += 1;
                bent_acc += dir;
            }
        }
        ao[i] = (unoccluded as f64 / eff_samples as f64).clamp(0.0, 1.0) as f32;
        bent_normals[i] = if bent_acc.len_sq() > 1e-12 {
            bent_acc.normalized()
        } else {
            n
        };
        thickness[i] = thickness_at(
            &bvh,
            mesh.verts[i],
            n,
            n,
            thick_samples,
            max_dist,
            (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15),
        );
    }

    VertexSurfaceSignals {
        curvature,
        ao,
        boundary_dist,
        axis_height,
        edge_wear,
        vertex_normals: vert_normals,
        bent_normals,
        thickness,
        warnings,
    }
}
