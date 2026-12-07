//! Native Forma Geometry Kernel Bridge (`core/aetheria-render/src/parametric/forma_bridge.rs`).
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

use crate::mesh::{MeshData, Vertex};
use crate::parametric::generator::MAX_GENERATED_TRIS;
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
    let res = boolean_op(&pa, &pb, op, None, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_bevel(
    mesh: &MeshData,
    selector: &str,
    width: f64,
    segments: usize,
) -> Result<MeshData, String> {
    if !width.is_finite() || width <= 0.0 {
        return Err(format!("[PERIKSA] bevel width must be > 0 (got {width})"));
    }
    let sel = EdgeSelector::parse_simple(selector).map_err(|e| format!("[PERIKSA] {e}"))?;
    let poly = mesh_data_to_poly_mesh(mesh);
    let (res, _warn) = bevel_edges_with_warning(&poly, &sel, width, segments.clamp(1, 8), 2)
        .map_err(|e| format!("[PERIKSA] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_shell(mesh: &MeshData, thickness: f64, open_top: bool) -> Result<MeshData, String> {
    let poly = mesh_data_to_poly_mesh(mesh);
    let res = shell_solid(&poly, thickness, open_top, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_extrude_faces(mesh: &MeshData, selector: &str, dist: f64) -> Result<MeshData, String> {
    if !dist.is_finite() || dist.abs() <= 1e-7 {
        return Err(format!(
            "[PERIKSA] extrude dist must be non-zero finite (got {dist})"
        ));
    }
    let sel = FaceSelector::parse_simple(selector).map_err(|e| format!("[PERIKSA] {e}"))?;
    let poly = mesh_data_to_poly_mesh(mesh);
    let res = extrude_faces(&poly, &sel, dist, None, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_inset_faces(
    mesh: &MeshData,
    selector: &str,
    amount: f64,
    depth: f64,
) -> Result<MeshData, String> {
    let sel = FaceSelector::parse_simple(selector).map_err(|e| format!("[PERIKSA] {e}"))?;
    let poly = mesh_data_to_poly_mesh(mesh);
    let res = inset_faces(&poly, &sel, amount, depth, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    Ok(poly_mesh_to_mesh_data(&res))
}

pub fn forma_subsurf_catmull_clark(
    mesh: &MeshData,
    levels: usize,
    crease_deg: Option<f64>,
) -> Result<MeshData, String> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return Err("[PERIKSA] cannot subdivide empty mesh".to_string());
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
        return Err("[PERIKSA] repeat_grid requires non-empty mesh".to_string());
    }
    let nx = counts[0].clamp(1, 32);
    let ny = counts[1].clamp(1, 32);
    let nz = counts[2].clamp(1, 32);
    if !spacing.iter().all(|v| v.is_finite()) {
        return Err("[PERIKSA] repeat_grid spacing must be finite".to_string());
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
        .map_err(|e| format!("[PERIKSA] {e}"))?;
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
        .map_err(|e| format!("[PERIKSA] {e}"))?;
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
        .map_err(|e| format!("[PERIKSA] {e}"))?;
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
        return Err("[PERIKSA] mirror_mesh requires non-empty mesh".to_string());
    }
    let mut acc = mesh_data_to_poly_mesh(mesh);
    // Aetheria X -> Forma X, Aetheria Y (up) -> Forma Z, Aetheria Z (depth) -> Forma Y
    for (enabled, axis) in [(mirror_x, 'x'), (mirror_y, 'z'), (mirror_z, 'y')] {
        if enabled {
            let mirrored = forma_ops_mirror_mesh(&acc, axis, false, 2)
                .map_err(|e| format!("[PERIKSA] {e}"))?;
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
    classify_contact(&pa, &pb, 0.01)
}

pub fn forma_check_invariants(mesh: &MeshData) -> MeshInvariants {
    let poly = mesh_data_to_poly_mesh(mesh);
    MeshInvariants::compute(&poly)
}

pub fn forma_mesh_to_glb(mesh: &MeshData) -> Result<Vec<u8>, String> {
    let poly = mesh_data_to_poly_mesh(mesh);
    write_glb_bytes(&poly, true).map_err(|e| format!("[PERIKSA] {e}"))
}

mod full_forma_bridge {
    use super::{mesh_data_to_poly_mesh, poly_mesh_to_mesh_data, y_up_to_z_up, z_up_to_y_up};
    use crate::mesh::MeshData;
    use crate::parametric::generator::MAX_GENERATED_TRIS;
    use forma_core::deform::{deform_simple, solidify_mesh};
    use forma_core::export::export_mesh_bytes_with_unit;
    use forma_core::features::extract_features;
    use forma_core::math::Vec3 as FVec3;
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
    use glam::{Mat4, Vec2, Vec3};

    /// Closed 2D contour profile in XZ/XY plane (used with Forma `make_extrude_2d` / `make_loft` / `make_sweep_advanced`).
    #[derive(Debug, Clone)]
    pub struct Profile2d {
        pub points: Vec<Vec2>,
    }

    impl Profile2d {
        pub fn rect(w: f32, d: f32) -> Self {
            let hw = (w * 0.5).max(1e-4);
            let hd = (d * 0.5).max(1e-4);
            Self {
                points: vec![
                    Vec2::new(-hw, -hd),
                    Vec2::new(hw, -hd),
                    Vec2::new(hw, hd),
                    Vec2::new(-hw, hd),
                ],
            }
        }

        pub fn rounded_rect(w: f32, d: f32, radius: f32, arc_segs: usize) -> Self {
            let hw = (w * 0.5).max(1e-4);
            let hd = (d * 0.5).max(1e-4);
            let r = radius.clamp(0.0, hw.min(hd) * 0.49);
            if r < 1e-4 {
                return Self::rect(w, d);
            }
            let segs = arc_segs.clamp(1, 16);
            let corners = [
                (hw - r, hd - r, 0.0_f32),
                (-hw + r, hd - r, std::f32::consts::FRAC_PI_2),
                (-hw + r, -hd + r, std::f32::consts::PI),
                (hw - r, -hd + r, 3.0 * std::f32::consts::FRAC_PI_2),
            ];
            let mut pts = Vec::with_capacity(corners.len() * (segs + 1));
            for (cx, cy, a0) in corners {
                for i in 0..=segs {
                    let a = a0 + std::f32::consts::FRAC_PI_2 * (i as f32) / (segs as f32);
                    pts.push(Vec2::new(cx + a.cos() * r, cy + a.sin() * r));
                }
            }
            Self { points: pts }
        }

        pub fn circle(radius: f32, segs: usize) -> Self {
            Self::regular_polygon(radius, segs.clamp(6, 64))
        }

        pub fn regular_polygon(radius: f32, sides: usize) -> Self {
            let r = radius.max(1e-4);
            let s = sides.clamp(3, 64);
            let points = (0..s)
                .map(|i| {
                    let a = std::f32::consts::TAU * (i as f32) / (s as f32);
                    Vec2::new(a.cos() * r, a.sin() * r)
                })
                .collect();
            Self { points }
        }

        pub fn as_f64_pairs(&self) -> Vec<(f64, f64)> {
            self.points
                .iter()
                .map(|p| (p.x as f64, p.y as f64))
                .collect()
        }
    }

    pub fn quat_from_euler_deg(deg: [f32; 3]) -> glam::Quat {
        glam::Quat::from_euler(
            glam::EulerRot::YXZ,
            deg[1].to_radians(),
            deg[0].to_radians(),
            deg[2].to_radians(),
        )
    }

    pub fn sample_catmull_rom(ctrl: &[Vec3], samples_per_seg: usize) -> Vec<Vec3> {
        if ctrl.len() < 2 {
            return ctrl.to_vec();
        }
        let sps = samples_per_seg.clamp(1, 32);
        let mut out = Vec::with_capacity((ctrl.len() - 1) * sps + 1);
        for i in 0..ctrl.len() - 1 {
            let p0 = ctrl[i.saturating_sub(1)];
            let p1 = ctrl[i];
            let p2 = ctrl[i + 1];
            let p3 = ctrl[(i + 2).min(ctrl.len() - 1)];
            for s in 0..sps {
                let t = (s as f32) / (sps as f32);
                let t2 = t * t;
                let t3 = t2 * t;
                let p = 0.5
                    * ((2.0 * p1)
                        + (-p0 + p2) * t
                        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
                        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3);
                out.push(p);
            }
        }
        if let Some(last) = ctrl.last().copied() {
            out.push(last);
        }
        out
    }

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

    pub fn forma_translate_y_up(poly: &mut PolyMesh, pos: Vec3) {
        if pos.length_squared() > 0.0 {
            poly.translate(y_up_to_z_up(pos.to_array()));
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

    pub fn forma_merge_meshes(parts: &[MeshData]) -> MeshData {
        let mut acc = PolyMesh::new();
        for p in parts {
            if !p.vertices.is_empty() && !p.indices.is_empty() {
                acc.append_mesh(&mesh_data_to_poly_mesh(p));
            }
        }
        poly_mesh_to_mesh_data(&acc)
    }

    pub fn forma_radial_array(
        mesh: &MeshData,
        count: usize,
        radius: f32,
        axis: char,
        union_all: bool,
    ) -> Result<MeshData, String> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err("[PERIKSA] radial_array requires non-empty mesh".into());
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
        .map_err(|e| format!("[PERIKSA] {e}"))?;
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
            return Err("[PERIKSA] deform_simple requires non-empty mesh".into());
        }
        let poly = mesh_data_to_poly_mesh(mesh);
        let forma_axis = match axis.to_ascii_lowercase() {
            'y' => 'z',
            'z' => 'y',
            other => other,
        };
        let res = deform_simple(&poly, mode, forma_axis, angle_deg, factor, subdivs, 2)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&res))
    }

    pub fn forma_solidify_mesh(
        mesh: &MeshData,
        thickness: f64,
        offset: f64,
        open_top: bool,
    ) -> Result<MeshData, String> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err("[PERIKSA] solidify_mesh requires non-empty mesh".into());
        }
        let poly = mesh_data_to_poly_mesh(mesh);
        let res = solidify_mesh(&poly, thickness, offset, open_top, 2)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&res))
    }

    pub fn forma_decimate(
        mesh: &MeshData,
        target_ratio: f64,
        target_faces: Option<usize>,
    ) -> Result<MeshData, String> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err("[PERIKSA] decimate requires non-empty mesh".into());
        }
        let poly = mesh_data_to_poly_mesh(mesh);
        let res = decimate_mesh(&poly, target_ratio, target_faces, 2)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&res))
    }

    pub fn forma_remesh_voxel(mesh: &MeshData, voxel_size: f64) -> Result<MeshData, String> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err("[PERIKSA] remesh_voxel requires non-empty mesh".into());
        }
        let poly = mesh_data_to_poly_mesh(mesh);
        let res = remesh_voxel(&poly, voxel_size, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&res))
    }

    pub fn forma_uv_unwrap(
        mesh: &MeshData,
        angle_deg: f64,
        margin: f32,
    ) -> Result<(MeshData, UvStats), String> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err("[PERIKSA] uv_unwrap requires non-empty mesh".into());
        }
        let mut poly = mesh_data_to_poly_mesh(mesh);
        let stats =
            unwrap_lscm(&mut poly, angle_deg, margin).map_err(|e| format!("[PERIKSA] {e}"))?;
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
            "png" => render_quad_png_bytes(&poly, 256).map_err(|e| format!("[PERIKSA] {e}")),
            "svg" => render_blueprint_svg_string_with_unit(&poly, "AETHERIA PART", unit)
                .map(|s| s.into_bytes())
                .map_err(|e| format!("[PERIKSA] {e}")),
            "3mf" => {
                let pid = printer_id.unwrap_or(DEFAULT_PRINTER_ID);
                let printer =
                    get_printer(pid).ok_or_else(|| format!("[PERIKSA] unknown printer '{pid}'"))?;
                let material = default_material_for_printer(printer);
                let opts = Export3mfOptions {
                    scale_to_mm: unit.meters_per_unit() * 1000.0,
                    include_thumbnail: false,
                    ..Default::default()
                };
                export_3mf_bytes(&poly, printer, material, &opts)
                    .map_err(|e| format!("[PERIKSA] {e}"))
            }
            other => export_mesh_bytes_with_unit(&poly, other, unit)
                .map_err(|e| format!("[PERIKSA] {e}")),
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

    pub fn forma_dfm_audit_bytes(
        bytes: &[u8],
        input_format: &str,
        yup: Option<bool>,
        printer_id: Option<&str>,
        material_id: Option<&str>,
    ) -> Result<DfmReport, String> {
        let poly = forma_core::import::import_mesh_bytes_with_opts(bytes, input_format, yup)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        forma_dfm_audit_poly(&poly, printer_id, material_id)
    }

    fn forma_dfm_audit_poly(
        poly: &PolyMesh,
        printer_id: Option<&str>,
        material_id: Option<&str>,
    ) -> Result<DfmReport, String> {
        let pid = printer_id.unwrap_or(DEFAULT_PRINTER_ID);
        let printer =
            get_printer(pid).ok_or_else(|| format!("[PERIKSA] unknown printer '{pid}'"))?;
        let material = if let Some(mid) = material_id {
            get_material(mid).ok_or_else(|| format!("[PERIKSA] unknown material '{mid}'"))?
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
            .map_err(|e| format!("[PERIKSA] {e}"))
    }

    pub fn forma_inspect_slice_and_uv_bytes(
        bytes: &[u8],
        input_format: &str,
        yup: Option<bool>,
        layers: usize,
    ) -> Result<(SliceabilityReport, UvLayoutAudit), String> {
        let poly = forma_core::import::import_mesh_bytes_with_opts(bytes, input_format, yup)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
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
            .map_err(|e| format!("[PERIKSA] candidate import: {e}"))?;
        let reference = forma_core::import::import_mesh_bytes(ref_bytes, ref_ext)
            .map_err(|e| format!("[PERIKSA] reference import: {e}"))?;
        Ok(verify_mesh_against_reference(&cand, &reference, options))
    }

    pub fn forma_verify_against_reference(
        cand: &MeshData,
        reference: &MeshData,
        options: &VerifyOptions,
    ) -> VerifyResult {
        let p_cand = mesh_data_to_poly_mesh(cand);
        let p_ref = mesh_data_to_poly_mesh(reference);
        verify_mesh_against_reference(&p_cand, &p_ref, options)
    }

    pub fn forma_check_sliceability(mesh: &MeshData, layers: usize) -> SliceabilityReport {
        let poly = mesh_data_to_poly_mesh(mesh);
        check_sliceability(&poly, layers)
    }

    pub fn forma_audit_uv_layout(mesh: &MeshData) -> UvLayoutAudit {
        let poly = mesh_data_to_poly_mesh(mesh);
        verify_uv_layout(&poly)
    }

    pub fn forma_process_mesh_bytes(
        req: MeshProcessRequest<'_>,
    ) -> Result<MeshProcessResult, String> {
        process_mesh_bytes(req).map_err(|e| format!("[PERIKSA] {e}"))
    }

    pub fn forma_eval_pipe_script(
        script: &str,
        dialect: Dialect,
        strict: bool,
    ) -> Result<
        (
            crate::parametric::forma_bridge::FormaSceneSession,
            EvalCritiqueResult,
        ),
        String,
    > {
        let mut session = crate::parametric::forma_bridge::FormaSceneSession::new();
        let res = eval_with_critique(&mut session.scene, dialect, script, strict)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok((session, res))
    }

    pub fn forma_poly_scale_y_up(poly: &mut PolyMesh, sx: f64, sy: f64, sz: f64) {
        // Y-up (x, y, z) maps to Forma Z-up (x, z, y) scales.
        poly.scale(FVec3::new(sx, sz, sy));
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

    pub fn forma_prim_sphere(radius: f32, u_segs: u32, v_segs: u32) -> MeshData {
        let poly = forma_core::primitives::make_sphere(
            radius.max(1e-4) as f64,
            u_segs.max(4) as usize,
            v_segs.max(6) as usize,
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

    pub fn forma_prim_cone(r_bot: f32, r_top: f32, height: f32, segs: u32) -> MeshData {
        let poly = forma_core::primitives::make_cone(
            r_bot.max(0.0) as f64,
            r_top.max(0.0) as f64,
            height.max(1e-4) as f64,
            segs.max(3) as usize,
            1,
        );
        poly_mesh_to_mesh_data(&poly)
    }

    pub fn forma_prim_torus(
        major_r: f32,
        minor_r: f32,
        major_segs: usize,
        minor_segs: usize,
    ) -> MeshData {
        let poly = forma_core::primitives::make_torus(
            major_r.max(1e-3) as f64,
            minor_r.max(1e-4) as f64,
            major_segs.clamp(6, 64),
            minor_segs.clamp(4, 32),
            1,
        );
        poly_mesh_to_mesh_data(&poly)
    }

    pub fn forma_extrude_profile(profile: &Profile2d, height: f32) -> Result<MeshData, String> {
        let poly = forma_core::primitives::make_extrude_2d(
            &profile.as_f64_pairs(),
            0.0,
            height.max(1e-4) as f64,
            1,
        )
        .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&poly))
    }

    pub fn forma_revolve_profile(
        profile_ry: &[(f32, f32)],
        segs: usize,
    ) -> Result<MeshData, String> {
        let pts: Vec<(f64, f64)> = profile_ry
            .iter()
            .map(|&(r, y)| (r.max(0.0) as f64, y as f64))
            .collect();
        let poly = forma_core::primitives::make_revolve(&pts, segs.clamp(6, 128), 1)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&poly))
    }

    pub fn forma_sweep_along_path(
        profile: &Profile2d,
        path_yup: &[Vec3],
        cap_ends: bool,
    ) -> Result<MeshData, String> {
        let path_z: Vec<FVec3> = path_yup
            .iter()
            .map(|p| y_up_to_z_up(p.to_array()))
            .collect();
        let poly = forma_core::curves::make_sweep_advanced(
            &profile.as_f64_pairs(),
            &path_z,
            1.0,
            0.0,
            !cap_ends,
            1,
        )
        .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&poly))
    }

    pub fn forma_loft_profiles(
        sections: &[(&Profile2d, Mat4)],
        cap_ends: bool,
    ) -> Result<MeshData, String> {
        let forma_sections: Vec<(f64, Vec<(f64, f64)>)> = sections
            .iter()
            .map(|(prof, mat)| {
                let mut z_sum = 0.0_f64;
                let mut ring = Vec::with_capacity(prof.points.len());
                for pt in &prof.points {
                    let p_yup = mat.transform_point3(Vec3::new(pt.x, 0.0, pt.y));
                    let p_zup = y_up_to_z_up(p_yup.to_array());
                    z_sum += p_zup.z;
                    ring.push((p_zup.x, p_zup.y));
                }
                let z_avg = z_sum / (prof.points.len().max(1) as f64);
                (z_avg, ring)
            })
            .collect();
        let segs = sections
            .iter()
            .map(|(p, _)| p.points.len())
            .max()
            .unwrap_or(16)
            .clamp(8, 64);
        let poly = forma_core::primitives::make_loft_ext(
            &forma_sections,
            segs,
            if cap_ends { 0.0 } else { 0.02 },
            true,
            1,
        )
        .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&poly))
    }

    /// Deterministic organic cloth-fold displacement via Forma Core's 3D procedural noise deformer.
    pub fn forma_cloth_folds_mesh(
        mesh: &MeshData,
        amp: f32,
        freq: f32,
    ) -> Result<MeshData, String> {
        if amp <= 1e-6 {
            return Ok(mesh.clone());
        }
        let poly = mesh_data_to_poly_mesh(mesh);
        let deformed = forma_core::deform::deform_noise(
            &poly,
            (freq as f64).max(0.5),
            amp as f64,
            2,
            42,
            0,
            1,
        )
        .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&deformed))
    }

    /// Deterministic taper + twist ribbon deformation via Forma Core's `deform_simple` (`taper` + `twist`).
    pub fn forma_curve_ribbon_mesh(
        mesh: &MeshData,
        width_taper: f32,
        twist_deg: f32,
    ) -> Result<MeshData, String> {
        let mut poly = mesh_data_to_poly_mesh(mesh);
        if width_taper.abs() > 1e-6 {
            let factor = (1.0 - width_taper).clamp(0.05, 2.0) as f64;
            poly = forma_core::deform::deform_simple(&poly, "taper", 'z', 0.0, factor, 2, 1)
                .map_err(|e| format!("[PERIKSA] {e}"))?;
        }
        if twist_deg.abs() > 1e-6 {
            poly =
                forma_core::deform::deform_simple(&poly, "twist", 'z', twist_deg as f64, 1.0, 2, 2)
                    .map_err(|e| format!("[PERIKSA] {e}"))?;
        }
        Ok(poly_mesh_to_mesh_data(&poly))
    }

    /// Deterministic radial cylindrical shrinkwrap delegated directly to `forma_core::enhanced::surfaces`.
    pub fn forma_radial_shrinkwrap_mesh(
        mesh: &MeshData,
        target_radius: f32,
        offset: f32,
    ) -> Result<MeshData, String> {
        let poly = mesh_data_to_poly_mesh(mesh);
        let min_r = (target_radius + offset).max(1e-4) as f64;
        let wrapped = forma_core::enhanced::surfaces::deform_cylindrical_shrinkwrap(&poly, min_r);
        Ok(poly_mesh_to_mesh_data(&wrapped))
    }
}

pub use full_forma_bridge::*;

/// Maximum Forma-Pipe/Compact script size (64 KiB) accepted from untrusted LLM inputs.
pub const MAX_FORMA_SCRIPT_BYTES: usize = 65_536;

/// Canonical sandboxed `forma_core::Scene` constructor for all non-test Aetheria code.
/// Disables arbitrary filesystem imports (`allow_fs_import = false`).
pub fn new_sandboxed_forma_scene() -> Scene {
    let mut scene = Scene::new();
    scene.kernel_profile = forma_core::KernelProfile::Enhanced;
    scene.allow_fs_import = false;
    scene.fs_import_root = None;
    scene
}

/// Transactional modeling session backed by `forma_core::Scene` with copy-on-write rollback.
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

    /// Safely loads a workspace-relative mesh asset into memory after verifying no `..` traversal
    /// and no symlink escape outside `workspace_root`.
    pub fn insert_workspace_asset(
        &mut self,
        workspace_root: &std::path::Path,
        rel_path: &str,
    ) -> Result<(), String> {
        let trimmed = rel_path.trim();
        if trimmed.is_empty()
            || trimmed.contains("..")
            || std::path::Path::new(trimmed).is_absolute()
        {
            return Err(format!(
                "[PERIKSA] asset path '{}' escapes isolated workspace",
                rel_path
            ));
        }
        let canon_root = std::fs::canonicalize(workspace_root)
            .map_err(|e| format!("[PERIKSA] invalid workspace root: {e}"))?;
        let canon_file = std::fs::canonicalize(workspace_root.join(trimmed))
            .map_err(|e| format!("[PERIKSA] cannot resolve asset '{}': {e}", trimmed))?;
        if !canon_file.starts_with(&canon_root) {
            return Err(format!(
                "[PERIKSA] symlink/path '{}' escapes isolated workspace",
                rel_path
            ));
        }
        let bytes = std::fs::read(&canon_file)
            .map_err(|e| format!("[PERIKSA] failed reading asset '{}': {e}", trimmed))?;
        self.scene.insert_asset(trimmed, bytes);
        Ok(())
    }

    pub fn insert_mesh(&mut self, name: &str, mesh: &MeshData) -> Result<MeshInvariants, String> {
        let poly = mesh_data_to_poly_mesh(mesh);
        self.scene
            .set_part(name, poly)
            .map_err(|e| format!("[PERIKSA] {e}"))
    }

    pub fn set_poly_part(&mut self, name: &str, poly: PolyMesh) -> Result<MeshInvariants, String> {
        self.scene
            .set_part(name, poly)
            .map_err(|e| format!("[PERIKSA] {e}"))
    }

    pub fn get_poly_part(&self, name: &str) -> Result<std::sync::Arc<PolyMesh>, String> {
        self.scene
            .get_part(name)
            .cloned()
            .map_err(|e| format!("[PERIKSA] {e}"))
    }

    pub fn export_mesh(&self, name: &str) -> Result<MeshData, String> {
        let poly = self
            .scene
            .get_part(name)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(poly))
    }

    pub fn export_merged_scene_mesh(&self) -> Result<MeshData, String> {
        let poly = self
            .scene
            .merged_scene_mesh()
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        Ok(poly_mesh_to_mesh_data(&poly))
    }

    pub fn export_scene_glb_bytes(&self) -> Result<Vec<u8>, String> {
        self.scene
            .export_scene_glb_bytes(true)
            .map_err(|e| format!("[PERIKSA] {e}"))
    }

    pub fn export_scene_preview_png_bytes(&self, size: usize) -> Result<Vec<u8>, String> {
        let poly = self
            .scene
            .merged_scene_mesh()
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        forma_core::render::render_quad_png_bytes(&poly, size).map_err(|e| format!("[PERIKSA] {e}"))
    }

    pub fn eval_script(
        &mut self,
        dialect: forma_lang::Dialect,
        code: &str,
        strict: bool,
    ) -> Result<forma_lang::workflow::EvalCritiqueResult, String> {
        if code.len() > MAX_FORMA_SCRIPT_BYTES {
            return Err(format!(
                "[PERIKSA] Forma script ({} bytes) exceeds 64 KiB sandbox limit ({MAX_FORMA_SCRIPT_BYTES} bytes)",
                code.len()
            ));
        }
        let tx = self.scene.begin_transaction();
        let res = match forma_lang::workflow::eval_with_critique(
            &mut self.scene,
            dialect,
            code,
            strict,
        ) {
            Ok(r) => r,
            Err(e) => {
                // Persistent sessions must never keep partial state from a failed script.
                self.scene.abort_transaction(tx);
                return Err(format!("[PERIKSA] {e}"));
            }
        };
        let total_tris: usize = res.observation.parts.iter().map(|p| p.1.tris).sum();
        if total_tris > crate::parametric::generator::MAX_GENERATED_TRIS {
            self.scene.abort_transaction(tx);
            return Err(format!(
                "[PERIKSA] Forma script output ({total_tris} tris) exceeds MAX_GENERATED_TRIS ({})",
                crate::parametric::generator::MAX_GENERATED_TRIS
            ));
        }
        self.scene.commit_transaction(tx);
        Ok(res)
    }

    pub fn inspect(&self, query: forma_lang::workflow::InspectQuery<'_>) -> Result<String, String> {
        forma_lang::workflow::inspect_route(&self.scene, query)
            .map_err(|e| format!("[PERIKSA] {e}"))
    }

    pub fn features(
        &self,
        part: Option<&str>,
    ) -> Result<(&str, &forma_core::MeshFeatures), String> {
        self.scene
            .features(part)
            .map_err(|e| format!("[PERIKSA] {e}"))
    }

    pub fn tx(&mut self, action: forma_lang::workflow::TxAction<'_>) -> Result<String, String> {
        let is_reset = matches!(action, forma_lang::workflow::TxAction::Reset);
        let out = forma_lang::workflow::tx_dispatch(&mut self.scene, action)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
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
        let glb = if is_scene {
            self.scene
                .export_scene_glb_bytes(true)
                .map_err(|e| format!("[PERIKSA] {e}"))?
        } else {
            let mesh = self
                .scene
                .merged_mesh(part)
                .map_err(|e| format!("[PERIKSA] {e}"))?;
            self.scene
                .export_mesh_bytes(&mesh, "glb")
                .map_err(|e| format!("[PERIKSA] {e}"))?
        };
        forma_core::export::write_blend_from_glb_bytes(&glb, out_abs)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        self.scene.mark_exported();
        let len = std::fs::metadata(out_abs)
            .map_err(|e| format!("[PERIKSA] .blend not written: {e}"))?
            .len() as usize;
        Ok(len)
    }

    /// Snapshot the sandboxed session scene as a `forma-print` input (no filesystem loading).
    pub fn print_input(&self, label: &str) -> Result<forma_print::LoadedInput, String> {
        if self.scene.part_names().is_empty() {
            return Err("[PERIKSA] Forma session has no parts to print".into());
        }
        Ok(forma_print::LoadedInput {
            source_label: label.to_string(),
            is_forma_source: true,
            geometry: forma_print::LoadedGeometry::Scene(self.scene.clone()),
        })
    }

    pub fn export_target(
        &mut self,
        target: forma_lang::workflow::ExportTarget<'_>,
    ) -> Result<(String, Vec<u8>, Option<String>), String> {
        forma_lang::workflow::export_target_bytes(&mut self.scene, target)
            .map_err(|e| format!("[PERIKSA] {e}"))
    }

    pub fn dfm_audit_scene(
        &self,
        printer_id: Option<&str>,
        material_id: Option<&str>,
    ) -> Result<forma_print::DfmReport, String> {
        let pid = printer_id.unwrap_or(forma_print::DEFAULT_PRINTER_ID);
        let printer = forma_print::get_printer(pid)
            .ok_or_else(|| format!("[PERIKSA] unknown printer '{pid}'"))?;
        let material = if let Some(mid) = material_id {
            forma_print::get_material(mid)
                .ok_or_else(|| format!("[PERIKSA] unknown material '{mid}'"))?
        } else {
            forma_print::default_material_for_printer(printer)
        };
        Ok(forma_print::audit_scene(
            &self.scene,
            printer,
            material,
            &forma_print::DfmOptions::default(),
        ))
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
        let tx = self.scene.begin_transaction();
        match f(&mut self.scene) {
            Ok(v) => {
                self.scene.commit_transaction(tx);
                Ok(v)
            }
            Err(e) => {
                self.scene.abort_transaction(tx);
                Err(e)
            }
        }
    }

    pub fn apply_boolean_tx(
        &mut self,
        target: &str,
        tool: &str,
        op: BoolOp,
        keep_tool: bool,
    ) -> Result<MeshInvariants, String> {
        self.run_transactional(|scene| {
            scene
                .boolean_parts(target, tool, op, keep_tool)
                .map_err(|e| format!("[PERIKSA] {e}"))
        })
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
        .map_err(|e| format!("[PERIKSA] invalid workspace root: {e}"))?;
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
        .map_err(|_| "[PERIKSA] Forma session registry poisoned".to_string())?;
    let sess = guard.entry(key).or_default();
    Ok(f(sess))
}

/// Drop the persistent Forma session of `workspace_root` (no-op if absent).
pub fn drop_workspace_forma_session(workspace_root: &std::path::Path) -> Result<bool, String> {
    let key = forma_workspace_key(workspace_root)?;
    let Some(map) = FORMA_WORKSPACE_SESSIONS.get() else {
        return Ok(false);
    };
    let mut guard = map
        .lock()
        .map_err(|_| "[PERIKSA] Forma session registry poisoned".to_string())?;
    Ok(guard.remove(&key).is_some())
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
        .ok_or_else(|| format!("[PERIKSA] unknown printer '{pid}'"))?;
    let material = match material_id {
        Some(mid) => forma_print::get_material(mid)
            .ok_or_else(|| format!("[PERIKSA] unknown material '{mid}'"))?,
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
            Some(u) => forma_print::UnitMode::parse(u).map_err(|e| format!("[PERIKSA] {e}"))?,
            None => forma_print::UnitMode::Auto,
        };
        let unit_scale = loaded
            .resolve_units_and_scale(unit_mode, scale)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
        let loaded_mm = loaded
            .try_scaled_to_mm(unit_scale.scale_to_mm)
            .map_err(|e| format!("[PERIKSA] {e}"))?;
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
            .map_err(|e| format!("[PERIKSA] {e}"))?;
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
                    .map_err(|e| format!("[PERIKSA] {e}"))?,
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
            .map_err(|e| format!("[PERIKSA] {e}"))?;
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
                        .map_err(|e| format!("[PERIKSA] {e}"))?,
                )
            }
            None => None,
        };
        let heatmap_png = match heatmap_size {
            Some(sz) => Some(
                oriented
                    .render_heatmap_png(&orient_res.report, sz.clamp(64, 2048))
                    .map_err(|e| format!("[PERIKSA] {e}"))?,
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
                .map_err(|e| format!("[PERIKSA] {e}"))?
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
            .map_err(|e| format!("[PERIKSA] {e}"))?;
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
        Some(t) => Some(forma_print::parse_tech(t).map_err(|e| format!("[PERIKSA] {e}"))?),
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
        std::fs::create_dir_all(parent).map_err(|e| format!("[PERIKSA] {e}"))?;
    }
    forma_core::export::write_blend_from_glb_bytes(glb_bytes, out_abs)
        .map_err(|e| format!("[PERIKSA] {e}"))
}
