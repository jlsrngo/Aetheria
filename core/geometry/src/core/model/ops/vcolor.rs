
use super::*;

#[derive(Debug, Clone)]
pub struct VColorParams {
    pub selector: Option<FaceSelector>,
    pub color: Option<[f32; 4]>,
    pub low: Option<[f32; 4]>,
    pub high: Option<[f32; 4]>,
    pub axis: usize,
    pub sun: Option<Vec3>,
    pub shadow: Option<[f32; 4]>,
    pub ambient: f32,
    pub steps: u32,
    pub ao: f32,
    pub multiply: bool,
    pub at: Option<Vec3>,
    pub radius: Option<Vec3>,
    pub strength: f32,
    pub mirror_x: bool,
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
            at: None,
            radius: None,
            strength: 1.0,
            mirror_x: false,
        }
    }
}

fn brush_weight(p: Vec3, center: Vec3, rad: Vec3, mirror_x: bool, strength: f32) -> f32 {
    let eval_d = |c: Vec3| -> f64 {
        let dx = (p.x - c.x) / rad.x;
        let dy = (p.y - c.y) / rad.y;
        let dz = (p.z - c.z) / rad.z;
        (dx * dx + dy * dy + dz * dz).sqrt()
    };
    let d = if mirror_x && center.x.abs() > 1e-9 {
        let mirrored = Vec3::new(-center.x, center.y, center.z);
        eval_d(center).min(eval_d(mirrored))
    } else {
        eval_d(center)
    };
    if d >= 1.0 {
        return 0.0;
    }
    let t = (1.0 - d * d) as f32;
    (t * t * strength).clamp(0.0, 1.0)
}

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
    if !params.strength.is_finite() || !(0.0..=1.0).contains(&params.strength) {
        return Err(format!("vcolor: strength must be in [0, 1] (got {})", params.strength));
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

    let brush_rad = if params.at.is_some() {
        let raw = params.radius.unwrap_or_else(|| {
            let r = (bb.size().len() * 0.15).max(1e-4);
            Vec3::new(r, r, r)
        });
        if !raw.x.is_finite()
            || !raw.y.is_finite()
            || !raw.z.is_finite()
            || raw.x <= 1e-9
            || raw.y <= 1e-9
            || raw.z <= 1e-9
        {
            return Err("vcolor: radius components must be finite and > 0".into());
        }
        Some(raw)
    } else {
        None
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

            if let (Some(center), Some(rad)) = (params.at, brush_rad) {
                let w = brush_weight(p, center, rad, params.mirror_x, params.strength);
                let base = if has_prev {
                    prev_colors[ci]
                } else {
                    [1.0, 1.0, 1.0, 1.0]
                };
                if params.multiply {
                    for k in 0..4 {
                        let target = base[k] * rgba[k];
                        rgba[k] = base[k] + (target - base[k]) * w;
                    }
                } else {
                    for k in 0..4 {
                        rgba[k] = base[k] + (rgba[k] - base[k]) * w;
                    }
                }
            } else if params.multiply && has_prev {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localized_vcolor_airbrush_and_mirror_x_blends_smoothly() {
        let base = crate::core::primitives::make_sphere(1.0, 16, 12, 1);
        let painted = op_vcolor(
            &base,
            &VColorParams {
                color: Some([1.0, 1.0, 1.0, 1.0]),
                ..Default::default()
            },
        )
        .expect("base vcolor should succeed");
        let blushed = op_vcolor(
            &painted,
            &VColorParams {
                color: Some([0.8, 0.2, 0.2, 1.0]),
                at: Some(Vec3::new(0.8, 0.0, 0.0)),
                radius: Some(Vec3::new(0.5, 0.5, 0.5)),
                strength: 0.5,
                mirror_x: true,
                ..Default::default()
            },
        )
        .expect("localized mirror_x vcolor should succeed");

        let mut left_tinted = false;
        let mut right_tinted = false;
        let mut top_untouched = false;
        for f in &blushed.faces {
            for (&vi, &col) in f.verts.iter().zip(&f.colors) {
                let p = blushed.verts[vi];
                if p.x > 0.85 && p.y.abs() < 0.25 && p.z.abs() < 0.25 && col[1] < 0.85 {
                    right_tinted = true;
                }
                if p.x < -0.85 && p.y.abs() < 0.25 && p.z.abs() < 0.25 && col[1] < 0.85 {
                    left_tinted = true;
                }
                if p.z > 0.9 && (col[1] - 1.0).abs() < 1e-4 {
                    top_untouched = true;
                }
            }
        }
        assert!(right_tinted && left_tinted && top_untouched);
    }
}

