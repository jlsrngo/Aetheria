use super::*;

fn fast_sculpt_stroke_in_place(
    cur: &mut PolyMesh,
    mode: SculptMode,
    centers: &[Vec3],
    radius: f64,
    strength: f64,
    dir: Vec3,
    params: &SculptParams<'_>,
) -> Result<(), String> {
    if cur.faces.is_empty() || cur.verts.is_empty() {
        return Err("sculpt: empty mesh".into());
    }
    if !strength.is_finite() {
        return Err(format!("sculpt: strength must be finite (got {strength})"));
    }
    let crease_pinch = match params.crease_pinch_factor {
        pf if pf.is_nan() => {
            return Err("[CHECK] sculpt crease_pinch_factor must be finite".into());
        }
        pf if !(0.0..=1.0).contains(&pf) => {
            return Err(format!(
                "[CHECK] sculpt crease_pinch_factor {pf} must be within 0..=1 (0 selects the Blender default 0.5)"
            ));
        }
        pf if pf == 0.0 => 0.5,
        pf => pf,
    };
    validate_sculpt_mode_inputs(cur.verts.len(), mode, params)?;

    let eff_strength = if params.direction < 0.0 { -strength } else { strength };
    let query_radius = if mode == SculptMode::SnakeHook {
        radius * 1.5
    } else {
        radius
    };
    let falloff = params.falloff;
    let nv = cur.verts.len();

    let mut cmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut cmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for &c in centers {
        cmin.x = cmin.x.min(c.x);
        cmin.y = cmin.y.min(c.y);
        cmin.z = cmin.z.min(c.z);
        cmax.x = cmax.x.max(c.x);
        cmax.y = cmax.y.max(c.y);
        cmax.z = cmax.z.max(c.z);
    }
    let pad = query_radius * 1.05;
    let min_x = cmin.x - pad;
    let min_y = cmin.y - pad;
    let min_z = cmin.z - pad;
    let max_x = cmax.x + pad;
    let max_y = cmax.y + pad;
    let max_z = cmax.z + pad;

    let mut local_id = vec![u32::MAX; nv];
    let mut cand_verts: Vec<usize> = Vec::new();
    for (vi, &p) in cur.verts.iter().enumerate() {
        if p.x >= min_x
            && p.x <= max_x
            && p.y >= min_y
            && p.y <= max_y
            && p.z >= min_z
            && p.z <= max_z
        {
            local_id[vi] = cand_verts.len() as u32;
            cand_verts.push(vi);
        }
    }
    if cand_verts.is_empty() {
        return Ok(());
    }

    let ncand = cand_verts.len();
    let need_adj = mode == SculptMode::Smooth
        || (params.autosmooth.is_finite() && params.autosmooth > 0.0);
    let mut local_faces: Vec<usize> = Vec::new();
    let mut local_vert_faces: Vec<Vec<usize>> = vec![Vec::new(); ncand];
    let mut local_adj: Vec<Vec<usize>> = if need_adj {
        vec![Vec::new(); ncand]
    } else {
        Vec::new()
    };

    for (fi, face) in cur.faces.iter().enumerate() {
        let mut touches = false;
        for &vi in &face.verts {
            if vi < nv && local_id[vi] != u32::MAX {
                touches = true;
                break;
            }
        }
        if !touches {
            continue;
        }
        let lfi = local_faces.len();
        local_faces.push(fi);
        let m = face.verts.len();
        for (k, &vi) in face.verts.iter().enumerate() {
            if vi < nv {
                let lid = local_id[vi];
                if lid != u32::MAX {
                    let lvi = lid as usize;
                    local_vert_faces[lvi].push(lfi);
                    if need_adj && m >= 2 {
                        let next_v = face.verts[(k + 1) % m];
                        let prev_v = face.verts[(k + m - 1) % m];
                        if next_v < nv {
                            local_adj[lvi].push(next_v);
                        }
                        if prev_v < nv {
                            local_adj[lvi].push(prev_v);
                        }
                    }
                }
            }
        }
    }
    if need_adj {
        for adj in &mut local_adj {
            adj.sort_unstable();
            adj.dedup();
        }
    }

    let mut face_wn: Vec<Vec3> = Vec::with_capacity(local_faces.len());
    for &fi in &local_faces {
        face_wn.push(cur.face_normal(fi) * cur.face_area(fi).max(1e-12));
    }
    let mut local_normals: Vec<Vec3> = vec![Vec3::ZERO; ncand];
    for lvi in 0..ncand {
        let mut acc = Vec3::ZERO;
        for &lfi in &local_vert_faces[lvi] {
            acc = acc + face_wn[lfi];
        }
        local_normals[lvi] = acc.normalized();
    }

    let use_rest = matches!(mode, SculptMode::Layer | SculptMode::Clay | SculptMode::Rake);
    let local_rest_pos: Vec<Vec3> = if use_rest {
        if let Some(rv) = params.rest_verts {
            cand_verts.iter().map(|&vi| rv[vi]).collect()
        } else {
            cand_verts.iter().map(|&vi| cur.verts[vi]).collect()
        }
    } else {
        Vec::new()
    };
    let local_rest_nrm: Vec<Vec3> = if use_rest {
        if let Some(rn) = params.rest_normals {
            cand_verts.iter().map(|&vi| rn[vi]).collect()
        } else {
            local_normals.clone()
        }
    } else {
        Vec::new()
    };

    let cell = query_radius.max(1e-5);
    let inv_cell = 1.0 / cell;
    let cell_key = |p: Vec3| -> (i32, i32, i32) {
        (
            (p.x * inv_cell).floor() as i32,
            (p.y * inv_cell).floor() as i32,
            (p.z * inv_cell).floor() as i32,
        )
    };
    let mut grid: std::collections::HashMap<(i32, i32, i32), Vec<usize>> =
        std::collections::HashMap::with_capacity(ncand / 4 + 16);
    let mut vert_cell: Vec<(i32, i32, i32)> = Vec::with_capacity(ncand);
    for (lvi, &vi) in cand_verts.iter().enumerate() {
        let key = cell_key(cur.verts[vi]);
        vert_cell.push(key);
        grid.entry(key).or_default().push(lvi);
    }

    let mut affected: Vec<usize> = Vec::new();
    let mut face_dirty_stamp: Vec<u32> = vec![0; local_faces.len()];
    let mut vert_dirty_stamp: Vec<u32> = vec![0; ncand];
    let mut dirty_lverts: Vec<usize> = Vec::new();
    let mut stamp: u32 = 0;

    let mut orig_buf: Vec<Vec3> = if need_adj { vec![Vec3::ZERO; ncand] } else { Vec::new() };
    let mut mid_buf: Vec<Vec3> = if mode == SculptMode::Smooth { vec![Vec3::ZERO; ncand] } else { Vec::new() };
    let mut in_aff_stamp: Vec<u32> = if need_adj { vec![0; ncand] } else { Vec::new() };
    let mut aff_stamp: u32 = 0;

    let ts = if params.taper_start.is_finite() {
        params.taper_start.clamp(0.0, 0.95)
    } else {
        0.0
    };
    let te = if params.taper_end.is_finite() {
        params.taper_end.clamp(0.0, 0.95)
    } else {
        0.0
    };
    let has_taper = (ts > 1e-4 || te > 1e-4) && centers.len() > 1;
    let n_centers = centers.len();
    let has_gravity = params.gravity.is_finite() && params.gravity != 0.0;
    let gravity_dir = if has_gravity {
        params
            .gravity_dir
            .filter(|g| g.len_sq() > 1e-12)
            .map(|g| g.normalized())
            .unwrap_or(Vec3::new(0.0, 0.0, -1.0))
    } else {
        Vec3::ZERO
    };
    let has_autosmooth = params.autosmooth.is_finite() && params.autosmooth > 0.0;
    let s_auto = params.autosmooth.clamp(0.0, 1.0);

    for (dab_idx, &center) in centers.iter().enumerate() {
        let pressure = if has_taper {
            let u = (dab_idx as f64) / ((n_centers - 1) as f64);
            let ps = if ts > 1e-4 && u < ts {
                let x = (u / ts).clamp(0.0, 1.0);
                x * x * (3.0 - 2.0 * x)
            } else {
                1.0
            };
            let pe = if te > 1e-4 && (1.0 - u) < te {
                let x = ((1.0 - u) / te).clamp(0.0, 1.0);
                x * x * (3.0 - 2.0 * x)
            } else {
                1.0
            };
            ps.min(pe)
        } else {
            1.0
        };
        if has_taper && pressure <= 1e-4 {
            continue;
        }
        let dab_radius = if has_taper {
            radius * (0.40 + 0.60 * pressure)
        } else {
            radius
        };
        let dab_query_r = if mode == SculptMode::SnakeHook {
            dab_radius * 1.5
        } else {
            dab_radius
        };
        let dab_strength = if has_taper {
            eff_strength * pressure
        } else {
            eff_strength
        };
        let dab_q_r_sq = dab_query_r * dab_query_r;

        affected.clear();
        let (cx, cy, cz) = cell_key(center);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(bucket) = grid.get(&(cx + dx, cy + dy, cz + dz)) {
                        for &lvi in bucket {
                            let vi = cand_verts[lvi];
                            if (cur.verts[vi] - center).len_sq() < dab_q_r_sq {
                                affected.push(lvi);
                            }
                        }
                    }
                }
            }
        }
        if affected.is_empty() {
            continue;
        }
        let pre_dab_pos: Vec<Vec3> = if has_gravity || has_autosmooth {
            affected.iter().map(|&lvi| cur.verts[cand_verts[lvi]]).collect()
        } else {
            Vec::new()
        };

        match mode {
            SculptMode::Inflate => {
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate(d, dab_radius);
                        cur.verts[vi] = v + local_normals[lvi] * (dab_strength * w);
                    }
                }
            }
            SculptMode::Grab => {
                let delta = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                        cur.verts[vi] = v + delta * (dab_strength * w);
                    }
                }
            }
            SculptMode::Pinch => {
                let s = dab_strength.clamp(-0.95, 0.95);
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate(d, dab_radius);
                        cur.verts[vi] = v + (center - v) * (s * w);
                    }
                }
            }
            SculptMode::Flatten => {
                let plane_n = if dir.len_sq() > 1e-12 {
                    dir.normalized()
                } else {
                    let mut sum = Vec3::ZERO;
                    for &lvi in &affected {
                        let v = cur.verts[cand_verts[lvi]];
                        let d = (v - center).len();
                        if d < dab_radius {
                            sum = sum + local_normals[lvi] * falloff.evaluate_hardness(d, dab_radius, params.hardness);
                        }
                    }
                    if sum.len_sq() > 1e-12 { sum.normalized() } else { Vec3::Z }
                };
                let s = dab_strength.clamp(-1.0, 1.0);
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                        let signed = (v - center).dot(plane_n);
                        if plane_within_bounds(signed, params) {
                            cur.verts[vi] = v - plane_n * (signed * s * w);
                        }
                    }
                }
            }
            SculptMode::Crease => {
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                        let pinch = (center - v) * (crease_pinch * dab_strength.abs().min(0.85) * w);
                        let indent = local_normals[lvi] * (-dab_strength * w);
                        cur.verts[vi] = v + pinch + indent;
                    }
                }
            }
            SculptMode::Draw => {
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                        cur.verts[vi] = v + local_normals[lvi] * (dab_strength * w);
                    }
                }
            }
            SculptMode::DrawSharp => {
                let s = dab_strength.clamp(-0.95, 0.95);
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                        let pinch = (center - v) * (0.35 * s * w);
                        cur.verts[vi] = v + local_normals[lvi] * (s * w) + pinch;
                    }
                }
            }
            SculptMode::Clay => {
                let cap = dab_strength.abs() * 1.5;
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate(d, dab_radius);
                        let inc = dab_strength * w * w;
                        let n_use = local_rest_nrm[lvi];
                        let rv = local_rest_pos[lvi];
                        let cur_h = (v - rv).dot(n_use);
                        let target = if dab_strength >= 0.0 {
                            (cur_h + inc).min(cap)
                        } else {
                            (cur_h + inc).max(-cap)
                        };
                        cur.verts[vi] = rv + n_use * target;
                    }
                }
            }
            SculptMode::ClayStrips => {
                let mut sum_n = Vec3::ZERO;
                for &lvi in &affected {
                    let v = cur.verts[cand_verts[lvi]];
                    let d = (v - center).len();
                    if d < dab_radius {
                        sum_n = sum_n + local_normals[lvi] * falloff.evaluate(d, dab_radius);
                    }
                }
                let plane_n = if sum_n.len_sq() > 1e-12 { sum_n.normalized() } else { Vec3::Z };
                let target_h = dab_strength;
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate(d, dab_radius);
                        let cur_h = (v - center).dot(plane_n);
                        let delta = (target_h - cur_h) * (0.65 * w);
                        cur.verts[vi] = v + plane_n * delta;
                    }
                }
            }
            SculptMode::Layer => {
                let max_h = dab_strength.abs();
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let rv = local_rest_pos[lvi];
                    let d = (rv - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate(d, dab_radius);
                        let target_h = (dab_strength * w).clamp(-max_h, max_h);
                        let n_use = local_rest_nrm[lvi];
                        let cur_h = (v - rv).dot(n_use);
                        let next_h = if dab_strength >= 0.0 {
                            cur_h.max(target_h)
                        } else {
                            cur_h.min(target_h)
                        };
                        cur.verts[vi] = rv + n_use * next_h;
                    }
                }
            }
            SculptMode::Rake => {
                let t_raw = if n_centers == 1 {
                    if dir.len_sq() > 1e-12 { dir } else { Vec3::X }
                } else if dab_idx == 0 {
                    centers[1] - centers[0]
                } else if dab_idx + 1 == n_centers {
                    centers[n_centers - 1] - centers[n_centers - 2]
                } else {
                    centers[dab_idx + 1] - centers[dab_idx - 1]
                };
                let t_hint = if t_raw.len_sq() > 1e-12 {
                    t_raw.normalized()
                } else {
                    Vec3::X
                };
                let teeth = if params.rake_teeth >= 2 {
                    params.rake_teeth.min(16) as f64
                } else {
                    5.0
                };
                let tooth_span = radius * (0.62 + 0.38 * pressure);
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let rv = local_rest_pos[lvi];
                    let d = (rv - center).len();
                    if d < dab_radius {
                        let rn = local_rest_nrm[lvi];
                        let t_proj = t_hint - rn * t_hint.dot(rn);
                        let t_dir = if t_proj.len_sq() > 1e-12 {
                            t_proj.normalized()
                        } else {
                            orthogonal_tangent(rn, Vec3::Z)
                        };
                        let b_dir = t_dir.cross(rn).normalized();
                        let lat = (rv - center).dot(b_dir) / tooth_span.max(1e-6);
                        let cw = (std::f64::consts::PI * teeth * lat).cos();
                        let groove = if cw < 0.0 {
                            -0.84 * (-cw).powf(0.74)
                        } else {
                            0.30 * cw.powf(0.84)
                        };
                        let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                        let target_h = dab_strength * w * groove;
                        let cur_h = (v - rv).dot(rn);
                        let next_h = if target_h < 0.0 {
                            cur_h.min(target_h)
                        } else {
                            cur_h.max(target_h)
                        };
                        cur.verts[vi] = rv + rn * next_h;
                    }
                }
            }
            SculptMode::Fill => {
                let mut sum_n = Vec3::ZERO;
                for &lvi in &affected {
                    let v = cur.verts[cand_verts[lvi]];
                    let d = (v - center).len();
                    if d < dab_radius {
                        sum_n = sum_n + local_normals[lvi] * falloff.evaluate(d, dab_radius);
                    }
                }
                let plane_n = if sum_n.len_sq() > 1e-12 { sum_n.normalized() } else { Vec3::Z };
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                        let cur_h = (v - center).dot(plane_n);
                        let delta = dab_strength - cur_h;
                        if delta > 0.0 && plane_within_bounds(cur_h, params) {
                            cur.verts[vi] = v + plane_n * (delta * 0.65 * w);
                        }
                    }
                }
            }
            SculptMode::MultiplaneScrape => {
                let mut sum_n = Vec3::ZERO;
                for &lvi in &affected {
                    let v = cur.verts[cand_verts[lvi]];
                    let d = (v - center).len();
                    if d < dab_radius {
                        sum_n = sum_n + local_normals[lvi] * falloff.evaluate(d, dab_radius);
                    }
                }
                let base_n = if sum_n.len_sq() > 1e-12 { sum_n.normalized() } else { Vec3::Z };
                let axis = if dir.len_sq() > 1e-12 {
                    orthogonal_tangent(base_n, dir)
                } else {
                    orthogonal_tangent(base_n, Vec3::Z)
                };
                let side_dir = base_n.cross(axis).normalized();
                let s = dab_strength.abs().clamp(0.0, 1.0);
                let tilt = if params.scrape_angle_deg > 0.0 {
                    params.scrape_angle_deg.clamp(1.0, 85.0).to_radians().sin()
                } else {
                    0.45
                };
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate(d, dab_radius);
                        let rel = v - center;
                        let side = rel.dot(side_dir);
                        let plane_n = (base_n + side_dir * (tilt * side.signum())).normalized();
                        let signed = rel.dot(plane_n);
                        if signed > 0.0 {
                            cur.verts[vi] = v - plane_n * (signed * s * w);
                        }
                    }
                }
            }
            SculptMode::SnakeHook => {
                let delta = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
                let eff_radius = dab_radius * 1.5;
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < eff_radius {
                        let w = falloff.evaluate_hardness(d, eff_radius, params.hardness);
                        cur.verts[vi] = v + delta * (dab_strength * w);
                    }
                }
            }
            SculptMode::Nudge => {
                let stroke = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                        let tangential = stroke - local_normals[lvi] * stroke.dot(local_normals[lvi]);
                        cur.verts[vi] = v + tangential * (dab_strength * w);
                    }
                }
            }
            SculptMode::Rotate => {
                let axis = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
                let max_angle = dab_strength.clamp(-1.5, 1.5);
                for &lvi in &affected {
                    let vi = cand_verts[lvi];
                    let v = cur.verts[vi];
                    let d = (v - center).len();
                    if d < dab_radius {
                        let w = falloff.evaluate(d, dab_radius);
                        let angle = max_angle * w;
                        let rel = v - center;
                        let (s, c) = angle.sin_cos();
                        cur.verts[vi] =
                            center + rel * c + axis.cross(rel) * s + axis * (rel.dot(axis) * (1.0 - c));
                    }
                }
            }
            SculptMode::Smooth => {
                if dab_strength < 0.0 {
                    aff_stamp = aff_stamp.wrapping_add(1);
                    for &lvi in &affected {
                        in_aff_stamp[lvi] = aff_stamp;
                        orig_buf[lvi] = cur.verts[cand_verts[lvi]];
                    }
                    let s = (-dab_strength).clamp(0.0, 1.0);
                    for &lvi in &affected {
                        if local_adj[lvi].is_empty() {
                            continue;
                        }
                        let orig_p = orig_buf[lvi];
                        let d = (orig_p - center).len();
                        if d >= dab_radius {
                            continue;
                        }
                        let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                        let mut avg = Vec3::ZERO;
                        for &ni in &local_adj[lvi] {
                            let nlid = local_id[ni];
                            let np = if nlid != u32::MAX && in_aff_stamp[nlid as usize] == aff_stamp {
                                orig_buf[nlid as usize]
                            } else {
                                cur.verts[ni]
                            };
                            avg = avg + np;
                        }
                        avg = avg * (1.0 / local_adj[lvi].len() as f64);
                        cur.verts[cand_verts[lvi]] = orig_p + (orig_p - avg) * (s * w);
                    }
                } else {
                    let s = dab_strength.clamp(0.0, 1.0);
                    let count = (s * 4.0) as usize;
                    let last = 4.0 * (s - count as f64 / 4.0);
                    let mut factors: Vec<f64> = vec![1.0; count];
                    factors.push(last);
                    for f in factors {
                        if f <= 0.0 {
                            continue;
                        }
                        aff_stamp = aff_stamp.wrapping_add(1);
                        for &lvi in &affected {
                            in_aff_stamp[lvi] = aff_stamp;
                            orig_buf[lvi] = cur.verts[cand_verts[lvi]];
                        }
                        for &lvi in &affected {
                            if local_adj[lvi].is_empty() {
                                mid_buf[lvi] = orig_buf[lvi];
                                continue;
                            }
                            let mut avg = Vec3::ZERO;
                            for &ni in &local_adj[lvi] {
                                let nlid = local_id[ni];
                                let np = if nlid != u32::MAX && in_aff_stamp[nlid as usize] == aff_stamp {
                                    orig_buf[nlid as usize]
                                } else {
                                    cur.verts[ni]
                                };
                                avg = avg + np;
                            }
                            avg = avg * (1.0 / local_adj[lvi].len() as f64);
                            mid_buf[lvi] = orig_buf[lvi] + (avg - orig_buf[lvi]) * 0.5;
                        }
                        for &lvi in &affected {
                            if local_adj[lvi].is_empty() {
                                continue;
                            }
                            let d = (orig_buf[lvi] - center).len();
                            let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                            let mut avg = Vec3::ZERO;
                            for &ni in &local_adj[lvi] {
                                let nlid = local_id[ni];
                                let np = if nlid != u32::MAX && in_aff_stamp[nlid as usize] == aff_stamp {
                                    mid_buf[nlid as usize]
                                } else {
                                    cur.verts[ni]
                                };
                                avg = avg + np;
                            }
                            avg = avg * (1.0 / local_adj[lvi].len() as f64);
                            let taubin = mid_buf[lvi] + (avg - mid_buf[lvi]) * (-0.53);
                            cur.verts[cand_verts[lvi]] = orig_buf[lvi] + (taubin - orig_buf[lvi]) * (w * f);
                        }
                    }
                }
            }
            _ => {}
        }

        if has_gravity {
            for (idx, &lvi) in affected.iter().enumerate() {
                let d = (pre_dab_pos[idx] - center).len();
                if d < dab_radius {
                    let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                    let vi = cand_verts[lvi];
                    cur.verts[vi] = cur.verts[vi] + gravity_dir * (params.gravity * w);
                }
            }
        }
        if has_autosmooth {
            aff_stamp = aff_stamp.wrapping_add(1);
            for &lvi in &affected {
                in_aff_stamp[lvi] = aff_stamp;
                orig_buf[lvi] = cur.verts[cand_verts[lvi]];
            }
            for (idx, &lvi) in affected.iter().enumerate() {
                if local_adj[lvi].is_empty() {
                    continue;
                }
                let d = (pre_dab_pos[idx] - center).len();
                if d < dab_radius {
                    let w = falloff.evaluate_hardness(d, dab_radius, params.hardness);
                    let mut avg = Vec3::ZERO;
                    for &ni in &local_adj[lvi] {
                        let nlid = local_id[ni];
                        let np = if nlid != u32::MAX && in_aff_stamp[nlid as usize] == aff_stamp {
                            orig_buf[nlid as usize]
                        } else {
                            cur.verts[ni]
                        };
                        avg = avg + np;
                    }
                    avg = avg * (1.0 / local_adj[lvi].len() as f64);
                    let snap_p = orig_buf[lvi];
                    cur.verts[cand_verts[lvi]] = snap_p + (avg - snap_p) * (s_auto * w);
                }
            }
        }

        stamp = stamp.wrapping_add(1);
        dirty_lverts.clear();
        for &lvi in &affected {
            let vi = cand_verts[lvi];
            let new_key = cell_key(cur.verts[vi]);
            let old_key = vert_cell[lvi];
            if new_key != old_key {
                if let Some(bucket) = grid.get_mut(&old_key) {
                    if let Some(pos) = bucket.iter().position(|&x| x == lvi) {
                        bucket.swap_remove(pos);
                    }
                }
                grid.entry(new_key).or_default().push(lvi);
                vert_cell[lvi] = new_key;
            }
            for &lfi in &local_vert_faces[lvi] {
                if face_dirty_stamp[lfi] != stamp {
                    face_dirty_stamp[lfi] = stamp;
                    let fi = local_faces[lfi];
                    face_wn[lfi] = cur.face_normal(fi) * cur.face_area(fi).max(1e-12);
                    for &vj in &cur.faces[fi].verts {
                        if vj < nv {
                            let lid = local_id[vj];
                            if lid != u32::MAX {
                                let lvj = lid as usize;
                                if vert_dirty_stamp[lvj] != stamp {
                                    vert_dirty_stamp[lvj] = stamp;
                                    dirty_lverts.push(lvj);
                                }
                            }
                        }
                    }
                }
            }
        }
        for &lvj in &dirty_lverts {
            let mut acc = Vec3::ZERO;
            for &lfi in &local_vert_faces[lvj] {
                acc = acc + face_wn[lfi];
            }
            local_normals[lvj] = acc.normalized();
        }
    }

    Ok(())
}

pub fn deform_sculpt_stroke(
    mesh: &PolyMesh,
    mode: SculptMode,
    path: &[Vec3],
    radius: f64,
    strength: f64,
    dir: Vec3,
    subdivs: usize,
    params: SculptParams<'_>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if path.is_empty() {
        return Err("[CHECK] sculpt stroke path must not be empty".into());
    }
    if path.iter().any(|p| !p.is_finite()) {
        return Err("[CHECK] sculpt stroke path points must be finite".into());
    }
    if !radius.is_finite() || radius <= 1e-6 {
        return Err(format!(
            "sculpt: radius must be finite and > 0 (got {radius})"
        ));
    }
    let spacing = radius * 0.25;
    let mut centers: Vec<Vec3> = vec![path[0]];
    let mut carry = 0.0f64;
    for seg in path.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let len = (b - a).len();
        if len < 1e-15 {
            continue;
        }
        let dirv = (b - a) / len;
        let mut d = spacing - carry;
        while d < len {
            centers.push(a + (b - a) * (d / len));
            d += spacing;
        }
        carry = len - (d - spacing);
        let _ = dirv;
    }
    if let Some(&last) = path.last() {
        if centers.last() != Some(&last) {
            centers.push(last);
        }
    }
    if centers.len() > 512 {
        return Err("[CHECK] sculpt stroke exceeds 512 dabs; increase radius or shorten path".into());
    }
    let mut cur = if subdivs > 0 {
        crate::ops::subsurf_catmull_clark(mesh, subdivs, op_id)
    } else {
        mesh.clone()
    };

    let flags = &params.automask_flags;
    let has_automask = params.mask.is_some()
        || (cur.sculpt_mask.len() == cur.verts.len() && !cur.verts.is_empty())
        || params.restrict_seed.is_some()
        || params.cavity_automask > 0.0
        || params.topology_automask
        || params.frontface_only
        || flags.topology
        || flags.face_sets
        || flags.boundary_edges
        || flags.boundary_face_sets
        || flags.cavity
        || flags.view_normal
        || flags.view_occlusion
        || flags.start_normal
        || flags.area_normal
        || (params.view_normal.is_some() && params.view_normal_automask > 0.0);
    let fast_mode = matches!(
        mode,
        SculptMode::Inflate
            | SculptMode::Grab
            | SculptMode::Pinch
            | SculptMode::Flatten
            | SculptMode::Crease
            | SculptMode::Smooth
            | SculptMode::ClayStrips
            | SculptMode::Layer
            | SculptMode::MultiplaneScrape
            | SculptMode::SnakeHook
            | SculptMode::Fill
            | SculptMode::Draw
            | SculptMode::DrawSharp
            | SculptMode::Nudge
            | SculptMode::Rotate
            | SculptMode::Clay
            | SculptMode::Rake
    );
    if fast_mode
        && !params.symmetry.iter().any(|&b| b)
        && !has_automask
        && params.cavity_automask.is_finite()
        && params.view_normal_automask.is_finite()
        && params.rest_verts.is_none_or(|rv| rv.len() == cur.verts.len())
        && params.rest_normals.is_none_or(|rn| rn.len() == cur.verts.len())
    {
        fast_sculpt_stroke_in_place(&mut cur, mode, &centers, radius, strength, dir, &params)?;
        return Ok(cur);
    }

    let is_cloth = matches!(mode, SculptMode::Cloth | SculptMode::ClothFold);
    let mut cloth_edges = if is_cloth {
        collect_cloth_rest_edges(&cur)
    } else {
        Vec::new()
    };
    let mut cloth_vel = if is_cloth {
        vec![Vec3::ZERO; cur.verts.len()]
    } else {
        Vec::new()
    };
    let rest_pos = if params.rest_verts.is_none() && matches!(mode, SculptMode::Layer | SculptMode::Clay) {
        Some(cur.verts.clone())
    } else {
        None
    };
    let rest_nrm = if params.rest_normals.is_none() && matches!(mode, SculptMode::Layer | SculptMode::Clay) {
        Some(compute_area_weighted_vertex_normals(&cur))
    } else {
        None
    };
    let mut stroke_params = params;
    if let Some(ref rv) = rest_pos {
        stroke_params.rest_verts = Some(rv.as_slice());
    }
    if let Some(ref rn) = rest_nrm {
        stroke_params.rest_normals = Some(rn.as_slice());
    }
    for c in centers {
        let mut dab_params = stroke_params;
        if dab_params.mask.is_some_and(|m| m.len() != cur.verts.len()) {
            dab_params.mask = None;
        }
        if dab_params.rest_verts.is_some_and(|r| r.len() != cur.verts.len()) {
            dab_params.rest_verts = None;
        }
        if dab_params.rest_normals.is_some_and(|r| r.len() != cur.verts.len()) {
            dab_params.rest_normals = None;
        }
        if is_cloth {
            validate_sculpt_mode_inputs(cur.verts.len(), mode, &dab_params)?;
            let normals = compute_area_weighted_vertex_normals(&cur);
            let q_r = if dab_params.cloth_deform == SculptClothDeform::SnakeHook {
                radius * 1.5
            } else {
                radius
            };
            let affected = sculpt_affected_indices(&cur.verts, c, q_r);
            let mut in_aff = vec![false; cur.verts.len()];
            for &i in &affected {
                in_aff[i] = true;
            }
            let deform_kind = resolve_cloth_deform(mode, dab_params.cloth_deform);
            if cloth_vel.len() != cur.verts.len() {
                cloth_vel = vec![Vec3::ZERO; cur.verts.len()];
                cloth_edges = collect_cloth_rest_edges(&cur);
            }
            let solved = cloth_deform_solve_stateful(
                &cur,
                &normals,
                &in_aff,
                c,
                radius,
                strength,
                dir,
                dab_params.falloff,
                deform_kind,
                dab_params.cloth_sim_steps,
                dab_params.cloth_damping,
                dab_params.cloth_pin_boundary,
                &cloth_edges,
                Some(&mut cloth_vel),
            );
            let active_mask = dab_params.mask.or_else(|| {
                (cur.sculpt_mask.len() == cur.verts.len()).then_some(cur.sculpt_mask.as_slice())
            });
            if let Some(mask) = active_mask {
                for i in 0..cur.verts.len() {
                    let w = 1.0 - (mask[i] as f64).clamp(0.0, 1.0);
                    cur.verts[i] = cur.verts[i] + (solved[i] - cur.verts[i]) * w;
                }
            } else {
                cur.verts = solved;
            }
        } else {
            cur = deform_sculpt_ex(&cur, mode, c, radius, strength, dir, 0, dab_params, op_id)?;
        }
    }
    Ok(cur)
}

