//! Output assembly, vertex welding, and precomputed operand-A state.
use super::prelude::*;
use super::*;

/// Precomputed operand-A state (`tris_a`, `bvh_a`, material remap, tag table prefix) so
/// perturbation retries only re-triangulate and re-index perturbed operand B.
pub(crate) struct PreparedCsgA<'a> {
    a: &'a PolyMesh,
    tris_a: Vec<Tri>,
    bvh_a: TriBvh,
    tag_table: Vec<SmallVec<[String; 2]>>,
    tag_table_a_len: usize,
    merged_mats: Vec<crate::mesh::Material>,
    b_mat_remap: Vec<u16>,
}

impl<'a> PreparedCsgA<'a> {
    pub(crate) fn new(a: &'a PolyMesh, b: &PolyMesh, index_materials: bool) -> Self {
        // Merge material palettes from A and B (invariant across vertex perturbations of B).
        // Transfer mode dedup-appends B materials by equality; Index mode
        // (audit B9 residual) keeps A's palette and remaps B slots by
        // material match, else slot index, else 0
        // (BKE_object_material_remap_calc semantics).
        let mut merged_mats = a.materials.clone();
        let mut b_mat_remap: Vec<u16> = Vec::new();
        if !b.materials.is_empty() {
            if merged_mats.is_empty() && !a.faces.is_empty() {
                merged_mats.push(crate::mesh::Material::default());
            }
            if index_materials {
                for (i, bm) in b.materials.iter().enumerate() {
                    let mapped = a
                        .materials
                        .iter()
                        .position(|m| m == bm)
                        .map(|p| p as u16)
                        .unwrap_or(if i < a.materials.len() { i as u16 } else { 0 });
                    b_mat_remap.push(mapped);
                }
            } else {
                for bm in &b.materials {
                    if let Some(pos) = merged_mats.iter().position(|m| m == bm) {
                        b_mat_remap.push(pos as u16);
                    } else {
                        let idx = merged_mats.len() as u16;
                        merged_mats.push(bm.clone());
                        b_mat_remap.push(idx);
                    }
                }
            }
        }

        let mut tag_table: Vec<SmallVec<[String; 2]>> = Vec::with_capacity(16);
        let tris_a = extract_tris(a, None, &[], 0, &mut tag_table);
        let tag_table_a_len = tag_table.len();
        let bvh_a = TriBvh::build(&tris_a);

        Self {
            a,
            tris_a,
            bvh_a,
            tag_table,
            tag_table_a_len,
            merged_mats,
            b_mat_remap,
        }
    }

    pub(crate) fn run_with_tol(
        &mut self,
        b: &PolyMesh,
        op: BoolOp,
        b_tag: Option<&str>,
        op_id: u32,
        tol: BoolTolerances,
    ) -> (PolyMesh, usize) {
        if self.tris_a.is_empty() {
            let m = match op {
                BoolOp::Union => b.clone(),
                BoolOp::Difference | BoolOp::Intersect => PolyMesh::new(),
            };
            let bad = count_bad_edges(&m);
            return (m, bad);
        }

        self.tag_table.truncate(self.tag_table_a_len);
        let b_surf_offset = self.a.surfaces.len() as u32;
        let tris_b = extract_tris(
            b,
            b_tag,
            &self.b_mat_remap,
            b_surf_offset,
            &mut self.tag_table,
        );
        if tris_b.is_empty() {
            let m = match op {
                BoolOp::Union | BoolOp::Difference => self.a.clone(),
                BoolOp::Intersect => PolyMesh::new(),
            };
            let bad = count_bad_edges(&m);
            return (m, bad);
        }

        let bvh_b = TriBvh::build(&tris_b);
        let tris_a = &self.tris_a;
        let bvh_a = &self.bvh_a;

        // Only spawn an OS thread for very large meshes (>=8,000 tris) on native targets (never wasm32).
        #[cfg(not(target_arch = "wasm32"))]
        let out_tris = if tris_a.len() + tris_b.len() >= 8_000 {
            std::thread::scope(|s| {
                let h_b = s.spawn(|| process_csg_side(&tris_b, tris_a, bvh_a, op, false, &tol));
                let mut out_a = process_csg_side(tris_a, &tris_b, &bvh_b, op, true, &tol);
                // Audit B14: a worker panic degrades to an empty side
                // contribution; the assembled mesh then has boundary
                // edges and the candidate is rejected downstream
                // instead of unwinding through the caller.
                let out_b = h_b.join().unwrap_or_default();
                out_a.extend(out_b);
                out_a
            })
        } else {
            let mut out_a = process_csg_side(tris_a, &tris_b, &bvh_b, op, true, &tol);
            let out_b = process_csg_side(&tris_b, tris_a, bvh_a, op, false, &tol);
            out_a.extend(out_b);
            out_a
        };
        #[cfg(target_arch = "wasm32")]
        let out_tris = {
            let mut out_a = process_csg_side(tris_a, &tris_b, &bvh_b, op, true, &tol);
            let out_b = process_csg_side(&tris_b, tris_a, bvh_a, op, false, &tol);
            out_a.extend(out_b);
            out_a
        };

        let (mut m, bad) = assemble_clean_mesh(out_tris, &self.tag_table, op_id, tol);
        m.materials = self.merged_mats.clone();
        m.smooth_angle_deg = self.a.smooth_angle_deg;
        m.weighted_normals = self.a.weighted_normals;
        if !self.a.surfaces.is_empty() || !b.surfaces.is_empty() {
            m.surfaces.reserve(self.a.surfaces.len() + b.surfaces.len());
            m.surfaces.extend_from_slice(&self.a.surfaces);
            m.surfaces.extend_from_slice(&b.surfaces);
        }
        (m, bad)
    }
}

pub(crate) fn assemble_clean_mesh(
    out_tris: Vec<OutTri>,
    tag_table: &[SmallVec<[String; 2]>],
    op_id: u32,
    tol: BoolTolerances,
) -> (PolyMesh, usize) {
    let mut m = PolyMesh::new();
    m.verts.reserve(out_tris.len() * 3);
    m.faces.reserve(out_tris.len());
    // Stash `ot.tag_idx` in `f.op_id` while running weld/cancel/T-junction/simplify so zero heap
    // `String` tag clones occur for intermediate or collapsed faces; materialize tags once at end.
    for ot in out_tris {
        let base = m.verts.len();
        m.verts.push(ot.v[0]);
        m.verts.push(ot.v[1]);
        m.verts.push(ot.v[2]);
        let mut f = Face::new(
            SmallVec::from_slice(&[base, base + 1, base + 2]),
            ot.lineage,
            ot.tag_idx,
        );
        f.mat_id = ot.mat_id;
        f.surface = ot.surface;
        m.faces.push(f);
    }

    m.weld_and_clean(tol.weld_eps);
    cancel_opposing_and_dup_tris(&mut m);
    let mut bad = count_bad_or_unoriented_edges(&m);
    if bad > 0 {
        eliminate_t_junctions(&mut m, tol.coplanar_eps);
        cancel_opposing_and_dup_tris(&mut m);
        bad = count_bad_or_unoriented_edges(&m);
        if bad > 0 {
            repair_seam_micro_edges(&mut m);
            prune_folded_flaps(&mut m);
            m.compact_unused_verts();
            bad = count_bad_or_unoriented_edges(&m);
            if bad > 0 && bad <= 24 && seal_micro_tri_holes(&mut m) {
                bad = count_bad_or_unoriented_edges(&m);
            }
            if bad > 0 && count_bad_edges(&m) == 0 {
                fix_isolated_flipped_faces(&mut m);
                bad = count_bad_or_unoriented_edges(&m);
            }
        }
    }
    if bad == 0 && m.faces.len() > 12 {
        let saved = m.clone();
        unfold_coplanar_slivers(&mut m);
        if count_bad_or_unoriented_edges(&m) > 0 {
            m = saved;
        }
    }
    if bad == 0 && m.faces.len() > 24 {
        let saved = m.clone();
        simplify_coplanar_mesh(&mut m);
        unfold_coplanar_slivers(&mut m);
        if count_bad_or_unoriented_edges(&m) > 0 {
            m = saved;
        }
    }
    for f in &mut m.faces {
        let tid = f.op_id as usize;
        f.op_id = op_id;
        if let Some(tags) = tag_table.get(tid) {
            f.tags = tags.clone();
        }
    }
    (m, bad)
}
