//! Non-linear deformers (simple bend/twist/taper, curve, lattice, symmetrize, screw).
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::{smallvec, SmallVec};

/// x, y or z in either case, as mirror and align take it. Any other letter used to mean z.
fn check_axis(axis: char) -> Result<(), String> {
    match axis.to_ascii_lowercase() {
        'x' | 'y' | 'z' => Ok(()),
        _ => Err(format!("invalid deform axis '{axis}' (use x, y, z)")),
    }
}

/// Blender SimpleDeform options (`C19`, `C20`): origin pivot, normalized `[0..=1]`
/// limits, axis locks, and explicit angle units (radians vs degrees).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimpleDeformOptions {
    /// Pivot point; `None` uses the mesh bounding-box center (legacy behavior),
    /// `Some(pt)` matches Blender's object origin (`Vec3::ZERO` in local space).
    pub origin: Option<Vec3>,
    /// Lower and upper normalized deformation limits along the deform axis in `[0, 1]`.
    pub limits: [f64; 2],
    /// Lock X/Y/Z coordinates against non-axial deformation (`MOD_simpledeform.cc`).
    pub lock_axes: [bool; 3],
    /// Explicit angle unit contract (`C20`): true interprets `angle` as radians, false as degrees.
    pub amount_is_radians: bool,
    /// When true (`deform_simple_opts` Blender mode), allows unconstrained taper/stretch scale
    /// without silent `0.05` floor clamping (`C20`).
    pub allow_negative_scale: bool,
}

impl Default for SimpleDeformOptions {
    fn default() -> Self {
        Self {
            origin: None,
            limits: [0.0, 1.0],
            lock_axes: [false; 3],
            amount_is_radians: false,
            allow_negative_scale: false,
        }
    }
}

/// Non-linear Simple Deform modifiers (`bend`, `twist`, `taper`, `stretch` + extensions).
pub fn deform_simple(
    mesh: &PolyMesh,
    mode: &str,
    axis: char,
    angle_deg: f64,
    factor: f64,
    subdivs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    deform_simple_opts(
        mesh,
        mode,
        axis,
        angle_deg,
        factor,
        subdivs,
        &SimpleDeformOptions::default(),
        op_id,
    )
}

/// Blender-parity SimpleDeform with origin, normalized limits, axis locks, and unit selection (`C19`/`C20`).
#[expect(
    clippy::too_many_arguments,
    reason = "deform kernel entry taking mode, axis, scalar parameters, and option bundle"
)]
pub fn deform_simple_opts(
    mesh: &PolyMesh,
    mode: &str,
    axis: char,
    angle: f64,
    factor: f64,
    subdivs: usize,
    opts: &SimpleDeformOptions,
    _op_id: u32,
) -> Result<PolyMesh, String> {
    check_axis(axis)?;
    if mesh.faces.is_empty() {
        return Err("deform: empty mesh".into());
    }
    if !angle.is_finite() || !factor.is_finite() {
        return Err(format!(
            "deform: angle and factor must be finite (got angle={angle}, factor={factor})"
        ));
    }
    if !opts.limits[0].is_finite()
        || !opts.limits[1].is_finite()
        || opts.limits[0] < 0.0
        || opts.limits[1] > 1.0
        || opts.limits[0] > opts.limits[1]
    {
        return Err(format!(
            "[CHECK] deform: limits {:?} must be finite, ordered, and within [0, 1]",
            opts.limits
        ));
    }
    if let Some(o) = opts.origin {
        if !o.is_finite() {
            return Err("[CHECK] deform: origin must be finite".into());
        }
    }
    let m_low = mode.to_lowercase();
    let _ = subdivs;
    let mut out = mesh.clone();
    out.vertex_normals.clear();
    for f in &mut out.faces {
        f.corner_normals.clear();
    }
    let bb = out.aabb();
    let c = opts.origin.unwrap_or_else(|| bb.center());
    let sz = bb.size();
    let total_rad = if opts.amount_is_radians {
        angle
    } else {
        angle.to_radians()
    };

    let (min_t, span_t) = match axis {
        'x' | 'X' => (bb.min.x, sz.x.max(1e-6)),
        'y' | 'Y' => (bb.min.y, sz.y.max(1e-6)),
        _ => (bb.min.z, sz.z.max(1e-6)),
    };
    let lim_lo = opts.limits[0];
    let lim_hi = opts.limits[1];
    let lim_coord = |coord: f64| -> (f64, f64) {
        let u_raw = (coord - min_t) / span_t;
        let u_lim = u_raw.clamp(lim_lo, lim_hi);
        let eff_coord = min_t + u_lim * span_t;
        (u_lim, eff_coord)
    };
    let min_scale = if opts.allow_negative_scale { f64::NEG_INFINITY } else { 0.05 };

    match m_low.as_str() {
        "twist" => {
            for v in &mut out.verts {
                let orig = *v;
                let (u_lim, eff_coord) = match axis {
                    'x' | 'X' => lim_coord(v.x),
                    'y' | 'Y' => lim_coord(v.y),
                    _ => lim_coord(v.z),
                };
                let c_piv = c;
                let rel = match axis {
                    'x' | 'X' => Vec3::new(eff_coord, v.y, v.z) - c_piv,
                    'y' | 'Y' => Vec3::new(v.x, eff_coord, v.z) - c_piv,
                    _ => Vec3::new(v.x, v.y, eff_coord) - c_piv,
                };
                let u = u_lim - ((eff_origin_frac(axis, c, min_t, span_t)));
                let (s, cs) = (u * total_rad).sin_cos();
                let mut dst = match axis {
                    'x' | 'X' => Vec3::new(orig.x, c_piv.y + rel.y * cs - rel.z * s, c_piv.z + rel.y * s + rel.z * cs),
                    'y' | 'Y' => Vec3::new(c_piv.x + rel.x * cs + rel.z * s, orig.y, c_piv.z - rel.x * s + rel.z * cs),
                    _ => Vec3::new(c_piv.x + rel.x * cs - rel.y * s, c_piv.y + rel.x * s + rel.y * cs, orig.z),
                };
                if opts.lock_axes[0] { dst.x = orig.x; }
                if opts.lock_axes[1] { dst.y = orig.y; }
                if opts.lock_axes[2] { dst.z = orig.z; }
                *v = dst;
            }
        }
        "taper" => {
            if !(-1.95..=8.0).contains(&factor) {
                return Err(format!("deform: taper factor {factor} outside supported range -1.95..=8"));
            }
            let k = factor;
            let orig_frac = eff_origin_frac(axis, c, min_t, span_t);
            for v in &mut out.verts {
                let orig = *v;
                let (u_lim, _) = match axis {
                    'x' | 'X' => lim_coord(v.x),
                    'y' | 'Y' => lim_coord(v.y),
                    _ => lim_coord(v.z),
                };
                let u = u_lim - orig_frac;
                let sc = (1.0 + k * u).max(min_scale);
                let rel = *v - c;
                let mut dst = match axis {
                    'x' | 'X' => Vec3::new(orig.x, c.y + rel.y * sc, c.z + rel.z * sc),
                    'y' | 'Y' => Vec3::new(c.x + rel.x * sc, orig.y, c.z + rel.z * sc),
                    _ => Vec3::new(c.x + rel.x * sc, c.y + rel.y * sc, orig.z),
                };
                if opts.lock_axes[0] { dst.x = orig.x; }
                if opts.lock_axes[1] { dst.y = orig.y; }
                if opts.lock_axes[2] { dst.z = orig.z; }
                *v = dst;
            }
        }
        "bend" => {
            if total_rad.abs() > 1e-5 {
                let (bend_min, bend_span, c_bend) = match axis {
                    'z' | 'Z' => (bb.min.x, sz.x.max(1e-6), c.x),
                    _ => (bb.min.z, sz.z.max(1e-6), c.z),
                };
                let radius = bend_span / total_rad;
                for v in &mut out.verts {
                    let orig = *v;
                    let rel = *v - c;
                    let coord_b = match axis {
                        'z' | 'Z' => v.x,
                        _ => v.z,
                    };
                    let u_raw = (coord_b - bend_min) / bend_span;
                    let u_lim = u_raw.clamp(lim_lo, lim_hi);
                    let rel_clamped = (bend_min + u_lim * bend_span) - c_bend;
                    let rel_b = match axis {
                        'z' | 'Z' => rel.x,
                        _ => rel.z,
                    };
                    let overhang = rel_b - rel_clamped;
                    let theta = rel_clamped / radius;
                    let (s, cs) = theta.sin_cos();
                    let mut dst = match axis {
                        'x' | 'X' => {
                            let r = radius - rel.y;
                            Vec3::new(orig.x, c.y + radius - r * cs - overhang * s, c.z + r * s + overhang * cs)
                        }
                        'y' | 'Y' => {
                            let r = radius - rel.x;
                            Vec3::new(c.x + radius - r * cs - overhang * s, orig.y, c.z + r * s + overhang * cs)
                        }
                        _ => {
                            let r = radius - rel.y;
                            Vec3::new(c.x + r * s + overhang * cs, c.y + radius - r * cs - overhang * s, orig.z)
                        }
                    };
                    if opts.lock_axes[0] { dst.x = orig.x; }
                    if opts.lock_axes[1] { dst.y = orig.y; }
                    if opts.lock_axes[2] { dst.z = orig.z; }
                    *v = dst;
                }
            }
        }
        "bulge" => {
            if !(-0.9..=4.0).contains(&factor) {
                return Err(format!("deform: bulge factor {factor} outside supported range -0.9..=4"));
            }
            let k = factor;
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
            if !(-1.5..=4.0).contains(&factor) {
                return Err(format!("deform: stretch factor {factor} outside supported range -1.5..=4"));
            }
            let k = factor;
            let axial = 1.0 + 0.5 * k;
            let half = (0.5 * span_t).max(1e-6);
            for v in &mut out.verts {
                let orig = *v;
                let (u_lim, eff_coord) = match axis {
                    'x' | 'X' => lim_coord(v.x),
                    'y' | 'Y' => lim_coord(v.y),
                    _ => lim_coord(v.z),
                };
                let _ = u_lim;
                let rel = match axis {
                    'x' | 'X' => Vec3::new(eff_coord, v.y, v.z) - c,
                    'y' | 'Y' => Vec3::new(v.x, eff_coord, v.z) - c,
                    _ => Vec3::new(v.x, v.y, eff_coord) - c,
                };
                let norm = match axis {
                    'x' | 'X' => (rel.x / half).clamp(-1.0, 1.0),
                    'y' | 'Y' => (rel.y / half).clamp(-1.0, 1.0),
                    _ => (rel.z / half).clamp(-1.0, 1.0),
                };
                let sc = (1.0 + 0.5 * k * (norm * norm - 1.0)).max(min_scale);
                let raw_rel = *v - c;
                let ax_out = |coord: f64, c_ax: f64, eff_ax: f64| -> f64 {
                    c_ax + (eff_ax - c_ax) * axial + (coord - eff_ax)
                };
                let mut dst = match axis {
                    'x' | 'X' => Vec3::new(ax_out(orig.x, c.x, eff_coord), c.y + raw_rel.y * sc, c.z + raw_rel.z * sc),
                    'y' | 'Y' => Vec3::new(c.x + raw_rel.x * sc, ax_out(orig.y, c.y, eff_coord), c.z + raw_rel.z * sc),
                    _ => Vec3::new(c.x + raw_rel.x * sc, c.y + raw_rel.y * sc, ax_out(orig.z, c.z, eff_coord)),
                };
                if opts.lock_axes[0] { dst.x = orig.x; }
                if opts.lock_axes[1] { dst.y = orig.y; }
                if opts.lock_axes[2] { dst.z = orig.z; }
                *v = dst;
            }
        }
        "wave" => {
            if !(-2.0..=2.0).contains(&factor) {
                return Err(format!("deform: wave factor {factor} outside supported range -2..=2"));
            }
            let amp = factor * span_t * 0.15;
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
            if !(-2.0..=2.0).contains(&factor) {
                return Err(format!("deform: ripple factor {factor} outside supported range -2..=2"));
            }
            let amp = factor * span_t * 0.12;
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
            if !(-3.0..=3.0).contains(&factor) {
                return Err(format!("deform: shear factor {factor} outside supported range -3..=3"));
            }
            let k = factor;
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

    if crate::invariants::MeshInvariants::compute(&out).watertight {
        out.ensure_outward_winding();
    }
    Ok(out)
}

#[inline]
fn eff_origin_frac(axis: char, c: Vec3, min_t: f64, span_t: f64) -> f64 {
    let coord = match axis {
        'x' | 'X' => c.x,
        'y' | 'Y' => c.y,
        _ => c.z,
    };
    (coord - min_t) / span_t
}

/// Deform a mesh smoothly along a 3D polyline/curve using twist-free parallel transport frames.
pub fn deform_curve(
    mesh: &PolyMesh,
    path: &[Vec3],
    axis: char,
    op_id: u32,
) -> Result<PolyMesh, String> {
    deform_curve_ex(mesh, path, axis, false, None, None, true, op_id)
}

/// Curve deform with Blender axis direction, per-point radius/tilt
/// and stretch mapping (audit C24 residual): `negative` flips the
/// deform axis, `radii`/`tilts_deg` are per-path-point arrays applied
/// when present, and `stretch=false` maps by absolute axis distance
/// from the path start (extrapolating past the ends along the end
/// tangents) instead of normalizing to the curve length.
pub fn deform_curve_ex(
    mesh: &PolyMesh,
    path: &[Vec3],
    axis: char,
    negative: bool,
    radii: Option<&[f64]>,
    tilts_deg: Option<&[f64]>,
    stretch: bool,
    _op_id: u32,
) -> Result<PolyMesh, String> {
    check_axis(axis)?;
    if path.len() < 2 {
        return Err("deform_curve requires at least 2 path points".into());
    }
    if path.len() > 256 {
        return Err("deform_curve exceeds 256 path points".into());
    }
    if let Some(r) = radii {
        if r.len() != path.len() {
            return Err(format!(
                "deform_curve radii length {} does not match path length {}",
                r.len(),
                path.len()
            ));
        }
        if r.iter().any(|v| !v.is_finite()) {
            return Err("deform_curve radii must be finite".into());
        }
    }
    if let Some(t) = tilts_deg {
        if t.len() != path.len() {
            return Err(format!(
                "deform_curve tilts length {} does not match path length {}",
                t.len(),
                path.len()
            ));
        }
        if t.iter().any(|v| !v.is_finite()) {
            return Err("deform_curve tilts must be finite".into());
        }
    }
    // Audit C22: OnlyDeform — no forced triangulate/subdivide.
    let mut out = mesh.clone();
    out.vertex_normals.clear();
    for f in &mut out.faces {
        f.corner_normals.clear();
    }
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

    // Build parallel-transport frames (T, N, B) along path with C25 180-deg kink safety.
    let n = path.len();
    let mut tangents = Vec::with_capacity(n);
    let mut prev_t = Vec3::X;
    for i in 0..n {
        let t = if i == 0 {
            path[1] - path[0]
        } else if i == n - 1 {
            path[n - 1] - path[n - 2]
        } else {
            let chord = path[i + 1] - path[i - 1];
            if chord.len_sq() > 1e-18 {
                chord
            } else {
                path[i] - path[i - 1]
            }
        };
        let unit_t = if t.len_sq() > 1e-18 {
            t.normalized()
        } else {
            prev_t
        };
        prev_t = unit_t;
        tangents.push(unit_t);
    }
    let ortho_fallback = |t: Vec3| -> Vec3 {
        let ref_v = if t.z.abs() < 0.9 { Vec3::Z } else { Vec3::Y };
        let c = t.cross(ref_v);
        if c.len_sq() > 1e-18 {
            c.normalized()
        } else {
            t.cross(Vec3::X).normalized()
        }
    };
    let mut normals = Vec::with_capacity(n);
    let mut binormals = Vec::with_capacity(n);
    let mut cur_n = ortho_fallback(tangents[0]);
    let mut cur_b = tangents[0].cross(cur_n).normalized();
    normals.push(cur_n);
    binormals.push(cur_b);
    for i in 1..n {
        let dot_t = tangents[i - 1].dot(tangents[i]).clamp(-1.0, 1.0);
        let ax = tangents[i - 1].cross(tangents[i]);
        let sa = ax.len();
        if sa > 1e-9 {
            let k = ax / sa;
            let ang = sa.atan2(dot_t);
            let (s, cs) = ang.sin_cos();
            cur_n =
                (cur_n * cs + k.cross(cur_n) * s + k * (k.dot(cur_n) * (1.0 - cs))).normalized();
            cur_b = tangents[i].cross(cur_n).normalized();
        } else if dot_t < -0.99 {
            // 180-deg kink: reflect across orthogonal normal plane so frame flips deterministically
            // instead of collapsing or becoming tangent-parallel (audit C25).
            cur_n = -cur_n;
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
    let start_coord = match axis {
        'x' | 'X' => path[0].x,
        'y' | 'Y' => path[0].y,
        _ => path[0].z,
    };

    for v in &mut out.verts {
        let (axis_coord, lx, ly) = match axis {
            'x' | 'X' => (v.x, v.y - c.y, v.z - c.z),
            'y' | 'Y' => (v.y, v.x - c.x, v.z - c.z),
            _ => (v.z, v.x - c.x, v.y - c.y),
        };
        let target_s = if stretch {
            let u_norm = ((axis_coord - min_t) / span_t).clamp(0.0, 1.0);
            let u = if negative { 1.0 - u_norm } else { u_norm };
            u * total_len
        } else if negative {
            start_coord - axis_coord
        } else {
            axis_coord - start_coord
        };
        let (base, nn, nb, radius, tilt) = if target_s <= 0.0 {
            (
                path[0] + tangents[0] * target_s,
                normals[0],
                binormals[0],
                radii.map(|r| r[0]).unwrap_or(1.0),
                tilts_deg.map(|t| t[0].to_radians()).unwrap_or(0.0),
            )
        } else if target_s >= total_len {
            (
                path[n - 1] + tangents[n - 1] * (target_s - total_len),
                normals[n - 1],
                binormals[n - 1],
                radii.map(|r| r[n - 1]).unwrap_or(1.0),
                tilts_deg.map(|t| t[n - 1].to_radians()).unwrap_or(0.0),
            )
        } else {
            let idx = cum
                .partition_point(|&s| s < target_s)
                .saturating_sub(1)
                .min(n - 2);
            let seg_l = (cum[idx + 1] - cum[idx]).max(1e-9);
            let frac = ((target_s - cum[idx]) / seg_l).clamp(0.0, 1.0);
            let p = path[idx] * (1.0 - frac) + path[idx + 1] * frac;
            let raw_nn = normals[idx] * (1.0 - frac) + normals[idx + 1] * frac;
            let nn = if raw_nn.len_sq() > 1e-12 {
                raw_nn.normalized()
            } else {
                normals[idx]
            };
            let raw_nb = binormals[idx] * (1.0 - frac) + binormals[idx + 1] * frac;
            let nb = if raw_nb.len_sq() > 1e-12 {
                raw_nb.normalized()
            } else {
                binormals[idx]
            };
            let radius = radii
                .map(|r| r[idx] * (1.0 - frac) + r[idx + 1] * frac)
                .unwrap_or(1.0);
            let tilt = tilts_deg
                .map(|t| (t[idx] * (1.0 - frac) + t[idx + 1] * frac).to_radians())
                .unwrap_or(0.0);
            (p, nn, nb, radius, tilt)
        };
        let (sin_t, cos_t) = tilt.sin_cos();
        let rn = nn * cos_t + nb * sin_t;
        let rb = nb * cos_t - nn * sin_t;
        *v = base + (rn * lx + rb * ly) * radius;
    }

    if crate::invariants::MeshInvariants::compute(&out).watertight {
        out.ensure_outward_winding();
    }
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
    for f in &mut out.faces {
        f.corner_normals.clear();
    }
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
    if crate::invariants::MeshInvariants::compute(&out).watertight {
        out.ensure_outward_winding();
    }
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
    fn curve_deform_negative_axis_radius_tilt_and_non_stretch() {
        // Audit C24 residual: Blender curve deform supports negative
        // axes, per-point radius/tilt, and non-stretch mapping.
        // Straight +X path frames: N=(0,-1,0), B=(0,0,-1).
        let straight = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0)];
        let mut m = PolyMesh::new();
        m.add_vert(Vec3::new(0.0, 1.0, 0.0));
        m.add_vert(Vec3::new(10.0, 3.0, 0.0));
        // bbox y in [1,3] -> cy=2; axis-x offsets lx=y-2, ly=0.
        let close = |a: Vec3, b: Vec3| (a - b).len() < 1e-9;

        let neg = deform_curve_ex(&m, &straight, 'x', true, None, None, true, 1).unwrap();
        assert!(close(neg.verts[0], Vec3::new(10.0, 1.0, 0.0)), "negative axis min-x vert at curve end: {:?}", neg.verts[0]);
        assert!(close(neg.verts[1], Vec3::new(0.0, -1.0, 0.0)), "negative axis max-x vert at curve start: {:?}", neg.verts[1]);

        let rad = deform_curve_ex(&m, &straight, 'x', false, Some(&[1.0, 0.0]), None, true, 1).unwrap();
        assert!(close(rad.verts[1], Vec3::new(10.0, 0.0, 0.0)), "radius 0 at end collapses offset: {:?}", rad.verts[1]);
        assert!(close(rad.verts[0], Vec3::new(0.0, 1.0, 0.0)), "radius 1 at start keeps offset: {:?}", rad.verts[0]);

        let tilt = deform_curve_ex(&m, &straight, 'x', false, None, Some(&[0.0, 90.0]), true, 1).unwrap();
        assert!(close(tilt.verts[1], Vec3::new(10.0, 0.0, -1.0)), "tilt 90 rotates offset N->B: {:?}", tilt.verts[1]);

        // Non-stretch: verts past the curve end extrapolate along the
        // end tangent instead of clamping to the endpoint.
        let short = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0)];
        let mut flat = PolyMesh::new();
        flat.add_vert(Vec3::new(0.0, 1.0, 0.0));
        flat.add_vert(Vec3::new(10.0, 1.0, 0.0));
        let stretched = deform_curve_ex(&flat, &short, 'x', false, None, None, true, 1).unwrap();
        assert!(close(stretched.verts[1], Vec3::new(4.0, 0.0, 0.0)), "stretch clamps to end: {:?}", stretched.verts[1]);
        let unstretched = deform_curve_ex(&flat, &short, 'x', false, None, None, false, 1).unwrap();
        assert!(close(unstretched.verts[1], Vec3::new(10.0, 0.0, 0.0)), "non-stretch extrapolates: {:?}", unstretched.verts[1]);

        assert!(deform_curve_ex(&m, &straight, 'x', false, Some(&[1.0]), None, true, 1).is_err(), "radii len mismatch");
        assert!(deform_curve_ex(&m, &straight, 'x', false, None, Some(&[0.0, f64::NAN]), true, 1).is_err(), "NaN tilt");
        assert!(deform_curve_ex(&m, &straight, 'w', false, None, None, true, 1).is_err(), "bad axis");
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

    #[test]
    fn deform_simple_rejects_out_of_range_factor_and_nonfinite_angle() {
        // Audit C20 residual: taper/stretch factors were silently clamped
        // and non-finite angles produced NaN geometry without error.
        let m = quad_box_with_uvs();
        assert!(deform_simple(&m, "taper", 'z', 0.0, 99.0, 0, 1).is_err());
        assert!(deform_simple(&m, "stretch", 'z', 0.0, -2.0, 0, 1).is_err());
        assert!(deform_simple(&m, "twist", 'z', f64::NAN, 0.0, 0, 1).is_err());
        assert!(deform_simple(&m, "bend", 'z', 90.0, f64::NAN, 0, 1).is_err());
        assert!(deform_simple(&m, "shear", 'z', 0.0, 99.0, 0, 1).is_err());
    }
}
