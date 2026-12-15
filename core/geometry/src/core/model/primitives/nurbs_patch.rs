//! Tensor-product NURBS surface patch generator (GEO-08): the U×V surface
//! analogue of the existing 1D [`crate::shaping::curves::eval_nurbs_3d`]
//! (Blender surface `Nurb{pntsu/pntsv, orderu/orderv, knots}`).

use crate::core::shaping::curves::nurbs_basis_weights;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;

/// Builds a watertight-edge (open sheet) quad mesh by evaluating a
/// tensor-product B-spline/NURBS patch over a `nu x nv` control grid
/// (`ctrl[i][j]`, optional rational `weights[i][j]`).
///
/// Degrees are clamped per axis to `1..=min(n-1, 5)` (same policy as
/// `eval_nurbs_3d`); knots are clamped uniform (arbitrary user knot vectors
/// are a documented deviation — control points are absolute coordinates,
/// so no additional placement transform is applied). Resolutions clamp to
/// `1..=128` per axis. The sheet is open: boundary edges are unshared.
pub fn make_nurbs_patch(
    ctrl: &[Vec<Vec3>],
    weights: Option<&[Vec<f64>]>,
    degree_u: usize,
    degree_v: usize,
    res_u: usize,
    res_v: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let nu = ctrl.len();
    if nu < 2 {
        return Err("[CHECK] nurbs patch requires at least 2 control rows".into());
    }
    if nu > 128 {
        return Err("[CHECK] nurbs patch exceeds 128 control rows".into());
    }
    let nv = ctrl[0].len();
    if nv < 2 {
        return Err("[CHECK] nurbs patch requires at least 2 control columns".into());
    }
    if nv > 128 {
        return Err("[CHECK] nurbs patch exceeds 128 control columns".into());
    }
    if ctrl.iter().any(|row| row.len() != nv) {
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
        if ws.len() != nu || ws.iter().any(|row| row.len() != nv) {
            return Err("[CHECK] nurbs patch weights shape must match control grid".into());
        }
        if ws.iter().flatten().any(|w| !w.is_finite()) {
            return Err("[CHECK] nurbs patch weights must be finite".into());
        }
    }
    let du = degree_u.clamp(1, (nu - 1).min(5));
    let dv = degree_v.clamp(1, (nv - 1).min(5));
    let ru = res_u.clamp(1, 128);
    let rv = res_v.clamp(1, 128);

    let mut mesh = PolyMesh::new();
    for iv in 0..=rv {
        let v = iv as f64 / rv as f64;
        let bv = nurbs_basis_weights(nv, dv, v);
        for iu in 0..=ru {
            let u = iu as f64 / ru as f64;
            let bu = nurbs_basis_weights(nu, du, u);
            let mut num = Vec3::ZERO;
            let mut den = 0.0f64;
            for i in 0..nu {
                if bu[i] == 0.0 {
                    continue;
                }
                for j in 0..nv {
                    if bv[j] == 0.0 {
                        continue;
                    }
                    let w = weights.map(|ws| ws[i][j]).unwrap_or(1.0).max(1e-6);
                    let bw = bu[i] * bv[j] * w;
                    num = num + ctrl[i][j] * bw;
                    den += bw;
                }
            }
            let p = if den.abs() > 1e-12 {
                num / den
            } else {
                ctrl[nu - 1][nv - 1]
            };
            mesh.add_vert(p);
        }
    }
    let idx = |iu: usize, iv: usize| iv * (ru + 1) + iu;
    for iv in 0..rv {
        for iu in 0..ru {
            mesh.add_face(
                smallvec![
                    idx(iu, iv),
                    idx(iu + 1, iv),
                    idx(iu + 1, iv + 1),
                    idx(iu, iv + 1)
                ],
                op_id,
                None,
            );
        }
    }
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
}
