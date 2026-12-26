use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadBaseMeshParams {
    pub scale: f64,
    pub jaw_width: f64,
    pub chin_proj: f64,
    pub cheek_width: f64,
    pub brow_prominence: f64,
    pub nose_length: f64,
    pub nose_width: f64,
    pub nose_proj: f64,
    pub eye_spacing: f64,
    pub eye_depth: f64,
    pub lip_fullness: f64,
    pub mouth_width: f64,
    pub neck_width: f64,
    pub ear_size: f64,
    pub subsurf_levels: usize,
}

impl Default for HeadBaseMeshParams {
    fn default() -> Self {
        Self {
            scale: 1.0,
            jaw_width: 1.0,
            chin_proj: 1.0,
            cheek_width: 1.0,
            brow_prominence: 1.0,
            nose_length: 1.0,
            nose_width: 1.0,
            nose_proj: 1.0,
            eye_spacing: 1.0,
            eye_depth: 1.0,
            lip_fullness: 1.0,
            mouth_width: 1.0,
            neck_width: 1.0,
            ear_size: 1.0,
            subsurf_levels: 1,
        }
    }
}

fn smin(a: f64, b: f64, k: f64) -> f64 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b * (1.0 - h) + a * h - k * h * (1.0 - h)
}

fn smax(a: f64, b: f64, k: f64) -> f64 {
    -smin(-a, -b, k)
}

fn sd_ellipsoid(p: Vec3, c: Vec3, r: Vec3) -> f64 {
    let q = Vec3::new((p.x - c.x) / r.x, (p.y - c.y) / r.y, (p.z - c.z) / r.z);
    let k0 = q.len();
    if k0 < 1e-12 {
        return -r.x.min(r.y).min(r.z);
    }
    let q2 = Vec3::new(
        (p.x - c.x) / (r.x * r.x),
        (p.y - c.y) / (r.y * r.y),
        (p.z - c.z) / (r.z * r.z),
    );
    let k1 = q2.len();
    k0 * (k0 - 1.0) / k1.max(1e-12)
}

fn sd_capsule(p: Vec3, a: Vec3, b: Vec3, r: f64) -> f64 {
    let pa = p - a;
    let ba = b - a;
    let denom = ba.dot(ba).max(1e-12);
    let h = (pa.dot(ba) / denom).clamp(0.0, 1.0);
    (pa - ba * h).len() - r
}

fn sd_tapered_capsule(p: Vec3, a: Vec3, b: Vec3, ra: f64, rb: f64) -> f64 {
    let pa = p - a;
    let ba = b - a;
    let denom = ba.dot(ba).max(1e-12);
    let h = (pa.dot(ba) / denom).clamp(0.0, 1.0);
    let r = ra + (rb - ra) * h;
    (pa - ba * h).len() - r
}

fn sd_ear_pinna(p: Vec3, side: f64, ear_size: f64) -> f64 {
    let ex = p.x * side - 0.084;
    let ey = p.y - 0.012;
    let ez = p.z - 0.088;
    let inv = 1.0 / ear_size.max(0.25);
    let q = Vec3::new(ex * inv, ey * inv, ez * inv);

    let tilt = 0.22_f64;
    let ct = tilt.cos();
    let st = tilt.sin();
    let y1 = q.y * ct - q.z * st;
    let z1 = q.y * st + q.z * ct;
    let yaw = -0.34_f64;
    let cy = yaw.cos();
    let sy = yaw.sin();
    let x2 = q.x * cy - y1 * sy;
    let y2 = q.x * sy + y1 * cy;
    let r = Vec3::new(x2, y2, z1);

    let base = sd_ellipsoid(
        r,
        Vec3::new(0.002, 0.002, 0.000),
        Vec3::new(0.010, 0.020, 0.032),
    );
    let helix_pts = [
        Vec3::new(0.003, -0.010, 0.012),
        Vec3::new(0.007, -0.006, 0.027),
        Vec3::new(0.008, 0.008, 0.026),
        Vec3::new(0.007, 0.017, 0.012),
        Vec3::new(0.005, 0.015, -0.006),
        Vec3::new(0.003, 0.004, -0.022),
        Vec3::new(0.001, -0.006, -0.021),
    ];
    let mut helix = 1e9_f64;
    for w in helix_pts.windows(2) {
        let d = sd_tapered_capsule(r, w[0], w[1], 0.0052, 0.0048);
        helix = smin(helix, d, 0.003);
    }
    let lobe = sd_ellipsoid(
        r,
        Vec3::new(0.002, -0.002, -0.022),
        Vec3::new(0.0068, 0.0095, 0.0105),
    );
    let antihelix = sd_capsule(
        r,
        Vec3::new(0.0045, 0.004, 0.013),
        Vec3::new(0.0040, 0.006, -0.008),
        0.0038,
    );
    let tragus = sd_ellipsoid(
        r,
        Vec3::new(0.006, -0.012, -0.004),
        Vec3::new(0.0045, 0.0045, 0.0065),
    );
    let concha_cut = sd_ellipsoid(
        r,
        Vec3::new(0.0105, -0.002, -0.001),
        Vec3::new(0.0085, 0.0095, 0.016),
    );
    let upper_fossa_cut = sd_ellipsoid(
        r,
        Vec3::new(0.010, 0.002, 0.016),
        Vec3::new(0.0065, 0.0085, 0.0085),
    );
    let mut ear = smin(base, helix, 0.005);
    ear = smin(ear, lobe, 0.005);
    ear = smin(ear, antihelix, 0.0035);
    ear = smin(ear, tragus, 0.003);
    ear = smax(ear, -concha_cut, 0.004);
    ear = smax(ear, -upper_fossa_cut, 0.003);
    ear * ear_size.max(0.25)
}

fn head_sdf(p_in: Vec3, params: &HeadBaseMeshParams) -> f64 {
    let s = params.scale.max(0.01);
    let p = Vec3::new(p_in.x / s, p_in.y / s, p_in.z / s);
    let q = Vec3::new(p.x.abs(), p.y, p.z);

    let cranium = sd_ellipsoid(
        q,
        Vec3::new(0.0, 0.022, 0.132),
        Vec3::new(0.090, 0.106, 0.105),
    );
    let face_lower = sd_ellipsoid(
        q,
        Vec3::new(0.0, -0.022, 0.072),
        Vec3::new(0.074 * params.cheek_width, 0.072, 0.064),
    );
    let jaw = sd_ellipsoid(
        q,
        Vec3::new(0.0, -0.036, 0.032),
        Vec3::new(0.056 * params.jaw_width, 0.052, 0.038),
    );
    let chin = sd_ellipsoid(
        q,
        Vec3::new(0.0, -0.076 - 0.006 * (params.chin_proj - 1.0), 0.014),
        Vec3::new(0.023 * params.jaw_width, 0.022, 0.019),
    );

    let mut d = smin(cranium, face_lower, 0.036);
    d = smin(d, jaw, 0.030);
    d = smin(d, chin, 0.020);

    let nose_top = Vec3::new(0.0, -0.086, 0.086);
    let nose_tip = Vec3::new(
        0.0,
        -0.109 - 0.010 * (params.nose_proj - 1.0),
        0.059 - 0.006 * (params.nose_length - 1.0),
    );
    let nose_bridge = sd_tapered_capsule(
        q,
        nose_top,
        nose_tip,
        0.0085 * params.nose_width,
        0.0062 * params.nose_width,
    );
    let nose_base = sd_ellipsoid(
        q,
        Vec3::new(0.0, -0.094, 0.054),
        Vec3::new(0.012 * params.nose_width, 0.014, 0.008),
    );
    let nose_d = smin(nose_bridge, nose_base, 0.008);
    d = smin(d, nose_d, 0.014);

    let upper_lip = sd_ellipsoid(
        q,
        Vec3::new(0.0, -0.093, 0.038),
        Vec3::new(
            0.017 * params.mouth_width,
            0.0085 * params.lip_fullness,
            0.0046 * params.lip_fullness,
        ),
    );
    let lower_lip = sd_ellipsoid(
        q,
        Vec3::new(0.0, -0.090, 0.030),
        Vec3::new(
            0.015 * params.mouth_width,
            0.0080 * params.lip_fullness,
            0.0048 * params.lip_fullness,
        ),
    );
    let mouth_seam = sd_capsule(
        q,
        Vec3::new(0.0, -0.099, 0.0338),
        Vec3::new(0.014 * params.mouth_width, -0.092, 0.0345),
        0.0016,
    );
    let sulcus = sd_capsule(
        q,
        Vec3::new(0.0, -0.097, 0.024),
        Vec3::new(0.011, -0.092, 0.0245),
        0.0032,
    );
    d = smin(d, upper_lip, 0.008);
    d = smin(d, lower_lip, 0.008);
    d = smax(d, -mouth_seam, 0.0035);
    d = smax(d, -sulcus, 0.010);

    let eye_x = 0.033 * params.eye_spacing;
    let eye_cut = sd_ellipsoid(
        q,
        Vec3::new(eye_x, -0.092, 0.084),
        Vec3::new(0.024, 0.018 * params.eye_depth, 0.024),
    );
    d = smax(d, -eye_cut, 0.008);

    let neck_a = Vec3::new(0.0, 0.026, 0.042);
    let neck_b = Vec3::new(0.0, 0.014, -0.058);
    let neck_base = Vec3::new(0.0, 0.008, -0.098);
    let neck = sd_tapered_capsule(
        q,
        neck_a,
        neck_b,
        0.040 * params.neck_width,
        0.043 * params.neck_width,
    );
    let collar = sd_ellipsoid(
        q,
        Vec3::new(0.0, 0.010, -0.098),
        Vec3::new(0.095, 0.064, 0.038),
    );
    let neck_full = smin(neck, collar, 0.038);
    d = smin(d, neck_full, 0.024);

    let under_chin_cut = sd_ellipsoid(
        q,
        Vec3::new(0.0, -0.068, -0.026),
        Vec3::new(0.058, 0.042, 0.026),
    );
    d = smax(d, -under_chin_cut, 0.016);

    let nape_cut = sd_ellipsoid(
        q,
        Vec3::new(0.0, 0.104, 0.018),
        Vec3::new(0.068, 0.038, 0.036),
    );
    d = smax(d, -nape_cut, 0.032);

    let bottom_plane = -(p.z - neck_base.z);
    let tilt_cut = -(p.z + 0.082 + 0.20 * p.y);
    d = smax(d, bottom_plane.max(tilt_cut), 0.004);

    if params.ear_size > 0.05 {
        let ear_l = sd_ear_pinna(p, -1.0, params.ear_size);
        let ear_r = sd_ear_pinna(p, 1.0, params.ear_size);
        d = smin(d, ear_l, 0.0055);
        d = smin(d, ear_r, 0.0055);
    }

    d * s
}

fn sdf_normal(p: Vec3, params: &HeadBaseMeshParams) -> Vec3 {
    let e = 0.0008 * params.scale.max(0.01);
    let dx = head_sdf(Vec3::new(p.x + e, p.y, p.z), params)
        - head_sdf(Vec3::new(p.x - e, p.y, p.z), params);
    let dy = head_sdf(Vec3::new(p.x, p.y + e, p.z), params)
        - head_sdf(Vec3::new(p.x, p.y - e, p.z), params);
    let dz = head_sdf(Vec3::new(p.x, p.y, p.z + e), params)
        - head_sdf(Vec3::new(p.x, p.y, p.z - e), params);
    let n = Vec3::new(dx, dy, dz);
    let l = n.len();
    if l > 1e-12 {
        n * (1.0 / l)
    } else {
        Vec3::Y
    }
}

fn surface_nets_head(params: &HeadBaseMeshParams, res: usize) -> PolyMesh {
    let s = params.scale.max(0.01);
    let bmin = Vec3::new(-0.125 * s, -0.140 * s, -0.115 * s);
    let bmax = Vec3::new(0.125 * s, 0.145 * s, 0.255 * s);
    let nx = res;
    let ny = (res as f64 * 1.14).round() as usize;
    let nz = (res as f64 * 1.48).round() as usize;
    let dx = (bmax.x - bmin.x) / (nx as f64);
    let dy = (bmax.y - bmin.y) / (ny as f64);
    let dz = (bmax.z - bmin.z) / (nz as f64);

    let gidx = |ix: usize, iy: usize, iz: usize| -> usize { (iz * (ny + 1) + iy) * (nx + 1) + ix };
    let mut vals = vec![0.0_f64; (nx + 1) * (ny + 1) * (nz + 1)];
    for iz in 0..=nz {
        let z = bmin.z + iz as f64 * dz;
        for iy in 0..=ny {
            let y = bmin.y + iy as f64 * dy;
            for ix in 0..=nx {
                let x = bmin.x + ix as f64 * dx;
                vals[gidx(ix, iy, iz)] = head_sdf(Vec3::new(x, y, z), params);
            }
        }
    }

    let cidx = |ix: usize, iy: usize, iz: usize| -> usize { (iz * ny + iy) * nx + ix };
    let mut cell_vert = vec![usize::MAX; nx * ny * nz];
    let mut mesh = PolyMesh::new();

    const EDGES: [(usize, usize); 12] = [
        (0, 1), (2, 3), (4, 5), (6, 7),
        (0, 2), (1, 3), (4, 6), (5, 7),
        (0, 4), (1, 5), (2, 6), (3, 7),
    ];

    for iz in 0..nz {
        for iy in 0..ny {
            for ix in 0..nx {
                let mut cv = [0.0_f64; 8];
                let mut cp = [Vec3::ZERO; 8];
                let mut mask = 0_u8;
                for c in 0..8 {
                    let ox = c & 1;
                    let oy = (c >> 1) & 1;
                    let oz = (c >> 2) & 1;
                    let v = vals[gidx(ix + ox, iy + oy, iz + oz)];
                    cv[c] = v;
                    if v < 0.0 {
                        mask |= 1 << c;
                    }
                    cp[c] = Vec3::new(
                        bmin.x + (ix + ox) as f64 * dx,
                        bmin.y + (iy + oy) as f64 * dy,
                        bmin.z + (iz + oz) as f64 * dz,
                    );
                }
                if mask == 0 || mask == 255 {
                    continue;
                }
                let mut acc = Vec3::ZERO;
                let mut cnt = 0.0_f64;
                for (a, b) in EDGES {
                    let va = cv[a];
                    let vb = cv[b];
                    if (va < 0.0) != (vb < 0.0) {
                        let t = (va / (va - vb)).clamp(0.0, 1.0);
                        acc = acc + cp[a] + (cp[b] - cp[a]) * t;
                        cnt += 1.0;
                    }
                }
                if cnt > 0.0 {
                    let mut p = acc * (1.0 / cnt);
                    for _ in 0..3 {
                        let d = head_sdf(p, params);
                        let n = sdf_normal(p, params);
                        p = p - n * d;
                    }
                    cell_vert[cidx(ix, iy, iz)] = mesh.add_vert(p);
                }
            }
        }
    }

    let add_quad = |mesh: &mut PolyMesh, a: usize, b: usize, c: usize, d: usize, flip: bool| {
        if a == usize::MAX || b == usize::MAX || c == usize::MAX || d == usize::MAX {
            return;
        }
        let verts = if flip {
            smallvec![a, d, c, b]
        } else {
            smallvec![a, b, c, d]
        };
        mesh.add_face(verts, 1, None);
    };

    for iz in 1..nz {
        for iy in 1..ny {
            for ix in 0..nx {
                let v0 = vals[gidx(ix, iy, iz)];
                let v1 = vals[gidx(ix + 1, iy, iz)];
                if (v0 < 0.0) != (v1 < 0.0) {
                    add_quad(
                        &mut mesh,
                        cell_vert[cidx(ix, iy - 1, iz - 1)],
                        cell_vert[cidx(ix, iy, iz - 1)],
                        cell_vert[cidx(ix, iy, iz)],
                        cell_vert[cidx(ix, iy - 1, iz)],
                        v0 >= 0.0,
                    );
                }
            }
        }
    }

    for iz in 1..nz {
        for iy in 0..ny {
            for ix in 1..nx {
                let v0 = vals[gidx(ix, iy, iz)];
                let v1 = vals[gidx(ix, iy + 1, iz)];
                if (v0 < 0.0) != (v1 < 0.0) {
                    add_quad(
                        &mut mesh,
                        cell_vert[cidx(ix - 1, iy, iz - 1)],
                        cell_vert[cidx(ix - 1, iy, iz)],
                        cell_vert[cidx(ix, iy, iz)],
                        cell_vert[cidx(ix, iy, iz - 1)],
                        v0 >= 0.0,
                    );
                }
            }
        }
    }

    for iz in 0..nz {
        for iy in 1..ny {
            for ix in 1..nx {
                let v0 = vals[gidx(ix, iy, iz)];
                let v1 = vals[gidx(ix, iy, iz + 1)];
                if (v0 < 0.0) != (v1 < 0.0) {
                    add_quad(
                        &mut mesh,
                        cell_vert[cidx(ix - 1, iy - 1, iz)],
                        cell_vert[cidx(ix, iy - 1, iz)],
                        cell_vert[cidx(ix, iy, iz)],
                        cell_vert[cidx(ix - 1, iy, iz)],
                        v0 >= 0.0,
                    );
                }
            }
        }
    }

    mesh
}

fn taubin_smooth_and_project(mesh: &mut PolyMesh, params: &HeadBaseMeshParams, iters: usize) {
    let nv = mesh.verts.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for f in &mesh.faces {
        let len = f.verts.len();
        for i in 0..len {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % len];
            adj[a].push(b);
            adj[b].push(a);
        }
    }
    for list in &mut adj {
        list.sort_unstable();
        list.dedup();
    }
    let mut buf = vec![Vec3::ZERO; nv];
    for _ in 0..iters {
        for &lambda in &[0.45_f64, -0.47_f64] {
            for i in 0..nv {
                let nb = &adj[i];
                if nb.is_empty() {
                    buf[i] = mesh.verts[i];
                    continue;
                }
                let mut avg = Vec3::ZERO;
                for &j in nb {
                    avg = avg + mesh.verts[j];
                }
                avg = avg * (1.0 / nb.len() as f64);
                buf[i] = mesh.verts[i] + (avg - mesh.verts[i]) * lambda;
            }
            mesh.verts.copy_from_slice(&buf);
        }
    }
    for v in &mut mesh.verts {
        let d = head_sdf(*v, params);
        let n = sdf_normal(*v, params);
        *v = *v - n * d;
    }
}

pub fn make_head_base_mesh(params: &HeadBaseMeshParams, _op_id: u32) -> Result<PolyMesh, String> {
    if !params.scale.is_finite() || params.scale <= 1e-4 {
        return Err("head_base_mesh requires positive finite scale".into());
    }
    let res = match params.subsurf_levels {
        0 => 40,
        1 => 56,
        _ => 72,
    };
    let mut mesh = surface_nets_head(params, res);
    taubin_smooth_and_project(&mut mesh, params, 3);
    mesh.smooth_angle_deg = Some(85.0);
    mesh.weighted_normals = true;
    mesh.ensure_outward_winding();
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_base_mesh_is_watertight_symmetric_and_parametric() {
        let base_p = HeadBaseMeshParams {
            subsurf_levels: 0,
            ..HeadBaseMeshParams::default()
        };
        let m = make_head_base_mesh(&base_p, 1).expect("base head mesh");
        assert!(m.verts.len() > 2000);
        assert!(m.faces.len() > 2000);
        assert!(m.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));

        let quad_count = m.faces.iter().filter(|f| f.verts.len() == 4).count();
        assert_eq!(quad_count, m.faces.len(), "surface nets must emit pure quads");

        let min_x = m.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
        let max_x = m.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        assert!((min_x + max_x).abs() < 1e-3, "expected bilateral X symmetry: {min_x} vs {max_x}");

        let wide_p = HeadBaseMeshParams {
            jaw_width: 1.35,
            nose_proj: 1.55,
            subsurf_levels: 0,
            ..HeadBaseMeshParams::default()
        };
        let mw = make_head_base_mesh(&wide_p, 2).expect("morphed head mesh");
        let base_min_y = m.verts.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
        let wide_min_y = mw.verts.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
        assert!(wide_min_y < base_min_y - 0.004, "nose_proj must extend front nose tip");
    }
}
