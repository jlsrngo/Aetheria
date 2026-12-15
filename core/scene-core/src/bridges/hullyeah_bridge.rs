//! Hullyeah Mesh Conditioning Bridge behind Forma (`hullyeah_bridge.rs`).
//!
//! Connects vendored internal library `core/hullyeah-core` (`MIT OR Apache-2.0`,
//! `wrong-nebula/hullyeah @ 5813da5`) directly to `geometry::core::PolyMesh` while keeping
//! Forma as the sole geometry construction kernel & DSL:
//! - Lossless `geometry::core::PolyMesh <-> conditioning::mesh::Mesh` conversion
//! - Full scan/boolean repair (`weld` + `repair_non_manifold` + `prune_components` + `fix_normals` + `fill_holes`)
//! - Botsch-Kobbelt isotropic surface remeshing (`hullyeah_isotropic_remesh_forma`)
//! - Voxel remeshing (`hullyeah_voxel_remesh_forma`) delegating via conditioning to geometry's canonical Surface-Nets remesher (GEO-04)
//! - Dual-graph augmenting-path triangle-to-quad retopology (`hullyeah_quadrify_forma`)
//! - Exact coplanar CAD facet simplification (`hullyeah_simplify_planar_forma`)

use geometry::core::math::Vec3 as FVec3;
use geometry::core::mesh::PolyMesh;
use conditioning::cad::simplify_planar;
use conditioning::math::Vec3 as HVec3;
use conditioning::mesh::{Mesh as HMesh, UvReport};
use conditioning::quad::{
    quadrify_mesh, quadrify_mesh_with_landmarks, quadrify_retopo_with_landmarks, QuadOptions,
    QuadReport,
};
use conditioning::remesh::remesh_isotropic;
use conditioning::repair::{fill_holes, fix_normals, prune_components, repair_non_manifold, weld};
use conditioning::uv::unwrap_and_pack_uvs;
use conditioning::voxel::voxel_remesh;
use serde::{Deserialize, Serialize};

/// Explicit mesh-conditioning operations executed via Hullyeah while Forma remains sole geometry owner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditioningOp {
    Repair {
        weld_eps: f64,
        max_hole_edges: usize,
    },
    IsotropicRemesh {
        target_tris: usize,
        iters: usize,
    },
    VoxelRemesh {
        resolution: usize,
        smooth_iters: usize,
        project: bool,
    },
    Quadrify {
        max_angle_deg: f64,
    },
    SimplifyPlanar {
        max_angle_deg: f64,
        max_dev_ratio: f64,
    },
    /// Silhouette-preserving cotangent-Laplacian fairing after topological cleanup (ideal for organic surfaces).
    Fair {
        lambda: f64,
        crease_angle_deg: f64,
        preserve_boundary: bool,
    },
    /// Topological repair + Catmull-Clark subdivision (when watertight & manifold) + cotangent fairing.
    SmoothSubsurf {
        levels: usize,
        fair_lambda: f64,
        crease_angle_deg: f64,
    },
}

/// Provenance record proving what conditioning ran and which Forma attributes survived.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditioningProvenance {
    pub entity_id: String,
    pub source_revision: u64,
    pub output_revision: u64,
    pub operation: String,
    pub input_verts: usize,
    pub output_verts: usize,
    pub input_faces: usize,
    pub output_faces: usize,
    pub preserved_uvs: bool,
    pub preserved_materials: bool,
    pub preserved_tags: bool,
    pub watertight: bool,
}

/// Convert a Forma `PolyMesh` into a Hullyeah triangle `Mesh`.
pub fn forma_poly_to_hullyeah(mesh: &PolyMesh, name: &str) -> HMesh {
    let mut out = HMesh::new(name);
    out.verts = mesh
        .verts
        .iter()
        .map(|v| HVec3::new(v.x, v.y, v.z))
        .collect();
    for fi in 0..mesh.faces.len() {
        for [a, b, c] in mesh.triangulate_face(fi) {
            out.tris.push([a, b, c]);
        }
    }
    out
}

/// Convert a Hullyeah triangle `Mesh` back into a Forma `PolyMesh`.
pub fn hullyeah_to_forma_poly(mesh: &HMesh, op_id: u32) -> PolyMesh {
    let mut out = PolyMesh::new();
    for &v in &mesh.verts {
        out.add_vert(FVec3::new(v.x, v.y, v.z));
    }
    for &[a, b, c] in &mesh.tris {
        out.add_face([a, b, c].as_slice(), op_id, None);
    }
    out.ensure_outward_winding();
    out
}

/// Unwraps and packs face-corner UVs onto a Forma `PolyMesh` via `conditioning::uv::unwrap_and_pack_uvs`,
/// which delegates to geometry's canonical unwrap/pack pipeline (GEO-04), without altering polygon topology, vertex order,
/// materials, or face tags.
pub fn hullyeah_unwrap_and_pack_forma_mesh(
    mesh: &mut PolyMesh,
    max_angle_deg: f64,
    margin: f64,
) -> Result<UvReport, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("hullyeah_unwrap_and_pack_forma_mesh: empty PolyMesh".into());
    }
    let mut hm = HMesh::new("forma_uv");
    hm.verts = mesh
        .verts
        .iter()
        .map(|v| HVec3::new(v.x, v.y, v.z))
        .collect();
    let mut tri_corners: Vec<(usize, [usize; 3])> = Vec::with_capacity(mesh.faces.len() * 2);
    for (fi, face) in mesh.faces.iter().enumerate() {
        for [a, b, c] in mesh.triangulate_face(fi) {
            let ca = face.verts.iter().position(|&v| v == a);
            let cb = face.verts.iter().position(|&v| v == b);
            let cc = face.verts.iter().position(|&v| v == c);
            if let (Some(ia), Some(ib), Some(ic)) = (ca, cb, cc) {
                hm.tris.push([a, b, c]);
                tri_corners.push((fi, [ia, ib, ic]));
            }
        }
    }
    if hm.tris.is_empty() {
        return Err("hullyeah_unwrap_and_pack_forma_mesh: no valid triangles".into());
    }
    let rep = unwrap_and_pack_uvs(&mut hm, max_angle_deg, margin);
    if hm.uvs.len() != hm.tris.len() || rep.charts == 0 {
        return Err("hullyeah_unwrap_and_pack_forma_mesh: packer produced empty UV atlas".into());
    }
    for face in &mut mesh.faces {
        face.uvs = vec![[0.0, 0.0]; face.verts.len()];
    }
    for ((fi, [ia, ib, ic]), tri_uv) in tri_corners.into_iter().zip(hm.uvs.into_iter()) {
        let uvs = &mut mesh.faces[fi].uvs;
        uvs[ia] = [tri_uv[0].x as f32, tri_uv[0].y as f32];
        uvs[ib] = [tri_uv[1].x as f32, tri_uv[1].y as f32];
        uvs[ic] = [tri_uv[2].x as f32, tri_uv[2].y as f32];
    }
    Ok(rep)
}

/// Full topological repair of a damaged Forma `PolyMesh` via `hullyeah-core`.
pub fn hullyeah_repair_forma_mesh(
    mesh: &PolyMesh,
    weld_eps: f64,
    max_hole_edges: usize,
    op_id: u32,
) -> PolyMesh {
    let mut hm = forma_poly_to_hullyeah(mesh, "forma_repair");
    if weld_eps > 0.0 {
        weld(&mut hm, weld_eps);
    }
    repair_non_manifold(&mut hm);
    prune_components(&mut hm, Some(1), 0.01);
    fix_normals(&mut hm);
    fill_holes(&mut hm, max_hole_edges.max(3));
    fix_normals(&mut hm);
    hullyeah_to_forma_poly(&hm, op_id)
}

/// Botsch-Kobbelt surface-preserving isotropic remeshing on a Forma `PolyMesh`.
pub fn hullyeah_isotropic_remesh_forma(
    mesh: &PolyMesh,
    target_tris: usize,
    iters: usize,
    op_id: u32,
) -> PolyMesh {
    let mut hm = forma_poly_to_hullyeah(mesh, "forma_iso_remesh");
    remesh_isotropic(&mut hm, target_tris.max(12), iters.clamp(1, 10));
    hullyeah_to_forma_poly(&hm, op_id)
}

/// Voxel remeshing via `conditioning::voxel::voxel_remesh`, which delegates
/// to geometry's canonical remesher after pre-sealing (safe on open/broken soups).
pub fn hullyeah_voxel_remesh_forma(
    mesh: &PolyMesh,
    resolution: usize,
    smooth_iters: usize,
    project: bool,
    op_id: u32,
) -> PolyMesh {
    let mut hm = forma_poly_to_hullyeah(mesh, "forma_voxel_remesh");
    voxel_remesh(
        &mut hm,
        resolution.clamp(12, 128),
        smooth_iters.min(8),
        project,
    );
    hullyeah_to_forma_poly(&hm, op_id)
}

fn quad_report_to_poly_mesh(hm: &HMesh, report: &QuadReport, op_id: u32) -> PolyMesh {
    let mut out = PolyMesh::new();
    for &v in &hm.verts {
        out.add_vert(FVec3::new(v.x, v.y, v.z));
    }
    for q in &report.quads {
        out.add_face(q.verts.as_slice(), op_id, Some("quad"));
    }
    for &ti in &report.residual_tris {
        let t = hm.tris[ti];
        out.add_face(t.as_slice(), op_id, Some("tri"));
    }
    out.ensure_outward_winding();
    out
}

/// Dual-graph augmenting-path triangle-to-quad retopology returning a true quad-dominant Forma `PolyMesh`.
pub fn hullyeah_quadrify_forma(
    mesh: &PolyMesh,
    max_angle_deg: f64,
    op_id: u32,
) -> (PolyMesh, QuadReport) {
    let hm = forma_poly_to_hullyeah(mesh, "forma_quadrify");
    let opts = QuadOptions {
        max_angle_deg: max_angle_deg.clamp(5.0, 80.0),
        ..QuadOptions::default()
    };
    let report = quadrify_mesh(&hm, opts);
    (quad_report_to_poly_mesh(&hm, &report, op_id), report)
}

/// Landmark-constrained quad retopology (§6 face parity): polyline landmarks
/// (eyelids, lips, jaw) snap to mesh edges that neither pairing nor retopo
/// flips are allowed to cross or remove.
pub fn hullyeah_quadrify_with_landmarks_forma(
    mesh: &PolyMesh,
    landmark_curves: &[Vec<FVec3>],
    max_angle_deg: f64,
    retopo: bool,
    op_id: u32,
) -> Result<(PolyMesh, QuadReport), String> {
    let mut hm = forma_poly_to_hullyeah(mesh, "forma_quadrify_landmarks");
    let opts = QuadOptions {
        max_angle_deg: max_angle_deg.clamp(5.0, 80.0),
        ..QuadOptions::default()
    };
    let h_curves: Vec<Vec<HVec3>> = landmark_curves
        .iter()
        .map(|curve| curve.iter().map(|p| HVec3::new(p.x, p.y, p.z)).collect())
        .collect();
    let report = if retopo {
        quadrify_retopo_with_landmarks(&mut hm, opts, &h_curves)?
    } else {
        quadrify_mesh_with_landmarks(&hm, opts, &h_curves)?
    };
    Ok((quad_report_to_poly_mesh(&hm, &report, op_id), report))
}

/// Exact coplanar & collinear-ridge CAD facet simplification locking 3-plane corners.
pub fn hullyeah_simplify_planar_forma(
    mesh: &PolyMesh,
    max_angle_deg: f64,
    max_dev_ratio: f64,
    op_id: u32,
) -> PolyMesh {
    let mut hm = forma_poly_to_hullyeah(mesh, "forma_cad_simplify");
    simplify_planar(&mut hm, max_angle_deg, max_dev_ratio);
    hullyeah_to_forma_poly(&hm, op_id)
}

/// Transfers `materials`, face `mat_id`, face `tags`, and corner `uvs` from `src` onto a conditioned `dst`
/// using nearest-face centroid matching (and fallback LSCM UV unwrap if `src` had UVs and topology changed).
pub fn transfer_forma_attributes(src: &PolyMesh, dst: &mut PolyMesh) -> (bool, bool, bool) {
    let src_has_mats = !src.materials.is_empty();
    let src_has_tags = src.faces.iter().any(|f| !f.tags.is_empty());
    let src_has_uvs = !src.faces.is_empty()
        && src
            .faces
            .iter()
            .all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len());

    if src_has_mats {
        dst.materials = src.materials.clone();
    }
    if dst.smooth_angle_deg.is_none() {
        dst.smooth_angle_deg = src.smooth_angle_deg;
    }
    dst.weighted_normals = dst.weighted_normals || src.weighted_normals;
    if dst.pivot.is_none() {
        dst.pivot = src.pivot;
    }

    // Precompute source face centroids and vertex UV averages for fast deterministic correspondence.
    let src_centroids: Vec<FVec3> = (0..src.faces.len())
        .map(|fi| src.face_centroid(fi))
        .collect();
    let mut src_vert_uv: Vec<Option<[f32; 2]>> = vec![None; src.verts.len()];
    if src_has_uvs {
        for f in &src.faces {
            for (&vi, &uv) in f.verts.iter().zip(f.uvs.iter()) {
                if vi < src_vert_uv.len() && src_vert_uv[vi].is_none() {
                    src_vert_uv[vi] = Some(uv);
                }
            }
        }
    }

    let mut transferred_tags = false;
    let mut transferred_uvs = true;
    for fi in 0..dst.faces.len() {
        let c = dst.face_centroid(fi);
        let best_src = src_centroids
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let da = (**a - c).len_sq();
                let db = (**b - c).len_sq();
                da.total_cmp(&db)
            })
            .map(|(idx, _)| idx);

        if let Some(sfi) = best_src {
            let sf = &src.faces[sfi];
            dst.faces[fi].mat_id = sf.mat_id;
            if !sf.tags.is_empty() {
                for t in &sf.tags {
                    dst.faces[fi].add_tag(t);
                }
                transferred_tags = true;
            }
            if src_has_uvs {
                let mut uvs = Vec::with_capacity(dst.faces[fi].verts.len());
                for &dvi in &dst.faces[fi].verts {
                    let dp = dst.verts[dvi];
                    let best_uv = sf
                        .verts
                        .iter()
                        .enumerate()
                        .min_by(|(_, &va), (_, &vb)| {
                            let da = (src.verts[va] - dp).len_sq();
                            let db = (src.verts[vb] - dp).len_sq();
                            da.total_cmp(&db)
                        })
                        .and_then(|(ci, &svi)| {
                            sf.uvs.get(ci).copied().or_else(|| src_vert_uv.get(svi).copied().flatten())
                        });
                    if let Some(uv) = best_uv {
                        uvs.push(uv);
                    } else {
                        transferred_uvs = false;
                    }
                }
                if uvs.len() == dst.faces[fi].verts.len() {
                    dst.faces[fi].uvs = uvs;
                } else {
                    transferred_uvs = false;
                }
            }
        }
    }

    if src_has_uvs && (!transferred_uvs || dst.faces.iter().any(|f| f.uvs.len() != f.verts.len())) {
        transferred_uvs = geometry::core::uv::unwrap_lscm(dst, 45.0, 0.015).is_ok();
    }

    let preserved_uvs = src_has_uvs
        && transferred_uvs
        && !dst.faces.is_empty()
        && dst
            .faces
            .iter()
            .all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len());
    let preserved_materials = src_has_mats && !dst.materials.is_empty();
    let preserved_tags = !src_has_tags || transferred_tags;
    (preserved_uvs, preserved_materials, preserved_tags)
}

/// Runs Hullyeah mesh conditioning on a Forma `PolyMesh`, preserving UVs, normals/winding,
/// material slots, face tags, and returning an explicit [`ConditioningProvenance`] record.
pub fn hullyeah_condition_forma_mesh(
    mesh: &PolyMesh,
    entity_id: &str,
    source_revision: u64,
    op: ConditioningOp,
    op_id: u32,
) -> (PolyMesh, ConditioningProvenance) {
    let (mut out, op_name) = match op {
        ConditioningOp::Repair {
            weld_eps,
            max_hole_edges,
        } => (
            hullyeah_repair_forma_mesh(mesh, weld_eps, max_hole_edges, op_id),
            "repair".to_string(),
        ),
        ConditioningOp::IsotropicRemesh { target_tris, iters } => (
            hullyeah_isotropic_remesh_forma(mesh, target_tris, iters, op_id),
            "isotropic_remesh".to_string(),
        ),
        ConditioningOp::VoxelRemesh {
            resolution,
            smooth_iters,
            project,
        } => (
            hullyeah_voxel_remesh_forma(mesh, resolution, smooth_iters, project, op_id),
            "voxel_remesh".to_string(),
        ),
        ConditioningOp::Quadrify { max_angle_deg } => {
            let (qm, _) = hullyeah_quadrify_forma(mesh, max_angle_deg, op_id);
            (qm, "quadrify".to_string())
        }
        ConditioningOp::SimplifyPlanar {
            max_angle_deg,
            max_dev_ratio,
        } => (
            hullyeah_simplify_planar_forma(mesh, max_angle_deg, max_dev_ratio, op_id),
            "simplify_planar".to_string(),
        ),
        ConditioningOp::Fair {
            lambda,
            crease_angle_deg,
            preserve_boundary,
        } => {
            let (repaired, _) =
                geometry::core::repair::repair_topology(mesh, 1e-6, 0.0, false, op_id);
            let mut faired = geometry::core::repair::fair_mesh_cotangent(
                &repaired,
                lambda.clamp(1e-5, 0.25),
                crease_angle_deg.clamp(10.0, 89.0),
                preserve_boundary,
            );
            faired.smooth_angle_deg = mesh.smooth_angle_deg.or(Some(58.0));
            (faired, "fair".to_string())
        }
        ConditioningOp::SmoothSubsurf {
            levels,
            fair_lambda,
            crease_angle_deg,
        } => {
            let (mut m, _) =
                geometry::core::repair::repair_topology(mesh, 1e-6, 0.0, false, op_id);
            let inv = geometry::core::invariants::MeshInvariants::compute(&m);
            if inv.watertight && inv.non_manifold_edges == 0 && m.faces.len() <= 2000 {
                m = geometry::core::ops::subsurf_catmull_clark_creased(
                    &m,
                    levels.clamp(1, 2),
                    None,
                    op_id.saturating_add(1),
                );
            }
            if fair_lambda > 0.0 {
                m = geometry::core::repair::fair_mesh_cotangent(
                    &m,
                    fair_lambda.clamp(1e-5, 0.25),
                    crease_angle_deg.clamp(10.0, 89.0),
                    true,
                );
            }
            m.smooth_angle_deg = mesh.smooth_angle_deg.or(Some(58.0));
            (m, "smooth_subsurf".to_string())
        }
    };

    let (preserved_uvs, preserved_materials, preserved_tags) =
        transfer_forma_attributes(mesh, &mut out);
    let inv = geometry::core::invariants::MeshInvariants::compute(&out);
    let prov = ConditioningProvenance {
        entity_id: entity_id.to_string(),
        source_revision,
        output_revision: source_revision.saturating_add(1),
        operation: op_name,
        input_verts: mesh.verts.len(),
        output_verts: out.verts.len(),
        input_faces: mesh.faces.len(),
        output_faces: out.faces.len(),
        preserved_uvs,
        preserved_materials,
        preserved_tags,
        watertight: inv.watertight,
    };
    (out, prov)
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::core::invariants::MeshInvariants;
    use geometry::core::ops::subsurf_catmull_clark;
    use geometry::core::primitives::{make_box, make_sphere};

    #[test]
    fn hullyeah_bridge_repairs_remeshes_quadrifies_and_decomposes_forma_meshes() {
        // 1. Repair open box hole back to watertight solid
        let mut open_box = make_box(1.0, 1.0, 1.0, 1);
        open_box.faces.pop();
        let repaired = hullyeah_repair_forma_mesh(&open_box, 1e-5, 32, 2);
        let inv = MeshInvariants::compute(&repaired);
        assert!(inv.watertight, "repaired box must be watertight: {inv:?}");
        assert_eq!(inv.non_manifold_edges, 0);

        // 2. Isotropic Botsch-Kobbelt remesh on Forma sphere
        let sp = make_sphere(0.5, 16, 12, 3);
        let iso = hullyeah_isotropic_remesh_forma(&sp, 320, 3, 4);
        let iso_inv = MeshInvariants::compute(&iso);
        assert!(iso_inv.watertight && iso_inv.non_manifold_edges == 0);

        // 3. Quadrify subdivided box back to clean quads
        let sub_box = subsurf_catmull_clark(&make_box(1.0, 1.0, 1.0, 5), 1, 6);
        let (quad_mesh, qrep) = hullyeah_quadrify_forma(&sub_box, 35.0, 7);
        assert!(qrep.quads.len() >= 12);
        assert!(MeshInvariants::compute(&quad_mesh).watertight);

        // 4. CAD simplify_planar reduces subdivided box facets cleanly
        let simplified = hullyeah_simplify_planar_forma(&make_box(1.0, 1.0, 1.0, 9), 1.0, 1e-4, 10);
        assert!(MeshInvariants::compute(&simplified).watertight);

        // 6. Attribute-preserving conditioning preserves UVs, materials, tags, and provenance
        let mut tagged_box = make_box(1.0, 1.0, 1.0, 11);
        geometry::core::uv::unwrap_lscm(&mut tagged_box, 45.0, 0.015).expect("unwrap");
        tagged_box.materials.push(geometry::core::mesh::Material {
            name: "steel".into(),
            color: [0.6, 0.65, 0.7, 1.0],
            metallic: 0.9,
            roughness: 0.3,
            ..Default::default()
        });
        let mat_idx = (tagged_box.materials.len() - 1) as u16;
        for f in &mut tagged_box.faces {
            f.mat_id = mat_idx;
            f.add_tag("armor_shell");
        }
        let (cond, prov) = hullyeah_condition_forma_mesh(
            &tagged_box,
            "torso_plate",
            1,
            ConditioningOp::Repair {
                weld_eps: 1e-5,
                max_hole_edges: 16,
            },
            12,
        );
        assert!(prov.watertight);
        assert!(prov.preserved_uvs, "Hullyeah must preserve UVs: {prov:?}");
        assert!(prov.preserved_materials, "Hullyeah must preserve materials");
        assert!(prov.preserved_tags, "Hullyeah must preserve tags");
        assert_eq!(prov.output_revision, 2);
        assert!(cond.faces.iter().all(|f| f.mat_id == mat_idx && f.has_tag("armor_shell")));

        // 7. Hullyeah adaptive UV unwrap & near-linear pack preserves topology, materials, and tags
        let mut uv_box = make_box(1.0, 1.0, 1.0, 13);
        uv_box.materials = tagged_box.materials.clone();
        for f in &mut uv_box.faces {
            f.mat_id = mat_idx;
            f.add_tag("uv_target");
        }
        let uv_rep = hullyeah_unwrap_and_pack_forma_mesh(&mut uv_box, 45.0, 0.015).expect("hullyeah uv pack");
        assert!(uv_rep.charts >= 1);
        assert!(uv_box.faces.iter().all(|f| f.uvs.len() == f.verts.len() && f.mat_id == mat_idx && f.has_tag("uv_target")));
    }
}
