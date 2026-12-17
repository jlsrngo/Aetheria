//! Sector-based general polyhedral chamfer for arbitrary selected edges.
use super::super::*;
use super::entry::{BevelMiter, BevelOptions};

/// Sector-based general polyhedral chamfer for arbitrary selected edges.
///
/// Around each vertex touched by `>= 2` selected edges, the cyclic fan of incident faces is
/// partitioned into contiguous sectors separated by selected edges. Faces sharing an *unselected*
/// edge stay welded on the same offset vertex (so triangulated flat caps never crack or self-intersect),
/// while each selected edge receives a clean bevel strip and `>= 3`-selected-edge corners receive
/// a topologically ordered corner polygon.
/// Superellipse bevel profile samples `(s, c)` with `s^r + c^r = 1` in the
/// first quadrant, arc-length equalized (Blender `calculate_profile` spacing,
/// kernel parity K2). `segments == 1` degenerates to the chamfer endpoints.
pub(crate) fn bevel_profile_samples(segments: usize, super_r: f64) -> Vec<(f64, f64)> {
    if segments <= 1 {
        return vec![(1.0, 0.0), (0.0, 1.0)];
    }
    let r = super_r.clamp(0.05, 1e4);
    let exp = 2.0 / r;
    let n = 128usize;
    let mut dense: Vec<(f64, f64)> = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let th = (i as f64 / n as f64) * std::f64::consts::FRAC_PI_2;
        dense.push((th.cos().abs().powf(exp), th.sin().abs().powf(exp)));
    }
    let mut cum = vec![0.0f64; dense.len()];
    for i in 1..dense.len() {
        let d = (dense[i].0 - dense[i - 1].0).powi(2) + (dense[i].1 - dense[i - 1].1).powi(2);
        cum[i] = cum[i - 1] + d.sqrt();
    }
    let total = *cum.last().unwrap_or(&0.0);
    let mut out_v: Vec<(f64, f64)> = Vec::with_capacity(segments + 1);
    for j in 0..=segments {
        let target = total * j as f64 / segments as f64;
        let seg = cum.partition_point(|&c| c < target).clamp(1, dense.len() - 1);
        let t0 = cum[seg - 1];
        let t1 = cum[seg];
        let f = if t1 > t0 {
            ((target - t0) / (t1 - t0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        out_v.push((
            dense[seg - 1].0 + (dense[seg].0 - dense[seg - 1].0) * f,
            dense[seg - 1].1 + (dense[seg].1 - dense[seg - 1].1) * f,
        ));
    }
    // Pin exact endpoints.
    out_v[0] = (1.0, 0.0);
    if let Some(last) = out_v.last_mut() {
        *last = (0.0, 1.0);
    }
    out_v
}

/// Custom bevel profile curve (Blender `CurveProfile`, kernel parity
/// K2): `curve` is a polyline of `(s, c)` profile coordinates (s along
/// the first face direction, c along the second); endpoints are pinned
/// to `(1, 0)` / `(0, 1)` like the superellipse samples and the polyline
/// is arc-length resampled to `segments + 1` samples.
pub(crate) fn bevel_profile_samples_curve(
    curve: &[[f64; 2]],
    segments: usize,
) -> Result<Vec<(f64, f64)>, String> {
    if curve.len() < 2 {
        return Err("[CHECK] bevel profile curve needs at least 2 points".into());
    }
    for p in curve {
        if !p[0].is_finite() || !p[1].is_finite() {
            return Err("[CHECK] bevel profile curve points must be finite".into());
        }
    }
    if segments <= 1 {
        return Ok(vec![(1.0, 0.0), (0.0, 1.0)]);
    }
    let mut pts: Vec<(f64, f64)> = curve.iter().map(|p| (p[0].max(0.0), p[1].max(0.0))).collect();
    pts[0] = (1.0, 0.0);
    if let Some(last) = pts.last_mut() {
        *last = (0.0, 1.0);
    }
    let mut cum = vec![0.0f64; pts.len()];
    for i in 1..pts.len() {
        let d = (pts[i].0 - pts[i - 1].0).powi(2) + (pts[i].1 - pts[i - 1].1).powi(2);
        cum[i] = cum[i - 1] + d.sqrt();
    }
    let total = *cum.last().unwrap_or(&0.0);
    if total <= 1e-12 {
        return Err("[CHECK] bevel profile curve has zero length".into());
    }
    let mut out_v: Vec<(f64, f64)> = Vec::with_capacity(segments + 1);
    for j in 0..=segments {
        let target = total * j as f64 / segments as f64;
        let seg = cum.partition_point(|&c| c < target).clamp(1, pts.len() - 1);
        let t0 = cum[seg - 1];
        let t1 = cum[seg];
        let f = if t1 > t0 {
            ((target - t0) / (t1 - t0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        out_v.push((
            pts[seg - 1].0 + (pts[seg].0 - pts[seg - 1].0) * f,
            pts[seg - 1].1 + (pts[seg].1 - pts[seg - 1].1) * f,
        ));
    }
    out_v[0] = (1.0, 0.0);
    if let Some(last) = out_v.last_mut() {
        *last = (0.0, 1.0);
    }
    Ok(out_v)
}

pub(crate) fn bevel_general_polyhedron_ex(
    mesh: &PolyMesh,
    selected_edges: &[(usize, usize)],
    opts: BevelOptions,
    profile_curve: Option<&[[f64; 2]]>,
    edge_weights: Option<&HashMap<(usize, usize), f64>>,
    face_edge_scales: Option<&HashMap<(usize, (usize, usize)), f64>>,
    op_id: u32,
) -> Result<(PolyMesh, Option<f64>), String> {
    let width = opts.width;
    let segments = opts.segments;
    let super_r = opts.super_r;
    // Per-edge / per-(face, edge) width multiplier lookup (missing defaults to 1.0).
    let w_of = |a: usize, b: usize| -> f64 {
        edge_weights
            .and_then(|m| m.get(&edge_key(a, b)))
            .copied()
            .unwrap_or(1.0)
    };
    let side_w_of = |fi: usize, a: usize, b: usize| -> f64 {
        let ek = edge_key(a, b);
        face_edge_scales
            .and_then(|m| m.get(&(fi, ek)))
            .copied()
            .unwrap_or_else(|| w_of(a, b))
    };
    let sel_set: HashSet<(usize, usize)> = selected_edges.iter().copied().collect();
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;

    let mut affected_verts: HashSet<usize> = HashSet::new();
    for &(u, v) in &sel_set {
        affected_verts.insert(u);
        affected_verts.insert(v);
    }

    let face_normals: Vec<Vec3> = (0..mesh.faces.len())
        .map(|fi| mesh.face_normal(fi))
        .collect();

    // Build per-vertex incident face records: (fi, prev_v, next_v)
    let mut v_inc: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); mesh.verts.len()];
    for (fi, f) in mesh.faces.iter().enumerate() {
        let n = f.verts.len();
        for i in 0..n {
            let v = f.verts[i];
            let prev = f.verts[(i + n - 1) % n];
            let next = f.verts[(i + 1) % n];
            v_inc[v].push((fi, prev, next));
        }
    }

    // Track output vertex list for every (fi, orig_v) (1 vertex normally; 2 vertices on cap faces
    // meeting an isolated beveled edge endpoint), plus tentative displacement from orig_v
    // so we can perform a global triangle-flip safety clamp before finalizing coordinates.
    let mut face_corner_map: HashMap<(usize, usize), SmallVec<[usize; 2]>> = HashMap::new();
    let mut out_orig_pos: Vec<Vec3> = Vec::new();
    let mut out_disp: Vec<Vec3> = Vec::new();
    let mut corner_polys: Vec<SmallVec<[usize; 4]>> = Vec::new();
    // Multi-segment corner patches (kernel parity K2): sector order per
    // >= 3-edge junction (for corner fans) and isolated-endpoint fan records
    // (center vert, edge key, junction vert).
    let mut corner_sectors: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut isolated_patches: Vec<(usize, (usize, usize), usize)> = Vec::new();
    let mut min_clamped_w: Option<f64> = None;

    let mut add_out_vert = |orig: Vec3, disp: Vec3| -> usize {
        let idx = out.add_vert(orig + disp);
        out_orig_pos.push(orig);
        out_disp.push(disp);
        idx
    };

    for (vi, (&p, inc)) in mesh.verts.iter().zip(&v_inc).enumerate() {
        if !affected_verts.contains(&vi) {
            let nvi = add_out_vert(p, Vec3::ZERO);
            for &(fi, _, _) in inc {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        if inc.is_empty() {
            continue;
        }

        // Walk the cyclic face fan around `vi` using half-edge pairing (next_v of F_k == prev_v of F_{k+1}).
        let mut by_prev: HashMap<usize, (usize, usize)> = HashMap::with_capacity(inc.len());
        let mut fan_valid = true;
        for &(fi, prev_v, next_v) in inc {
            if by_prev.insert(prev_v, (fi, next_v)).is_some() {
                fan_valid = false;
                break;
            }
        }

        let mut fan: Vec<(usize, usize, usize)> = Vec::with_capacity(inc.len()); // (fi, prev_v, next_v)
        if fan_valid {
            // Incident faces were inserted in face index order.
            let (start_fi, start_prev, start_next) = inc[0];
            let mut cur_fi = start_fi;
            let mut cur_prev = start_prev;
            let mut cur_next = start_next;
            for _ in 0..inc.len() {
                fan.push((cur_fi, cur_prev, cur_next));
                if let Some(&(nfi, nnext)) = by_prev.get(&cur_next) {
                    cur_prev = cur_next;
                    cur_fi = nfi;
                    cur_next = nnext;
                } else {
                    fan_valid = false;
                    break;
                }
            }
            if cur_fi != start_fi || fan.len() != inc.len() {
                fan_valid = false;
            }
        }

        if !fan_valid {
            let nvi = add_out_vert(p, Vec3::ZERO);
            for &(fi, _, _) in inc {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        let d = fan.len();
        let sel_pos: Vec<usize> = (0..d)
            .filter(|&k| sel_set.contains(&edge_key(vi, fan[k].2)))
            .collect();

        if sel_pos.is_empty() {
            let nvi = add_out_vert(p, Vec3::ZERO);
            for &(fi, _, _) in &fan {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        if sel_pos.len() == 1 {
            // Isolated selected edge endpoint (e.g. vertical edges on a boolean union where the
            // cap edges are not selected): split the corner along the two flanking non-selected
            // edges so the bevel strip ends cleanly in-plane on the cap face(s).
            let s = sel_pos[0];
            let rec_left = fan[s];
            let rec_right = fan[(s + 1) % d];
            let w_sel = rec_left.2;
            let w_left = rec_left.1;
            let w_right = rec_right.2;
            let v_sel = mesh.verts[w_sel] - p;
            let v_left = mesh.verts[w_left] - p;
            let v_right = mesh.verts[w_right] - p;
            let l_sel = v_sel.len();
            let l_left = v_left.len();
            let l_right = v_right.len();
            let u_sel = if l_sel > 1e-12 {
                v_sel / l_sel
            } else {
                Vec3::ZERO
            };
            let u_left = if l_left > 1e-12 {
                v_left / l_left
            } else {
                Vec3::ZERO
            };
            let u_right = if l_right > 1e-12 {
                v_right / l_right
            } else {
                Vec3::ZERO
            };
            let sin_left = u_left.cross(u_sel).len();
            let sin_right = u_right.cross(u_sel).len();
            let collinear_cap = d >= 4 && u_left.cross(u_right).len() <= 1e-3;
            if l_left <= 1e-12
                || l_right <= 1e-12
                || sin_left <= 1e-3
                || sin_right <= 1e-3
                || collinear_cap
            {
                // Degenerate or straight T-junction endpoint: keep welded so the bevel tapers.
                let nvi = add_out_vert(p, Vec3::ZERO);
                for &(fi, _, _) in &fan {
                    face_corner_map.insert((fi, vi), smallvec![nvi]);
                }
                continue;
            }
            let frac_left = if affected_verts.contains(&w_left) {
                0.4995
            } else {
                0.85
            };
            let frac_right = if affected_verts.contains(&w_right) {
                0.4995
            } else {
                0.85
            };
            let ew = if edge_weights.is_some() { w_of(vi, w_sel) } else { 1.0 };
            let t_left = (width * ew / sin_left.max(0.35)).min(frac_left * l_left);
            let t_right = (width * ew / sin_right.max(0.35)).min(frac_right * l_right);
            if t_left * sin_left < width * ew - 1e-9 {
                let eff = t_left * sin_left;
                min_clamped_w = Some(min_clamped_w.map_or(eff, |cur| cur.min(eff)));
            }
            if t_right * sin_right < width * ew - 1e-9 {
                let eff = t_right * sin_right;
                min_clamped_w = Some(min_clamped_w.map_or(eff, |cur| cur.min(eff)));
            }
            let vl = add_out_vert(p, u_left * t_left);
            let vr = add_out_vert(p, u_right * t_right);
            face_corner_map.insert((rec_left.0, vi), smallvec![vl]);
            face_corner_map.insert((rec_right.0, vi), smallvec![vr]);
            if d == 3 {
                let f_cap = fan[(s + 2) % 3].0;
                face_corner_map.insert((f_cap, vi), smallvec![vr, vl]);
            } else {
                let vm = add_out_vert(p, Vec3::ZERO);
                let start_cap = (s + 2) % d;
                let end_cap = (s + d - 1) % d;
                face_corner_map.insert((fan[start_cap].0, vi), smallvec![vr, vm]);
                face_corner_map.insert((fan[end_cap].0, vi), smallvec![vm, vl]);
                let mut k = (start_cap + 1) % d;
                while k != end_cap {
                    face_corner_map.insert((fan[k].0, vi), smallvec![vm]);
                    k = (k + 1) % d;
                }
                if segments > 1 {
                    isolated_patches.push((vm, edge_key(vi, w_sel), vi));
                } else {
                    corner_polys.push(smallvec![vl, vm, vr]);
                }
            }
            continue;
        }

        let m = sel_pos.len();
        let mut sector_verts: Vec<usize> = Vec::with_capacity(m);
        for s in 0..m {
            let start_k = (sel_pos[s] + 1) % d;
            let end_k = sel_pos[(s + 1) % m];
            let mut sec_indices: Vec<usize> = Vec::new();
            let mut k = start_k;
            loop {
                sec_indices.push(k);
                if k == end_k {
                    break;
                }
                k = (k + 1) % d;
            }

            let first_rec = fan[start_k];
            let last_rec = fan[end_k];
            let w_in = first_rec.1; // selected spoke entering first face
            let w_out = last_rec.2; // selected spoke leaving last face
            let v_in = mesh.verts[w_in] - p;
            let v_out = mesh.verts[w_out] - p;
            let l_in = v_in.len().max(1e-12);
            let l_out = v_out.len().max(1e-12);
            let u_in = v_in / l_in;
            let u_out = v_out / l_out;

            let n_first = face_normals[first_rec.0];
            let n_last = face_normals[last_rec.0];
            let all_coplanar = sec_indices
                .iter()
                .all(|&idx| face_normals[fan[idx].0].dot(n_first) > 0.995);

            let dir_scale = if all_coplanar {
                let mut n_avg = Vec3::ZERO;
                for &idx in &sec_indices {
                    n_avg += face_normals[fan[idx].0];
                }
                let n_s = if n_avg.len_sq() > 1e-12 {
                    n_avg.normalized()
                } else {
                    n_first
                };
                let m_in = u_in.cross(n_s).normalized();
                let m_out = n_s.cross(u_out).normalized();
                let denom = 1.0 + m_in.dot(m_out);
                let sharp_dir = if denom > 0.15 {
                    let miter = (m_in + m_out) / denom;
                    let ml = miter.len();
                    if ml > 2.5 {
                        miter * (2.5 / ml)
                    } else {
                        miter
                    }
                } else {
                    let avg = m_in + m_out;
                    if avg.len_sq() > 1e-12 {
                        avg.normalized()
                    } else {
                        (u_in + u_out).normalized()
                    }
                };
                let avg_vec = m_in + m_out;
                let avg_dir = if avg_vec.len_sq() > 1e-12 {
                    avg_vec.normalized()
                } else {
                    sharp_dir
                };
                let is_inner = u_out.cross(u_in).dot(n_s) < 0.0;
                let miter_mode = if is_inner {
                    opts.miter_inner
                } else {
                    opts.miter_outer
                };
                match miter_mode {
                    BevelMiter::Sharp => sharp_dir,
                    BevelMiter::Average => avg_dir,
                    BevelMiter::Patch => (sharp_dir + avg_dir) * 0.5,
                }
            } else {
                // Non-coplanar sector (e.g. cylinder/box side wall): slide along plane-plane crease line
                let m_in = u_in.cross(n_first).normalized();
                let m_out = n_last.cross(u_out).normalized();
                let m_avg = m_in + m_out;
                let mut crease = n_first.cross(n_last);
                if crease.len_sq() > 1e-10 {
                    crease = crease.normalized();
                    if crease.dot(m_avg) < 0.0 {
                        crease = -crease;
                    }
                    let sin_in = crease.cross(u_in).len();
                    let sin_out = crease.cross(u_out).len();
                    let avg_sin = (0.5 * (sin_in + sin_out)).max(0.4);
                    let scale = (1.0 / avg_sin).min(2.5);
                    let sharp_dir = crease * scale;
                    let avg_dir = if m_avg.len_sq() > 1e-12 {
                        m_avg.normalized()
                    } else {
                        crease
                    };
                    let is_inner = u_out.cross(u_in).dot(n_first) < 0.0;
                    let miter_mode = if is_inner {
                        opts.miter_inner
                    } else {
                        opts.miter_outer
                    };
                    match miter_mode {
                        BevelMiter::Sharp => sharp_dir,
                        BevelMiter::Average => avg_dir,
                        BevelMiter::Patch => (sharp_dir + avg_dir) * 0.5,
                    }
                } else if m_avg.len_sq() > 1e-12 {
                    m_avg.normalized()
                } else {
                    Vec3::ZERO
                }
            };

            // Clamp effective width so displacement never crosses adjacent edges in this sector
            let mut max_w = width;
            if opts.clamp_overlap {
                // Bounding selected edges (only when moving toward them, e.g. 3-edge corners)
                let p_in = dir_scale.dot(u_in);
                if p_in > 1e-6 {
                    max_w = max_w.min(0.4995 * l_in / p_in);
                }
                let p_out = dir_scale.dot(u_out);
                if p_out > 1e-6 {
                    max_w = max_w.min(0.4995 * l_out / p_out);
                }
                // Interior unselected spoke edges of the sector
                for &idx in &sec_indices[..sec_indices.len().saturating_sub(1)] {
                    let wk = fan[idx].2;
                    let vk = mesh.verts[wk] - p;
                    let lk = vk.len();
                    if lk > 1e-12 {
                        let uk = vk / lk;
                        let pk = dir_scale.dot(uk);
                        if pk > 1e-6 {
                            let frac = if affected_verts.contains(&wk) {
                                0.4995
                            } else {
                                0.85
                            };
                            max_w = max_w.min(frac * lk / pk);
                        }
                    }
                }
                if max_w < width - 1e-9 {
                    min_clamped_w = Some(min_clamped_w.map_or(max_w, |cur| cur.min(max_w)));
                }
            }

            // Blender `offset_on_edge_between` (loop slide): with exactly
            // one intermediate spoke in a coplanar sector, the meeting
            // point slides onto that spoke at the mean of the two
            // offset-meet distances (width / sin of each sub-angle)
            // instead of the miter bisector. Sign consistency of the
            // two turns replaces Blender's CCW reflex test (our fan
            // traversal may run CW where Blender assumes CCW).
            let slide_disp: Option<Vec3> = if opts.loop_slide && all_coplanar && sec_indices.len() == 2 {
                let w_mid = fan[start_k].2;
                let v_mid = mesh.verts[w_mid] - p;
                let l_mid = v_mid.len();
                if l_mid > 1e-12 {
                    let u_mid = v_mid / l_mid;
                    let mut n_avg = Vec3::ZERO;
                    for &idx in &sec_indices {
                        n_avg += face_normals[fan[idx].0];
                    }
                    let n_s = if n_avg.len_sq() > 1e-12 { n_avg.normalized() } else { n_first };
                    let turn1 = u_in.cross(u_mid).dot(n_s);
                    let turn2 = u_mid.cross(u_out).dot(n_s);
                    let sin1 = u_in.cross(u_mid).len();
                    let sin2 = u_mid.cross(u_out).len();
                    let frac = if affected_verts.contains(&w_mid) { 0.4995 } else { 0.85 };
                    if sin1 > 1e-3 && sin2 > 1e-3 && turn1 * turn2 > 0.0 {
                        let (wi, wo) = if edge_weights.is_some() || face_edge_scales.is_some() {
                            (
                                width * side_w_of(first_rec.0, vi, w_in),
                                width * side_w_of(last_rec.0, vi, w_out),
                            )
                        } else {
                            (width, width)
                        };
                        let t_meet = 0.5 * (wi / sin1 + wo / sin2);
                        if t_meet <= frac * l_mid {
                            Some(u_mid * t_meet)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            let mut disp = slide_disp.unwrap_or(dir_scale * max_w);
            if opts.spread > 1e-9 && slide_disp.is_none() {
                disp = disp * (1.0 + 0.5 * opts.spread);
            }
            if (edge_weights.is_some() || face_edge_scales.is_some()) && slide_disp.is_none() {
                // Per-edge / per-(face, edge) weights: coplanar
                // sectors solve the exact offset-line meeting point
                // (`offset_meet` with unequal offsets); other sectors
                // scale by the mean bounding-edge weight. The result
                // is clamped against the sector spokes like `max_w`.
                let ew_in = side_w_of(first_rec.0, vi, w_in);
                let ew_out = side_w_of(last_rec.0, vi, w_out);
                let meet = if all_coplanar {
                    let mut n_avg = Vec3::ZERO;
                    for &idx in &sec_indices {
                        n_avg += face_normals[fan[idx].0];
                    }
                    let n_s = if n_avg.len_sq() > 1e-12 { n_avg.normalized() } else { n_first };
                    let mut mid = u_in + u_out;
                    for &idx in &sec_indices[..sec_indices.len().saturating_sub(1)] {
                        let vk = mesh.verts[fan[idx].2] - p;
                        if vk.len_sq() > 1e-12 {
                            mid += vk.normalized();
                        }
                    }
                    let perp = |u: Vec3| -> Option<Vec3> {
                        let r = n_s.cross(u);
                        if r.len_sq() <= 1e-12 {
                            return None;
                        }
                        let r = r.normalized();
                        Some(if r.dot(mid) >= 0.0 { r } else { -r })
                    };
                    match (perp(u_in), perp(u_out)) {
                        (Some(perp_in), Some(perp_out)) => {
                            let q1 = p + perp_in * (width * ew_in);
                            let q2 = p + perp_out * (width * ew_out);
                            let denom = u_in.cross(u_out).dot(n_s);
                            if denom.abs() > 1e-9 {
                                let a = (q2 - q1).cross(u_out).dot(n_s) / denom;
                                let meet_pt = q1 + u_in * a;
                                let disp = meet_pt - p;
                                // Valid only inside the sector wedge: both
                                // turns (in->disp, disp->out) must agree in
                                // sign with the wedge turn (this rejects
                                // reflex sectors, which keep the fallback).
                                let sign = denom.signum();
                                let in_wedge = disp.len_sq() > 1e-18
                                    && u_in.cross(disp).dot(n_s) * sign >= -1e-9
                                    && disp.cross(u_out).dot(n_s) * sign >= -1e-9
                                    && disp.dot(mid) > 0.0;
                                if in_wedge { Some(disp) } else { None }
                            } else {
                                None
                            }
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                disp = meet.unwrap_or(dir_scale * max_w * 0.5 * (ew_in + ew_out));
                let mut scale = 1.0f64;
                let clamp_to = |u: Vec3, l: f64, frac: f64, scale: &mut f64| {
                    let pk = disp.dot(u);
                    if pk > 1e-6 {
                        *scale = scale.min(frac * l / pk);
                    }
                };
                clamp_to(u_in, l_in, 0.4995, &mut scale);
                clamp_to(u_out, l_out, 0.4995, &mut scale);
                for &idx in &sec_indices[..sec_indices.len().saturating_sub(1)] {
                    let wk = fan[idx].2;
                    let vk = mesh.verts[wk] - p;
                    let lk = vk.len();
                    if lk > 1e-12 {
                        let frac = if affected_verts.contains(&wk) { 0.4995 } else { 0.85 };
                        clamp_to(vk / lk, lk, frac, &mut scale);
                    }
                }
                if scale < 1.0 {
                    let eff = disp.len() * scale;
                    min_clamped_w = Some(min_clamped_w.map_or(eff, |cur| cur.min(eff)));
                    disp = disp * scale;
                }
            }
            let nvi = add_out_vert(p, disp);
            sector_verts.push(nvi);
            for &idx in &sec_indices {
                face_corner_map.insert((fan[idx].0, vi), smallvec![nvi]);
            }
        }

        if m >= 3 {
            if segments > 1 {
                corner_sectors.insert(vi, sector_verts);
            } else {
                // Reverse fan sector order so every corner polygon edge opposes its incident bevel quad.
                let poly: SmallVec<[usize; 4]> = sector_verts.into_iter().rev().collect();
                corner_polys.push(poly);
            }
        }
    }

    // Global face-orientation safety guard: ensure no original mesh triangle flips or collapses
    // (e.g. a narrow boolean triangulation sliver on a flat cap next to a hole).
    let mut global_scale = 1.0f64;
    if opts.clamp_overlap {
    for (fi, &n_orig) in face_normals.iter().enumerate() {
        if n_orig.len_sq() < 1e-12 {
            continue;
        }
        // Check each triangulated sub-triangle of the face using every mapped corner variant.
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            let Some(mas) = face_corner_map.get(&(fi, ia)) else {
                continue;
            };
            let Some(mbs) = face_corner_map.get(&(fi, ib)) else {
                continue;
            };
            let Some(mcs) = face_corner_map.get(&(fi, ic)) else {
                continue;
            };
            let orig_2a = (mesh.verts[ib] - mesh.verts[ia])
                .cross(mesh.verts[ic] - mesh.verts[ia])
                .dot(n_orig);
            if orig_2a <= 1e-12 {
                continue;
            }
            let min_2a = 1e-6 * orig_2a;
            for &ma in mas {
                for &mb in mbs {
                    for &mc in mcs {
                        if out_disp[ma].len_sq() < 1e-24
                            && out_disp[mb].len_sq() < 1e-24
                            && out_disp[mc].len_sq() < 1e-24
                        {
                            continue;
                        }
                        let eval_2a = |t: f64| -> f64 {
                            let pa = out_orig_pos[ma] + out_disp[ma] * t;
                            let pb = out_orig_pos[mb] + out_disp[mb] * t;
                            let pc = out_orig_pos[mc] + out_disp[mc] * t;
                            (pb - pa).cross(pc - pa).dot(n_orig)
                        };
                        if eval_2a(global_scale) < min_2a {
                            let mut lo = 0.0f64;
                            let mut hi = global_scale;
                            for _ in 0..16 {
                                let mid = 0.5 * (lo + hi);
                                if eval_2a(mid) >= min_2a {
                                    lo = mid;
                                } else {
                                    hi = mid;
                                }
                            }
                            global_scale = lo;
                        }
                    }
                }
            }
        }
    }
    }

    if global_scale < 1.0 - 1e-6 {
        let clamped = width * global_scale;
        min_clamped_w = Some(min_clamped_w.map_or(clamped, |cur| cur.min(clamped)));
        for vi in 0..out.verts.len() {
            out.verts[vi] = out_orig_pos[vi] + out_disp[vi] * global_scale;
        }
    }

    // 1. Emit original faces with their sector-mapped vertices
    for (fi, f) in mesh.faces.iter().enumerate() {
        let mut new_fv: SmallVec<[usize; 4]> = SmallVec::with_capacity(f.verts.len());
        for &v in &f.verts {
            if let Some(nvs) = face_corner_map.get(&(fi, v)) {
                for &nvi in nvs {
                    if new_fv.last().copied() != Some(nvi) {
                        new_fv.push(nvi);
                    }
                }
            }
        }
        if new_fv.len() > 1 && new_fv.first() == new_fv.last() {
            new_fv.pop();
        }
        if new_fv.len() >= 3 {
            let out_fi = out.add_face_with_tags(new_fv, op_id, Some(f.lineage), &f.tags);
            out.faces[out_fi].mat_id = f.mat_id;
            out.faces[out_fi].surface = f.surface;
        }
    }

    // 2. Emit bevel strips ONLY across selected edges (deterministic sorted order)
    let profile_samples = match profile_curve {
        Some(curve) => bevel_profile_samples_curve(curve, segments)?,
        None => bevel_profile_samples(segments, super_r),
    };
    // Lateral ring polylines per selected edge ((u,v) sorted) for corner fans.
    let mut edge_rings: HashMap<(usize, usize), (Vec<usize>, Vec<usize>)> = HashMap::new();
    let adj = mesh.build_adjacency();
    let mut sorted_sel: Vec<(usize, usize)> = sel_set.iter().copied().collect();
    sorted_sel.sort_unstable();
    let mut strips_emitted = 0usize;
    for (u, v) in sorted_sel {
        let Some(inc_faces) = adj.edge_faces.get(&(u, v)) else {
            continue;
        };
        if inc_faces.len() != 2 {
            continue;
        }
        let f0 = inc_faces[0];
        let f1 = inc_faces[1];
        let fv0 = &mesh.faces[f0].verts;
        let mut forward = false;
        for i in 0..fv0.len() {
            if fv0[i] == u && fv0[(i + 1) % fv0.len()] == v {
                forward = true;
                break;
            }
        }
        let (a, b) = if forward { (u, v) } else { (v, u) };
        // `f0` traverses `a -> b`: its corner at `a` leaves along `(a, b)` (last mapped vert),
        // and its corner at `b` enters along `(a, b)` (first mapped vert). Opposite for `f1`.
        let a0 = face_corner_map
            .get(&(f0, a))
            .and_then(|v| v.last().copied());
        let b0 = face_corner_map
            .get(&(f0, b))
            .and_then(|v| v.first().copied());
        let b1 = face_corner_map
            .get(&(f1, b))
            .and_then(|v| v.last().copied());
        let a1 = face_corner_map
            .get(&(f1, a))
            .and_then(|v| v.first().copied());
        if let (Some(a0), Some(b0), Some(b1), Some(a1)) = (a0, b0, b1, a1) {
            // Profile rings between the face-offset endpoints (kernel parity
            // K2): ring j interpolates along the superellipse arc in each edge
            // cross-section; segments == 1 degenerates to the chamfer quad.
            // Rings are built in strip-oriented terms: a0/a1 are the sector
            // verts at oriented endpoint `a`, b0/b1 at endpoint `b`.
            let (ea, eb) = (mesh.verts[a], mesh.verts[b]);
            let (au, bu, av, bv) = (out.verts[a0], out.verts[a1], out.verts[b0], out.verts[b1]);
            let e_len = (eb - ea).len();
            let e_dir = if e_len > 1e-12 { (eb - ea) * (1.0 / e_len) } else { Vec3::Z };
            let (da, db_a) = (au - ea, bu - ea);
            let da_ax = e_dir * da.dot(e_dir);
            let db_a_ax = e_dir * db_a.dot(e_dir);
            let (da_rad, db_a_rad) = (da - da_ax, db_a - db_a_ax);
            let (dv, db_b) = (av - eb, bv - eb);
            let dv_ax = e_dir * dv.dot(e_dir);
            let db_b_ax = e_dir * db_b.dot(e_dir);
            let (dv_rad, db_b_rad) = (dv - dv_ax, db_b - db_b_ax);
            // Project onto the edge-normal plane only at >=3-edge corner junctions (which stitch
            // into `build_sector_patch_chains`). Two-edge loop vertices share their profile ring
            // directly with the adjacent strip, whose `e_dir` rotates across curved loops.
            let split_a = segments > 1 && corner_sectors.contains_key(&a);
            let split_b = segments > 1 && corner_sectors.contains_key(&b);
            let mut rings: Vec<(usize, usize)> = vec![(a0, b0)];
            let mut ring_a: Vec<usize> = vec![a0];
            let mut ring_b: Vec<usize> = vec![b0];
            let n_samples = (profile_samples.len() - 1).max(1) as f64;
            for (step_j, &(scoef, ccoef)) in profile_samples.iter().enumerate().skip(1).take(profile_samples.len() - 2) {
                let frac = step_j as f64 / n_samples;
                let pa = if split_a {
                    let u_ax = da_ax + (db_a_ax - da_ax) * frac;
                    ea + u_ax + da_rad * (1.0 - ccoef) + db_a_rad * (1.0 - scoef)
                } else {
                    ea + da * (1.0 - ccoef) + db_a * (1.0 - scoef)
                };
                let pb = if split_b {
                    let v_ax = dv_ax + (db_b_ax - dv_ax) * frac;
                    eb + v_ax + dv_rad * (1.0 - ccoef) + db_b_rad * (1.0 - scoef)
                } else {
                    eb + dv * (1.0 - ccoef) + db_b * (1.0 - scoef)
                };
                let pu = out.add_vert(pa);
                let pv = out.add_vert(pb);
                rings.push((pu, pv));
                ring_a.push(pu);
                ring_b.push(pv);
            }
            rings.push((a1, b1));
            ring_a.push(a1);
            ring_b.push(b1);
            // Store by sorted edge key with (min-end ring, max-end ring).
            if a == u {
                edge_rings.insert((u, v), (ring_a, ring_b));
            } else {
                edge_rings.insert((u, v), (ring_b, ring_a));
            }
            for pair in rings.windows(2) {
                let (u0, v0) = pair[0];
                let (u1, v1) = pair[1];
                let mut quad: SmallVec<[usize; 4]> = SmallVec::new();
                for x in [u0, u1, v1, v0] {
                    if quad.last().copied() != Some(x) {
                        quad.push(x);
                    }
                }
                if quad.len() > 1 && quad.first() == quad.last() {
                    quad.pop();
                }
                if quad.len() >= 3 {
                    let fi = out.add_face(quad, op_id, Some("bevel"));
                    // Audit A10: strip material from options (-1 = inherit
                    // the first incident face's material).
                    out.faces[fi].mat_id = if opts.material >= 0 {
                        opts.material as u16
                    } else {
                        mesh.faces[f0].mat_id
                    };
                    strips_emitted += 1;
                }
            }
        }
    }

    if strips_emitted == 0 {
        return Err(
            "bevel: selected edges could not be beveled at this width (0 bevel strips emitted)"
                .into(),
        );
    }

    // 3. Emit vertex corner patches at >= 3-selected-edge junctions.
    // Single-segment: flat sector polygon (historical). Multi-segment: fan
    // from a corner center over the strip lateral polylines (kernel parity K2).
    if segments > 1 {
        let lateral_polyline =
            |edge_rings: &HashMap<(usize, usize), (Vec<usize>, Vec<usize>)>,
             vi: usize,
             e: &(usize, usize)|
             -> Option<Vec<usize>> {
                let (rings_u, rings_v) = edge_rings.get(e)?;
                if vi == e.0 {
                    Some(rings_u.clone())
                } else if vi == e.1 {
                    Some(rings_v.clone())
                } else {
                    None
                }
            };
        for (vi, sectors) in &corner_sectors {
            // Corner loop runs in `secs` order (opposing incident face winding).
            // `build_sector_patch` uses incident-face cycle order (`sectors`),
            // where chain `k` runs from `sectors[(k + n - 1) % n]` to `sectors[k]`.
            let n = sectors.len();
            if n < 3 {
                continue;
            }
            let bound_pos: Vec<Vec3> = sectors.iter().map(|&s| out.verts[s]).collect();
            let mut sector_chains: Vec<SmallVec<[usize; 8]>> = Vec::with_capacity(n);
            let mut complete = true;
            for k in 0..n {
                let sa = sectors[(k + n - 1) % n];
                let sb = sectors[k];
                let mut found: Option<Vec<usize>> = None;
                for (&e, _) in edge_rings.iter() {
                    if e.0 != *vi && e.1 != *vi {
                        continue;
                    }
                    let Some(mut poly) = lateral_polyline(&edge_rings, *vi, &e) else {
                        continue;
                    };
                    if poly.first() == Some(&sb) && poly.last() == Some(&sa) {
                        poly.reverse();
                    }
                    if poly.first() == Some(&sa) && poly.last() == Some(&sb) {
                        found = Some(poly);
                        break;
                    }
                }
                match found {
                    Some(poly) => sector_chains.push(poly.into_iter().collect()),
                    None => {
                        complete = false;
                        break;
                    }
                }
            }
            if !complete {
                continue;
            }
            let patch_faces = super::vertex_only::build_sector_patch_chains(
                &mut out,
                &bound_pos,
                &sector_chains,
                segments,
                opts.super_r,
            );
            for quad in patch_faces {
                if quad.len() >= 3 {
                    out.add_face(quad, op_id, Some("bevel_corner"));
                }
            }
        }
        // Isolated-endpoint patches: fan from the welded middle vert over the
        // strip lateral polyline (strip order A->B, fan opposes it).
        for (vm, e, vi) in &isolated_patches {
            let Some(poly) = lateral_polyline(&edge_rings, *vi, e) else {
                continue;
            };
            for pair in poly.windows(2) {
                out.add_face(smallvec![*vm, pair[1], pair[0]], op_id, Some("bevel_corner"));
            }
        }
    } else {
        for poly in corner_polys {
            if poly.len() >= 3 {
                out.add_face(poly, op_id, Some("bevel_corner"));
            }
        }
    }

    let weld_eps = (mesh.aabb().size().len() * 1e-8).clamp(1e-12, 1e-7);
    out.weld_and_clean(weld_eps);
    out.ensure_outward_winding();

    // Tag newly created planar chamfer & corner faces with exact `AnalyticSurface::Plane` so
    // general polyhedron chamfers (e.g. `box | bevel("all", w)`) lift cleanly to analytic STEP.
    let planarity_tol = (out.aabb().size().len() * 1e-5).max(1e-7);
    for fi in 0..out.faces.len() {
        if out.faces[fi].surface.is_some() || out.faces[fi].verts.len() < 3 {
            continue;
        }
        let fnrm = out.face_normal(fi);
        if fnrm.len_sq() < 0.5 {
            continue;
        }
        let p0 = out.verts[out.faces[fi].verts[0]];
        let is_planar = out.faces[fi]
            .verts
            .iter()
            .all(|&vi| (out.verts[vi] - p0).dot(fnrm).abs() <= planarity_tol);
        if is_planar {
            let sid = out.add_surface(AnalyticSurface::plane(p0, fnrm));
            out.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }
    if opts.harden_normals {
        // Blender `harden_normals`: bevel faces shade flat (exact face
        // normal at every corner) regardless of the smooth angle.
        for face in &mut out.faces {
            if face.has_tag("bevel") || face.has_tag("bevel_corner") {
                face.add_tag("flat_shaded");
            }
        }
    }
    Ok((out, min_clamped_w))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folded_sheet() -> PolyMesh {
        crate::core::primitives::make_box(2.0, 2.0, 2.0, 1)
    }

    #[test]
    fn bevel_profile_superellipse_shapes_the_strip() {
        let mesh = folded_sheet();
        let strip_mid_xy = |super_r: f64| -> f64 {
            let out = crate::core::ops::bevel_edges_with_profile(
                &mesh,
                &EdgeSelector::All,
                0.4,
                4,
                super_r,
                1,
            )
            .unwrap();
            // Sum of (x+y+z) over new verts in the (+,+,+) corner region:
            // identical sector verts in both runs, so the difference isolates
            // the profile ring bulge (r=4 hugs the corner, r=1 cuts across).
            out.verts
                .iter()
                .filter(|p| {
                    p.x > 0.3
                        && p.y > 0.3
                        && p.z > 0.3
                        && mesh.verts.iter().all(|&o| (o - **p).len() > 1e-9)
                })
                .map(|p| p.x + p.y + p.z)
                .sum()
        };
        let line_mid = strip_mid_xy(1.0);
        let square_mid = strip_mid_xy(4.0);
        assert!(
            square_mid > line_mid + 0.05,
            "r=4 bulges toward the corner: line={line_mid} square={square_mid}"
        );
        // Segment count drives strip face count (12 box edges x segments).
        let seg1 = crate::core::ops::bevel_edges_with_profile(&mesh, &EdgeSelector::All, 0.4, 1, 2.0, 1).unwrap();
        let seg4 = crate::core::ops::bevel_edges_with_profile(&mesh, &EdgeSelector::All, 0.4, 4, 2.0, 1).unwrap();
        let bevel_faces = |m: &PolyMesh| m.faces.iter().filter(|f| f.has_tag("bevel")).count();
        assert_eq!(bevel_faces(&seg1), 12);
        assert_eq!(bevel_faces(&seg4), 48);
        // Invalid profile exponent is a CHECK error.
        assert!(crate::core::ops::bevel_edges_with_profile(
            &mesh,
            &EdgeSelector::All,
            0.4,
            2,
            0.0,
            1
        )
        .is_err());
    }

    #[test]
    fn bevel_profile_samples_endpoints_and_spacing() {
        let s1 = bevel_profile_samples(1, 2.0);
        assert_eq!(s1, vec![(1.0, 0.0), (0.0, 1.0)]);
        let s4 = bevel_profile_samples(4, 2.0);
        assert_eq!(s4.len(), 5);
        assert_eq!(s4[0], (1.0, 0.0));
        assert_eq!(s4[4], (0.0, 1.0));
        // Circle midpoint is near (cos45, sin45) (equal chords).
        assert!((s4[2].0 - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.05);
        assert!((s4[2].1 - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.05);
        // Line profile midpoints lie on s + c = 1.
        let sl = bevel_profile_samples(4, 1.0);
        for &(s, c) in &sl {
            assert!((s + c - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn bevel_curve_profile_samples_resample_and_validate() {
        // Line curve resamples onto s + c = 1 with pinned endpoints.
        let line = bevel_profile_samples_curve(&[[1.0, 0.0], [0.7, 0.3], [0.3, 0.7], [0.0, 1.0]], 4).unwrap();
        assert_eq!(line.len(), 5);
        assert_eq!(line[0], (1.0, 0.0));
        assert_eq!(line[4], (0.0, 1.0));
        for &(s, c) in &line {
            assert!((s + c - 1.0).abs() < 1e-9, "line sample on diagonal: {:?}", (s, c));
        }
        // Concave scoop curve: interior samples bulge toward the corner
        // (s + c < 1), unlike the circular superellipse (s + c > 1).
        let scoop = [[1.0, 0.0], [0.8, 0.04], [0.55, 0.1], [0.3, 0.3], [0.1, 0.55], [0.04, 0.8], [0.0, 1.0]];
        let samples = bevel_profile_samples_curve(&scoop, 4).unwrap();
        assert!(samples.iter().skip(1).take(3).all(|&(s, c)| s + c < 0.95), "scoop samples: {samples:?}");
        // Validation: too few points / non-finite coordinates.
        assert!(bevel_profile_samples_curve(&[[1.0, 0.0]], 4).is_err());
        assert!(bevel_profile_samples_curve(&[[1.0, 0.0], [f64::NAN, 0.5], [0.0, 1.0]], 4).is_err());
    }

    #[test]
    fn bevel_with_curve_profile_changes_general_path_strip() {
        // Same wedge fixture as the miter test: a custom scoop profile
        // must bevel watertight and differ from the circular profile.
        let mut wedge = PolyMesh::new();
        let apex_x = 1.0 / (15.0f64.to_radians()).tan();
        let pts = [
            (0.0, -1.0, -1.0),
            (apex_x, 0.0, -1.0),
            (0.0, 1.0, -1.0),
            (0.0, -1.0, 1.0),
            (apex_x, 0.0, 1.0),
            (0.0, 1.0, 1.0),
        ];
        for &(x, y, z) in &pts {
            wedge.add_vert(Vec3::new(x, y, z));
        }
        wedge.add_face(smallvec![0, 2, 1], 1, None);
        wedge.add_face(smallvec![3, 4, 5], 1, None);
        wedge.add_face(smallvec![0, 1, 4, 3], 1, None);
        wedge.add_face(smallvec![1, 2, 5, 4], 1, None);
        wedge.add_face(smallvec![2, 0, 3, 5], 1, None);
        let opts = BevelOptions {
            width: 0.25,
            segments: 4,
            super_r: 2.0,
            ..Default::default()
        };
        let scoop = [[1.0, 0.0], [0.8, 0.04], [0.55, 0.1], [0.3, 0.3], [0.1, 0.55], [0.04, 0.8], [0.0, 1.0]];
        let (custom, _) = crate::core::model::ops::bevel_edges_with_curve_profile(&wedge, &EdgeSelector::All, opts, &scoop, 7).unwrap();
        let inv = crate::invariants::MeshInvariants::compute(&custom);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "curve profile bevel must stay watertight: {inv:?}");
        let (circular, _) = crate::core::model::ops::bevel_edges_ex(&wedge, &EdgeSelector::All, opts, 7).unwrap();
        assert_eq!(custom.verts.len(), circular.verts.len());
        let max_diff = custom
            .verts
            .iter()
            .zip(&circular.verts)
            .map(|(a, b)| (*a - *b).len())
            .fold(0.0f64, f64::max);
        assert!(max_diff > 1e-6, "custom profile must change the strip: max diff {max_diff}");
    }

    #[test]
    fn bevel_harden_normals_flattens_strip_corner_normals() {
        // Blender `harden_normals`: on a fully smooth mesh, unhardened
        // bevel strips blend corner normals across faces; hardened
        // strips keep the exact face normal at every corner.
        let mut wedge = PolyMesh::new();
        let apex_x = 1.0 / (15.0f64.to_radians()).tan();
        let pts = [
            (0.0, -1.0, -1.0),
            (apex_x, 0.0, -1.0),
            (0.0, 1.0, -1.0),
            (0.0, -1.0, 1.0),
            (apex_x, 0.0, 1.0),
            (0.0, 1.0, 1.0),
        ];
        for &(x, y, z) in &pts {
            wedge.add_vert(Vec3::new(x, y, z));
        }
        wedge.add_face(smallvec![0, 2, 1], 1, None);
        wedge.add_face(smallvec![3, 4, 5], 1, None);
        wedge.add_face(smallvec![0, 1, 4, 3], 1, None);
        wedge.add_face(smallvec![1, 2, 5, 4], 1, None);
        wedge.add_face(smallvec![2, 0, 3, 5], 1, None);
        wedge.smooth_angle_deg = Some(180.0);
        let run = |harden: bool| -> PolyMesh {
            crate::core::model::ops::bevel_edges_ex(
                &wedge,
                &EdgeSelector::All,
                BevelOptions {
                    width: 0.25,
                    segments: 4,
                    super_r: 2.0,
                    harden_normals: harden,
                    ..Default::default()
                },
                7,
            )
            .unwrap()
            .0
        };
        let hardened = run(true);
        let plain = run(false);
        let flat_deviation = |m: &PolyMesh| -> f64 {
            let cn = m.compute_corner_normals();
            let mut dev = 0.0f64;
            for (fi, f) in m.faces.iter().enumerate() {
                if !(f.has_tag("bevel") || f.has_tag("bevel_corner")) {
                    continue;
                }
                let fn0 = m.face_normal(fi);
                for c in &cn[fi] {
                    dev = dev.max((*c - fn0).len());
                }
            }
            dev
        };
        assert!(hardened.faces.iter().any(|f| f.has_tag("flat_shaded")), "harden tags bevel faces");
        assert!(flat_deviation(&hardened) < 1e-12, "hardened strips must shade flat");
        assert!(flat_deviation(&plain) > 1e-3, "unhardened strips blend on a smooth mesh");
    }

    #[test]
    fn bevel_loop_slide_places_meeting_point_on_intermediate_edge() {
        // Blender `loop_slide` (`offset_on_edge_between`): top fan center
        // vert 8 at (0.5, 1, 2); selected spokes 8-4 and 8-6 leave exactly
        // one coplanar intermediate spoke (8-7 / 8-5) per sector. With
        // loop slide the sector meeting point lies ON that spoke at the
        // mean offset-meet distance; without it, on the miter bisector.
        let mut mesh = PolyMesh::new();
        for &(x, y, z) in &[
            (0.0, 0.0, 0.0),
            (2.0, 0.0, 0.0),
            (2.0, 2.0, 0.0),
            (0.0, 2.0, 0.0),
            (0.0, 0.0, 2.0),
            (2.0, 0.0, 2.0),
            (2.0, 2.0, 2.0),
            (0.0, 2.0, 2.0),
            (0.5, 1.0, 2.0),
        ] {
            mesh.add_vert(Vec3::new(x, y, z));
        }
        mesh.add_face(smallvec![0, 3, 2, 1], 1, None);
        mesh.add_face(smallvec![0, 1, 5, 4], 1, None);
        mesh.add_face(smallvec![1, 2, 6, 5], 1, None);
        mesh.add_face(smallvec![2, 3, 7, 6], 1, None);
        mesh.add_face(smallvec![3, 0, 4, 7], 1, None);
        mesh.add_face(smallvec![8, 4, 5], 1, None);
        mesh.add_face(smallvec![8, 5, 6], 1, None);
        mesh.add_face(smallvec![8, 6, 7], 1, None);
        mesh.add_face(smallvec![8, 7, 4], 1, None);
        let center = Vec3::new(0.5, 1.0, 2.0);
        let width = 0.25;
        let run = |slide: bool| {
            bevel_general_polyhedron_ex(
                &mesh,
                &[(4, 8), (6, 8)],
                BevelOptions { width, segments: 1, loop_slide: slide, ..Default::default() },
                None,
                None,
                None,
                1,
            )
            .unwrap()
            .0
        };
        let slid = run(true);
        let plain = run(false);
        for m in [&slid, &plain] {
            let inv = crate::invariants::MeshInvariants::compute(m);
            assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        }
        let on_spoke_at = |m: &PolyMesh, corner: Vec3, dist: f64| -> bool {
            let dirv = (corner - center).normalized();
            m.verts.iter().any(|&v| {
                let rel = v - center;
                rel.cross(dirv).len() < 1e-9 && (rel.len() - dist).abs() < 1e-9
            })
        };
        // Independent oracle: mean of width/sin(sub-angles) along spoke 8-7.
        let u = |c: Vec3| (c - center).normalized();
        let (c4, c5, c6, c7) = (
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::new(2.0, 2.0, 2.0),
            Vec3::new(0.0, 2.0, 2.0),
        );
        let t7 = 0.5 * width * (1.0 / u(c4).cross(u(c7)).len() + 1.0 / u(c7).cross(u(c6)).len());
        let t5 = 0.5 * width * (1.0 / u(c6).cross(u(c5)).len() + 1.0 / u(c5).cross(u(c4)).len());
        assert!(on_spoke_at(&slid, c7, t7), "slide point on spoke 8-7 at {t7}");
        assert!(on_spoke_at(&slid, c5, t5), "slide point on spoke 8-5 at {t5}");
        assert!(!on_spoke_at(&plain, c7, t7), "bisector point must not sit on spoke 8-7");
    }

    #[test]
    fn bevel_weighted_coplanar_meet_uses_offset_line_intersection() {
        // Blender bevel weights on a coplanar sector: the meeting point
        // is the intersection of the two offset lines (width*weight per
        // bounding edge), not the miter bisector. Fixture: loop-slide fan.
        let mut mesh = PolyMesh::new();
        for &(x, y, z) in &[
            (0.0, 0.0, 0.0), (2.0, 0.0, 0.0), (2.0, 2.0, 0.0), (0.0, 2.0, 0.0),
            (0.0, 0.0, 2.0), (2.0, 0.0, 2.0), (2.0, 2.0, 2.0), (0.0, 2.0, 2.0), (0.5, 1.0, 2.0),
        ] {
            mesh.add_vert(Vec3::new(x, y, z));
        }
        mesh.add_face(smallvec![0, 3, 2, 1], 1, None);
        mesh.add_face(smallvec![0, 1, 5, 4], 1, None);
        mesh.add_face(smallvec![1, 2, 6, 5], 1, None);
        mesh.add_face(smallvec![2, 3, 7, 6], 1, None);
        mesh.add_face(smallvec![3, 0, 4, 7], 1, None);
        mesh.add_face(smallvec![8, 4, 5], 1, None);
        mesh.add_face(smallvec![8, 5, 6], 1, None);
        mesh.add_face(smallvec![8, 6, 7], 1, None);
        mesh.add_face(smallvec![8, 7, 4], 1, None);
        let center = Vec3::new(0.5, 1.0, 2.0);
        let width = 0.25;
        let weights: HashMap<(usize, usize), f64> = HashMap::from([((4, 8), 1.0), ((6, 8), 0.25)]);
        let opts = BevelOptions { width, segments: 1, ..Default::default() };
        let (weighted, _) = bevel_general_polyhedron_ex(&mesh, &[(4, 8), (6, 8)], opts, None, Some(&weights), None, 1).unwrap();
        let (plain, _) = bevel_general_polyhedron_ex(&mesh, &[(4, 8), (6, 8)], opts, None, None, None, 1).unwrap();
        for m in [&weighted, &plain] {
            let inv = crate::invariants::MeshInvariants::compute(m);
            assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        }
        // Independent offset-line intersection for the convex spoke-5
        // sector (in-edge 6-8 weight 0.25, out-edge 4-8 weight 1.0).
        let (c4, c5, c6) = (Vec3::new(0.0, 0.0, 2.0), Vec3::new(2.0, 0.0, 2.0), Vec3::new(2.0, 2.0, 2.0));
        let (u_in, u_out, u_mid) = ((c6 - center).normalized(), (c4 - center).normalized(), (c5 - center).normalized());
        let n = Vec3::Z;
        let mid = u_in + u_out + u_mid;
        let perp = |u: Vec3| {
            let r = n.cross(u).normalized();
            if r.dot(mid) >= 0.0 { r } else { -r }
        };
        let q1 = center + perp(u_in) * (width * 0.25);
        let q2 = center + perp(u_out) * (width * 1.0);
        let denom = u_in.cross(u_out).dot(n);
        let a = (q2 - q1).cross(u_out).dot(n) / denom;
        let expected = q1 + u_in * a;
        let closest = weighted.verts.iter().map(|&v| (v - expected).len()).fold(f64::INFINITY, f64::min);
        assert!(closest < 1e-9, "weighted meet at {expected:?}; closest vert dist {closest}");
        assert!(!plain.verts.iter().any(|&v| (v - expected).len() < 1e-9), "unweighted bisector must differ");
    }

    #[test]
    fn bevel_miter_modes_and_grid_corner_stay_watertight() {
        // Sharp triangular wedge prism (30 deg apex) differentiates Sharp vs Average vs Patch miter.
        let mut wedge = PolyMesh::new();
        let apex_x = 1.0 / (15.0f64.to_radians()).tan();
        let pts = [
            (0.0, -1.0, -1.0),
            (apex_x, 0.0, -1.0),
            (0.0, 1.0, -1.0),
            (0.0, -1.0, 1.0),
            (apex_x, 0.0, 1.0),
            (0.0, 1.0, 1.0),
        ];
        for &(x, y, z) in &pts {
            wedge.add_vert(Vec3::new(x, y, z));
        }
        wedge.add_face(smallvec![0, 2, 1], 1, None);
        wedge.add_face(smallvec![3, 4, 5], 1, None);
        wedge.add_face(smallvec![0, 1, 4, 3], 1, None);
        wedge.add_face(smallvec![1, 2, 5, 4], 1, None);
        wedge.add_face(smallvec![2, 0, 3, 5], 1, None);

        let run_miter = |m: BevelMiter| -> PolyMesh {
            crate::core::model::ops::bevel_edges_ex(
                &wedge,
                &EdgeSelector::All,
                BevelOptions {
                    width: 0.25,
                    segments: 4,
                    super_r: 2.0,
                    miter_outer: m,
                    miter_inner: m,
                    clamp_overlap: true,
                    amount_type: Default::default(),
                    harden_normals: false,
                    loop_slide: false,
                    material: -1,
                    mark_sharp: false,
                    mark_seam: false,
                    spread: 0.0,
                },
                7,
            )
            .unwrap()
            .0
        };
        let sharp = run_miter(BevelMiter::Sharp);
        let avg = run_miter(BevelMiter::Average);
        let patch = run_miter(BevelMiter::Patch);
        for (name, m) in [("sharp", &sharp), ("average", &avg), ("patch", &patch)] {
            let inv = crate::invariants::MeshInvariants::compute(m);
            assert!(inv.watertight && inv.non_manifold_edges == 0, "{name}: {inv:?}");
        }
        let corner_quads = sharp
            .faces
            .iter()
            .filter(|f| f.has_tag("bevel_corner") && f.verts.len() == 4)
            .count();
        assert!(corner_quads > 0, "multi-segment corner patch must emit concentric quad rings");
        let max_x = |m: &PolyMesh| m.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        assert_ne!(
            (max_x(&sharp) * 1e6).round(),
            (max_x(&avg) * 1e6).round(),
            "Sharp vs Average miter must produce distinct apex offsets"
        );
        assert_ne!(
            (max_x(&patch) * 1e6).round(),
            (max_x(&avg) * 1e6).round(),
            "Patch vs Average miter must produce distinct apex offsets"
        );
    }
}
