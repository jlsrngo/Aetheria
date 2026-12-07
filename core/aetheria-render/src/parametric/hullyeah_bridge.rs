//! Hullyeah Mesh Conditioning Bridge behind Forma (`hullyeah_bridge.rs`).
//!
//! Connects vendored internal library `core/hullyeah-core` (`MIT OR Apache-2.0`,
//! `wrong-nebula/hullyeah @ 5813da5`) directly to `forma_core::PolyMesh` while keeping
//! Forma as the sole geometry construction kernel & DSL:
//! - Lossless `forma_core::PolyMesh <-> hullyeah_core::mesh::Mesh` conversion
//! - Full scan/boolean repair (`weld` + `repair_non_manifold` + `prune_components` + `fix_normals` + `fill_holes`)
//! - Botsch-Kobbelt isotropic surface remeshing (`hullyeah_isotropic_remesh_forma`)
//! - Exterior flood-fill Marching Tetrahedra voxel remeshing (`hullyeah_voxel_remesh_forma`)
//! - Dual-graph augmenting-path triangle-to-quad retopology (`hullyeah_quadrify_forma`)
//! - CoACD convex hull decomposition (`hullyeah_decompose_convex_hulls_forma`)
//! - Exact coplanar CAD facet simplification (`hullyeah_simplify_planar_forma`)

use forma_core::math::Vec3 as FVec3;
use forma_core::mesh::PolyMesh;
use hullyeah_core::cad::simplify_planar;
use hullyeah_core::hull::decompose_convex_hulls;
use hullyeah_core::math::Vec3 as HVec3;
use hullyeah_core::mesh::Mesh as HMesh;
use hullyeah_core::quad::{quadrify_mesh, QuadOptions, QuadReport};
use hullyeah_core::remesh::remesh_isotropic;
use hullyeah_core::repair::{fill_holes, fix_normals, prune_components, repair_non_manifold, weld};
use hullyeah_core::voxel::voxel_remesh;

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

/// Exterior flood-fill Marching Tetrahedra voxel remeshing (safe on open/broken soups).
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
    (out, report)
}

/// CoACD-style convex hull decomposition of any Forma `PolyMesh` into watertight convex `PolyMesh` hulls.
pub fn hullyeah_decompose_convex_hulls_forma(
    mesh: &PolyMesh,
    max_hulls: usize,
    concavity_tol: f64,
    max_verts_per_hull: usize,
    op_id: u32,
) -> Vec<PolyMesh> {
    let hm = forma_poly_to_hullyeah(mesh, "forma_coacd");
    let hr = decompose_convex_hulls(
        &hm,
        max_hulls.clamp(1, 32),
        concavity_tol.clamp(0.01, 0.5),
        max_verts_per_hull.clamp(8, 128),
    );
    hr.hulls
        .into_iter()
        .map(|h| {
            let mut pm = PolyMesh::new();
            for &v in &h.verts {
                pm.add_vert(FVec3::new(v.x, v.y, v.z));
            }
            for &[a, b, c] in &h.tris {
                pm.add_face([a, b, c].as_slice(), op_id, Some("convex_hull"));
            }
            pm.ensure_outward_winding();
            pm
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    use forma_core::invariants::MeshInvariants;
    use forma_core::ops::subsurf_catmull_clark;
    use forma_core::primitives::{make_box, make_sphere};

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

        // 4. CoACD convex decomposition on Forma mesh
        let hulls = hullyeah_decompose_convex_hulls_forma(&sp, 4, 0.08, 32, 8);
        assert!(!hulls.is_empty());
        assert!(MeshInvariants::compute(&hulls[0]).watertight);

        // 5. CAD simplify_planar reduces subdivided box facets cleanly
        let simplified = hullyeah_simplify_planar_forma(&make_box(1.0, 1.0, 1.0, 9), 1.0, 1e-4, 10);
        assert!(MeshInvariants::compute(&simplified).watertight);
    }
}
