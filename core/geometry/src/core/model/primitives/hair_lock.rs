use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::SmallVec;
use std::f64::consts::PI;

#[derive(Debug, Clone)]
pub struct HairLockParams {
    pub points: Vec<Vec3>,
    pub width: f64,
    pub thickness: f64,
    pub taper: f64,
    pub root_taper: f64,
    pub peak_t: f64,
    pub ridge: f64,
    pub segs: usize,
    pub flutes: usize,
    pub groove: f64,
    pub twist_deg: f64,
    pub out_dir: Option<Vec3>,
}

impl Default for HairLockParams {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            width: 0.036,
            thickness: 0.016,
            taper: 0.08,
            root_taper: 1.0,
            peak_t: 0.30,
            ridge: 0.0,
            segs: 16,
            flutes: 2,
            groove: 0.18,
            twist_deg: 0.0,
            out_dir: None,
        }
    }
}

fn catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f64) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    (p1 * 2.0
        + (p2 - p0) * t
        + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2
        + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3)
        * 0.5
}

fn resample_catmull_rom(ctrl: &[Vec3], segs: usize) -> Vec<Vec3> {
    if ctrl.len() == 2 {
        return (0..=segs)
            .map(|i| {
                let t = (i as f64) / (segs as f64);
                ctrl[0] + (ctrl[1] - ctrl[0]) * t
            })
            .collect();
    }
    let m = ctrl.len() - 1;
    let mut out = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let u = (i as f64) / (segs as f64) * (m as f64);
        let idx = (u.floor() as usize).min(m - 1);
        let lt = u - (idx as f64);
        let p0 = if idx == 0 {
            ctrl[0] * 2.0 - ctrl[1]
        } else {
            ctrl[idx - 1]
        };
        let p1 = ctrl[idx];
        let p2 = ctrl[idx + 1];
        let p3 = if idx + 2 >= ctrl.len() {
            ctrl[m] * 2.0 - ctrl[m - 1]
        } else {
            ctrl[idx + 2]
        };
        out.push(catmull_rom(p0, p1, p2, p3, lt));
    }
    out
}

fn ortho_unit(dir: Vec3, hint: Vec3) -> Vec3 {
    let proj = hint - dir * hint.dot(dir);
    let pl = proj.len();
    if pl > 1e-8 {
        return proj * (1.0 / pl);
    }
    let fallback = if dir.z.abs() < 0.85 {
        Vec3::new(0.0, 0.0, 1.0)
    } else {
        Vec3::new(0.0, -1.0, 0.0)
    };
    let v = dir.cross(fallback);
    let vl = v.len();
    if vl > 1e-8 {
        v * (1.0 / vl)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    }
}

fn rotate_around_axis(v: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let c = angle.cos();
    let s = angle.sin();
    v * c + axis.cross(v) * s + axis * (axis.dot(v) * (1.0 - c))
}

pub fn make_hair_lock(params: &HairLockParams, op_id: u32) -> Result<PolyMesh, String> {
    if params.points.len() < 2 {
        return Err("hair_lock requires at least 2 control points".into());
    }
    if params
        .points
        .iter()
        .any(|p| !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite())
    {
        return Err("hair_lock control points must be finite".into());
    }
    let width = params.width.abs();
    let thickness = params.thickness.abs();
    if !width.is_finite() || !thickness.is_finite() || width < 1e-5 || thickness < 1e-5 {
        return Err("hair_lock width and thickness must be positive finite values".into());
    }

    let segs = params.segs.clamp(4, 64);
    let taper = params.taper.clamp(0.02, 1.0);
    let root_taper = params.root_taper.clamp(0.02, 1.0);
    let peak_t = params.peak_t.clamp(0.05, 0.85);
    let ridge_amp = params.ridge.clamp(0.0, 1.0);
    let flutes = params.flutes.min(6);
    let groove = params.groove.clamp(0.0, 0.45);
    let twist_rad = params.twist_deg.to_radians();
    let ring_n = (flutes.max(1) * 4 + 4).clamp(8, 24);

    let pts = resample_catmull_rom(&params.points, segs);
    let mut tangents = Vec::with_capacity(pts.len());
    for i in 0..pts.len() {
        let d = if i == 0 {
            pts[1] - pts[0]
        } else if i + 1 == pts.len() {
            pts[i] - pts[i - 1]
        } else {
            pts[i + 1] - pts[i - 1]
        };
        let dl = d.len();
        tangents.push(if dl > 1e-9 {
            d * (1.0 / dl)
        } else {
            Vec3::new(0.0, 0.0, -1.0)
        });
    }

    let hint = params.out_dir.unwrap_or(Vec3::new(0.0, -1.0, 0.0));
    let mut nrm = ortho_unit(tangents[0], hint);
    let mut out = PolyMesh::new();
    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(pts.len());

    for i in 0..pts.len() {
        if i > 0 {
            let t_prev = tangents[i - 1];
            let t_curr = tangents[i];
            let axis = t_prev.cross(t_curr);
            let al = axis.len();
            if al > 1e-7 {
                let cos_a = t_prev.dot(t_curr).clamp(-1.0, 1.0);
                let ang = cos_a.acos();
                nrm = rotate_around_axis(nrm, axis * (1.0 / al), ang);
            }
            nrm = ortho_unit(t_curr, nrm);
        }

        let t = (i as f64) / ((pts.len() - 1) as f64);
        let twist = twist_rad * t;
        let t_curr = tangents[i];
        let cur_n = rotate_around_axis(nrm, t_curr, twist);
        let cur_s = t_curr.cross(cur_n);

        let root_swell = if root_taper < 0.999 {
            1.0
        } else {
            1.0 + 0.14 * (t * PI).sin()
        };
        let env = if root_taper >= 0.999 {
            (1.0 - (1.0 - taper) * t.powf(1.35)).max(taper * 0.65)
        } else if t <= peak_t {
            let u = (t / peak_t).clamp(0.0, 1.0);
            let s = u * u * (3.0 - 2.0 * u);
            root_taper + (1.0 - root_taper) * s
        } else {
            let u = ((t - peak_t) / (1.0 - peak_t)).clamp(0.0, 1.0);
            (1.0 - (1.0 - taper) * u.powf(1.45)).max(taper * 0.65)
        };
        let hw = width * 0.5 * env * root_swell;
        let ht = thickness * 0.5 * env * (0.95 + 0.15 * (t * PI).sin());

        let mut ring = Vec::with_capacity(ring_n);
        for j in 0..ring_n {
            let a = (j as f64) / (ring_n as f64) * 2.0 * PI;
            let ca = a.cos();
            let sa = a.sin();
            let flute_mod = if flutes > 0 && sa > 0.0 {
                1.0 + groove * ((flutes as f64) * a * 2.0).cos() * sa
            } else {
                1.0
            };
            let crest = if ridge_amp > 0.0 && sa > 0.0 {
                let center = (1.0 - ca.abs()).clamp(0.0, 1.0);
                ridge_amp * center * center * sa
            } else {
                0.0
            };
            let camber_k = if ridge_amp > 0.0 { 0.24 } else { 0.18 };
            let camber = -camber_k * ht * (1.0 - ca * ca);
            let edge_pinch = if ridge_amp > 0.0 {
                1.0 - 0.35 * ridge_amp * ca * ca
            } else {
                1.0
            };
            let local_x = ca * hw;
            let local_y = (sa * ht * flute_mod * edge_pinch) + crest * ht + camber;
            let pos = pts[i] + cur_s * local_x + cur_n * local_y;
            ring.push(out.add_vert(pos));
        }
        rings.push(ring);
    }

    let n_segs = (rings.len() - 1).max(1) as f32;
    let rn_f = ring_n as f32;
    for i in 0..(rings.len() - 1) {
        let r0 = &rings[i];
        let r1 = &rings[i + 1];
        let v0 = (i as f32) / n_segs;
        let v1 = ((i + 1) as f32) / n_segs;
        for j in 0..ring_n {
            let jn = (j + 1) % ring_n;
            let u0 = (j as f32) / rn_f;
            let u1 = ((j + 1) as f32) / rn_f;
            let mut face: SmallVec<[usize; 4]> = SmallVec::new();
            face.push(r0[jn]);
            face.push(r0[j]);
            face.push(r1[j]);
            face.push(r1[jn]);
            let fi = out.add_face(face, op_id, None);
            out.faces[fi].uvs = vec![[u1, v0], [u0, v0], [u0, v1], [u1, v1]];
        }
    }

    let root_off = if root_taper < 0.999 {
        tangents[0] * (-thickness * root_taper * 0.40)
    } else {
        Vec3::new(0.0, 0.0, 0.0)
    };
    let root_c = out.add_vert(pts[0] + root_off);
    for j in 0..ring_n {
        let jn = (j + 1) % ring_n;
        let u0 = (j as f32) / rn_f;
        let u1 = ((j + 1) as f32) / rn_f;
        let mut face: SmallVec<[usize; 4]> = SmallVec::new();
        face.push(root_c);
        face.push(rings[0][j]);
        face.push(rings[0][jn]);
        let fi = out.add_face(face, op_id, None);
        out.faces[fi].uvs = vec![[0.5, 0.0], [u0, 0.0], [u1, 0.0]];
    }

    let last = rings.len() - 1;
    let tip_dir = tangents[last];
    let tip_c = out.add_vert(pts[last] + tip_dir * (thickness * taper * 0.65));
    for j in 0..ring_n {
        let jn = (j + 1) % ring_n;
        let u0 = (j as f32) / rn_f;
        let u1 = ((j + 1) as f32) / rn_f;
        let mut face: SmallVec<[usize; 4]> = SmallVec::new();
        face.push(tip_c);
        face.push(rings[last][jn]);
        face.push(rings[last][j]);
        let fi = out.add_face(face, op_id, None);
        out.faces[fi].uvs = vec![[0.5, 1.0], [u1, 1.0], [u0, 1.0]];
    }

    out.smooth_angle_deg = Some(115.0);
    out.weighted_normals = true;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn hair_lock_builds_closed_tapered_ribbon_from_curve() {
        let p = HairLockParams {
            points: vec![
                Vec3::new(0.0, 0.0, 0.20),
                Vec3::new(0.04, -0.02, 0.14),
                Vec3::new(0.06, -0.03, 0.06),
                Vec3::new(0.03, -0.02, 0.0),
            ],
            width: 0.040,
            thickness: 0.016,
            taper: 0.08,
            segs: 14,
            flutes: 3,
            groove: 0.20,
            twist_deg: 18.0,
            out_dir: Some(Vec3::new(0.0, -1.0, 0.0)),
            ..Default::default()
        };
        let m = make_hair_lock(&p, 1).expect("hair_lock");
        assert!(m.verts.len() > 80);
        assert!(m.faces.len() > 80);
        assert!(m
            .verts
            .iter()
            .all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));

        let mut edge_cnt: HashMap<(usize, usize), usize> = HashMap::new();
        for f in &m.faces {
            let k = f.verts.len();
            for i in 0..k {
                let a = f.verts[i];
                let b = f.verts[(i + 1) % k];
                let key = if a < b { (a, b) } else { (b, a) };
                *edge_cnt.entry(key).or_insert(0) += 1;
            }
        }
        assert!(
            edge_cnt.values().all(|&c| c == 2),
            "hair_lock must be a closed manifold shell"
        );

        let root_span = m
            .verts
            .iter()
            .filter(|v| v.z > 0.18)
            .map(|v| v.x)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(mn, mx), x| {
                (mn.min(x), mx.max(x))
            });
        let tip_span = m
            .verts
            .iter()
            .filter(|v| v.z < 0.02)
            .map(|v| v.x)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(mn, mx), x| {
                (mn.min(x), mx.max(x))
            });
        assert!((root_span.1 - root_span.0) > (tip_span.1 - tip_span.0) * 2.0);
        assert!(make_hair_lock(&HairLockParams::default(), 1).is_err());
    }

    #[test]
    fn hair_lock_root_taper_swells_at_mid_and_stays_watertight() {
        let p = HairLockParams {
            points: vec![
                Vec3::new(0.0, 0.0, 0.30),
                Vec3::new(0.0, -0.04, 0.20),
                Vec3::new(0.0, -0.06, 0.10),
                Vec3::new(0.0, -0.04, 0.0),
            ],
            width: 0.08,
            thickness: 0.036,
            taper: 0.08,
            root_taper: 0.12,
            peak_t: 0.35,
            ridge: 0.45,
            segs: 18,
            flutes: 1,
            groove: 0.08,
            twist_deg: 0.0,
            out_dir: Some(Vec3::new(0.0, -1.0, 0.0)),
        };
        let m = make_hair_lock(&p, 2).expect("hair_lock root_taper");
        let span_x = |z0: f64, z1: f64| {
            let (mn, mx) = m
                .verts
                .iter()
                .filter(|v| v.z >= z0 && v.z <= z1)
                .map(|v| v.x)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
                    (a.min(x), b.max(x))
                });
            mx - mn
        };
        let root_w = span_x(0.285, 0.32);
        let mid_w = span_x(0.16, 0.24);
        let tip_w = span_x(-0.02, 0.02);
        assert!(mid_w > root_w * 3.0);
        assert!(mid_w > tip_w * 3.0);

        let mut edge_cnt: HashMap<(usize, usize), usize> = HashMap::new();
        for f in &m.faces {
            let k = f.verts.len();
            for i in 0..k {
                let a = f.verts[i];
                let b = f.verts[(i + 1) % k];
                let key = if a < b { (a, b) } else { (b, a) };
                *edge_cnt.entry(key).or_insert(0) += 1;
            }
        }
        assert!(edge_cnt.values().all(|&c| c == 2));
        assert!(m.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
        let (v_min, v_max) = m
            .faces
            .iter()
            .flat_map(|f| f.uvs.iter().map(|uv| uv[1]))
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            });
        assert!((v_min - 0.0).abs() < 1e-5 && (v_max - 1.0).abs() < 1e-5);
    }
}
