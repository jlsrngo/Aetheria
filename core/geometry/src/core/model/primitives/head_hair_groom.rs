use crate::core::primitives::head_zones::{HeadZone, HeadZoneFrame};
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
}

impl HairGroomStyle {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "side_sweep" | "sweep" => Ok(Self::SideSweep),
            "pompadour" | "hero" => Ok(Self::Pompadour),
            "slick_back" | "slick" => Ok(Self::SlickBack),
            "short_wave" | "wave" | "short" => Ok(Self::ShortWave),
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
            volume: 0.020,
            wave_amp: 0.005,
            wave_freq: 2.2,
            clump_count: 36,
            strands_per_clump: 5,
            groove_depth: 0.26,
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

fn smooth_snap_to_head(head: &PolyMesh, normals: &[Vec3], target: Vec3, scale: f64, offset: f64) -> (Vec3, Vec3) {
    let eps = (0.009 * scale).max(1e-5);
    let eps2 = eps * eps;
    let k_max = 10usize;
    let mut best: SmallVec<[(f64, usize); 10]> = SmallVec::new();

    for (i, &v) in head.verts.iter().enumerate() {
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

fn scalp_hair_weight(p: Vec3, n: Vec3, frame: &HeadZoneFrame) -> f64 {
    let ax = ((p.x - frame.cx) / frame.half_w).abs();
    let sy = (p.y - frame.y_front) / frame.depth;
    let sz = (p.z - frame.z_min) / frame.height;
    let base = HeadZone::Scalp.weight(p, n, frame);
    let back_nape = smoothstep_scalar(0.42, 0.64, sy) * smoothstep_scalar(0.40, 0.54, sz);
    let combined = base.max(back_nape * 0.90);
    let ear_x = smoothstep_scalar(0.66, 0.76, ax);
    let ear_z = smoothstep_scalar(0.40, 0.48, sz) * (1.0 - smoothstep_scalar(0.69, 0.76, sz));
    let ear_y = smoothstep_scalar(0.36, 0.45, sy) * (1.0 - smoothstep_scalar(0.75, 0.85, sy));
    let ear_mask = (ear_x * ear_z * ear_y).clamp(0.0, 1.0);
    combined * (1.0 - ear_mask)
}

fn add_scalp_underlayer(
    head: &PolyMesh,
    normals: &[Vec3],
    frame: &HeadZoneFrame,
    scale: f64,
    out: &mut PolyMesh,
    op_id: u32,
) {
    let mut map: HashMap<usize, usize> = HashMap::new();
    let mut weights: Vec<f64> = Vec::new();
    let mut local_faces: Vec<SmallVec<[usize; 4]>> = Vec::new();
    let mut edge_count: HashMap<(usize, usize), usize> = HashMap::new();

    for f in &head.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let mut wsum = 0.0;
        let mut min_w = f64::INFINITY;
        for &vi in &f.verts {
            let w = scalp_hair_weight(head.verts[vi], normals[vi], frame);
            wsum += w;
            min_w = min_w.min(w);
        }
        let wavg = wsum / (f.verts.len() as f64);
        if wavg < 0.24 || min_w < 0.08 {
            continue;
        }
        let mut nf: SmallVec<[usize; 4]> = SmallVec::new();
        for &vi in &f.verts {
            let ni = *map.entry(vi).or_insert_with(|| {
                let w = scalp_hair_weight(head.verts[vi], normals[vi], frame);
                let lift = (0.0008 + 0.0028 * w.clamp(0.0, 1.0)) * scale;
                let p = head.verts[vi] + normals[vi] * lift;
                weights.push(w);
                out.add_vert(p)
            });
            nf.push(ni);
        }
        let k = nf.len();
        for i in 0..k {
            let a = nf[i];
            let b = nf[(i + 1) % k];
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_count.entry(key).or_insert(0) += 1;
        }
        local_faces.push(nf);
    }

    let n_out = out.verts.len();
    let mut is_bnd = vec![false; n_out];
    let mut adj = vec![Vec::<usize>::new(); n_out];
    for f in &local_faces {
        let k = f.len();
        for i in 0..k {
            let a = f[i];
            let b = f[(i + 1) % k];
            if !adj[a].contains(&b) {
                adj[a].push(b);
            }
            if !adj[b].contains(&a) {
                adj[b].push(a);
            }
            let key = if a < b { (a, b) } else { (b, a) };
            if edge_count.get(&key).copied().unwrap_or(0) == 1 {
                is_bnd[a] = true;
                is_bnd[b] = true;
            }
        }
    }

    for _ in 0..2 {
        let prev = out.verts.clone();
        for vi in 0..n_out {
            if is_bnd[vi] || adj[vi].is_empty() {
                continue;
            }
            let mut avg = Vec3::ZERO;
            for &nb in &adj[vi] {
                avg = avg + prev[nb];
            }
            avg = avg * (1.0 / adj[vi].len() as f64);
            let alpha = 0.35 * weights.get(vi).copied().unwrap_or(0.5);
            out.verts[vi] = prev[vi] + (avg - prev[vi]) * alpha;
        }
    }

    for nf in local_faces {
        out.add_face(nf, op_id, None);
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
    let groove = (groove_depth * 0.55).clamp(0.0, 0.22);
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
        let profile = (0.48 + 0.52 * arch.powf(0.50)).clamp(0.28, 1.0);
        let r = (radius_root * (1.0 - t) + radius_tip * t) * profile;
        let rw = r * 2.25;
        let rh = r * 0.74;
        let mut ring = Vec::with_capacity(n_around);
        for j in 0..n_around {
            let ang = 2.0 * PI * (j as f64) / (n_around as f64);
            let flute_mod = 1.0 + groove * (flutes as f64 * ang).cos() * (0.25 + 0.75 * arch);
            let p = pos
                + side * (ang.cos() * rw * flute_mod)
                + up_unit * (ang.sin() * rh * flute_mod);
            ring.push(out.add_vert(p));
        }
        rings.push(ring);
    }

    for i in 0..(n_along - 1) {
        for j in 0..n_around {
            let j2 = (j + 1) % n_around;
            let mut face: SmallVec<[usize; 4]> = SmallVec::new();
            face.push(rings[i][j]);
            face.push(rings[i][j2]);
            face.push(rings[i + 1][j2]);
            face.push(rings[i + 1][j]);
            out.add_face(face, op_id, None);
        }
    }

    let root_c = out.add_vert(pts[0].0);
    for j in 0..n_around {
        let j2 = (j + 1) % n_around;
        let mut f: SmallVec<[usize; 4]> = SmallVec::new();
        f.push(root_c);
        f.push(rings[0][j2]);
        f.push(rings[0][j]);
        out.add_face(f, op_id, None);
    }
    let last = n_along - 1;
    let tip_c = out.add_vert(pts[last].0);
    for j in 0..n_around {
        let j2 = (j + 1) % n_around;
        let mut f: SmallVec<[usize; 4]> = SmallVec::new();
        f.push(tip_c);
        f.push(rings[last][j]);
        f.push(rings[last][j2]);
        out.add_face(f, op_id, None);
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
    let mut out = PolyMesh::new();

    add_scalp_underlayer(head, &normals, &frame, scale, &mut out, op_id);

    let clumps = params.clump_count.clamp(16, 72);
    let flutes = params.strands_per_clump.clamp(3, 6);
    let vol = params.volume.clamp(0.004, 0.050) * scale;
    let wave_amp = params.wave_amp.clamp(0.0, 0.020) * scale;
    let wave_freq = params.wave_freq.clamp(0.5, 6.0);
    let part = params.part_x.clamp(-0.7, 0.7);
    let y_mid = frame.y_front + frame.depth * 0.50;
    let r_x = frame.half_w * 0.90;
    let r_y = frame.depth * 0.44;
    let r_z = frame.height * 0.22;

    let style_lift = match params.style {
        HairGroomStyle::Pompadour => 1.15,
        HairGroomStyle::SideSweep => 0.96,
        HairGroomStyle::ShortWave => 0.86,
        HairGroomStyle::SlickBack => 0.68,
    };

    for ci in 0..clumps {
        let u = -1.0 + 2.0 * (ci as f64) / ((clumps - 1).max(1) as f64);
        let part_blend = ((u - part) * 3.0).tanh();
        let dir = 0.72 + 0.36 * part_blend;
        let seed = ((ci as f64) * 1.73).sin();
        let tier_lift = if ci % 2 == 0 { 0.0014 } else { 0.0032 } * scale;
        let start_x = frame.cx + u * r_x * 0.86;
        let start_y = frame.y_front + frame.depth * (0.14 + 0.16 * u.abs());
        let start_z = frame.z_min + frame.height * (0.835 - 0.060 * u.abs());

        let n_pts = 24usize;
        let mut pts = Vec::with_capacity(n_pts);
        for k in 0..n_pts {
            let t = (k as f64) / ((n_pts - 1) as f64);
            let wave = (t * wave_freq * PI * 1.05 + ci as f64 * 0.28).sin() * wave_amp * (0.20 + 0.80 * t);
            let sweep = match params.style {
                HairGroomStyle::SlickBack => 0.0,
                HairGroomStyle::Pompadour => dir * 0.26 * frame.half_w * (t * 0.78 + 0.22 * (t * PI).sin()),
                HairGroomStyle::SideSweep => dir * 0.30 * frame.half_w * t,
                HairGroomStyle::ShortWave => dir * 0.16 * frame.half_w * t,
            };
            let px = start_x + sweep + wave;
            let py = start_y + (y_mid + r_y * 1.04 - start_y) * t;
            let crest_arch = if params.style == HairGroomStyle::Pompadour {
                0.34 * (t * PI).sin() * (1.0 - t * 0.48)
            } else {
                0.24 * (t * PI).sin()
            };
            let pz = start_z + r_z * (crest_arch - 0.44 * t * t);
            let crown_taper = (1.0 - 0.44 * u.abs()).max(0.38);
            let lift = (0.0022 * scale) + tier_lift + vol * style_lift * (0.28 + 0.72 * (t * PI).sin()) * crown_taper;
            let (snapped, nrm) = smooth_snap_to_head(head, &normals, Vec3::new(px, py, pz), scale, lift);
            pts.push((snapped, nrm));
        }
        smooth_chain(&mut pts, 3);
        let rad_root = (0.0112 + 0.0014 * (0.5 + 0.5 * seed)) * scale;
        let rad_tip = rad_root * 0.52;
        add_fluted_clump(&mut out, &pts, rad_root, rad_tip, flutes, params.groove_depth, op_id);
    }

    let side_count = 14usize;
    for side in [-1.0_f64, 1.0_f64] {
        for si in 0..side_count {
            let s = (si as f64) / ((side_count - 1).max(1) as f64);
            let mut pts = Vec::with_capacity(14);
            for k in 0..14 {
                let t = (k as f64) / 13.0;
                let px = frame.cx + side * r_x * (0.97 - 0.16 * t);
                let py_frac = 0.28 + 0.14 * s + 0.54 * t;
                let py = frame.y_front + frame.depth * py_frac;
                let base_z = 0.875 - 0.115 * s - 0.105 * t;
                let ear_arch = 0.048 * (-0.5 * ((py_frac - 0.56) / 0.14).powi(2)).exp();
                let pz_frac = base_z.max(0.695) + ear_arch * (1.0 - t * 0.45);
                let pz = frame.z_min + frame.height * pz_frac;
                let lift = (0.0040 * scale) + vol * 0.42 * (t * PI).sin();
                let (snapped, nrm) = smooth_snap_to_head(head, &normals, Vec3::new(px, py, pz), scale, lift);
                pts.push((snapped, nrm));
            }
            smooth_chain(&mut pts, 3);
            add_fluted_clump(&mut out, &pts, 0.0114 * scale, 0.0060 * scale, flutes.min(4), params.groove_depth, op_id);
        }
    }

    let nape_count = 32usize;
    for ni in 0..nape_count {
        let u = -1.0 + 2.0 * (ni as f64) / ((nape_count - 1).max(1) as f64);
        let a = u * 1.12;
        let end_z = 0.44 + 0.085 * u * u + 0.010 * ((ni as f64) * 1.9).sin();
        let start_z = 0.88 - 0.04 * u * u;
        let mut pts = Vec::with_capacity(14);
        for k in 0..14 {
            let t = (k as f64) / 13.0;
            let px = frame.cx + a.sin() * r_x * (0.98 - 0.14 * t);
            let py = y_mid + a.cos() * r_y * (1.06 - 0.18 * t);
            let pz = frame.z_min + frame.height * (start_z + (end_z - start_z) * t);
            let lift = (0.0050 * scale) + vol * 0.42 * (t * PI).sin();
            let (snapped, nrm) = smooth_snap_to_head(head, &normals, Vec3::new(px, py, pz), scale, lift);
            pts.push((snapped, nrm));
        }
        smooth_chain(&mut pts, 3);
        add_fluted_clump(&mut out, &pts, 0.0138 * scale, 0.0074 * scale, flutes.min(4), params.groove_depth, op_id);
    }

    if params.hero_lock == HeroLockStyle::SCurl {
        let anchor_raw = Vec3::new(
            frame.cx - frame.half_w * 0.18,
            frame.y_front + frame.depth * 0.17,
            frame.z_min + frame.height * 0.89,
        );
        let (anchor, anrm) = smooth_snap_to_head(head, &normals, anchor_raw, scale, 0.009 * scale);
        let mut pts = Vec::with_capacity(20);
        for k in 0..20 {
            let t = (k as f64) / 19.0;
            let dx = -0.022 * (t * 1.05 * PI).sin() * scale + 0.028 * t * t * scale;
            let dy = -0.026 * (t * 0.90 * PI).sin() * scale;
            let dz = -0.056 * t * scale + 0.016 * (t * t) * scale;
            let p = anchor + Vec3::new(dx, dy, dz);
            pts.push((p, anrm));
        }
        smooth_chain(&mut pts, 2);
        add_fluted_clump(&mut out, &pts, 0.0108 * scale, 0.0028 * scale, flutes.min(5), params.groove_depth, op_id);

        let sub_anchor = anchor + Vec3::new(0.009 * scale, 0.002 * scale, 0.002 * scale);
        let mut sub_pts = Vec::with_capacity(16);
        for k in 0..16 {
            let t = (k as f64) / 15.0;
            let dx = -0.016 * (t * 1.05 * PI).sin() * scale + 0.022 * t * t * scale;
            let dy = -0.022 * (t * 0.90 * PI).sin() * scale;
            let dz = -0.048 * t * scale + 0.012 * (t * t) * scale;
            sub_pts.push((sub_anchor + Vec3::new(dx, dy, dz), anrm));
        }
        smooth_chain(&mut sub_pts, 2);
        add_fluted_clump(&mut out, &sub_pts, 0.0068 * scale, 0.0020 * scale, flutes.min(4), params.groove_depth, op_id);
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
