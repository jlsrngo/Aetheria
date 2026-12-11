//! Crease-aware corner-normal computation shared by exporters and previews.
use crate::io::prelude::*;

/// Use the same 42-degree crease as the studio and zebra renderers.
pub(crate) fn baked_corner_normals(verts: &[Vec3], tris: &[[usize; 3]]) -> Vec<[Vec3; 3]> {
    compute_crease_corner_normals(verts, tris, 42.0_f64.to_radians().cos())
}

/// Compute crease-aware smooth corner normals (`[n0, n1, n2]` per triangle):
/// faces sharing a vertex are averaged only when `dot(n_f, n_other) >= crease_cos` (e.g. cos(42Â°)).
pub(crate) fn compute_crease_corner_normals(
    verts: &[Vec3],
    tris: &[[usize; 3]],
    crease_cos: f64,
) -> Vec<[Vec3; 3]> {
    let mut f_norms: Vec<Vec3> = Vec::with_capacity(tris.len());
    let mut f_areas: Vec<f64> = Vec::with_capacity(tris.len());
    let mut v_tris: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];

    for (fi, &t) in tris.iter().enumerate() {
        let cr = (verts[t[1]] - verts[t[0]]).cross(verts[t[2]] - verts[t[0]]);
        let l = cr.len();
        f_norms.push(if l > 1e-15 {
            cr / l
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        });
        f_areas.push(0.5 * l);
        v_tris[t[0]].push(fi);
        v_tris[t[1]].push(fi);
        v_tris[t[2]].push(fi);
    }

    let mut out = Vec::with_capacity(tris.len());
    for (fi, &t) in tris.iter().enumerate() {
        let nf = f_norms[fi];
        let mut cn = [nf; 3];
        for k in 0..3 {
            let mut acc = Vec3::ZERO;
            for &nb in &v_tris[t[k]] {
                if f_norms[nb].dot(nf) >= crease_cos {
                    acc = acc + f_norms[nb] * f_areas[nb].max(1e-12);
                }
            }
            let l = acc.len();
            cn[k] = if l > 1e-15 { acc / l } else { nf };
        }
        out.push(cn);
    }
    out
}
