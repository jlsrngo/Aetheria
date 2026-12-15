//! Non-linear deformers (simple bend/twist/taper, curve, lattice, symmetrize, screw).
use crate::math::Vec3;
use crate::mesh::{edge_key, PolyMesh};
use smallvec::{smallvec, SmallVec};
use std::collections::HashMap;

/// Subdivide edges longer than `max_edge_len` via midpoint triangle splitting (preserving watertightness).
///
/// Retained as an explicit caller-requested utility; the deformers
/// below no longer force it (audit C22: Blender's SimpleDeform/Curve/
/// Lattice modifiers are OnlyDeform — they move existing vertices and
/// never triangulate, subdivide, or drop per-corner UVs/colors/layers).
pub fn subdivide_for_deform(mesh: &PolyMesh, axis: char, steps: usize, op_id: u32) -> PolyMesh {
    let steps = steps.clamp(1, 24);
    let bb = mesh.aabb();
    let sz = bb.size();
    let axis_len = match axis {
        'x' | 'X' => sz.x,
        'y' | 'Y' => sz.y,
        _ => sz.z,
    };
    let target_len = (axis_len / (steps as f64)).max(1e-4);

    // Triangulate first so midpoint splits never create T-junctions across shared edges
    let mut cur = PolyMesh::new();
    cur.verts = mesh.verts.clone();
    cur.materials = mesh.materials.clone();
    cur.smooth_angle_deg = mesh.smooth_angle_deg;
    cur.weighted_normals = mesh.weighted_normals;
    cur.pivot = mesh.pivot;
    for (fi, f) in mesh.faces.iter().enumerate() {
        for tri in mesh.triangulate_face(fi) {
            let nf = cur.add_face(SmallVec::from_slice(&tri), op_id, None);
            cur.faces[nf].mat_id = f.mat_id;
            cur.faces[nf].tags = f.tags.clone();
        }
    }

    // Up to 4 uniform midpoint-refinement passes until longest edge <= target_len (capped at 40k tris)
    for _pass in 0..4 {
        let mut max_e = 0.0f64;
        for f in &cur.faces {
            if f.verts.len() != 3 {
                continue;
            }
            for &(a, b) in &[
                (f.verts[0], f.verts[1]),
                (f.verts[1], f.verts[2]),
                (f.verts[2], f.verts[0]),
            ] {
                max_e = max_e.max((cur.verts[a] - cur.verts[b]).len());
            }
        }
        if max_e <= target_len * 1.15 || cur.faces.len() * 4 > 40_000 {
            break;
        }
        let mut next = PolyMesh::new();
        next.verts = cur.verts.clone();
        next.materials = cur.materials.clone();
        next.smooth_angle_deg = cur.smooth_angle_deg;
        next.weighted_normals = cur.weighted_normals;
        next.pivot = cur.pivot;
        let mut mid_cache: HashMap<(usize, usize), usize> =
            HashMap::with_capacity(cur.faces.len() * 2);
        let mut get_mid = |a: usize, b: usize, verts: &mut Vec<Vec3>| -> usize {
            let k = edge_key(a, b);
            *mid_cache.entry(k).or_insert_with(|| {
                let p = (verts[a] + verts[b]) * 0.5;
                let id = verts.len();
                verts.push(p);
                id
            })
        };
        for f in &cur.faces {
            if f.verts.len() != 3 {
                continue;
            }
            let (a, b, c) = (f.verts[0], f.verts[1], f.verts[2]);
            let ab = get_mid(a, b, &mut next.verts);
            let bc = get_mid(b, c, &mut next.verts);
            let ca = get_mid(c, a, &mut next.verts);
            for t in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
                let nf = next.add_face(SmallVec::from_slice(&t), op_id, None);
                next.faces[nf].mat_id = f.mat_id;
                next.faces[nf].tags = f.tags.clone();
            }
        }
        cur = next;
    }
    cur
}

/// x, y or z in either case, as mirror and align take it. Any other letter used to mean z.
fn check_axis(axis: char) -> Result<(), String> {
    match axis.to_ascii_lowercase() {
        'x' | 'y' | 'z' => Ok(()),
        _ => Err(format!("invalid deform axis '{axis}' (use x, y, z)")),
    }
}

/// Non-linear Simple Deform modifiers (`bend`, `twist`, `taper`) matching Blender's SimpleDeform math.
pub fn deform_simple(
    mesh: &PolyMesh,
    mode: &str,
    axis: char,
    angle_deg: f64,
    factor: f64,
    subdivs: usize,
    _op_id: u32,
) -> Result<PolyMesh, String> {
    check_axis(axis)?;
    if mesh.faces.is_empty() {
        return Err("deform: empty mesh".into());
    }
    let m_low = mode.to_lowercase();
    // Audit C22: OnlyDeform semantics — deform existing vertices in
    // place; topology, n-gons, UVs/colors/layers are preserved exactly.
    // `subdivs` is accepted for API compatibility and ignored (add an
    // explicit subdivision step upstream if smooth curvature is wanted).
    let _ = subdivs;
    let mut out = mesh.clone();
    out.vertex_normals.clear();
    let bb = out.aabb();
    let c = bb.center();
    let sz = bb.size();

    let (min_t, span_t) = match axis {
        'x' | 'X' => (bb.min.x, sz.x.max(1e-6)),
        'y' | 'Y' => (bb.min.y, sz.y.max(1e-6)),
        _ => (bb.min.z, sz.z.max(1e-6)),
    };

    match m_low.as_str() {
        "twist" => {
            let total_rad = angle_deg.to_radians();
            for v in &mut out.verts {
                let rel = *v - c;
                let u = match axis {
                    'x' | 'X' => (v.x - min_t) / span_t - 0.5,
                    'y' | 'Y' => (v.y - min_t) / span_t - 0.5,
                    _ => (v.z - min_t) / span_t - 0.5,
                };
                let (s, cs) = (u * total_rad).sin_cos();
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x, c.y + rel.y * cs - rel.z * s, c.z + rel.y * s + rel.z * cs),
                    'y' | 'Y' => Vec3::new(c.x + rel.x * cs + rel.z * s, v.y, c.z - rel.x * s + rel.z * cs),
                    _ => Vec3::new(c.x + rel.x * cs - rel.y * s, c.y + rel.x * s + rel.y * cs, v.z),
                };
            }
        }
        "taper" => {
            // Blender `MOD_simpledeform`: normalized symmetric coordinate u in [-0.5, 0.5]
            // centered on the bounding box center (`sc = 1.0 + factor * u`).
            let k = factor.clamp(-1.95, 8.0);
            for v in &mut out.verts {
                let rel = *v - c;
                let u = match axis {
                    'x' | 'X' => (v.x - min_t) / span_t - 0.5,
                    'y' | 'Y' => (v.y - min_t) / span_t - 0.5,
                    _ => (v.z - min_t) / span_t - 0.5,
                };
                let sc = (1.0 + k * u).max(0.05);
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x, c.y + rel.y * sc, c.z + rel.z * sc),
                    'y' | 'Y' => Vec3::new(c.x + rel.x * sc, v.y, c.z + rel.z * sc),
                    _ => Vec3::new(c.x + rel.x * sc, c.y + rel.y * sc, v.z),
                };
            }
        }
        "bend" => {
            // Blender `MOD_simpledeform` `simpleDeform_bend`:
            // - Z axis stays fixed; bends along X in XY plane toward +Y
            // - X axis stays fixed; bends along Z in ZY plane toward +Y
            // - Y axis stays fixed; bends along Z in ZX plane toward +X
            let total_rad = angle_deg.to_radians();
            if total_rad.abs() > 1e-5 {
                let bend_span = match axis {
                    'z' | 'Z' => sz.x.max(1e-6),
                    _ => sz.z.max(1e-6),
                };
                let radius = bend_span / total_rad;
                for v in &mut out.verts {
                    let rel = *v - c;
                    match axis {
                        'x' | 'X' => {
                            let theta = rel.z / radius;
                            let r = radius - rel.y;
                            let (s, cs) = theta.sin_cos();
                            *v = Vec3::new(v.x, c.y + radius - r * cs, c.z + r * s);
                        }
                        'y' | 'Y' => {
                            let theta = rel.z / radius;
                            let r = radius - rel.x;
                            let (s, cs) = theta.sin_cos();
                            *v = Vec3::new(c.x + radius - r * cs, v.y, c.z + r * s);
                        }
                        _ => {
                            let theta = rel.x / radius;
                            let r = radius - rel.y;
                            let (s, cs) = theta.sin_cos();
                            *v = Vec3::new(c.x + r * s, c.y + radius - r * cs, v.z);
                        }
                    }
                }
            }
        }
        "bulge" => {
            let k = factor.clamp(-0.9, 4.0);
            for v in &mut out.verts {
                let rel = *v - c;
                let u = match axis {
                    'x' | 'X' => (v.x - min_t) / span_t,
                    'y' | 'Y' => (v.y - min_t) / span_t,
                    _ => (v.z - min_t) / span_t,
                };
                let sc = (1.0 + k * (std::f64::consts::PI * u.clamp(0.0, 1.0)).sin()).max(0.05);
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x, c.y + rel.y * sc, c.z + rel.z * sc),
                    'y' | 'Y' => Vec3::new(c.x + rel.x * sc, v.y, c.z + rel.z * sc),
                    _ => Vec3::new(c.x + rel.x * sc, c.y + rel.y * sc, v.z),
                };
            }
        }
        "stretch" => {
            // Blender `MOD_simpledeform.cc` `simpleDeform_stretch`:
            // Axial stretch `(1 + 0.5 * factor)` centered at bounds center `c`,
            // quadratic waist scale `1 + 0.5 * factor * (u_norm^2 - 1)` for `u_norm in [-1, 1]`.
            let k = factor.clamp(-1.5, 4.0);
            let axial = 1.0 + 0.5 * k;
            let half = (0.5 * span_t).max(1e-6);
            for v in &mut out.verts {
                let rel = *v - c;
                let norm = match axis {
                    'x' | 'X' => (rel.x / half).clamp(-1.0, 1.0),
                    'y' | 'Y' => (rel.y / half).clamp(-1.0, 1.0),
                    _ => (rel.z / half).clamp(-1.0, 1.0),
                };
                let sc = (1.0 + 0.5 * k * (norm * norm - 1.0)).max(0.05);
                *v = match axis {
                    'x' | 'X' => Vec3::new(c.x + rel.x * axial, c.y + rel.y * sc, c.z + rel.z * sc),
                    'y' | 'Y' => Vec3::new(c.x + rel.x * sc, c.y + rel.y * axial, c.z + rel.z * sc),
                    _ => Vec3::new(c.x + rel.x * sc, c.y + rel.y * sc, c.z + rel.z * axial),
                };
            }
        }
        "wave" => {
            let amp = factor.clamp(-2.0, 2.0) * span_t * 0.15;
            for v in &mut out.verts {
                let u = match axis {
                    'x' | 'X' => (v.x - min_t) / span_t,
                    'y' | 'Y' => (v.y - min_t) / span_t,
                    _ => (v.z - min_t) / span_t,
                };
                let d = amp * (u * 2.0 * std::f64::consts::PI).sin();
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x, v.y, v.z + d),
                    'y' | 'Y' => Vec3::new(v.x, v.y, v.z + d),
                    _ => Vec3::new(v.x + d, v.y, v.z),
                };
            }
        }
        "ripple" => {
            let amp = factor.clamp(-2.0, 2.0) * span_t * 0.12;
            let rad_max = (sz.x.hypot(sz.y).hypot(sz.z) * 0.5).max(1e-6);
            for v in &mut out.verts {
                let rel = *v - c;
                let r = match axis {
                    'x' | 'X' => rel.y.hypot(rel.z),
                    'y' | 'Y' => rel.x.hypot(rel.z),
                    _ => rel.x.hypot(rel.y),
                };
                let u = r / rad_max;
                let d = amp * (u * 4.0 * std::f64::consts::PI).sin() * (-u * 1.2).exp();
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x + d, v.y, v.z),
                    'y' | 'Y' => Vec3::new(v.x, v.y + d, v.z),
                    _ => Vec3::new(v.x, v.y, v.z + d),
                };
            }
        }
        "shear" => {
            let k = factor.clamp(-3.0, 3.0);
            for v in &mut out.verts {
                let rel = *v - c;
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x, v.y + rel.x * k, v.z),
                    'y' | 'Y' => Vec3::new(v.x + rel.y * k, v.y, v.z),
                    _ => Vec3::new(v.x + rel.z * k, v.y, v.z),
                };
            }
        }
        other => return Err(format!("deform: unknown mode '{other}' (expected bend|twist|taper|bulge|stretch|wave|ripple|shear|curve|lattice|worley)")),
    }

    out.ensure_outward_winding();
    Ok(out)
}

/// Deform a mesh smoothly along a 3D polyline/curve using twist-free parallel transport frames.
pub fn deform_curve(
    mesh: &PolyMesh,
    path: &[Vec3],
    axis: char,
    _op_id: u32,
) -> Result<PolyMesh, String> {
    check_axis(axis)?;
    if path.len() < 2 {
        return Err("deform_curve requires at least 2 path points".into());
    }
    if path.len() > 256 {
        return Err("deform_curve exceeds 256 path points".into());
    }
    // Audit C22: OnlyDeform — no forced triangulate/subdivide.
    let mut out = mesh.clone();
    out.vertex_normals.clear();
    let bb = out.aabb();
    let c = bb.center();
    let sz = bb.size();

    // Arc-length parameterization of path
    let mut cum = vec![0.0f64; path.len()];
    for i in 1..path.len() {
        cum[i] = cum[i - 1] + (path[i] - path[i - 1]).len();
    }
    let total_len = *cum.last().unwrap_or(&0.0);
    if total_len < 1e-6 {
        return Err("deform_curve path has zero length".into());
    }

    // Build parallel-transport frames (T, N, B) along path
    let n = path.len();
    let mut tangents = Vec::with_capacity(n);
    for i in 0..n {
        let t = if i == 0 {
            path[1] - path[0]
        } else if i == n - 1 {
            path[n - 1] - path[n - 2]
        } else {
            path[i + 1] - path[i - 1]
        };
        tangents.push(t.normalized());
    }
    let mut normals = Vec::with_capacity(n);
    let mut binormals = Vec::with_capacity(n);
    let mut cur_n = if tangents[0].z.abs() < 0.9 {
        tangents[0].cross(Vec3::Z).normalized()
    } else {
        tangents[0].cross(Vec3::Y).normalized()
    };
    let mut cur_b = tangents[0].cross(cur_n).normalized();
    normals.push(cur_n);
    binormals.push(cur_b);
    for i in 1..n {
        let ax = tangents[i - 1].cross(tangents[i]);
        let sa = ax.len();
        if sa > 1e-9 {
            let k = ax / sa;
            let ang = sa.atan2(tangents[i - 1].dot(tangents[i]).clamp(-1.0, 1.0));
            let (s, cs) = ang.sin_cos();
            cur_n =
                (cur_n * cs + k.cross(cur_n) * s + k * (k.dot(cur_n) * (1.0 - cs))).normalized();
            cur_b = tangents[i].cross(cur_n).normalized();
        }
        normals.push(cur_n);
        binormals.push(cur_b);
    }

    let (min_t, span_t) = match axis {
        'x' | 'X' => (bb.min.x, sz.x.max(1e-6)),
        'y' | 'Y' => (bb.min.y, sz.y.max(1e-6)),
        _ => (bb.min.z, sz.z.max(1e-6)),
    };

    for v in &mut out.verts {
        let (u, lx, ly) = match axis {
            'x' | 'X' => ((v.x - min_t) / span_t, v.y - c.y, v.z - c.z),
            'y' | 'Y' => ((v.y - min_t) / span_t, v.x - c.x, v.z - c.z),
            _ => ((v.z - min_t) / span_t, v.x - c.x, v.y - c.y),
        };
        let target_s = u.clamp(0.0, 1.0) * total_len;
        let idx = cum
            .partition_point(|&s| s < target_s)
            .saturating_sub(1)
            .min(n - 2);
        let seg_l = (cum[idx + 1] - cum[idx]).max(1e-9);
        let frac = ((target_s - cum[idx]) / seg_l).clamp(0.0, 1.0);
        let p = path[idx] * (1.0 - frac) + path[idx + 1] * frac;
        let nn = (normals[idx] * (1.0 - frac) + normals[idx + 1] * frac).normalized();
        let nb = (binormals[idx] * (1.0 - frac) + binormals[idx + 1] * frac).normalized();
        *v = p + nn * lx + nb * ly;
    }

    out.ensure_outward_winding();
    Ok(out)
}

/// Trilinear 3D Free-Form Deformation (FFD Lattice) mapping the mesh AABB into 8 deformed corner points:
/// order: `[000, 100, 010, 110, 001, 101, 011, 111]` in `(x, y, z)` bit order.
pub fn deform_lattice(
    mesh: &PolyMesh,
    corners: &[Vec3; 8],
    _op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() {
        return Err("lattice: empty mesh".into());
    }
    // Audit C22: OnlyDeform — no forced triangulate/subdivide.
    let mut out = mesh.clone();
    out.vertex_normals.clear();
    let bb = out.aabb();
    let sz = bb.size();
    let sx = sz.x.max(1e-6);
    let sy = sz.y.max(1e-6);
    let sz_l = sz.z.max(1e-6);

    for v in &mut out.verts {
        let u = ((v.x - bb.min.x) / sx).clamp(0.0, 1.0);
        let w = ((v.y - bb.min.y) / sy).clamp(0.0, 1.0);
        let t = ((v.z - bb.min.z) / sz_l).clamp(0.0, 1.0);
        let c00 = corners[0] * (1.0 - u) + corners[1] * u;
        let c10 = corners[2] * (1.0 - u) + corners[3] * u;
        let c01 = corners[4] * (1.0 - u) + corners[5] * u;
        let c11 = corners[6] * (1.0 - u) + corners[7] * u;
        let c0 = c00 * (1.0 - w) + c10 * w;
        let c1 = c01 * (1.0 - w) + c11 * w;
        *v = c0 * (1.0 - t) + c1 * t;
    }
    out.ensure_outward_winding();
    Ok(out)
}

/// Symmetrizes any mesh cleanly across the `X=0`, `Y=0`, or `Z=0` plane by keeping one half
/// (`positive_to_negative == true` keeps `+axis` and mirrors to `-axis`) and unioning cleanly.
pub fn symmetrize_mesh(
    mesh: &PolyMesh,
    axis: char,
    positive_to_negative: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    check_axis(axis)?;
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("symmetrize: empty mesh".into());
    }
    let bb = mesh.aabb();
    let span = bb.size().len().max(1.0) * 4.0;
    let mut clipper = crate::primitives::make_box(span, span, span, op_id);
    let half = span * 0.5;
    let sign = if positive_to_negative { 1.0 } else { -1.0 };
    let shift = match axis.to_ascii_lowercase() {
        'x' => Vec3::new(sign * half, 0.0, 0.0),
        'y' => Vec3::new(0.0, sign * half, 0.0),
        _ => Vec3::new(0.0, 0.0, sign * half),
    };
    clipper.translate(shift);
    let kept = crate::boolean::boolean_op(
        mesh,
        &clipper,
        crate::boolean::BoolOp::Intersect,
        Some("sym_half"),
        op_id,
    )?;
    if kept.faces.is_empty() {
        return Err("symmetrize: selected half-space has empty geometry".into());
    }
    crate::ops::mirror_mesh(&kept, axis, true, op_id)
}

/// Generates a helical / screw surface along `+Z` by revolving `profile_2d` `(radius, z)`
/// around Z by `turns` revolutions with axial pitch `height`.
pub fn screw_profile(
    profile_2d: &[(f64, f64)],
    steps: usize,
    turns: f64,
    height: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if profile_2d.len() < 3 {
        return Err("screw: profile requires at least 3 points".into());
    }
    // Audit residual: steps/turns were silently clamped (8..256 / 0.1..12)
    // and a non-finite height became 0, so invalid requests produced
    // plausible-looking wrong geometry. Validate explicitly instead;
    // the 256-step / 12-turn bounds stay as resource guards, now as Err.
    // Negative turns remain allowed (left-handed helix).
    if profile_2d.iter().any(|&(r, z)| !r.is_finite() || !z.is_finite()) {
        return Err("[CHECK] screw: profile points must be finite".into());
    }
    if steps == 0 {
        return Err("[CHECK] screw: steps must be at least 1".into());
    }
    if steps > 256 {
        return Err(format!("[CHECK] screw: steps {steps} exceeds maximum 256"));
    }
    if !turns.is_finite() || turns == 0.0 {
        return Err(format!("[CHECK] screw: turns must be finite and nonzero (got {turns})"));
    }
    if turns.abs() > 12.0 {
        return Err(format!("[CHECK] screw: turns {turns} exceeds maximum magnitude 12"));
    }
    if !height.is_finite() {
        return Err(format!("[CHECK] screw: height must be finite (got {height})"));
    }
    let st = steps;
    let tr = turns;
    let h = height;
    let n_prof = profile_2d.len();
    let mut out = PolyMesh::new();
    let total_angle = std::f64::consts::TAU * tr;

    for s in 0..=st {
        let u = (s as f64) / (st as f64);
        let ang = u * total_angle;
        let (sa, ca) = ang.sin_cos();
        let z_off = u * h;
        for &(r, z0) in profile_2d {
            out.add_vert(Vec3::new(r * ca, r * sa, z0 + z_off));
        }
    }
    for s in 0..st {
        let base0 = s * n_prof;
        let base1 = (s + 1) * n_prof;
        for i in 0..n_prof {
            let j = (i + 1) % n_prof;
            out.add_face(
                smallvec![base0 + i, base0 + j, base1 + j, base1 + i],
                op_id,
                None,
            );
        }
    }
    // Cap start and end cross-sections
    let start_cap: SmallVec<[usize; 4]> = (0..n_prof).rev().collect();
    let end_base = st * n_prof;
    let end_cap: SmallVec<[usize; 4]> = (0..n_prof).map(|i| end_base + i).collect();
    out.add_face(start_cap, op_id, None);
    out.add_face(end_cap, op_id, None);
    out.ensure_outward_winding();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad_box_with_uvs() -> PolyMesh {
        let mut m = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
        for f in &mut m.faces {
            f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            f.colors = vec![[1.0, 0.0, 0.0, 1.0]; 4];
        }
        m.vertex_normals = vec![Vec3::Z; m.verts.len()];
        m
    }

    fn assert_topology_preserved(input: &PolyMesh, out: &PolyMesh, what: &str) {
        assert_eq!(out.verts.len(), input.verts.len(), "{what}: vert count changed");
        assert_eq!(out.faces.len(), input.faces.len(), "{what}: face count changed");
        for (fi, f) in out.faces.iter().enumerate() {
            assert_eq!(
                f.verts.len(),
                input.faces[fi].verts.len(),
                "{what}: face {fi} arity changed (triangulated?)"
            );
            assert_eq!(
                f.uvs, input.faces[fi].uvs,
                "{what}: face {fi} UVs dropped/changed"
            );
            assert_eq!(
                f.colors, input.faces[fi].colors,
                "{what}: face {fi} colors dropped/changed"
            );
        }
        assert!(
            out.vertex_normals.is_empty(),
            "{what}: stale vertex normals must be cleared after deform"
        );
    }

    #[test]
    fn simple_deform_is_only_deform_preserves_topology_and_uvs() {
        // Audit C22 regression: SimpleDeform must not triangulate,
        // subdivide, or strip UVs even when `subdivs` is requested.
        let m = quad_box_with_uvs();
        for mode in ["twist", "bend", "taper"] {
            let out = deform_simple(&m, mode, 'z', 90.0, 0.5, 12, 1).expect(mode);
            assert_topology_preserved(&m, &out, mode);
        }
    }

    #[test]
    fn curve_and_lattice_deform_are_only_deform() {
        let m = quad_box_with_uvs();
        let path = [
            Vec3::new(-2.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ];
        let curved = deform_curve(&m, &path, 'x', 1).expect("curve deform");
        assert_topology_preserved(&m, &curved, "curve");

        let corners = [
            Vec3::new(-1.0, -1.0, -1.0),
            Vec3::new(1.0, -1.0, -1.0),
            Vec3::new(-1.0, 1.0, -1.0),
            Vec3::new(1.0, 1.0, -1.0),
            Vec3::new(-1.0, -1.0, 1.0),
            Vec3::new(1.0, -1.0, 1.0),
            Vec3::new(-1.0, 1.0, 1.0),
            Vec3::new(1.6, 1.0, 1.0),
        ];
        let latticed = deform_lattice(&m, &corners, 1).expect("lattice deform");
        assert_topology_preserved(&m, &latticed, "lattice");
    }

    #[test]
    fn screw_profile_rejects_invalid_parameters_instead_of_clamping() {
        // Audit residual: steps/turns were silently clamped (min 8 / 0.1,
        // max 256 / 12) and non-finite height became 0 — invalid requests
        // produced plausible-looking wrong geometry instead of errors.
        let prof = [(0.2, 0.0), (0.3, 0.0), (0.3, 0.08), (0.2, 0.08)];
        assert!(screw_profile(&prof, 0, 1.0, 0.3, 1).is_err(), "steps=0");
        assert!(screw_profile(&prof, 257, 1.0, 0.3, 1).is_err(), "steps>256");
        assert!(screw_profile(&prof, 16, 0.0, 0.3, 1).is_err(), "turns=0");
        assert!(screw_profile(&prof, 16, f64::NAN, 0.3, 1).is_err(), "turns NaN");
        assert!(screw_profile(&prof, 16, 13.0, 0.3, 1).is_err(), "turns>12");
        assert!(screw_profile(&prof, 16, -13.0, 0.3, 1).is_err(), "turns<-12");
        assert!(screw_profile(&prof, 16, 1.0, f64::NAN, 1).is_err(), "height NaN");
        let bad_prof = [(0.2, 0.0), (f64::NAN, 0.0), (0.3, 0.08), (0.2, 0.08)];
        assert!(screw_profile(&bad_prof, 16, 1.0, 0.3, 1).is_err(), "profile NaN");
        // Values below the old silent clamps are honored, not raised:
        // steps=2 and turns=0.05 and a negative (left-handed) turn count.
        let small = screw_profile(&prof, 2, 0.05, 0.3, 1).expect("small screw");
        assert_eq!(small.verts.len(), 3 * prof.len());
        let left = screw_profile(&prof, 16, -1.0, 0.3, 1).expect("left-handed screw");
        assert_eq!(left.verts.len(), 17 * prof.len());
        assert!(screw_profile(&prof, 16, 1.0, 0.3, 1).is_ok());
    }
}
