//! Mesh operator: vcolor (`geometry::core::model::ops::vcolor`, parity G41 split).

use super::*;

/// Paint or bake per-face-corner vertex colors (`Face::colors`, display sRGB RGBA) for
/// glTF 2.0 `COLOR_0` export: solid face painting, axis gradients, directional/toon shading,
/// Parameters for painting or baking per-face-corner vertex colors (`COLOR_0` in glTF 2.0).
#[derive(Debug, Clone)]
pub struct VColorParams {
    /// Optional face selector (`None` = all faces).
    pub selector: Option<FaceSelector>,
    /// Solid base color in display sRGB + alpha (used when `low`/`high` are not set).
    pub color: Option<[f32; 4]>,
    /// Optional gradient low-end color (display sRGB + alpha) along `axis`.
    pub low: Option<[f32; 4]>,
    /// Optional gradient high-end color (display sRGB + alpha) along `axis`.
    pub high: Option<[f32; 4]>,
    /// Gradient axis: `0` = X, `1` = Y, `2` = Z (default `2`).
    pub axis: usize,
    /// Optional directional light vector for baked shading (normalized internally).
    pub sun: Option<Vec3>,
    /// Optional shadow tint color (display sRGB + alpha); when `None`, blends toward `base * ambient`.
    pub shadow: Option<[f32; 4]>,
    /// Ambient floor in `[0, 1]` when baking directional shading without explicit `shadow` (default `0.35`).
    pub ambient: f32,
    /// Stepped toon ramp count (`0` = smooth half-Lambert, `>= 2` = discrete toon bands, e.g. `3`).
    pub steps: u32,
    /// Underside / ground-base ambient occlusion strength in `[0, 1]` (default `0.0`).
    pub ao: f32,
    /// When `true`, multiplies into existing corner colors instead of replacing them.
    pub multiply: bool,
}

impl Default for VColorParams {
    fn default() -> Self {
        Self {
            selector: None,
            color: None,
            low: None,
            high: None,
            axis: 2,
            sun: None,
            shadow: None,
            ambient: 0.35,
            steps: 0,
            ao: 0.0,
            multiply: false,
        }
    }
}

/// and underside/base ambient occlusion darkening.
pub fn op_vcolor(mesh: &PolyMesh, params: &VColorParams) -> Result<PolyMesh, String> {
    if params.axis > 2 {
        return Err(format!("vcolor: axis must be 0 (x), 1 (y), or 2 (z) (got {})", params.axis));
    }
    if !params.ambient.is_finite() || !(0.0..=1.0).contains(&params.ambient) {
        return Err(format!("vcolor: ambient must be in [0, 1] (got {})", params.ambient));
    }
    if !params.ao.is_finite() || !(0.0..=1.0).contains(&params.ao) {
        return Err(format!("vcolor: ao must be in [0, 1] (got {})", params.ao));
    }
    if params.steps == 1 {
        return Err("vcolor: steps must be 0 (smooth) or >= 2 (toon bands)".into());
    }

    let do_shade = params.sun.is_some() || params.steps >= 2 || params.shadow.is_some();
    let sun_dir = if do_shade {
        let raw = params.sun.unwrap_or(Vec3::new(0.4, -0.4, 0.8));
        if raw.len_sq() <= 1e-12 || !raw.x.is_finite() || !raw.y.is_finite() || !raw.z.is_finite() {
            return Err("vcolor: sun direction must be a finite non-zero vector".into());
        }
        raw.normalized()
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };

    let mut out = mesh.clone();
    let bb = out.aabb();
    let (ax_min, ax_span) = if bb.is_valid() {
        let (lo, hi) = match params.axis {
            0 => (bb.min.x, bb.max.x),
            1 => (bb.min.y, bb.max.y),
            _ => (bb.min.z, bb.max.z),
        };
        (lo, (hi - lo).max(1e-9))
    } else {
        (0.0, 1.0)
    };
    let (z_min, z_span) = if bb.is_valid() {
        (bb.min.z, (bb.max.z - bb.min.z).max(1e-9))
    } else {
        (0.0, 1.0)
    };

    let selected: Vec<bool> = match &params.selector {
        Some(sel) => {
            let mut flags = vec![false; out.faces.len()];
            for fi in sel.select(&out) {
                if fi < flags.len() {
                    flags[fi] = true;
                }
            }
            flags
        }
        None => vec![true; out.faces.len()],
    };

    let corner_normals = if out.smooth_angle_deg.is_some() {
        Some(out.compute_corner_normals())
    } else {
        None
    };

    for (fi, &is_sel) in selected.iter().enumerate() {
        if !is_sel {
            continue;
        }
        let face_n = out.face_normal(fi);
        let n_verts = out.faces[fi].verts.len();
        let has_prev = out.faces[fi].colors.len() == n_verts;
        let prev_colors = if has_prev {
            out.faces[fi].colors.clone()
        } else {
            Vec::new()
        };

        let mut new_colors = Vec::with_capacity(n_verts);
        for (ci, &vi) in out.faces[fi].verts.iter().enumerate() {
            let p = out.verts[vi];
            let n = corner_normals
                .as_ref()
                .and_then(|cn| cn.get(fi))
                .and_then(|fnv| fnv.get(ci))
                .copied()
                .unwrap_or(face_n);

            // 1. Base color: gradient (low..high) > explicit color > existing corner color > white
            let mut rgba = if let (Some(lo_c), Some(hi_c)) = (params.low, params.high) {
                let coord = match params.axis {
                    0 => p.x,
                    1 => p.y,
                    _ => p.z,
                };
                let t = ((coord - ax_min) / ax_span).clamp(0.0, 1.0) as f32;
                [
                    lo_c[0] + (hi_c[0] - lo_c[0]) * t,
                    lo_c[1] + (hi_c[1] - lo_c[1]) * t,
                    lo_c[2] + (hi_c[2] - lo_c[2]) * t,
                    lo_c[3] + (hi_c[3] - lo_c[3]) * t,
                ]
            } else if let Some(c) = params.color {
                c
            } else if has_prev && !params.multiply {
                prev_colors[ci]
            } else {
                [1.0, 1.0, 1.0, 1.0]
            };

            // 2. Directional / stepped toon shading
            if do_shade {
                let ndl = n.dot(sun_dir).clamp(-1.0, 1.0) as f32;
                let half_lambert = (0.5 * ndl + 0.5).clamp(0.0, 1.0);
                let factor = if params.steps >= 2 {
                    let s = params.steps as f32;
                    ((half_lambert * s).floor().min(s - 1.0)) / (s - 1.0)
                } else {
                    half_lambert
                };
                if let Some(sh) = params.shadow {
                    for (ch, &sh_c) in rgba.iter_mut().zip(&sh).take(3) {
                        *ch = sh_c + (*ch - sh_c) * factor;
                    }
                } else {
                    let shade = params.ambient + (1.0 - params.ambient) * factor;
                    for ch in rgba.iter_mut().take(3) {
                        *ch *= shade;
                    }
                }
            }

            // 3. Underside & ground-base ambient occlusion darkening
            if params.ao > 1e-6 {
                let underside = (0.5 * (1.0 - n.z as f32)).clamp(0.0, 1.0);
                let z_norm = ((p.z - z_min) / z_span).clamp(0.0, 1.0) as f32;
                let base_occ = 1.0 - z_norm.powf(0.6);
                let occ = (0.55 * underside + 0.45 * base_occ).clamp(0.0, 1.0);
                let ao_mul = (1.0 - params.ao * occ).clamp(0.0, 1.0);
                for ch in rgba.iter_mut().take(3) {
                    *ch *= ao_mul;
                }
            }

            // 4. Optional multiply mode for layering passes
            if params.multiply && has_prev {
                let pc = prev_colors[ci];
                for (ch, &p_c) in rgba.iter_mut().zip(&pc) {
                    *ch *= p_c;
                }
            }

            for ch in &mut rgba {
                *ch = ch.clamp(0.0, 1.0);
            }
            new_colors.push(rgba);
        }
        out.faces[fi].colors = new_colors;
    }

    Ok(out)
}

