//! Quantitative mesh-vs-reference geometric verification, multi-layer planar sliceability,
//! and 128x128 UV overlap & utilization auditing.
//!
//! Selective pure-Rust port of Forma's reference verification algorithms (`bench/verify.py`,
//! `bench/gate_verify.py`, and `bench/colab_autoresearch_w2.py`) so native Rust tools,
//! AI Artist evaluation, and `wasm32` browser Workers run them with zero Python runtime deps.

use crate::invariants::MeshInvariants;
use crate::math::{Aabb, Vec3};
use crate::mesh::PolyMesh;
use crate::spatial::SectionReport;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[inline]
fn tri_vertices_half_solid_angle(v0: Vec3, v1: Vec3, v2: Vec3, p: Vec3) -> f64 {
    let a = v0 - p;
    let b = v1 - p;
    let c = v2 - p;
    let la = a.len();
    let lb = b.len();
    let lc = c.len();
    let det = a.dot(b.cross(c));
    let denom = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
    det.atan2(denom)
}

fn section_z_with_closure(mesh: &PolyMesh, z: f64) -> (SectionReport, bool) {
    let mut segs: Vec<((f64, f64), (f64, f64))> = Vec::new();
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for fi in 0..mesh.faces.len() {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            let v = [mesh.verts[ia], mesh.verts[ib], mesh.verts[ic]];
            let d = [v[0].z - z, v[1].z - z, v[2].z - z];
            let above = [d[0] >= 0.0, d[1] >= 0.0, d[2] >= 0.0];
            let cnt = above.iter().filter(|&&b| b).count();
            if cnt == 0 || cnt == 3 {
                continue;
            }
            let mut pts: [(f64, f64); 2] = [(0.0, 0.0); 2];
            let mut k = 0;
            for i in 0..3 {
                let j = (i + 1) % 3;
                if above[i] != above[j] {
                    let t = d[i] / (d[i] - d[j]);
                    let p = v[i].lerp(v[j], t);
                    if k < 2 {
                        pts[k] = (p.x, p.y);
                        k += 1;
                    }
                }
            }
            if k == 2 {
                let len = (pts[1].0 - pts[0].0).hypot(pts[1].1 - pts[0].1);
                if len > 1e-9 {
                    let n = (v[1] - v[0]).cross(v[2] - v[0]);
                    let seg_dx = pts[1].0 - pts[0].0;
                    let seg_dy = pts[1].1 - pts[0].1;
                    let oriented = if seg_dy * n.x - seg_dx * n.y >= 0.0 {
                        (pts[0], pts[1])
                    } else {
                        (pts[1], pts[0])
                    };
                    for &(x, y) in &[oriented.0, oriented.1] {
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x);
                        max_y = max_y.max(y);
                    }
                    segs.push(oriented);
                }
            }
        }
    }

    if segs.is_empty() {
        return (
            SectionReport {
                z,
                area: 0.0,
                perimeter: 0.0,
                loops: 0,
                bbox_min: [0.0, 0.0],
                bbox_max: [0.0, 0.0],
                size: [0.0, 0.0],
            },
            false,
        );
    }

    let mut area2 = 0.0f64;
    let mut perimeter = 0.0f64;
    for &(a, b) in &segs {
        area2 += a.0 * b.1 - b.0 * a.1;
        perimeter += (b.0 - a.0).hypot(b.1 - a.1);
    }

    let mut used = vec![false; segs.len()];
    let mut loops = 0usize;
    let mut all_closed = true;
    let tol2 = 1e-8;
    for start in 0..segs.len() {
        if used[start] {
            continue;
        }
        loops += 1;
        used[start] = true;
        let mut cur = segs[start].1;
        let origin = segs[start].0;
        let mut closed = false;
        for _ in 0..segs.len() {
            if (cur.0 - origin.0).powi(2) + (cur.1 - origin.1).powi(2) < tol2 {
                closed = true;
                break;
            }
            let mut next_idx = None;
            let mut best_d2 = 1e-4;
            for j in 0..segs.len() {
                if used[j] {
                    continue;
                }
                let d2 = (segs[j].0 .0 - cur.0).powi(2) + (segs[j].0 .1 - cur.1).powi(2);
                if d2 < best_d2 {
                    best_d2 = d2;
                    next_idx = Some(j);
                }
            }
            if let Some(ni) = next_idx {
                used[ni] = true;
                cur = segs[ni].1;
            } else {
                break;
            }
        }
        if !closed && (cur.0 - origin.0).powi(2) + (cur.1 - origin.1).powi(2) >= tol2 {
            all_closed = false;
        }
    }

    (
        SectionReport {
            z,
            area: 0.5 * area2.abs(),
            perimeter,
            loops,
            bbox_min: [min_x, min_y],
            bbox_max: [max_x, max_y],
            size: [max_x - min_x, max_y - min_y],
        },
        all_closed,
    )
}

/// Options & grading thresholds matching Forma `bench/verify.py`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyOptions {
    pub expected_bbox: Option<([f64; 3], [f64; 3])>,
    pub n_samples: usize,
    pub seed: u64,
    pub iou_grid_res: usize,
    pub max_chamfer_diag_ratio: f64,
    pub min_volumetric_iou: f64,
    pub min_normal_consistency: f64,
    pub max_bbox_err_floor: f64,
    pub max_bbox_err_diag_ratio: f64,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        Self {
            expected_bbox: None,
            n_samples: 4096,
            seed: 42,
            iou_grid_res: 24,
            max_chamfer_diag_ratio: 0.025,
            min_volumetric_iou: 0.80,
            min_normal_consistency: 0.85,
            max_bbox_err_floor: 0.08,
            max_bbox_err_diag_ratio: 0.03,
        }
    }
}

/// Topological & geometric fidelity report matching Forma `VerifyResult`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyResult {
    pub valid_load: bool,
    pub watertight: bool,
    pub is_volume: bool,
    pub non_manifold_edges: usize,
    pub degenerate_faces: usize,
    pub nan_verts: usize,
    pub vertices: usize,
    pub faces: usize,
    pub euler_number: i64,
    pub components: usize,
    pub volume: f64,
    pub bbox_min: [f64; 3],
    pub bbox_max: [f64; 3],
    pub bbox_err: f64,
    pub chamfer: f64,
    pub hausdorff_99: f64,
    pub hausdorff_max: f64,
    pub volumetric_iou: f64,
    pub normal_consistency: f64,
    pub passed: bool,
    pub fail_reasons: Vec<String>,
}

/// Multi-layer planar Z-sliceability audit matching `bench/gate_verify.py:check_sliceability`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SliceabilityReport {
    pub layers_tested: usize,
    pub closed_layers: usize,
    pub passed: bool,
    pub min_layer_area: f64,
    pub max_layer_area: f64,
}

/// 128x128 UV raster utilization & overlap report matching `colab_autoresearch_w2.py`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UvLayoutAudit {
    pub has_uvs: bool,
    pub uv_vert_count: usize,
    pub non_finite_uvs: usize,
    pub oob_uvs: usize,
    pub uv_area_sum: f64,
    pub raster_coverage: f64,
    pub overlap_ratio: f64,
    /// True inter-island overlap ratio (separating stacked distinct UV islands from intra-chart shared edges;
    /// adapted from Potemkin3D `unwrap.ts::uvHealth`, Apache-2.0).
    #[serde(default)]
    pub inter_island_overlap_ratio: f64,
    /// Fraction of 3D surface area mapped to degenerate (near-zero area) UV triangles.
    #[serde(default)]
    pub area_weighted_degenerate_ratio: f64,
    pub clean: bool,
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f64(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        (bits as f64) * (1.0 / ((1u64 << 53) as f64))
    }
}

struct SampledTri {
    v: [Vec3; 3],
    n: Vec3,
    aabb: Aabb,
}

fn collect_mesh_tris(mesh: &PolyMesh) -> (Vec<SampledTri>, Vec<f64>, f64) {
    let mut tris = Vec::with_capacity(mesh.faces.len() * 2);
    let mut cdf = Vec::with_capacity(mesh.faces.len() * 2);
    let mut total_area = 0.0f64;

    for fi in 0..mesh.faces.len() {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            let va = mesh.verts[ia];
            let vb = mesh.verts[ib];
            let vc = mesh.verts[ic];
            if !(va.is_finite() && vb.is_finite() && vc.is_finite()) {
                continue;
            }
            let cross = (vb - va).cross(vc - va);
            let dbl_area = cross.len();
            if dbl_area <= 1e-18 {
                continue;
            }
            let area = 0.5 * dbl_area;
            total_area += area;
            tris.push(SampledTri {
                v: [va, vb, vc],
                n: cross * (1.0 / dbl_area),
                aabb: Aabb {
                    min: va.min(vb).min(vc),
                    max: va.max(vb).max(vc),
                },
            });
            cdf.push(total_area);
        }
    }
    (tris, cdf, total_area)
}

/// Uniform area-weighted deterministic surface samples `(point, unit_face_normal)`.
fn sample_surface_deterministic(
    tris: &[SampledTri],
    cdf: &[f64],
    total_area: f64,
    n_samples: usize,
    seed: u64,
) -> Vec<(Vec3, Vec3)> {
    if tris.is_empty() || total_area <= 0.0 || n_samples == 0 {
        return Vec::new();
    }
    let mut rng = SplitMix64(seed ^ 0xA076_1D64_78BD_642F);
    let mut out = Vec::with_capacity(n_samples);

    for _ in 0..n_samples {
        let target = rng.next_f64() * total_area;
        let idx = cdf
            .partition_point(|&cum| cum < target)
            .min(tris.len() - 1);
        let tri = &tris[idx];
        let r1 = rng.next_f64().sqrt();
        let r2 = rng.next_f64();
        let w0 = 1.0 - r1;
        let w1 = r1 * (1.0 - r2);
        let w2 = r1 * r2;
        let p = tri.v[0] * w0 + tri.v[1] * w1 + tri.v[2] * w2;
        out.push((p, tri.n));
    }
    out
}

/// Directed nearest-neighbor Euclidean distances and `|dot(n_src, n_dst[nn])|`
/// using X-sorted band pruning for exact, fast execution even in debug builds.
fn directed_surface_metrics(src: &[(Vec3, Vec3)], dst: &[(Vec3, Vec3)]) -> (Vec<f64>, Vec<f64>) {
    if src.is_empty() || dst.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut dst_sorted = dst.to_vec();
    dst_sorted.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));

    let mut dists = Vec::with_capacity(src.len());
    let mut normal_dots = Vec::with_capacity(src.len());

    for &(sp, sn) in src {
        let mid = dst_sorted.partition_point(|&(dp, _)| dp.x < sp.x);
        let seed_idx = mid.min(dst_sorted.len() - 1);
        let mut best_d2 = (sp - dst_sorted[seed_idx].0).len_sq();
        let mut best_dot = sn.dot(dst_sorted[seed_idx].1).abs();

        // Sweep right while delta_x^2 < best_d2
        for &(dp, dn) in &dst_sorted[seed_idx..] {
            let dx = dp.x - sp.x;
            if dx * dx >= best_d2 {
                break;
            }
            let d2 = (sp - dp).len_sq();
            if d2 < best_d2 {
                best_d2 = d2;
                best_dot = sn.dot(dn).abs();
            }
        }
        // Sweep left while delta_x^2 < best_d2
        for &(dp, dn) in dst_sorted[..seed_idx].iter().rev() {
            let dx = sp.x - dp.x;
            if dx * dx >= best_d2 {
                break;
            }
            let d2 = (sp - dp).len_sq();
            if d2 < best_d2 {
                best_d2 = d2;
                best_dot = sn.dot(dn).abs();
            }
        }

        dists.push(best_d2.sqrt());
        normal_dots.push(best_dot);
    }

    (dists, normal_dots)
}

fn percentile_sorted(sorted: &[f64], pct: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let pos = (pct / 100.0) * ((sorted.len() - 1) as f64);
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let t = pos - (lo as f64);
    sorted[lo] * (1.0 - t) + sorted[hi] * t
}

/// Evaluates whether each 3D query point lies inside `mesh` via exact Generalized Winding Number (`|w| > 0.5`).
pub fn points_inside_winding(mesh: &PolyMesh, points: &[Vec3]) -> Vec<bool> {
    let (tris, _, _) = collect_mesh_tris(mesh);
    if tris.is_empty() || points.is_empty() {
        return vec![false; points.len()];
    }
    let mut bmin = Vec3::splat(f64::INFINITY);
    let mut bmax = Vec3::splat(f64::NEG_INFINITY);
    for t in &tris {
        bmin = bmin.min(t.aabb.min);
        bmax = bmax.max(t.aabb.max);
    }
    bmin = bmin - Vec3::splat(1e-6);
    bmax = bmax + Vec3::splat(1e-6);

    points
        .iter()
        .map(|&p| {
            if p.x < bmin.x
                || p.y < bmin.y
                || p.z < bmin.z
                || p.x > bmax.x
                || p.y > bmax.y
                || p.z > bmax.z
            {
                return false;
            }
            let mut sum = 0.0f64;
            for t in &tris {
                sum += tri_vertices_half_solid_angle(t.v[0], t.v[1], t.v[2], p);
            }
            (sum / (2.0 * PI)).abs() > 0.5
        })
        .collect()
}

/// Computes exact 3D Volumetric IoU between two closed meshes via padded grid Generalized Winding Number sampling.
pub fn compute_volumetric_iou(a: &PolyMesh, b: &PolyMesh, res_in: usize) -> f64 {
    let bba = a.aabb();
    let bbb = b.aabb();
    if !bba.is_valid() || !bbb.is_valid() {
        return 0.0;
    }
    let res = if a.faces.len() > 25_000 || b.faces.len() > 25_000 {
        res_in.clamp(2, 14)
    } else {
        res_in.max(2)
    };
    let lo_raw = bba.min.min(bbb.min);
    let hi_raw = bba.max.max(bbb.max);
    let pad = (hi_raw - lo_raw) * 0.02 + Vec3::splat(1e-4);
    let lo = lo_raw - pad;
    let hi = hi_raw + pad;
    let denom = (res - 1) as f64;

    let mut grid = Vec::with_capacity(res * res * res);
    for ix in 0..res {
        let tx = (ix as f64) / denom;
        let x = lo.x + (hi.x - lo.x) * tx;
        for iy in 0..res {
            let ty = (iy as f64) / denom;
            let y = lo.y + (hi.y - lo.y) * ty;
            for iz in 0..res {
                let tz = (iz as f64) / denom;
                let z = lo.z + (hi.z - lo.z) * tz;
                grid.push(Vec3::new(x, y, z));
            }
        }
    }

    let in_a = points_inside_winding(a, &grid);
    let in_b = points_inside_winding(b, &grid);
    let mut inter = 0usize;
    let mut uni = 0usize;
    for (va, vb) in in_a.into_iter().zip(in_b.into_iter()) {
        if va && vb {
            inter += 1;
        }
        if va || vb {
            uni += 1;
        }
    }
    if uni > 0 {
        (inter as f64) / (uni as f64)
    } else {
        0.0
    }
}

/// Evaluates `cand` quantitatively against ground-truth `reference` mesh using
/// topological invariants, Chamfer distance, Hausdorff-99/max, Volumetric IoU, and Normal Consistency.
pub fn verify_mesh_against_reference(
    cand: &PolyMesh,
    reference: &PolyMesh,
    options: &VerifyOptions,
) -> VerifyResult {
    let inv = MeshInvariants::compute(cand);
    let ref_inv = MeshInvariants::compute(reference);
    let is_vol =
        inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0 && inv.volume > 1e-12;

    if cand.faces.is_empty() || reference.faces.is_empty() || inv.nan_verts > 0 {
        let mut fail_reasons = Vec::new();
        if cand.faces.is_empty() || reference.faces.is_empty() {
            fail_reasons.push("empty_mesh".into());
        }
        if inv.nan_verts > 0 {
            fail_reasons.push(format!("nan_verts={}", inv.nan_verts));
        }
        return VerifyResult {
            valid_load: !cand.faces.is_empty(),
            watertight: inv.watertight,
            is_volume: is_vol,
            non_manifold_edges: inv.non_manifold_edges,
            degenerate_faces: inv.degenerate_faces,
            nan_verts: inv.nan_verts,
            vertices: inv.verts,
            faces: inv.faces,
            euler_number: inv.euler,
            components: inv.components,
            volume: inv.volume,
            bbox_min: inv.bbox_min,
            bbox_max: inv.bbox_max,
            bbox_err: 999.0,
            chamfer: 999.0,
            hausdorff_99: 999.0,
            hausdorff_max: 999.0,
            volumetric_iou: 0.0,
            normal_consistency: 0.0,
            passed: false,
            fail_reasons,
        };
    }

    let (ref_bmin, ref_bmax) = options
        .expected_bbox
        .unwrap_or((ref_inv.bbox_min, ref_inv.bbox_max));
    let mut bbox_err = 0.0f64;
    for k in 0..3 {
        bbox_err = bbox_err
            .max((inv.bbox_min[k] - ref_bmin[k]).abs())
            .max((inv.bbox_max[k] - ref_bmax[k]).abs());
    }

    let (c_tris, c_cdf, c_area) = collect_mesh_tris(cand);
    let (r_tris, r_cdf, r_area) = collect_mesh_tris(reference);
    let pts_c = sample_surface_deterministic(&c_tris, &c_cdf, c_area, options.n_samples, options.seed);
    let pts_r =
        sample_surface_deterministic(&r_tris, &r_cdf, r_area, options.n_samples, options.seed.wrapping_add(1));

    let (mut d_cr, nc1) = directed_surface_metrics(&pts_c, &pts_r);
    let (mut d_rc, nc2) = directed_surface_metrics(&pts_r, &pts_c);

    let (chamfer, hausdorff_99, hausdorff_max, normal_consistency) =
        if d_cr.is_empty() || d_rc.is_empty() {
            (999.0, 999.0, 999.0, 0.0)
        } else {
            let mean_cr = d_cr.iter().sum::<f64>() / (d_cr.len() as f64);
            let mean_rc = d_rc.iter().sum::<f64>() / (d_rc.len() as f64);
            d_cr.sort_by(|a, b| a.total_cmp(b));
            d_rc.sort_by(|a, b| a.total_cmp(b));
            let h99 = percentile_sorted(&d_cr, 99.0).max(percentile_sorted(&d_rc, 99.0));
            let hmax = (*d_cr.last().unwrap_or(&0.0)).max(*d_rc.last().unwrap_or(&0.0));
            let n1 = nc1.iter().sum::<f64>() / (nc1.len() as f64);
            let n2 = nc2.iter().sum::<f64>() / (nc2.len() as f64);
            (0.5 * (mean_cr + mean_rc), h99, hmax, 0.5 * (n1 + n2))
        };

    let volumetric_iou = if inv.watertight {
        compute_volumetric_iou(cand, reference, options.iou_grid_res)
    } else {
        0.0
    };

    let diag = Vec3::new(
        ref_inv.bbox_max[0] - ref_inv.bbox_min[0],
        ref_inv.bbox_max[1] - ref_inv.bbox_min[1],
        ref_inv.bbox_max[2] - ref_inv.bbox_min[2],
    )
    .len();

    let mut fail_reasons = Vec::new();
    if inv.nan_verts > 0 {
        fail_reasons.push(format!("nan_verts={}", inv.nan_verts));
    }
    if !inv.watertight || inv.non_manifold_edges > 0 {
        fail_reasons.push(format!(
            "non_manifold(watertight={},nm_edges={})",
            inv.watertight, inv.non_manifold_edges
        ));
    }
    let bbox_lim = options
        .max_bbox_err_floor
        .max(options.max_bbox_err_diag_ratio * diag);
    if bbox_err > bbox_lim {
        fail_reasons.push(format!("bbox_err={bbox_err:.3}"));
    }
    let chamfer_lim = options.max_chamfer_diag_ratio * diag;
    if chamfer > chamfer_lim {
        fail_reasons.push(format!("chamfer={chamfer:.4}>{chamfer_lim:.4}"));
    }
    if volumetric_iou < options.min_volumetric_iou {
        fail_reasons.push(format!(
            "iou={volumetric_iou:.3}<{:.2}",
            options.min_volumetric_iou
        ));
    }
    if normal_consistency < options.min_normal_consistency {
        fail_reasons.push(format!(
            "normal_cons={normal_consistency:.3}<{:.2}",
            options.min_normal_consistency
        ));
    }

    VerifyResult {
        valid_load: true,
        watertight: inv.watertight,
        is_volume: is_vol,
        non_manifold_edges: inv.non_manifold_edges,
        degenerate_faces: inv.degenerate_faces,
        nan_verts: inv.nan_verts,
        vertices: inv.verts,
        faces: inv.faces,
        euler_number: inv.euler,
        components: inv.components,
        volume: inv.volume,
        bbox_min: inv.bbox_min,
        bbox_max: inv.bbox_max,
        bbox_err,
        chamfer,
        hausdorff_99,
        hausdorff_max,
        volumetric_iou,
        normal_consistency,
        passed: fail_reasons.is_empty(),
        fail_reasons,
    }
}

/// Verifies that slicing `mesh` at `layers` planar Z heights yields closed non-zero-area contours.
pub fn check_sliceability(mesh: &PolyMesh, layers: usize) -> SliceabilityReport {
    let layers = layers.max(1);
    let inv = MeshInvariants::compute(mesh);
    if !inv.watertight
        || !inv.consistent_winding
        || inv.non_manifold_edges > 0
        || inv.boundary_edges > 0
        || inv.size[2] <= 1e-6
    {
        return SliceabilityReport {
            layers_tested: layers,
            closed_layers: 0,
            passed: false,
            min_layer_area: 0.0,
            max_layer_area: 0.0,
        };
    }

    let z0 = inv.bbox_min[2];
    let z1 = inv.bbox_max[2];
    let span = z1 - z0;
    let lo = z0 + 0.05 * span;
    let hi = z1 - 0.05 * span;

    let mut closed_layers = 0usize;
    let mut min_area = f64::INFINITY;
    let mut max_area = 0.0f64;

    for i in 0..layers {
        let t = if layers == 1 {
            0.5
        } else {
            (i as f64) / ((layers - 1) as f64)
        };
        let z = lo + (hi - lo) * t;
        let (rep, closed) = section_z_with_closure(mesh, z);
        if rep.loops > 0 && rep.area > 1e-10 {
            min_area = min_area.min(rep.area);
            max_area = max_area.max(rep.area);
            if closed {
                closed_layers += 1;
            }
        }
    }

    if !min_area.is_finite() {
        min_area = 0.0;
    }

    SliceabilityReport {
        layers_tested: layers,
        closed_layers,
        passed: closed_layers >= layers.saturating_sub(1),
        min_layer_area: min_area,
        max_layer_area: max_area,
    }
}

/// Audits `[0, 1]^2` UV coordinates for OOB/NaN coordinates, utilization, chart overlap,
/// island-aware inter-island overlap, and 3D area-weighted degenerate UV triangles on a 128x128 raster.
pub fn verify_uv_layout(mesh: &PolyMesh) -> UvLayoutAudit {
    use crate::invariants::{dsu_find, dsu_union};
    use std::collections::BTreeMap;

    const GRID: usize = 128;
    let mut counts = vec![0u32; GRID * GRID];
    let mut owner = vec![u32::MAX; GRID * GRID];
    let mut inter_island_cells = vec![false; GRID * GRID];
    let mut uv_verts = 0usize;
    let mut non_finite = 0usize;
    let mut oob = 0usize;
    let mut uv_area_sum = 0.0f64;
    let mut tri_hits = 0usize;
    let mut total_world_area = 0.0f64;
    let mut degen_world_area = 0.0f64;

    // Build UV-island IDs per face via Union-Find on quantized UV corner coordinates.
    let nf = mesh.faces.len();
    let mut face_parent: Vec<u32> = (0..nf as u32).collect();
    let mut uv_key_first: BTreeMap<(i64, i64), u32> = BTreeMap::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.uvs.len() != f.verts.len() || f.uvs.len() < 3 {
            continue;
        }
        for &[u, v] in &f.uvs {
            if u.is_finite() && v.is_finite() {
                let key = ((u as f64 * 10_000.0).round() as i64, (v as f64 * 10_000.0).round() as i64);
                if let Some(&first_f) = uv_key_first.get(&key) {
                    dsu_union(&mut face_parent, fi as u32, first_f);
                } else {
                    uv_key_first.insert(key, fi as u32);
                }
            }
        }
    }

    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.uvs.len() != f.verts.len() || f.uvs.len() < 3 {
            continue;
        }
        let island_id = dsu_find(&mut face_parent, fi as u32);
        uv_verts += f.uvs.len();
        for &[u, v] in &f.uvs {
            if !u.is_finite() || !v.is_finite() {
                non_finite += 1;
            } else if u < -1e-4 || v < -1e-4 || u > 1.0 + 1e-4 || v > 1.0 + 1e-4 {
                oob += 1;
            }
        }
        for i in 1..f.uvs.len() - 1 {
            let p0 = [f.uvs[0][0] as f64, f.uvs[0][1] as f64];
            let p1 = [f.uvs[i][0] as f64, f.uvs[i][1] as f64];
            let p2 = [f.uvs[i + 1][0] as f64, f.uvs[i + 1][1] as f64];
            let w_area = if f.verts[0] < mesh.verts.len()
                && f.verts[i] < mesh.verts.len()
                && f.verts[i + 1] < mesh.verts.len()
            {
                let va = mesh.verts[f.verts[0]];
                let vb = mesh.verts[f.verts[i]];
                let vc = mesh.verts[f.verts[i + 1]];
                0.5 * (vb - va).cross(vc - va).len()
            } else {
                0.0
            };
            total_world_area += w_area;

            if !(p0[0].is_finite()
                && p0[1].is_finite()
                && p1[0].is_finite()
                && p1[1].is_finite()
                && p2[0].is_finite()
                && p2[1].is_finite())
            {
                degen_world_area += w_area;
                continue;
            }
            let e1x = p1[0] - p0[0];
            let e1y = p1[1] - p0[1];
            let e2x = p2[0] - p0[0];
            let e2y = p2[1] - p0[1];
            let area2 = e1x * e2y - e1y * e2x;
            uv_area_sum += 0.5 * area2.abs();
            if area2.abs() <= 1e-12 {
                degen_world_area += w_area;
                continue;
            }
            let min_gx = ((p0[0].min(p1[0]).min(p2[0]) * (GRID as f64)).floor() as isize)
                .clamp(0, (GRID - 1) as isize) as usize;
            let max_gx = ((p0[0].max(p1[0]).max(p2[0]) * (GRID as f64)).floor() as isize)
                .clamp(0, (GRID - 1) as isize) as usize;
            let min_gy = ((p0[1].min(p1[1]).min(p2[1]) * (GRID as f64)).floor() as isize)
                .clamp(0, (GRID - 1) as isize) as usize;
            let max_gy = ((p0[1].max(p1[1]).max(p2[1]) * (GRID as f64)).floor() as isize)
                .clamp(0, (GRID - 1) as isize) as usize;

            for gy in min_gy..=max_gy {
                let cy = (gy as f64 + 0.5) / (GRID as f64);
                for gx in min_gx..=max_gx {
                    let cx = (gx as f64 + 0.5) / (GRID as f64);
                    let u = ((cx - p0[0]) * e2y - (cy - p0[1]) * e2x) / area2;
                    let v = (e1x * (cy - p0[1]) - e1y * (cx - p0[0])) / area2;
                    let w = 1.0 - u - v;
                    if u >= -1e-6 && v >= -1e-6 && w >= -1e-6 {
                        let cell = gy * GRID + gx;
                        counts[cell] += 1;
                        tri_hits += 1;
                        if owner[cell] == u32::MAX {
                            owner[cell] = island_id;
                        } else if owner[cell] != island_id {
                            inter_island_cells[cell] = true;
                        }
                    }
                }
            }
        }
    }

    let has_uvs = uv_verts > 0;
    let covered = counts.iter().filter(|&&c| c > 0).count();
    let raster_coverage = (covered as f64) / ((GRID * GRID) as f64);
    let overlap_ratio = if tri_hits > 0 {
        ((tri_hits.saturating_sub(covered)) as f64) / (tri_hits as f64)
    } else {
        0.0
    };
    let inter_cnt = inter_island_cells.iter().filter(|&&b| b).count();
    let inter_island_overlap_ratio = if covered > 0 {
        (inter_cnt as f64) / (covered as f64)
    } else {
        0.0
    };
    let area_weighted_degenerate_ratio = if total_world_area > 1e-12 {
        (degen_world_area / total_world_area).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let clean = !has_uvs || (non_finite == 0 && oob == 0 && overlap_ratio <= 0.045);

    UvLayoutAudit {
        has_uvs,
        uv_vert_count: uv_verts,
        non_finite_uvs: non_finite,
        oob_uvs: oob,
        uv_area_sum,
        raster_coverage,
        overlap_ratio,
        inter_island_overlap_ratio,
        area_weighted_degenerate_ratio,
        clean,
    }
}

/// Adaptive face budget cap: `min(max_faces_per_part, 4 * upstream_faces)`.
pub fn adaptive_face_budget(upstream_faces: usize, max_faces_per_part: usize) -> usize {
    let four_x = upstream_faces.saturating_mul(4).max(64);
    max_faces_per_part.min(four_x)
}

/// Deterministic FNV-1a 64-bit hash over vertex coordinates (IEEE-754 bits), face indices, and tags.
pub fn mesh_deterministic_hash(m: &PolyMesh) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x100000001b3);
        }
    };
    mix(&mut h, &(m.verts.len() as u64).to_le_bytes());
    for v in &m.verts {
        // Normalize -0.0 to +0.0 for cross-platform bit determinism
        let x = if v.x == 0.0 { 0.0f64 } else { v.x };
        let y = if v.y == 0.0 { 0.0f64 } else { v.y };
        let z = if v.z == 0.0 { 0.0f64 } else { v.z };
        mix(&mut h, &x.to_bits().to_le_bytes());
        mix(&mut h, &y.to_bits().to_le_bytes());
        mix(&mut h, &z.to_bits().to_le_bytes());
    }
    mix(&mut h, &(m.faces.len() as u64).to_le_bytes());
    for f in &m.faces {
        mix(&mut h, &(f.verts.len() as u64).to_le_bytes());
        for &vi in &f.verts {
            mix(&mut h, &(vi as u64).to_le_bytes());
        }
        mix(&mut h, &(f.tags.len() as u64).to_le_bytes());
        for t in &f.tags {
            mix(&mut h, t.as_bytes());
            mix(&mut h, &[0xff]);
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boolean::{boolean_op, BoolOp};
    use crate::primitives::{make_box, make_cylinder};
    use crate::uv::unwrap_lscm;

    #[test]
    fn identical_and_offset_meshes_match_verify_metrics() {
        let a = make_box(2.0, 1.0, 1.0, 1);
        let same = verify_mesh_against_reference(&a, &a, &VerifyOptions::default());
        assert!(same.passed, "self verify failed: {:?}", same.fail_reasons);
        assert!(same.chamfer < 0.03, "unexpected self chamfer {}", same.chamfer);
        assert!(same.volumetric_iou > 0.99, "unexpected self IoU {}", same.volumetric_iou);
        assert!(
            same.normal_consistency > 0.94,
            "unexpected self normal_consistency {}",
            same.normal_consistency
        );
        let sph = crate::primitives::make_sphere(1.0, 24, 16, 3);
        let sph_same = verify_mesh_against_reference(&sph, &sph, &VerifyOptions::default());
        assert!(sph_same.passed && sph_same.normal_consistency > 0.99);

        let mut shifted = make_box(2.0, 1.0, 1.0, 2);
        shifted.translate(Vec3::new(0.8, 0.0, 0.0));
        let diff = verify_mesh_against_reference(&shifted, &a, &VerifyOptions::default());
        assert!(!diff.passed);
        assert!(diff.volumetric_iou < 0.65);
        assert!(diff.bbox_err >= 0.79);
    }

    #[test]
    fn boolean_diff_has_lower_iou_than_solid_and_slices_cleanly() {
        let base = make_box(4.0, 2.0, 0.4, 1);
        let hole = make_cylinder(0.5, 1.0, 28, 2);
        let holed = boolean_op(&base, &hole, BoolOp::Difference, Some("hole"), 3).expect("bool diff");

        let vs_base = verify_mesh_against_reference(&holed, &base, &VerifyOptions::default());
        assert!(vs_base.watertight && vs_base.non_manifold_edges == 0);
        assert!(vs_base.volumetric_iou < 0.96);

        let vs_self = verify_mesh_against_reference(&holed, &holed, &VerifyOptions::default());
        assert!(vs_self.passed, "holed self verify failed: {:?}", vs_self.fail_reasons);

        let slice = check_sliceability(&holed, 16);
        assert!(slice.passed, "expected 16 closed slices, got {:?}", slice);
        assert!((slice.min_layer_area - slice.max_layer_area).abs() < 0.25);
    }

    #[test]
    fn sliceability_rejects_open_shell_and_uv_audit_detects_overlap() {
        let mut open = make_box(1.0, 1.0, 1.0, 1);
        open.faces.pop();
        let slice = check_sliceability(&open, 8);
        assert!(!slice.passed);

        let mut clean_box = make_box(2.0, 1.5, 1.0, 2);
        let _ = unwrap_lscm(&mut clean_box, 45.0, 0.01).expect("unwrap");
        let audit_ok = verify_uv_layout(&clean_box);
        assert!(audit_ok.has_uvs && audit_ok.clean, "LSCM UVs should be non-overlapping: {:?}", audit_ok);

        let mut stacked = clean_box.clone();
        for f in &mut stacked.faces {
            f.uvs = vec![[0.1, 0.1], [0.8, 0.1], [0.8, 0.8], [0.1, 0.8]]
                .into_iter()
                .take(f.verts.len())
                .collect();
        }
        let audit_bad = verify_uv_layout(&stacked);
        assert!(!audit_bad.clean && audit_bad.overlap_ratio > 0.5, "expected stacked UVs to fail: {:?}", audit_bad);
    }
}
