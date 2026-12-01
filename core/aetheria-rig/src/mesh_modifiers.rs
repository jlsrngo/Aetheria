//! Tahap 1 (Blender-Lite) — Declarative CPU mesh modifiers (`subsurf`, `solidify`, `cloth_folds`).
//!
//! All modifiers are pure-CPU, deterministic (G1), preserve CCW outward winding,
//! and enforce the per-part vertex budget (`MAX_VERTS_PER_PART = 4,000`, G3).

use crate::mesh::{MeshData, Vertex};
use crate::part_mesh::MAX_VERTS_PER_PART;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::TAU;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ModifierSpec {
    /// Loop triangle subdivision (`level` in `1..=2`) for organic sculpted silhouettes.
    Subsurf { level: u8 },
    /// Extrudes a shell along inverted normals to give cloth/collars 3D thickness (`0.002..=0.05` m).
    Solidify { thickness: f32 },
    /// Organic cloth-fold displacement along normals, tapered at top/bottom seams.
    ClothFolds { amp: f32, freq: f32 },
    /// Clamps vertices smoothly outside a vertical cylinder/torso envelope (`radius + offset`) to avoid inner clipping.
    Shrinkwrap { target_radius: f32, offset: f32 },
    /// Tapers and twists ribbons/hair strands smoothly along UV `v` (`width_taper` 0..0.95, `twist_deg` -180..180).
    CurveRibbon { width_taper: f32, twist_deg: f32 },
}

pub fn validate_modifiers(mods: &[ModifierSpec], ctx: &str) -> Result<(), String> {
    if mods.len() > 4 {
        return Err(format!(
            "[PERIKSA] {}.modifiers maksimal 4 modifier (dapat {})",
            ctx,
            mods.len()
        ));
    }
    for (i, m) in mods.iter().enumerate() {
        match m {
            ModifierSpec::Subsurf { level } => {
                if *level < 1 || *level > 2 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].subsurf.level harus 1..=2 (dapat {})",
                        ctx, i, level
                    ));
                }
            }
            ModifierSpec::Solidify { thickness } => {
                if !thickness.is_finite() || *thickness < 0.002 || *thickness > 0.05 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].solidify.thickness harus [0.002; 0.05] m",
                        ctx, i
                    ));
                }
            }
            ModifierSpec::ClothFolds { amp, freq } => {
                if !amp.is_finite() || *amp < 0.0 || *amp > 0.08 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].cloth_folds.amp harus [0; 0.08] m",
                        ctx, i
                    ));
                }
                if !freq.is_finite() || *freq < 1.0 || *freq > 16.0 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].cloth_folds.freq harus [1; 16]",
                        ctx, i
                    ));
                }
            }
            ModifierSpec::Shrinkwrap { target_radius, offset } => {
                if !target_radius.is_finite() || *target_radius <= 0.01 || *target_radius > 1.5 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].shrinkwrap.target_radius harus (0.01; 1.5]",
                        ctx, i
                    ));
                }
                if !offset.is_finite() || *offset < 0.0 || *offset > 0.25 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].shrinkwrap.offset harus [0; 0.25]",
                        ctx, i
                    ));
                }
            }
            ModifierSpec::CurveRibbon { width_taper, twist_deg } => {
                if !width_taper.is_finite() || *width_taper < 0.0 || *width_taper > 0.95 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].curve_ribbon.width_taper harus [0; 0.95]",
                        ctx, i
                    ));
                }
                if !twist_deg.is_finite() || *twist_deg < -180.0 || *twist_deg > 180.0 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].curve_ribbon.twist_deg harus [-180; 180]",
                        ctx, i
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Applies a validated modifier stack sequentially, enforcing G3 vertex budget after every step.
pub fn apply_modifiers(mesh: &mut MeshData, mods: &[ModifierSpec], part_id: &str) -> Result<(), String> {
    validate_modifiers(mods, part_id)?;
    for m in mods {
        match m {
            ModifierSpec::Subsurf { level } => {
                for _ in 0..*level {
                    *mesh = subdivide_mesh_loop(mesh, part_id)?;
                }
            }
            ModifierSpec::Solidify { thickness } => {
                *mesh = solidify_mesh(mesh, *thickness, part_id)?;
            }
            ModifierSpec::ClothFolds { amp, freq } => {
                apply_cloth_folds(mesh, *amp, *freq);
            }
            ModifierSpec::Shrinkwrap { target_radius, offset } => {
                let min_r = target_radius + offset;
                for v in &mut mesh.vertices {
                    let r_xz = (v.pos[0] * v.pos[0] + v.pos[2] * v.pos[2]).sqrt();
                    if r_xz > 1e-5 && r_xz < min_r {
                        let s = min_r / r_xz;
                        v.pos[0] *= s;
                        v.pos[2] *= s;
                    }
                }
            }
            ModifierSpec::CurveRibbon { width_taper, twist_deg } => {
                for v in &mut mesh.vertices {
                    let u_t = v.uv[1].clamp(0.0, 1.0);
                    let scale_xz = (1.0 - width_taper * u_t).max(0.05);
                    let ang = (twist_deg * u_t).to_radians();
                    let (sa, ca) = ang.sin_cos();
                    let x = v.pos[0] * scale_xz;
                    let z = v.pos[2] * scale_xz;
                    v.pos[0] = x * ca - z * sa;
                    v.pos[2] = x * sa + z * ca;
                }
            }
        }
        if mesh.vertices.len() > MAX_VERTS_PER_PART {
            return Err(format!(
                "[PERIKSA] part '{}': modifier menghasilkan {} vertex (> batas G3 {})",
                part_id,
                mesh.vertices.len(),
                MAX_VERTS_PER_PART
            ));
        }
    }
    recompute_normals(mesh);
    mesh.compute_welded_smooth_normals();
    Ok(())
}

/// Deterministic position-quantized key so UV seam vertices move together smoothly during subdivision.
fn pos_key(p: [f32; 3]) -> (i32, i32, i32) {
    (
        (p[0] * 10_000.0).round() as i32,
        (p[1] * 10_000.0).round() as i32,
        (p[2] * 10_000.0).round() as i32,
    )
}

/// Loop triangle subdivision with position-welded smoothing so UV seams never crack open.
pub fn subdivide_mesh_loop(mesh: &MeshData, part_id: &str) -> Result<MeshData, String> {
    let tri_count = mesh.indices.len() / 3;
    // Quick pre-check before allocation (each tri splits into 4 tris; worst-case verts ~ V + 3*T/2)
    let est_verts = mesh.vertices.len() + (tri_count * 3) / 2;
    if est_verts > MAX_VERTS_PER_PART * 2 {
        return Err(format!(
            "[PERIKSA] part '{}': subsurf estimasi {} vertex terlalu besar (batas G3 {})",
            part_id, est_verts, MAX_VERTS_PER_PART
        ));
    }

    // Map each vertex to a welded spatial ID for topological neighbor smoothing
    let mut key_to_wid: HashMap<(i32, i32, i32), usize> = HashMap::with_capacity(mesh.vertices.len());
    let mut wid_pos: Vec<Vec3> = Vec::new();
    let mut v_to_wid: Vec<usize> = Vec::with_capacity(mesh.vertices.len());
    for v in &mesh.vertices {
        let k = pos_key(v.pos);
        let wid = *key_to_wid.entry(k).or_insert_with(|| {
            let id = wid_pos.len();
            wid_pos.push(Vec3::from_array(v.pos));
            id
        });
        v_to_wid.push(wid);
    }

    // Build welded edge -> opposite welded vertices (for Loop odd-vertex weights) & neighbor lists
    let mut edge_opps: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    let mut neighbors: Vec<Vec<usize>> = vec![Vec::new(); wid_pos.len()];

    for tri in mesh.indices.chunks_exact(3) {
        let w = [
            v_to_wid[tri[0] as usize],
            v_to_wid[tri[1] as usize],
            v_to_wid[tri[2] as usize],
        ];
        for e in 0..3 {
            let a = w[e];
            let b = w[(e + 1) % 3];
            let opp = w[(e + 2) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_opps.entry(key).or_default().push(opp);
            if !neighbors[a].contains(&b) {
                neighbors[a].push(b);
            }
            if !neighbors[b].contains(&a) {
                neighbors[b].push(a);
            }
        }
    }

    // Compute Loop-smoothed positions for even (original) welded vertices
    let mut smoothed_even = Vec::with_capacity(wid_pos.len());
    for (wid, &p) in wid_pos.iter().enumerate() {
        let n = neighbors[wid].len();
        if n < 3 {
            smoothed_even.push(p);
            continue;
        }
        // Check if vertex lies on a boundary edge (only 1 adjacent face)
        let mut boundary_nbs = Vec::new();
        for &nb in &neighbors[wid] {
            let key = if wid < nb { (wid, nb) } else { (nb, wid) };
            if edge_opps.get(&key).is_some_and(|v| v.len() == 1) {
                boundary_nbs.push(nb);
            }
        }
        if boundary_nbs.len() == 2 {
            let new_p = p * 0.75 + (wid_pos[boundary_nbs[0]] + wid_pos[boundary_nbs[1]]) * 0.125;
            smoothed_even.push(new_p);
        } else {
            let nf = n as f32;
            let beta = if n == 3 {
                3.0 / 16.0
            } else {
                (1.0 / nf) * (5.0 / 8.0 - (3.0 / 8.0 + 0.25 * (TAU / nf).cos()).powi(2))
            };
            let mut sum = Vec3::ZERO;
            for &nb in &neighbors[wid] {
                sum += wid_pos[nb];
            }
            smoothed_even.push(p * (1.0 - nf * beta) + sum * beta);
        }
    }

    let mut new_verts: Vec<Vertex> = mesh
        .vertices
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let mut nv = *v;
            nv.pos = smoothed_even[v_to_wid[i]].to_array();
            nv
        })
        .collect();

    // Cache midpoint vertex index per directed/undirected original vertex pair (preserves UV seams!)
    let mut mid_cache: HashMap<(u32, u32), u32> = HashMap::new();
    let mut new_indices: Vec<u32> = Vec::with_capacity(mesh.indices.len() * 4);

    let mut get_mid = |ia: u32, ib: u32, verts: &mut Vec<Vertex>| -> u32 {
        let pair = if ia < ib { (ia, ib) } else { (ib, ia) };
        if let Some(&idx) = mid_cache.get(&pair) {
            return idx;
        }
        let va = mesh.vertices[ia as usize];
        let vb = mesh.vertices[ib as usize];
        let wa = v_to_wid[ia as usize];
        let wb = v_to_wid[ib as usize];
        let wkey = if wa < wb { (wa, wb) } else { (wb, wa) };

        let pos = if let Some(opps) = edge_opps.get(&wkey) {
            if opps.len() == 2 {
                (wid_pos[wa] + wid_pos[wb]) * 0.375
                    + (wid_pos[opps[0]] + wid_pos[opps[1]]) * 0.125
            } else {
                (wid_pos[wa] + wid_pos[wb]) * 0.5
            }
        } else {
            (wid_pos[wa] + wid_pos[wb]) * 0.5
        };

        let uv = (Vec2::from_array(va.uv) + Vec2::from_array(vb.uv)) * 0.5;
        let nrm = (Vec3::from_array(va.normal) + Vec3::from_array(vb.normal)).normalize_or_zero();
        let idx = verts.len() as u32;
        verts.push(Vertex {
            pos: pos.to_array(),
            normal: nrm.to_array(),
            smooth_normal: nrm.to_array(),
            uv: uv.to_array(),
        });
        mid_cache.insert(pair, idx);
        idx
    };

    for tri in mesh.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0], tri[1], tri[2]);
        let ab = get_mid(a, b, &mut new_verts);
        let bc = get_mid(b, c, &mut new_verts);
        let ca = get_mid(c, a, &mut new_verts);
        new_indices.extend_from_slice(&[
            a, ab, ca,
            ab, b, bc,
            ca, bc, c,
            ab, bc, ca,
        ]);
    }

    if new_verts.len() > MAX_VERTS_PER_PART {
        return Err(format!(
            "[PERIKSA] part '{}': subsurf menghasilkan {} vertex (> batas G3 {})",
            part_id,
            new_verts.len(),
            MAX_VERTS_PER_PART
        ));
    }

    let mut out = MeshData {
        vertices: new_verts,
        indices: new_indices,
    };
    recompute_normals(&mut out);
    out.compute_welded_smooth_normals();
    Ok(out)
}

/// Gives thin open shells (cloth, collars, bandanas) watertight 3D thickness along inverted normals.
pub fn solidify_mesh(mesh: &MeshData, thickness: f32, part_id: &str) -> Result<MeshData, String> {
    let orig_v = mesh.vertices.len();
    if orig_v * 2 > MAX_VERTS_PER_PART {
        return Err(format!(
            "[PERIKSA] part '{}': solidify menghasilkan {} vertex (> batas G3 {})",
            part_id,
            orig_v * 2,
            MAX_VERTS_PER_PART
        ));
    }

    let mut vertices = Vec::with_capacity(orig_v * 2);
    vertices.extend_from_slice(&mesh.vertices);
    for v in &mesh.vertices {
        let p = Vec3::from_array(v.pos);
        let n = Vec3::from_array(v.smooth_normal).normalize_or_zero();
        let inner_p = p - n * thickness;
        vertices.push(Vertex {
            pos: inner_p.to_array(),
            normal: (-n).to_array(),
            smooth_normal: (-n).to_array(),
            uv: v.uv,
        });
    }

    let mut indices = Vec::with_capacity(mesh.indices.len() * 2 + orig_v * 3);
    indices.extend_from_slice(&mesh.indices);
    let off = orig_v as u32;
    for tri in mesh.indices.chunks_exact(3) {
        // Flip winding on inner shell so it faces inward/outward properly
        indices.extend_from_slice(&[tri[0] + off, tri[2] + off, tri[1] + off]);
    }

    // Stitch boundary edges (edges belonging to only 1 triangle)
    let mut directed_counts: HashMap<(u32, u32), usize> = HashMap::new();
    for tri in mesh.indices.chunks_exact(3) {
        for e in 0..3 {
            let a = tri[e];
            let b = tri[(e + 1) % 3];
            *directed_counts.entry((a, b)).or_insert(0) += 1;
        }
    }
    for (&(a, b), &cnt) in &directed_counts {
        if cnt == 1 && !directed_counts.contains_key(&(b, a)) {
            let a_in = a + off;
            let b_in = b + off;
            indices.extend_from_slice(&[a, b_in, b, a, a_in, b_in]);
        }
    }

    let mut out = MeshData { vertices, indices };
    recompute_normals(&mut out);
    out.compute_welded_smooth_normals();
    Ok(out)
}

/// Displaces vertices along their normals with deterministic organic cloth folds,
/// tapered smoothly toward `v=0` and `v=1` so top/bottom seams remain clean.
pub fn apply_cloth_folds(mesh: &mut MeshData, amp: f32, freq: f32) {
    if amp <= 1e-6 {
        return;
    }
    for v in &mut mesh.vertices {
        let p = Vec3::from_array(v.pos);
        let n = Vec3::from_array(v.smooth_normal).normalize_or_zero();
        let angle = p.x.atan2(p.z);
        let seam_taper = (v.uv[1] * (1.0 - v.uv[1]) * 4.0).clamp(0.0, 1.0);
        let wave = (angle * freq + p.y * 8.0).sin() * 0.65
            + (angle * (freq * 1.7) - p.y * 13.0).cos() * 0.35;
        let disp = n * (amp * seam_taper * wave);
        v.pos = (p + disp).to_array();
    }
}

pub fn recompute_normals(mesh: &mut MeshData) {
    let mut acc = vec![Vec3::ZERO; mesh.vertices.len()];
    for tri in mesh.indices.chunks_exact(3) {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let p0 = Vec3::from_array(mesh.vertices[i0].pos);
        let p1 = Vec3::from_array(mesh.vertices[i1].pos);
        let p2 = Vec3::from_array(mesh.vertices[i2].pos);
        let fn_ = (p1 - p0).cross(p2 - p0);
        acc[i0] += fn_;
        acc[i1] += fn_;
        acc[i2] += fn_;
    }
    for (v, n) in mesh.vertices.iter_mut().zip(acc.into_iter()) {
        let nn = n.normalize_or_zero();
        if nn.length_squared() > 1e-6 {
            v.normal = nn.to_array();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::part_mesh::build_part_mesh;
    use crate::part_spec::PartSpec;

    fn sample_box_mesh() -> MeshData {
        let spec = PartSpec {
            id: "box_mod_test".into(),
            bone: "Pelvis".into(),
            prim: "box".into(),
            size: Some([0.2, 0.2, 0.2]),
            round: None,
            profile: None,
            path: None,
            radius_profile: None,
            color: "#557788".into(),
            at: [0.0, 0.0, 0.0],
            rot_deg: [0.0, 0.0, 0.0],
            rel: None,
            decal: None,
            mirror_bone: None,
            modifiers: Vec::new(),
            spring: None,
        };
        build_part_mesh(&spec, false).expect("box mesh")
    }

    #[test]
    fn g1_subsurf_and_cloth_folds_are_deterministic_and_smooth() {
        let mut m1 = sample_box_mesh();
        let mut m2 = sample_box_mesh();
        let mods = vec![
            ModifierSpec::Subsurf { level: 2 },
            ModifierSpec::ClothFolds { amp: 0.01, freq: 4.0 },
        ];
        apply_modifiers(&mut m1, &mods, "test").expect("mods 1");
        apply_modifiers(&mut m2, &mods, "test").expect("mods 2");
        assert!(m1.vertices.len() > 24 && m1.vertices.len() <= MAX_VERTS_PER_PART);
        assert_eq!(
            bytemuck::cast_slice::<Vertex, u8>(&m1.vertices),
            bytemuck::cast_slice::<Vertex, u8>(&m2.vertices),
            "G1: subsurf + cloth_folds must be byte-identical"
        );
    }

    #[test]
    fn g2_rejects_out_of_range_modifiers() {
        assert!(validate_modifiers(&[ModifierSpec::Subsurf { level: 3 }], "p")
            .unwrap_err()
            .contains("[PERIKSA]"));
        assert!(validate_modifiers(&[ModifierSpec::Solidify { thickness: 0.5 }], "p")
            .unwrap_err()
            .contains("[PERIKSA]"));
        assert!(validate_modifiers(&[ModifierSpec::ClothFolds { amp: 0.5, freq: 4.0 }], "p")
            .unwrap_err()
            .contains("[PERIKSA]"));
    }

    #[test]
    fn solidify_creates_watertight_double_shell() {
        let mut m = sample_box_mesh();
        let orig = m.vertices.len();
        apply_modifiers(&mut m, &[ModifierSpec::Solidify { thickness: 0.01 }], "p")
            .expect("solidify");
        assert_eq!(m.vertices.len(), orig * 2);
        assert!(m.indices.len() >= 72);
    }
}
