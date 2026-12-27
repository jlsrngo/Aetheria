use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::SmallVec;
use std::collections::{HashMap, HashSet};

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
            Self::Shirt => (0.555, 0.825, 0.0, 0.68),
            Self::Vest => (0.555, 0.815, 0.0, 0.36),
            Self::Pants => (0.085, 0.585, 0.0, 0.58),
            Self::Shorts => (0.34, 0.585, 0.0, 0.55),
            Self::Skirt => (0.34, 0.59, 0.0, 0.55),
            Self::Boots => (0.0, 0.115, 0.0, 1.0),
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
    let smooth_iters = params.smooth_iters.min(8);

    let body_vn = compute_vertex_normals(body);

    let mut vmap: HashMap<usize, usize> = HashMap::new();
    let mut base_pos: Vec<Vec3> = Vec::new();
    let mut base_nrm: Vec<Vec3> = Vec::new();
    let mut faces: Vec<SmallVec<[usize; 4]>> = Vec::new();

    for f in &body.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let mut fc = Vec3::ZERO;
        for &vi in &f.verts {
            fc = fc + body.verts[vi];
        }
        fc = fc * (1.0 / (f.verts.len() as f64));
        let sz = (fc.z - aabb.min.z) / h;
        let ax = (fc.x - cx).abs() / half_w;
        if sz < z_lo || sz > z_hi || ax < x_lo || ax > x_hi {
            continue;
        }
        let mut nf: SmallVec<[usize; 4]> = SmallVec::new();
        for &vi in &f.verts {
            let ni = *vmap.entry(vi).or_insert_with(|| {
                let idx = base_pos.len();
                base_pos.push(body.verts[vi]);
                base_nrm.push(body_vn[vi]);
                idx
            });
            nf.push(ni);
        }
        faces.push(nf);
    }

    if faces.is_empty() {
        return Err("garment_fit region matched no faces on body mesh".into());
    }

    let n_verts = base_pos.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n_verts];
    let mut dir_edge_cnt: HashMap<(usize, usize), usize> = HashMap::new();
    let mut undir_edge_cnt: HashMap<(usize, usize), usize> = HashMap::new();

    for f in &faces {
        let k = f.len();
        for i in 0..k {
            let a = f[i];
            let b = f[(i + 1) % k];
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

    let mut smoothed = base_pos.clone();
    for _ in 0..smooth_iters {
        let prev = smoothed.clone();
        for i in 0..n_verts {
            if boundary_verts.contains(&i) || adj[i].is_empty() {
                continue;
            }
            let mut avg = Vec3::ZERO;
            for &nb in &adj[i] {
                avg = avg + prev[nb];
            }
            avg = avg * (1.0 / (adj[i].len() as f64));
            let blended = prev[i] * 0.55 + avg * 0.45;
            let d = (blended - base_pos[i]).dot(base_nrm[i]);
            smoothed[i] = if d < 0.0 {
                blended - base_nrm[i] * d
            } else {
                blended
            };
        }
    }

    let z_span = (z_hi - z_lo).max(1e-4);
    let mut out = PolyMesh::new();
    let mut outer_ids = Vec::with_capacity(n_verts);
    let mut inner_ids = Vec::with_capacity(n_verts);

    for i in 0..n_verts {
        let p = smoothed[i];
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
        let flare_off = rad_dir * (flare * bot_t * bot_t);
        let hem_off = if boundary_verts.contains(&i) { hem } else { 0.0 };
        let outer_p = p + n * (ease + hem_off) + flare_off;
        let inner_off = (ease - thickness).max(0.0005);
        let inner_p = p + n * inner_off + flare_off;
        outer_ids.push(out.add_vert(outer_p));
        inner_ids.push(out.add_vert(inner_p));
    }

    for f in &faces {
        let mut outer_f: SmallVec<[usize; 4]> = SmallVec::new();
        for &vi in f {
            outer_f.push(outer_ids[vi]);
        }
        out.add_face(outer_f, op_id, None);

        let mut inner_f: SmallVec<[usize; 4]> = SmallVec::new();
        for &vi in f.iter().rev() {
            inner_f.push(inner_ids[vi]);
        }
        out.add_face(inner_f, op_id, None);
    }

    for (a, b) in boundary_edges {
        let mut rim: SmallVec<[usize; 4]> = SmallVec::new();
        rim.push(outer_ids[b]);
        rim.push(outer_ids[a]);
        rim.push(inner_ids[a]);
        rim.push(inner_ids[b]);
        out.add_face(rim, op_id, None);
    }

    out.smooth_angle_deg = Some(90.0);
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
