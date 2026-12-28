use crate::core::remesh::{extract_sdf_surface_nets, sdf_smin};
use crate::math::Vec3;
use crate::mesh::PolyMesh;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinNode {
    pub pos: Vec3,
    pub radii: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinEdge {
    pub a: usize,
    pub b: usize,
    pub smooth: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinGraphOptions {
    pub smooth: f64,
    pub voxel_size: f64,
    pub smooth_iters: usize,
    pub mirror_x: bool,
}

impl Default for SkinGraphOptions {
    fn default() -> Self {
        Self {
            smooth: 0.0,
            voxel_size: 0.0,
            smooth_iters: 3,
            mirror_x: false,
        }
    }
}

#[inline]
fn is_isotropic(r: Vec3) -> bool {
    (r.x - r.y).abs() <= 1e-9 && (r.x - r.z).abs() <= 1e-9
}

#[inline]
fn sd_ellipsoid(p: Vec3, r: Vec3) -> f64 {
    let k0 = Vec3::new(p.x / r.x, p.y / r.y, p.z / r.z).len();
    let k1 = Vec3::new(p.x / (r.x * r.x), p.y / (r.y * r.y), p.z / (r.z * r.z)).len();
    if k1 < 1e-18 {
        return -r.x.min(r.y).min(r.z);
    }
    k0 * (k0 - 1.0) / k1
}

#[inline]
fn sd_round_cone(p: Vec3, a: Vec3, b: Vec3, r1: f64, r2: f64) -> f64 {
    let ba = b - a;
    let l2 = ba.dot(ba);
    let rr = r1 - r2;
    let a2 = l2 - rr * rr;
    if l2 < 1e-18 || a2 <= 1e-18 {
        let da = (p - a).len() - r1;
        let db = (p - b).len() - r2;
        return da.min(db);
    }
    let il2 = 1.0 / l2;
    let pa = p - a;
    let y = pa.dot(ba);
    let z = y - l2;
    let x = pa * l2 - ba * y;
    let x2 = x.dot(x);
    let y2 = y * y * l2;
    let z2 = z * z * l2;
    let k = rr.signum() * rr * rr * x2;
    if z.signum() * a2 * z2 > k {
        return (x2 + z2).sqrt() * il2 - r2;
    }
    if y.signum() * a2 * y2 < k {
        return (x2 + y2).sqrt() * il2 - r1;
    }
    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - r1
}

#[inline]
fn sd_edge(p: Vec3, a: SkinNode, b: SkinNode) -> f64 {
    if is_isotropic(a.radii) && is_isotropic(b.radii) {
        return sd_round_cone(p, a.pos, b.pos, a.radii.x, b.radii.x);
    }
    let ba = b.pos - a.pos;
    let l2 = ba.dot(ba);
    if l2 < 1e-18 {
        return sd_ellipsoid(p - a.pos, a.radii).min(sd_ellipsoid(p - b.pos, b.radii));
    }
    let t = ((p - a.pos).dot(ba) / l2).clamp(0.0, 1.0);
    let c = a.pos + ba * t;
    let r = Vec3::new(
        a.radii.x + (b.radii.x - a.radii.x) * t,
        a.radii.y + (b.radii.y - a.radii.y) * t,
        a.radii.z + (b.radii.z - a.radii.z) * t,
    );
    let d_seg = sd_ellipsoid(p - c, r);
    let d_a = sd_ellipsoid(p - a.pos, a.radii);
    let d_b = sd_ellipsoid(p - b.pos, b.radii);
    d_seg.min(d_a).min(d_b)
}

#[inline]
fn stamp_aabb(
    phi: &mut [f64],
    origin: Vec3,
    nx: usize,
    ny: usize,
    nz: usize,
    h: f64,
    bmin: Vec3,
    bmax: Vec3,
    k: f64,
    mut eval: impl FnMut(Vec3) -> f64,
) {
    let inv_h = 1.0 / h;
    let x0 = (((bmin.x - origin.x) * inv_h).floor() as isize).clamp(0, nx as isize - 1) as usize;
    let x1 = (((bmax.x - origin.x) * inv_h).ceil() as isize).clamp(0, nx as isize - 1) as usize;
    let y0 = (((bmin.y - origin.y) * inv_h).floor() as isize).clamp(0, ny as isize - 1) as usize;
    let y1 = (((bmax.y - origin.y) * inv_h).ceil() as isize).clamp(0, ny as isize - 1) as usize;
    let z0 = (((bmin.z - origin.z) * inv_h).floor() as isize).clamp(0, nz as isize - 1) as usize;
    let z1 = (((bmax.z - origin.z) * inv_h).ceil() as isize).clamp(0, nz as isize - 1) as usize;

    for iz in z0..=z1 {
        let pz = origin.z + iz as f64 * h;
        for iy in y0..=y1 {
            let py = origin.y + iy as f64 * h;
            let row_off = (iz * ny + iy) * nx;
            for ix in x0..=x1 {
                let px = origin.x + ix as f64 * h;
                let d = eval(Vec3::new(px, py, pz));
                let idx = row_off + ix;
                phi[idx] = sdf_smin(phi[idx], d, k);
            }
        }
    }
}

pub fn make_skin_graph(
    nodes: &[SkinNode],
    edges: &[SkinEdge],
    opts: SkinGraphOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if nodes.is_empty() {
        return Err("[CHECK] skin_graph requires at least 1 node".into());
    }
    if !opts.smooth.is_finite() || opts.smooth < 0.0 {
        return Err("[CHECK] skin_graph smooth must be finite and non-negative".into());
    }
    if !opts.voxel_size.is_finite() || opts.voxel_size < 0.0 {
        return Err("[CHECK] skin_graph voxel_size must be finite and non-negative".into());
    }
    let n_orig = nodes.len();
    for (ni, n) in nodes.iter().enumerate() {
        if !n.pos.is_finite() {
            return Err(format!("[CHECK] skin_graph node {ni} position must be finite"));
        }
        if !n.radii.is_finite() || n.radii.x <= 1e-6 || n.radii.y <= 1e-6 || n.radii.z <= 1e-6 {
            return Err(format!(
                "[CHECK] skin_graph node {ni} radii must be finite and positive"
            ));
        }
    }
    for (ei, e) in edges.iter().enumerate() {
        if e.a >= n_orig || e.b >= n_orig {
            return Err(format!(
                "[CHECK] skin_graph edge {ei} indices ({}, {}) out of range (0..{n_orig})",
                e.a, e.b
            ));
        }
        if e.a == e.b {
            return Err(format!(
                "[CHECK] skin_graph edge {ei} requires two distinct node indices"
            ));
        }
        if let Some(s) = e.smooth {
            if !s.is_finite() || s < 0.0 {
                return Err(format!(
                    "[CHECK] skin_graph edge {ei} smooth must be finite and non-negative"
                ));
            }
        }
    }

    let mut all_nodes = nodes.to_vec();
    let mut all_edges = edges.to_vec();
    if opts.mirror_x {
        let mut mirror_idx = Vec::with_capacity(n_orig);
        for (i, n) in nodes.iter().enumerate() {
            if n.pos.x.abs() > 1e-6 {
                let idx = all_nodes.len();
                all_nodes.push(SkinNode {
                    pos: Vec3::new(-n.pos.x, n.pos.y, n.pos.z),
                    radii: n.radii,
                });
                mirror_idx.push(idx);
            } else {
                mirror_idx.push(i);
            }
        }
        for e in edges {
            let ma = mirror_idx[e.a];
            let mb = mirror_idx[e.b];
            if ma != e.a || mb != e.b {
                all_edges.push(SkinEdge {
                    a: ma,
                    b: mb,
                    smooth: e.smooth,
                });
            }
        }
    }

    let mut used = vec![false; all_nodes.len()];
    let mut max_k = opts.smooth;
    for e in &all_edges {
        used[e.a] = true;
        used[e.b] = true;
        if let Some(s) = e.smooth {
            if s > max_k {
                max_k = s;
            }
        }
    }

    let mut bmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut bmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut min_r = f64::INFINITY;
    for n in &all_nodes {
        bmin.x = bmin.x.min(n.pos.x - n.radii.x);
        bmin.y = bmin.y.min(n.pos.y - n.radii.y);
        bmin.z = bmin.z.min(n.pos.z - n.radii.z);
        bmax.x = bmax.x.max(n.pos.x + n.radii.x);
        bmax.y = bmax.y.max(n.pos.y + n.radii.y);
        bmax.z = bmax.z.max(n.pos.z + n.radii.z);
        min_r = min_r.min(n.radii.x).min(n.radii.y).min(n.radii.z);
    }

    let sz = bmax - bmin;
    let raw_max_span = sz.x.max(sz.y).max(sz.z).max(1e-4);
    let mut h = if opts.voxel_size > 1e-5 {
        opts.voxel_size
    } else {
        (raw_max_span / 72.0).min(min_r * 0.40).max(raw_max_span / 148.0)
    };
    let pad = max_k * 0.5 + 2.5 * h;
    let span = sz + Vec3::new(2.0 * pad, 2.0 * pad, 2.0 * pad);
    let max_span = span.x.max(span.y).max(span.z);
    if max_span / h > 152.0 {
        h = max_span / 152.0;
    }

    let mut nx = ((span.x / h).ceil() as usize + 4).clamp(6, 160);
    let mut ny = ((span.y / h).ceil() as usize + 4).clamp(6, 160);
    let mut nz = ((span.z / h).ceil() as usize + 4).clamp(6, 160);
    let total_est = nx * ny * nz;
    if total_est > 2_000_000 {
        let scale = (total_est as f64 / 2_000_000.0).cbrt();
        h *= scale;
        nx = ((span.x / h).ceil() as usize + 4).clamp(6, 160);
        ny = ((span.y / h).ceil() as usize + 4).clamp(6, 160);
        nz = ((span.z / h).ceil() as usize + 4).clamp(6, 160);
    }

    let center = (bmin + bmax) * 0.5;
    let origin = Vec3::new(
        center.x - 0.5 * (nx - 1) as f64 * h,
        center.y - 0.5 * (ny - 1) as f64 * h,
        center.z - 0.5 * (nz - 1) as f64 * h,
    );

    let init_val = max_k + 4.0 * h + raw_max_span;
    let mut phi = vec![init_val; nx * ny * nz];

    for e in &all_edges {
        let na = all_nodes[e.a];
        let nb = all_nodes[e.b];
        let k = e.smooth.unwrap_or(opts.smooth);
        let p = k + 2.5 * h;
        let emin = Vec3::new(
            (na.pos.x - na.radii.x).min(nb.pos.x - nb.radii.x) - p,
            (na.pos.y - na.radii.y).min(nb.pos.y - nb.radii.y) - p,
            (na.pos.z - na.radii.z).min(nb.pos.z - nb.radii.z) - p,
        );
        let emax = Vec3::new(
            (na.pos.x + na.radii.x).max(nb.pos.x + nb.radii.x) + p,
            (na.pos.y + na.radii.y).max(nb.pos.y + nb.radii.y) + p,
            (na.pos.z + na.radii.z).max(nb.pos.z + nb.radii.z) + p,
        );
        stamp_aabb(&mut phi, origin, nx, ny, nz, h, emin, emax, k, |pt| {
            sd_edge(pt, na, nb)
        });
    }

    for (ni, &n) in all_nodes.iter().enumerate() {
        if used[ni] {
            continue;
        }
        let k = opts.smooth;
        let p = k + 2.5 * h;
        let nmin = n.pos - n.radii - Vec3::new(p, p, p);
        let nmax = n.pos + n.radii + Vec3::new(p, p, p);
        stamp_aabb(&mut phi, origin, nx, ny, nz, h, nmin, nmax, k, |pt| {
            sd_ellipsoid(pt - n.pos, n.radii)
        });
    }

    extract_sdf_surface_nets(
        &mut phi,
        origin,
        nx,
        ny,
        nz,
        h,
        "skin_graph",
        opts.smooth_iters.min(16),
        op_id,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;

    #[test]
    fn skin_graph_branching_and_mirror_produces_watertight_mesh() {
        let nodes = vec![
            SkinNode {
                pos: Vec3::new(0.0, 0.0, 0.0),
                radii: Vec3::new(0.04, 0.02, 0.04),
            },
            SkinNode {
                pos: Vec3::new(0.0, 0.0, 0.05),
                radii: Vec3::new(0.035, 0.016, 0.03),
            },
            SkinNode {
                pos: Vec3::new(0.025, 0.0, 0.095),
                radii: Vec3::new(0.008, 0.008, 0.008),
            },
            SkinNode {
                pos: Vec3::new(0.008, 0.0, 0.115),
                radii: Vec3::new(0.007, 0.007, 0.007),
            },
        ];
        let edges = vec![
            SkinEdge {
                a: 0,
                b: 1,
                smooth: Some(0.012),
            },
            SkinEdge {
                a: 1,
                b: 2,
                smooth: Some(0.004),
            },
            SkinEdge {
                a: 1,
                b: 3,
                smooth: Some(0.004),
            },
        ];
        let opts = SkinGraphOptions {
            smooth: 0.008,
            voxel_size: 0.004,
            smooth_iters: 2,
            mirror_x: true,
        };
        let mesh = make_skin_graph(&nodes, &edges, opts, 1).expect("build skin_graph");
        let inv = MeshInvariants::compute(&mesh);
        assert!(inv.watertight, "expected watertight, got {inv:?}");
        assert!(inv.consistent_winding, "expected consistent winding, got {inv:?}");
        assert_eq!(inv.non_manifold_edges, 0);
        let bb = mesh.aabb();
        assert!(bb.min.x < -0.03 && bb.max.x > 0.03, "expected symmetric X extent, got {bb:?}");
        assert!(bb.max.z > 0.11, "expected mirrored finger tips in +Z, got {bb:?}");
    }

    #[test]
    fn skin_graph_rejects_invalid_inputs() {
        let valid = vec![SkinNode {
            pos: Vec3::ZERO,
            radii: Vec3::new(0.1, 0.1, 0.1),
        }];
        let opts = SkinGraphOptions::default();
        assert!(make_skin_graph(&[], &[], opts, 1).is_err());
        assert!(make_skin_graph(
            &[SkinNode {
                pos: Vec3::ZERO,
                radii: Vec3::new(0.0, 0.1, 0.1),
            }],
            &[],
            opts,
            1
        )
        .is_err());
        assert!(make_skin_graph(
            &valid,
            &[SkinEdge {
                a: 0,
                b: 0,
                smooth: None,
            }],
            opts,
            1
        )
        .is_err());
        assert!(make_skin_graph(
            &valid,
            &[SkinEdge {
                a: 0,
                b: 3,
                smooth: None,
            }],
            opts,
            1
        )
        .is_err());
    }
}
