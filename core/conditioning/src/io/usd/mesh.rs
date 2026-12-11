//! Per-part mesh/quad extraction shared by USD exporters.
use crate::io::prelude::*;

pub(super) fn extract_part_mesh_and_quads(
    m: &Mesh,
    qr: &QuadReport,
    part_id: u16,
) -> (Mesh, Option<QuadReport>) {
    let pname = m
        .part_names
        .get(part_id as usize)
        .cloned()
        .unwrap_or_else(|| format!("{}_p{}", m.name, part_id));
    let mut sub = Mesh::new(pname);
    sub.albedo_tex = m.albedo_tex.clone();
    sub.materials = m.materials.clone();
    let keep_uvs = m.has_uvs();
    let keep_colors = m.has_colors();
    let keep_mats = m.has_materials();
    let mut v_remap = vec![usize::MAX; m.verts.len()];
    let mut t_remap = vec![usize::MAX; m.tris.len()];

    for (ti, &t) in m.tris.iter().enumerate() {
        if m.has_parts() && m.tri_part[ti] != part_id {
            continue;
        }
        let mut nt = [0usize; 3];
        for k in 0..3 {
            let vi = t[k];
            if v_remap[vi] == usize::MAX {
                v_remap[vi] = sub.verts.len();
                sub.verts.push(m.verts[vi]);
                if keep_colors {
                    sub.colors.push(m.colors[vi]);
                }
            }
            nt[k] = v_remap[vi];
        }
        t_remap[ti] = sub.tris.len();
        sub.tris.push(nt);
        if keep_uvs {
            sub.uvs.push(m.uvs[ti]);
        }
        if keep_mats {
            sub.tri_mat.push(m.tri_mat[ti]);
        }
    }

    let mut quads = Vec::new();
    for q in &qr.quads {
        if q.part != Some(part_id) {
            continue;
        }
        let nt0 = t_remap[q.src_tris[0]];
        let nt1 = t_remap[q.src_tris[1]];
        if nt0 == usize::MAX || nt1 == usize::MAX {
            continue;
        }
        let nv = [
            v_remap[q.verts[0]],
            v_remap[q.verts[1]],
            v_remap[q.verts[2]],
            v_remap[q.verts[3]],
        ];
        if nv.contains(&usize::MAX) {
            continue;
        }
        let nuv = [
            (t_remap[q.uv_corners[0].0], q.uv_corners[0].1),
            (t_remap[q.uv_corners[1].0], q.uv_corners[1].1),
            (t_remap[q.uv_corners[2].0], q.uv_corners[2].1),
            (t_remap[q.uv_corners[3].0], q.uv_corners[3].1),
        ];
        quads.push(QuadFace {
            verts: nv,
            src_tris: [nt0, nt1],
            uv_corners: nuv,
            mat: q.mat,
            part: None,
        });
    }
    let mut residual_tris = Vec::new();
    for &ti in &qr.residual_tris {
        if ti < t_remap.len() && t_remap[ti] != usize::MAX {
            residual_tris.push(t_remap[ti]);
        }
    }
    let sub_qr = QuadReport {
        source_tris: sub.tris.len(),
        quad_tri_ratio: if sub.tris.is_empty() {
            0.0
        } else {
            (2 * quads.len()) as f64 / sub.tris.len() as f64
        },
        quad_face_ratio: {
            let tf = quads.len() + residual_tris.len();
            if tf == 0 {
                0.0
            } else {
                quads.len() as f64 / tf as f64
            }
        },
        quads,
        residual_tris,
        mean_angle_dev_deg: qr.mean_angle_dev_deg,
        angle_outliers_pct: qr.angle_outliers_pct,
        mean_dihedral_deg: qr.mean_dihedral_deg,
        non_manifold_edges: qr.non_manifold_edges,
    };
    (sub, Some(sub_qr))
}
