use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::SmallVec;
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GarmentRegion {
    Shirt,
    Vest,
    Pants,
    Shorts,
    Skirt,
    Boots,
    Gloves,
    Custom,
}

impl GarmentRegion {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "shirt" | "top" | "tshirt" | "jacket" => Ok(Self::Shirt),
            "vest" | "tank" | "bib" | "bodice" => Ok(Self::Vest),
            "pants" | "trousers" | "overalls_lower" | "jeans" => Ok(Self::Pants),
            "shorts" => Ok(Self::Shorts),
            "skirt" => Ok(Self::Skirt),
            "boots" | "shoes" | "socks" | "footwear" => Ok(Self::Boots),
            "gloves" | "sleeves_lower" => Ok(Self::Gloves),
            "custom" => Ok(Self::Custom),
            other => Err(format!(
                "unknown garment_fit region {other:?} (expected shirt|vest|pants|shorts|skirt|boots|gloves|custom)"
            )),
        }
    }

    fn bounds(self) -> (f64, f64, f64, f64) {
        match self {
            Self::Shirt => (0.545, 0.852, 0.0, 0.68),
            Self::Vest => (0.545, 0.848, 0.0, 0.34),
            Self::Pants => (0.072, 0.580, 0.0, 0.56),
            Self::Shorts => (0.340, 0.580, 0.0, 0.56),
            Self::Skirt => (0.330, 0.580, 0.0, 0.56),
            Self::Boots => (0.0, 0.118, 0.0, 1.0),
            Self::Gloves => (0.45, 0.72, 0.72, 1.0),
            Self::Custom => (0.0, 1.0, 0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct GarmentFitParams {
    pub region: GarmentRegion,
    pub ease: f64,
    pub thickness: f64,
    pub flare: f64,
    pub hem: f64,
    pub z_min_frac: Option<f64>,
    pub z_max_frac: Option<f64>,
    pub arm_reach: Option<f64>,
    pub smooth_iters: usize,
}

impl Default for GarmentFitParams {
    fn default() -> Self {
        Self {
            region: GarmentRegion::Shirt,
            ease: 0.012,
            thickness: 0.005,
            flare: 0.0,
            hem: 0.004,
            z_min_frac: None,
            z_max_frac: None,
            arm_reach: None,
            smooth_iters: 2,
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

fn clip_tris_by_field<F: Fn(Vec3) -> f64>(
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
        let n = if nl > 1e-12 {
            n_raw * (1.0 / nl)
        } else {
            normals[u]
        };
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
        let cnt = (in0 as u8) + (in1 as u8) + (in2 as u8);
        match cnt {
            0 => {}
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

fn compact_tri_mesh(
    verts: Vec<Vec3>,
    normals: Vec<Vec3>,
    tris: Vec<[usize; 3]>,
) -> (Vec<Vec3>, Vec<Vec3>, Vec<[usize; 3]>) {
    let mut map: HashMap<usize, usize> = HashMap::new();
    let mut nv: Vec<Vec3> = Vec::new();
    let mut nn: Vec<Vec3> = Vec::new();
    let mut nt: Vec<[usize; 3]> = Vec::with_capacity(tris.len());
    for tri in tris {
        if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] {
            continue;
        }
        let mut out = [0usize; 3];
        for k in 0..3 {
            let old = tri[k];
            out[k] = *map.entry(old).or_insert_with(|| {
                let idx = nv.len();
                nv.push(verts[old]);
                nn.push(normals[old]);
                idx
            });
        }
        nt.push(out);
    }
    (nv, nn, nt)
}

fn superellipse_point(theta: f64, rx: f64, ry: f64, power: f64) -> (f64, f64) {
    let (s, c) = theta.sin_cos();
    let exp = 2.0 / power.max(1.5);
    let x = c.signum() * c.abs().powf(exp) * rx;
    let y = s.signum() * s.abs().powf(exp) * ry;
    (x, y)
}

fn append_single_boot(
    out: &mut PolyMesh,
    pts: &[Vec3],
    h: f64,
    z_hi_world: f64,
    ease: f64,
    thickness: f64,
    op_id: u32,
) {
    if pts.len() < 8 {
        return;
    }
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    for p in pts {
        min_z = min_z.min(p.z);
        max_z = max_z.max(p.z);
    }
    let top_z = z_hi_world.max(min_z + 0.06 * h);
    let foot_band = min_z + 0.042 * h;
    let ankle_lo = (top_z - 0.032 * h).max(min_z + 0.045 * h);

    let mut fx_min = f64::INFINITY;
    let mut fx_max = f64::NEG_INFINITY;
    let mut fy_min = f64::INFINITY;
    let mut fy_max = f64::NEG_INFINITY;
    let mut ax_min = f64::INFINITY;
    let mut ax_max = f64::NEG_INFINITY;
    let mut ay_min = f64::INFINITY;
    let mut ay_max = f64::NEG_INFINITY;

    for p in pts {
        if p.z <= foot_band {
            fx_min = fx_min.min(p.x);
            fx_max = fx_max.max(p.x);
            fy_min = fy_min.min(p.y);
            fy_max = fy_max.max(p.y);
        }
        if p.z >= ankle_lo {
            ax_min = ax_min.min(p.x);
            ax_max = ax_max.max(p.x);
            ay_min = ay_min.min(p.y);
            ay_max = ay_max.max(p.y);
        }
    }
    if !fx_min.is_finite() {
        for p in pts {
            fx_min = fx_min.min(p.x);
            fx_max = fx_max.max(p.x);
            fy_min = fy_min.min(p.y);
            fy_max = fy_max.max(p.y);
        }
    }
    if !ax_min.is_finite() {
        ax_min = fx_min;
        ax_max = fx_max;
        ay_min = fy_max - (fy_max - fy_min) * 0.42;
        ay_max = fy_max;
    }

    let pad = ease + thickness;
    let foot_cx = 0.5 * (fx_min + fx_max);
    let foot_rx = (0.5 * (fx_max - fx_min) + pad + 0.002 * h).max(0.015 * h);
    let toe_y = fy_min - pad - 0.004 * h;
    let heel_y = fy_max + pad + 0.002 * h;
    let foot_cy = 0.5 * (toe_y + heel_y);
    let foot_ry = (0.5 * (heel_y - toe_y)).max(foot_rx * 1.3);

    let ankle_cx = 0.5 * (ax_min + ax_max);
    let ankle_cy = 0.5 * (ay_min + ay_max);
    let ankle_rx = (0.5 * (ax_max - ax_min) + pad).max(0.014 * h);
    let ankle_ry = (0.5 * (ay_max - ay_min) + pad).max(0.016 * h);

    let sole_h = (0.011 * h).max(thickness * 1.5);
    let sole_z0 = min_z - 0.003 * h;
    let vamp_z1 = (min_z + 0.032 * h).min(top_z - 0.025 * h);
    let vamp_z2 = (min_z + 0.056 * h).min(top_z - 0.015 * h);
    let shaft_z0 = (min_z + 0.072 * h).min(top_z - 0.010 * h);
    let cuff_z = (top_z - 0.008 * h).max(shaft_z0 + 0.002 * h);

    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;

    struct BootStation {
        z: f64,
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
        power: f64,
    }

    let stations = [
        BootStation {
            z: sole_z0,
            cx: foot_cx,
            cy: foot_cy,
            rx: foot_rx * 0.96,
            ry: foot_ry * 0.97,
            power: 2.8,
        },
        BootStation {
            z: sole_z0 + sole_h * 0.25,
            cx: foot_cx,
            cy: foot_cy,
            rx: foot_rx * 1.03,
            ry: foot_ry * 1.02,
            power: 2.8,
        },
        BootStation {
            z: sole_z0 + sole_h,
            cx: foot_cx,
            cy: foot_cy,
            rx: foot_rx * 1.03,
            ry: foot_ry * 1.02,
            power: 2.7,
        },
        BootStation {
            z: sole_z0 + sole_h + 0.003 * h,
            cx: foot_cx,
            cy: foot_cy,
            rx: foot_rx * 0.96,
            ry: foot_ry * 0.97,
            power: 2.5,
        },
        BootStation {
            z: vamp_z1,
            cx: lerp(foot_cx, ankle_cx, 0.25),
            cy: lerp(foot_cy, ankle_cy, 0.22),
            rx: lerp(foot_rx * 0.93, ankle_rx * 1.06, 0.22),
            ry: lerp(foot_ry * 0.90, ankle_ry * 1.15, 0.22),
            power: 2.3,
        },
        BootStation {
            z: vamp_z2,
            cx: lerp(foot_cx, ankle_cx, 0.68),
            cy: lerp(foot_cy, ankle_cy, 0.65),
            rx: lerp(foot_rx * 0.88, ankle_rx * 1.04, 0.68),
            ry: lerp(foot_ry * 0.72, ankle_ry * 1.18, 0.68),
            power: 2.1,
        },
        BootStation {
            z: shaft_z0,
            cx: ankle_cx,
            cy: ankle_cy,
            rx: ankle_rx * 1.02,
            ry: ankle_ry * 1.06,
            power: 2.0,
        },
        BootStation {
            z: lerp(shaft_z0, cuff_z, 0.5),
            cx: ankle_cx,
            cy: ankle_cy,
            rx: ankle_rx * 1.03,
            ry: ankle_ry * 1.04,
            power: 2.0,
        },
        BootStation {
            z: cuff_z,
            cx: ankle_cx,
            cy: ankle_cy,
            rx: ankle_rx * 1.07,
            ry: ankle_ry * 1.07,
            power: 2.0,
        },
        BootStation {
            z: top_z,
            cx: ankle_cx,
            cy: ankle_cy,
            rx: ankle_rx * 1.06,
            ry: ankle_ry * 1.06,
            power: 2.0,
        },
        BootStation {
            z: top_z,
            cx: ankle_cx,
            cy: ankle_cy,
            rx: (ankle_rx - thickness).max(0.008 * h),
            ry: (ankle_ry - thickness).max(0.008 * h),
            power: 2.0,
        },
    ];

    let segs = 32usize;
    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(stations.len());
    for st in &stations {
        let mut ring = Vec::with_capacity(segs);
        for j in 0..segs {
            let theta = 2.0 * PI * (j as f64) / (segs as f64);
            let (ox, oy) = superellipse_point(theta, st.rx, st.ry, st.power);
            ring.push(out.add_vert(Vec3::new(st.cx + ox, st.cy + oy, st.z)));
        }
        rings.push(ring);
    }

    for r in 0..(rings.len() - 1) {
        for j in 0..segs {
            let nj = (j + 1) % segs;
            out.add_face(
                SmallVec::from_slice(&[rings[r][j], rings[r][nj], rings[r + 1][nj], rings[r + 1][j]]),
                op_id,
                None,
            );
        }
    }

    let bot_c = out.add_vert(Vec3::new(foot_cx, foot_cy, sole_z0));
    for j in 0..segs {
        let nj = (j + 1) % segs;
        out.add_face(
            SmallVec::from_slice(&[bot_c, rings[0][nj], rings[0][j]]),
            op_id,
            None,
        );
    }

    let top_ring = rings.last().expect("boot has at least one ring");
    let top_c = out.add_vert(Vec3::new(ankle_cx, ankle_cy, top_z - 0.004 * h));
    for j in 0..segs {
        let nj = (j + 1) % segs;
        out.add_face(
            SmallVec::from_slice(&[top_c, top_ring[j], top_ring[nj]]),
            op_id,
            None,
        );
    }
}

fn build_fitted_boots(
    body: &PolyMesh,
    h: f64,
    cx: f64,
    z_hi_world: f64,
    ease: f64,
    thickness: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut left_pts: Vec<Vec3> = Vec::new();
    let mut right_pts: Vec<Vec3> = Vec::new();
    for &p in &body.verts {
        if p.z <= z_hi_world + 0.01 * h {
            if p.x < cx {
                left_pts.push(p);
            } else {
                right_pts.push(p);
            }
        }
    }
    if left_pts.is_empty() && right_pts.is_empty() {
        return Err("garment_fit boots matched no foot vertices on body mesh".into());
    }
    let mut out = PolyMesh::new();
    append_single_boot(&mut out, &left_pts, h, z_hi_world, ease, thickness, op_id);
    append_single_boot(&mut out, &right_pts, h, z_hi_world, ease, thickness, op_id);
    if out.faces.is_empty() {
        return Err("garment_fit boots could not construct boot geometry".into());
    }
    out.smooth_angle_deg = Some(60.0);
    out.weighted_normals = true;
    Ok(out)
}

fn build_fitted_skirt(
    body: &PolyMesh,
    h: f64,
    cx: f64,
    cy: f64,
    z_lo_world: f64,
    z_hi_world: f64,
    ease: f64,
    thickness: f64,
    flare: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut w_min_x = f64::INFINITY;
    let mut w_max_x = f64::NEG_INFINITY;
    let mut w_min_y = f64::INFINITY;
    let mut w_max_y = f64::NEG_INFINITY;
    let mut h_min_x = f64::INFINITY;
    let mut h_max_x = f64::NEG_INFINITY;
    let mut h_min_y = f64::INFINITY;
    let mut h_max_y = f64::NEG_INFINITY;

    let max_torso_x = 0.135 * h;
    for &p in &body.verts {
        if (p.x - cx).abs() > max_torso_x {
            continue;
        }
        if (p.z - z_hi_world).abs() <= 0.025 * h {
            w_min_x = w_min_x.min(p.x);
            w_max_x = w_max_x.max(p.x);
            w_min_y = w_min_y.min(p.y);
            w_max_y = w_max_y.max(p.y);
        }
        if p.z >= z_hi_world - 0.11 * h && p.z <= z_hi_world - 0.04 * h {
            h_min_x = h_min_x.min(p.x);
            h_max_x = h_max_x.max(p.x);
            h_min_y = h_min_y.min(p.y);
            h_max_y = h_max_y.max(p.y);
        }
    }
    if !w_min_x.is_finite() {
        return Err("garment_fit skirt matched no waist vertices on body mesh".into());
    }
    if !h_min_x.is_finite() {
        h_min_x = w_min_x;
        h_max_x = w_max_x;
        h_min_y = w_min_y;
        h_max_y = w_max_y;
    }

    let w_cx = 0.5 * (w_min_x + w_max_x);
    let w_cy = 0.5 * (w_min_y + w_max_y);
    let w_rx = (0.5 * (w_max_x - w_min_x) + ease).max(0.05 * h);
    let w_ry = (0.5 * (w_max_y - w_min_y) + ease).max(0.04 * h);

    let h_cx = 0.5 * (h_min_x + h_max_x);
    let h_cy = 0.5 * (h_min_y + h_max_y);
    let h_rx = (0.5 * (h_max_x - h_min_x) + ease + 0.008 * h).max(w_rx * 1.12);
    let h_ry = (0.5 * (h_max_y - h_min_y) + ease + 0.008 * h).max(w_ry * 1.10);

    let _ = cy;
    let skirt_flare = flare.max(0.055 * h);
    let segs = 64usize;
    let n_rings = 14usize;
    let mut out = PolyMesh::new();
    let mut outer_rings: Vec<Vec<usize>> = Vec::with_capacity(n_rings);
    let mut inner_rings: Vec<Vec<usize>> = Vec::with_capacity(n_rings);

    for ri in 0..n_rings {
        let t = (ri as f64) / ((n_rings - 1) as f64);
        let z = z_hi_world + (z_lo_world - z_hi_world) * t;
        let hip_t = ((t - 0.12).max(0.0) / 0.35).clamp(0.0, 1.0);
        let hip_s = hip_t * hip_t * (3.0 - 2.0 * hip_t);
        let tuck_w = 1.0 - ((t - 0.12).max(0.0) / 0.14).clamp(0.0, 1.0);
        let tuck_top = 1.0 - 0.07 * tuck_w;
        let flare_t = ((t - 0.10).max(0.0) / 0.90).powf(1.35);
        let rcx = w_cx + (h_cx - w_cx) * hip_s;
        let rcy = w_cy + (h_cy - w_cy) * hip_s;
        let base_rx = (w_rx + (h_rx - w_rx) * hip_s) * tuck_top + skirt_flare * flare_t;
        let base_ry = (w_ry + (h_ry - w_ry) * hip_s) * tuck_top + skirt_flare * 0.85 * flare_t;
        let pleat_w = ((t - 0.16).max(0.0) / 0.84).powf(1.35);
        let pleat_amp = 0.0068 * h * pleat_w;

        let mut o_ring = Vec::with_capacity(segs);
        let mut i_ring = Vec::with_capacity(segs);
        for j in 0..segs {
            let theta = 2.0 * PI * (j as f64) / (segs as f64);
            let pleat = pleat_amp * (14.0 * theta).cos();
            let (s, c) = theta.sin_cos();
            let ox = (base_rx + pleat) * c;
            let oy = (base_ry + pleat) * s;
            let ix = (base_rx + pleat - thickness).max(0.02 * h) * c;
            let iy = (base_ry + pleat - thickness).max(0.02 * h) * s;
            o_ring.push(out.add_vert(Vec3::new(rcx + ox, rcy + oy, z)));
            i_ring.push(out.add_vert(Vec3::new(rcx + ix, rcy + iy, z)));
        }
        outer_rings.push(o_ring);
        inner_rings.push(i_ring);
    }

    for r in 0..(n_rings - 1) {
        let v0 = (r as f32) / ((n_rings - 1) as f32) * 3.0;
        let v1 = ((r + 1) as f32) / ((n_rings - 1) as f32) * 3.0;
        for j in 0..segs {
            let nj = (j + 1) % segs;
            let u0 = (j as f32) / (segs as f32) * 6.0;
            let u1 = ((j + 1) as f32) / (segs as f32) * 6.0;
            let fi_o = out.faces.len();
            out.add_face(
                SmallVec::from_slice(&[
                    outer_rings[r][j],
                    outer_rings[r + 1][j],
                    outer_rings[r + 1][nj],
                    outer_rings[r][nj],
                ]),
                op_id,
                None,
            );
            out.faces[fi_o].uvs = vec![[u0, v0], [u0, v1], [u1, v1], [u1, v0]];

            let fi_i = out.faces.len();
            out.add_face(
                SmallVec::from_slice(&[
                    inner_rings[r][nj],
                    inner_rings[r + 1][nj],
                    inner_rings[r + 1][j],
                    inner_rings[r][j],
                ]),
                op_id,
                None,
            );
            out.faces[fi_i].uvs = vec![[u1, v0], [u1, v1], [u0, v1], [u0, v0]];
        }
    }

    for j in 0..segs {
        let nj = (j + 1) % segs;
        let u0 = (j as f32) / (segs as f32) * 6.0;
        let u1 = ((j + 1) as f32) / (segs as f32) * 6.0;
        let ft = out.faces.len();
        out.add_face(
            SmallVec::from_slice(&[
                outer_rings[0][j],
                outer_rings[0][nj],
                inner_rings[0][nj],
                inner_rings[0][j],
            ]),
            op_id,
            None,
        );
        out.faces[ft].uvs = vec![[u0, 0.0], [u1, 0.0], [u1, 0.05], [u0, 0.05]];
        let last = n_rings - 1;
        let fb = out.faces.len();
        out.add_face(
            SmallVec::from_slice(&[
                outer_rings[last][nj],
                outer_rings[last][j],
                inner_rings[last][j],
                inner_rings[last][nj],
            ]),
            op_id,
            None,
        );
        out.faces[fb].uvs = vec![[u1, 3.0], [u0, 3.0], [u0, 2.95], [u1, 2.95]];
    }

    out.smooth_angle_deg = Some(75.0);
    out.weighted_normals = true;
    Ok(out)
}

pub fn make_garment_fit(
    body: &PolyMesh,
    params: &GarmentFitParams,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if body.verts.is_empty() || body.faces.is_empty() {
        return Err("garment_fit requires a non-empty body mesh".into());
    }
    if !params.ease.is_finite()
        || !params.thickness.is_finite()
        || !params.flare.is_finite()
        || !params.hem.is_finite()
    {
        return Err("garment_fit numeric parameters must be finite".into());
    }

    let aabb = body.aabb();
    let h = (aabb.max.z - aabb.min.z).max(1e-6);
    let cx = 0.5 * (aabb.min.x + aabb.max.x);
    let cy = 0.5 * (aabb.min.y + aabb.max.y);
    let half_w = (0.5 * (aabb.max.x - aabb.min.x)).max(1e-6);

    let (dz0, dz1, dx0, dx1) = params.region.bounds();
    let z_lo = params.z_min_frac.unwrap_or(dz0).clamp(0.0, 1.0);
    let z_hi = params.z_max_frac.unwrap_or(dz1).clamp(0.0, 1.0);
    if z_hi <= z_lo + 1e-4 {
        return Err("garment_fit z_max_frac must be greater than z_min_frac".into());
    }
    let x_lo = dx0.clamp(0.0, 1.0);
    let x_hi = params.arm_reach.unwrap_or(dx1).clamp(0.0, 1.0);

    let ease = params.ease.abs().clamp(0.001, 0.08);
    let thickness = params.thickness.abs().clamp(0.001, 0.03);
    let flare = params.flare.clamp(-0.04, 0.25);
    let hem = params.hem.clamp(0.0, 0.03);

    let z_lo_world = aabb.min.z + z_lo * h;
    let z_hi_world = aabb.min.z + z_hi * h;

    if params.region == GarmentRegion::Boots && params.z_min_frac.is_none() {
        return build_fitted_boots(body, h, cx, z_hi_world, ease, thickness, op_id);
    }
    if params.region == GarmentRegion::Skirt {
        return build_fitted_skirt(
            body,
            h,
            cx,
            cy,
            z_lo_world,
            z_hi_world,
            ease,
            thickness,
            flare,
            op_id,
        );
    }

    let body_vn = compute_vertex_normals(body);
    let mut verts = body.verts.clone();
    let mut normals = body_vn;
    let mut tris: Vec<[usize; 3]> = Vec::with_capacity(body.faces.len() * 2);
    for f in &body.faces {
        if f.verts.len() < 3 {
            continue;
        }
        for k in 1..(f.verts.len() - 1) {
            tris.push([f.verts[0], f.verts[k], f.verts[k + 1]]);
        }
    }

    let mut neck_y_sum = 0.0;
    let mut neck_cnt = 0usize;
    for &p in &body.verts {
        let sz = (p.z - aabb.min.z) / h;
        if (0.835..=0.875).contains(&sz) && (p.x - cx).abs() < 0.07 * h {
            neck_y_sum += p.y;
            neck_cnt += 1;
        }
    }
    let neck_y = if neck_cnt > 0 {
        neck_y_sum / (neck_cnt as f64)
    } else {
        cy - 0.02 * h
    };

    if z_lo > 1e-4 {
        tris = clip_tris_by_field(&mut verts, &mut normals, tris, |p| p.z - z_lo_world);
    }

    if z_hi < 1.0 - 1e-4 {
        if matches!(params.region, GarmentRegion::Shirt | GarmentRegion::Vest)
            && params.z_max_frac.is_none()
        {
            let neck_rx = 0.078 * h;
            let front_span = 0.08 * h;
            tris = clip_tris_by_field(&mut verts, &mut normals, tris, |p| {
                let dx = (p.x - cx) / neck_rx;
                let front_t = ((neck_y - p.y) / front_span).clamp(0.0, 1.0);
                let collar_dip = (0.014 + 0.026 * front_t) * h * (-0.5 * dx * dx).exp();
                (z_hi_world - collar_dip) - p.z
            });
        } else {
            tris = clip_tris_by_field(&mut verts, &mut normals, tris, |p| z_hi_world - p.z);
        }
    }

    if x_lo > 1e-4 {
        let x_lo_world = x_lo * half_w;
        tris = clip_tris_by_field(&mut verts, &mut normals, tris, |p| {
            (p.x - cx).abs() - x_lo_world
        });
    }

    if x_hi < 1.0 - 1e-4 {
        let x_hi_world = x_hi * half_w;
        if params.region == GarmentRegion::Shirt {
            let z_sh = aabb.min.z + 0.785 * h;
            let torso_x = 0.125 * h;
            let arm_blend = 0.035 * h;
            tris = clip_tris_by_field(&mut verts, &mut normals, tris, |p| {
                let ax = (p.x - cx).abs();
                let arm_w = ((ax - torso_x) / arm_blend).clamp(0.0, 1.0);
                let slope = 0.42 * (z_sh - p.z).clamp(0.0, 0.22 * h) * arm_w;
                x_hi_world - (ax + slope)
            });
        } else {
            tris = clip_tris_by_field(&mut verts, &mut normals, tris, |p| {
                x_hi_world - (p.x - cx).abs()
            });
        }
    }

    let (base_pos, mut base_nrm, faces) = compact_tri_mesh(verts, normals, tris);
    if faces.is_empty() {
        return Err("garment_fit region matched no faces on body mesh".into());
    }

    let n_verts = base_pos.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n_verts];
    let mut dir_edge_cnt: HashMap<(usize, usize), usize> = HashMap::new();
    let mut undir_edge_cnt: HashMap<(usize, usize), usize> = HashMap::new();

    for f in &faces {
        for i in 0..3 {
            let a = f[i];
            let b = f[(i + 1) % 3];
            *dir_edge_cnt.entry((a, b)).or_insert(0) += 1;
            let key = if a < b { (a, b) } else { (b, a) };
            *undir_edge_cnt.entry(key).or_insert(0) += 1;
            if !adj[a].contains(&b) {
                adj[a].push(b);
            }
            if !adj[b].contains(&a) {
                adj[b].push(a);
            }
        }
    }

    let mut boundary_verts: HashSet<usize> = HashSet::new();
    let mut boundary_edges: Vec<(usize, usize)> = Vec::new();
    for (&(a, b), &cnt) in &dir_edge_cnt {
        let key = if a < b { (a, b) } else { (b, a) };
        if undir_edge_cnt.get(&key).copied().unwrap_or(0) == 1 && cnt == 1 {
            boundary_verts.insert(a);
            boundary_verts.insert(b);
            boundary_edges.push((a, b));
        }
    }

    let mut draped = base_pos.clone();
    if matches!(params.region, GarmentRegion::Shirt | GarmentRegion::Vest) {
        let mut front_chest_y = f64::INFINITY;
        for &p in &draped {
            let sz = (p.z - aabb.min.z) / h;
            let ax = (p.x - cx).abs();
            if (0.69..=0.76).contains(&sz) && ax < 0.095 * h {
                front_chest_y = front_chest_y.min(p.y);
            }
        }
        if front_chest_y.is_finite() {
            for (i, p) in draped.iter_mut().enumerate() {
                if boundary_verts.contains(&i) {
                    continue;
                }
                let sz = (p.z - aabb.min.z) / h;
                let ax = (p.x - cx).abs();
                if p.y < neck_y - 0.015 * h && ax < 0.115 * h && (0.56..=0.78).contains(&sz) {
                    let xw = (-0.5 * (ax / (0.068 * h)).powi(2)).exp();
                    let zw = if sz < 0.72 {
                        ((sz - 0.56) / 0.16).clamp(0.0, 1.0)
                    } else {
                        ((0.78 - sz) / 0.06).clamp(0.0, 1.0)
                    };
                    let target_y = front_chest_y + 0.014 * h * (1.0 - zw);
                    if p.y > target_y {
                        let pull = (0.72 * xw * zw).clamp(0.0, 0.75);
                        p.y = p.y + (target_y - p.y) * pull;
                    }
                }
            }
        }
    }

    let drape_iters = match params.region {
        GarmentRegion::Shirt | GarmentRegion::Vest | GarmentRegion::Skirt => {
            params.smooth_iters.max(6).min(12)
        }
        _ => params.smooth_iters.max(3).min(8),
    };

    for _ in 0..drape_iters {
        let prev = draped.clone();
        for i in 0..n_verts {
            if boundary_verts.contains(&i) || adj[i].is_empty() {
                continue;
            }
            let mut avg = Vec3::ZERO;
            for &nb in &adj[i] {
                avg = avg + prev[nb];
            }
            avg = avg * (1.0 / (adj[i].len() as f64));
            let blended = prev[i] * 0.45 + avg * 0.55;
            let d = (blended - base_pos[i]).dot(base_nrm[i]);
            draped[i] = if d < 0.0 {
                blended - base_nrm[i] * d
            } else {
                blended
            };
        }
    }

    for _ in 0..4 {
        let prev_n = base_nrm.clone();
        for i in 0..n_verts {
            if adj[i].is_empty() {
                continue;
            }
            let mut sum = prev_n[i] * 2.0;
            for &nb in &adj[i] {
                sum = sum + prev_n[nb];
            }
            let l = sum.len();
            if l > 1e-12 {
                base_nrm[i] = sum * (1.0 / l);
            }
        }
    }

    let mut min_edge_len = vec![f64::INFINITY; n_verts];
    for f in &faces {
        for i in 0..3 {
            let a = f[i];
            let b = f[(i + 1) % 3];
            let l = (draped[b] - draped[a]).len();
            min_edge_len[a] = min_edge_len[a].min(l);
            min_edge_len[b] = min_edge_len[b].min(l);
        }
    }

    let z_span = (z_hi - z_lo).max(1e-4);
    let mut out = PolyMesh::new();
    let mut outer_ids = Vec::with_capacity(n_verts);
    let mut inner_ids = Vec::with_capacity(n_verts);

    let default_flare = match params.region {
        GarmentRegion::Shirt | GarmentRegion::Vest => flare.max(0.014),
        GarmentRegion::Skirt => flare.max(0.055),
        _ => flare,
    };

    for i in 0..n_verts {
        let p = draped[i];
        let n = base_nrm[i];
        let sz = ((p.z - aabb.min.z) / h - z_lo) / z_span;
        let bot_t = (1.0 - sz).clamp(0.0, 1.0);
        let radial = Vec3::new(p.x - cx, p.y - cy, 0.0);
        let rl = radial.len();
        let rad_dir = if rl > 1e-6 {
            radial * (1.0 / rl)
        } else {
            Vec3::ZERO
        };
        let az = (p.y - cy).atan2(p.x - cx);
        let cloth_fold = if matches!(params.region, GarmentRegion::Shirt | GarmentRegion::Vest) {
            let fold_w = (bot_t * (1.0 - (sz - 0.55).max(0.0) / 0.45)).clamp(0.0, 1.0);
            let wave = 0.55 * (az * 7.0 + sz * 2.2).sin() + 0.45 * (az * 11.0 - sz * 3.1).cos();
            0.0014 * h * fold_w * (0.5 + 0.5 * wave)
        } else if params.region == GarmentRegion::Pants {
            let knee_w = (-0.5 * ((sz - 0.42) / 0.14).powi(2)).exp();
            let ankle_w = (1.0 - sz / 0.22).clamp(0.0, 1.0);
            let wave = (sz * 22.0 + az * 3.0).sin();
            0.0014 * h * (knee_w + 0.6 * ankle_w) * (0.5 + 0.5 * wave)
        } else {
            0.0
        };
        let flare_off = rad_dir * (default_flare * bot_t * bot_t + cloth_fold);

        let waist_tuck = if matches!(
            params.region,
            GarmentRegion::Pants | GarmentRegion::Shorts | GarmentRegion::Skirt
        ) {
            let top_t = ((sz - 0.85) / 0.15).clamp(0.0, 1.0);
            1.0 - 0.45 * top_t
        } else {
            1.0
        };

        let local_ease = (ease * waist_tuck).max(0.002);
        let local_hem = if boundary_verts.contains(&i) {
            hem.min(local_ease * 0.15)
        } else {
            0.0
        };
        let safe_t = thickness
            .min(local_ease * 0.65)
            .min(min_edge_len[i].max(0.001) * 0.75)
            .max(0.0008);
        let outer_off = local_ease + local_hem;
        let inner_off = (local_ease - safe_t).max(0.0006);

        let outer_p = p + n * outer_off + flare_off;
        let inner_p = p + n * inner_off + flare_off;
        outer_ids.push(out.add_vert(outer_p));
        inner_ids.push(out.add_vert(inner_p));
    }

    let uv_of = |p: Vec3| -> [f32; 2] {
        let u = ((p.x - cx) / h * 5.0 + 0.5) as f32;
        let v = ((p.z - aabb.min.z) / h * 5.0) as f32;
        [u, v]
    };

    for f in &faces {
        let uv0 = uv_of(draped[f[0]]);
        let uv1 = uv_of(draped[f[1]]);
        let uv2 = uv_of(draped[f[2]]);
        let fi_o = out.faces.len();
        out.add_face(
            SmallVec::from_slice(&[outer_ids[f[0]], outer_ids[f[1]], outer_ids[f[2]]]),
            op_id,
            None,
        );
        out.faces[fi_o].uvs = vec![uv0, uv1, uv2];

        let fi_i = out.faces.len();
        out.add_face(
            SmallVec::from_slice(&[inner_ids[f[2]], inner_ids[f[1]], inner_ids[f[0]]]),
            op_id,
            None,
        );
        out.faces[fi_i].uvs = vec![uv2, uv1, uv0];
    }

    for (a, b) in boundary_edges {
        let uva = uv_of(draped[a]);
        let uvb = uv_of(draped[b]);
        let fr = out.faces.len();
        out.add_face(
            SmallVec::from_slice(&[outer_ids[b], outer_ids[a], inner_ids[a], inner_ids[b]]),
            op_id,
            None,
        );
        out.faces[fr].uvs = vec![uvb, uva, uva, uvb];
    }

    out.smooth_angle_deg = Some(75.0);
    out.weighted_normals = true;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::{make_human_base_mesh, HumanBaseMeshParams};

    #[test]
    fn garment_fit_extracts_closed_shells_for_human_base_mesh() {
        let body = make_human_base_mesh(
            &HumanBaseMeshParams {
                height: 1.42,
                shoulder_width: 0.85,
                waist_width: 0.92,
                hip_width: 0.94,
                chest_depth: 0.92,
                limb_thickness: 0.91,
                head_scale: 1.22,
                subsurf_levels: 0,
            },
            1,
        )
        .expect("human body");

        for region in [
            GarmentRegion::Shirt,
            GarmentRegion::Pants,
            GarmentRegion::Boots,
        ] {
            let g = make_garment_fit(
                &body,
                &GarmentFitParams {
                    region,
                    ..GarmentFitParams::default()
                },
                2,
            )
            .expect("garment shell");
            assert!(g.verts.len() > 20, "region={region:?}");
            assert!(g.faces.len() > 20, "region={region:?}");
            assert!(g
                .verts
                .iter()
                .all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));

            let mut edge_cnt: HashMap<(usize, usize), usize> = HashMap::new();
            for f in &g.faces {
                let k = f.verts.len();
                for i in 0..k {
                    let a = f.verts[i];
                    let b = f.verts[(i + 1) % k];
                    let key = if a < b { (a, b) } else { (b, a) };
                    *edge_cnt.entry(key).or_insert(0) += 1;
                }
            }
            let open_edges = edge_cnt.values().filter(|&&c| c != 2).count();
            assert_eq!(
                open_edges, 0,
                "garment_fit {region:?} must be closed manifold, got {open_edges} non-manifold/open edges"
            );
        }

        assert!(GarmentRegion::parse("unknown_piece").is_err());
    }
}
