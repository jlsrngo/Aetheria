//! Adaptive exact-sign geometric predicates (kernel parity K7): sign of the
//! `orient2d` / `orient3d` determinants in the style of Shewchuk's robust
//! predicates — a floating-point filter with a conservative error bound, and
//! an exact integer-arithmetic fallback (coordinates decomposed into
//! mantissa × 2^exp and scaled to a common exponent, determinant evaluated
//! with a small arbitrary-precision integer). The result is the exact sign
//! (-1, 0, +1) of the determinant of the given f64 inputs whenever they are
//! finite; near-degenerate configurations that f64 evaluation rounds to zero
//! or the wrong sign are decided exactly. Orchestration (BVH, clipping,
//! repair) is unchanged; tolerances elsewhere remain as they were.

use crate::math::Vec3;
use std::cmp::Ordering;

/// Filter bound as a fraction of the sum of absolute determinant terms.
/// Shewchuk's tight constant is ~`3 * 2^-52`; this deliberately conservative
/// `2^-40` (≈9000 ulps of the term sum) keeps the filter rigorous for the
/// difference-based determinant form while still deciding almost every
/// generic configuration in plain f64.
const FILTER_REL_BOUND: f64 = 1.0 / 1_099_511_627_776.0; // 2^-40

/// Exact sign of det(b-a, c-a) for 2D points `(x, y)`.
pub(crate) fn orient2d_sign(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> i32 {
    if ![a.0, a.1, b.0, b.1, c.0, c.1].iter().all(|x| x.is_finite()) {
        let det = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        return sign_of(det);
    }
    let d1 = (b.0 - a.0, b.1 - a.1);
    let d2 = (c.0 - a.0, c.1 - a.1);
    let p1 = d1.0 * d2.1;
    let p2 = d1.1 * d2.0;
    let det = p1 - p2;
    let sum_abs = p1.abs() + p2.abs();
    if det.is_finite()
        && sum_abs.is_finite()
        && det.abs() > sum_abs * FILTER_REL_BOUND
    {
        return sign_of(det);
    }
    orient2d_exact(a, b, c)
}

/// Exact sign of det(b-a, c-a, d-a) (positive iff `d` lies to the positive
/// side of the oriented plane through `a`, `b`, `c`).
pub(crate) fn orient3d_sign(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> i32 {
    let coords = [a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z, d.x, d.y, d.z];
    if !coords.iter().all(|x| x.is_finite()) {
        let d1 = b - a;
        let d2 = c - a;
        let d3 = d - a;
        return sign_of(d1.dot(d2.cross(d3)));
    }
    let d1 = b - a;
    let d2 = c - a;
    let d3 = d - a;
    let t1 = d1.x * d2.y * d3.z;
    let t2 = d1.x * d2.z * d3.y;
    let t3 = d1.y * d2.z * d3.x;
    let t4 = d1.y * d2.x * d3.z;
    let t5 = d1.z * d2.x * d3.y;
    let t6 = d1.z * d2.y * d3.x;
    let det = t1 - t2 + t3 - t4 + t5 - t6;
    let sum_abs = t1.abs() + t2.abs() + t3.abs() + t4.abs() + t5.abs() + t6.abs();
    if det.is_finite()
        && sum_abs.is_finite()
        && sum_abs > 0.0
        && det.abs() > sum_abs * FILTER_REL_BOUND
    {
        return sign_of(det);
    }
    orient3d_exact(a, b, c, d)
}

#[inline]
fn sign_of(x: f64) -> i32 {
    if x > 0.0 {
        1
    } else if x < 0.0 {
        -1
    } else {
        0
    }
}

fn orient2d_exact(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> i32 {
    let coords = [a.0, a.1, b.0, b.1, c.0, c.1];
    let Some(emin) = min_exponent(&coords) else {
        return 0;
    };
    let s = |x: f64| scaled_int(x, emin);
    let d1x = s(b.0).sub(&s(a.0));
    let d1y = s(b.1).sub(&s(a.1));
    let d2x = s(c.0).sub(&s(a.0));
    let d2y = s(c.1).sub(&s(a.1));
    d1x.mul(&d2y).sub(&d1y.mul(&d2x)).sign()
}

fn orient3d_exact(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> i32 {
    let coords = [a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z, d.x, d.y, d.z];
    let Some(emin) = min_exponent(&coords) else {
        return 0;
    };
    let s = |x: f64| scaled_int(x, emin);
    let sub3 = |u: Vec3, v: Vec3| {
        (
            s(u.x).sub(&s(v.x)),
            s(u.y).sub(&s(v.y)),
            s(u.z).sub(&s(v.z)),
        )
    };
    let (d1x, d1y, d1z) = sub3(b, a);
    let (d2x, d2y, d2z) = sub3(c, a);
    let (d3x, d3y, d3z) = sub3(d, a);
    let det = d1x
        .mul(&d2y.mul(&d3z).sub(&d2z.mul(&d3y)))
        .sub(&d1y.mul(&d2x.mul(&d3z).sub(&d2z.mul(&d3x))))
        .add(&d1z.mul(&d2x.mul(&d3y).sub(&d2y.mul(&d3x))));
    det.sign()
}

/// Decompose a finite f64 into `(mantissa, exp)` with `x = mantissa * 2^exp`.
fn decompose(x: f64) -> (i64, i32) {
    let bits = x.to_bits();
    let negative = bits >> 63 != 0;
    let exp_field = ((bits >> 52) & 0x7ff) as i32;
    let frac = (bits & ((1u64 << 52) - 1)) as i64;
    let (mag, exp) = if exp_field == 0 {
        (frac, -1074) // subnormal (or zero): no implicit leading bit
    } else {
        ((1i64 << 52) | frac, exp_field - 1023 - 52)
    };
    (if negative { -mag } else { mag }, exp)
}

fn min_exponent(coords: &[f64]) -> Option<i32> {
    let mut emin: Option<i32> = None;
    for &x in coords {
        let (m, e) = decompose(x);
        if m != 0 {
            emin = Some(emin.map_or(e, |cur| cur.min(e)));
        }
    }
    emin
}

/// `x / 2^emin` as an exact integer (emin <= x's own exponent).
fn scaled_int(x: f64, emin: i32) -> BigInt {
    let (m, e) = decompose(x);
    if m == 0 {
        return BigInt::zero();
    }
    BigInt::from_i64(m).shl_bits((e - emin) as usize)
}

/// Minimal signed arbitrary-precision integer: magnitude in little-endian
/// u32 limbs (trimmed), separate sign flag; zero is empty magnitude.
#[derive(Clone, Debug, PartialEq, Eq)]
struct BigInt {
    neg: bool,
    mag: Vec<u32>,
}

impl BigInt {
    fn zero() -> Self {
        Self { neg: false, mag: Vec::new() }
    }

    fn from_i64(v: i64) -> Self {
        if v == 0 {
            return Self::zero();
        }
        let abs = v.unsigned_abs();
        let mut mag = vec![abs as u32, (abs >> 32) as u32];
        while mag.last() == Some(&0) {
            mag.pop();
        }
        Self { neg: v < 0, mag }
    }

    fn sign(&self) -> i32 {
        if self.mag.is_empty() {
            0
        } else if self.neg {
            -1
        } else {
            1
        }
    }

    fn shl_bits(&self, bits: usize) -> Self {
        if self.mag.is_empty() || bits == 0 {
            return self.clone();
        }
        let word_shift = bits / 32;
        let bit_shift = bits % 32;
        let mut mag = vec![0u32; word_shift];
        if bit_shift == 0 {
            mag.extend_from_slice(&self.mag);
        } else {
            let mut carry = 0u32;
            for &limb in &self.mag {
                mag.push((limb << bit_shift) | carry);
                carry = limb >> (32 - bit_shift);
            }
            if carry != 0 {
                mag.push(carry);
            }
        }
        Self { neg: self.neg, mag }
    }

    fn negated(&self) -> Self {
        if self.mag.is_empty() {
            Self::zero()
        } else {
            Self { neg: !self.neg, mag: self.mag.clone() }
        }
    }

    fn add(&self, other: &Self) -> Self {
        if self.sign() == 0 {
            return other.clone();
        }
        if other.sign() == 0 {
            return self.clone();
        }
        if self.neg == other.neg {
            let mut out = Self { neg: self.neg, mag: add_mag(&self.mag, &other.mag) };
            out.trim();
            out
        } else {
            match cmp_mag(&self.mag, &other.mag) {
                Ordering::Equal => Self::zero(),
                Ordering::Greater => {
                    let mut out = Self { neg: self.neg, mag: sub_mag(&self.mag, &other.mag) };
                    out.trim();
                    out
                }
                Ordering::Less => {
                    let mut out = Self { neg: other.neg, mag: sub_mag(&other.mag, &self.mag) };
                    out.trim();
                    out
                }
            }
        }
    }

    fn sub(&self, other: &Self) -> Self {
        self.add(&other.negated())
    }

    fn mul(&self, other: &Self) -> Self {
        if self.sign() == 0 || other.sign() == 0 {
            return Self::zero();
        }
        let mut mag = vec![0u32; self.mag.len() + other.mag.len() + 1];
        for (i, &a) in self.mag.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &b) in other.mag.iter().enumerate() {
                let cur = mag[i + j] as u64 + a as u64 * b as u64 + carry;
                mag[i + j] = cur as u32;
                carry = cur >> 32;
            }
            let mut k = i + other.mag.len();
            while carry != 0 {
                let cur = mag[k] as u64 + carry;
                mag[k] = cur as u32;
                carry = cur >> 32;
                k += 1;
            }
        }
        let mut out = Self { neg: self.neg != other.neg, mag };
        out.trim();
        out
    }

    fn trim(&mut self) {
        while self.mag.last() == Some(&0) {
            self.mag.pop();
        }
        if self.mag.is_empty() {
            self.neg = false;
        }
    }
}

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    if a.len() != b.len() {
        return a.len().cmp(&b.len());
    }
    for i in (0..a.len()).rev() {
        if a[i] != b[i] {
            return a[i].cmp(&b[i]);
        }
    }
    Ordering::Equal
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let n = a.len().max(b.len());
    let mut out = Vec::with_capacity(n + 1);
    let mut carry = 0u64;
    for i in 0..n {
        let cur = *a.get(i).unwrap_or(&0) as u64 + *b.get(i).unwrap_or(&0) as u64 + carry;
        out.push(cur as u32);
        carry = cur >> 32;
    }
    if carry != 0 {
        out.push(carry as u32);
    }
    out
}

/// `a - b` on magnitudes; requires `a >= b`.
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i64;
    for i in 0..a.len() {
        let cur = a[i] as i64 - *b.get(i).unwrap_or(&0) as i64 - borrow;
        if cur < 0 {
            out.push((cur + (1i64 << 32)) as u32);
            borrow = 1;
        } else {
            out.push(cur as u32);
            borrow = 0;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn orient_signs_match_exact_integer_determinants() {
        // Independent oracle: i128 determinant over small integer coordinates.
        let mut state = 0x1234_5678_9abc_def0u64;
        let mut next = move |range: i128| -> i128 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % 17) as i128 - range
        };
        for _ in 0..4000 {
            let p: [Vec3; 4] = core::array::from_fn(|_| {
                v(next(8) as f64, next(8) as f64, next(8) as f64)
            });
            let ints = |q: Vec3| (q.x as i128, q.y as i128, q.z as i128);
            let (ax, ay, az) = ints(p[0]);
            let d = |q: Vec3| {
                let (x, y, z) = ints(q);
                (x - ax, y - ay, z - az)
            };
            let (d1x, d1y, d1z) = d(p[1]);
            let (d2x, d2y, d2z) = d(p[2]);
            let (d3x, d3y, d3z) = d(p[3]);
            let det = d1x * (d2y * d3z - d2z * d3y) - d1y * (d2x * d3z - d2z * d3x)
                + d1z * (d2x * d3y - d2y * d3x);
            let want = det.signum() as i32;
            assert_eq!(
                orient3d_sign(p[0], p[1], p[2], p[3]),
                want,
                "orient3d {p:?} det={det}"
            );
            let (ex, ey, _) = d(p[3]);
            let det2 = d1x * ey - d1y * ex;
            assert_eq!(
                orient2d_sign(
                    (p[0].x, p[0].y),
                    (p[1].x, p[1].y),
                    (p[3].x, p[3].y)
                ),
                det2.signum() as i32,
                "orient2d det={det2}"
            );
            let _ = (d2x, d2y, d2z, d3x, d3y, d3z);
        }
    }

    #[test]
    fn orient3d_exact_where_f64_cancels_to_zero() {
        // det = (2^27+1)(2^27-1) - 2^27*2^27 = -1 exactly, but both f64
        // products round to 2^54, so the naive f64 determinant is 0.
        let n = 268_435_456.0f64; // 2^27
        let a = v(0.0, 0.0, 0.0);
        let b = v(n + 1.0, n, 0.0);
        let c = v(n, n - 1.0, 0.0);
        let d = v(0.0, 0.0, 1.0);
        let naive = (b - a).dot((c - a).cross(d - a));
        assert_eq!(naive, 0.0, "fixture must actually cancel in f64");
        assert_eq!(orient3d_sign(a, b, c, d), -1);
        // Swapped b/c flips the exact sign; mirrored d flips it back.
        assert_eq!(orient3d_sign(a, c, b, d), 1);
        assert_eq!(orient3d_sign(a, b, c, v(0.0, 0.0, -1.0)), 1);
        // 2D analogue: det = -1 exactly, f64 products both round to 2^54.
        assert_eq!(
            orient2d_sign((0.0, 0.0), (n + 1.0, n), (n, n - 1.0)),
            -1
        );
    }

    #[test]
    fn orient3d_exact_zero_for_coplanar_large_coords() {
        // Integer points (exactly representable): d = b + c - a is exactly
        // coplanar with a, b, c by construction (all in the z=0 plane here).
        let a = v(123_456.0, -78_910.0, 0.0);
        let b = v(1.0e9 + 1.0, 2.0e9, 0.0);
        let c = v(-4.0e8, 5.0e9, 0.0);
        let d = b + c - a;
        assert_eq!(orient3d_sign(a, b, c, d), 0);
        // A point a tiny exact step (2^-30 in z) off that plane is decided
        // nonzero with the sign of (b-a)x(c-a) z-component (positive here),
        // far below any absolute plane tolerance used by the boolean engine.
        let d2 = d + v(0.0, 0.0, f64::powi(2.0, -30));
        assert_eq!(orient3d_sign(a, b, c, d2), 1);
        let d3 = d - v(0.0, 0.0, f64::powi(2.0, -30));
        assert_eq!(orient3d_sign(a, b, c, d3), -1);
    }

    #[test]
    fn orient3d_tiny_determinant_below_plane_eps() {
        // det = 2^-60: volumes/tolerances at 1e-7 would call this coplanar;
        // the exact predicate still returns the true sign.
        let a = v(0.0, 0.0, 0.0);
        let b = v(1.0, 0.0, 0.0);
        let c = v(0.0, 1.0, 0.0);
        let d = v(1.0, 1.0, f64::powi(2.0, -60));
        assert_eq!(orient3d_sign(a, b, c, d), 1);
        let dneg = v(1.0, 1.0, -f64::powi(2.0, -60));
        assert_eq!(orient3d_sign(a, b, c, dneg), -1);
    }
}
