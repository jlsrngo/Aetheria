//! Blender BMesh `bisect_plane` (with `clear_inner`, `clear_outer`, `use_fill`) and
//! `mirror_mesh_ex` (`use_clip`, `merge_threshold`, `union_with_orig`) (audit A28).

use super::*;

/// Bisects `mesh` with the plane `(plane_co, plane_no)` (`bmesh.ops.bisect_plane`),
/// returning `(result_mesh, cut_edges)`.
///
/// - `clear_inner`: drops geometry strictly on the negative normal side (`(p - plane_co)·n < -dist`).
/// - `clear_outer`: drops geometry strictly on the positive normal side (`(p - plane_co)·n > dist`).
/// - `use_fill`: caps open loops along the bisect plane when either side is cleared.
pub fn bisect_plane_ex(
    mesh: &PolyMesh,
    plane_co: Vec3,
    plane_no: Vec3,
    dist: f64,
    clear_inner: bool,
    clear_outer: bool,
    use_fill: bool,
    op_id: u32,
) -> Result<(PolyMesh, Vec<(usize, usize)>), String> {
    if !plane_co.is_finite() || !plane_no.is_finite() || plane_no.len_sq() <= 1e-24 || !dist.is_finite() {
        return Err("[CHECK] bisect_plane plane_co/plane_no/dist must be finite with non-zero normal".into());
    }
    let n = plane_no.normalized();
    let eps = dist.abs().max(1e-7);
    let sd = |p: Vec3| -> f64 { (p - plane_co).dot(n) };

    let mut out = mesh.clone();
    let layer_names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
    let color_names: Vec<String> = mesh.color_layers.keys().cloned().collect();
    let vn_ok = out.vertex_normals.len() == out.verts.len();
    let mask_ok = out.sculpt_mask.len() == out.verts.len();

    let mut edge_cut_vert: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut cut_verts: BTreeSet<usize> = BTreeSet::new();
    for (vi, &p) in mesh.verts.iter().enumerate() {
        if sd(p).abs() <= eps {
            cut_verts.insert(vi);
        }
    }

    // Clip every face polygon against the cutting plane into pos/neg sides.
    let mut split_faces: Vec<Face> = Vec::new();
    let mut split_layers: BTreeMap<String, Vec<Vec<[f32; 2]>>> = layer_names
        .iter()
        .map(|k| (k.clone(), Vec::new()))
        .collect();
    let mut split_color_layers: BTreeMap<String, Vec<Vec<[f32; 4]>>> = color_names
        .iter()
        .map(|k| (k.clone(), Vec::new()))
        .collect();
    let mut split_sharp_faces: BTreeSet<usize> = BTreeSet::new();

    for (fi, f) in mesh.faces.iter().enumerate() {
        let m = f.verts.len();
        if m < 3 {
            continue;
        }
        let d: Vec<f64> = f.verts.iter().map(|&vi| sd(out.verts[vi])).collect();
        let any_pos = d.iter().any(|&v| v > eps);
        let any_neg = d.iter().any(|&v| v < -eps);
        if !any_pos || !any_neg {
            let keep = if any_neg {
                !clear_inner
            } else if any_pos {
                !clear_outer
            } else {
                true
            };
            if keep {
                let nfi = split_faces.len();
                split_faces.push(f.clone());
                if mesh.sharp_faces.contains(&fi) {
                    split_sharp_faces.insert(nfi);
                }
                for lname in &layer_names {
                    let row = mesh
                        .uv_layers
                        .get(lname)
                        .and_then(|l| l.get(fi))
                        .cloned()
                        .unwrap_or_default();
                    split_layers.get_mut(lname).expect("seeded").push(row);
                }
                for cname in &color_names {
                    let row = mesh
                        .color_layers
                        .get(cname)
                        .and_then(|l| l.get(fi))
                        .cloned()
                        .unwrap_or_default();
                    split_color_layers.get_mut(cname).expect("seeded").push(row);
                }
            }
            continue;
        }

        // Crossings divide polygon corners into positive side and negative side.
        #[derive(Clone)]
        struct ClipPt {
            vi: usize,
            uv: Option<[f32; 2]>,
            col: Option<[f32; 4]>,
            cn: Option<Vec3>,
            layers: Vec<[f32; 2]>,
            color_layers: Vec<[f32; 4]>,
        }
        let corner_of = |ci: usize| -> ClipPt {
            ClipPt {
                vi: f.verts[ci],
                uv: (f.uvs.len() == m).then(|| f.uvs[ci]),
                col: (f.colors.len() == m).then(|| f.colors[ci]),
                cn: (f.corner_normals.len() == m).then(|| f.corner_normals[ci]),
                layers: layer_names
                    .iter()
                    .filter_map(|ln| {
                        mesh.uv_layers
                            .get(ln)
                            .and_then(|l| l.get(fi))
                            .filter(|r| r.len() == m)
                            .map(|r| r[ci])
                    })
                    .collect(),
                color_layers: color_names
                    .iter()
                    .filter_map(|cn| {
                        mesh.color_layers
                            .get(cn)
                            .and_then(|l| l.get(fi))
                            .filter(|r| r.len() == m)
                            .map(|r| r[ci])
                    })
                    .collect(),
            }
        };
        let mut pos_pts: Vec<ClipPt> = Vec::new();
        let mut neg_pts: Vec<ClipPt> = Vec::new();
        for i in 0..m {
            let j = (i + 1) % m;
            let ci = corner_of(i);
            let cj = corner_of(j);
            let di = d[i];
            let dj = d[j];
            if di >= -eps {
                pos_pts.push(ci.clone());
            }
            if di <= eps {
                neg_pts.push(ci.clone());
            }
            if (di > eps && dj < -eps) || (di < -eps && dj > eps) {
                let t = (di / (di - dj)).clamp(0.0, 1.0);
                let key = edge_key(ci.vi, cj.vi);
                let cut_v = *edge_cut_vert.entry(key).or_insert_with(|| {
                    let pa = out.verts[ci.vi];
                    let pb = out.verts[cj.vi];
                    let id = out.add_vert(pa + (pb - pa) * t);
                    if vn_ok {
                        let vn = out.vertex_normals[ci.vi] * (1.0 - t) + out.vertex_normals[cj.vi] * t;
                        out.vertex_normals.push(if vn.len_sq() > 1e-24 { vn.normalized() } else { n });
                    }
                    if mask_ok {
                        out.sculpt_mask.push(
                            out.sculpt_mask[ci.vi] * (1.0 - t as f32)
                                + out.sculpt_mask[cj.vi] * (t as f32),
                        );
                    }
                    cut_verts.insert(id);
                    id
                });
                let t32 = t as f32;
                let cp = ClipPt {
                    vi: cut_v,
                    uv: match (ci.uv, cj.uv) {
                        (Some(a), Some(b)) => Some([a[0] + (b[0] - a[0]) * t32, a[1] + (b[1] - a[1]) * t32]),
                        _ => None,
                    },
                    col: match (ci.col, cj.col) {
                        (Some(a), Some(b)) => Some([
                            a[0] + (b[0] - a[0]) * t32,
                            a[1] + (b[1] - a[1]) * t32,
                            a[2] + (b[2] - a[2]) * t32,
                            a[3] + (b[3] - a[3]) * t32,
                        ]),
                        _ => None,
                    },
                    cn: match (ci.cn, cj.cn) {
                        (Some(a), Some(b)) => Some((a * (1.0 - t) + b * t).normalized()),
                        _ => None,
                    },
                    layers: ci
                        .layers
                        .iter()
                        .zip(cj.layers.iter())
                        .map(|(a, b)| [a[0] + (b[0] - a[0]) * t32, a[1] + (b[1] - a[1]) * t32])
                        .collect(),
                    color_layers: ci
                        .color_layers
                        .iter()
                        .zip(cj.color_layers.iter())
                        .map(|(a, b)| [
                            a[0] + (b[0] - a[0]) * t32,
                            a[1] + (b[1] - a[1]) * t32,
                            a[2] + (b[2] - a[2]) * t32,
                            a[3] + (b[3] - a[3]) * t32,
                        ])
                        .collect(),
                };
                pos_pts.push(cp.clone());
                neg_pts.push(cp);
            }
        }
        let mut emit_side = |pts: Vec<ClipPt>| {
            let mut dedup: Vec<ClipPt> = Vec::new();
            for p in pts {
                if dedup.last().is_none_or(|prev| prev.vi != p.vi) {
                    dedup.push(p);
                }
            }
            if dedup.len() > 1 && dedup.first().map(|p| p.vi) == dedup.last().map(|p| p.vi) {
                dedup.pop();
            }
            if dedup.len() < 3 {
                return;
            }
            let nfi = split_faces.len();
            let mut nf = Face::new(dedup.iter().map(|p| p.vi).collect::<Vec<_>>(), f.lineage, op_id);
            nf.mat_id = f.mat_id;
            nf.face_set = f.face_set;
            nf.tags = f.tags.clone();
            if dedup.iter().all(|p| p.uv.is_some()) {
                nf.uvs = dedup.iter().map(|p| p.uv.unwrap()).collect();
            }
            if dedup.iter().all(|p| p.col.is_some()) {
                nf.colors = dedup.iter().map(|p| p.col.unwrap()).collect();
            }
            if dedup.iter().all(|p| p.cn.is_some()) {
                nf.corner_normals = dedup.iter().map(|p| p.cn.unwrap()).collect();
            }
            split_faces.push(nf);
            if mesh.sharp_faces.contains(&fi) {
                split_sharp_faces.insert(nfi);
            }
            for (li, lname) in layer_names.iter().enumerate() {
                let row = if dedup.iter().all(|p| li < p.layers.len()) {
                    dedup.iter().map(|p| p.layers[li]).collect()
                } else {
                    Vec::new()
                };
                split_layers.get_mut(lname).expect("seeded").push(row);
            }
            for (ci, cname) in color_names.iter().enumerate() {
                let row = if dedup.iter().all(|p| ci < p.color_layers.len()) {
                    dedup.iter().map(|p| p.color_layers[ci]).collect()
                } else {
                    Vec::new()
                };
                split_color_layers.get_mut(cname).expect("seeded").push(row);
            }
        };
        if !clear_outer {
            emit_side(pos_pts);
        }
        if !clear_inner {
            emit_side(neg_pts);
        }
    }

    out.faces = split_faces;
    out.uv_layers = split_layers;
    out.color_layers = split_color_layers;
    out.sharp_faces = split_sharp_faces;

    if use_fill && (clear_inner != clear_outer) {
        out = crate::core::model::ops::fill_ops::holes_fill_selected(
            &out,
            &EdgeSelector::All,
            0,
            op_id,
        )?;
        out.ensure_outward_winding();
    }
    out.compact_unused_verts();

    // Collect edges lying directly on the bisect plane.
    let mut cut_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for f in &out.faces {
        let m = f.verts.len();
        for i in 0..m {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % m];
            if sd(out.verts[a]).abs() <= eps * 10.0 && sd(out.verts[b]).abs() <= eps * 10.0 {
                cut_edges.insert(edge_key(a, b));
            }
        }
    }
    Ok((out, cut_edges.into_iter().collect()))
}

/// Mirror modifier semantics (`bmesh` / `MOD_mirror.cc`, audit A28):
/// clips crossing faces at the symmetry plane when `use_clip` is true, mirrors geometry across
/// `axis` (`'x'|'y'|'z'`), merges seam vertices within `merge_threshold`, or booleans with `union_with_orig`.
pub fn mirror_mesh_ex(
    mesh: &PolyMesh,
    axis: char,
    use_clip: bool,
    merge_threshold: f64,
    union_with_orig: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !merge_threshold.is_finite() || merge_threshold < 0.0 {
        return Err("[CHECK] mirror_mesh_ex merge_threshold must be finite and >= 0".into());
    }
    let ax = match axis.to_ascii_lowercase() {
        'x' => Vec3::X,
        'y' => Vec3::Y,
        'z' => Vec3::Z,
        _ => return Err(format!("[CHECK] invalid mirror axis '{axis}' (use x, y, z)")),
    };
    let mut half = if use_clip {
        bisect_plane_ex(mesh, Vec3::ZERO, ax, merge_threshold.max(1e-7), true, false, false, op_id)?
            .0
    } else {
        mesh.clone()
    };
    let mut mirrored = crate::core::model::ops::mirror_mesh(&half, axis, false, op_id)?;
    if union_with_orig {
        return boolean_op(&half, &mirrored, BoolOp::Union, Some("mirror"), op_id);
    }
    half.append_mesh(&mirrored);
    if merge_threshold > 0.0 {
        half.weld_and_clean(merge_threshold);
    }
    let _ = &mut mirrored;
    Ok(half)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;

    #[test]
    fn bisect_plane_and_mirror_ex_clip_merge_watertight() {
        let cube = make_box(2.0, 2.0, 2.0, 1);
        let (cut, edges) = bisect_plane_ex(
            &cube,
            Vec3::ZERO,
            Vec3::Z,
            1e-6,
            false,
            false,
            false,
            2,
        )
        .unwrap();
        assert_eq!(edges.len(), 4, "4 bisect cut edges around z=0 equator");
        assert!(cut.faces.len() >= 10);

        let (half_cap, _) = bisect_plane_ex(
            &cube,
            Vec3::ZERO,
            Vec3::X,
            1e-6,
            true,
            false,
            true,
            3,
        )
        .unwrap();
        let inv = crate::invariants::MeshInvariants::compute(&half_cap);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");

        let mir = mirror_mesh_ex(&cube, 'x', true, 1e-4, false, 4).unwrap();
        let minv = crate::invariants::MeshInvariants::compute(&mir);
        assert!(minv.watertight && minv.non_manifold_edges == 0, "{minv:?}");
    }
}
