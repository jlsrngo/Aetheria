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
#[inline]
pub(crate) fn orient2d_sign(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> i32 {
    if !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite() && c.0.is_finite() && c.1.is_finite()) {
        let det = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        return sign_of(det);
    }
    let d1x = b.0 - a.0;
    let d1y = b.1 - a.1;
    let d2x = c.0 - a.0;
    let d2y = c.1 - a.1;
    if (d1x == 0.0 && d2x == 0.0)
        || (d1y == 0.0 && d2y == 0.0)
        || (d1x == 0.0 && d1y == 0.0)
        || (d2x == 0.0 && d2y == 0.0)
        || (d1x == d2x && d1y == d2y)
    {
        return 0;
    }
    let p1 = d1x * d2y;
    let p2 = d1y * d2x;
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
#[inline]
pub(crate) fn orient3d_sign(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> i32 {
    if !(a.is_finite() && b.is_finite() && c.is_finite() && d.is_finite()) {
        let d1 = b - a;
        let d2 = c - a;
        let d3 = d - a;
        return sign_of(d1.dot(d2.cross(d3)));
    }
    let d1 = b - a;
    let d2 = c - a;
    let d3 = d - a;
    if (d1.x == 0.0 && d2.x == 0.0 && d3.x == 0.0)
        || (d1.y == 0.0 && d2.y == 0.0 && d3.y == 0.0)
        || (d1.z == 0.0 && d2.z == 0.0 && d3.z == 0.0)
        || (d1.x == 0.0 && d1.y == 0.0 && d1.z == 0.0)
        || (d2.x == 0.0 && d2.y == 0.0 && d2.z == 0.0)
        || (d3.x == 0.0 && d3.y == 0.0 && d3.z == 0.0)
    {
        return 0;
    }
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
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct BigInt {
    neg: bool,
    mag: Vec<u32>,
}

impl BigInt {
    pub(crate) fn zero() -> Self {
        Self { neg: false, mag: Vec::new() }
    }

    pub(crate) fn one() -> Self {
        Self { neg: false, mag: vec![1] }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }

    pub(crate) fn is_one(&self) -> bool {
        !self.neg && self.mag.len() == 1 && self.mag[0] == 1
    }

    pub(crate) fn from_i64(v: i64) -> Self {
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

    pub(crate) fn abs(&self) -> Self {
        Self { neg: false, mag: self.mag.clone() }
    }

    pub(crate) fn sign(&self) -> i32 {
        if self.mag.is_empty() {
            0
        } else if self.neg {
            -1
        } else {
            1
        }
    }

    pub(crate) fn bit_len(&self) -> usize {
        match self.mag.last() {
            None => 0,
            Some(&top) => (self.mag.len() - 1) * 32 + (32 - top.leading_zeros() as usize),
        }
    }

    pub(crate) fn trailing_zeros(&self) -> usize {
        for (i, &limb) in self.mag.iter().enumerate() {
            if limb != 0 {
                return i * 32 + limb.trailing_zeros() as usize;
            }
        }
        0
    }

    pub(crate) fn shl_bits(&self, bits: usize) -> Self {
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

    pub(crate) fn shr_bits(&self, bits: usize) -> Self {
        if self.mag.is_empty() || bits == 0 {
            return self.clone();
        }
        let word_shift = bits / 32;
        if word_shift >= self.mag.len() {
            return Self::zero();
        }
        let bit_shift = bits % 32;
        let mut mag = Vec::with_capacity(self.mag.len() - word_shift);
        if bit_shift == 0 {
            mag.extend_from_slice(&self.mag[word_shift..]);
        } else {
            let mut prev = self.mag[word_shift] >> bit_shift;
            for &limb in &self.mag[(word_shift + 1)..] {
                mag.push(prev | (limb << (32 - bit_shift)));
                prev = limb >> bit_shift;
            }
            mag.push(prev);
        }
        let mut out = Self { neg: self.neg, mag };
        out.trim();
        out
    }

    pub(crate) fn negated(&self) -> Self {
        if self.mag.is_empty() {
            Self::zero()
        } else {
            Self { neg: !self.neg, mag: self.mag.clone() }
        }
    }

    pub(crate) fn cmp_signed(&self, other: &Self) -> Ordering {
        match (self.sign(), other.sign()) {
            (a, b) if a != b => a.cmp(&b),
            (0, 0) => Ordering::Equal,
            (1, 1) => cmp_mag(&self.mag, &other.mag),
            (-1, -1) => cmp_mag(&other.mag, &self.mag),
            _ => unreachable!(),
        }
    }

    pub(crate) fn add(&self, other: &Self) -> Self {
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

    pub(crate) fn sub(&self, other: &Self) -> Self {
        self.add(&other.negated())
    }

    pub(crate) fn mul(&self, other: &Self) -> Self {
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

    /// Binary GCD (Stein's algorithm) on magnitudes; returns non-negative BigInt.
    pub(crate) fn gcd_mag(&self, other: &Self) -> Self {
        if self.is_zero() {
            return other.abs();
        }
        if other.is_zero() {
            return self.abs();
        }
        let mut u = self.abs();
        let mut v = other.abs();
        let shift = u.trailing_zeros().min(v.trailing_zeros());
        u = u.shr_bits(u.trailing_zeros());
        loop {
            v = v.shr_bits(v.trailing_zeros());
            if cmp_mag(&u.mag, &v.mag) == Ordering::Greater {
                std::mem::swap(&mut u, &mut v);
            }
            v = v.sub(&u);
            if v.is_zero() {
                return u.shl_bits(shift);
            }
        }
    }

    /// Unsigned quotient `|self| / |rhs|` (requires `rhs != 0`).
    pub(crate) fn div_mag(&self, rhs: &Self) -> Self {
        assert!(!rhs.is_zero(), "BigInt division by zero");
        if self.is_zero() || cmp_mag(&self.mag, &rhs.mag) == Ordering::Less {
            return Self::zero();
        }
        if rhs.is_one() {
            return self.abs();
        }
        let shift = self.bit_len().saturating_sub(rhs.bit_len());
        let mut rem = self.abs();
        let mut d = rhs.abs().shl_bits(shift);
        let mut q_mag = vec![0u32; (shift / 32) + 1];
        for bit in (0..=shift).rev() {
            if cmp_mag(&rem.mag, &d.mag) != Ordering::Less {
                rem.mag = sub_mag(&rem.mag, &d.mag);
                rem.trim();
                q_mag[bit / 32] |= 1u32 << (bit % 32);
            }
            if bit > 0 {
                d = d.shr_bits(1);
            }
        }
        let mut out = Self { neg: false, mag: q_mag };
        out.trim();
        out
    }

    /// Convert magnitude to `(top_53_bits_as_f64, extra_shift)` so ratios never overflow f64.
    fn top_mantissa_and_exp(&self) -> (f64, i32) {
        if self.is_zero() {
            return (0.0, 0);
        }
        let bl = self.bit_len();
        let take = bl.min(60);
        let shift = bl - take;
        let top = self.shr_bits(shift);
        let lo = *top.mag.first().unwrap_or(&0) as u64;
        let hi = *top.mag.get(1).unwrap_or(&0) as u64;
        let val = (hi << 32) | lo;
        (val as f64, shift as i32)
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

/// Exact arbitrary-precision canonical signed rational `num / den`
/// (invariant: `den > 0`, `gcd(|num|, den) == 1`, zero is `0 / 1`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BigRat {
    num: BigInt,
    den: BigInt,
}

impl Ord for BigRat {
    fn cmp(&self, other: &Self) -> Ordering {
        if self == other {
            return Ordering::Equal;
        }
        let s1 = self.sign();
        let s2 = other.sign();
        if s1 != s2 {
            return s1.cmp(&s2);
        }
        if self.den == other.den {
            return self.num.cmp_signed(&other.num);
        }
        self.num.mul(&other.den).cmp_signed(&other.num.mul(&self.den))
    }
}

impl PartialOrd for BigRat {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl BigRat {
    pub fn zero() -> Self {
        Self { num: BigInt::zero(), den: BigInt::one() }
    }

    pub fn one() -> Self {
        Self { num: BigInt::one(), den: BigInt::one() }
    }

    pub fn from_i64(v: i64) -> Self {
        Self { num: BigInt::from_i64(v), den: BigInt::one() }
    }

    pub fn is_zero(&self) -> bool {
        self.num.is_zero()
    }

    fn normalized(mut num: BigInt, mut den: BigInt) -> Self {
        if num.is_zero() {
            return Self::zero();
        }
        let ds = den.sign();
        assert_ne!(ds, 0, "BigRat denominator cannot be zero");
        if ds < 0 {
            num = num.negated();
            den = den.negated();
        }
        if den.is_one() {
            return Self { num, den };
        }
        let tz = num.trailing_zeros().min(den.trailing_zeros());
        if tz > 0 {
            num = num.shr_bits(tz);
            den = den.shr_bits(tz);
        }
        if den.is_one() {
            return Self { num, den };
        }
        let g = num.gcd_mag(&den);
        if !g.is_one() {
            let neg = num.sign() < 0;
            num = num.div_mag(&g);
            if neg {
                num = num.negated();
            }
            den = den.div_mag(&g);
        }
        Self { num, den }
    }

    pub fn from_f64(x: f64) -> Self {
        let (m, e) = decompose(x);
        if m == 0 {
            return Self::zero();
        }
        if e >= 0 {
            Self {
                num: BigInt::from_i64(m).shl_bits(e as usize),
                den: BigInt::one(),
            }
        } else {
            let tz = (m.unsigned_abs().trailing_zeros() as i32).min(-e);
            let m_red = m >> tz;
            let e_red = e + tz;
            if e_red >= 0 {
                Self {
                    num: BigInt::from_i64(m_red).shl_bits(e_red as usize),
                    den: BigInt::one(),
                }
            } else {
                Self {
                    num: BigInt::from_i64(m_red),
                    den: BigInt::one().shl_bits((-e_red) as usize),
                }
            }
        }
    }

    pub fn neg(&self) -> Self {
        Self { num: self.num.negated(), den: self.den.clone() }
    }

    pub fn abs(&self) -> Self {
        Self { num: self.num.abs(), den: self.den.clone() }
    }

    pub fn add(&self, other: &Self) -> Self {
        if self.is_zero() {
            return other.clone();
        }
        if other.is_zero() {
            return self.clone();
        }
        if self.den == other.den {
            Self::normalized(self.num.add(&other.num), self.den.clone())
        } else {
            Self::normalized(
                self.num.mul(&other.den).add(&other.num.mul(&self.den)),
                self.den.mul(&other.den),
            )
        }
    }

    pub fn sub(&self, other: &Self) -> Self {
        if other.is_zero() {
            return self.clone();
        }
        self.add(&other.neg())
    }

    pub fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        Self::normalized(self.num.mul(&other.num), self.den.mul(&other.den))
    }

    pub fn div(&self, other: &Self) -> Self {
        assert!(!other.is_zero(), "BigRat division by zero");
        if self.is_zero() {
            return Self::zero();
        }
        Self::normalized(self.num.mul(&other.den), self.den.mul(&other.num))
    }

    pub fn sign(&self) -> i32 {
        self.num.sign()
    }

    pub fn to_f64(&self) -> f64 {
        if self.is_zero() {
            return 0.0;
        }
        let (nm, ne) = self.num.top_mantissa_and_exp();
        let (dm, de) = self.den.top_mantissa_and_exp();
        let val = (nm / dm) * (2.0f64).powi(ne - de);
        if self.num.sign() < 0 { -val } else { val }
    }
}

/// Exact SoS sign of `(v - u) x ((p + (eps, eps^2)) - u)` in the YZ plane:
/// symbolically shifts `p` by `(eps, eps^2)` with `0 < eps^2 << eps << 1` so
/// shared edges/vertices never fail to decide cleanly.
#[inline]
fn sos_orient2d_yz(u: (f64, f64), v: (f64, f64), p: (f64, f64)) -> i32 {
    let s = orient2d_sign(u, v, p);
    if s != 0 {
        return s;
    }
    if v.1 != u.1 {
        return if v.1 > u.1 { -1 } else { 1 };
    }
    if v.0 != u.0 {
        return if v.0 > u.0 { 1 } else { -1 };
    }
    0
}

/// Exact rational `+X` ray-triangle intersection (§2 Fase D) using SoS edge
/// ties in YZ and exact `orient3d_sign` for half-space depth `t > 0`.
pub(crate) fn exact_ray_hits_tri_pos_x(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
    let a2 = (a.y, a.z);
    let b2 = (b.y, b.z);
    let c2 = (c.y, c.z);
    let p2 = (p.y, p.z);
    let tri_sign = orient2d_sign(a2, b2, c2);
    if tri_sign == 0 {
        return false;
    }
    if sos_orient2d_yz(a2, b2, p2) != tri_sign
        || sos_orient2d_yz(b2, c2, p2) != tri_sign
        || sos_orient2d_yz(c2, a2, p2) != tri_sign
    {
        return false;
    }
    // Plane equation dot(N, p + t*X - a) = det3 + t * N.x = 0 where N.x == 2 * tri_area_yz.
    // N = (b - a) x (c - a) has N.x = (b.y - a.y)*(c.z - a.z) - (b.z - a.z)*(c.y - a.y)
    // and det3 = orient3d_sign(a, b, c, p). Strictly t > 0 iff det3 and N.x have opposite signs.
    let det3_sign = orient3d_sign(a, b, c, p);
    det3_sign * tri_sign < 0
}

/// Exact rational point-in-solid classification over raw triangle slices via
/// exact SoS parity counting along `+X` (§2 Fase D oracle/fallback).
pub fn exact_point_in_solid_parity(p: Vec3, tris: &[(Vec3, Vec3, Vec3)]) -> bool {
    if !p.is_finite() || tris.is_empty() {
        return false;
    }
    let mut hits = 0u32;
    for &(a, b, c) in tris {
        if a.x.max(b.x).max(c.x) < p.x {
            continue;
        }
        let min_y = a.y.min(b.y).min(c.y);
        let max_y = a.y.max(b.y).max(c.y);
        let min_z = a.z.min(b.z).min(c.z);
        let max_z = a.z.max(b.z).max(c.z);
        if p.y < min_y || p.y > max_y || p.z < min_z || p.z > max_z {
            continue;
        }
        if exact_ray_hits_tri_pos_x(p, a, b, c) {
            hits += 1;
        }
    }
    (hits & 1) == 1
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

    #[test]
    fn exact_rational_phase_d_classifies_near_boundary_and_grazing_edges() {
        let r1 = BigRat::from_f64(0.25);
        let r2 = BigRat::from_f64(0.5);
        assert_eq!(r2.sub(&r1).div(&r2).sign(), 1);
        assert_eq!(r1.mul(&BigRat::from_f64(2.0)).sub(&r2).sign(), 0);

        // Unit box [0, 1]^3 triangulated cleanly (12 outward tris).
        let c = [
            v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(1.0, 1.0, 0.0), v(0.0, 1.0, 0.0),
            v(0.0, 0.0, 1.0), v(1.0, 0.0, 1.0), v(1.0, 1.0, 1.0), v(0.0, 1.0, 1.0),
        ];
        let quads = [
            [0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4],
            [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7],
        ];
        let mut tris = Vec::new();
        for [i0, i1, i2, i3] in quads {
            tris.push((c[i0], c[i1], c[i2]));
            tris.push((c[i0], c[i2], c[i3]));
        }
        // Grazing along internal diagonal (y == z == 0.5) 1e-14 inside vs 1e-14 outside x=0 face:
        let inside_tiny = v(1.0e-14, 0.5, 0.5);
        let outside_tiny = v(-1.0e-14, 0.5, 0.5);
        assert!(exact_point_in_solid_parity(inside_tiny, &tris));
        assert!(!exact_point_in_solid_parity(outside_tiny, &tris));
        // Point aligned with triangle shared vertex (0.5, 1.0, 1.0? no, internal vertex hit (0.2, 0.0, 0.0) inside vs outside):
        assert!(exact_point_in_solid_parity(v(0.5, 0.5, 0.5), &tris));
        assert!(!exact_point_in_solid_parity(v(1.0 + 1e-14, 0.5, 0.5), &tris));
    }
}
