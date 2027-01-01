use crate::math::Vec3;
use crate::mesh::PolyMesh;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeadZone {
    Glabella,
    BrowRidge,
    BrowInner,
    CheekHollow,
    Zygomatic,
    Jawline,
    Chin,
    ChinCleft,
    NoseBridge,
    NoseTip,
    Lips,
    Nasolabial,
    Forehead,
    ForeheadRight,
    ForeheadLeft,
    Temples,
    Scalp,
    Nape,
    Hairline,
}

impl HeadZone {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "glabella" => Ok(Self::Glabella),
            "brow_ridge" | "brow" => Ok(Self::BrowRidge),
            "brow_inner" => Ok(Self::BrowInner),
            "cheek_hollow" | "cheek" => Ok(Self::CheekHollow),
            "zygomatic" | "cheekbone" => Ok(Self::Zygomatic),
            "jawline" | "jaw" => Ok(Self::Jawline),
            "chin" => Ok(Self::Chin),
            "chin_cleft" => Ok(Self::ChinCleft),
            "nose_bridge" => Ok(Self::NoseBridge),
            "nose_tip" => Ok(Self::NoseTip),
            "lips" | "mouth" => Ok(Self::Lips),
            "nasolabial" => Ok(Self::Nasolabial),
            "forehead" => Ok(Self::Forehead),
            "forehead_right" => Ok(Self::ForeheadRight),
            "forehead_left" => Ok(Self::ForeheadLeft),
            "temples" | "temple" => Ok(Self::Temples),
            "scalp" | "crown" => Ok(Self::Scalp),
            "nape" | "back" => Ok(Self::Nape),
            "hairline" => Ok(Self::Hairline),
            other => Err(format!("unknown head zone '{other}'")),
        }
    }

    pub fn weight(self, p: Vec3, n: Vec3, f: &HeadZoneFrame) -> f64 {
        let sx = (p.x - f.cx) / f.half_w;
        let ax = sx.abs();
        let sy = (p.y - f.y_front) / f.depth;
        let sz = (p.z - f.z_min) / f.height;
        let front = smoothstep(-0.15, 0.35, -n.y);
        match self {
            Self::Glabella => gauss3(ax, sy, sz, 0.0, 0.14, 0.688, 0.095, 0.22, 0.038) * front,
            Self::BrowRidge => gauss3(ax, sy, sz, 0.34, 0.16, 0.688, 0.22, 0.24, 0.036) * front,
            Self::BrowInner => gauss3(ax, sy, sz, 0.16, 0.14, 0.682, 0.11, 0.22, 0.036) * front,
            Self::CheekHollow => gauss3(ax, sy, sz, 0.42, 0.28, 0.46, 0.16, 0.20, 0.075) * front,
            Self::Zygomatic => gauss3(ax, sy, sz, 0.42, 0.22, 0.60, 0.18, 0.22, 0.065) * front,
            Self::Jawline => gauss3(ax, sy, sz, 0.44, 0.34, 0.40, 0.18, 0.24, 0.075),
            Self::Chin => gauss3(ax, sy, sz, 0.0, 0.15, 0.35, 0.20, 0.20, 0.060) * front,
            Self::ChinCleft => gauss3(ax, sy, sz, 0.0, 0.11, 0.34, 0.048, 0.18, 0.045) * front,
            Self::NoseBridge => gauss3(ax, sy, sz, 0.0, 0.08, 0.63, 0.09, 0.18, 0.065) * front,
            Self::NoseTip => gauss3(ax, sy, sz, 0.0, 0.02, 0.55, 0.10, 0.15, 0.045) * front,
            Self::Lips => gauss3(ax, sy, sz, 0.0, 0.10, 0.44, 0.22, 0.18, 0.048) * front,
            Self::Nasolabial => {
                let d_line = (ax - (0.14 + (0.56 - sz).clamp(0.0, 0.16) * 0.9)).abs();
                gauss1(d_line, 0.045) * gauss1(sz - 0.49, 0.065) * gauss1(sy - 0.14, 0.20) * front
            }
            Self::Forehead => gauss3(ax, sy, sz, 0.0, 0.18, 0.83, 0.42, 0.26, 0.085) * front,
            Self::ForeheadRight => gauss3(sx, sy, sz, -0.22, 0.18, 0.83, 0.20, 0.26, 0.085) * front,
            Self::ForeheadLeft => gauss3(sx, sy, sz, 0.22, 0.18, 0.83, 0.20, 0.26, 0.085) * front,
            Self::Temples => gauss3(ax, sy, sz, 0.58, 0.36, 0.76, 0.16, 0.22, 0.090),
            Self::Scalp => {
                let top = smoothstep(0.68, 0.82, sz);
                let back_side = smoothstep(0.18, 0.42, sy) * smoothstep(0.45, 0.62, sz);
                top.max(back_side).clamp(0.0, 1.0)
            }
            Self::Nape => smoothstep(0.50, 0.78, sy) * gauss1(sz - 0.52, 0.18),
            Self::Hairline => {
                let band_front = gauss1(sz - 0.87, 0.055) * smoothstep(-0.1, 0.35, -n.y);
                let band_temple = gauss1(ax - 0.55, 0.12) * gauss1(sz - 0.74, 0.10) * gauss1(sy - 0.26, 0.16);
                band_front.max(band_temple).clamp(0.0, 1.0)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadZoneFrame {
    pub cx: f64,
    pub half_w: f64,
    pub y_front: f64,
    pub depth: f64,
    pub z_min: f64,
    pub height: f64,
}

impl HeadZoneFrame {
    pub fn from_mesh(mesh: &PolyMesh) -> Self {
        let aabb = mesh.aabb();
        let full_h = (aabb.max.z - aabb.min.z).max(1e-6);
        let full_d = (aabb.max.y - aabb.min.y).max(1e-6);

        if full_h / full_d > 2.4 {
            let z_cranium = aabb.max.z - 0.11 * full_h;
            let mut cr_min_x = f64::INFINITY;
            let mut cr_max_x = f64::NEG_INFINITY;
            for &v in &mesh.verts {
                if v.z >= z_cranium {
                    cr_min_x = cr_min_x.min(v.x);
                    cr_max_x = cr_max_x.max(v.x);
                }
            }
            let head_hw = if cr_max_x > cr_min_x + 1e-6 {
                0.5 * (cr_max_x - cr_min_x)
            } else {
                0.05276 * full_h
            };
            let head_h = (head_hw * 3.2321).clamp(0.12 * full_h, 0.28 * full_h);
            let z_min = aabb.max.z - head_h;
            let z_cut = z_min + 0.42 * head_h;
            let mut c_min_x = f64::INFINITY;
            let mut c_max_x = f64::NEG_INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for &v in &mesh.verts {
                if v.z >= z_min {
                    min_y = min_y.min(v.y);
                    max_y = max_y.max(v.y);
                    if v.z >= z_cut {
                        c_min_x = c_min_x.min(v.x);
                        c_max_x = c_max_x.max(v.x);
                    }
                }
            }
            if c_max_x > c_min_x + 1e-6 && max_y > min_y + 1e-6 {
                return Self {
                    cx: 0.5 * (c_min_x + c_max_x),
                    half_w: 0.5 * (c_max_x - c_min_x),
                    y_front: min_y,
                    depth: max_y - min_y,
                    z_min,
                    height: head_h,
                };
            }
        }

        let z_min = aabb.min.z;
        let height = full_h;
        let z_cut = z_min + 0.42 * height;
        let mut c_min_x = f64::INFINITY;
        let mut c_max_x = f64::NEG_INFINITY;
        let mut found = false;
        for &v in &mesh.verts {
            if v.z >= z_cut {
                c_min_x = c_min_x.min(v.x);
                c_max_x = c_max_x.max(v.x);
                found = true;
            }
        }
        let (cx, half_w) = if found && c_max_x > c_min_x + 1e-6 {
            (0.5 * (c_min_x + c_max_x), 0.5 * (c_max_x - c_min_x))
        } else {
            (
                0.5 * (aabb.min.x + aabb.max.x),
                (0.5 * (aabb.max.x - aabb.min.x)).max(1e-6),
            )
        };
        let depth = full_d;
        Self {
            cx,
            half_w,
            y_front: aabb.min.y,
            depth,
            z_min,
            height,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadSculptOp {
    Inflate,
    Carve,
    Crease,
    Sharpen,
    Smooth,
}

impl HeadSculptOp {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "inflate" | "region_inflate" | "push" => Ok(Self::Inflate),
            "carve" | "region_carve" | "hollow" | "pinch_in" => Ok(Self::Carve),
            "crease" | "region_crease" | "groove" => Ok(Self::Crease),
            "sharpen" | "region_sharpen" => Ok(Self::Sharpen),
            "smooth" | "region_smooth" => Ok(Self::Smooth),
            other => Err(format!("unknown head sculpt op '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadSculptLayer {
    pub op: HeadSculptOp,
    pub zone: HeadZone,
    pub amount: f64,
    pub sharpness: f64,
}

impl Default for HeadSculptLayer {
    fn default() -> Self {
        Self {
            op: HeadSculptOp::Inflate,
            zone: HeadZone::BrowRidge,
            amount: 0.004,
            sharpness: 1.0,
        }
    }
}

fn gauss1(d: f64, sigma: f64) -> f64 {
    let t = d / sigma.max(1e-6);
    (-0.5 * t * t).exp()
}

fn gauss3(x: f64, y: f64, z: f64, cx: f64, cy: f64, cz: f64, rx: f64, ry: f64, rz: f64) -> f64 {
    let dx = (x - cx) / rx.max(1e-6);
    let dy = (y - cy) / ry.max(1e-6);
    let dz = (z - cz) / rz.max(1e-6);
    (-0.5 * (dx * dx + dy * dy + dz * dz)).exp()
}

fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-9)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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

fn build_adjacency(mesh: &PolyMesh) -> Vec<Vec<usize>> {
    let mut adj = vec![Vec::<usize>::new(); mesh.verts.len()];
    for f in &mesh.faces {
        let k = f.verts.len();
        for i in 0..k {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % k];
            if !adj[a].contains(&b) {
                adj[a].push(b);
            }
            if !adj[b].contains(&a) {
                adj[b].push(a);
            }
        }
    }
    adj
}

pub fn apply_head_sculpt_layer(mesh: &PolyMesh, layer: &HeadSculptLayer, _op_id: u32) -> Result<PolyMesh, String> {
    if mesh.verts.is_empty() {
        return Err("head_sculpt requires non-empty mesh".into());
    }
    if !layer.amount.is_finite() {
        return Err("head_sculpt requires finite amount".into());
    }
    let mut out = mesh.clone();
    let normals = compute_vertex_normals(&out);
    let frame = HeadZoneFrame::from_mesh(&out);
    let sharp = layer.sharpness.clamp(0.25, 4.0);
    let weights: Vec<f64> = out
        .verts
        .iter()
        .zip(normals.iter())
        .map(|(&p, &n)| layer.zone.weight(p, n, &frame).powf(sharp))
        .collect();

    match layer.op {
        HeadSculptOp::Inflate => {
            for i in 0..out.verts.len() {
                if weights[i] > 1e-4 {
                    out.verts[i] = out.verts[i] + normals[i] * (layer.amount * 1.35 * weights[i].powf(0.95));
                }
            }
        }
        HeadSculptOp::Carve => {
            for i in 0..out.verts.len() {
                if weights[i] > 1e-4 {
                    out.verts[i] = out.verts[i] - normals[i] * (layer.amount * 1.55 * weights[i].powf(1.05));
                }
            }
        }
        HeadSculptOp::Crease => {
            for i in 0..out.verts.len() {
                let w = weights[i];
                if w > 1e-4 {
                    let groove = w.powf(1.35);
                    let ridge = (w * (1.0 - w) * 4.0).clamp(0.0, 1.0);
                    let disp = layer.amount * (-1.65 * groove + 0.42 * ridge);
                    out.verts[i] = out.verts[i] + normals[i] * disp;
                }
            }
        }
        HeadSculptOp::Smooth => {
            let adj = build_adjacency(&out);
            let prev = out.verts.clone();
            let alpha = layer.amount.clamp(0.0, 1.0);
            for i in 0..out.verts.len() {
                if weights[i] > 1e-4 && !adj[i].is_empty() {
                    let mut avg = Vec3::ZERO;
                    for &nb in &adj[i] {
                        avg = avg + prev[nb];
                    }
                    avg = avg * (1.0 / adj[i].len() as f64);
                    out.verts[i] = prev[i] + (avg - prev[i]) * (alpha * weights[i]);
                }
            }
        }
        HeadSculptOp::Sharpen => {
            let adj = build_adjacency(&out);
            let strength = layer.amount.clamp(0.0, 1.5);
            let max_step = 0.004 * (frame.height / 0.284).max(0.1);
            for _ in 0..3 {
                let prev = out.verts.clone();
                for i in 0..out.verts.len() {
                    if weights[i] > 1e-4 && !adj[i].is_empty() {
                        let mut avg = Vec3::ZERO;
                        for &nb in &adj[i] {
                            avg = avg + prev[nb];
                        }
                        avg = avg * (1.0 / adj[i].len() as f64);
                        let mut delta = (prev[i] - avg) * (0.55 * strength * weights[i]);
                        let dl = delta.len();
                        if dl > max_step {
                            delta = delta * (max_step / dl);
                        }
                        out.verts[i] = prev[i] + delta;
                    }
                }
            }
        }
    }

    out.vertex_normals.clear();
    out.smooth_angle_deg = mesh.smooth_angle_deg.or(Some(85.0));
    out.weighted_normals = true;
    Ok(out)
}

pub(crate) fn apply_anatomical_face_tint(mesh: &mut PolyMesh) {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return;
    }
    let frame = HeadZoneFrame::from_mesh(mesh);
    let normals = compute_vertex_normals(mesh);
    let mut vcols: Vec<[f32; 4]> = Vec::with_capacity(mesh.verts.len());

    for (&p, &n) in mesh.verts.iter().zip(normals.iter()) {
        if p.z < frame.z_min {
            vcols.push([1.0, 1.0, 1.0, 1.0]);
            continue;
        }
        let ax = ((p.x - frame.cx) / frame.half_w).abs();
        let sy = (p.y - frame.y_front) / frame.depth;
        let sz = (p.z - frame.z_min) / frame.height;
        let front = smoothstep(-0.05, 0.40, -n.y);

        let lip_x = (1.0 - smoothstep(0.15, 0.25, ax)).clamp(0.0, 1.0);
        let lip_z = gauss1(sz - 0.352, 0.022);
        let lip_y = 1.0 - smoothstep(0.12, 0.22, sy);
        let lip_w = (lip_x * lip_z * lip_y * front).clamp(0.0, 1.0);

        let cheek_w = gauss3(ax, sy, sz, 0.42, 0.20, 0.52, 0.18, 0.16, 0.065) * front;
        let lid_x = gauss1(ax - 0.34, 0.11);
        let lid_z = gauss1(sz - 0.640, 0.014);
        let lid_w = (lid_x * lid_z * lip_y * front).clamp(0.0, 1.0);

        let nost_w = (gauss1(ax - 0.075, 0.04)
            * gauss1(sz - 0.435, 0.012)
            * (1.0 - smoothstep(0.08, 0.18, sy))
            * smoothstep(0.15, 0.65, -n.z))
        .clamp(0.0, 1.0);

        let mut r = 1.0_f64;
        let mut g = 1.0_f64;
        let mut b = 1.0_f64;

        r += (0.94 - r) * (lip_w * 0.65);
        g += (0.68 - g) * (lip_w * 0.65);
        b += (0.66 - b) * (lip_w * 0.65);

        r *= 1.0 + 0.02 * cheek_w;
        g *= 1.0 - 0.045 * cheek_w;
        b *= 1.0 - 0.055 * cheek_w;

        let ao = (0.14 * lid_w + 0.16 * nost_w).clamp(0.0, 0.26);
        r *= 1.0 - ao;
        g *= 1.0 - ao * 1.12;
        b *= 1.0 - ao * 1.15;

        vcols.push([
            r.clamp(0.0, 1.0) as f32,
            g.clamp(0.0, 1.0) as f32,
            b.clamp(0.0, 1.0) as f32,
            1.0,
        ]);
    }

    for f in &mut mesh.faces {
        if f.colors.is_empty() {
            f.colors = f.verts.iter().map(|&vi| vcols[vi]).collect();
        }
    }
}

pub fn assign_head_facial_uvs_with_frame(mesh: &mut PolyMesh, frame: &HeadZoneFrame) {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return;
    }
    let y_mid = frame.y_front + frame.depth * 0.45;
    let inv_tau = 1.0 / std::f64::consts::TAU;
    let inv_h = 1.0 / frame.height.max(1e-6);

    for f in &mut mesh.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let mut us: Vec<f32> = Vec::with_capacity(f.verts.len());
        let mut vs: Vec<f32> = Vec::with_capacity(f.verts.len());
        let mut min_u = f32::INFINITY;
        let mut max_u = f32::NEG_INFINITY;
        for &vi in &f.verts {
            let p = mesh.verts[vi];
            let theta = (p.x - frame.cx).atan2(-(p.y - y_mid));
            let u = (0.5 + theta * inv_tau) as f32;
            let v = ((p.z - frame.z_min) * inv_h) as f32;
            min_u = min_u.min(u);
            max_u = max_u.max(u);
            us.push(u);
            vs.push(v);
        }
        if max_u - min_u > 0.5 {
            for u in &mut us {
                if *u < 0.5 {
                    *u += 1.0;
                }
            }
        }
        f.uvs = us.into_iter().zip(vs).map(|(u, v)| [u, v]).collect();
    }
}

pub fn assign_head_facial_uvs(mesh: &mut PolyMesh) {
    let frame = HeadZoneFrame::from_mesh(mesh);
    assign_head_facial_uvs_with_frame(mesh, &frame);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::{make_head_base_mesh, HeadBaseMeshParams};

    #[test]
    fn head_zones_cover_morphed_cc0_head_and_sculpt_layers_deform() {
        let p = HeadBaseMeshParams {
            male: 1.0,
            chin_square: 1.0,
            subsurf_levels: 0,
            ..HeadBaseMeshParams::default()
        };
        let head = make_head_base_mesh(&p, 1).expect("cc0 head");
        let normals = compute_vertex_normals(&head);
        let frame = HeadZoneFrame::from_mesh(&head);

        for name in [
            "glabella",
            "brow_ridge",
            "cheek_hollow",
            "jawline",
            "chin_cleft",
            "scalp",
            "hairline",
            "forehead_right",
            "nape",
        ] {
            let z = HeadZone::parse(name).expect("valid zone");
            let active = head
                .verts
                .iter()
                .zip(normals.iter())
                .filter(|(&v, &n)| z.weight(v, n, &frame) > 0.25)
                .count();
            assert!(active >= 10, "zone {name} matched only {active} verts");
        }

        let furrowed = apply_head_sculpt_layer(
            &head,
            &HeadSculptLayer {
                op: HeadSculptOp::Crease,
                zone: HeadZone::Glabella,
                amount: 0.005,
                sharpness: 1.0,
            },
            2,
        )
        .expect("crease glabella");
        let moved = head
            .verts
            .iter()
            .zip(furrowed.verts.iter())
            .filter(|(a, b)| (**a - **b).len() > 1e-4)
            .count();
        assert!(moved >= 10, "glabella crease should deform >= 10 verts, got {moved}");

        let sharpened = apply_head_sculpt_layer(
            &furrowed,
            &HeadSculptLayer {
                op: HeadSculptOp::Sharpen,
                zone: HeadZone::Jawline,
                amount: 0.65,
                sharpness: 1.0,
            },
            3,
        )
        .expect("sharpen jawline");
        assert!(sharpened.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));
    }
}
