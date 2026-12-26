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

fn snap_to_head(head: &PolyMesh, normals: &[Vec3], target: Vec3, offset: f64) -> (Vec3, Vec3) {
    let mut best_i = 0usize;
    let mut best_d2 = f64::INFINITY;
    for (i, &v) in head.verts.iter().enumerate() {
        let d = v - target;
        let d2 = d.dot(d);
        if d2 < best_d2 {
            best_d2 = d2;
            best_i = i;
        }
    }
    let n = normals[best_i];
    let nl = n.len();
    let unit_n = if nl > 1e-9 {
        n * (1.0 / nl)
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };
    (head.verts[best_i] + unit_n * offset, unit_n)
}

fn add_scalp_underlayer(
    head: &PolyMesh,
    normals: &[Vec3],
    frame: &HeadZoneFrame,
    out: &mut PolyMesh,
    op_id: u32,
) {
    let mut map: HashMap<usize, usize> = HashMap::new();
    let offset = 0.0022 * (frame.height / 0.284);
    for f in &head.faces {
        let mut inside = true;
        for &vi in &f.verts {
            let w = HeadZone::Scalp.weight(head.verts[vi], normals[vi], frame);
            if w < 0.22 {
                inside = false;
                break;
            }
        }
        if !inside {
            continue;
        }
        let mut nf: SmallVec<[usize; 4]> = SmallVec::new();
        for &vi in &f.verts {
            let ni = *map.entry(vi).or_insert_with(|| {
                let p = head.verts[vi] + normals[vi] * offset;
                out.add_vert(p)
            });
            nf.push(ni);
        }
        if nf.len() >= 3 {
            out.add_face(nf, op_id, None);
        }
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
    let n_around = (flutes.clamp(3, 8)) * 2;
    let groove = groove_depth.clamp(0.0, 0.45);
    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(n_along);

    for i in 0..n_along {
        let t = (i as f64) / ((n_along - 1) as f64);
        let (pos, nrm) = pts[i];
        let tang_raw = if i + 1 < n_along {
            pts[i + 1].0 - pos
        } else {
            pos - pts[i - 1].0
        };
        let tl = tang_raw.len();
        let tang = if tl > 1e-9 {
            tang_raw * (1.0 / tl)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let side_raw = tang.cross(nrm);
        let sl = side_raw.len();
        let side = if sl > 1e-9 {
            side_raw * (1.0 / sl)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let up_n = side.cross(tang);
        let ul = up_n.len();
        let up_unit = if ul > 1e-9 { up_n * (1.0 / ul) } else { nrm };

        let arch = (t * PI).sin().max(0.0);
        let r = (radius_root * (1.0 - t) + radius_tip * t) * (0.42 + 0.65 * arch);
        let rw = r * 1.60;
        let rh = r * 0.78;
        let mut ring = Vec::with_capacity(n_around);
        for j in 0..n_around {
            let ang = 2.0 * PI * (j as f64) / (n_around as f64);
            let flute_mod = 1.0 + groove * (flutes as f64 * ang).cos() * (0.4 + 0.6 * arch);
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

    add_scalp_underlayer(head, &normals, &frame, &mut out, op_id);

    let clumps = params.clump_count.clamp(12, 72);
    let flutes = params.strands_per_clump.clamp(3, 8);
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
        HairGroomStyle::SideSweep => 0.95,
        HairGroomStyle::ShortWave => 0.85,
        HairGroomStyle::SlickBack => 0.68,
    };

    for ci in 0..clumps {
        let u = -1.0 + 2.0 * (ci as f64) / ((clumps - 1).max(1) as f64);
        let dir = if u >= part { 1.0 } else { 0.45 };
        let seed = ((ci as f64) * 1.73).sin();
        let tier_lift = if ci % 2 == 0 { 0.0018 } else { 0.0046 } * scale;
        let start_x = frame.cx + u * r_x * 0.78;
        let start_y = frame.y_front + frame.depth * (0.14 + 0.14 * u.abs());
        let start_z = frame.z_min + frame.height * (0.815 - 0.055 * u.abs());

        let n_pts = 22usize;
        let mut pts = Vec::with_capacity(n_pts);
        for k in 0..n_pts {
            let t = (k as f64) / ((n_pts - 1) as f64);
            let wave = (t * wave_freq * PI * 1.1 + ci as f64 * 0.35).sin() * wave_amp * 1.25 * (0.20 + 0.80 * t);
            let sweep = match params.style {
                HairGroomStyle::SlickBack => 0.0,
                HairGroomStyle::Pompadour => dir * 0.28 * frame.half_w * (t * 0.78 + 0.22 * (t * PI).sin()),
                HairGroomStyle::SideSweep => dir * 0.34 * frame.half_w * t,
                HairGroomStyle::ShortWave => dir * 0.18 * frame.half_w * t,
            };
            let px = start_x + sweep + wave;
            let py = start_y + (y_mid + r_y * 1.03 - start_y) * t;
            let crest_arch = if params.style == HairGroomStyle::Pompadour {
                0.34 * (t * PI).sin() * (1.0 - t * 0.50)
            } else {
                0.24 * (t * PI).sin()
            };
            let pz = start_z + r_z * (crest_arch - 0.42 * t * t);
            let crown_taper = (1.0 - 0.52 * u.abs()).max(0.28);
            let lift = (0.0028 * scale) + tier_lift + vol * style_lift * (0.30 + 0.70 * (t * PI).sin()) * crown_taper;
            let (snapped, nrm) = snap_to_head(head, &normals, Vec3::new(px, py, pz), lift);
            pts.push((snapped, nrm));
        }
        let rad_root = (0.0102 + 0.0018 * (0.5 + 0.5 * seed)) * scale;
        let rad_tip = rad_root * 0.45;
        add_fluted_clump(&mut out, &pts, rad_root, rad_tip, flutes, params.groove_depth.max(0.24), op_id);
    }

    let side_count = 6usize;
    for side in [-1.0_f64, 1.0_f64] {
        for si in 0..side_count {
            let s = (si as f64) / ((side_count - 1).max(1) as f64);
            let mut pts = Vec::with_capacity(7);
            for k in 0..7 {
                let t = (k as f64) / 6.0;
                let px = frame.cx + side * r_x * (0.96 - 0.08 * t);
                let py = frame.y_front + frame.depth * (0.28 + 0.16 * s + 0.48 * t);
                let pz = frame.z_min + frame.height * (0.84 - 0.18 * s - 0.08 * t);
                let lift = (0.0032 * scale) + vol * 0.38 * (t * PI).sin();
                let (snapped, nrm) = snap_to_head(head, &normals, Vec3::new(px, py, pz), lift);
                pts.push((snapped, nrm));
            }
            add_fluted_clump(&mut out, &pts, 0.0075 * scale, 0.0034 * scale, flutes.min(5), params.groove_depth, op_id);
        }
    }

    let nape_count = 14usize;
    for ni in 0..nape_count {
        let u = -1.0 + 2.0 * (ni as f64) / ((nape_count - 1).max(1) as f64);
        let a = u * 1.18;
        let mut pts = Vec::with_capacity(8);
        for k in 0..8 {
            let t = (k as f64) / 7.0;
            let px = frame.cx + a.sin() * r_x * (0.96 - 0.08 * t);
            let py = y_mid + a.cos() * r_y * (1.06 - 0.14 * t);
            let pz = frame.z_min + frame.height * (0.80 - 0.34 * t);
            let lift = (0.0040 * scale) + vol * 0.35 * (t * PI).sin();
            let (snapped, nrm) = snap_to_head(head, &normals, Vec3::new(px, py, pz), lift);
            pts.push((snapped, nrm));
        }
        add_fluted_clump(&mut out, &pts, 0.0095 * scale, 0.0038 * scale, flutes.min(5), params.groove_depth, op_id);
    }

    if params.hero_lock == HeroLockStyle::SCurl {
        let anchor_raw = Vec3::new(
            frame.cx - frame.half_w * 0.18,
            frame.y_front + frame.depth * 0.17,
            frame.z_min + frame.height * 0.90,
        );
        let (anchor, anrm) = snap_to_head(head, &normals, anchor_raw, 0.011 * scale);
        let mut pts = Vec::with_capacity(20);
        for k in 0..20 {
            let t = (k as f64) / 19.0;
            let dx = -0.022 * (t * 1.05 * PI).sin() * scale + 0.028 * t * t * scale;
            let dy = -0.026 * (t * 0.90 * PI).sin() * scale;
            let dz = -0.056 * t * scale + 0.016 * (t * t) * scale;
            let p = anchor + Vec3::new(dx, dy, dz);
            pts.push((p, anrm));
        }
        add_fluted_clump(&mut out, &pts, 0.0108 * scale, 0.0022 * scale, flutes.min(6), params.groove_depth.max(0.32), op_id);

        let sub_anchor = anchor + Vec3::new(0.009 * scale, 0.002 * scale, 0.002 * scale);
        let mut sub_pts = Vec::with_capacity(16);
        for k in 0..16 {
            let t = (k as f64) / 15.0;
            let dx = -0.016 * (t * 1.05 * PI).sin() * scale + 0.022 * t * t * scale;
            let dy = -0.022 * (t * 0.90 * PI).sin() * scale;
            let dz = -0.048 * t * scale + 0.012 * (t * t) * scale;
            sub_pts.push((sub_anchor + Vec3::new(dx, dy, dz), anrm));
        }
        add_fluted_clump(&mut out, &sub_pts, 0.0068 * scale, 0.0018 * scale, flutes.min(5), params.groove_depth.max(0.30), op_id);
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
