//! Exact triangle geometry predicates (closest point, intersection).
use crate::math::Vec3;

use super::build::ray_tri;

/// Exact closest point on triangle `(a, b, c)` returning `(point, bary_a, bary_b, bary_c)`.
pub fn closest_pt_on_tri(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, f64, f64, f64) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, 1.0, 0.0, 0.0);
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, 0.0, 1.0, 0.0);
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, 1.0 - v, v, 0.0);
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, 0.0, 0.0, 1.0);
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, 1.0 - w, 0.0, w);
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, 0.0, 1.0 - w, w);
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let u = 1.0 - v - w;
    (a + ab * v + ac * w, u, v, w)
}

/// Strict non-adjacent triangle-triangle intersection test (segment-vs-triangle piercing).
/// Uses a small interior margin `1e-7` so flush touching boundaries never false-positive.
pub(crate) fn tri_tri_intersect_strict(
    a0: Vec3,
    a1: Vec3,
    a2: Vec3,
    b0: Vec3,
    b1: Vec3,
    b2: Vec3,
) -> bool {
    let na = (a1 - a0).cross(a2 - a0);
    let na_len = na.len();
    if na_len < 1e-14 {
        return false;
    }
    let eps_a = 1e-8 * na_len;
    let db0 = (b0 - a0).dot(na);
    let db1 = (b1 - a0).dot(na);
    let db2 = (b2 - a0).dot(na);
    if (db0 > eps_a && db1 > eps_a && db2 > eps_a) || (db0 < -eps_a && db1 < -eps_a && db2 < -eps_a)
    {
        return false;
    }

    let nb = (b1 - b0).cross(b2 - b0);
    let nb_len = nb.len();
    if nb_len < 1e-14 {
        return false;
    }
    let eps_b = 1e-8 * nb_len;
    let da0 = (a0 - b0).dot(nb);
    let da1 = (a1 - b0).dot(nb);
    let da2 = (a2 - b0).dot(nb);
    if (da0 > eps_b && da1 > eps_b && da2 > eps_b) || (da0 < -eps_b && da1 < -eps_b && da2 < -eps_b)
    {
        return false;
    }

    let seg_pierces = |p0: Vec3, p1: Vec3, t0: Vec3, t1: Vec3, t2: Vec3| -> bool {
        let dir = p1 - p0;
        if let Some((t, u, v)) = ray_tri(p0, dir, t0, t1, t2, 1e-6, 1.0 - 1e-6) {
            let _ = t;
            u > 1e-6 && v > 1e-6 && (u + v) < 1.0 - 1e-6
        } else {
            false
        }
    };

    if seg_pierces(a0, a1, b0, b1, b2)
        || seg_pierces(a1, a2, b0, b1, b2)
        || seg_pierces(a2, a0, b0, b1, b2)
        || seg_pierces(b0, b1, a0, a1, a2)
        || seg_pierces(b1, b2, a0, a1, a2)
        || seg_pierces(b2, b0, a0, a1, a2)
    {
        return true;
    }

    false
}
