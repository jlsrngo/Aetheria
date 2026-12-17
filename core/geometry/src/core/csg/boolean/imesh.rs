//! Exact rational IMesh arrangement (Fase 2 — Blender `mesh_boolean.cc` /
//! Zhou et al. 2016 "Mesh Arrangements for Solid Geometry" in pure Rust).
//!
//! Replaces floating-point splitting for degenerate/coplanar self-intersections
//! (such as bowtie prisms with coplanar overlapping cap triangles) and provides
//! exact two-operand / self-union boolean evaluation:
//!
//! 1. Lift input `f64` vertices losslessly into exact canonical rationals
//!    (`BigRat` / `ExactVec3`).
//! 2. Group non-degenerate triangles by exact canonical plane `(nx, ny, nz, d)`.
//! 3. On every plane `P`, collect all triangle edges on `P` plus all exact
//!    transverse intersection segments (and isolated point contacts) from
//!    non-coplanar triangles intersecting `P`.
//! 4. Compute the exact 2D planar arrangement (PSLG) on `P` in its dominant
//!    coordinate projection: exact segment-segment splitting, exact angular
//!    half-edge sorting (no `atan2`), cycle extraction, hole-to-outer pairing,
//!    exact hole bridging, and exact ear-clipping triangulation (no Steiner
//!    points -> every edge in 3D shares exact `ExactVec3` endpoints with zero
//!    T-junctions).
//! 5. Classify every surviving cell by exact integer winding number via a
//!    generic exact ray cast (with theorem `w_neg = w_pos + delta_w` across
//!    the cell plane) for closed inputs, or generalized solid-angle winding
//!    number for open (hole-tolerant) inputs.
//! 6. Emit the conforming output mesh from a single global exact vertex table.

use super::predicates::BigRat;
use super::prelude::*;
use super::*;
use smallvec::smallvec;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

/// Exact 3D point/vector with canonical `BigRat` coordinates.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ExactVec3 {
    pub(crate) x: BigRat,
    pub(crate) y: BigRat,
    pub(crate) z: BigRat,
}

impl ExactVec3 {
    fn from_vec3(v: Vec3) -> Self {
        Self {
            x: BigRat::from_f64(v.x),
            y: BigRat::from_f64(v.y),
            z: BigRat::from_f64(v.z),
        }
    }

    fn from_i64(x: i64, y: i64, z: i64) -> Self {
        Self {
            x: BigRat::from_i64(x),
            y: BigRat::from_i64(y),
            z: BigRat::from_i64(z),
        }
    }

    fn to_vec3(&self) -> Vec3 {
        Vec3::new(self.x.to_f64(), self.y.to_f64(), self.z.to_f64())
    }

    fn add(&self, o: &Self) -> Self {
        Self {
            x: self.x.add(&o.x),
            y: self.y.add(&o.y),
            z: self.z.add(&o.z),
        }
    }

    fn sub(&self, o: &Self) -> Self {
        Self {
            x: self.x.sub(&o.x),
            y: self.y.sub(&o.y),
            z: self.z.sub(&o.z),
        }
    }

    fn scale(&self, s: &BigRat) -> Self {
        Self {
            x: self.x.mul(s),
            y: self.y.mul(s),
            z: self.z.mul(s),
        }
    }

    fn dot(&self, o: &Self) -> BigRat {
        self.x.mul(&o.x).add(&self.y.mul(&o.y)).add(&self.z.mul(&o.z))
    }

    fn cross(&self, o: &Self) -> Self {
        Self {
            x: self.y.mul(&o.z).sub(&self.z.mul(&o.y)),
            y: self.z.mul(&o.x).sub(&self.x.mul(&o.z)),
            z: self.x.mul(&o.y).sub(&self.y.mul(&o.x)),
        }
    }

    fn is_zero(&self) -> bool {
        self.x.is_zero() && self.y.is_zero() && self.z.is_zero()
    }

    fn proj2(&self, drop_axis: u8) -> ExactPt2 {
        match drop_axis {
            0 => ExactPt2 { u: self.y.clone(), v: self.z.clone() },
            1 => ExactPt2 { u: self.z.clone(), v: self.x.clone() },
            _ => ExactPt2 { u: self.x.clone(), v: self.y.clone() },
        }
    }
}

/// Exact 2D point in a right-handed axis-dropped projection.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct ExactPt2 {
    u: BigRat,
    v: BigRat,
}

impl ExactPt2 {
    fn sub(&self, o: &Self) -> Self {
        Self { u: self.u.sub(&o.u), v: self.v.sub(&o.v) }
    }

    fn add(&self, o: &Self) -> Self {
        Self { u: self.u.add(&o.u), v: self.v.add(&o.v) }
    }

    fn scale(&self, s: &BigRat) -> Self {
        Self { u: self.u.mul(s), v: self.v.mul(s) }
    }

    fn cross(&self, o: &Self) -> BigRat {
        self.u.mul(&o.v).sub(&self.v.mul(&o.u))
    }

    fn to_f64(&self) -> (f64, f64) {
        (self.u.to_f64(), self.v.to_f64())
    }
}

#[inline]
fn orient2d_rat(a: &ExactPt2, b: &ExactPt2, c: &ExactPt2) -> i32 {
    b.sub(a).cross(&c.sub(a)).sign()
}

/// Canonical exact plane equation `nx*x + ny*y + nz*z = d`, normalized so the
/// first non-zero component of `(nx, ny, nz)` equals `1`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct PlaneKey {
    nx: BigRat,
    ny: BigRat,
    nz: BigRat,
    d: BigRat,
}

impl PlaneKey {
    /// Returns `(canonical_key, orientation_sign)` where `orientation_sign` is
    /// `+1` if `n` aligns with `canonical_key`'s normal, `-1` if opposite.
    fn from_normal_and_point(n: &ExactVec3, p: &ExactVec3) -> Option<(Self, i32)> {
        let pivot = if !n.x.is_zero() {
            &n.x
        } else if !n.y.is_zero() {
            &n.y
        } else if !n.z.is_zero() {
            &n.z
        } else {
            return None;
        };
        let sign = pivot.sign();
        let d = n.dot(p);
        Some((
            Self {
                nx: n.x.div(pivot),
                ny: n.y.div(pivot),
                nz: n.z.div(pivot),
                d: d.div(pivot),
            },
            sign,
        ))
    }

    fn normal(&self) -> ExactVec3 {
        ExactVec3 {
            x: self.nx.clone(),
            y: self.ny.clone(),
            z: self.nz.clone(),
        }
    }

    /// Dominant coordinate axis maximizing `|n[axis]|`.
    fn drop_axis(&self) -> u8 {
        let ax = self.nx.abs();
        let ay = self.ny.abs();
        let az = self.nz.abs();
        if ax >= ay && ax >= az {
            0
        } else if ay >= az {
            1
        } else {
            2
        }
    }

    /// Sign of `n[drop_axis]`: `+1` means 2D CCW in `(u, v)` corresponds to `+normal`.
    fn proj_orient(&self, drop_axis: u8) -> i32 {
        match drop_axis {
            0 => self.nx.sign(),
            1 => self.ny.sign(),
            _ => self.nz.sign(),
        }
    }

    fn eval(&self, p: &ExactVec3) -> BigRat {
        self.nx
            .mul(&p.x)
            .add(&self.ny.mul(&p.y))
            .add(&self.nz.mul(&p.z))
            .sub(&self.d)
    }

    fn lift2(&self, pt: &ExactPt2, drop_axis: u8) -> ExactVec3 {
        match drop_axis {
            0 => {
                // nx*x + ny*u + nz*v = d
                let x = self
                    .d
                    .sub(&self.ny.mul(&pt.u))
                    .sub(&self.nz.mul(&pt.v))
                    .div(&self.nx);
                ExactVec3 { x, y: pt.u.clone(), z: pt.v.clone() }
            }
            1 => {
                // ny*y + nz*u + nx*v = d
                let y = self
                    .d
                    .sub(&self.nz.mul(&pt.u))
                    .sub(&self.nx.mul(&pt.v))
                    .div(&self.ny);
                ExactVec3 { x: pt.v.clone(), y, z: pt.u.clone() }
            }
            _ => {
                // nz*z + nx*u + ny*v = d
                let z = self
                    .d
                    .sub(&self.nx.mul(&pt.u))
                    .sub(&self.ny.mul(&pt.v))
                    .div(&self.nz);
                ExactVec3 { x: pt.u.clone(), y: pt.v.clone(), z }
            }
        }
    }
}

struct ExactTri {
    v: [ExactVec3; 3],
    v_f64: [Vec3; 3],
    aabb_min: Vec3,
    aabb_max: Vec3,
    normal: ExactVec3,
    plane_idx: usize,
    /// `+1` if triangle's winding normal aligns with `plane.normal()`, `-1` if opposite.
    plane_sign: i32,
    drop_axis: u8,
    tri_proj_sign: i32,
    v2: [ExactPt2; 3],
    /// `0` for operand A / self-union, `1` for operand B.
    mesh_id: u8,
    /// Source face material slot, already offset into the merged palette
    /// (audit B5: exact results previously lost all per-face materials).
    mat_id: u16,
    /// Source triangle corner UVs when its face has a complete UV loop.
    /// Arrangement vertices interpolate these barycentrically (audit B5).
    uvs: Option<[[f32; 2]; 3]>,
    /// Named UV layers from source face (audit B5 residual: Blender preserves
    /// multiple TEXCOORD_N; Rust must carry named layers alongside active UV).
    uv_layers: std::collections::BTreeMap<String, [[f32; 2]; 3]>,
    color_layers: std::collections::BTreeMap<String, [[f32; 4]; 3]>,
    tags: smallvec::SmallVec<[String; 2]>,
    colors: Option<[[f32; 4]; 3]>,
    corner_normals: Option<[Vec3; 3]>,
    surface: Option<SurfaceRef>,
    face_set: u32,
    is_sharp: bool,
    src_mesh_idx: usize,
    src_face_idx: usize,
    src_corner_abs: [usize; 3],
}

struct ExactFaceOut {
    idx: [usize; 3],
    mat_id: u16,
    uvs: Option<[[f32; 2]; 3]>,
    colors: Option<[[f32; 4]; 3]>,
    corner_normals: Option<[Vec3; 3]>,
    tags: smallvec::SmallVec<[String; 2]>,
    surface: Option<SurfaceRef>,
    face_set: u32,
    is_sharp: bool,
    src_mesh_idx: usize,
    src_face_idx: usize,
    src_corner_abs: [usize; 3],
    bary_weights: Option<[[f64; 3]; 3]>,
}

fn tri_barycentric(tri: &ExactTri, p: &ExactPt2) -> Option<[f64; 3]> {
    let ab = tri.v2[1].sub(&tri.v2[0]);
    let ac = tri.v2[2].sub(&tri.v2[0]);
    let ap = p.sub(&tri.v2[0]);
    let (abx, aby) = ab.to_f64();
    let (acx, acy) = ac.to_f64();
    let (apx, apy) = ap.to_f64();
    let denom = abx * acy - aby * acx;
    if denom.is_finite() && denom.abs() > 1e-30 {
        let wb = (apx * acy - apy * acx) / denom;
        let wc = (abx * apy - aby * apx) / denom;
        let wa = 1.0 - wb - wc;
        if wa.is_finite() && wb.is_finite() && wc.is_finite() {
            return Some([wa, wb, wc]);
        }
    }
    // Exact BigRat fallback for extreme scales / coordinates.
    let det = ab.cross(&ac);
    if det.is_zero() {
        return None;
    }
    let wb = ap.cross(&ac).div(&det).to_f64();
    let wc = ab.cross(&ap).div(&det).to_f64();
    let wa = 1.0 - wb - wc;
    if wa.is_finite() && wb.is_finite() && wc.is_finite() {
        Some([wa, wb, wc])
    } else {
        None
    }
}

/// Interpolate arbitrary corner UV triple at exact projected point.
fn interpolate_tri_uv_bary(w: [f64; 3], uvs: [[f32; 2]; 3]) -> Option<[f32; 2]> {
    let uv = [
        w[0] * uvs[0][0] as f64 + w[1] * uvs[1][0] as f64 + w[2] * uvs[2][0] as f64,
        w[0] * uvs[0][1] as f64 + w[1] * uvs[1][1] as f64 + w[2] * uvs[2][1] as f64,
    ];
    (uv[0].is_finite() && uv[1].is_finite()).then_some([uv[0] as f32, uv[1] as f32])
}

fn interpolate_tri_color_bary(w: [f64; 3], cols: [[f32; 4]; 3]) -> Option<[f32; 4]> {
    let c = [
        (w[0] * cols[0][0] as f64 + w[1] * cols[1][0] as f64 + w[2] * cols[2][0] as f64) as f32,
        (w[0] * cols[0][1] as f64 + w[1] * cols[1][1] as f64 + w[2] * cols[2][1] as f64) as f32,
        (w[0] * cols[0][2] as f64 + w[1] * cols[1][2] as f64 + w[2] * cols[2][2] as f64) as f32,
        (w[0] * cols[0][3] as f64 + w[1] * cols[1][3] as f64 + w[2] * cols[2][3] as f64) as f32,
    ];
    c.iter().all(|v| v.is_finite()).then_some(c)
}

fn interpolate_tri_normal_bary(w: [f64; 3], normals: [Vec3; 3], flip: bool) -> Vec3 {
    let mut n = normals[0] * w[0] + normals[1] * w[1] + normals[2] * w[2];
    if flip {
        n = -n;
    }
    if n.len_sq() > 1e-18 && n.is_finite() {
        n.normalized()
    } else if normals[0].len_sq() > 1e-18 && normals[0].is_finite() {
        let fallback = if flip { -normals[0] } else { normals[0] };
        fallback.normalized()
    } else {
        Vec3::Y
    }
}

/// 1D parameter `t` of collinear point `p` along `a -> b`.
fn collinear_param(a: &ExactPt2, b: &ExactPt2, p: &ExactPt2) -> BigRat {
    let du = b.u.sub(&a.u);
    if !du.is_zero() {
        p.u.sub(&a.u).div(&du)
    } else {
        let dv = b.v.sub(&a.v);
        p.v.sub(&a.v).div(&dv)
    }
}

/// Half-plane bucket for exact CCW angular sorting (`[0, pi)` => 0, `[pi, 2pi)` => 1).
#[inline]
fn half_plane_2d(d: &ExactPt2) -> u8 {
    let sv = d.v.sign();
    if sv > 0 || (sv == 0 && d.u.sign() > 0) {
        0
    } else {
        1
    }
}

fn cmp_ccw_dir(a: &ExactPt2, b: &ExactPt2) -> Ordering {
    let ha = half_plane_2d(a);
    let hb = half_plane_2d(b);
    if ha != hb {
        return ha.cmp(&hb);
    }
    // Same half-plane: `a` precedes `b` CCW iff `a x b > 0`.
    let c = a.cross(b).sign();
    if c > 0 {
        Ordering::Less
    } else if c < 0 {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// Exact doubled signed area of a 2D cycle (>0 CCW, <0 CW).
fn cycle_area2(pts: &[ExactPt2], cycle: &[usize]) -> BigRat {
    let m = cycle.len();
    let mut sum = BigRat::zero();
    for i in 0..m {
        let a = &pts[cycle[i]];
        let b = &pts[cycle[(i + 1) % m]];
        sum = sum.add(&a.cross(b));
    }
    sum
}

/// Exact point-in-polygon parity test using half-open horizontal ray `+u`.
/// Returns `true` iff `p` lies strictly inside `cycle` (never call with `p` on an edge).
fn point_in_cycle_strict(pts: &[ExactPt2], cycle: &[usize], p: &ExactPt2) -> bool {
    let m = cycle.len();
    let mut inside = false;
    for i in 0..m {
        let a = &pts[cycle[i]];
        let b = &pts[cycle[(i + 1) % m]];
        let av = a.v.cmp(&p.v);
        let bv = b.v.cmp(&p.v);
        // Half-open interval [min_v, max_v): crosses iff one endpoint <= p.v and the other > p.v.
        let crosses = (av != Ordering::Greater && bv == Ordering::Greater)
            || (bv != Ordering::Greater && av == Ordering::Greater);
        if !crosses {
            continue;
        }
        // Horizontal crossing coordinate: u_cross = a.u + (p.v - a.v)/(b.v - a.v) * (b.u - a.u).
        let t = p.v.sub(&a.v).div(&b.v.sub(&a.v));
        let u_cross = a.u.add(&t.mul(&b.u.sub(&a.u)));
        if u_cross > p.u {
            inside = !inside;
        }
    }
    inside
}

/// Exact point-on-segment check (closed segment `[a, b]`).
fn point_on_seg_closed(a: &ExactPt2, b: &ExactPt2, p: &ExactPt2) -> bool {
    if orient2d_rat(a, b, p) != 0 {
        return false;
    }
    let (min_u, max_u) = if a.u <= b.u { (&a.u, &b.u) } else { (&b.u, &a.u) };
    let (min_v, max_v) = if a.v <= b.v { (&a.v, &b.v) } else { (&b.v, &a.v) };
    &p.u >= min_u && &p.u <= max_u && &p.v >= min_v && &p.v <= max_v
}

/// Exact check whether open segment `(a, b)` properly crosses open segment `(c, d)`
/// or contains an endpoint of `(c, d)` strictly between `a` and `b`.
fn open_seg_intersects_edge(a: &ExactPt2, b: &ExactPt2, c: &ExactPt2, d: &ExactPt2) -> bool {
    let o1 = orient2d_rat(a, b, c);
    let o2 = orient2d_rat(a, b, d);
    let o3 = orient2d_rat(c, d, a);
    let o4 = orient2d_rat(c, d, b);
    if (o1 * o2 < 0) && (o3 * o4 < 0) {
        return true;
    }
    // Check if an endpoint of (c, d) lies strictly inside open segment (a, b).
    if o1 == 0 && c != a && c != b && point_on_seg_closed(a, b, c) {
        return true;
    }
    if o2 == 0 && d != a && d != b && point_on_seg_closed(a, b, d) {
        return true;
    }
    false
}

/// Exact test whether `p` lies inside or on boundary of CCW triangle `(a, b, c)`.
fn point_in_ccw_tri_closed(a: &ExactPt2, b: &ExactPt2, c: &ExactPt2, p: &ExactPt2) -> bool {
    orient2d_rat(a, b, p) >= 0 && orient2d_rat(b, c, p) >= 0 && orient2d_rat(c, a, p) >= 0
}

/// Exact check whether a point lies strictly inside input triangle `(a, b, c)`
/// (either winding).
fn point_in_tri_strict_2d(a: &ExactPt2, b: &ExactPt2, c: &ExactPt2, p: &ExactPt2, tri_sign: i32) -> bool {
    orient2d_rat(a, b, p) == tri_sign
        && orient2d_rat(b, c, p) == tri_sign
        && orient2d_rat(c, a, p) == tri_sign
}

/// Bridge a CW hole into an enclosing CCW polygon loop using exact
/// arithmetic (hole vertex hi_idx connected to a mutually visible
/// vertex of outer; the caller tries candidates right-to-left —
/// audit B16).
fn bridge_hole_into_outer(
    pts: &[ExactPt2],
    outer: &mut Vec<usize>,
    hole: &[usize],
    hi_idx: usize,
) -> bool {
    if hole.len() < 3 || outer.len() < 3 || hi_idx >= hole.len() {
        return false;
    }
    let h_vid = hole[hi_idx];
    let hp = &pts[h_vid];

    // Candidate outer vertices sorted by horizontal/Manhattan proximity to hp,
    // preferring visible vertices with u >= hp.u first, then all outer vertices.
    let mut cands: Vec<usize> = (0..outer.len()).collect();
    cands.sort_by(|&ia, &ib| {
        let pa = &pts[outer[ia]];
        let pb = &pts[outer[ib]];
        let ra = pa.u >= hp.u;
        let rb = pb.u >= hp.u;
        rb.cmp(&ra).then_with(|| {
            let da = pa.u.sub(&hp.u).abs().add(&pa.v.sub(&hp.v).abs());
            let db = pb.u.sub(&hp.u).abs().add(&pb.v.sub(&hp.v).abs());
            da.cmp(&db)
        })
    });

    let two = BigRat::from_i64(2);
    for oi in cands {
        let o_vid = outer[oi];
        if o_vid == h_vid {
            continue;
        }
        let op = &pts[o_vid];
        let mut blocked = false;
        // Bridge segment (hp, op) must not intersect any edge of outer or hole.
        for k in 0..outer.len() {
            let u = &pts[outer[k]];
            let v = &pts[outer[(k + 1) % outer.len()]];
            if open_seg_intersects_edge(hp, op, u, v) {
                blocked = true;
                break;
            }
        }
        if blocked {
            continue;
        }
        for k in 0..hole.len() {
            let u = &pts[hole[k]];
            let v = &pts[hole[(k + 1) % hole.len()]];
            if open_seg_intersects_edge(hp, op, u, v) {
                blocked = true;
                break;
            }
        }
        if blocked {
            continue;
        }
        // Midpoint of bridge must lie strictly inside `outer` and strictly outside `hole`.
        let mid = ExactPt2 {
            u: hp.u.add(&op.u).div(&two),
            v: hp.v.add(&op.v).div(&two),
        };
        if !point_in_cycle_strict(pts, outer, &mid) || point_in_cycle_strict(pts, hole, &mid) {
            continue;
        }
        // Splice: outer[0..=oi], hole[hi..], hole[0..=hi], outer[oi..].
        let mut merged = Vec::with_capacity(outer.len() + hole.len() + 2);
        merged.extend_from_slice(&outer[..=oi]);
        for step in 0..=hole.len() {
            merged.push(hole[(hi_idx + step) % hole.len()]);
        }
        merged.extend_from_slice(&outer[oi..]);
        *outer = merged;
        return true;
    }
    false
}

/// Exact ear-clipping triangulation of a CCW simple (or hole-bridged) 2D polygon.
/// Produces zero new vertices so every boundary edge stays strictly conforming.
fn triangulate_ccw_exact(pts: &[ExactPt2], mut poly: Vec<usize>) -> Vec<[usize; 3]> {
    let mut tris = Vec::new();
    // Collapse immediate consecutive duplicate vertices or back-and-forth spurs.
    let clean_spurs = |p: &mut Vec<usize>| {
        loop {
            let before = p.len();
            if before < 3 {
                break;
            }
            let mut changed = false;
            for i in 0..p.len() {
                let m = p.len();
                if m < 3 {
                    break;
                }
                let prev = p[(i + m - 1) % m];
                let cur = p[i];
                let next = p[(i + 1) % m];
                if cur == next {
                    p.remove(i);
                    changed = true;
                    break;
                }
                if prev == next {
                    // Folded spike `a -> b -> a`: remove `b` and one `a`.
                    let nxt_idx = (i + 1) % m;
                    if nxt_idx > i {
                        p.remove(nxt_idx);
                        p.remove(i);
                    } else {
                        p.remove(i);
                        p.remove(nxt_idx);
                    }
                    changed = true;
                    break;
                }
            }
            if !changed || p.len() == before {
                break;
            }
        }
    };

    clean_spurs(&mut poly);
    let three = BigRat::from_i64(3);
    let mut guard = poly.len() * poly.len() + 16;
    while poly.len() > 3 && guard > 0 {
        guard -= 1;
        let m = poly.len();
        let mut clipped = false;
        // First remove any strictly collinear ear vertex (area == 0) that has no vertex on it.
        for i in 0..m {
            let a = poly[(i + m - 1) % m];
            let b = poly[i];
            let c = poly[(i + 1) % m];
            if a == b || b == c || a == c {
                poly.remove(i);
                clean_spurs(&mut poly);
                clipped = true;
                break;
            }
            let pa = &pts[a];
            let pb = &pts[b];
            let pc = &pts[c];
            if orient2d_rat(pa, pb, pc) <= 0 {
                continue;
            }
            // No other distinct vertex of the polygon may lie inside or on triangle (a, b, c).
            let mut has_inside = false;
            for &vid in &poly {
                if vid == a || vid == b || vid == c {
                    continue;
                }
                if point_in_ccw_tri_closed(pa, pb, pc, &pts[vid]) {
                    has_inside = true;
                    break;
                }
            }
            if has_inside {
                continue;
            }
            // Diagonal (a, c) must not cross any edge of `poly`.
            let mut crosses = false;
            for k in 0..m {
                let u = poly[k];
                let v = poly[(k + 1) % m];
                if open_seg_intersects_edge(pa, pc, &pts[u], &pts[v]) {
                    crosses = true;
                    break;
                }
            }
            if crosses {
                continue;
            }
            // Centroid of ear (a, b, c) must lie strictly inside `poly` (guards pinched/bridged loops).
            let cent = ExactPt2 {
                u: pa.u.add(&pb.u).add(&pc.u).div(&three),
                v: pa.v.add(&pb.v).add(&pc.v).div(&three),
            };
            if !point_in_cycle_strict(pts, &poly, &cent) {
                continue;
            }
            tris.push([a, b, c]);
            poly.remove(i);
            clean_spurs(&mut poly);
            clipped = true;
            break;
        }
        if !clipped {
            // Drop any collinear vertex (0-area flat angle) if stuck on collinear chain.
            let mut dropped_collinear = false;
            let m2 = poly.len();
            for i in 0..m2 {
                let a = poly[(i + m2 - 1) % m2];
                let b = poly[i];
                let c = poly[(i + 1) % m2];
                if orient2d_rat(&pts[a], &pts[b], &pts[c]) == 0 {
                    // Only drop if b lies strictly between a and c (not a 180-deg reflex spike).
                    if point_on_seg_closed(&pts[a], &pts[c], &pts[b]) {
                        poly.remove(i);
                        clean_spurs(&mut poly);
                        dropped_collinear = true;
                        break;
                    }
                }
            }
            if !dropped_collinear {
                break;
            }
        }
    }
    if poly.len() == 3 {
        let [a, b, c] = [poly[0], poly[1], poly[2]];
        if a != b && b != c && a != c && orient2d_rat(&pts[a], &pts[b], &pts[c]) > 0 {
            tris.push([a, b, c]);
        }
    }
    tris
}

struct Cell2D {
    tris: Vec<[ExactPt2; 3]>,
    sample_pt: ExactPt2,
}

/// Build the exact 2D PSLG arrangement on a single supporting plane and return
/// all bounded cells triangulated strictly on arrangement vertices.
/// The bool reports whether any bounded cell was dropped (hole bridging
/// or triangulation failed; audit BD-N6) so callers fail explicitly
/// instead of emitting a partial or empty solid.
fn arrange_plane_2d(raw_segs: Vec<(ExactPt2, ExactPt2)>, iso_pts: Vec<ExactPt2>) -> (Vec<Cell2D>, bool) {
    // 1. Canonicalize & deduplicate input segments.
    let mut seg_set: BTreeSet<(ExactPt2, ExactPt2)> = BTreeSet::new();
    for (a, b) in raw_segs {
        if a == b {
            continue;
        }
        if a < b {
            seg_set.insert((a, b));
        } else {
            seg_set.insert((b, a));
        }
    }
    let segs: Vec<(ExactPt2, ExactPt2)> = seg_set.into_iter().collect();
    if segs.len() < 3 {
        return (Vec::new(), false);
    }

    // Build segments with f64 AABBs and sort by u_min for O(n log n + k) sweep-line pruning.
    let mut seg_boxes: Vec<(ExactPt2, ExactPt2, (f64, f64, f64, f64))> = segs
        .into_iter()
        .map(|(a, b)| {
            let (au, av) = a.to_f64();
            let (bu, bv) = b.to_f64();
            let pad = 1e-7 * (au.abs().max(bu.abs()).max(av.abs()).max(bv.abs()).max(1.0));
            let bbox = (au.min(bu) - pad, au.max(bu) + pad, av.min(bv) - pad, av.max(bv) + pad);
            (a, b, bbox)
        })
        .collect();
    seg_boxes.sort_by(|x, y| x.2 .0.total_cmp(&y.2 .0));
    let segs: Vec<(ExactPt2, ExactPt2)> = seg_boxes.iter().map(|(a, b, _)| (a.clone(), b.clone())).collect();
    let seg_aabbs: Vec<(f64, f64, f64, f64)> = seg_boxes.iter().map(|(_, _, b)| *b).collect();

    let zero = BigRat::zero();
    let one = BigRat::one();
    let mut splits: Vec<Vec<BigRat>> = vec![Vec::new(); segs.len()];

    // 2. Sweep-line pruned exact segment-segment splitting (transverse + collinear).
    for i in 0..segs.len() {
        let (a0, a1) = &segs[i];
        let ba = seg_aabbs[i];
        for j in (i + 1)..segs.len() {
            let bb = seg_aabbs[j];
            if bb.0 > ba.1 {
                break;
            }
            if bb.3 < ba.2 || bb.2 > ba.3 {
                continue;
            }
            let (b0, b1) = &segs[j];
            let o1 = orient2d_rat(a0, a1, b0);
            let o2 = orient2d_rat(a0, a1, b1);
            let o3 = orient2d_rat(b0, b1, a0);
            let o4 = orient2d_rat(b0, b1, a1);
            if o1 == 0 && o2 == 0 {
                // Collinear: split each segment at the other's interior endpoints.
                for p in [b0, b1] {
                    let t = collinear_param(a0, a1, p);
                    if t > zero && t < one {
                        splits[i].push(t);
                    }
                }
                for p in [a0, a1] {
                    let t = collinear_param(b0, b1, p);
                    if t > zero && t < one {
                        splits[j].push(t);
                    }
                }
            } else if o1 * o2 <= 0 && o3 * o4 <= 0 {
                let da = a1.sub(a0);
                let db = b1.sub(b0);
                let denom = da.cross(&db);
                if !denom.is_zero() {
                    let diff = b0.sub(a0);
                    let ta = diff.cross(&db).div(&denom);
                    let tb = diff.cross(&da).div(&denom);
                    if ta > zero && ta < one {
                        splits[i].push(ta);
                    }
                    if tb > zero && tb < one {
                        splits[j].push(tb);
                    }
                }
            }
        }
    }

    // 3. Sweep-pruned segment splitting at isolated point contacts (vertex-on-edge touching).
    let mut iso_sorted: Vec<(f64, f64, usize)> = iso_pts
        .iter()
        .enumerate()
        .map(|(idx, q)| {
            let (qu, qv) = q.to_f64();
            (qu, qv, idx)
        })
        .collect();
    iso_sorted.sort_by(|x, y| x.0.total_cmp(&y.0));
    for i in 0..segs.len() {
        let ba = seg_aabbs[i];
        let (a0, a1) = &segs[i];
        let start = iso_sorted.partition_point(|&(qu, _, _)| qu < ba.0);
        for &(qu, qv, idx) in &iso_sorted[start..] {
            if qu > ba.1 {
                break;
            }
            if qv < ba.2 || qv > ba.3 {
                continue;
            }
            let q = &iso_pts[idx];
            if orient2d_rat(a0, a1, q) == 0 {
                let t = collinear_param(a0, a1, q);
                if t > zero && t < one {
                    splits[i].push(t);
                }
            }
        }
    }

    // 4. Intern exact 2D vertices and collect atomic undirected edges.
    let mut pt_map: BTreeMap<ExactPt2, usize> = BTreeMap::new();
    let mut pts: Vec<ExactPt2> = Vec::new();
    let mut intern = |p: ExactPt2| -> usize {
        if let Some(&id) = pt_map.get(&p) {
            id
        } else {
            let id = pts.len();
            pt_map.insert(p.clone(), id);
            pts.push(p);
            id
        }
    };

    let mut edges_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (i, (a, b)) in segs.iter().enumerate() {
        let mut ts = std::mem::take(&mut splits[i]);
        ts.sort();
        ts.dedup();
        let d = b.sub(a);
        let mut prev_id = intern(a.clone());
        for t in ts {
            let p = a.add(&d.scale(&t));
            let cur_id = intern(p);
            if prev_id != cur_id {
                let key = if prev_id < cur_id { (prev_id, cur_id) } else { (cur_id, prev_id) };
                edges_set.insert(key);
            }
            prev_id = cur_id;
        }
        let end_id = intern(b.clone());
        if prev_id != end_id {
            let key = if prev_id < end_id { (prev_id, end_id) } else { (end_id, prev_id) };
            edges_set.insert(key);
        }
    }

    // 5. Iteratively prune degree-1 dangling edges (cannot bound a 2D area).
    let mut active_edges: BTreeSet<(usize, usize)> = edges_set;
    loop {
        let mut deg = vec![0usize; pts.len()];
        for &(u, v) in &active_edges {
            deg[u] += 1;
            deg[v] += 1;
        }
        let before = active_edges.len();
        active_edges.retain(|&(u, v)| deg[u] >= 2 && deg[v] >= 2);
        if active_edges.len() == before {
            break;
        }
    }
    if active_edges.len() < 3 {
        return (Vec::new(), false);
    }

    // 6. Build half-edge DCEL with exact CCW outgoing edge ordering.
    let edges: Vec<(usize, usize)> = active_edges.into_iter().collect();
    let n_he = edges.len() * 2;
    let mut he_from = vec![0usize; n_he];
    let mut he_to = vec![0usize; n_he];
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); pts.len()];
    for (ei, &(u, v)) in edges.iter().enumerate() {
        let h0 = ei * 2;
        let h1 = ei * 2 + 1;
        he_from[h0] = u;
        he_to[h0] = v;
        he_from[h1] = v;
        he_to[h1] = u;
        outgoing[u].push(h0);
        outgoing[v].push(h1);
    }

    for v in 0..pts.len() {
        let origin = &pts[v];
        outgoing[v].sort_by(|&ha, &hb| {
            let da = pts[he_to[ha]].sub(origin);
            let db = pts[he_to[hb]].sub(origin);
            cmp_ccw_dir(&da, &db)
        });
    }

    let mut pos_in_out = vec![0usize; n_he];
    for list in &outgoing {
        for (idx, &h) in list.iter().enumerate() {
            pos_in_out[h] = idx;
        }
    }

    // Walk every half-edge to form cycles: next(u->v) = edge immediately CW from (v->u).
    let mut visited = vec![false; n_he];
    let mut ccw_cycles: Vec<(BigRat, Vec<usize>)> = Vec::new();
    let mut cw_cycles: Vec<Vec<usize>> = Vec::new();

    for start in 0..n_he {
        if visited[start] {
            continue;
        }
        let mut cyc = Vec::new();
        let mut cur = start;
        let mut steps = 0usize;
        while !visited[cur] && steps <= n_he {
            visited[cur] = true;
            cyc.push(he_from[cur]);
            let twin = cur ^ 1;
            let v = he_to[cur];
            let list = &outgoing[v];
            let idx = pos_in_out[twin];
            cur = list[(idx + list.len() - 1) % list.len()];
            steps += 1;
        }
        if cyc.len() < 3 {
            continue;
        }
        let area2 = cycle_area2(&pts, &cyc);
        match area2.sign() {
            1 => ccw_cycles.push((area2, cyc)),
            -1 => cw_cycles.push(cyc),
            _ => {}
        }
    }

    if ccw_cycles.is_empty() {
        return (Vec::new(), false);
    }

    // 7. Attach each CW hole cycle to its smallest enclosing CCW cycle.
    let mut holes_of: Vec<Vec<Vec<usize>>> = vec![Vec::new(); ccw_cycles.len()];
    let two = BigRat::from_i64(2);
    for hole in cw_cycles {
        // Find a test point of `hole` that is not shared with an outer vertex/edge if possible.
        let mut parent: Option<usize> = None;
        for (ci, (c_area, c_verts)) in ccw_cycles.iter().enumerate() {
            // Pick a vertex of `hole` not in `c_verts`; if all are shared, pick a midpoint of
            // an edge of `hole` not lying on `c_verts`.
            let c_set: BTreeSet<usize> = c_verts.iter().copied().collect();
            let test_pt: Option<ExactPt2> = hole
                .iter()
                .find(|vid| !c_set.contains(vid))
                .map(|&vid| pts[vid].clone())
                .or_else(|| {
                    for k in 0..hole.len() {
                        let a = hole[k];
                        let b = hole[(k + 1) % hole.len()];
                        let on_c = (0..c_verts.len()).any(|j| {
                            let u = c_verts[j];
                            let v = c_verts[(j + 1) % c_verts.len()];
                            (u == a && v == b) || (u == b && v == a)
                        });
                        if !on_c {
                            return Some(ExactPt2 {
                                u: pts[a].u.add(&pts[b].u).div(&two),
                                v: pts[a].v.add(&pts[b].v).div(&two),
                            });
                        }
                    }
                    None
                });
            let Some(tp) = test_pt else {
                continue;
            };
            if point_in_cycle_strict(&pts, c_verts, &tp) {
                let better = parent.map_or(true, |pi| c_area < &ccw_cycles[pi].0);
                if better {
                    parent = Some(ci);
                }
            }
        }
        if let Some(pi) = parent {
            holes_of[pi].push(hole);
        }
    }

    // 8. Bridge holes (rightmost first) and triangulate each CCW cell cleanly.
    let three = BigRat::from_i64(3);
    let mut cells = Vec::with_capacity(ccw_cycles.len());
    let mut any_dropped = false;
    for (ci, (_, mut outer)) in ccw_cycles.into_iter().enumerate() {
        let mut holes = std::mem::take(&mut holes_of[ci]);
        // Sort holes by descending max-u so bridges never cross unbridged holes to their right.
        holes.sort_by(|ha, hb| {
            let max_u = |h: &[usize]| h.iter().map(|&v| &pts[v].u).max().unwrap().clone();
            max_u(hb).cmp(&max_u(ha))
        });
        // Audit B16: never silently triangulate over an unbridged hole
        // (that fills it). Try every hole vertex as bridge origin,
        // rightmost first; if none bridges, skip the cell so downstream
        // validation fails instead of emitting a wrongly-filled region.
        let mut bridge_failed = false;
        for hole in &holes {
            let mut order: Vec<usize> = (0..hole.len()).collect();
            order.sort_by(|&i, &j| {
                pts[hole[j]]
                    .u
                    .cmp(&pts[hole[i]].u)
                    .then(pts[hole[j]].v.cmp(&pts[hole[i]].v))
            });
            let mut bridged = false;
            for &start in &order {
                let mut trial = outer.clone();
                if bridge_hole_into_outer(&pts, &mut trial, hole, start) {
                    outer = trial;
                    bridged = true;
                    break;
                }
            }
            if !bridged {
                bridge_failed = true;
                break;
            }
        }
        if bridge_failed {
            any_dropped = true;
            continue;
        }
        let tri_idx = triangulate_ccw_exact(&pts, outer);
        if tri_idx.is_empty() {
            any_dropped = true;
            continue;
        }
        let [i0, i1, i2] = tri_idx[0];
        let sample_pt = ExactPt2 {
            u: pts[i0].u.add(&pts[i1].u).add(&pts[i2].u).div(&three),
            v: pts[i0].v.add(&pts[i1].v).add(&pts[i2].v).div(&three),
        };
        let tris = tri_idx
            .into_iter()
            .map(|[a, b, c]| [pts[a].clone(), pts[b].clone(), pts[c].clone()])
            .collect();
        cells.push(Cell2D { tris, sample_pt });
    }
    (cells, any_dropped)
}

/// Conservative `f64` ray-AABB hit check (with safety margin) to skip distant triangles
/// during exact ray-casting.
#[inline]
fn ray_aabb_hit_conservative(orig: Vec3, dir: Vec3, bmin: Vec3, bmax: Vec3, pad: f64) -> bool {
    let mut tmin = 0.0f64;
    let mut tmax = f64::INFINITY;
    for axis in 0..3 {
        let (o, d, mn, mx) = match axis {
            0 => (orig.x, dir.x, bmin.x - pad, bmax.x + pad),
            1 => (orig.y, dir.y, bmin.y - pad, bmax.y + pad),
            _ => (orig.z, dir.z, bmin.z - pad, bmax.z + pad),
        };
        if d.abs() <= 1e-18 {
            if o < mn || o > mx {
                return false;
            }
        } else {
            let inv = 1.0 / d;
            let mut t0 = (mn - o) * inv;
            let mut t1 = (mx - o) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            tmin = tmin.max(t0);
            tmax = tmax.min(t1);
            if tmax < tmin {
                return false;
            }
        }
    }
    tmax >= 0.0
}

struct ExactBvhNode {
    aabb_min: Vec3,
    aabb_max: Vec3,
    start: usize,
    count: usize,
    left: usize,
    right: usize,
}

struct ExactTriBvh {
    nodes: Vec<ExactBvhNode>,
    order: Vec<usize>,
}

impl ExactTriBvh {
    fn build(tris: &[ExactTri]) -> Self {
        let mut order: Vec<usize> = (0..tris.len()).collect();
        let mut nodes = Vec::with_capacity(tris.len().saturating_mul(2).max(1));
        fn rec(tris: &[ExactTri], order: &mut [usize], base: usize, nodes: &mut Vec<ExactBvhNode>) -> usize {
            let mut bmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
            let mut bmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
            for &ti in order.iter() {
                bmin = bmin.min(tris[ti].aabb_min);
                bmax = bmax.max(tris[ti].aabb_max);
            }
            let idx = nodes.len();
            nodes.push(ExactBvhNode {
                aabb_min: bmin,
                aabb_max: bmax,
                start: base,
                count: order.len(),
                left: usize::MAX,
                right: usize::MAX,
            });
            if order.len() <= 8 {
                return idx;
            }
            let ext = bmax - bmin;
            let axis = if ext.x >= ext.y && ext.x >= ext.z {
                0
            } else if ext.y >= ext.z {
                1
            } else {
                2
            };
            let mid = order.len() / 2;
            order.select_nth_unstable_by(mid, |&a, &b| {
                let ca = tris[a].aabb_min.to_array()[axis] + tris[a].aabb_max.to_array()[axis];
                let cb = tris[b].aabb_min.to_array()[axis] + tris[b].aabb_max.to_array()[axis];
                ca.total_cmp(&cb)
            });
            let (lo, hi) = order.split_at_mut(mid);
            let left = rec(tris, lo, base, nodes);
            let right = rec(tris, hi, base + mid, nodes);
            nodes[idx].left = left;
            nodes[idx].right = right;
            nodes[idx].count = 0;
            idx
        }
        if !order.is_empty() {
            rec(tris, &mut order, 0, &mut nodes);
        }
        Self { nodes, order }
    }
}

/// Exact integer winding number `[w_mesh0, w_mesh1]` on the `+plane.normal()` side
/// of interior point `q`, using a generic exact ray that misses all triangle edges
/// and vertices, accelerated via `ExactTriBvh` (`O(log N)` expected per ray, `G-B-03`).
/// Returns `None` only if all candidate rays hit degeneracies.
fn exact_ray_winding_pos(
    q: &ExactVec3,
    plane_idx: usize,
    plane_normal: &ExactVec3,
    tris: &[ExactTri],
    bvh: &ExactTriBvh,
    extent: f64,
) -> Option<[i32; 2]> {
    const DIRS: [[i64; 3]; 14] = [
        [1, 0, 0],
        [0, 1, 0],
        [0, 0, 1],
        [1, 2, 3],
        [3, 5, 7],
        [5, 11, 13],
        [7, 17, 23],
        [11, 29, 37],
        [13, 41, 53],
        [19, 61, 79],
        [23, 83, 101],
        [31, 97, 127],
        [37, 109, 149],
        [43, 131, 173],
    ];
    let q_f64 = q.to_vec3();
    let pad = 1e-4 * extent.max(1.0);
    let mut stack: Vec<usize> = Vec::with_capacity(64);
    for raw in DIRS {
        let mut d = ExactVec3::from_i64(raw[0], raw[1], raw[2]);
        let nd = plane_normal.dot(&d).sign();
        if nd == 0 {
            continue;
        }
        if nd < 0 {
            d = ExactVec3::from_i64(-raw[0], -raw[1], -raw[2]);
        }
        let d_f64 = d.to_vec3();
        let mut w = [0i32; 2];
        let mut degenerate = false;
        stack.clear();
        if !bvh.nodes.is_empty() {
            stack.push(0);
        }
        'bvh_walk: while let Some(ni) = stack.pop() {
            let node = &bvh.nodes[ni];
            if !ray_aabb_hit_conservative(q_f64, d_f64, node.aabb_min, node.aabb_max, pad) {
                continue;
            }
            if node.count == 0 && node.left != usize::MAX {
                stack.push(node.right);
                stack.push(node.left);
                continue;
            }
            for &ti in &bvh.order[node.start..(node.start + node.count)] {
                let t = &tris[ti];
                if t.plane_idx == plane_idx {
                    continue;
                }
                if !ray_aabb_hit_conservative(q_f64, d_f64, t.aabb_min, t.aabb_max, pad) {
                    continue;
                }
                let denom = t.normal.dot(&d);
                let denom_s = denom.sign();
                if denom_s == 0 {
                    // Parallel to triangle plane: degenerate iff q lies on that plane.
                    if t.normal.dot(&q.sub(&t.v[0])).is_zero() {
                        degenerate = true;
                        break 'bvh_walk;
                    }
                    continue;
                }
                let t_num = t.normal.dot(&t.v[0].sub(q));
                let t_param = t_num.div(&denom);
                let ts = t_param.sign();
                if ts < 0 {
                    continue;
                }
                if ts == 0 {
                    degenerate = true;
                    break 'bvh_walk;
                }
                let hit = q.add(&d.scale(&t_param));
                let h2 = hit.proj2(t.drop_axis);
                let s0 = orient2d_rat(&t.v2[0], &t.v2[1], &h2);
                let s1 = orient2d_rat(&t.v2[1], &t.v2[2], &h2);
                let s2 = orient2d_rat(&t.v2[2], &t.v2[0], &h2);
                if s0 == t.tri_proj_sign && s1 == t.tri_proj_sign && s2 == t.tri_proj_sign {
                    w[t.mesh_id as usize] += denom_s;
                } else if (s0 == 0 || s1 == 0 || s2 == 0)
                    && (s0 == 0 || s0 == t.tri_proj_sign)
                    && (s1 == 0 || s1 == t.tri_proj_sign)
                    && (s2 == 0 || s2 == t.tri_proj_sign)
                {
                    // Hit an edge or vertex of `t`: switch to another ray direction.
                    degenerate = true;
                    break 'bvh_walk;
                }
            }
        }
        if !degenerate {
            return Some(w);
        }
    }
    None
}

/// Exact Piecewise-Constant Winding Number (PWN) check (audit B7 / Blender `mesh_boolean.cc`):
/// non-empty faces, finite coordinates, and balanced oriented half-edges (`fwd == bwd > 0`) on
/// every undirected edge.
pub(crate) fn mesh_is_pwn(mesh: &PolyMesh) -> bool {
    if mesh.faces.is_empty() || mesh.verts.iter().any(|v| !v.is_finite()) {
        return false;
    }
    let mut counts: BTreeMap<(usize, usize), (usize, usize)> = BTreeMap::new();
    for f in &mesh.faces {
        let m = f.verts.len();
        for k in 0..m {
            let a = f.verts[k];
            let b = f.verts[(k + 1) % m];
            if a == b {
                continue;
            }
            let (key, is_fwd) = if a < b { ((a, b), true) } else { ((b, a), false) };
            let entry = counts.entry(key).or_insert((0, 0));
            if is_fwd {
                entry.0 += 1;
            } else {
                entry.1 += 1;
            }
        }
    }
    !counts.is_empty() && counts.values().all(|&(fwd, bwd)| fwd > 0 && fwd == bwd)
}

fn collect_exact_tris(
    mesh: &PolyMesh,
    src_mesh_idx: usize,
    mesh_id: u8,
    mat_remap: &[u16],
    surf_offset: u32,
    plane_map: &mut BTreeMap<PlaneKey, usize>,
    planes: &mut Vec<(PlaneKey, u8, i32)>,
    out_tris: &mut Vec<ExactTri>,
) {
    let exact_verts: Vec<ExactVec3> = mesh.verts.iter().map(|&v| ExactVec3::from_vec3(v)).collect();
    let mut corner_base = 0usize;
    for (fi, _f) in mesh.faces.iter().enumerate() {
        let base_c = corner_base;
        corner_base += _f.verts.len();
        let is_sharp = mesh.sharp_faces.contains(&fi);
        let surface = _f
            .surface
            .map(|sr| SurfaceRef::new(sr.id + surf_offset, sr.same_sense));
        for ([ia, ib, ic], [ca, cb, cc]) in mesh
            .triangulate_face(fi)
            .into_iter()
            .zip(mesh.triangulate_face_corners(fi)) {
            if ia == ib || ib == ic || ic == ia {
                continue;
            }
            let va = exact_verts[ia].clone();
            let vb = exact_verts[ib].clone();
            let vc = exact_verts[ic].clone();
            let n = vb.sub(&va).cross(&vc.sub(&va));
            if n.is_zero() {
                continue;
            }
            let Some((key, plane_sign)) = PlaneKey::from_normal_and_point(&n, &va) else {
                continue;
            };
            let plane_idx = if let Some(&idx) = plane_map.get(&key) {
                idx
            } else {
                let idx = planes.len();
                let drop_axis = key.drop_axis();
                let proj_orient = key.proj_orient(drop_axis);
                plane_map.insert(key.clone(), idx);
                planes.push((key, drop_axis, proj_orient));
                idx
            };
            let (_, drop_axis, _) = planes[plane_idx];
            let v2 = [va.proj2(drop_axis), vb.proj2(drop_axis), vc.proj2(drop_axis)];
            let tri_proj_sign = orient2d_rat(&v2[0], &v2[1], &v2[2]);
            if tri_proj_sign == 0 {
                continue;
            }
            let vf = [mesh.verts[ia], mesh.verts[ib], mesh.verts[ic]];
            let aabb_min = vf[0].min(vf[1]).min(vf[2]);
            let aabb_max = vf[0].max(vf[1]).max(vf[2]);
            let uvs = if _f.uvs.len() == _f.verts.len() {
                Some([_f.uvs[ca], _f.uvs[cb], _f.uvs[cc]])
            } else {
                None
            };
            let colors = if _f.colors.len() == _f.verts.len() {
                Some([_f.colors[ca], _f.colors[cb], _f.colors[cc]])
            } else {
                None
            };
            let corner_normals = if _f.corner_normals.len() == _f.verts.len() {
                Some([
                    _f.corner_normals[ca],
                    _f.corner_normals[cb],
                    _f.corner_normals[cc],
                ])
            } else {
                None
            };
            let mut uv_layers = std::collections::BTreeMap::new();
            for (layer_name, layer_faces) in &mesh.uv_layers {
                if let Some(face_uvs) = layer_faces.get(fi) {
                    if face_uvs.len() == _f.verts.len() {
                        uv_layers.insert(layer_name.clone(), [face_uvs[ca], face_uvs[cb], face_uvs[cc]]);
                    }
                }
            }
            let mut color_layers = std::collections::BTreeMap::new();
            for (layer_name, layer_faces) in &mesh.color_layers {
                if let Some(face_cols) = layer_faces.get(fi) {
                    if face_cols.len() == _f.verts.len() {
                        color_layers.insert(layer_name.clone(), [face_cols[ca], face_cols[cb], face_cols[cc]]);
                    }
                }
            }
            out_tris.push(ExactTri {
                v: [va, vb, vc],
                v_f64: vf,
                aabb_min,
                aabb_max,
                normal: n,
                plane_idx,
                plane_sign,
                drop_axis,
                tri_proj_sign,
                v2,
                mesh_id,
                mat_id: mat_remap.get(_f.mat_id as usize).copied().unwrap_or(0),
                uvs,
                uv_layers,
                color_layers,
                tags: _f.tags.clone(),
                colors,
                corner_normals,
                surface,
                face_set: _f.face_set,
                is_sharp,
                src_mesh_idx,
                src_face_idx: fi,
                src_corner_abs: [base_c + ca, base_c + cb, base_c + cc],
            });
        }
    }
}

/// Core exact IMesh arrangement solver parameterized by an inside predicate over
/// `(w_mesh0, w_mesh1)`.
fn imesh_arrange_eval<F>(
    meshes: &[(&PolyMesh, u8)],
    closed_input: bool,
    inside_fn: F,
    op_id: u32,
    index_materials: bool,
) -> Result<PolyMesh, String>
where
    F: Fn([i32; 2]) -> bool,
{
    // Material mode (audit B9 residual): Transfer appends operand
    // palettes (u16-overflow validated); Index keeps the first operand's
    // palette and remaps later slots by material match / slot index
    // (BKE_object_material_remap_calc semantics).
    let base_mats = &meshes[0].0.materials;
    let (palette, remaps): (Vec<crate::mesh::Material>, Vec<Vec<u16>>) = if index_materials {
        if base_mats.len() > u16::MAX as usize {
            return Err(format!(
                "[CHECK] exact boolean: base material palette has {} entries, exceeding the u16 mat_id limit {}",
                base_mats.len(),
                u16::MAX
            ));
        }
        let remaps = meshes
            .iter()
            .enumerate()
            .map(|(mi, (mesh, _))| {
                if mi == 0 {
                    (0..mesh.materials.len()).map(|i| i as u16).collect()
                } else {
                    mesh.materials
                        .iter()
                        .enumerate()
                        .map(|(i, m)| {
                            base_mats
                                .iter()
                                .position(|bm| bm == m)
                                .map(|p| p as u16)
                                .unwrap_or(if i < base_mats.len() { i as u16 } else { 0 })
                        })
                        .collect()
                }
            })
            .collect();
        (base_mats.clone(), remaps)
    } else {
        // Audit residual: material offsets are u16 (Face::mat_id); saturated
        // accumulation silently aliased later operands' faces to the wrong
        // palette slot once combined palettes exceeded 65535 entries.
        let palette_total: usize = meshes.iter().map(|(m, _)| m.materials.len()).sum();
        if palette_total > u16::MAX as usize {
            return Err(format!(
                "[CHECK] exact boolean: combined material palette has {palette_total} entries, exceeding the u16 mat_id limit {}",
                u16::MAX
            ));
        }
        let mut palette: Vec<crate::mesh::Material> = Vec::new();
        let mut remaps: Vec<Vec<u16>> = Vec::new();
        let mut offset: u16 = 0;
        for (mesh, _) in meshes {
            palette.extend(mesh.materials.iter().cloned());
            remaps.push(
                (0..mesh.materials.len())
                    .map(|i| offset + i as u16)
                    .collect(),
            );
            offset += mesh.materials.len() as u16; // fits: palette_total validated above
        }
        (palette, remaps)
    };
    let mut plane_map: BTreeMap<PlaneKey, usize> = BTreeMap::new();
    let mut planes: Vec<(PlaneKey, u8, i32)> = Vec::new();
    let mut tris: Vec<ExactTri> = Vec::new();
    let mut merged_surfaces = Vec::new();
    for (idx, &(mesh, mid)) in meshes.iter().enumerate() {
        let surf_offset = merged_surfaces.len() as u32;
        merged_surfaces.extend_from_slice(&mesh.surfaces);
        collect_exact_tris(
            mesh,
            idx,
            mid,
            &remaps[idx],
            surf_offset,
            &mut plane_map,
            &mut planes,
            &mut tris,
        );
    }
    if tris.len() < 4 {
        return Err("[CHECK] exact IMesh arrangement: mesh has fewer than 4 non-degenerate triangles".into());
    }

    // Group triangle indices per supporting plane and compute per-plane f64 AABBs.
    let mut plane_tris: Vec<Vec<usize>> = vec![Vec::new(); planes.len()];
    let mut plane_aabb: Vec<(Vec3, Vec3)> = vec![
        (Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY), Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY));
        planes.len()
    ];
    let mut global_min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut global_max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (ti, t) in tris.iter().enumerate() {
        plane_tris[t.plane_idx].push(ti);
        plane_aabb[t.plane_idx].0 = plane_aabb[t.plane_idx].0.min(t.aabb_min);
        plane_aabb[t.plane_idx].1 = plane_aabb[t.plane_idx].1.max(t.aabb_max);
        global_min = global_min.min(t.aabb_min);
        global_max = global_max.max(t.aabb_max);
    }
    let ext_vec = global_max - global_min;
    let extent = ext_vec.len().max(1e-12);
    let aabb_pad = 1e-4 * extent;
    // Spatial sweep-binning along widest AABB axis avoids O(planes * tris) scans.
    let sweep_axis = if ext_vec.x >= ext_vec.y && ext_vec.x >= ext_vec.z {
        0usize
    } else if ext_vec.y >= ext_vec.z {
        1
    } else {
        2
    };
    const N_BINS: usize = 128;
    let ax_min = global_min.to_array()[sweep_axis] - aabb_pad;
    let ax_span = (global_max.to_array()[sweep_axis] + aabb_pad - ax_min).max(1e-12);
    let bin_of = |x: f64| -> usize {
        (((x - ax_min) / ax_span) * ((N_BINS - 1) as f64)).clamp(0.0, (N_BINS - 1) as f64) as usize
    };
    let mut bins: Vec<Vec<usize>> = vec![Vec::new(); N_BINS];
    for (tj, t) in tris.iter().enumerate() {
        let b0 = bin_of(t.aabb_min.to_array()[sweep_axis] - aabb_pad);
        let b1 = bin_of(t.aabb_max.to_array()[sweep_axis] + aabb_pad);
        for bin in &mut bins[b0..=b1] {
            bin.push(tj);
        }
    }
    let mut seen_stamp = vec![0usize; tris.len()];
    let mut cand_tris: Vec<usize> = Vec::with_capacity(128);

    // Fallback f64 triangle list for open (non-closed) meshes.
    let fallback_f64_tris: [Vec<Tri>; 2] = if closed_input {
        [Vec::new(), Vec::new()]
    } else {
        let mut arr = [Vec::new(), Vec::new()];
        for t in &tris {
            if let Some(ft) = Tri::from_verts(t.v_f64[0], t.v_f64[1], t.v_f64[2], t.mesh_id as u32, 0, 0, None) {
                arr[t.mesh_id as usize].push(ft);
            }
        }
        arr
    };

    // BVH over all input ExactTris to accelerate ray-winding classification (`G-B-03`).
    let tri_bvh = ExactTriBvh::build(&tris);

    // Global exact 3D vertex table -> guarantees zero T-junctions across planes.
    let mut global_vmap: BTreeMap<ExactVec3, usize> = BTreeMap::new();
    let mut global_verts: Vec<Vec3> = Vec::new();
    let mut out_faces: Vec<ExactFaceOut> = Vec::new();
    // Named UV & color layers from both operands (audit B5 residual).
    let mut all_layer_names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut all_color_names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for t in &tris {
        all_layer_names.extend(t.uv_layers.keys().cloned());
        all_color_names.extend(t.color_layers.keys().cloned());
    }
    let mut out_uv_layers: std::collections::BTreeMap<String, Vec<Vec<[f32; 2]>>> = all_layer_names
        .iter()
        .map(|name| (name.clone(), Vec::new()))
        .collect();
    let mut out_color_layers: std::collections::BTreeMap<String, Vec<Vec<[f32; 4]>>> = all_color_names
        .iter()
        .map(|name| (name.clone(), Vec::new()))
        .collect();

    for (pi, (plane, drop_axis, proj_orient)) in planes.iter().enumerate() {
        let (pmin, pmax) = plane_aabb[pi];
        let mut raw_segs: Vec<(ExactPt2, ExactPt2)> = Vec::new();
        let mut iso_pts: Vec<ExactPt2> = Vec::new();

        // Add edges of every triangle lying on plane `pi`.
        for &ti in &plane_tris[pi] {
            let t = &tris[ti];
            for k in 0..3 {
                raw_segs.push((t.v2[k].clone(), t.v2[(k + 1) % 3].clone()));
            }
        }

        // Gather candidate crossing triangles overlapping plane `pi`'s sweep bins.
        cand_tris.clear();
        let stamp = pi + 1;
        let pb0 = bin_of(pmin.to_array()[sweep_axis] - aabb_pad);
        let pb1 = bin_of(pmax.to_array()[sweep_axis] + aabb_pad);
        for bin in &bins[pb0..=pb1] {
            for &tj in bin {
                if seen_stamp[tj] != stamp {
                    seen_stamp[tj] = stamp;
                    cand_tris.push(tj);
                }
            }
        }

        // Add exact transverse intersection segments (and point contacts) from candidates.
        for &tj in &cand_tris {
            let other = &tris[tj];
            if other.plane_idx == pi {
                continue;
            }
            if other.aabb_max.x + aabb_pad < pmin.x
                || other.aabb_min.x - aabb_pad > pmax.x
                || other.aabb_max.y + aabb_pad < pmin.y
                || other.aabb_min.y - aabb_pad > pmax.y
                || other.aabb_max.z + aabb_pad < pmin.z
                || other.aabb_min.z - aabb_pad > pmax.z
            {
                continue;
            }
            let _ = tj;
            let d = [
                plane.eval(&other.v[0]),
                plane.eval(&other.v[1]),
                plane.eval(&other.v[2]),
            ];
            let s = [d[0].sign(), d[1].sign(), d[2].sign()];
            if (s[0] > 0 && s[1] > 0 && s[2] > 0) || (s[0] < 0 && s[1] < 0 && s[2] < 0) {
                continue;
            }
            let mut pts_on_plane: Vec<ExactPt2> = Vec::with_capacity(3);
            for k in 0..3 {
                let k2 = (k + 1) % 3;
                if s[k] == 0 && s[k2] == 0 {
                    raw_segs.push((other.v[k].proj2(*drop_axis), other.v[k2].proj2(*drop_axis)));
                } else if s[k] == 0 {
                    pts_on_plane.push(other.v[k].proj2(*drop_axis));
                } else if (s[k] > 0 && s[k2] < 0) || (s[k] < 0 && s[k2] > 0) {
                    let t = d[k].div(&d[k].sub(&d[k2]));
                    let p3 = other.v[k].add(&other.v[k2].sub(&other.v[k]).scale(&t));
                    pts_on_plane.push(p3.proj2(*drop_axis));
                }
            }
            // Deduplicate collected points on plane `pi`.
            let mut uniq: Vec<ExactPt2> = Vec::with_capacity(pts_on_plane.len());
            for p in pts_on_plane {
                if !uniq.contains(&p) {
                    uniq.push(p);
                }
            }
            if uniq.len() == 2 {
                raw_segs.push((uniq[0].clone(), uniq[1].clone()));
            } else if uniq.len() == 1 {
                iso_pts.push(uniq[0].clone());
            }
        }

        let (cells, plane_dropped) = arrange_plane_2d(raw_segs, iso_pts);
        if plane_dropped {
            return Err("[CHECK] exact boolean: arrangement cell dropped during hole bridging/triangulation; refusing partial or empty result (audit BD-N6)".into());
        }
        let plane_n = plane.normal();
        let plane_n_unit = plane_n.to_vec3().normalized();

        for cell in cells {
            // Check which input triangles on plane `pi` cover this cell's interior sample point.
            let mut covered = false;
            let mut delta_w = [0i32; 2];
            let mut cell_source: Option<usize> = None;
            for &ti in &plane_tris[pi] {
                let t = &tris[ti];
                if point_in_tri_strict_2d(&t.v2[0], &t.v2[1], &t.v2[2], &cell.sample_pt, t.tri_proj_sign) {
                    covered = true;
                    delta_w[t.mesh_id as usize] += t.plane_sign;
                    // First covering source triangle supplies per-face data
                    // deterministically on coplanar overlaps (audit B5).
                    if cell_source.is_none() {
                        cell_source = Some(ti);
                    }
                }
            }
            if !covered {
                continue;
            }
            let q3 = plane.lift2(&cell.sample_pt, *drop_axis);
            let (w_pos, w_neg) = if closed_input {
                let Some(wp) = exact_ray_winding_pos(&q3, pi, &plane_n, &tris, &tri_bvh, extent) else {
                    return Err("[CHECK] exact IMesh arrangement: ray classification failed to find generic ray".into());
                };
                let wn = [wp[0] + delta_w[0], wp[1] + delta_w[1]];
                (wp, wn)
            } else {
                let qf = q3.to_vec3();
                let eps = 1e-7 * extent;
                let sample_w = |p: Vec3| -> [i32; 2] {
                    [
                        if fallback_f64_tris[0].is_empty() {
                            0
                        } else {
                            winding_number(&fallback_f64_tris[0], p).round() as i32
                        },
                        if fallback_f64_tris[1].is_empty() {
                            0
                        } else {
                            winding_number(&fallback_f64_tris[1], p).round() as i32
                        },
                    ]
                };
                (
                    sample_w(qf + plane_n_unit * eps),
                    sample_w(qf - plane_n_unit * eps),
                )
            };

            let in_pos = inside_fn(w_pos);
            let in_neg = inside_fn(w_neg);
            if in_pos == in_neg {
                continue;
            }
            // Outward normal points toward the side where `inside == false`:
            // `!in_pos && in_neg` => outward is `+plane_n` (`want_dir = +1`),
            // `in_pos && !in_neg` => outward is `-plane_n` (`want_dir = -1`).
            let want_dir = if !in_pos { 1 } else { -1 };
            // Cell triangles are 2D CCW, which corresponds to `proj_orient * plane_n`.
            let flip = (*proj_orient * want_dir) < 0;
            let source = &tris[cell_source.expect("covered cell has source triangle")];

            for [a2, b2, c2] in cell.tris {
                let p3 = [
                    plane.lift2(&a2, *drop_axis),
                    plane.lift2(&b2, *drop_axis),
                    plane.lift2(&c2, *drop_axis),
                ];
                let mut idx = [0usize; 3];
                for k in 0..3 {
                    let id = if let Some(&existing) = global_vmap.get(&p3[k]) {
                        existing
                    } else {
                        let new_id = global_verts.len();
                        global_vmap.insert(p3[k].clone(), new_id);
                        global_verts.push(p3[k].to_vec3());
                        new_id
                    };
                    idx[k] = id;
                }
                if idx[0] == idx[1] || idx[1] == idx[2] || idx[2] == idx[0] {
                    continue;
                }
                let w = [
                    tri_barycentric(source, &a2),
                    tri_barycentric(source, &b2),
                    tri_barycentric(source, &c2),
                ];
                let uvs = source.uvs.and_then(|src_uvs| {
                    let c0 = interpolate_tri_uv_bary(w[0]?, src_uvs)?;
                    let c1 = interpolate_tri_uv_bary(w[1]?, src_uvs)?;
                    let c2 = interpolate_tri_uv_bary(w[2]?, src_uvs)?;
                    Some(if flip { [c0, c2, c1] } else { [c0, c1, c2] })
                });
                let colors = source.colors.and_then(|src_cols| {
                    let c0 = interpolate_tri_color_bary(w[0]?, src_cols)?;
                    let c1 = interpolate_tri_color_bary(w[1]?, src_cols)?;
                    let c2 = interpolate_tri_color_bary(w[2]?, src_cols)?;
                    Some(if flip { [c0, c2, c1] } else { [c0, c1, c2] })
                });
                let corner_normals = source.corner_normals.and_then(|src_ns| {
                    let n0 = interpolate_tri_normal_bary(w[0]?, src_ns, flip);
                    let n1 = interpolate_tri_normal_bary(w[1]?, src_ns, flip);
                    let n2 = interpolate_tri_normal_bary(w[2]?, src_ns, flip);
                    Some(if flip { [n0, n2, n1] } else { [n0, n1, n2] })
                });
                // Interpolate named layers (audit B5 residual).
                let mut layer_uvs: std::collections::BTreeMap<String, Vec<[f32; 2]>> =
                    std::collections::BTreeMap::new();
                for layer_name in &all_layer_names {
                    if let Some(src_layer_uvs) = source.uv_layers.get(layer_name) {
                        if let (Some(w0), Some(w1), Some(w2)) = (w[0], w[1], w[2]) {
                            let interpolated = [
                                interpolate_tri_uv_bary(w0, *src_layer_uvs),
                                interpolate_tri_uv_bary(w1, *src_layer_uvs),
                                interpolate_tri_uv_bary(w2, *src_layer_uvs),
                            ];
                            if let Some(uvs_vec) = interpolated.iter().copied().collect::<Option<Vec<_>>>() {
                                layer_uvs.insert(
                                    layer_name.clone(),
                                    if flip {
                                        vec![uvs_vec[0], uvs_vec[2], uvs_vec[1]]
                                    } else {
                                        uvs_vec
                                    },
                                );
                            }
                        }
                    }
                }
                let mut layer_cols: std::collections::BTreeMap<String, Vec<[f32; 4]>> =
                    std::collections::BTreeMap::new();
                for cname in &all_color_names {
                    if let Some(src_layer_cols) = source.color_layers.get(cname) {
                        if let (Some(w0), Some(w1), Some(w2)) = (w[0], w[1], w[2]) {
                            let interpolated = [
                                interpolate_tri_color_bary(w0, *src_layer_cols),
                                interpolate_tri_color_bary(w1, *src_layer_cols),
                                interpolate_tri_color_bary(w2, *src_layer_cols),
                            ];
                            if let Some(cols_vec) = interpolated.iter().copied().collect::<Option<Vec<_>>>() {
                                layer_cols.insert(
                                    cname.clone(),
                                    if flip {
                                        vec![cols_vec[0], cols_vec[2], cols_vec[1]]
                                    } else {
                                        cols_vec
                                    },
                                );
                            }
                        }
                    }
                }
                let bary_weights = match (w[0], w[1], w[2]) {
                    (Some(w0), Some(w1), Some(w2)) => {
                        Some(if flip { [w0, w2, w1] } else { [w0, w1, w2] })
                    }
                    _ => None,
                };
                let reversed_from_source = (source.plane_sign * want_dir) < 0;
                let out_idx = if flip { [idx[0], idx[2], idx[1]] } else { idx };
                let surface = if reversed_from_source {
                    source.surface.map(SurfaceRef::flipped)
                } else {
                    source.surface
                };
                out_faces.push(ExactFaceOut {
                    idx: out_idx,
                    mat_id: source.mat_id,
                    uvs,
                    colors,
                    corner_normals,
                    tags: source.tags.clone(),
                    surface,
                    face_set: source.face_set,
                    is_sharp: source.is_sharp,
                    src_mesh_idx: source.src_mesh_idx,
                    src_face_idx: source.src_face_idx,
                    src_corner_abs: source.src_corner_abs,
                    bary_weights,
                });
                // Push named layer UVs and colors (empty vec if layer absent from source).
                for layer_name in &all_layer_names {
                    out_uv_layers.get_mut(layer_name).unwrap().push(
                        layer_uvs.get(layer_name).cloned().unwrap_or_else(Vec::new)
                    );
                }
                for cname in &all_color_names {
                    out_color_layers.get_mut(cname).unwrap().push(
                        layer_cols.get(cname).cloned().unwrap_or_else(Vec::new)
                    );
                }
            }
        }
    }

    let mut out = PolyMesh::new();
    let base = meshes[0].0;
    // Material palette per mode (audit B5/B9): Transfer concatenates
    // operand palettes; Index keeps the base palette only. ExactTri
    // mat_ids were remapped to match during collection.
    out.materials = palette;
    out.surfaces = merged_surfaces;
    out.smooth_angle_deg = base.smooth_angle_deg;
    out.weighted_normals = base.weighted_normals;
    out.active_uv_layer = meshes
        .iter()
        .find_map(|(m, _)| m.active_uv_layer.clone());
    out.uv_layers = out_uv_layers;
    out.active_color_layer = meshes
        .iter()
        .find_map(|(m, _)| m.active_color_layer.clone());
    out.color_layers = out_color_layers;
    for v in global_verts {
        out.add_vert(v);
    }
    for ef in &out_faces {
        let fi = out.add_face(smallvec![ef.idx[0], ef.idx[1], ef.idx[2]], op_id, None);
        let f = &mut out.faces[fi];
        f.mat_id = ef.mat_id;
        f.tags = ef.tags.clone();
        f.surface = ef.surface;
        f.face_set = ef.face_set;
        if let Some(uvs) = ef.uvs {
            f.uvs = uvs.into_iter().collect();
        }
        if let Some(cols) = ef.colors {
            f.colors = cols.into_iter().collect();
        }
        if let Some(cns) = ef.corner_normals {
            f.corner_normals = cns.into_iter().collect();
        }
        if ef.is_sharp {
            out.sharp_faces.insert(fi);
        }
    }
    let has_extra_layers = meshes.iter().any(|(m, _)| {
        crate::core::model::attribute_transfer::mesh_has_transferable_attrs(m, false)
    });
    if has_extra_layers {
        let srcs: Vec<&PolyMesh> = meshes.iter().map(|(m, _)| *m).collect();
        let combined = crate::core::model::attribute_transfer::combine_attribute_sources(&srcs);
        out.transfer_attributes_with_policy(&combined, false, false);
        // Override Face & FaceCorner named attributes with exact per-sub-tri provenance from `out_faces`.
        use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
        let mut fc_names: BTreeMap<String, AttributeDomain> = BTreeMap::new();
        for &(m, _) in meshes {
            for (name, attr) in m.named_attributes.iter() {
                if matches!(attr.domain, AttributeDomain::Face | AttributeDomain::FaceCorner) {
                    fc_names.entry(name.clone()).or_insert(attr.domain);
                }
            }
        }
        let mut exact_pending: Vec<NamedAttribute> = Vec::new();
        for (name, domain) in fc_names {
            let Some(template_attr) = meshes.iter().find_map(|(m, _)| m.named_attributes.get(&name)) else {
                continue;
            };
            if matches!(template_attr.storage, AttributeStorage::Single(_)) {
                exact_pending.push(template_attr.clone());
                continue;
            }
            let mut dst_s = template_attr.storage.empty_like();
            for ef in &out_faces {
                let src_attr = meshes
                    .get(ef.src_mesh_idx)
                    .and_then(|(m, _)| m.named_attributes.get(&name))
                    .filter(|a| a.domain == domain);
                match domain {
                    AttributeDomain::Face => {
                        if let Some(sa) = src_attr {
                            dst_s.push_weighted_from(&sa.storage, &[ef.src_face_idx], &[1.0]);
                        } else {
                            dst_s.push_default(1);
                        }
                    }
                    AttributeDomain::FaceCorner => {
                        if let Some(sa) = src_attr {
                            let ws = ef.bary_weights.unwrap_or([
                                [1.0, 0.0, 0.0],
                                [0.0, 1.0, 0.0],
                                [0.0, 0.0, 1.0],
                            ]);
                            for w in ws {
                                dst_s.push_barycentric_from(&sa.storage, ef.src_corner_abs, w);
                            }
                        } else {
                            dst_s.push_default(3);
                        }
                    }
                    _ => {}
                }
            }
            exact_pending.push(NamedAttribute::new(name, domain, dst_s));
        }
        for attr in exact_pending {
            let _ = out.set_named_attribute(attr);
        }
    }
    Ok(out)
}

fn validate_exact_result(mesh: &PolyMesh, label: &str) -> Result<(), String> {
    if mesh.verts.iter().any(|v| !v.is_finite()) {
        return Err(format!("[CHECK] {label}: result contains non-finite vertices"));
    }
    if !super::arrange::arrangement_acceptable(mesh) {
        let inv = crate::invariants::MeshInvariants::compute(mesh);
        return Err(format!(
            "[CHECK] {label}: result failed validation ({} boundary, {} non-manifold edges, self_intersect={})",
            inv.boundary_edges,
            inv.non_manifold_edges,
            super::overlap::has_self_intersections(mesh)
        ));
    }
    Ok(())
}

/// Exact rational IMesh self-union: resolves arbitrary self-intersections
/// including coplanar overlapping faces (e.g. bowtie prisms) and folded lofts.
pub fn imesh_self_union(mesh: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    if mesh.verts.iter().any(|v| !v.is_finite()) {
        return Err("[CHECK] exact IMesh self-union: input contains non-finite vertices".into());
    }
    let closed = mesh_is_pwn(mesh);
    let out = arrange_guarded(|| {
        imesh_arrange_eval(&[(mesh, 0)], closed, |w| w[0] != 0, op_id, false)
    })?;
    if out.faces.is_empty() {
        return Err("[CHECK] exact IMesh self-union: empty result".into());
    }
    validate_exact_result(&out, "exact IMesh self-union")?;
    Ok(out)
}

/// Exact rational IMesh two-operand boolean (`Union` / `Difference` / `Intersect`).
/// Run an exact-arrangement closure converting internal arithmetic
/// panics (e.g. BigRat division by zero on degenerate coordinates) into
/// errors instead of unwinding through the caller (audit B14).
fn arrange_guarded<F>(f: F) -> Result<PolyMesh, String>
where
    F: FnOnce() -> Result<PolyMesh, String>,
{
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Err("[CHECK] exact boolean: internal arithmetic failure (caught panic)".into()),
    }
}

pub fn imesh_boolean_op(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    op_id: u32,
    index_materials: bool,
    hole_tolerant: bool,
) -> Result<PolyMesh, String> {
    if a.verts.iter().chain(b.verts.iter()).any(|v| !v.is_finite()) {
        return Err("[CHECK] exact boolean: operand contains non-finite vertices".into());
    }
    let closed = mesh_is_pwn(a) && mesh_is_pwn(b);
    // Audit B6/B7: Blender watertight = !hole_tolerant with oriented PWN inputs.
    if !hole_tolerant && !closed {
        return Err(
            "[CHECK] exact boolean: operand is not watertight PWN; close/orient the mesh or enable hole_tolerant"
                .into(),
        );
    }
    let out = arrange_guarded(|| {
        imesh_arrange_eval(
            &[(a, 0), (b, 1)],
            closed,
            move |w| match op {
                BoolOp::Union => w[0] != 0 || w[1] != 0,
                BoolOp::Intersect => w[0] != 0 && w[1] != 0,
                BoolOp::Difference => w[0] != 0 && w[1] == 0,
            },
            op_id,
            index_materials,
        )
    })?;
    if out.faces.is_empty() {
        // Audit BD-N6: an empty Union of two non-empty operands can
        // never be legitimate. Difference/Intersect empties can be
        // (subset/disjoint) and dropped-cell failures already error
        // inside arrange_eval, so they stay Ok here.
        if matches!(op, BoolOp::Union) && !a.faces.is_empty() && !b.faces.is_empty() {
            return Err(
                "[CHECK] exact IMesh boolean: empty union result from non-empty operands".into(),
            );
        }
    } else {
        validate_exact_result(&out, "exact IMesh boolean")?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Material;
    use crate::core::primitives::make_box;

    #[test]
    fn exact_boolean_rejects_palette_overflow_instead_of_aliasing_mat_ids() {
        // Audit residual: combined operand palettes above the u16 mat_id
        // range saturated the B-operand offset at 65535, silently aliasing
        // faces to the wrong material slot. Must fail explicitly instead.
        let mut a = make_box(2.0, 2.0, 2.0, 1);
        let mut b = make_box(2.0, 2.0, 2.0, 1);
        b.verts.iter_mut().for_each(|v| v.x += 1.0);
        a.materials = (0..40_000)
            .map(|i| Material {
                name: format!("a{i}"),
                ..Default::default()
            })
            .collect();
        b.materials = (0..40_000)
            .map(|i| Material {
                name: format!("b{i}"),
                ..Default::default()
            })
            .collect();
        // A B-face referencing the last B slot: offset 40000 + 39999 > u16::MAX.
        for f in &mut b.faces {
            f.mat_id = 39_999;
        }
        let err = imesh_boolean_op(&a, &b, BoolOp::Union, 1, false, false).unwrap_err();
        assert!(err.contains("65535"), "unexpected error: {err}");
    }

    #[test]
    fn arrange_plane_pinched_holes_drop_no_cells() {
        // Audit BD-N6/B16 regression guard: pinched-hole PSLGs (hole
        // sharing an edge/vertex with the outer cycle, two stacked
        // holes) must bridge and triangulate every bounded face with
        // no dropped cell. Cell counts are the bounded faces of the
        // arrangement (outer region + each hole interior).
        fn pt(x: i64, y: i64) -> ExactPt2 {
            ExactPt2 {
                u: BigRat::from_i64(x),
                v: BigRat::from_i64(y),
            }
        }
        fn segs_of(polys: &[&[(i64, i64)]]) -> Vec<(ExactPt2, ExactPt2)> {
            let mut out = Vec::new();
            for poly in polys {
                for w in poly.windows(2) {
                    out.push((pt(w[0].0, w[0].1), pt(w[1].0, w[1].1)));
                }
                let n = poly.len();
                out.push((pt(poly[n - 1].0, poly[n - 1].1), pt(poly[0].0, poly[0].1)));
            }
            out
        }
        let outer: &[(i64, i64)] = &[(0, 0), (4, 0), (4, 4), (0, 4)];
        let cases: Vec<(&str, Vec<(ExactPt2, ExactPt2)>, usize)> = vec![
            (
                "control-hole",
                segs_of(&[outer, &[(1, 1), (1, 3), (3, 3), (3, 1)]]),
                2,
            ),
            (
                "shared-edge-hole",
                segs_of(&[outer, &[(0, 1), (2, 1), (2, 3), (0, 3)]]),
                2,
            ),
            (
                "vertex-on-outer-hole",
                segs_of(&[outer, &[(2, 0), (3, 2), (1, 2)]]),
                2,
            ),
            (
                "base-on-outer-hole",
                segs_of(&[outer, &[(1, 0), (3, 2), (3, 0)]]),
                2,
            ),
            (
                "two-holes-column",
                segs_of(&[outer, &[(1, 2), (1, 3), (3, 3), (3, 2)], &[(1, 0), (1, 1), (3, 1), (3, 0)]]),
                3,
            ),
        ];
        for (name, segs, expect) in &cases {
            let (cells, dropped) = arrange_plane_2d(segs.clone(), Vec::new());
            assert!(!dropped, "{name}: no cell may be dropped");
            assert_eq!(cells.len(), *expect, "{name}: bounded face count");
        }
    }

    #[test]
    fn exact_disjoint_intersect_empty_ok_union_nonempty() {
        // Audit BD-N6: legitimate empty exact results (disjoint
        // intersect) stay Ok; only dropped-cell failures and empty
        // unions of non-empty operands error (see arrange_eval).
        let a = make_box(2.0, 2.0, 2.0, 1);
        let mut b = make_box(2.0, 2.0, 2.0, 1);
        for v in &mut b.verts {
            v.x += 10.0;
        }
        let inter = imesh_boolean_op(&a, &b, BoolOp::Intersect, 1, false, false).unwrap();
        assert!(inter.faces.is_empty(), "disjoint intersect is legitimately empty");
        let union = imesh_boolean_op(&a, &b, BoolOp::Union, 1, false, false).unwrap();
        assert!(!union.faces.is_empty(), "disjoint union keeps both shells");
    }
}
