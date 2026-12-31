use super::*;

fn project_curve_with_normals(
    target: &PolyMesh,
    points: &[Vec3],
    off_start: f64,
    off_mid: f64,
    off_end: f64,
    project_strength: f64,
    max_dist: f64,
    ray_dir: Option<Vec3>,
) -> Vec<(Vec3, Vec3)> {
    if points.is_empty() || target.verts.is_empty() || target.faces.is_empty() {
        return points
            .iter()
            .map(|&p| (p, Vec3::new(0.0, -1.0, 0.0)))
            .collect();
    }
    let bvh = cached_mesh_bvh(target);
    let diag = target.aabb().size().len();
    let n = points.len();
    let ps = project_strength.clamp(0.0, 1.0);
    let off_avg = 0.5 * (off_start + off_end);
    let fallback_n = ray_dir
        .and_then(|d| {
            if d.len_sq() > 1e-12 {
                Some(-d.normalized())
            } else {
                None
            }
        })
        .unwrap_or_else(|| Vec3::new(0.0, -1.0, 0.0));
    points
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let t = if n <= 1 {
                0.0
            } else {
                (i as f64) / ((n - 1) as f64)
            };
            let off = off_start + (off_end - off_start) * t + (off_mid - off_avg) * (PI * t).sin();
            project_point_to_mesh(&bvh, diag, p, 0.0, max_dist, ray_dir)
                .map(|(q, nm)| {
                    let nn = if nm.len_sq() > 1e-12 {
                        nm.normalized()
                    } else {
                        fallback_n
                    };
                    let base = p * (1.0 - ps) + q * ps;
                    (base + nn * off, nn)
                })
                .unwrap_or((p + fallback_n * off, fallback_n))
        })
        .collect()
}

#[expect(clippy::too_many_arguments, reason = "explicit surface-relative organic geometry parameters")]
fn build_single_surface_ribbon(
    target: &PolyMesh,
    points: &[Vec3],
    bbox_relative: bool,
    ray_dir: Option<Vec3>,
    off_start: f64,
    off_mid: f64,
    off_end: f64,
    project_strength: f64,
    subdivide_path: usize,
    width: f64,
    w_start: f64,
    w_end: f64,
    thickness: f64,
    th_start: f64,
    th_end: f64,
    ridges: usize,
    ridge_depth: f64,
    ridge_skew: f64,
    ridge_sharpness: f64,
    roll_start_deg: f64,
    roll_end_deg: f64,
    max_dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if points.len() < 2 {
        return Err("surface_ribbon requires at least 2 points".into());
    }
    let resolved: Vec<Vec3> = points
        .iter()
        .map(|&p| resolve_bbox_point(target, p, bbox_relative))
        .collect();
    let smooth_pts = subdivide_polyline_pinned(&resolved, subdivide_path.clamp(1, 4), false);
    let mut projected = project_curve_with_normals(
        target,
        &smooth_pts,
        off_start,
        off_mid,
        off_end,
        project_strength,
        max_dist,
        ray_dir,
    );
    let mut pos: Vec<Vec3> = projected.iter().map(|&(p, _)| p).collect();
    let mut nrm: Vec<Vec3> = projected.iter().map(|&(_, n)| n).collect();
    for _ in 0..2 {
        let len = pos.len();
        if len < 3 {
            break;
        }
        let mut next_p = pos.clone();
        let mut next_n = nrm.clone();
        for i in 1..(len - 1) {
            next_p[i] = pos[i] * 0.5 + (pos[i - 1] + pos[i + 1]) * 0.25;
            let avg_n = nrm[i] * 0.5 + (nrm[i - 1] + nrm[i + 1]) * 0.25;
            next_n[i] = if avg_n.len_sq() > 1e-12 {
                avg_n.normalized()
            } else {
                nrm[i]
            };
        }
        pos = next_p;
        nrm = next_n;
    }
    projected.clear();
    let mut dedup_p = Vec::with_capacity(pos.len());
    let mut dedup_n = Vec::with_capacity(nrm.len());
    for i in 0..pos.len() {
        if dedup_p.last().is_none_or(|&q: &Vec3| (pos[i] - q).len_sq() > 1e-10) {
            dedup_p.push(pos[i]);
            dedup_n.push(nrm[i]);
        }
    }
    if dedup_p.len() < 2 {
        return Err("surface_ribbon degenerate path".into());
    }

    let n = dedup_p.len();
    let p_segs = if ridges > 0 {
        (ridges * 4).clamp(10, 64)
    } else {
        10
    };
    let ring_verts = p_segs * 2;
    let rd = ridge_depth.clamp(0.0, 0.85);
    let rs = ridge_sharpness.clamp(0.2, 2.0);
    let w_avg = 0.5 * (w_start + w_end);
    let th_avg = 0.5 * (th_start + th_end);

    let mut mesh = PolyMesh::new();
    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(n);
    let mut prev_b = Vec3::ZERO;

    for i in 0..n {
        let t = (i as f64) / ((n - 1) as f64);
        let tangent_raw = if i == 0 {
            dedup_p[1] - dedup_p[0]
        } else if i + 1 == n {
            dedup_p[n - 1] - dedup_p[n - 2]
        } else {
            dedup_p[i + 1] - dedup_p[i - 1]
        };
        let t_dir = if tangent_raw.len_sq() > 1e-12 {
            tangent_raw.normalized()
        } else {
            Vec3::X
        };
        let raw_n = dedup_n[i];
        let mut n_dir = raw_n - t_dir * raw_n.dot(t_dir);
        if n_dir.len_sq() < 1e-10 {
            let fallback = if t_dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::Z };
            n_dir = fallback - t_dir * fallback.dot(t_dir);
        }
        n_dir = n_dir.normalized();
        let mut b_dir = t_dir.cross(n_dir).normalized();
        if i > 0 && b_dir.dot(prev_b) < 0.0 {
            b_dir = -b_dir;
            n_dir = b_dir.cross(t_dir).normalized();
        }
        prev_b = b_dir;

        let roll_rad = (roll_start_deg + (roll_end_deg - roll_start_deg) * t).to_radians();
        if roll_rad.abs() > 1e-6 {
            let (sr, cr) = roll_rad.sin_cos();
            let nb = b_dir * cr + n_dir * sr;
            let nn = n_dir * cr - b_dir * sr;
            b_dir = nb.normalized();
            n_dir = nn.normalized();
        }

        let s = (PI * t).sin();
        let cur_w = (w_start + (w_end - w_start) * t + (width - w_avg) * s).max(0.0005);
        let cur_th = (th_start + (th_end - th_start) * t + (thickness - th_avg) * s).max(0.0003);
        let half_w = 0.5 * cur_w;
        let edge_eps = (cur_th * 0.10).max(0.00012);

        let mut ring = Vec::with_capacity(ring_verts);
        for j in 0..=p_segs {
            let frac = (j as f64) / (p_segs as f64);
            let u = -1.0 + 2.0 * frac;
            let dome = (1.0 - u * u).max(0.0).powf(0.70);
            let ridge_mod = if ridges > 0 {
                let wave = (PI * (ridges as f64) * (frac + ridge_skew * t)).sin().abs();
                1.0 - rd * (1.0 - wave.powf(rs))
            } else {
                1.0
            };
            let h_top = cur_th * dome * ridge_mod;
            let pt = dedup_p[i] + b_dir * (u * half_w) + n_dir * h_top;
            ring.push(mesh.add_vert(pt));
        }
        for j in 1..p_segs {
            let frac = (j as f64) / (p_segs as f64);
            let u = 1.0 - 2.0 * frac;
            let under_dome = (1.0 - u * u).max(0.0).powf(0.75);
            let h_bot = -edge_eps - (cur_th * 0.22) * under_dome;
            let pt = dedup_p[i] + b_dir * (u * half_w) + n_dir * h_bot;
            ring.push(mesh.add_vert(pt));
        }
        rings.push(ring);
    }

    for i in 0..(n - 1) {
        for j in 0..ring_verts {
            let nj = (j + 1) % ring_verts;
            mesh.add_face(
                [rings[i][j], rings[i + 1][j], rings[i + 1][nj], rings[i][nj]].as_slice(),
                op_id,
                Some("ribbon"),
            );
        }
    }
    let inv_rv = 1.0 / (ring_verts as f64);
    let start_c = rings[0]
        .iter()
        .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
        * inv_rv;
    let start_center = mesh.add_vert(start_c);
    for j in 0..ring_verts {
        let nj = (j + 1) % ring_verts;
        mesh.add_face(
            [start_center, rings[0][j], rings[0][nj]].as_slice(),
            op_id,
            Some("ribbon_cap"),
        );
    }
    let end_c = rings[n - 1]
        .iter()
        .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
        * inv_rv;
    let end_center = mesh.add_vert(end_c);
    for j in 0..ring_verts {
        let nj = (j + 1) % ring_verts;
        mesh.add_face(
            [end_center, rings[n - 1][nj], rings[n - 1][j]].as_slice(),
            op_id,
            Some("ribbon_cap"),
        );
    }
    mesh.ensure_outward_winding();
    mesh.smooth_angle_deg = Some(72.0);
    Ok(mesh)
}

#[expect(clippy::too_many_arguments, reason = "explicit surface-relative organic geometry parameters")]
pub fn make_surface_ribbon(
    target: &PolyMesh,
    points: &[Vec3],
    bbox_relative: bool,
    ray_dir: Option<Vec3>,
    off_start: f64,
    off_mid: f64,
    off_end: f64,
    project_strength: f64,
    subdivide_path: usize,
    width: f64,
    w_start: f64,
    w_end: f64,
    thickness: f64,
    th_start: f64,
    th_end: f64,
    ridges: usize,
    ridge_depth: f64,
    ridge_skew: f64,
    ridge_sharpness: f64,
    roll_start_deg: f64,
    roll_end_deg: f64,
    mirror_x: bool,
    max_dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut out = build_single_surface_ribbon(
        target,
        points,
        bbox_relative,
        ray_dir,
        off_start,
        off_mid,
        off_end,
        project_strength,
        subdivide_path,
        width,
        w_start,
        w_end,
        thickness,
        th_start,
        th_end,
        ridges,
        ridge_depth,
        ridge_skew,
        ridge_sharpness,
        roll_start_deg,
        roll_end_deg,
        max_dist,
        op_id,
    )?;
    if mirror_x && points.iter().any(|p| p.x.abs() > 1e-7) {
        let mir_pts: Vec<Vec3> = points.iter().map(|&p| Vec3::new(-p.x, p.y, p.z)).collect();
        let mir_ray = ray_dir.map(|d| Vec3::new(-d.x, d.y, d.z));
        let mir_rib = build_single_surface_ribbon(
            target,
            &mir_pts,
            bbox_relative,
            mir_ray,
            off_start,
            off_mid,
            off_end,
            project_strength,
            subdivide_path,
            width,
            w_start,
            w_end,
            thickness,
            th_start,
            th_end,
            ridges,
            ridge_depth,
            -ridge_skew,
            ridge_sharpness,
            -roll_start_deg,
            -roll_end_deg,
            max_dist,
            op_id,
        )?;
        out.append_mesh(&mir_rib);
    }
    Ok(out)
}

#[inline]
fn strand_hash_signed(seed: u64, salt: u64) -> f64 {
    let mut z = seed
        .wrapping_add(salt.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let unit = ((z >> 11) as f64) * (1.0 / ((1u64 << 53) as f64));
    unit * 2.0 - 1.0
}

#[expect(clippy::too_many_arguments, reason = "explicit surface-relative organic geometry parameters")]
fn build_single_strand_cluster(
    target: &PolyMesh,
    points: &[Vec3],
    bbox_relative: bool,
    ray_dir: Option<Vec3>,
    off_start: f64,
    off_mid: f64,
    off_end: f64,
    project_strength: f64,
    subdivide_path: usize,
    width: f64,
    w_start: f64,
    w_end: f64,
    thickness: f64,
    th_start: f64,
    th_end: f64,
    strands: usize,
    radial_segs: usize,
    aspect: f64,
    clump_taper: f64,
    tip_flare: f64,
    twist_turns: f64,
    jitter: f64,
    seed: u64,
    roll_start_deg: f64,
    roll_end_deg: f64,
    max_dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if points.len() < 2 {
        return Err("strand_cluster requires at least 2 points".into());
    }
    let resolved: Vec<Vec3> = points
        .iter()
        .map(|&p| resolve_bbox_point(target, p, bbox_relative))
        .collect();
    let smooth_pts = subdivide_polyline_pinned(&resolved, subdivide_path.clamp(1, 4), false);
    let projected = project_curve_with_normals(
        target,
        &smooth_pts,
        off_start,
        off_mid,
        off_end,
        project_strength,
        max_dist,
        ray_dir,
    );
    let mut pos: Vec<Vec3> = projected.iter().map(|&(p, _)| p).collect();
    let mut nrm: Vec<Vec3> = projected.iter().map(|&(_, n)| n).collect();
    for _ in 0..2 {
        let len = pos.len();
        if len < 3 {
            break;
        }
        let mut next_p = pos.clone();
        let mut next_n = nrm.clone();
        for i in 1..(len - 1) {
            next_p[i] = pos[i] * 0.5 + (pos[i - 1] + pos[i + 1]) * 0.25;
            let avg_n = nrm[i] * 0.5 + (nrm[i - 1] + nrm[i + 1]) * 0.25;
            next_n[i] = if avg_n.len_sq() > 1e-12 {
                avg_n.normalized()
            } else {
                nrm[i]
            };
        }
        pos = next_p;
        nrm = next_n;
    }
    let mut dedup_p = Vec::with_capacity(pos.len());
    let mut dedup_n = Vec::with_capacity(nrm.len());
    for i in 0..pos.len() {
        if dedup_p.last().is_none_or(|&q: &Vec3| (pos[i] - q).len_sq() > 1e-10) {
            dedup_p.push(pos[i]);
            dedup_n.push(nrm[i]);
        }
    }
    if dedup_p.len() < 2 {
        return Err("strand_cluster degenerate path".into());
    }

    let n = dedup_p.len();
    let mut frames_t = Vec::with_capacity(n);
    let mut frames_n = Vec::with_capacity(n);
    let mut frames_b = Vec::with_capacity(n);
    let mut prev_b = Vec3::ZERO;
    for i in 0..n {
        let t = (i as f64) / ((n - 1) as f64);
        let tangent_raw = if i == 0 {
            dedup_p[1] - dedup_p[0]
        } else if i + 1 == n {
            dedup_p[n - 1] - dedup_p[n - 2]
        } else {
            dedup_p[i + 1] - dedup_p[i - 1]
        };
        let t_dir = if tangent_raw.len_sq() > 1e-12 {
            tangent_raw.normalized()
        } else {
            Vec3::X
        };
        let raw_n = dedup_n[i];
        let mut n_dir = raw_n - t_dir * raw_n.dot(t_dir);
        if n_dir.len_sq() < 1e-10 {
            let fallback = if t_dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::Z };
            n_dir = fallback - t_dir * fallback.dot(t_dir);
        }
        n_dir = n_dir.normalized();
        let mut b_dir = t_dir.cross(n_dir).normalized();
        if i > 0 && b_dir.dot(prev_b) < 0.0 {
            b_dir = -b_dir;
            n_dir = b_dir.cross(t_dir).normalized();
        }
        prev_b = b_dir;

        let roll_rad = (roll_start_deg + (roll_end_deg - roll_start_deg) * t).to_radians();
        if roll_rad.abs() > 1e-6 {
            let (sr, cr) = roll_rad.sin_cos();
            let nb = b_dir * cr + n_dir * sr;
            let nn = n_dir * cr - b_dir * sr;
            b_dir = nb.normalized();
            n_dir = nn.normalized();
        }
        frames_t.push(t_dir);
        frames_n.push(n_dir);
        frames_b.push(b_dir);
    }

    let n_strands = strands.clamp(1, 24);
    let r_segs = radial_segs.clamp(5, 16);
    let asp = aspect.clamp(0.25, 2.0);
    let ct = clump_taper.clamp(0.0, 1.0);
    let jit = jitter.clamp(0.0, 1.0);
    let w_avg = 0.5 * (w_start + w_end);
    let th_avg = 0.5 * (th_start + th_end);

    let mut out = PolyMesh::new();
    for k in 0..n_strands {
        let base_salt = (k as u64).wrapping_mul(17).wrapping_add(1);
        let r0 = strand_hash_signed(seed, base_salt);
        let r1 = strand_hash_signed(seed, base_salt + 1);
        let r2 = strand_hash_signed(seed, base_salt + 2);
        let r3 = strand_hash_signed(seed, base_salt + 3);
        let r4 = strand_hash_signed(seed, base_salt + 4);
        let r5 = strand_hash_signed(seed, base_salt + 5);

        let u_base = if n_strands == 1 {
            0.0
        } else {
            -1.0 + 2.0 * (k as f64) / ((n_strands - 1) as f64)
        };
        let u0 = (u_base + r0 * jit * (0.38 / (n_strands as f64).max(1.0))).clamp(-1.05, 1.05);
        let arch = (1.0 - (u0 * 0.92).powi(2)).max(0.0).powf(0.65);
        let stagger = if k % 2 == 0 { 0.14 } else { -0.10 };
        let v0 = arch * 0.52 + stagger + r1 * jit * 0.24;
        let rad_scale = (1.0 + r2 * jit * 0.28).clamp(0.55, 1.45);
        let wave_freq = 1.15 + 0.65 * r3.abs();
        let wave_phase = r4 * PI;

        let mut centers = Vec::with_capacity(n);
        let mut radii_b = Vec::with_capacity(n);
        let mut radii_n = Vec::with_capacity(n);

        for i in 0..n {
            let t = (i as f64) / ((n - 1) as f64);
            let s = (PI * t).sin();
            let cur_w = (w_start + (w_end - w_start) * t + (width - w_avg) * s).max(0.0004);
            let cur_th = (th_start + (th_end - th_start) * t + (thickness - th_avg) * s).max(0.00025);
            let half_w = 0.5 * cur_w;

            let tip_conv = if t > 0.50 {
                let u = ((t - 0.50) / 0.50).clamp(0.0, 1.0);
                1.0 - ct * u.powf(1.45)
            } else if t < 0.20 {
                let u = ((0.20 - t) / 0.20).clamp(0.0, 1.0);
                1.0 - 0.35 * ct * u.powf(1.5)
            } else {
                1.0
            };
            let wave_u = (PI * wave_freq * t + wave_phase).sin() * jit * 0.16 * s;
            let wave_v = (PI * (wave_freq * 0.85) * t - wave_phase * 0.7).cos() * jit * 0.12 * s;
            let u_eff = (u0 + wave_u) * tip_conv;
            let v_eff = v0 + wave_v;

            let twist_ang = 2.0 * PI * twist_turns * t;
            let (st, ct_ang) = twist_ang.sin_cos();
            let lat_off = (u_eff * half_w) * ct_ang - (v_eff * cur_th) * st;
            let mut n_off = (u_eff * half_w) * st + (v_eff * cur_th) * ct_ang;

            if tip_flare.abs() > 1e-7 && t > 0.55 {
                let ft = ((t - 0.55) / 0.45).clamp(0.0, 1.0);
                let flare_w = ft * ft * (3.0 - 2.0 * ft);
                n_off += tip_flare * flare_w * (1.0 + r5 * jit * 0.45);
            }

            let pt = dedup_p[i] + frames_b[i] * lat_off + frames_n[i] * n_off;
            centers.push(pt);

            let rb = ((cur_w / (n_strands as f64).max(1.0)) * 0.74 * rad_scale).max(0.00022);
            let rn = (cur_th * 0.54 * rad_scale * asp).max(0.00018);
            radii_b.push(rb);
            radii_n.push(rn);
        }

        let mut strand_mesh = PolyMesh::new();
        let mut rings: Vec<Vec<usize>> = Vec::with_capacity(n);
        for i in 0..n {
            let st_raw = if i == 0 {
                centers[1] - centers[0]
            } else if i + 1 == n {
                centers[n - 1] - centers[n - 2]
            } else {
                centers[i + 1] - centers[i - 1]
            };
            let st_dir = if st_raw.len_sq() > 1e-12 {
                st_raw.normalized()
            } else {
                frames_t[i]
            };
            let mut sn_dir = frames_n[i] - st_dir * frames_n[i].dot(st_dir);
            if sn_dir.len_sq() < 1e-10 {
                sn_dir = frames_n[i];
            }
            sn_dir = sn_dir.normalized();
            let sb_dir = st_dir.cross(sn_dir).normalized();
            let sn_dir = sb_dir.cross(st_dir).normalized();

            let rb = radii_b[i];
            let rn = radii_n[i];
            let mut ring = Vec::with_capacity(r_segs);
            for j in 0..r_segs {
                let ang = 2.0 * PI * (j as f64) / (r_segs as f64);
                let (sa, ca) = ang.sin_cos();
                let vp = centers[i] + sb_dir * (ca * rb) + sn_dir * (sa * rn);
                ring.push(strand_mesh.add_vert(vp));
            }
            rings.push(ring);
        }

        for i in 0..(n - 1) {
            for j in 0..r_segs {
                let nj = (j + 1) % r_segs;
                strand_mesh.add_face(
                    [rings[i][j], rings[i + 1][j], rings[i + 1][nj], rings[i][nj]].as_slice(),
                    op_id,
                    Some("strand"),
                );
            }
        }
        let inv_r = 1.0 / (r_segs as f64);
        let c0 = rings[0]
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + strand_mesh.verts[vi])
            * inv_r;
        let tip0 = c0 - frames_t[0] * (radii_b[0].min(radii_n[0]) * 0.65);
        let start_center = strand_mesh.add_vert(tip0);
        for j in 0..r_segs {
            let nj = (j + 1) % r_segs;
            strand_mesh.add_face(
                [start_center, rings[0][j], rings[0][nj]].as_slice(),
                op_id,
                Some("strand_cap"),
            );
        }
        let c1 = rings[n - 1]
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + strand_mesh.verts[vi])
            * inv_r;
        let tip1 = c1 + frames_t[n - 1] * (radii_b[n - 1].min(radii_n[n - 1]) * 1.15);
        let end_center = strand_mesh.add_vert(tip1);
        for j in 0..r_segs {
            let nj = (j + 1) % r_segs;
            strand_mesh.add_face(
                [end_center, rings[n - 1][nj], rings[n - 1][j]].as_slice(),
                op_id,
                Some("strand_cap"),
            );
        }
        strand_mesh.ensure_outward_winding();
        out.append_mesh(&strand_mesh);
    }

    out.smooth_angle_deg = Some(72.0);
    Ok(out)
}

#[expect(clippy::too_many_arguments, reason = "explicit surface-relative organic geometry parameters")]
pub fn make_strand_cluster(
    target: &PolyMesh,
    points: &[Vec3],
    bbox_relative: bool,
    ray_dir: Option<Vec3>,
    off_start: f64,
    off_mid: f64,
    off_end: f64,
    project_strength: f64,
    subdivide_path: usize,
    width: f64,
    w_start: f64,
    w_end: f64,
    thickness: f64,
    th_start: f64,
    th_end: f64,
    strands: usize,
    radial_segs: usize,
    aspect: f64,
    clump_taper: f64,
    tip_flare: f64,
    twist_turns: f64,
    jitter: f64,
    seed: u64,
    roll_start_deg: f64,
    roll_end_deg: f64,
    mirror_x: bool,
    max_dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut out = build_single_strand_cluster(
        target,
        points,
        bbox_relative,
        ray_dir,
        off_start,
        off_mid,
        off_end,
        project_strength,
        subdivide_path,
        width,
        w_start,
        w_end,
        thickness,
        th_start,
        th_end,
        strands,
        radial_segs,
        aspect,
        clump_taper,
        tip_flare,
        twist_turns,
        jitter,
        seed,
        roll_start_deg,
        roll_end_deg,
        max_dist,
        op_id,
    )?;
    if mirror_x && points.iter().any(|p| p.x.abs() > 1e-7) {
        let mir_pts: Vec<Vec3> = points.iter().map(|&p| Vec3::new(-p.x, p.y, p.z)).collect();
        let mir_ray = ray_dir.map(|d| Vec3::new(-d.x, d.y, d.z));
        let mir_cluster = build_single_strand_cluster(
            target,
            &mir_pts,
            bbox_relative,
            mir_ray,
            off_start,
            off_mid,
            off_end,
            project_strength,
            subdivide_path,
            width,
            w_start,
            w_end,
            thickness,
            th_start,
            th_end,
            strands,
            radial_segs,
            aspect,
            clump_taper,
            tip_flare,
            -twist_turns,
            jitter,
            seed,
            -roll_start_deg,
            -roll_end_deg,
            max_dist,
            op_id,
        )?;
        out.append_mesh(&mir_cluster);
    }
    Ok(out)
}

fn apply_single_plane_trim(
    mesh: &mut PolyMesh,
    origin: Vec3,
    normal: Vec3,
    softness: f64,
    strength: f64,
    region_radius: f64,
) {
    if normal.len_sq() < 1e-12 {
        return;
    }
    let n = normal.normalized();
    let w = strength.clamp(0.0, 1.0);
    if w <= 0.0 {
        return;
    }
    let soft = softness.max(1e-5);
    let r_mask = region_radius.max(0.0);
    for v in &mut mesh.verts {
        let rel = *v - origin;
        let dist = rel.dot(n);
        if dist <= 0.0 {
            continue;
        }
        let region_w = if r_mask > 1e-6 {
            let d_in_plane = (rel - n * dist).len();
            let u = (d_in_plane / r_mask).clamp(0.0, 1.0);
            let om = 1.0 - u;
            om * om * (3.0 - 2.0 * om)
        } else {
            1.0
        };
        if region_w <= 0.0 {
            continue;
        }
        let excess = if dist < soft {
            let t = dist / soft;
            dist * (t * t * (3.0 - 2.0 * t))
        } else {
            dist
        };
        *v = *v - n * (excess * w * region_w);
    }
}

pub fn deform_plane_trim(
    mesh: &PolyMesh,
    point: Vec3,
    bbox_relative: bool,
    normal: Vec3,
    softness: f64,
    strength: f64,
    region_radius: f64,
    mirror_x: bool,
) -> PolyMesh {
    let mut out = mesh.clone();
    if out.verts.is_empty() {
        return out;
    }
    let origin = resolve_bbox_point(&out, point, bbox_relative);
    apply_single_plane_trim(&mut out, origin, normal, softness, strength, region_radius);
    if mirror_x && (point.x.abs() > 1e-7 || normal.x.abs() > 1e-7) {
        let mir_pt = Vec3::new(-point.x, point.y, point.z);
        let mir_origin = resolve_bbox_point(&out, mir_pt, bbox_relative);
        let mir_n = Vec3::new(-normal.x, normal.y, normal.z);
        apply_single_plane_trim(&mut out, mir_origin, mir_n, softness, strength, region_radius);
    }
    out.ensure_outward_winding();
    out
}

fn project_curve_fast_for_sculpt(
    target: &PolyMesh,
    points: &[Vec3],
    max_dist: f64,
    ray_dir: Option<Vec3>,
) -> Vec<(Vec3, Vec3)> {
    let Some(raw_d) = ray_dir.filter(|d| d.len_sq() > 1e-12) else {
        return project_curve_with_normals(target, points, 0.0, 0.0, 0.0, 1.0, max_dist, ray_dir);
    };
    if points.is_empty() || target.verts.is_empty() || target.faces.is_empty() || points.len() > 48 {
        return project_curve_with_normals(target, points, 0.0, 0.0, 0.0, 1.0, max_dist, ray_dir);
    }
    let d = raw_d.normalized();
    let up = if d.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let u_ax = up.cross(d).normalized();
    let v_ax = d.cross(u_ax).normalized();
    let diag = target.aabb().size().len();
    let max_d = if max_dist.is_finite() && max_dist > 0.0 {
        max_dist
    } else {
        diag.max(1.0) * 4.0
    };
    let n = points.len();
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    let mut ray_orig = Vec::with_capacity(n);
    let mut ray_uv = Vec::with_capacity(n);
    for &p in points {
        let pu = p.dot(u_ax);
        let pv = p.dot(v_ax);
        u_min = u_min.min(pu);
        u_max = u_max.max(pu);
        v_min = v_min.min(pv);
        v_max = v_max.max(pv);
        ray_orig.push(p - d * max_d);
        ray_uv.push((pu, pv));
    }
    let eps = 1e-9;
    let mut best: Vec<Option<(f64, Vec3, Vec3)>> = vec![None; n];
    for face in &target.faces {
        let m = face.verts.len();
        if m < 3 {
            continue;
        }
        let mut fu_min = f64::INFINITY;
        let mut fu_max = f64::NEG_INFINITY;
        let mut fv_min = f64::INFINITY;
        let mut fv_max = f64::NEG_INFINITY;
        for &vi in &face.verts {
            let p = target.verts[vi];
            let fu = p.dot(u_ax);
            let fv = p.dot(v_ax);
            if fu < fu_min {
                fu_min = fu;
            }
            if fu > fu_max {
                fu_max = fu;
            }
            if fv < fv_min {
                fv_min = fv;
            }
            if fv > fv_max {
                fv_max = fv;
            }
        }
        if fu_max < u_min - eps || fu_min > u_max + eps || fv_max < v_min - eps || fv_min > v_max + eps {
            continue;
        }
        let v0 = target.verts[face.verts[0]];
        for k in 1..(m - 1) {
            let v1 = target.verts[face.verts[k]];
            let v2 = target.verts[face.verts[k + 1]];
            let e1 = v1 - v0;
            let e2 = v2 - v0;
            let pvec = d.cross(e2);
            let det = e1.dot(pvec);
            if det.abs() < 1e-12 {
                continue;
            }
            let inv_det = 1.0 / det;
            let geo_n = e1.cross(e2);
            let gn = if geo_n.len_sq() > 1e-18 {
                geo_n.normalized()
            } else {
                -d
            };
            for i in 0..n {
                let (pu, pv) = ray_uv[i];
                if pu < fu_min - eps || pu > fu_max + eps || pv < fv_min - eps || pv > fv_max + eps {
                    continue;
                }
                let tvec = ray_orig[i] - v0;
                let bu = tvec.dot(pvec) * inv_det;
                if !(-1e-7..=1.0 + 1e-7).contains(&bu) {
                    continue;
                }
                let qvec = tvec.cross(e1);
                let bv = d.dot(qvec) * inv_det;
                if bv < -1e-7 || bu + bv > 1.0 + 1e-7 {
                    continue;
                }
                let t = e2.dot(qvec) * inv_det;
                if t >= 0.0 && t <= max_d * 2.0 && best[i].is_none_or(|(bt, _, _)| t < bt) {
                    let hit_p = ray_orig[i] + d * t;
                    let n_out = if gn.dot(d) > 0.0 { -gn } else { gn };
                    best[i] = Some((t, hit_p, n_out));
                }
            }
        }
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if let Some((_, p, nm)) = best[i] {
            out.push((p, nm));
        } else {
            let p = points[i];
            let mut best_d2 = f64::INFINITY;
            let mut best_v = p;
            for &v in &target.verts {
                let d2 = (v - p).len_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_v = v;
                }
            }
            out.push((best_v, -d));
        }
    }
    out
}

#[expect(clippy::too_many_arguments, reason = "explicit surface-relative organic geometry parameters")]
pub fn deform_surface_sculpt(
    mesh: &PolyMesh,
    mode: crate::core::shaping::deform::sculpt::SculptMode,
    points: &[Vec3],
    bbox_relative: bool,
    ray_dir: Option<Vec3>,
    subdivide_path: usize,
    radius: f64,
    strength: f64,
    dir: Option<Vec3>,
    invert: bool,
    subdivs: usize,
    params: crate::core::shaping::deform::sculpt::SculptParams<'_>,
    mirror_x: bool,
    max_dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if points.is_empty() {
        return Err("[CHECK] surface_sculpt requires non-empty path or at".into());
    }
    let resolved: Vec<Vec3> = points
        .iter()
        .map(|&p| resolve_bbox_point(mesh, p, bbox_relative))
        .collect();
    let smooth_pts = if resolved.len() >= 3 && subdivide_path > 0 {
        subdivide_polyline_pinned(&resolved, subdivide_path.min(3), false)
    } else {
        resolved
    };
    let hits = project_curve_fast_for_sculpt(mesh, &smooth_pts, max_dist, ray_dir);
    let proj_pts: Vec<Vec3> = hits.iter().map(|&(p, _)| p).collect();
    let avg_n = hits
        .iter()
        .fold(Vec3::ZERO, |acc, &(_, n)| acc + n);
    let base_dir = dir.unwrap_or_else(|| {
        if avg_n.len_sq() > 1e-12 {
            avg_n.normalized()
        } else {
            Vec3::new(0.0, -1.0, 0.0)
        }
    });
    let eff_dir = if invert { -base_dir } else { base_dir };
    let mir_spec = if mirror_x && points.iter().any(|p| p.x.abs() > 1e-7) {
        let mir_raw: Vec<Vec3> = points
            .iter()
            .map(|&p| resolve_bbox_point(mesh, Vec3::new(-p.x, p.y, p.z), bbox_relative))
            .collect();
        let mir_smooth = if mir_raw.len() >= 3 && subdivide_path > 0 {
            subdivide_polyline_pinned(&mir_raw, subdivide_path.min(3), false)
        } else {
            mir_raw
        };
        let mir_ray = ray_dir.map(|d| Vec3::new(-d.x, d.y, d.z));
        let mir_hits = project_curve_fast_for_sculpt(mesh, &mir_smooth, max_dist, mir_ray);
        let mir_pts: Vec<Vec3> = mir_hits.iter().map(|&(p, _)| p).collect();
        let mir_avg_n = mir_hits.iter().fold(Vec3::ZERO, |acc, &(_, n)| acc + n);
        let mir_base_dir = dir
            .map(|d| Vec3::new(-d.x, d.y, d.z))
            .unwrap_or_else(|| {
                if mir_avg_n.len_sq() > 1e-12 {
                    mir_avg_n.normalized()
                } else {
                    Vec3::new(0.0, -1.0, 0.0)
                }
            });
        let mir_eff_dir = if invert { -mir_base_dir } else { mir_base_dir };
        Some((mir_pts, mir_eff_dir))
    } else {
        None
    };
    let mut out = crate::core::shaping::deform::sculpt::deform_sculpt_stroke(
        mesh,
        mode,
        &proj_pts,
        radius,
        strength,
        eff_dir,
        subdivs,
        params,
        op_id,
    )?;
    if let Some((mir_pts, mir_eff_dir)) = mir_spec {
        out = crate::core::shaping::deform::sculpt::deform_sculpt_stroke(
            &out,
            mode,
            &mir_pts,
            radius,
            strength,
            mir_eff_dir,
            subdivs,
            params,
            op_id,
        )?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;

    #[test]
    fn capsule_and_tapered_capsule_are_watertight_with_uvs() {
        let cap = make_capsule(0.25, 0.2, 1.2, 18, 5, true, 1);
        let inv = MeshInvariants::compute(&cap);
        assert!(inv.watertight, "capsule must be watertight: {inv:?}");
        assert!(cap.faces.iter().all(|f| f.uvs.len() == f.verts.len()));

        let limb = make_tapered_capsule(0.52, 0.44, 1.0, 16, 4, 2);
        let inv2 = MeshInvariants::compute(&limb);
        assert!(inv2.watertight, "tapered capsule must be watertight: {inv2:?}");
        let bb = limb.aabb();
        assert!(bb.min.z >= -1e-6 && bb.max.z <= 1.0 + 1e-6, "limb z bounds={:?}", bb);
    }

    #[test]
    fn open_sheet_conformal_patch_and_dynamic_ribbon_work() {
        let mut grid = Vec::new();
        for r in 0..4 {
            let mut row = Vec::new();
            for c in 0..5 {
                row.push(Vec3::new(c as f64 * 0.2, r as f64 * 0.2, 0.0));
            }
            grid.push(row);
        }
        let sheet = make_open_sheet(&grid, false, 1).expect("open sheet");
        assert_eq!(sheet.verts.len(), 20);
        assert_eq!(sheet.faces.len(), 12);
        assert!(sheet.faces.iter().all(|f| f.uvs.len() == 4));

        let patch = make_conformal_spherical_patch(1.0, 0.9, 0.75, 12, 12, 1.014, 2);
        assert_eq!(patch.faces.len(), 144);
        assert!(patch.verts.iter().all(|v| v.y < 0.0), "patch should face -Y (Z-up forward)");

        let nodes = vec![
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 0.3, 0.7),
            Vec3::new(0.0, 0.6, 0.4),
            Vec3::new(0.0, 0.9, 0.1),
        ];
        let widths = vec![0.12, 0.10, 0.08, 0.06];
        let mut ribbon = make_ribbon_from_chain(&nodes, &widths, 0.02, Vec3::new(0.0, -1.0, 0.0), 3)
            .expect("ribbon");
        let inv = MeshInvariants::compute(&ribbon);
        assert!(inv.watertight, "ribbon must be watertight: {inv:?}");

        let moved_nodes: Vec<Vec3> = nodes.iter().map(|p| *p + Vec3::new(0.15, 0.0, 0.0)).collect();
        update_ribbon_from_chain_in_place(&mut ribbon, &moved_nodes, &widths, 0.02, Vec3::new(0.0, -1.0, 0.0))
            .expect("in-place update");
        assert!(ribbon.aabb().center().x > 0.1);
    }
}
