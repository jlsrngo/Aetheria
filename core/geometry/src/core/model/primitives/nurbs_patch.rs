//! Tensor-product NURBS surface patch generator (GEO-08): the U×V surface
//! analogue of the existing 1D [`crate::shaping::curves::eval_nurbs_3d`]
//! (Blender surface `Nurb{pntsu/pntsv, orderu/orderv, knots}`).

use crate::core::shaping::curves::{nurbs_basis_with_knots, NurbsKnotMode};
use crate::math::Vec3;
use crate::mesh::PolyMesh;

/// Full NURBS surface patch options supporting cyclic wrapping and knot modes (`C14`, `C16`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NurbsPatchOptions {
    pub degree_u: usize,
    pub degree_v: usize,
    pub res_u: usize,
    pub res_v: usize,
    pub cyclic_u: bool,
    pub cyclic_v: bool,
    pub knot_mode_u: NurbsKnotMode,
    pub knot_mode_v: NurbsKnotMode,
}

impl Default for NurbsPatchOptions {
    fn default() -> Self {
        Self {
            degree_u: 3,
            degree_v: 3,
            res_u: 16,
            res_v: 16,
            cyclic_u: false,
            cyclic_v: false,
            knot_mode_u: NurbsKnotMode::ClampedUniform,
            knot_mode_v: NurbsKnotMode::ClampedUniform,
        }
    }
}

fn axis_knots(n: usize, p: usize, cyclic: bool, mode: NurbsKnotMode) -> Vec<f64> {
    let m = n + p + 1;
    if cyclic || mode == NurbsKnotMode::Uniform {
        return (0..m).map(|i| i as f64 / (m - 1).max(1) as f64).collect();
    }
    if mode == NurbsKnotMode::Bezier {
        let mut knots = Vec::with_capacity(m);
        for _ in 0..=p {
            knots.push(0.0);
        }
        let interior = n.saturating_sub(p + 1);
        let num_segs = ((interior + p - 1) / p.max(1)).max(1);
        let mut seg = 1usize;
        let mut rep = 0usize;
        for _ in 0..interior {
            knots.push(seg as f64 / (num_segs + 1) as f64);
            rep += 1;
            if rep >= p {
                rep = 0;
                seg += 1;
            }
        }
        for _ in 0..=p {
            knots.push(1.0);
        }
        return knots;
    }
    let mut knots = vec![0.0f64; m];
    let internal = (n - p).max(1);
    for (i, knot) in knots.iter_mut().enumerate() {
        if i <= p {
            *knot = 0.0;
        } else if i >= n {
            *knot = 1.0;
        } else {
            *knot = ((i - p) as f64) / (internal as f64);
        }
    }
    knots
}

/// Builds a watertight-edge quad/triangle mesh by evaluating a tensor-product B-spline/NURBS patch,
/// emitting per-corner UVs (`0..=1`) and deduplicating collapsed pole vertices (`C13`/`C14`/`C16`).
pub fn make_nurbs_patch(
    ctrl: &[Vec<Vec3>],
    weights: Option<&[Vec<f64>]>,
    degree_u: usize,
    degree_v: usize,
    res_u: usize,
    res_v: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    make_nurbs_patch_ex(
        ctrl,
        weights,
        &NurbsPatchOptions {
            degree_u,
            degree_v,
            res_u,
            res_v,
            ..NurbsPatchOptions::default()
        },
        op_id,
    )
}

pub fn make_nurbs_patch_ex(
    ctrl: &[Vec<Vec3>],
    weights: Option<&[Vec<f64>]>,
    opts: &NurbsPatchOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let nu_raw = ctrl.len();
    if nu_raw < 2 {
        return Err("[CHECK] nurbs patch requires at least 2 control rows".into());
    }
    if nu_raw > 256 {
        return Err("[CHECK] nurbs patch exceeds 256 control rows".into());
    }
    let nv_raw = ctrl[0].len();
    if nv_raw < 2 {
        return Err("[CHECK] nurbs patch requires at least 2 control columns".into());
    }
    if nv_raw > 256 {
        return Err("[CHECK] nurbs patch exceeds 256 control columns".into());
    }
    if ctrl.iter().any(|row| row.len() != nv_raw) {
        return Err("[CHECK] nurbs patch control grid is ragged".into());
    }
    if ctrl
        .iter()
        .flatten()
        .any(|p| !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()))
    {
        return Err("[CHECK] nurbs patch control points must be finite".into());
    }
    if let Some(ws) = weights {
        if ws.len() != nu_raw || ws.iter().any(|row| row.len() != nv_raw) {
            return Err("[CHECK] nurbs patch weights shape must match control grid".into());
        }
        if ws.iter().flatten().any(|w| !w.is_finite() || *w <= 0.0) {
            return Err("[CHECK] nurbs patch weights must be finite and > 0".into());
        }
    }
    if opts.res_u == 0 || opts.res_v == 0 || opts.res_u > 256 || opts.res_v > 256 {
        return Err("[CHECK] nurbs patch resolution must be within 1..=256".into());
    }
    let du = opts.degree_u.clamp(1, nu_raw - 1);
    let dv = opts.degree_v.clamp(1, nv_raw - 1);

    // Wrap cyclic rows/columns cleanly before basis evaluation.
    let nu_eff = if opts.cyclic_u { nu_raw + du } else { nu_raw };
    let nv_eff = if opts.cyclic_v { nv_raw + dv } else { nv_raw };
    let ku = axis_knots(nu_eff, du, opts.cyclic_u, opts.knot_mode_u);
    let kv = axis_knots(nv_eff, dv, opts.cyclic_v, opts.knot_mode_v);

    let ru = opts.res_u;
    let rv = opts.res_v;
    let cols = if opts.cyclic_u { ru } else { ru + 1 };
    let rows = if opts.cyclic_v { rv } else { rv + 1 };
    let mut mesh = PolyMesh::new();
    mesh.active_uv_layer = Some("UVMap".into());
    let mut grid_pts: Vec<(Vec3, [f32; 2])> = Vec::with_capacity(cols * rows);
    for iv in 0..rows {
        let fv = iv as f64 / rv as f64;
        let v = kv[dv] + (kv[nv_eff] - kv[dv]) * fv;
        let bv = nurbs_basis_with_knots(nv_eff, dv, &kv, v);
        for iu in 0..cols {
            let fu = iu as f64 / ru as f64;
            let u = ku[du] + (ku[nu_eff] - ku[du]) * fu;
            let bu = nurbs_basis_with_knots(nu_eff, du, &ku, u);
            let mut num = Vec3::ZERO;
            let mut den = 0.0f64;
            for i in 0..nu_eff {
                if bu[i] == 0.0 {
                    continue;
                }
                let ci = i % nu_raw;
                for j in 0..nv_eff {
                    if bv[j] == 0.0 {
                        continue;
                    }
                    let cj = j % nv_raw;
                    let w = weights.map(|ws| ws[ci][cj]).unwrap_or(1.0);
                    let bw = bu[i] * bv[j] * w;
                    num += ctrl[ci][cj] * bw;
                    den += bw;
                }
            }
            let p = if den.abs() > 1e-14 {
                num / den
            } else {
                ctrl[nu_raw - 1][nv_raw - 1]
            };
            grid_pts.push((p, [fu as f32, fv as f32]));
        }
    }

    // Deduplicate collapsed pole rows AND columns (`C16`, `G-C-02`) without merging non-pole grid points.
    let mut v_remap: Vec<usize> = vec![usize::MAX; grid_pts.len()];
    let mut is_row_pole = vec![false; rows];
    for iv in 0..rows {
        let row_start = iv * cols;
        let p0 = grid_pts[row_start].0;
        if cols > 1 && (1..cols).all(|iu| (grid_pts[row_start + iu].0 - p0).len_sq() < 1e-22) {
            is_row_pole[iv] = true;
            let pid = mesh.add_vert(p0);
            for iu in 0..cols {
                v_remap[row_start + iu] = pid;
            }
        }
    }
    for iu in 0..cols {
        let p0 = grid_pts[iu].0;
        if rows > 1 && (1..rows).all(|iv| (grid_pts[iv * cols + iu].0 - p0).len_sq() < 1e-22) {
            let pid = (0..rows)
                .filter(|&iv| is_row_pole[iv])
                .map(|iv| v_remap[iv * cols + iu])
                .find(|&id| id != usize::MAX)
                .unwrap_or_else(|| mesh.add_vert(p0));
            for iv in 0..rows {
                if v_remap[iv * cols + iu] == usize::MAX {
                    v_remap[iv * cols + iu] = pid;
                }
            }
        }
    }
    for idx in 0..grid_pts.len() {
        if v_remap[idx] == usize::MAX {
            v_remap[idx] = mesh.add_vert(grid_pts[idx].0);
        }
    }

    let mut uv_rows = Vec::with_capacity(ru * rv);
    for iv in 0..rv {
        let iv_next = if opts.cyclic_v { (iv + 1) % rows } else { iv + 1 };
        let uv_v1 = (iv + 1) as f32 / rv as f32;
        for iu in 0..ru {
            let iu_next = if opts.cyclic_u { (iu + 1) % cols } else { iu + 1 };
            let uv_u1 = (iu + 1) as f32 / ru as f32;
            let raw = [
                (v_remap[iv * cols + iu], [iu as f32 / ru as f32, iv as f32 / rv as f32]),
                (v_remap[iv * cols + iu_next], [uv_u1, iv as f32 / rv as f32]),
                (v_remap[iv_next * cols + iu_next], [uv_u1, uv_v1]),
                (v_remap[iv_next * cols + iu], [iu as f32 / ru as f32, uv_v1]),
            ];
            let mut dedup: smallvec::SmallVec<[(usize, [f32; 2]); 4]> = smallvec::SmallVec::new();
            for item in raw {
                if !dedup.iter().any(|&(vi, _)| vi == item.0) {
                    dedup.push(item);
                }
            }
            if dedup.len() < 3 {
                continue;
            }
            let verts: smallvec::SmallVec<[usize; 4]> = dedup.iter().map(|&(vi, _)| vi).collect();
            let uvs: Vec<[f32; 2]> = dedup.iter().map(|&(_, uv)| uv).collect();
            let fi = mesh.add_face(verts, op_id, None);
            mesh.faces[fi].uvs = uvs.clone();
            uv_rows.push(uvs);
        }
    }
    mesh.uv_layers.insert("UVMap".into(), uv_rows);
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn nurbs_patch_planar_bilinear_corners_exact() {
        let ctrl = vec![
            vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)],
            vec![v(0.0, 1.0, 0.0), v(1.0, 1.0, 0.0)],
        ];
        let m = make_nurbs_patch(&ctrl, None, 1, 1, 2, 2, 1).unwrap();
        assert_eq!(m.verts.len(), 9);
        assert_eq!(m.faces.len(), 4);
        assert!(m.verts.iter().all(|p| p.z.abs() < 1e-12), "planar patch stays in z=0");
        assert!((m.verts[0] - v(0.0, 0.0, 0.0)).len() < 1e-12);
        assert!((m.verts[8] - v(1.0, 1.0, 0.0)).len() < 1e-12);
        let bb = m.aabb();
        assert!((bb.min.x).abs() < 1e-12 && (bb.max.x - 1.0).abs() < 1e-12);
        assert!((bb.min.y).abs() < 1e-12 && (bb.max.y - 1.0).abs() < 1e-12);
    }

    #[test]
    fn nurbs_patch_quadratic_plane_and_rational_bulge() {
        let mut ctrl: Vec<Vec<Vec3>> = (0..3)
            .map(|j| {
                (0..3)
                    .map(|i| v(i as f64 * 0.5, j as f64 * 0.5, 0.0))
                    .collect()
            })
            .collect();
        let m = make_nurbs_patch(&ctrl, None, 2, 2, 4, 4, 1).unwrap();
        assert_eq!(m.verts.len(), 25);
        assert_eq!(m.faces.len(), 16);
        assert!(m.verts.iter().all(|p| p.z.abs() < 1e-12), "quadratic plane stays planar");

        // Raise the center control point and give it a dominant weight: the
        // evaluated center must bulge strongly toward it (rational effect).
        ctrl[1][1] = v(0.5, 0.5, 1.0);
        let weights: Vec<Vec<f64>> = (0..3)
            .map(|j| (0..3).map(|i| if i == 1 && j == 1 { 40.0 } else { 1.0 }).collect())
            .collect();
        let bulged = make_nurbs_patch(&ctrl, Some(&weights), 2, 2, 2, 2, 1).unwrap();
        let center = bulged.verts[4];
        assert!(center.z > 0.5, "rational bulge center z={} must exceed 0.5", center.z);
    }

    #[test]
    fn nurbs_patch_rejects_ragged_and_mismatched_weights() {
        let ragged = vec![vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)], vec![v(0.0, 1.0, 0.0)]];
        let err = make_nurbs_patch(&ragged, None, 1, 1, 2, 2, 1).unwrap_err();
        assert!(err.contains("[CHECK]"), "{err}");

        let ctrl = vec![
            vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)],
            vec![v(0.0, 1.0, 0.0), v(1.0, 1.0, 0.0)],
        ];
        let bad_weights = vec![vec![1.0, 1.0]];
        let err = make_nurbs_patch(&ctrl, Some(&bad_weights), 1, 1, 2, 2, 1).unwrap_err();
        assert!(err.contains("[CHECK]"), "{err}");
    }

    #[test]
    fn nurbs_patch_bezier_mode_and_col_pole_dedup() {
        // 4 U-rows (Bezier cubic) x 3 V-cols: U=0 is a pinched column pole (0,0,0),
        // while U>0 spreads in Y so triangles meet cleanly at a single pole vertex.
        let ctrl = vec![
            vec![v(0.0, 0.0, 0.0), v(0.0, 0.0, 0.0), v(0.0, 0.0, 0.0)],
            vec![v(1.0, 0.0, 0.0), v(1.0, 1.0, 0.0), v(1.0, 2.0, 0.0)],
            vec![v(2.0, 0.0, 0.0), v(2.0, 1.0, 0.0), v(2.0, 2.0, 0.0)],
            vec![v(3.0, 0.0, 0.0), v(3.0, 1.0, 0.0), v(3.0, 2.0, 0.0)],
        ];
        let m = make_nurbs_patch_ex(
            &ctrl,
            None,
            &NurbsPatchOptions {
                degree_u: 3,
                degree_v: 1,
                res_u: 4,
                res_v: 4,
                cyclic_u: false,
                cyclic_v: false,
                knot_mode_u: NurbsKnotMode::Bezier,
                knot_mode_v: NurbsKnotMode::ClampedUniform,
            },
            1,
        )
        .unwrap();
        assert!(!m.verts.is_empty() && !m.faces.is_empty());
        assert!(
            m.faces.iter().any(|f| f.verts.len() == 3),
            "pinched U=0 pole should emit deduped triangles"
        );
        // Cyclic custom knot validation (G-C-02): eff_n = 4 + 3 = 7 => m = 11.
        let custom: Vec<f64> = (0..11).map(|i| i as f64 * 0.5).collect();
        let c = crate::core::shaping::curves::eval_nurbs_3d_opts(
            &[v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(-1.0, 0.0, 0.0), v(0.0, -1.0, 0.0)],
            None,
            &crate::core::shaping::curves::NurbsCurveOptions {
                degree: 3,
                resolution_per_span: 6,
                cyclic: true,
                knot_mode: NurbsKnotMode::Custom,
                custom_knots: custom,
            },
        )
        .unwrap();
        assert!(c.len() >= 12);
    }
}
