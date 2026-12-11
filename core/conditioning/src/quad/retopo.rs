//! Retopo alignment (edge flips + tangential relaxation) and all-quads subdivision.
use crate::bvh::TriBvh;
use crate::math::{Vec2, Vec3};
use crate::mesh::Mesh;
use crate::parallel::fx_map;

use super::field::{edge_key_u64, is_uv_seam_edge};
use super::matching::{count_polygon_non_manifold, find_directed_edge, find_exact_directed_edge};
use super::types::{QuadFace, QuadReport};

/// Align interior triangle edges with the 4-RoSy cross-field via fold-guarded edge flips and
/// BVH-projected tangential vertex relaxation (preserves creases, boundaries, UVs, materials, parts).
pub(crate) fn retopo_align_triangles(
    mesh: &mut Mesh,
    ref_bvh: &TriBvh,
    cross_field: &[(Vec3, Vec3)],
    crease_deg: f64,
    preserve_uvs: bool,
    forbidden: Option<&std::collections::BTreeSet<(usize, usize)>>,
) {
    let nv = mesh.verts.len();
    let nf = mesh.tris.len();
    if nv < 4 || nf < 2 {
        return;
    }
    let has_uvs = preserve_uvs && mesh.has_uvs();
    let has_mats = mesh.has_materials();
    let has_parts = mesh.has_parts();
    let cos_crease = crease_deg.clamp(5.0, 89.0).to_radians().cos();

    // Measure how diagonal an edge is relative to the 4-RoSy cross-field:
    // 0.0 = perfectly aligned to 0°/90° cross axes, 1.0 = 45° diagonal (ideal quad diagonal!).
    let edge_diag_score = |verts: &[Vec3], u: usize, v: usize| -> f64 {
        let e = verts[v] - verts[u];
        let l = e.len();
        if l < 1e-12 {
            return 0.0;
        }
        let d = e / l;
        let (fu0, fv0) = cross_field[u];
        let (fu1, fv1) = cross_field[v];
        let a0 = d.dot(fu0).abs().max(d.dot(fv0).abs());
        let a1 = d.dot(fu1).abs().max(d.dot(fv1).abs());
        let align = 0.5 * (a0 + a1);
        ((1.0 - align) / (1.0 - std::f64::consts::FRAC_1_SQRT_2)).clamp(0.0, 1.0)
    };

    for _pass in 0..3 {
        // 1) Collect interior manifold edges + vertex valences
        let mut val = vec![0i32; nv];
        let mut edge_map = fx_map::<u64, (usize, usize)>(nf * 3);
        let mut edge_cnt = fx_map::<u64, u32>(nf * 3);
        for (ti, &t) in mesh.tris.iter().enumerate() {
            for k in 0..3 {
                let u = t[k];
                let v = t[(k + 1) % 3];
                let key = edge_key_u64(u, v);
                let c = edge_cnt.entry(key).or_insert(0);
                *c += 1;
                if *c == 1 {
                    val[u] += 1;
                    val[v] += 1;
                    edge_map.insert(key, (ti, usize::MAX));
                } else if *c == 2 {
                    if let Some(e) = edge_map.get_mut(&key) {
                        e.1 = ti;
                    }
                }
            }
        }

        // Identify locked vertices (boundaries, creases, seams) for tangential relaxation
        let mut locked_v = vec![false; nv];
        let mut cand_flips: Vec<(usize, usize, usize, usize)> = Vec::new();
        for (&key, &(t0, t1)) in &edge_map {
            let u = (key >> 32) as usize;
            let v = (key & 0xFFFF_FFFF) as usize;
            if edge_cnt.get(&key).copied().unwrap_or(0) != 2 || t1 == usize::MAX || t0 == t1 {
                locked_v[u] = true;
                locked_v[v] = true;
                continue;
            }
            // Landmark constraint edges (kernel parity §6): never flipped
            // away and locked against tangential relaxation.
            if forbidden.is_some_and(|f| f.contains(&(u.min(v), u.max(v)))) {
                locked_v[u] = true;
                locked_v[v] = true;
                continue;
            }
            if (has_mats && mesh.tri_mat[t0] != mesh.tri_mat[t1])
                || (has_parts && mesh.tri_part[t0] != mesh.tri_part[t1])
                || (has_uvs && is_uv_seam_edge(mesh, t0, t1, u, v))
            {
                locked_v[u] = true;
                locked_v[v] = true;
                continue;
            }
            let n0 = tri_unit_normal(&mesh.verts, mesh.tris[t0]);
            let n1 = tri_unit_normal(&mesh.verts, mesh.tris[t1]);
            if n0.dot(n1) < cos_crease {
                locked_v[u] = true;
                locked_v[v] = true;
                continue;
            }
            cand_flips.push((t0, t1, u, v));
        }

        // 2) Fold-guarded field-aligned & valence-improving edge flips
        let mut tri_touched = vec![false; nf];
        for (t0, t1, u, v) in cand_flips {
            if tri_touched[t0] || tri_touched[t1] {
                continue;
            }
            let tri0 = mesh.tris[t0];
            let tri1 = mesh.tris[t1];
            let Some((ka, kb, kc)) = find_directed_edge(tri0, u, v) else {
                continue;
            };
            let a = tri0[ka];
            let b = tri0[kb];
            let c = tri0[kc];
            let Some((kb1, ka1, kd)) = find_exact_directed_edge(tri1, b, a) else {
                continue;
            };
            let d = tri1[kd];
            if c == d || edge_cnt.contains_key(&edge_key_u64(c, d)) {
                continue;
            }

            // Old vs new triangles: old = (a,b,c) + (b,a,d), new = (c,a,d) + (d,b,c)
            let n_old0 = (mesh.verts[b] - mesh.verts[a]).cross(mesh.verts[c] - mesh.verts[a]);
            let n_old1 = (mesh.verts[a] - mesh.verts[b]).cross(mesh.verts[d] - mesh.verts[b]);
            let n_avg = n_old0 + n_old1;
            let n_avg_l = n_avg.len();
            if n_avg_l < 1e-12 {
                continue;
            }
            let n_ref = n_avg / n_avg_l;

            let n_new0 = (mesh.verts[a] - mesh.verts[c]).cross(mesh.verts[d] - mesh.verts[c]);
            let n_new1 = (mesh.verts[b] - mesh.verts[d]).cross(mesh.verts[c] - mesh.verts[d]);
            let l_new0 = n_new0.len();
            let l_new1 = n_new1.len();
            if l_new0 < 1e-12 || l_new1 < 1e-12 {
                continue;
            }
            let un0 = n_new0 / l_new0;
            let un1 = n_new1 / l_new1;
            if un0.dot(n_ref) < 0.70 || un1.dot(n_ref) < 0.70 || un0.dot(un1) < cos_crease {
                continue;
            }

            // Combined score: prefer flipping when the new diagonal (c, d) is MORE diagonal to the
            // cross-field (so surrounding edges stay 0°/90°!) or improves valence regularity!
            let val_old = (val[a] - 6).pow(2)
                + (val[b] - 6).pow(2)
                + (val[c] - 6).pow(2)
                + (val[d] - 6).pow(2);
            let val_new = (val[a] - 7).pow(2)
                + (val[b] - 7).pow(2)
                + (val[c] - 5).pow(2)
                + (val[d] - 5).pow(2);
            let diag_old = edge_diag_score(&mesh.verts, a, b);
            let diag_new = edge_diag_score(&mesh.verts, c, d);

            let gain = (diag_new - diag_old) * 2.0 + (val_old - val_new) as f64 * 0.25;
            if gain > 0.12 {
                let uv_a = if has_uvs {
                    mesh.uvs[t0][ka]
                } else {
                    Vec2::ZERO
                };
                let uv_b = if has_uvs {
                    mesh.uvs[t0][kb]
                } else {
                    Vec2::ZERO
                };
                let uv_c = if has_uvs {
                    mesh.uvs[t0][kc]
                } else {
                    Vec2::ZERO
                };
                let uv_d = if has_uvs {
                    mesh.uvs[t1][kd]
                } else {
                    Vec2::ZERO
                };
                let _ = (ka1, kb1);

                mesh.tris[t0] = [c, a, d];
                mesh.tris[t1] = [d, b, c];
                if has_uvs {
                    mesh.uvs[t0] = [uv_c, uv_a, uv_d];
                    mesh.uvs[t1] = [uv_d, uv_b, uv_c];
                }
                val[a] -= 1;
                val[b] -= 1;
                val[c] += 1;
                val[d] += 1;
                edge_cnt.insert(edge_key_u64(c, d), 2);
                tri_touched[t0] = true;
                tri_touched[t1] = true;
            }
        }

        // 3) Tangential vertex relaxation + exact BVH re-projection on unconstrained interior vertices
        let mut nbr_sum = vec![Vec3::ZERO; nv];
        let mut nbr_cnt = vec![0u32; nv];
        let mut v_tris: Vec<Vec<usize>> = vec![Vec::new(); nv];
        for (ti, &t) in mesh.tris.iter().enumerate() {
            for k in 0..3 {
                let u = t[k];
                let v = t[(k + 1) % 3];
                nbr_sum[u] = nbr_sum[u] + mesh.verts[v];
                nbr_cnt[u] += 1;
                v_tris[u].push(ti);
            }
        }
        let old_verts = mesh.verts.clone();
        for vi in 0..nv {
            if locked_v[vi] || nbr_cnt[vi] < 3 {
                continue;
            }
            let avg = nbr_sum[vi] / (nbr_cnt[vi] as f64);
            let target = old_verts[vi] + (avg - old_verts[vi]) * 0.25;
            let cand = ref_bvh
                .closest_point(target)
                .map(|(q, _, _, _)| q)
                .unwrap_or(target);
            // Foldover guard against incident triangles
            let mut ok = true;
            for &ti in &v_tris[vi] {
                let t = mesh.tris[ti];
                let n_old = (mesh.verts[t[1]] - mesh.verts[t[0]])
                    .cross(mesh.verts[t[2]] - mesh.verts[t[0]]);
                let lo = n_old.len();
                let p0 = if t[0] == vi { cand } else { mesh.verts[t[0]] };
                let p1 = if t[1] == vi { cand } else { mesh.verts[t[1]] };
                let p2 = if t[2] == vi { cand } else { mesh.verts[t[2]] };
                let n_new = (p1 - p0).cross(p2 - p0);
                let ln = n_new.len();
                if ln < 1e-12 || n_new.dot(n_old) <= 0.45 * lo * ln {
                    ok = false;
                    break;
                }
            }
            if ok {
                mesh.verts[vi] = cand;
            }
        }
    }
}

#[inline]
pub(crate) fn tri_unit_normal(verts: &[Vec3], t: [usize; 3]) -> Vec3 {
    let n = (verts[t[1]] - verts[t[0]]).cross(verts[t[2]] - verts[t[0]]);
    let l = n.len();
    if l > 1e-14 {
        n / l
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    }
}

/// Surface-projected midpoint quad subdivision: splits every quad into 4 quads and every residual
/// triangle into 3 quads, producing a strictly manifold `100%` all-quad mesh while keeping
/// `mesh.tris` populated with the 2 diagonal triangles per quad for glTF/BVH/physics parity.
pub(crate) fn subdivide_to_all_quads(
    mesh: &mut Mesh,
    ref_bvh: &TriBvh,
    qr: &QuadReport,
) -> QuadReport {
    let has_uvs = mesh.has_uvs();
    let has_colors = mesh.has_colors();
    let has_mats = mesh.has_materials();
    let has_parts = mesh.has_parts();

    let mut new_verts = mesh.verts.clone();
    let mut new_colors = mesh.colors.clone();
    let mut edge_mid = fx_map::<u64, usize>(mesh.tris.len() * 2);

    let mut get_edge_mid =
        |u: usize, v: usize, verts: &mut Vec<Vec3>, colors: &mut Vec<[f32; 4]>| -> usize {
            let key = edge_key_u64(u, v);
            if let Some(&idx) = edge_mid.get(&key) {
                return idx;
            }
            let mid_raw = (verts[u] + verts[v]) * 0.5;
            let mid_p = ref_bvh
                .closest_point(mid_raw)
                .map(|(q, _, _, _)| mid_raw + (q - mid_raw) * 0.5)
                .unwrap_or(mid_raw);
            let idx = verts.len();
            verts.push(mid_p);
            if has_colors {
                let c0 = colors[u];
                let c1 = colors[v];
                colors.push([
                    0.5 * (c0[0] + c1[0]),
                    0.5 * (c0[1] + c1[1]),
                    0.5 * (c0[2] + c1[2]),
                    0.5 * (c0[3] + c1[3]),
                ]);
            }
            edge_mid.insert(key, idx);
            idx
        };

    let mut out_tris: Vec<[usize; 3]> =
        Vec::with_capacity(qr.quads.len() * 8 + qr.residual_tris.len() * 6);
    let mut out_uvs: Vec<[Vec2; 3]> = if has_uvs {
        Vec::with_capacity(out_tris.capacity())
    } else {
        Vec::new()
    };
    let mut out_mats: Vec<u16> = if has_mats {
        Vec::with_capacity(out_tris.capacity())
    } else {
        Vec::new()
    };
    let mut out_parts: Vec<u16> = if has_parts {
        Vec::with_capacity(out_tris.capacity())
    } else {
        Vec::new()
    };
    let mut out_quads: Vec<QuadFace> =
        Vec::with_capacity(qr.quads.len() * 4 + qr.residual_tris.len() * 3);

    let mut emit_quad = |qv: [usize; 4], quv: [Vec2; 4], mat: Option<u16>, part: Option<u16>| {
        let t0_idx = out_tris.len();
        let t1_idx = t0_idx + 1;
        out_tris.push([qv[0], qv[1], qv[2]]);
        out_tris.push([qv[0], qv[2], qv[3]]);
        if has_uvs {
            out_uvs.push([quv[0], quv[1], quv[2]]);
            out_uvs.push([quv[0], quv[2], quv[3]]);
        }
        if has_mats {
            let m = mat.unwrap_or(0);
            out_mats.push(m);
            out_mats.push(m);
        }
        if has_parts {
            let p = part.unwrap_or(0);
            out_parts.push(p);
            out_parts.push(p);
        }
        out_quads.push(QuadFace {
            verts: qv,
            src_tris: [t0_idx, t1_idx],
            uv_corners: [(t0_idx, 0), (t0_idx, 1), (t0_idx, 2), (t1_idx, 2)],
            mat,
            part,
        });
    };

    // Split each quad into 4 sub-quads
    for q in &qr.quads {
        let [v0, v1, v2, v3] = q.verts;
        let m01 = get_edge_mid(v0, v1, &mut new_verts, &mut new_colors);
        let m12 = get_edge_mid(v1, v2, &mut new_verts, &mut new_colors);
        let m23 = get_edge_mid(v2, v3, &mut new_verts, &mut new_colors);
        let m30 = get_edge_mid(v3, v0, &mut new_verts, &mut new_colors);
        let c_raw = (new_verts[v0] + new_verts[v1] + new_verts[v2] + new_verts[v3]) * 0.25;
        let c_p = ref_bvh
            .closest_point(c_raw)
            .map(|(pt, _, _, _)| c_raw + (pt - c_raw) * 0.5)
            .unwrap_or(c_raw);
        let vc = new_verts.len();
        new_verts.push(c_p);
        if has_colors {
            let mut col = [0.0f32; 4];
            for &vi in &[v0, v1, v2, v3] {
                for k in 0..4 {
                    col[k] += new_colors[vi][k] * 0.25;
                }
            }
            new_colors.push(col);
        }

        let uvs = if has_uvs {
            [
                mesh.uvs[q.uv_corners[0].0][q.uv_corners[0].1 as usize],
                mesh.uvs[q.uv_corners[1].0][q.uv_corners[1].1 as usize],
                mesh.uvs[q.uv_corners[2].0][q.uv_corners[2].1 as usize],
                mesh.uvs[q.uv_corners[3].0][q.uv_corners[3].1 as usize],
            ]
        } else {
            [Vec2::ZERO; 4]
        };
        let uv_mid = |a: Vec2, b: Vec2| Vec2::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y));
        let u01 = uv_mid(uvs[0], uvs[1]);
        let u12 = uv_mid(uvs[1], uvs[2]);
        let u23 = uv_mid(uvs[2], uvs[3]);
        let u30 = uv_mid(uvs[3], uvs[0]);
        let uc = Vec2::new(
            0.25 * (uvs[0].x + uvs[1].x + uvs[2].x + uvs[3].x),
            0.25 * (uvs[0].y + uvs[1].y + uvs[2].y + uvs[3].y),
        );

        emit_quad([v0, m01, vc, m30], [uvs[0], u01, uc, u30], q.mat, q.part);
        emit_quad([m01, v1, m12, vc], [u01, uvs[1], u12, uc], q.mat, q.part);
        emit_quad([vc, m12, v2, m23], [uc, u12, uvs[2], u23], q.mat, q.part);
        emit_quad([m30, vc, m23, v3], [u30, uc, u23, uvs[3]], q.mat, q.part);
    }

    // Split each residual triangle into 3 sub-quads
    for &ti in &qr.residual_tris {
        let [v0, v1, v2] = mesh.tris[ti];
        let m01 = get_edge_mid(v0, v1, &mut new_verts, &mut new_colors);
        let m12 = get_edge_mid(v1, v2, &mut new_verts, &mut new_colors);
        let m20 = get_edge_mid(v2, v0, &mut new_verts, &mut new_colors);
        let c_raw = (new_verts[v0] + new_verts[v1] + new_verts[v2]) * (1.0 / 3.0);
        let c_p = ref_bvh
            .closest_point(c_raw)
            .map(|(pt, _, _, _)| c_raw + (pt - c_raw) * 0.5)
            .unwrap_or(c_raw);
        let vc = new_verts.len();
        new_verts.push(c_p);
        if has_colors {
            let mut col = [0.0f32; 4];
            for &vi in &[v0, v1, v2] {
                for k in 0..4 {
                    col[k] += new_colors[vi][k] / 3.0;
                }
            }
            new_colors.push(col);
        }
        let uvs = if has_uvs {
            mesh.uvs[ti]
        } else {
            [Vec2::ZERO; 3]
        };
        let uv_mid = |a: Vec2, b: Vec2| Vec2::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y));
        let u01 = uv_mid(uvs[0], uvs[1]);
        let u12 = uv_mid(uvs[1], uvs[2]);
        let u20 = uv_mid(uvs[2], uvs[0]);
        let uc = Vec2::new(
            (uvs[0].x + uvs[1].x + uvs[2].x) / 3.0,
            (uvs[0].y + uvs[1].y + uvs[2].y) / 3.0,
        );
        let mat = if has_mats {
            Some(mesh.tri_mat[ti])
        } else {
            None
        };
        let part = if has_parts {
            Some(mesh.tri_part[ti])
        } else {
            None
        };

        emit_quad([v0, m01, vc, m20], [uvs[0], u01, uc, u20], mat, part);
        emit_quad([m01, v1, m12, vc], [u01, uvs[1], u12, uc], mat, part);
        emit_quad([m20, vc, m12, v2], [u20, uc, u12, uvs[2]], mat, part);
    }

    mesh.verts = new_verts;
    mesh.tris = out_tris;
    if has_uvs {
        mesh.uvs = out_uvs;
    }
    if has_colors {
        mesh.colors = new_colors;
    }
    if has_mats {
        mesh.tri_mat = out_mats;
    }
    if has_parts {
        mesh.tri_part = out_parts;
    }

    // Compute exact quad quality metrics on the 100% all-quad result
    let mut angle_dev_sum = 0.0_f64;
    let mut angle_outliers = 0usize;
    let mut dih_sum = 0.0_f64;
    for q in &out_quads {
        let pts = [
            mesh.verts[q.verts[0]],
            mesh.verts[q.verts[1]],
            mesh.verts[q.verts[2]],
            mesh.verts[q.verts[3]],
        ];
        for k in 0..4 {
            let u = pts[(k + 1) & 3] - pts[k];
            let v = pts[(k + 3) & 3] - pts[k];
            let lu = u.len();
            let lv = v.len();
            if lu > 1e-12 && lv > 1e-12 {
                let ang = (u.dot(v) / (lu * lv)).clamp(-1.0, 1.0).acos().to_degrees();
                angle_dev_sum += (ang - 90.0).abs();
                if ang < 30.0 || ang > 150.0 {
                    angle_outliers += 1;
                }
            }
        }
        let n0 = tri_unit_normal(&mesh.verts, mesh.tris[q.src_tris[0]]);
        let n1 = tri_unit_normal(&mesh.verts, mesh.tris[q.src_tris[1]]);
        dih_sum += n0.dot(n1).clamp(-1.0, 1.0).acos().to_degrees();
    }

    let q_cnt = out_quads.len();
    let nm = count_polygon_non_manifold(&out_quads, &[], &mesh.tris);
    QuadReport {
        quads: out_quads,
        residual_tris: Vec::new(),
        source_tris: mesh.tris.len(),
        quad_tri_ratio: if q_cnt > 0 { 1.0 } else { 0.0 },
        quad_face_ratio: if q_cnt > 0 { 1.0 } else { 0.0 },
        mean_angle_dev_deg: if q_cnt > 0 {
            angle_dev_sum / (4 * q_cnt) as f64
        } else {
            0.0
        },
        angle_outliers_pct: if q_cnt > 0 {
            100.0 * angle_outliers as f64 / (4 * q_cnt) as f64
        } else {
            0.0
        },
        mean_dihedral_deg: if q_cnt > 0 {
            dih_sum / q_cnt as f64
        } else {
            0.0
        },
        non_manifold_edges: nm,
    }
}
