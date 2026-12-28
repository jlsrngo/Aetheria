use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PleatProfile {
    #[default]
    Sine,
    Knife,
    Box,
    Rib,
}

impl PleatProfile {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sine" | "wave" | "ruffle" => Ok(Self::Sine),
            "knife" | "saw" | "pleat" => Ok(Self::Knife),
            "box" | "square" => Ok(Self::Box),
            "rib" | "knit" | "flute" => Ok(Self::Rib),
            other => Err(format!(
                "[CHECK] pleat_ring profile must be sine|knife|box|rib (got '{other}')"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PleatRingParams {
    pub r_top: f64,
    pub r_bot: f64,
    pub height: f64,
    pub pleat_count: usize,
    pub pleat_depth: f64,
    pub thickness: f64,
    pub ry_ratio: f64,
    pub top_depth_ratio: f64,
    pub rows: usize,
    pub segs_per_pleat: usize,
    pub flare_pow: f64,
    pub profile: PleatProfile,
}

impl Default for PleatRingParams {
    fn default() -> Self {
        Self {
            r_top: 0.10,
            r_bot: 0.16,
            height: 0.14,
            pleat_count: 16,
            pleat_depth: 0.012,
            thickness: 0.005,
            ry_ratio: 1.0,
            top_depth_ratio: 0.25,
            rows: 6,
            segs_per_pleat: 4,
            flare_pow: 1.0,
            profile: PleatProfile::Knife,
        }
    }
}

#[inline]
fn eval_profile(profile: PleatProfile, phase: f64) -> f64 {
    let f = phase.rem_euclid(1.0);
    match profile {
        PleatProfile::Sine => (f * 2.0 * PI).sin(),
        PleatProfile::Knife => {
            if f < 0.78 {
                -1.0 + 2.0 * (f / 0.78)
            } else {
                1.0 - 2.0 * ((f - 0.78) / 0.22)
            }
        }
        PleatProfile::Box => {
            let s = (f * 2.0 * PI).sin();
            (s * 3.0).tanh() / 3.0_f64.tanh()
        }
        PleatProfile::Rib => (f * PI).sin().abs().powf(0.55) * 2.0 - 1.0,
    }
}

pub fn make_pleat_ring(params: &PleatRingParams, op_id: u32) -> Result<PolyMesh, String> {
    if !params.r_top.is_finite() || !params.r_bot.is_finite() || params.r_top <= 1e-5 || params.r_bot <= 1e-5 {
        return Err("[CHECK] pleat_ring requires positive r_top and r_bot".into());
    }
    if !params.height.is_finite() || params.height <= 1e-5 {
        return Err("[CHECK] pleat_ring requires positive height".into());
    }
    if !params.thickness.is_finite() || params.thickness <= 1e-5 {
        return Err("[CHECK] pleat_ring requires positive thickness".into());
    }
    if !params.pleat_depth.is_finite() {
        return Err("[CHECK] pleat_ring pleat_depth must be finite".into());
    }
    if !params.ry_ratio.is_finite() || params.ry_ratio <= 0.05 {
        return Err("[CHECK] pleat_ring ry_ratio must be > 0.05".into());
    }
    let count = params.pleat_count.clamp(1, 128);
    let spp = params.segs_per_pleat.clamp(2, 12);
    let segs = (count * spp).clamp(8, 384);
    let rows = params.rows.clamp(2, 32);
    let ry_ratio = params.ry_ratio.clamp(0.1, 4.0);
    let top_ratio = params.top_depth_ratio.clamp(0.0, 2.0);
    let flare_pow = params.flare_pow.clamp(0.25, 4.0);
    let thick = params.thickness.clamp(1e-4, 0.25);

    let mut mesh = PolyMesh::new();
    mesh.smooth_angle_deg = Some(match params.profile {
        PleatProfile::Knife => 38.0,
        _ => 70.0,
    });

    let mut outer: Vec<Vec<usize>> = Vec::with_capacity(rows);
    let mut inner: Vec<Vec<usize>> = Vec::with_capacity(rows);

    for r in 0..rows {
        let v = (r as f64) / ((rows - 1) as f64);
        let z = v * params.height;
        let flare = (1.0 - v).powf(flare_pow);
        let base_r = params.r_top + (params.r_bot - params.r_top) * flare;
        let amp = params.pleat_depth * (top_ratio + (1.0 - top_ratio) * (1.0 - v));
        let mut o_row = Vec::with_capacity(segs);
        let mut i_row = Vec::with_capacity(segs);
        for c in 0..segs {
            let u = (c as f64) / (segs as f64);
            let ang = u * 2.0 * PI;
            let wave = eval_profile(params.profile, u * count as f64);
            let rad_out = (base_r + wave * amp).max(thick * 1.5);
            let rad_in = (rad_out - thick).max(thick * 0.5);
            let ca = ang.cos();
            let sa = ang.sin();
            o_row.push(mesh.add_vert(Vec3::new(rad_out * ca, rad_out * ry_ratio * sa, z)));
            i_row.push(mesh.add_vert(Vec3::new(rad_in * ca, rad_in * ry_ratio * sa, z)));
        }
        outer.push(o_row);
        inner.push(i_row);
    }

    for r in 0..(rows - 1) {
        let v0 = (r as f32) / ((rows - 1) as f32);
        let v1 = ((r + 1) as f32) / ((rows - 1) as f32);
        for c in 0..segs {
            let nc = (c + 1) % segs;
            let u0 = (c as f32) / (segs as f32);
            let u1 = ((c + 1) as f32) / (segs as f32);
            let fi_o = mesh.add_face(
                smallvec![outer[r][c], outer[r][nc], outer[r + 1][nc], outer[r + 1][c]],
                op_id,
                Some("pleat_ring_outer"),
            );
            mesh.faces[fi_o].uvs = vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
            let fi_i = mesh.add_face(
                smallvec![inner[r][nc], inner[r][c], inner[r + 1][c], inner[r + 1][nc]],
                op_id,
                Some("pleat_ring_inner"),
            );
            mesh.faces[fi_i].uvs = vec![[u1, v0], [u0, v0], [u0, v1], [u1, v1]];
        }
    }

    let top = rows - 1;
    for c in 0..segs {
        let nc = (c + 1) % segs;
        let fi_t = mesh.add_face(
            smallvec![outer[top][c], outer[top][nc], inner[top][nc], inner[top][c]],
            op_id,
            Some("pleat_ring_rim"),
        );
        mesh.faces[fi_t].uvs = vec![[0.01, 0.99], [0.02, 0.99], [0.02, 0.98], [0.01, 0.98]];
        mesh.set_edge_crease(outer[top][c], outer[top][nc], 0.75);
        mesh.set_edge_crease(inner[top][c], inner[top][nc], 0.75);

        let fi_b = mesh.add_face(
            smallvec![inner[0][c], inner[0][nc], outer[0][nc], outer[0][c]],
            op_id,
            Some("pleat_ring_rim"),
        );
        mesh.faces[fi_b].uvs = vec![[0.01, 0.01], [0.02, 0.01], [0.02, 0.02], [0.01, 0.02]];
        mesh.set_edge_crease(outer[0][c], outer[0][nc], 0.85);
        mesh.set_edge_crease(inner[0][c], inner[0][nc], 0.85);
    }

    mesh.ensure_outward_winding();
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;

    #[test]
    fn pleat_ring_profiles_are_watertight_with_uvs() {
        for profile in [
            PleatProfile::Sine,
            PleatProfile::Knife,
            PleatProfile::Box,
            PleatProfile::Rib,
        ] {
            let p = PleatRingParams {
                profile,
                pleat_count: 12,
                ..Default::default()
            };
            let m = make_pleat_ring(&p, 1).expect("build pleat_ring");
            let inv = MeshInvariants::compute(&m);
            assert!(inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0, "{profile:?}: {inv:?}");
            assert!(m.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
        }
    }
}
