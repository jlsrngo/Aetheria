use crate::core::primitives::head_zones::HeadZoneFrame;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::SmallVec;
use std::collections::HashMap;
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HairGroomStyle {
    SideSweep,
    Pompadour,
    SlickBack,
    ShortWave,
    Bob,
    LongWave,
    Ponytail,
}

impl HairGroomStyle {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "side_sweep" | "sweep" => Ok(Self::SideSweep),
            "pompadour" | "hero" => Ok(Self::Pompadour),
            "slick_back" | "slick" => Ok(Self::SlickBack),
            "short_wave" | "wave" | "short" => Ok(Self::ShortWave),
            "bob" | "chin_bob" | "medium" => Ok(Self::Bob),
            "long_wave" | "long" => Ok(Self::LongWave),
            "ponytail" | "pony" => Ok(Self::Ponytail),
            other => Err(format!("unknown hair groom style '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeroLockStyle {
    None,
    SCurl,
}

impl HeroLockStyle {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "none" | "" | "off" => Ok(Self::None),
            "s_curl" | "scurl" | "curl" => Ok(Self::SCurl),
            other => Err(format!("unknown hero lock style '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadHairGroomParams {
    pub style: HairGroomStyle,
    pub part_x: f64,
    pub volume: f64,
    pub wave_amp: f64,
    pub wave_freq: f64,
    pub clump_count: usize,
    pub strands_per_clump: usize,
    pub groove_depth: f64,
    pub hero_lock: HeroLockStyle,
}

impl Default for HeadHairGroomParams {
    fn default() -> Self {
        Self {
            style: HairGroomStyle::SideSweep,
            part_x: 0.28,
            volume: 0.013,
            wave_amp: 0.004,
            wave_freq: 2.2,
            clump_count: 36,
            strands_per_clump: 5,
            groove_depth: 0.24,
            hero_lock: HeroLockStyle::None,
        }
    }
}

fn compute_vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut vn = vec![Vec3::ZERO; mesh.verts.len()];
    for f in &mesh.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let a = mesh.verts[f.verts[0]];
        let b = mesh.verts[f.verts[1]];
        let c = mesh.verts[f.verts[2]];
        let fnrm = (b - a).cross(c - a);
        for &vi in &f.verts {
            vn[vi] = vn[vi] + fnrm;
        }
    }
    for n in &mut vn {
        let l = n.len();
        if l > 1e-12 {
            *n = *n * (1.0 / l);
        }
    }
    vn
}

fn smooth_snap_to_head(
    head: &PolyMesh,
    normals: &[Vec3],
    target: Vec3,
    z_floor: f64,
    scale: f64,
    offset: f64,
) -> (Vec3, Vec3) {
    let eps = (0.009 * scale).max(1e-5);
    let eps2 = eps * eps;
    let k_max = 10usize;
    let mut best: SmallVec<[(f64, usize); 10]> = SmallVec::new();

    for (i, &v) in head.verts.iter().enumerate() {
        if v.z < z_floor {
            continue;
        }
        let d = v - target;
        let d2 = d.dot(d);
        if best.len() < k_max {
            best.push((d2, i));
            best.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        } else if d2 < best[k_max - 1].0 {
            best[k_max - 1] = (d2, i);
            best.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        }
    }

    if best.is_empty() {
        return (target, Vec3::new(0.0, 0.0, 1.0));
    }

    let mut pos = Vec3::ZERO;
    let mut nrm = Vec3::ZERO;
    let mut wsum = 0.0;
    for &(d2, idx) in &best {
        let w = 1.0 / ((d2 + eps2) * (d2 + eps2));
        pos = pos + head.verts[idx] * w;
        nrm = nrm + normals[idx] * w;
        wsum += w;
    }
    if wsum > 1e-18 {
        pos = pos * (1.0 / wsum);
        nrm = nrm * (1.0 / wsum);
    }
    let nl = nrm.len();
    let unit_n = if nl > 1e-9 {
        nrm * (1.0 / nl)
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };
    (pos + unit_n * offset, unit_n)
}

fn smooth_chain(pts: &mut [(Vec3, Vec3)], iters: usize) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let mut tmp_p = vec![Vec3::ZERO; n];
    let mut tmp_n = vec![Vec3::ZERO; n];
    for _ in 0..iters {
        tmp_p[0] = pts[0].0;
        tmp_n[0] = pts[0].1;
        tmp_p[n - 1] = pts[n - 1].0;
        tmp_n[n - 1] = pts[n - 1].1;
        for i in 1..(n - 1) {
            tmp_p[i] = pts[i].0 * 0.5 + (pts[i - 1].0 + pts[i + 1].0) * 0.25;
            let avg_n = pts[i].1 * 0.5 + (pts[i - 1].1 + pts[i + 1].1) * 0.25;
            let nl = avg_n.len();
            tmp_n[i] = if nl > 1e-9 { avg_n * (1.0 / nl) } else { pts[i].1 };
        }
        for i in 1..(n - 1) {
            pts[i] = (tmp_p[i], tmp_n[i]);
        }
    }
}

fn smoothstep_scalar(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0).max(1e-9)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn scalp_hair_sdf(p: Vec3, frame: &HeadZoneFrame) -> f64 {
    let ax = ((p.x - frame.cx) / frame.half_w).abs();
    let sy = (p.y - frame.y_front) / frame.depth;
    let sz = (p.z - frame.z_min) / frame.height;

    let front_z = 0.824 + 0.012 * (-0.5 * ((ax - 0.34) / 0.20).powi(2)).exp();
    let sideburn_dip = 0.095 * (-0.5 * ((sy - 0.35) / 0.08).powi(2)).exp() * smoothstep_scalar(0.56, 0.72, ax);
    let ear_cut = 0.125 * (-0.5 * ((sy - 0.56) / 0.14).powi(2)).exp() * smoothstep_scalar(0.60, 0.76, ax);
    let nape_drop = 0.340 * smoothstep_scalar(0.46, 0.76, sy);

    let z_cut = front_z - sideburn_dip - nape_drop + ear_cut;
    sz - z_cut
}

fn clip_scalp_tris<F: Fn(Vec3) -> f64>(
    verts: &mut Vec<Vec3>,
    normals: &mut Vec<Vec3>,
    tris: Vec<[usize; 3]>,
    field: F,
) -> Vec<[usize; 3]> {
    let vals: Vec<f64> = verts
        .iter()
        .map(|&p| {
            let v = field(p);
            if v.abs() < 1e-9 { 0.0 } else { v }
        })
        .collect();
    let mut edge_split: HashMap<(usize, usize), usize> = HashMap::new();
    let mut out_tris: Vec<[usize; 3]> = Vec::with_capacity(tris.len());

    let mut split_edge = |a: usize, b: usize, verts: &mut Vec<Vec3>, normals: &mut Vec<Vec3>| -> usize {
        let (u, v) = if a < b { (a, b) } else { (b, a) };
        if let Some(&vid) = edge_split.get(&(u, v)) {
            return vid;
        }
        let vu = vals[u];
        let vv = vals[v];
        let denom = vu - vv;
        let t = if denom.abs() > 1e-12 {
            (vu / denom).clamp(1e-5, 1.0 - 1e-5)
        } else {
            0.5
        };
        let p = verts[u] * (1.0 - t) + verts[v] * t;
        let n_raw = normals[u] * (1.0 - t) + normals[v] * t;
        let nl = n_raw.len();
        let n = if nl > 1e-12 { n_raw * (1.0 / nl) } else { normals[u] };
        let vid = verts.len();
        verts.push(p);
        normals.push(n);
        edge_split.insert((u, v), vid);
        vid
    };

    for tri in tris {
        let in0 = vals[tri[0]] >= 0.0;
        let in1 = vals[tri[1]] >= 0.0;
        let in2 = vals[tri[2]] >= 0.0;
        match (in0 as u8) + (in1 as u8) + (in2 as u8) {
            3 => out_tris.push(tri),
            1 => {
                let (a, b, c) = if in0 {
                    (tri[0], tri[1], tri[2])
                } else if in1 {
                    (tri[1], tri[2], tri[0])
                } else {
                    (tri[2], tri[0], tri[1])
                };
                let ab = split_edge(a, b, verts, normals);
                let ca = split_edge(c, a, verts, normals);
                if a != ab && ab != ca && ca != a {
                    out_tris.push([a, ab, ca]);
                }
            }
            2 => {
                let (a, b, c) = if !in2 {
                    (tri[0], tri[1], tri[2])
                } else if !in0 {
                    (tri[1], tri[2], tri[0])
                } else {
                    (tri[2], tri[0], tri[1])
                };
                let bc = split_edge(b, c, verts, normals);
                let ca = split_edge(c, a, verts, normals);
                if a != b && b != bc && bc != a {
                    out_tris.push([a, b, bc]);
                }
                if a != bc && bc != ca && ca != a {
                    out_tris.push([a, bc, ca]);
                }
            }
            _ => {}
        }
    }
    out_tris
}

fn add_scalp_underlayer(
    head: &PolyMesh,
    normals: &[Vec3],
    frame: &HeadZoneFrame,
    scale: f64,
    out: &mut PolyMesh,
    op_id: u32,
) {
    let z_floor = frame.z_min + 0.35 * frame.height;
    let mut v_map: HashMap<usize, usize> = HashMap::new();
    let mut sub_verts: Vec<Vec3> = Vec::new();
    let mut sub_nrms: Vec<Vec3> = Vec::new();
    let mut sub_tris: Vec<[usize; 3]> = Vec::new();

    for f in &head.faces {
        if f.verts.len() < 3 {
            continue;
        }
        if !f.verts.iter().any(|&vi| head.verts[vi].z >= z_floor) {
            continue;
        }
        let mut local: SmallVec<[usize; 4]> = SmallVec::new();
        for &vi in &f.verts {
            let ni = *v_map.entry(vi).or_insert_with(|| {
                let idx = sub_verts.len();
                sub_verts.push(head.verts[vi]);
                sub_nrms.push(normals[vi]);
                idx
            });
            local.push(ni);
        }
        for k in 1..(local.len() - 1) {
            sub_tris.push([local[0], local[k], local[k + 1]]);
        }
    }

    let clipped = clip_scalp_tris(&mut sub_verts, &mut sub_nrms, sub_tris, |p| {
        scalp_hair_sdf(p, frame)
    });
    if clipped.is_empty() {
        return;
    }

    let mut compact_map: HashMap<usize, usize> = HashMap::new();
    let mut pos: Vec<Vec3> = Vec::new();
    let mut nrm: Vec<Vec3> = Vec::new();
    let mut tris: Vec<[usize; 3]> = Vec::with_capacity(clipped.len());
    for tri in clipped {
        if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] {
            continue;
        }
        let mut t_out = [0usize; 3];
        for k in 0..3 {
            t_out[k] = *compact_map.entry(tri[k]).or_insert_with(|| {
                let idx = pos.len();
                pos.push(sub_verts[tri[k]]);
                nrm.push(sub_nrms[tri[k]]);
                idx
            });
        }
        tris.push(t_out);
    }

    let n_v = pos.len();
    let mut dir_cnt: HashMap<(usize, usize), usize> = HashMap::new();
    let mut undir_cnt: HashMap<(usize, usize), usize> = HashMap::new();
    for t in &tris {
        for i in 0..3 {
            let a = t[i];
            let b = t[(i + 1) % 3];
            *dir_cnt.entry((a, b)).or_insert(0) += 1;
            let key = if a < b { (a, b) } else { (b, a) };
            *undir_cnt.entry(key).or_insert(0) += 1;
        }
    }

    let mut bnd_edges: Vec<(usize, usize)> = Vec::new();
    for (&(a, b), &c) in &dir_cnt {
        let key = if a < b { (a, b) } else { (b, a) };
        if undir_cnt.get(&key).copied().unwrap_or(0) == 1 && c == 1 {
            bnd_edges.push((a, b));
        }
    }

    let mut outer_ids = Vec::with_capacity(n_v);
    let mut inner_ids = Vec::with_capacity(n_v);
    for i in 0..n_v {
        let d = scalp_hair_sdf(pos[i], frame).max(0.0);
        let depth_w = smoothstep_scalar(0.0, 0.08, d);
        let lift = (-0.0003 + 0.0024 * depth_w) * scale;
        let tuck = -0.0022 * scale;
        outer_ids.push(out.add_vert(pos[i] + nrm[i] * lift));
        inner_ids.push(out.add_vert(pos[i] + nrm[i] * tuck));
    }

    for t in &tris {
        out.add_face(
            SmallVec::from_slice(&[outer_ids[t[0]], outer_ids[t[1]], outer_ids[t[2]]]),
            op_id,
            None,
        );
        out.add_face(
            SmallVec::from_slice(&[inner_ids[t[2]], inner_ids[t[1]], inner_ids[t[0]]]),
            op_id,
            None,
        );
    }
    for (a, b) in bnd_edges {
        out.add_face(
            SmallVec::from_slice(&[outer_ids[b], outer_ids[a], inner_ids[a], inner_ids[b]]),
            op_id,
            None,
        );
    }
}

fn add_fluted_clump(
    out: &mut PolyMesh,
    pts: &[(Vec3, Vec3)],
    radius_root: f64,
    radius_tip: f64,
    flutes: usize,
    groove_depth: f64,
    op_id: u32,
) {
    let n_along = pts.len();
    if n_along < 2 {
        return;
    }
    let n_around = (flutes.clamp(3, 6)) * 2;
    let groove = (groove_depth * 0.50).clamp(0.0, 0.20);
    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(n_along);
    let mut prev_side: Option<Vec3> = None;

    for i in 0..n_along {
        let t = (i as f64) / ((n_along - 1) as f64);
        let (pos, nrm) = pts[i];
        let tang_raw = if i == 0 {
            pts[1].0 - pos
        } else if i + 1 < n_along {
            pts[i + 1].0 - pts[i - 1].0
        } else {
            pos - pts[i - 1].0
        };
        let tl = tang_raw.len();
        let tang = if tl > 1e-9 {
            tang_raw * (1.0 / tl)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let hint = tang.cross(nrm);
        let hl = hint.len();
        let hint_u = if hl > 1e-9 { Some(hint * (1.0 / hl)) } else { None };

        let mut side = match prev_side {
            Some(ps) => {
                let mut proj = ps - tang * ps.dot(tang);
                if let Some(hu) = hint_u {
                    let hu_aligned = if hu.dot(proj) >= 0.0 { hu } else { hu * -1.0 };
                    proj = proj * 0.72 + hu_aligned * 0.28;
                }
                proj
            }
            None => hint_u.unwrap_or(Vec3::new(1.0, 0.0, 0.0)),
        };
        let sl = side.len();
        if sl > 1e-9 {
            side = side * (1.0 / sl);
        } else {
            side = hint_u.unwrap_or(Vec3::new(1.0, 0.0, 0.0));
        }
        prev_side = Some(side);

        let up_n = side.cross(tang);
        let ul = up_n.len();
        let mut up_unit = if ul > 1e-9 { up_n * (1.0 / ul) } else { nrm };
        if up_unit.dot(nrm) < 0.0 {
            side = side * -1.0;
            up_unit = up_unit * -1.0;
            prev_side = Some(side);
        }

        let arch = (t * PI).sin().max(0.0);
        let root_in = smoothstep_scalar(0.0, 0.12, t);
        let tip_out = 1.0 - smoothstep_scalar(0.80, 1.0, t).powf(1.5);
        let profile = (0.44 + 0.56 * arch.powf(0.45)) * (0.58 + 0.42 * root_in) * (0.14 + 0.86 * tip_out);
        let r = (radius_root * (1.0 - t) + radius_tip * t) * profile;
        let rw = r * (2.08 - 0.42 * smoothstep_scalar(0.80, 1.0, t));
        let rh = r * (0.58 - 0.16 * smoothstep_scalar(0.80, 1.0, t));
        let mut ring = Vec::with_capacity(n_around);
        for j in 0..n_around {
            let ang = 2.0 * PI * (j as f64) / (n_around as f64);
            let flute_mod = 1.0 + groove * (flutes as f64 * ang).cos() * (0.25 + 0.75 * arch) * tip_out;
            let p = pos
                + side * (ang.cos() * rw * flute_mod)
                + up_unit * (ang.sin() * rh * flute_mod);
            ring.push(out.add_vert(p));
        }
        rings.push(ring);
    }

    for i in 0..(n_along - 1) {
        let v0 = (i as f32) / ((n_along - 1) as f32);
        let v1 = ((i + 1) as f32) / ((n_along - 1) as f32);
        for j in 0..n_around {
            let j2 = (j + 1) % n_around;
            let u0 = (j as f32) / (n_around as f32);
            let u1 = ((j + 1) as f32) / (n_around as f32);
            let mut face: SmallVec<[usize; 4]> = SmallVec::new();
            face.push(rings[i][j]);
            face.push(rings[i][j2]);
            face.push(rings[i + 1][j2]);
            face.push(rings[i + 1][j]);
            let fi = out.faces.len();
            out.add_face(face, op_id, None);
            out.faces[fi].uvs = vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
        }
    }

    let root_c = out.add_vert(pts[0].0);
    for j in 0..n_around {
        let j2 = (j + 1) % n_around;
        let u0 = (j as f32) / (n_around as f32);
        let u1 = ((j + 1) as f32) / (n_around as f32);
        let mut f: SmallVec<[usize; 4]> = SmallVec::new();
        f.push(root_c);
        f.push(rings[0][j2]);
        f.push(rings[0][j]);
        let fi = out.faces.len();
        out.add_face(f, op_id, None);
        out.faces[fi].uvs = vec![[0.5 * (u0 + u1), 0.0], [u1, 0.0], [u0, 0.0]];
    }
    let last = n_along - 1;
    let tip_dir_raw = pts[last].0 - pts[last - 1].0;
    let tip_dir_l = tip_dir_raw.len();
    let tip_ext = if tip_dir_l > 1e-9 {
        tip_dir_raw * (radius_tip * 0.85 / tip_dir_l)
    } else {
        Vec3::ZERO
    };
    let tip_c = out.add_vert(pts[last].0 + tip_ext);
    for j in 0..n_around {
        let j2 = (j + 1) % n_around;
        let u0 = (j as f32) / (n_around as f32);
        let u1 = ((j + 1) as f32) / (n_around as f32);
        let mut f: SmallVec<[usize; 4]> = SmallVec::new();
        f.push(tip_c);
        f.push(rings[last][j]);
        f.push(rings[last][j2]);
        let fi = out.faces.len();
        out.add_face(f, op_id, None);
        out.faces[fi].uvs = vec![[0.5 * (u0 + u1), 1.0], [u0, 1.0], [u1, 1.0]];
    }
}

fn add_hair_micro_strand(
    out: &mut PolyMesh,
    pts: &[(Vec3, Vec3)],
    radius_root: f64,
    op_id: u32,
) {
    let n_along = pts.len();
    if n_along < 3 {
        return;
    }
    let n_around = 4usize;
    let mut rings: Vec<[usize; 4]> = Vec::with_capacity(n_along);
    let mut prev_side: Option<Vec3> = None;

    for i in 0..n_along {
        let t = (i as f64) / ((n_along - 1) as f64);
        let (pos, nrm) = pts[i];
        let tang_raw = if i == 0 {
            pts[1].0 - pos
        } else if i + 1 < n_along {
            pts[i + 1].0 - pts[i - 1].0
        } else {
            pos - pts[i - 1].0
        };
        let tl = tang_raw.len();
        let tang = if tl > 1e-9 {
            tang_raw * (1.0 / tl)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let hint = tang.cross(nrm);
        let hl = hint.len();
        let hint_u = if hl > 1e-9 { Some(hint * (1.0 / hl)) } else { None };
        let mut side = match prev_side {
            Some(ps) => {
                let mut proj = ps - tang * ps.dot(tang);
                if let Some(hu) = hint_u {
                    let hu_a = if hu.dot(proj) >= 0.0 { hu } else { hu * -1.0 };
                    proj = proj * 0.7 + hu_a * 0.3;
                }
                proj
            }
            None => hint_u.unwrap_or(Vec3::new(1.0, 0.0, 0.0)),
        };
        let sl = side.len();
        side = if sl > 1e-9 {
            side * (1.0 / sl)
        } else {
            hint_u.unwrap_or(Vec3::new(1.0, 0.0, 0.0))
        };
        prev_side = Some(side);
        let up_n = side.cross(tang);
        let ul = up_n.len();
        let mut up_u = if ul > 1e-9 { up_n * (1.0 / ul) } else { nrm };
        if up_u.dot(nrm) < 0.0 {
            side = side * -1.0;
            up_u = up_u * -1.0;
            prev_side = Some(side);
        }

        let taper = (1.0 - t.powf(1.55)).clamp(0.05, 1.0);
        let rw = radius_root * 1.45 * taper;
        let rh = radius_root * 0.72 * taper;
        let mut ring = [0usize; 4];
        for j in 0..4 {
            let ang = 0.5 * PI * (j as f64);
            let p = pos + side * (ang.cos() * rw) + up_u * (ang.sin() * rh);
            ring[j] = out.add_vert(p);
        }
        rings.push(ring);
    }

    for i in 0..(n_along - 1) {
        let v0 = (i as f32) / ((n_along - 1) as f32);
        let v1 = ((i + 1) as f32) / ((n_along - 1) as f32);
        for j in 0..n_around {
            let j2 = (j + 1) % n_around;
            let u0 = (j as f32) * 0.25;
            let u1 = ((j + 1) as f32) * 0.25;
            let fi = out.faces.len();
            out.add_face(
                SmallVec::from_slice(&[rings[i][j], rings[i][j2], rings[i + 1][j2], rings[i + 1][j]]),
                op_id,
                None,
            );
            out.faces[fi].uvs = vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
        }
    }
    let root_c = out.add_vert(pts[0].0);
    let last = n_along - 1;
    let tip_dir_raw = pts[last].0 - pts[last - 1].0;
    let tip_l = tip_dir_raw.len();
    let tip_c = out.add_vert(
        pts[last].0
            + if tip_l > 1e-9 {
                tip_dir_raw * (radius_root * 1.2 / tip_l)
            } else {
                Vec3::ZERO
            },
    );
    for j in 0..n_around {
        let j2 = (j + 1) % n_around;
        let fi0 = out.faces.len();
        out.add_face(SmallVec::from_slice(&[root_c, rings[0][j2], rings[0][j]]), op_id, None);
        out.faces[fi0].uvs = vec![[0.5, 0.0], [1.0, 0.0], [0.0, 0.0]];
        let fi1 = out.faces.len();
        out.add_face(SmallVec::from_slice(&[tip_c, rings[last][j], rings[last][j2]]), op_id, None);
        out.faces[fi1].uvs = vec![[0.5, 1.0], [0.0, 1.0], [1.0, 1.0]];
    }
}

pub fn make_head_hair_groom(
    head: &PolyMesh,
    params: &HeadHairGroomParams,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if head.verts.is_empty() || head.faces.is_empty() {
        return Err("head_hair_groom requires non-empty head mesh".into());
    }
    let normals = compute_vertex_normals(head);
    let frame = HeadZoneFrame::from_mesh(head);
    let scale = (frame.height / 0.284).max(0.1);
    let z_floor = frame.z_min - 0.02 * frame.height;
    let mut out = PolyMesh::new();

    add_scalp_underlayer(head, &normals, &frame, scale, &mut out, op_id);

    let clumps = params.clump_count.clamp(16, 72);
    let flutes = params.strands_per_clump.clamp(3, 6);
    let raw_vol = if params.volume > 0.15 {
        0.013 * params.volume.clamp(0.4, 2.0)
    } else {
        params.volume.clamp(0.004, 0.030)
    };
    let vol = raw_vol * scale;
    let raw_wave = if params.wave_amp > 0.05 {
        0.004 * params.wave_amp.clamp(0.0, 2.5)
    } else {
        params.wave_amp.clamp(0.0, 0.015)
    };
    let wave_amp = raw_wave * scale;
    let wave_freq = params.wave_freq.clamp(0.5, 6.0);
    let part = params.part_x.clamp(-0.7, 0.7);
    let y_mid = frame.y_front + frame.depth * 0.50;
    let r_x = frame.half_w * 0.88;
    let r_y = frame.depth * 0.44;
    let r_z = frame.height * 0.20;

    let style_lift = match params.style {
        HairGroomStyle::Pompadour => 1.15,
        HairGroomStyle::SideSweep => 0.90,
        HairGroomStyle::ShortWave => 0.80,
        HairGroomStyle::SlickBack | HairGroomStyle::Ponytail => 0.62,
        HairGroomStyle::Bob => 0.82,
        HairGroomStyle::LongWave => 0.86,
    };

    for ci in 0..clumps {
        let u = -1.0 + 2.0 * (ci as f64) / ((clumps - 1).max(1) as f64);
        let part_blend = ((u - part) * 3.0).tanh();
        let dir = 0.72 + 0.36 * part_blend;
        let seed = ((ci as f64) * 1.73).sin();
        let tier_lift = if ci % 2 == 0 { 0.0008 } else { 0.0020 } * scale;
        let start_x = frame.cx + u * r_x * 0.82;
        let start_y = frame.y_front + frame.depth * (0.15 + 0.16 * u.abs());
        let start_z = frame.z_min + frame.height * (0.835 - 0.055 * u.abs());

        let n_pts = 24usize;
        let mut pts = Vec::with_capacity(n_pts);
        for k in 0..n_pts {
            let t = (k as f64) / ((n_pts - 1) as f64);
            let wave = (t * wave_freq * PI * 1.05 + ci as f64 * 0.28).sin() * wave_amp * (0.20 + 0.80 * t);
            let sweep = match params.style {
                HairGroomStyle::SlickBack | HairGroomStyle::Ponytail => -u * 0.12 * frame.half_w * t,
                HairGroomStyle::Pompadour => dir * 0.24 * frame.half_w * (t * 0.78 + 0.22 * (t * PI).sin()),
                HairGroomStyle::SideSweep => dir * 0.28 * frame.half_w * t,
                HairGroomStyle::ShortWave => dir * 0.15 * frame.half_w * t,
                HairGroomStyle::Bob | HairGroomStyle::LongWave => part_blend * 0.28 * frame.half_w * t,
            };
            let px = start_x + sweep + wave;
            let py = start_y + (y_mid + r_y * 1.02 - start_y) * t;
            let crest_arch = if params.style == HairGroomStyle::Pompadour {
                0.28 * (t * PI).sin() * (1.0 - t * 0.48)
            } else {
                0.18 * (t * PI).sin()
            };
            let pz = start_z + r_z * (crest_arch - 0.44 * t * t);
            let crown_taper = (1.0 - 0.48 * u.abs()).max(0.32);
            let lift = (0.0014 * scale) + tier_lift + vol * style_lift * (0.22 + 0.78 * (t * PI).sin()) * crown_taper;
            let (snapped, nrm) = smooth_snap_to_head(head, &normals, Vec3::new(px, py, pz), z_floor, scale, lift);
            pts.push((snapped, nrm));
        }
        smooth_chain(&mut pts, 3);
        let rad_root = (0.0084 + 0.0010 * (0.5 + 0.5 * seed)) * scale;
        let rad_tip = rad_root * 0.42;
        add_fluted_clump(&mut out, &pts, rad_root, rad_tip, flutes, params.groove_depth, op_id);

        if ci % 2 == 0 {
            let mut fly_pts: Vec<(Vec3, Vec3)> = Vec::with_capacity(n_pts);
            let fly_off = (0.0024 + 0.0018 * (0.5 + 0.5 * seed)) * scale;
            for (k, &(p, n)) in pts.iter().enumerate() {
                let t = (k as f64) / ((n_pts - 1) as f64);
                let wisp_lat = ((t * 4.5 + ci as f64 * 0.9).sin()) * 0.0028 * scale * t;
                let wisp_lift = fly_off * (0.35 + 0.65 * (t * PI).sin());
                fly_pts.push((p + n * wisp_lift + Vec3::new(wisp_lat, 0.0, 0.0), n));
            }
            add_hair_micro_strand(&mut out, &fly_pts, (0.0020 + 0.0005 * seed.abs()) * scale, op_id);
        }
    }

    if matches!(params.style, HairGroomStyle::Bob | HairGroomStyle::LongWave) {
        let is_long = params.style == HairGroomStyle::LongWave;
        let full_body = (head.aabb().max.z - head.aabb().min.z) / frame.height > 2.0;
        let drop_frac = if is_long {
            if full_body { 1.22 } else { 0.88 }
        } else {
            0.66
        };
        let curtain_count = 68usize;
        for ci in 0..curtain_count {
            let u = (ci as f64) / ((curtain_count - 1) as f64);
            let ang = -0.76 * PI + u * 1.52 * PI;
            let side_w = ang.sin().abs();
            let front_w = ((-ang.cos()).max(0.0)).powf(0.85);
            if front_w > 0.50 {
                continue;
            }
            let seed = ((ci as f64) * 2.17).sin();
            let seed2 = ((ci as f64) * 3.91 + 0.7).cos();
            let is_outer = ci % 2 == 1;
            let n_pts = 24usize;
            let mut pts = Vec::with_capacity(n_pts);

            let root_x = frame.cx + (part * 0.35 * frame.half_w) * (1.0 - side_w * 0.65)
                + ang.sin() * frame.half_w * (0.28 + 0.34 * side_w);
            let root_y = y_mid + ang.cos() * frame.depth * 0.24 - 0.04 * frame.depth * front_w;
            let z_start = frame.z_min + frame.height * (0.985 - 0.03 * front_w);
            let length_stagger = if is_outer {
                0.94 + 0.08 * (0.5 + 0.5 * seed)
            } else {
                0.97 + 0.06 * (0.5 + 0.5 * seed2)
            };
            let z_end = z_start
                - frame.height
                    * (drop_frac * (0.93 + 0.08 * (1.0 - front_w)) * length_stagger);
            let base_rx = frame.half_w * (0.96 + 0.10 * side_w + if is_outer { 0.025 } else { 0.0 });
            let base_ry = frame.depth * (0.48 + if is_outer { 0.015 } else { 0.0 });
            let mut anchor_pos = Vec3::ZERO;
            let mut anchor_nrm = Vec3::new(ang.sin(), ang.cos(), 0.0).normalized();

            for k in 0..n_pts {
                let t = (k as f64) / ((n_pts - 1) as f64);
                let crown_blend = smoothstep_scalar(0.0, 0.32, t);
                let flare_out = if is_long {
                    0.14 * (t * PI * 0.85).sin() + 0.04 * t - 0.05 * front_w * t * t
                } else {
                    0.11 * (t * PI).sin() - 0.10 * t * t
                };
                let wave_phase = t * wave_freq * PI * 1.85 + ci as f64 * 0.47;
                let w_lat = wave_phase.sin() * wave_amp * (1.45 * t);
                let w_rad = (wave_phase * 0.72).cos() * wave_amp * (0.90 * t);
                let rad_x = base_rx * (1.0 + flare_out) + w_rad;
                let rad_y = base_ry * (1.03 + flare_out * 0.70) + w_rad;
                let full_x = frame.cx + ang.sin() * rad_x + ang.cos() * w_lat;
                let full_y = y_mid + ang.cos() * rad_y - ang.sin() * w_lat;
                let px = root_x * (1.0 - crown_blend) + full_x * crown_blend;
                let py = root_y * (1.0 - crown_blend) + full_y * crown_blend;
                let pz = z_start + (z_end - z_start) * t.powf(1.12);

                if t < 0.38 {
                    let lift = (0.0022 * scale)
                        + vol * (0.48 + 0.36 * crown_blend)
                        + if is_outer { 0.0018 * scale } else { 0.0 };
                    let (sn, nm) = smooth_snap_to_head(head, &normals, Vec3::new(px, py, pz), z_floor, scale, lift);
                    anchor_pos = sn;
                    anchor_nrm = nm;
                    pts.push((sn, nm));
                } else {
                    let free_t = (t - 0.38) / 0.62;
                    let s_free = smoothstep_scalar(0.0, 1.0, free_t);
                    let target_y = full_y + 0.014 * scale * free_t * (1.0 - front_w);
                    let blend_x = anchor_pos.x * (1.0 - s_free) + full_x * s_free;
                    let blend_y = anchor_pos.y * (1.0 - s_free) + target_y * s_free;
                    let out_n = Vec3::new(ang.sin(), ang.cos(), 0.10 * (1.0 - free_t)).normalized();
                    let nrm = (anchor_nrm * (1.0 - s_free) + out_n * s_free).normalized();
                    pts.push((Vec3::new(blend_x, blend_y, pz), nrm));
                }
            }
            smooth_chain(&mut pts, 3);
            let r0 = (0.0102 + 0.0012 * (0.5 + 0.5 * seed)) * scale;
            let r1 = if is_long { r0 * 0.52 } else { r0 * 0.58 };
            add_fluted_clump(&mut out, &pts, r0, r1, flutes.min(4), params.groove_depth, op_id);

            if is_outer {
                let mut wisp_pts: Vec<(Vec3, Vec3)> = Vec::with_capacity(n_pts);
                for (k, &(p, n)) in pts.iter().enumerate() {
                    let t = (k as f64) / ((n_pts - 1) as f64);
                    let off_n = (0.0022 + 0.0032 * t * (0.5 + 0.5 * seed2)) * scale;
                    let off_lat = ((t * 5.2 + ci as f64).sin()) * 0.0035 * scale * t;
                    wisp_pts.push((p + n * off_n + Vec3::new(off_lat, 0.0, -0.003 * scale * t), n));
                }
                add_hair_micro_strand(&mut out, &wisp_pts, (0.0022 + 0.0005 * seed.abs()) * scale, op_id);
            }
        }
    } else {
        let side_count = 18usize;
        for side in [-1.0_f64, 1.0_f64] {
            for si in 0..side_count {
                let s = (si as f64) / ((side_count - 1).max(1) as f64);
                let mut pts = Vec::with_capacity(14);
                for k in 0..14 {
                    let t = (k as f64) / 13.0;
                    let px = frame.cx + side * r_x * (0.98 - 0.14 * t);
                    let py_frac = 0.22 + 0.16 * s + 0.60 * t;
                    let py = frame.y_front + frame.depth * py_frac;
                    let base_z = 0.875 - 0.200 * s - 0.085 * t;
                    let ear_arch = 0.075 * (-0.5 * ((py_frac - 0.56) / 0.13).powi(2)).exp();
                    let pz_frac = base_z.max(0.635) + ear_arch * (1.0 - t * 0.35);
                    let pz = frame.z_min + frame.height * pz_frac;
                    let lift = (0.0020 * scale) + vol * 0.32 * (t * PI).sin();
                    let (snapped, nrm) = smooth_snap_to_head(head, &normals, Vec3::new(px, py, pz), z_floor, scale, lift);
                    pts.push((snapped, nrm));
                }
                smooth_chain(&mut pts, 3);
                add_fluted_clump(&mut out, &pts, 0.0086 * scale, 0.0038 * scale, flutes.min(4), params.groove_depth, op_id);
                if si % 3 == 0 {
                    let fly: Vec<(Vec3, Vec3)> = pts
                        .iter()
                        .enumerate()
                        .map(|(k, &(p, n))| {
                            let t = (k as f64) / 13.0;
                            (p + n * (0.0024 * scale * (0.4 + 0.6 * (t * PI).sin())), n)
                        })
                        .collect();
                    add_hair_micro_strand(&mut out, &fly, 0.0018 * scale, op_id);
                }
            }
        }

        let nape_count = 32usize;
        for ni in 0..nape_count {
            let u = -1.0 + 2.0 * (ni as f64) / ((nape_count - 1).max(1) as f64);
            let a = u * 1.12;
            let end_z = 0.46 + 0.085 * u * u + 0.008 * ((ni as f64) * 1.9).sin();
            let start_z = 0.87 - 0.04 * u * u;
            let mut pts = Vec::with_capacity(14);
            for k in 0..14 {
                let t = (k as f64) / 13.0;
                let px = frame.cx + a.sin() * r_x * (0.96 - 0.14 * t);
                let py = y_mid + a.cos() * r_y * (1.04 - 0.18 * t);
                let pz = frame.z_min + frame.height * (start_z + (end_z - start_z) * t);
                let lift = (0.0028 * scale) + vol * 0.34 * (t * PI).sin();
                let (snapped, nrm) = smooth_snap_to_head(head, &normals, Vec3::new(px, py, pz), z_floor, scale, lift);
                pts.push((snapped, nrm));
            }
            smooth_chain(&mut pts, 3);
            add_fluted_clump(&mut out, &pts, 0.0102 * scale, 0.0046 * scale, flutes.min(4), params.groove_depth, op_id);
        }

        if params.style == HairGroomStyle::Ponytail {
            let tie_raw = Vec3::new(
                frame.cx,
                frame.y_front + frame.depth * 1.00,
                frame.z_min + frame.height * 0.68,
            );
            let (tie_p, tie_n) = smooth_snap_to_head(head, &normals, tie_raw, z_floor, scale, 0.008 * scale);
            let tail_strands = 18usize;
            for ti in 0..tail_strands {
                let ang = 2.0 * PI * (ti as f64) / (tail_strands as f64);
                let mut pts = Vec::with_capacity(18);
                for k in 0..18 {
                    let t = (k as f64) / 17.0;
                    let spread = (0.008 + 0.022 * (t * PI * 0.85).sin()) * scale;
                    let back_arc = (0.045 * (t * PI * 0.72).sin() + 0.018 * t) * scale;
                    let drop = 0.24 * scale * t.powf(1.25);
                    let wv = (t * wave_freq * PI * 1.6 + ang).sin() * wave_amp * 1.2 * t;
                    let p = tie_p
                        + Vec3::new(
                            ang.cos() * spread + wv,
                            back_arc + ang.sin() * spread * 0.7,
                            -drop,
                        );
                    let n = (tie_n + Vec3::new(ang.cos(), ang.sin(), 0.2) * 0.4).normalized();
                    pts.push((p, n));
                }
                smooth_chain(&mut pts, 2);
                add_fluted_clump(&mut out, &pts, 0.0088 * scale, 0.0022 * scale, flutes.min(4), params.groove_depth, op_id);
            }
        }
    }

    if params.hero_lock == HeroLockStyle::SCurl {
        let anchor_raw = Vec3::new(
            frame.cx - frame.half_w * 0.18,
            frame.y_front + frame.depth * 0.17,
            frame.z_min + frame.height * 0.88,
        );
        let (anchor, anrm) = smooth_snap_to_head(head, &normals, anchor_raw, z_floor, scale, 0.006 * scale);
        let mut pts = Vec::with_capacity(20);
        for k in 0..20 {
            let t = (k as f64) / 19.0;
            let dx = -0.020 * (t * 1.05 * PI).sin() * scale + 0.024 * t * t * scale;
            let dy = -0.020 * (t * 0.90 * PI).sin() * scale;
            let dz = -0.048 * t * scale + 0.014 * (t * t) * scale;
            let p = anchor + Vec3::new(dx, dy, dz);
            pts.push((p, anrm));
        }
        smooth_chain(&mut pts, 2);
        add_fluted_clump(&mut out, &pts, 0.0080 * scale, 0.0020 * scale, flutes.min(5), params.groove_depth, op_id);

        let sub_anchor = anchor + Vec3::new(0.008 * scale, 0.002 * scale, 0.002 * scale);
        let mut sub_pts = Vec::with_capacity(16);
        for k in 0..16 {
            let t = (k as f64) / 15.0;
            let dx = -0.014 * (t * 1.05 * PI).sin() * scale + 0.018 * t * t * scale;
            let dy = -0.016 * (t * 0.90 * PI).sin() * scale;
            let dz = -0.042 * t * scale + 0.010 * (t * t) * scale;
            sub_pts.push((sub_anchor + Vec3::new(dx, dy, dz), anrm));
        }
        smooth_chain(&mut sub_pts, 2);
        add_fluted_clump(&mut out, &sub_pts, 0.0052 * scale, 0.0014 * scale, flutes.min(4), params.groove_depth, op_id);
        add_hair_micro_strand(&mut out, &sub_pts, 0.0018 * scale, op_id);
    }

    out.smooth_angle_deg = Some(180.0);
    out.weighted_normals = true;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::{make_head_base_mesh, HeadBaseMeshParams};

    #[test]
    fn hair_groom_builds_surface_projected_clumps_and_scurl() {
        let hp = HeadBaseMeshParams {
            male: 1.0,
            chin_square: 1.0,
            subsurf_levels: 0,
            ..HeadBaseMeshParams::default()
        };
        let head = make_head_base_mesh(&hp, 1).expect("morphed head");
        let base_g = HeadHairGroomParams {
            style: HairGroomStyle::SideSweep,
            hero_lock: HeroLockStyle::None,
            ..HeadHairGroomParams::default()
        };
        let hair_plain = make_head_hair_groom(&head, &base_g, 2).expect("groom without scurl");
        let hero_g = HeadHairGroomParams {
            style: HairGroomStyle::Pompadour,
            hero_lock: HeroLockStyle::SCurl,
            ..base_g
        };
        let hair_scurl = make_head_hair_groom(&head, &hero_g, 3).expect("groom with scurl");

        assert!(hair_plain.faces.len() > 2000, "expected dense clumps + scalp underlayer");
        assert!(hair_scurl.verts.len() > hair_plain.verts.len(), "s_curl should add vertices");
        assert!(hair_scurl.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));

        let ha = head.aabb();
        let ga = hair_scurl.aabb();
        assert!(ga.max.z >= ha.max.z, "groom crown must sit on/above head top");
        assert!(ga.min.z >= ha.min.z, "groom must not drop below head base");
    }
}
