//! Native Forma Geometry Kernel Bridge (`core/aetheria-engine/src/engine/bridges/forma_bridge.rs`).
//!
//! Integrates `forma_core` (GPL-3.0-or-later, wrong-nebula/forma) directly into Aetheria's
//! native Geometry Toolkit without external CLI, Blender, or MCP runtime dependencies:
//! - Y-up (`MeshData`) <-> Z-up (`PolyMesh`) lossless bridge
//! - CSG booleans (`boolean_union`, `boolean_difference`, `boolean_intersect`)
//! - Polyhedral `bevel_edges`, `shell_solid`, `extrude_faces`, `inset_faces`, `subsurf_catmull_clark`
//! - Semantic `FaceSelector` / `EdgeSelector`
//! - Spatial clearance & contact classification
//! - Transactional `FormaSceneSession` with copy-on-write rollback
//! - Exact manifold/watertight `MeshInvariants` verification

use aetheria_render::mesh::{MeshData, Vertex};
use forma_lang::session::MAX_GENERATED_TRIS;
use forma_core::boolean::{boolean_op, BoolOp};
use forma_core::export::write_glb_bytes;
use forma_core::invariants::MeshInvariants;
use forma_core::math::Vec3 as FVec3;
pub use forma_core::mesh::PolyMesh;
use forma_core::ops::{
    array_linear_bounded, bevel_edges_with_warning, extrude_faces, inset_faces,
    mirror_mesh as forma_ops_mirror_mesh, shell_solid, subsurf_catmull_clark_creased,
};
use forma_core::scene::{Scene, SceneTransaction};
use forma_core::selector::{EdgeSelector, FaceSelector};
use forma_core::spatial::{classify_contact, clearance, ClearanceReport, ContactKind};

#[inline]
pub fn y_up_to_z_up(p: [f32; 3]) -> FVec3 {
    FVec3::new(p[0] as f64, (-p[2]) as f64, p[1] as f64)
}

#[inline]
pub fn z_up_to_y_up(v: FVec3) -> [f32; 3] {
    [v.x as f32, v.z as f32, (-v.y) as f32]
}

/// Converts an Aetheria Y-up `MeshData` into a welded, outward-wound Forma Z-up `PolyMesh`.
pub fn mesh_data_to_poly_mesh(mesh: &MeshData) -> PolyMesh {
    let mut poly = PolyMesh::new();
    for v in &mesh.vertices {
        poly.add_vert(y_up_to_z_up(v.pos));
    }
    for tri in mesh.indices.chunks_exact(3) {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        if i0 < poly.verts.len()
            && i1 < poly.verts.len()
            && i2 < poly.verts.len()
            && i0 != i1
            && i1 != i2
            && i0 != i2
        {
            let fi = poly.add_face([i0, i1, i2].as_slice(), 1, None);
            poly.faces[fi].uvs = vec![
                mesh.vertices[i0].uv,
                mesh.vertices[i1].uv,
                mesh.vertices[i2].uv,
            ];
        }
    }
    poly.weld_and_clean(1e-6);
    poly.ensure_outward_winding();
    poly
}

/// Converts a Forma Z-up `PolyMesh` into an Aetheria Y-up `MeshData` with smooth normals.
pub fn poly_mesh_to_mesh_data(poly: &PolyMesh) -> MeshData {
    let corner_normals = poly.compute_corner_normals();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for (fi, face) in poly.faces.iter().enumerate() {
        let tris = poly.triangulate_face_corners(fi);
        if tris.is_empty() {
            continue;
        }
        let base_idx = vertices.len() as u32;
        let fnorm = poly.face_normal(fi);
        for (ci, &vi) in face.verts.iter().enumerate() {
            let pos = z_up_to_y_up(poly.verts[vi]);
            let n_raw = corner_normals
                .get(fi)
                .and_then(|cn| cn.get(ci))
                .copied()
                .unwrap_or(fnorm);
            let n = z_up_to_y_up(n_raw.normalized());
            let uv = face
                .uvs
                .get(ci)
                .copied()
                .map(|[u, v]| [u as f32, v as f32])
                .unwrap_or([0.0, 0.0]);
            vertices.push(Vertex {
                pos,
                normal: n,
                smooth_normal: n,
                uv,
                tangent: [1.0, 0.0, 0.0, 1.0],
            });
        }
        for [c0, c1, c2] in tris {
            indices.push(base_idx + c0 as u32);
            indices.push(base_idx + c1 as u32);
            indices.push(base_idx + c2 as u32);
        }
    }
    let mut out = MeshData { vertices, indices };
    out.compute_welded_smooth_normals();
    out.compute_tangents();
    out
}

pub fn forma_boolean(a: &MeshData, b: &MeshData, op: BoolOp) -> Result<MeshData, String> {
    let pa = mesh_data_to_poly_mesh(a);
    let pb = mesh_data_to_poly_mesh(b);
    let res = boolean_op(&pa, &pb, op, None, 2).map_err(|e| format!("[CHECK] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_bevel(
    mesh: &MeshData,
    selector: &str,
    width: f64,
    segments: usize,
) -> Result<MeshData, String> {
    if !width.is_finite() || width <= 0.0 {
        return Err(format!("[CHECK] bevel width must be > 0 (got {width})"));
    }
    let sel = EdgeSelector::parse_simple(selector).map_err(|e| format!("[CHECK] {e}"))?;
    let poly = mesh_data_to_poly_mesh(mesh);
    let (res, _warn) = bevel_edges_with_warning(&poly, &sel, width, segments.clamp(1, 8), 2)
        .map_err(|e| format!("[CHECK] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_shell(mesh: &MeshData, thickness: f64, open_top: bool) -> Result<MeshData, String> {
    let poly = mesh_data_to_poly_mesh(mesh);
    let res = shell_solid(&poly, thickness, open_top, 2).map_err(|e| format!("[CHECK] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_extrude_faces(mesh: &MeshData, selector: &str, dist: f64) -> Result<MeshData, String> {
    if !dist.is_finite() || dist.abs() <= 1e-7 {
        return Err(format!(
            "[CHECK] extrude dist must be non-zero finite (got {dist})"
        ));
    }
    let sel = FaceSelector::parse_simple(selector).map_err(|e| format!("[CHECK] {e}"))?;
    let poly = mesh_data_to_poly_mesh(mesh);
    let res = extrude_faces(&poly, &sel, dist, None, 2).map_err(|e| format!("[CHECK] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_inset_faces(
    mesh: &MeshData,
    selector: &str,
    amount: f64,
    depth: f64,
) -> Result<MeshData, String> {
    let sel = FaceSelector::parse_simple(selector).map_err(|e| format!("[CHECK] {e}"))?;
    let poly = mesh_data_to_poly_mesh(mesh);
    let res = inset_faces(&poly, &sel, amount, depth, 2).map_err(|e| format!("[CHECK] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_subsurf_catmull_clark(
    mesh: &MeshData,
    levels: usize,
    crease_deg: Option<f64>,
) -> Result<MeshData, String> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return Err("[CHECK] cannot subdivide empty mesh".to_string());
    }
    let poly = mesh_data_to_poly_mesh(mesh);
    let res = subsurf_catmull_clark_creased(&poly, levels.clamp(1, 3), crease_deg, 2);
    Ok(poly_mesh_to_mesh_data(&res))
}

/// 3D grid repetition powered by `forma_core::ops::array_linear_bounded`
/// (with AABB disjoint fast-path and bounded face budget).
pub fn forma_repeat_grid(
    mesh: &MeshData,
    counts: [usize; 3],
    spacing: [f32; 3],
) -> Result<MeshData, String> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return Err("[CHECK] repeat_grid requires non-empty mesh".to_string());
    }
    let nx = counts[0].clamp(1, 32);
    let ny = counts[1].clamp(1, 32);
    let nz = counts[2].clamp(1, 32);
    if !spacing.iter().all(|v| v.is_finite()) {
        return Err("[CHECK] repeat_grid spacing must be finite".to_string());
    }

    let mut poly = mesh_data_to_poly_mesh(mesh);
    let ox = -0.5 * (nx as f64 - 1.0) * spacing[0] as f64;
    let oz = -0.5 * (nz as f64 - 1.0) * spacing[2] as f64;
    // Aetheria Y-up (x, 0, z) -> Forma Z-up (x, -z, 0)
    poly.translate(FVec3::new(ox, -oz, 0.0));

    if nx > 1 {
        poly = array_linear_bounded(
            &poly,
            nx,
            FVec3::new(spacing[0] as f64, 0.0, 0.0),
            false,
            MAX_GENERATED_TRIS,
            2,
        )
        .map_err(|e| format!("[CHECK] {e}"))?;
    }
    if nz > 1 {
        poly = array_linear_bounded(
            &poly,
            nz,
            FVec3::new(0.0, -(spacing[2] as f64), 0.0),
            false,
            MAX_GENERATED_TRIS,
            2,
        )
        .map_err(|e| format!("[CHECK] {e}"))?;
    }
    if ny > 1 {
        poly = array_linear_bounded(
            &poly,
            ny,
            FVec3::new(0.0, 0.0, spacing[1] as f64),
            false,
            MAX_GENERATED_TRIS,
            2,
        )
        .map_err(|e| format!("[CHECK] {e}"))?;
    }
    Ok(poly_mesh_to_mesh_data(&poly))
}

/// Symmetry mirroring powered by `forma_core::ops::mirror_mesh` (handles negative-scale winding).
pub fn forma_mirror_mesh(
    mesh: &MeshData,
    mirror_x: bool,
    mirror_y: bool,
    mirror_z: bool,
) -> Result<MeshData, String> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return Err("[CHECK] mirror_mesh requires non-empty mesh".to_string());
    }
    let mut acc = mesh_data_to_poly_mesh(mesh);
    // Aetheria X -> Forma X, Aetheria Y (up) -> Forma Z, Aetheria Z (depth) -> Forma Y
    for (enabled, axis) in [(mirror_x, 'x'), (mirror_y, 'z'), (mirror_z, 'y')] {
        if enabled {
            let mirrored = forma_ops_mirror_mesh(&acc, axis, false, 2)
                .map_err(|e| format!("[CHECK] {e}"))?;
            acc.append_mesh(&mirrored);
        }
    }
    Ok(poly_mesh_to_mesh_data(&acc))
}

pub fn forma_clearance(a: &MeshData, b: &MeshData) -> ClearanceReport {
    let pa = mesh_data_to_poly_mesh(a);
    let pb = mesh_data_to_poly_mesh(b);
    clearance(&pa, &pb)
}

pub fn forma_contact(a: &MeshData, b: &MeshData) -> (ContactKind, f64) {
    let pa = mesh_data_to_poly_mesh(a);
    let pb = mesh_data_to_poly_mesh(b);
    classify_contact(&pa, &pb, 0.01, None)
}

pub fn forma_check_invariants(mesh: &MeshData) -> MeshInvariants {
    let poly = mesh_data_to_poly_mesh(mesh);
    MeshInvariants::compute(&poly)
}

pub fn forma_mesh_to_glb(mesh: &MeshData) -> Result<Vec<u8>, String> {
    let poly = mesh_data_to_poly_mesh(mesh);
    write_glb_bytes(&poly, true).map_err(|e| format!("[CHECK] {e}"))
}

mod full_forma_bridge {
    use super::{mesh_data_to_poly_mesh, poly_mesh_to_mesh_data, y_up_to_z_up, z_up_to_y_up};
    use aetheria_render::mesh::MeshData;
    use forma_lang::session::MAX_GENERATED_TRIS;
    use forma_core::deform::{deform_simple, solidify_mesh};
    use forma_core::export::export_mesh_bytes_with_unit;
    use forma_core::features::extract_features;
    use forma_core::ops::{array_radial_ex_bounded, decimate_mesh};
    use forma_core::remesh::remesh_voxel;
    use forma_core::render::{render_blueprint_svg_string_with_unit, render_quad_png_bytes};
    use forma_core::uv::{unwrap_lscm, UvStats};
    use forma_core::PolyMesh;
    pub use forma_core::{MeshFeatures, Unit};
    pub use forma_lang::workflow::{
        eval_with_critique, inspect_mesh_bytes, process_mesh_bytes, EvalCritiqueResult,
        ExportTarget, InspectQuery, MeshInspectSummary, MeshProcessRequest, MeshProcessResult,
        TxAction,
    };
    pub use forma_lang::{spec_topic, Dialect, SPEC_COMPACT, SPEC_PIPE, SPEC_PIPE_GBNF};
    pub use forma_print::DfmReport;
    use forma_print::{
        audit_mesh, default_material_for_printer, export_3mf_bytes, get_material, get_printer,
        DfmOptions, Export3mfOptions, DEFAULT_PRINTER_ID,
    };
    use glam::{Mat4, Vec3};

    /// Transforms a Forma Z-up `PolyMesh` by an Aetheria Y-up `Mat4`, handling negative-scale winding.
    pub fn forma_transform_poly_mat4(poly: &mut PolyMesh, mat: Mat4) {
        if mat == Mat4::IDENTITY {
            return;
        }
        let det = mat.determinant();
        for v in &mut poly.verts {
            let py = Vec3::from_array(z_up_to_y_up(*v));
            let transformed = mat.transform_point3(py);
            *v = y_up_to_z_up(transformed.to_array());
        }
        if det < 0.0 {
            for f in &mut poly.faces {
                f.verts.reverse();
            }
        }
    }

    pub fn forma_transform_mesh(mesh: &MeshData, mat: Mat4) -> MeshData {
        if mat == Mat4::IDENTITY || mesh.vertices.is_empty() {
            return mesh.clone();
        }
        let mut poly = mesh_data_to_poly_mesh(mesh);
        forma_transform_poly_mat4(&mut poly, mat);
        poly_mesh_to_mesh_data(&poly)
    }

    pub fn forma_radial_array(
        mesh: &MeshData,
        count: usize,
        radius: f32,
        axis: char,
        union_all: bool,
    ) -> Result<MeshData, String> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err("[CHECK] radial_array requires non-empty mesh".into());
        }
        let poly = mesh_data_to_poly_mesh(mesh);
        // Map Aetheria Y-up axis to Forma Z-up axis.
        let forma_axis = match axis.to_ascii_lowercase() {
            'y' => 'z',
            'z' => 'y',
            other => other,
        };
        let out = array_radial_ex_bounded(
            &poly,
            count,
            radius as f64,
            forma_axis,
            union_all,
            MAX_GENERATED_TRIS,
            2,
        )
        .map_err(|e| format!("[CHECK] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&out))
    }

    pub fn forma_deform_simple(
        mesh: &MeshData,
        mode: &str,
        axis: char,
        angle_deg: f64,
        factor: f64,
        subdivs: usize,
    ) -> Result<MeshData, String> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err("[CHECK] deform_simple requires non-empty mesh".into());
        }
        let poly = mesh_data_to_poly_mesh(mesh);
        let forma_axis = match axis.to_ascii_lowercase() {
            'y' => 'z',
            'z' => 'y',
            other => other,
        };
        let res = deform_simple(&poly, mode, forma_axis, angle_deg, factor, subdivs, 2)
            .map_err(|e| format!("[CHECK] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&res))
    }

    pub fn forma_solidify_mesh(
        mesh: &MeshData,
        thickness: f64,
        offset: f64,
        open_top: bool,
    ) -> Result<MeshData, String> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err("[CHECK] solidify_mesh requires non-empty mesh".into());
        }
        let poly = mesh_data_to_poly_mesh(mesh);
        let res = solidify_mesh(&poly, thickness, offset, open_top, 2)
            .map_err(|e| format!("[CHECK] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&res))
    }

    pub fn forma_decimate(
        mesh: &MeshData,
        target_ratio: f64,
        target_faces: Option<usize>,
    ) -> Result<MeshData, String> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err("[CHECK] decimate requires non-empty mesh".into());
        }
        let poly = mesh_data_to_poly_mesh(mesh);
        let res = decimate_mesh(&poly, target_ratio, target_faces, 2)
            .map_err(|e| format!("[CHECK] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&res))
    }

    pub fn forma_remesh_voxel(mesh: &MeshData, voxel_size: f64) -> Result<MeshData, String> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err("[CHECK] remesh_voxel requires non-empty mesh".into());
        }
        let poly = mesh_data_to_poly_mesh(mesh);
        let res = remesh_voxel(&poly, voxel_size, 2).map_err(|e| format!("[CHECK] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&res))
    }

    pub fn forma_uv_unwrap(
        mesh: &MeshData,
        angle_deg: f64,
        margin: f32,
    ) -> Result<(MeshData, UvStats), String> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err("[CHECK] uv_unwrap requires non-empty mesh".into());
        }
        let mut poly = mesh_data_to_poly_mesh(mesh);
        let stats =
            unwrap_lscm(&mut poly, angle_deg, margin).map_err(|e| format!("[CHECK] {e}"))?;
        Ok((poly_mesh_to_mesh_data(&poly), stats))
    }

    pub fn forma_extract_features(mesh: &MeshData) -> MeshFeatures {
        let poly = mesh_data_to_poly_mesh(mesh);
        extract_features(&poly)
    }

    pub fn forma_export_format(
        mesh: &MeshData,
        format: &str,
        unit: Unit,
        printer_id: Option<&str>,
    ) -> Result<Vec<u8>, String> {
        let poly = mesh_data_to_poly_mesh(mesh);
        let fmt = format.trim().trim_start_matches('.').to_ascii_lowercase();
        match fmt.as_str() {
            "png" => render_quad_png_bytes(&poly, 256).map_err(|e| format!("[CHECK] {e}")),
            "svg" => render_blueprint_svg_string_with_unit(&poly, "AETHERIA PART", unit)
                .map(|s| s.into_bytes())
                .map_err(|e| format!("[CHECK] {e}")),
            "3mf" => {
                let pid = printer_id.unwrap_or(DEFAULT_PRINTER_ID);
                let printer =
                    get_printer(pid).ok_or_else(|| format!("[CHECK] unknown printer '{pid}'"))?;
                let material = default_material_for_printer(printer);
                let opts = Export3mfOptions {
                    scale_to_mm: unit.meters_per_unit() * 1000.0,
                    include_thumbnail: false,
                    ..Default::default()
                };
                export_3mf_bytes(&poly, printer, material, &opts)
                    .map_err(|e| format!("[CHECK] {e}"))
            }
            other => export_mesh_bytes_with_unit(&poly, other, unit)
                .map_err(|e| format!("[CHECK] {e}")),
        }
    }

    pub fn forma_dfm_audit(
        mesh: &MeshData,
        printer_id: Option<&str>,
        material_id: Option<&str>,
    ) -> Result<DfmReport, String> {
        let poly = mesh_data_to_poly_mesh(mesh);
        forma_dfm_audit_poly(&poly, printer_id, material_id)
    }

    fn forma_dfm_audit_poly(
        poly: &PolyMesh,
        printer_id: Option<&str>,
        material_id: Option<&str>,
    ) -> Result<DfmReport, String> {
        let pid = printer_id.unwrap_or(DEFAULT_PRINTER_ID);
        let printer =
            get_printer(pid).ok_or_else(|| format!("[CHECK] unknown printer '{pid}'"))?;
        let material = if let Some(mid) = material_id {
            get_material(mid).ok_or_else(|| format!("[CHECK] unknown material '{mid}'"))?
        } else {
            default_material_for_printer(printer)
        };
        Ok(audit_mesh(poly, printer, material, &DfmOptions::default()))
    }

    pub use forma_core::verify::{
        check_sliceability, verify_mesh_against_reference, verify_uv_layout, SliceabilityReport,
        UvLayoutAudit, VerifyOptions, VerifyResult,
    };

    pub fn forma_inspect_mesh_bytes(
        bytes: &[u8],
        input_format: &str,
        yup: Option<bool>,
        name: &str,
        unit: Unit,
    ) -> Result<MeshInspectSummary, String> {
        inspect_mesh_bytes(bytes, input_format, yup, name, unit)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn forma_inspect_slice_and_uv_bytes(
        bytes: &[u8],
        input_format: &str,
        yup: Option<bool>,
        layers: usize,
    ) -> Result<(SliceabilityReport, UvLayoutAudit), String> {
        let poly = forma_core::import::import_mesh_bytes_with_opts(bytes, input_format, yup)
            .map_err(|e| format!("[CHECK] {e}"))?;
        Ok((check_sliceability(&poly, layers), verify_uv_layout(&poly)))
    }

    pub fn forma_verify_mesh_bytes_against(
        cand_bytes: &[u8],
        cand_ext: &str,
        ref_bytes: &[u8],
        ref_ext: &str,
        options: &VerifyOptions,
    ) -> Result<VerifyResult, String> {
        let cand = forma_core::import::import_mesh_bytes(cand_bytes, cand_ext)
            .map_err(|e| format!("[CHECK] candidate import: {e}"))?;
        let reference = forma_core::import::import_mesh_bytes(ref_bytes, ref_ext)
            .map_err(|e| format!("[CHECK] reference import: {e}"))?;
        Ok(verify_mesh_against_reference(&cand, &reference, options))
    }

    pub fn forma_process_mesh_bytes(
        req: MeshProcessRequest<'_>,
    ) -> Result<MeshProcessResult, String> {
        process_mesh_bytes(req).map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn forma_prim_box(dims_yup: [f32; 3]) -> MeshData {
        let poly = forma_core::primitives::make_box(
            dims_yup[0].max(1e-4) as f64,
            dims_yup[2].max(1e-4) as f64,
            dims_yup[1].max(1e-4) as f64,
            1,
        );
        poly_mesh_to_mesh_data(&poly)
    }

    pub fn forma_prim_cylinder(radius: f32, height: f32, segs: u32) -> MeshData {
        let poly = forma_core::primitives::make_cylinder(
            radius.max(1e-4) as f64,
            height.max(1e-4) as f64,
            segs.max(3) as usize,
            1,
        );
        poly_mesh_to_mesh_data(&poly)
    }
}

pub use full_forma_bridge::*;

pub use forma_lang::session::{new_sandboxed_forma_scene, FormaSession, MAX_FORMA_SCRIPT_BYTES};

/// Transactional modeling session backed by `forma_core::Scene` with copy-on-write rollback.
///
/// Thin compatibility wrapper around [`forma_lang::session::FormaSession`]; GPU rendering adapters
/// (`MeshData` conversion, DFM print handles) stay in `aetheria-render` while pure-CPU session
/// management lives in `forma-lang::session`.
#[derive(Clone)]
pub struct FormaSceneSession {
    pub scene: Scene,
}

impl Default for FormaSceneSession {
    fn default() -> Self {
        Self::new()
    }
}

impl FormaSceneSession {
    pub fn new() -> Self {
        Self {
            scene: new_sandboxed_forma_scene(),
        }
    }

    pub fn from_forma_session(session: FormaSession) -> Self {
        Self {
            scene: session.scene,
        }
    }

    /// Safely loads a workspace-relative mesh asset into memory after verifying no `..` traversal
    /// and no symlink escape outside `workspace_root`.
    pub fn insert_workspace_asset(
        &mut self,
        workspace_root: &std::path::Path,
        rel_path: &str,
    ) -> Result<(), String> {
        forma_lang::session::insert_workspace_asset_into(&mut self.scene, workspace_root, rel_path)
    }

    pub fn insert_mesh(&mut self, name: &str, mesh: &MeshData) -> Result<MeshInvariants, String> {
        let poly = mesh_data_to_poly_mesh(mesh);
        self.scene
            .set_part(name, poly)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn set_poly_part(&mut self, name: &str, poly: PolyMesh) -> Result<MeshInvariants, String> {
        self.scene
            .set_part(name, poly)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn get_poly_part(&self, name: &str) -> Result<std::sync::Arc<PolyMesh>, String> {
        self.scene
            .get_part(name)
            .cloned()
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn export_mesh(&self, name: &str) -> Result<MeshData, String> {
        let poly = self
            .scene
            .get_part(name)
            .map_err(|e| format!("[CHECK] {e}"))?;
        Ok(poly_mesh_to_mesh_data(poly))
    }

    pub fn export_scene_glb_bytes(&self) -> Result<Vec<u8>, String> {
        self.scene
            .export_scene_glb_bytes(true)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn eval_script(
        &mut self,
        dialect: forma_lang::Dialect,
        code: &str,
        strict: bool,
    ) -> Result<forma_lang::workflow::EvalCritiqueResult, String> {
        forma_lang::session::eval_sandboxed_script(&mut self.scene, dialect, code, strict)
    }

    pub fn inspect(&self, query: forma_lang::workflow::InspectQuery<'_>) -> Result<String, String> {
        forma_lang::workflow::inspect_route(&self.scene, query)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn features(
        &self,
        part: Option<&str>,
    ) -> Result<(&str, &forma_core::MeshFeatures), String> {
        self.scene
            .features(part)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn tx(&mut self, action: forma_lang::workflow::TxAction<'_>) -> Result<String, String> {
        let is_reset = matches!(action, forma_lang::workflow::TxAction::Reset);
        let out = forma_lang::workflow::tx_dispatch(&mut self.scene, action)
            .map_err(|e| format!("[CHECK] {e}"))?;
        if is_reset {
            // `tx_dispatch(Reset)` rebuilds `Scene::new()`; re-apply the sandbox.
            self.scene = new_sandboxed_forma_scene();
        }
        Ok(out)
    }

    /// Export the active part or whole scene to a native Blender `.blend` file via Blender CLI
    /// (`BLENDER_BIN` / `blender` on PATH), mirroring upstream `forma export --scene x.blend`.
    pub fn export_blend_to_path(
        &mut self,
        part: Option<&str>,
        is_scene: bool,
        out_abs: &std::path::Path,
    ) -> Result<usize, String> {
        forma_lang::session::export_scene_blend_to_path(&mut self.scene, part, is_scene, out_abs)
    }

    /// Snapshot the sandboxed session scene as a `forma-print` input (no filesystem loading).
    pub fn print_input(&self, label: &str) -> Result<forma_print::LoadedInput, String> {
        if self.scene.part_names().is_empty() {
            return Err("[CHECK] Forma session has no parts to print".into());
        }
        Ok(forma_print::LoadedInput {
            source_label: label.to_string(),
            is_sculta_source: true,
            mesh_unit: None,
            geometry: forma_print::LoadedGeometry::Scene(self.scene.clone()),
        })
    }

    pub fn export_target(
        &mut self,
        target: forma_lang::workflow::ExportTarget<'_>,
    ) -> Result<(String, Vec<u8>, Option<String>), String> {
        forma_lang::workflow::export_target_bytes(&mut self.scene, target)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn begin_transaction(&mut self) -> SceneTransaction {
        self.scene.begin_transaction()
    }

    pub fn commit_transaction(&mut self, tx: SceneTransaction) {
        self.scene.commit_transaction(tx);
    }

    pub fn abort_transaction(&mut self, tx: SceneTransaction) {
        self.scene.abort_transaction(tx);
    }

    /// Executes a fallible batch of operations inside a copy-on-write transaction,
    /// rolling back automatically if any step fails.
    pub fn run_transactional<F, T>(&mut self, f: F) -> Result<T, String>
    where
        F: FnOnce(&mut Scene) -> Result<T, String>,
    {
        forma_lang::session::run_scene_tx(&mut self.scene, f)
    }
}

// ---------------------------------------------------------------------------
// Persistent per-workspace Forma sessions (single-path replacement for the
// stateful `forma-mcp` stdio session). Keyed by canonical workspace root so
// `forma_pipe` / `forma_tx` / `forma_inspect` / `forma_export` share one scene
// across tool calls without any second process.
// ---------------------------------------------------------------------------

static FORMA_WORKSPACE_SESSIONS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, FormaSceneSession>>,
> = std::sync::OnceLock::new();

fn forma_workspace_key(workspace_root: &std::path::Path) -> Result<String, String> {
    let canon = std::fs::canonicalize(workspace_root)
        .map_err(|e| format!("[CHECK] invalid workspace root: {e}"))?;
    Ok(canon.to_string_lossy().to_string())
}

/// Run `f` against the persistent sandboxed Forma session of `workspace_root`
/// (created on first use).
pub fn with_workspace_forma_session<R>(
    workspace_root: &std::path::Path,
    f: impl FnOnce(&mut FormaSceneSession) -> R,
) -> Result<R, String> {
    let key = forma_workspace_key(workspace_root)?;
    let map = FORMA_WORKSPACE_SESSIONS.get_or_init(|| std::sync::Mutex::new(Default::default()));
    let mut guard = map
        .lock()
        .map_err(|_| "[CHECK] Forma session registry poisoned".to_string())?;
    let sess = guard.entry(key).or_default();
    Ok(f(sess))
}

// ---------------------------------------------------------------------------
// forma-print surface (single-path replacement for `forma-print` CLI/MCP:
// print_check / print_prep / print_export / print_profiles).
// ---------------------------------------------------------------------------

/// Resolved printable job: geometry already scaled to millimetres + printer/material profiles.
pub struct FormaPrintJob {
    pub loaded_mm: forma_print::LoadedInput,
    pub unit_scale: forma_print::UnitScale,
    pub printer: &'static forma_print::PrinterProfile,
    pub material: &'static forma_print::MaterialProfile,
}

/// Output of [`FormaPrintJob::prep`] / [`FormaPrintJob::export`].
pub struct FormaPrintArtifacts {
    pub summary: serde_json::Value,
    pub output_bytes: Option<Vec<u8>>,
    pub heatmap_png: Option<Vec<u8>>,
}

fn forma_print_profiles_for(
    printer_id: Option<&str>,
    material_id: Option<&str>,
) -> Result<
    (
        &'static forma_print::PrinterProfile,
        &'static forma_print::MaterialProfile,
    ),
    String,
> {
    let pid = printer_id.unwrap_or(forma_print::DEFAULT_PRINTER_ID);
    let printer = forma_print::get_printer(pid)
        .ok_or_else(|| format!("[CHECK] unknown printer '{pid}'"))?;
    let material = match material_id {
        Some(mid) => forma_print::get_material(mid)
            .ok_or_else(|| format!("[CHECK] unknown material '{mid}'"))?,
        None => forma_print::default_material_for_printer(printer),
    };
    Ok((printer, material))
}

impl FormaPrintJob {
    /// Build a print job from an already-loaded `forma-print` input (session scene or mesh bytes).
    pub fn resolve(
        loaded: forma_print::LoadedInput,
        unit: Option<&str>,
        scale: Option<f64>,
        printer_id: Option<&str>,
        material_id: Option<&str>,
    ) -> Result<Self, String> {
        let (printer, material) = forma_print_profiles_for(printer_id, material_id)?;
        let unit_mode = match unit {
            Some(u) => forma_print::UnitMode::parse(u).map_err(|e| format!("[CHECK] {e}"))?,
            None => forma_print::UnitMode::Auto,
        };
        let unit_scale = loaded
            .resolve_units_and_scale(unit_mode, scale)
            .map_err(|e| format!("[CHECK] {e}"))?;
        let loaded_mm = loaded
            .try_scaled_to_mm(unit_scale.scale_to_mm)
            .map_err(|e| format!("[CHECK] {e}"))?;
        Ok(Self {
            loaded_mm,
            unit_scale,
            printer,
            material,
        })
    }

    /// Build a print job from workspace mesh bytes (`.glb`/`.obj`/`.stl`).
    pub fn from_mesh_bytes(
        bytes: &[u8],
        ext: &str,
        label: &str,
        unit: Option<&str>,
        scale: Option<f64>,
        printer_id: Option<&str>,
        material_id: Option<&str>,
    ) -> Result<Self, String> {
        let loaded = forma_print::load_mesh_bytes(bytes, ext, label)
            .map_err(|e| format!("[CHECK] {e}"))?;
        Self::resolve(loaded, unit, scale, printer_id, material_id)
    }

    fn base_summary(&self, report: &forma_print::DfmReport, parts: usize) -> serde_json::Value {
        serde_json::json!({
            "printerId": self.printer.id,
            "materialId": self.material.id,
            "parts": parts,
            "unitScale": self.unit_scale,
            "report": report,
        })
    }

    /// `print_check`: 9-check DFM audit + optional diagnostic heatmap PNG.
    pub fn check(&self, heatmap_size: Option<usize>) -> Result<FormaPrintArtifacts, String> {
        let report = self.loaded_mm.audit(
            self.printer,
            self.material,
            &forma_print::DfmOptions::default(),
        );
        let heatmap_png = match heatmap_size {
            Some(sz) => Some(
                self.loaded_mm
                    .render_heatmap_png(&report, sz.clamp(64, 2048))
                    .map_err(|e| format!("[CHECK] {e}"))?,
            ),
            None => None,
        };
        Ok(FormaPrintArtifacts {
            summary: self.base_summary(&report, self.loaded_mm.part_count()),
            output_bytes: None,
            heatmap_png,
        })
    }

    /// `print_prep`: auto-orient + re-audit, optionally exporting the oriented geometry
    /// (`3mf|step|stl|obj|glb`) and a heatmap of the winning orientation.
    pub fn prep(
        &self,
        out_ext: Option<&str>,
        heatmap_size: Option<usize>,
    ) -> Result<FormaPrintArtifacts, String> {
        let (oriented, mut orient_res) = self
            .loaded_mm
            .auto_orient_mm(
                self.printer,
                self.material,
                &forma_print::DfmOptions::default(),
            )
            .map_err(|e| format!("[CHECK] {e}"))?;
        let output_bytes = match out_ext {
            Some(ext) => {
                let opts = forma_print::Export3mfOptions {
                    part_name: oriented.source_label.clone(),
                    scale_to_mm: 1.0,
                    ..Default::default()
                };
                Some(
                    oriented
                        .export_to_format_bytes(ext, self.printer, self.material, &opts)
                        .map_err(|e| format!("[CHECK] {e}"))?,
                )
            }
            None => None,
        };
        let heatmap_png = match heatmap_size {
            Some(sz) => Some(
                oriented
                    .render_heatmap_png(&orient_res.report, sz.clamp(64, 2048))
                    .map_err(|e| format!("[CHECK] {e}"))?,
            ),
            None => None,
        };
        let top: Vec<forma_print::OrientCandidate> =
            orient_res.candidates.drain(..).take(5).collect();
        let mut summary = self.base_summary(&orient_res.report, oriented.part_count());
        summary["rotatedFromInput"] = serde_json::json!(orient_res.rotated_from_input);
        summary["candidatesEvaluated"] = serde_json::json!(orient_res.candidates_evaluated);
        summary["best"] = serde_json::json!(orient_res.best);
        summary["topCandidates"] = serde_json::json!(top);
        Ok(FormaPrintArtifacts {
            summary,
            output_bytes,
            heatmap_png,
        })
    }

    /// `print_export`: slicer-ready export (`3mf|step|stl|obj|glb`), optionally auto-oriented.
    pub fn export(&self, ext: &str, orient: bool) -> Result<FormaPrintArtifacts, String> {
        let target = if orient {
            self.loaded_mm
                .auto_orient_mm(
                    self.printer,
                    self.material,
                    &forma_print::DfmOptions::default(),
                )
                .map_err(|e| format!("[CHECK] {e}"))?
                .0
        } else {
            self.loaded_mm.clone()
        };
        let opts = forma_print::Export3mfOptions {
            part_name: target.source_label.clone(),
            scale_to_mm: 1.0,
            ..Default::default()
        };
        let bytes = target
            .export_to_format_bytes(ext, self.printer, self.material, &opts)
            .map_err(|e| format!("[CHECK] {e}"))?;
        let bb = target.aabb();
        let sz = bb.size();
        let summary = serde_json::json!({
            "printerId": self.printer.id,
            "materialId": self.material.id,
            "format": ext.trim_start_matches('.').to_ascii_lowercase(),
            "bytes": bytes.len(),
            "oriented": orient,
            "unitScale": self.unit_scale,
            "parts": target.part_count(),
            "bboxMinMm": bb.min.to_array(),
            "bboxMaxMm": bb.max.to_array(),
            "sizeMm": sz.to_array(),
        });
        Ok(FormaPrintArtifacts {
            summary,
            output_bytes: Some(bytes),
            heatmap_png: None,
        })
    }
}

/// `print_profiles`: list printers, materials (optionally filtered by `fdm|sla|msla|sls`) and heat inserts.
pub fn forma_print_profiles(tech: Option<&str>) -> Result<serde_json::Value, String> {
    let tech = match tech {
        Some(t) => Some(forma_print::parse_tech(t).map_err(|e| format!("[CHECK] {e}"))?),
        None => None,
    };
    Ok(serde_json::json!({
        "printers": forma_print::list_printers(tech),
        "materials": forma_print::list_materials(tech),
        "heatInserts": forma_print::list_heat_inserts(),
    }))
}

/// Convert in-memory GLB bytes to a native Blender `.blend` file via Blender CLI.
pub fn forma_write_blend_from_glb(
    glb_bytes: &[u8],
    out_abs: &std::path::Path,
) -> Result<(), String> {
    if let Some(parent) = out_abs.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("[CHECK] {e}"))?;
    }
    forma_core::export::write_blend_from_glb_bytes(glb_bytes, out_abs)
        .map_err(|e| format!("[CHECK] {e}"))
}
