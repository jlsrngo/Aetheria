//! Shape Grammar & Construction Planning (Part 8/19):
//! executes shape-grammar operators directly through Forma (`PolyMesh`, `array_linear_bounded`,
//! `array_radial_ex_bounded`, `boolean_op`, `deform_simple`, `decimate_mesh`, `remesh_voxel`,
//! `unwrap_lscm`, `bevel`, `shell`, `extrude_faces`, `inset_faces`, `subsurf_catmull_clark`).

use crate::mesh::MeshData;
use crate::parametric::forma_bridge::{
    forma_bevel, forma_check_invariants, forma_decimate, forma_deform_simple, forma_extrude_faces,
    forma_inset_faces, forma_mirror_mesh, forma_radial_array, forma_remesh_voxel,
    forma_repeat_grid, forma_shell, forma_solidify_mesh, forma_subsurf_catmull_clark,
    forma_transform_mesh, forma_uv_unwrap, mesh_data_to_poly_mesh, poly_mesh_to_mesh_data,
    y_up_to_z_up,
};
use crate::parametric::generator::{enforce_mesh_budget, OperatorSpec, MAX_GENERATED_TRIS};
use forma_core::math::Vec3 as FVec3;
use forma_core::mesh::PolyMesh;
use forma_core::ops::array_linear_bounded;
use forma_core::primitives::make_box;
use glam::{Mat4, Vec3};

pub fn distribute_along_path(mesh: &MeshData, path: &[Vec3]) -> Result<MeshData, String> {
    if path.is_empty() || mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return Ok(mesh.clone());
    }
    let base = mesh_data_to_poly_mesh(mesh);
    let mut acc = PolyMesh::new();
    for p in path {
        let mut inst = base.clone();
        inst.translate(y_up_to_z_up(p.to_array()));
        acc.append_mesh(&inst);
    }
    Ok(poly_mesh_to_mesh_data(&acc))
}

/// Builds subdivided curtain-wall / window mullions directly in Forma `PolyMesh`
/// using `make_box` + `array_linear_bounded` before single boundary conversion.
pub fn facade_division_poly(
    width: f32,
    floor_height: f32,
    cols: usize,
    floors: usize,
    mullion_w: f32,
    mullion_d: f32,
) -> Result<PolyMesh, String> {
    if !width.is_finite() || width <= 0.0 || !floor_height.is_finite() || floor_height <= 0.0 {
        return Err(format!(
            "[PERIKSA] facade_division width ({width}) and floor_height ({floor_height}) must be finite > 0"
        ));
    }
    let cols = cols.clamp(1, 24);
    let floors = floors.clamp(1, 32);
    let total_h = (floor_height * floors as f32) as f64;
    let mw = mullion_w.max(0.03) as f64;
    let md = mullion_d.max(0.03) as f64;
    let w = width as f64;

    let mut acc = PolyMesh::new();

    // Vertical mullions via Forma array_linear_bounded
    let mut v_post = make_box(mw, md, total_h, 1);
    let step_x = w / cols as f64;
    v_post.translate(FVec3::new(-w * 0.5, 0.0, total_h * 0.5));
    let v_grid = array_linear_bounded(
        &v_post,
        cols + 1,
        FVec3::new(step_x, 0.0, 0.0),
        false,
        MAX_GENERATED_TRIS,
        2,
    )
    .map_err(|e| format!("[PERIKSA] {e}"))?;
    acc.append_mesh(&v_grid);

    // Horizontal transoms via Forma array_linear_bounded (slightly inset depth/thickness so edges never coincide non-manifold)
    let transom_w = w + mw * 0.92;
    let transom_d = (md * 0.82).max(0.02);
    let transom_h = (mw * 0.88).max(0.02);
    let mut h_bar = make_box(transom_w, transom_d, transom_h, 1);
    h_bar.translate(FVec3::new(0.0, 0.0, mw * 0.5));
    let h_grid = array_linear_bounded(
        &h_bar,
        floors + 1,
        FVec3::new(0.0, 0.0, floor_height as f64),
        false,
        MAX_GENERATED_TRIS,
        2,
    )
    .map_err(|e| format!("[PERIKSA] {e}"))?;
    acc.append_mesh(&h_grid);

    Ok(acc)
}

pub fn facade_division(
    width: f32,
    floor_height: f32,
    cols: usize,
    floors: usize,
    mullion_w: f32,
    mullion_d: f32,
) -> Result<MeshData, String> {
    facade_division_poly(width, floor_height, cols, floors, mullion_w, mullion_d)
        .map(|p| poly_mesh_to_mesh_data(&p))
        .map_err(|e| format!("[PERIKSA] facade_division failed: {e}"))
}

pub fn snap_to_floor(mesh: &MeshData, floor_y: f32) -> MeshData {
    if mesh.vertices.is_empty() {
        return mesh.clone();
    }
    let inv = forma_check_invariants(mesh);
    let min_y = inv.bbox_min[2] as f32;
    if !min_y.is_finite() {
        return mesh.clone();
    }
    let dy = floor_y - min_y;
    let mut out = mesh.clone();
    for v in &mut out.vertices {
        v.pos[1] += dy;
    }
    out
}

pub fn apply_operators(
    id: &str,
    mut mesh: MeshData,
    ops: &[OperatorSpec],
) -> Result<MeshData, String> {
    for op in ops {
        let arg_f32 = |k: &str, d: f32| -> f32 {
            op.args
                .get(k)
                .and_then(|v| v.as_f64())
                .map(|v| v as f32)
                .unwrap_or(d)
        };
        let arg_usize = |k: &str, d: usize| -> usize {
            op.args
                .get(k)
                .and_then(|v| v.as_u64())
                .map(|v| v as usize)
                .unwrap_or(d)
        };
        let arg_bool =
            |k: &str, d: bool| -> bool { op.args.get(k).and_then(|v| v.as_bool()).unwrap_or(d) };

        let selector_str = op
            .args
            .get("selector")
            .and_then(|v| v.as_str())
            .unwrap_or("all");

        match op.kind.trim() {
            "repeat_grid" => {
                let nx = arg_usize("nx", 1);
                let ny = arg_usize("ny", 1);
                let nz = arg_usize("nz", 1);
                let sx = arg_f32("sx", 1.0);
                let sy = arg_f32("sy", 1.0);
                let sz = arg_f32("sz", 1.0);
                mesh = forma_repeat_grid(&mesh, [nx, ny, nz], [sx, sy, sz])?;
            }
            "radial_array" => {
                let count = arg_usize("count", 6).clamp(1, 256);
                let radius = arg_f32("radius", 0.0);
                let axis = op
                    .args
                    .get("axis")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.chars().next())
                    .unwrap_or('y');
                let union_all = arg_bool("unionAll", false);
                mesh = forma_radial_array(&mesh, count, radius, axis, union_all)?;
            }
            "mirror" => {
                let mx = arg_bool("x", true);
                let my = arg_bool("y", false);
                let mz = arg_bool("z", false);
                mesh = forma_mirror_mesh(&mesh, mx, my, mz)?;
            }
            "snap_to_floor" => {
                let fy = arg_f32("floorY", 0.0);
                mesh = snap_to_floor(&mesh, fy);
            }
            "subdivide" | "subdivide_midpoint" => {
                let levels = arg_usize("levels", 1).clamp(1, 3);
                mesh = forma_subsurf_catmull_clark(&mesh, levels, Some(45.0))?;
            }
            "facade_division" => {
                let w = arg_f32("width", 4.0).max(0.5);
                let floor_h = arg_f32("floorHeight", 3.0).max(0.5);
                let cols = arg_usize("cols", 3).clamp(1, 24);
                let floors = arg_usize("floors", 2).clamp(1, 32);
                let md = arg_f32("mullionDepth", 0.12);
                let mw = arg_f32("mullionWidth", 0.12);
                let fac = facade_division_poly(w, floor_h, cols, floors, mw, md)?;
                let mut combined = mesh_data_to_poly_mesh(&mesh);
                combined.append_mesh(&fac);
                mesh = poly_mesh_to_mesh_data(&combined);
            }
            "distribute_along_path" | "along_path" => {
                let count = arg_usize("count", 4).clamp(1, 32);
                let step_z = arg_f32("stepZ", 1.5);
                let path: Vec<Vec3> = (0..count)
                    .map(|i| Vec3::new(0.0, 0.0, i as f32 * step_z))
                    .collect();
                mesh = distribute_along_path(&mesh, &path)?;
            }
            "translate" => {
                let x = arg_f32("x", 0.0);
                let y = arg_f32("y", 0.0);
                let z = arg_f32("z", 0.0);
                mesh = forma_transform_mesh(&mesh, Mat4::from_translation(Vec3::new(x, y, z)));
            }
            "scale" => {
                let sx = arg_f32("x", arg_f32("uniform", 1.0));
                let sy = arg_f32("y", arg_f32("uniform", 1.0));
                let sz = arg_f32("z", arg_f32("uniform", 1.0));
                mesh = forma_transform_mesh(&mesh, Mat4::from_scale(Vec3::new(sx, sy, sz)));
            }
            "rotate_y" => {
                let deg = arg_f32("deg", 0.0);
                mesh = forma_transform_mesh(&mesh, Mat4::from_rotation_y(deg.to_radians()));
            }
            "bevel_edges" | "bevel" => {
                let width = arg_f32("width", 0.04) as f64;
                let segs = arg_usize("segments", 1);
                mesh = forma_bevel(&mesh, selector_str, width, segs)?;
            }
            "shell_solid" | "shell" => {
                let thickness = arg_f32("thickness", 0.05) as f64;
                let open_top = arg_bool("openTop", true);
                mesh = forma_shell(&mesh, thickness, open_top)?;
            }
            "solidify_mesh" | "solidify" => {
                let thickness = arg_f32("thickness", 0.04) as f64;
                let offset = arg_f32("offset", 0.0) as f64;
                let open_top = arg_bool("openTop", false);
                mesh = forma_solidify_mesh(&mesh, thickness, offset, open_top)?;
            }
            "extrude_faces" => {
                let sel = op
                    .args
                    .get("selector")
                    .and_then(|v| v.as_str())
                    .unwrap_or("top");
                let dist = arg_f32("dist", 0.1) as f64;
                mesh = forma_extrude_faces(&mesh, sel, dist)?;
            }
            "inset_faces" => {
                let sel = op
                    .args
                    .get("selector")
                    .and_then(|v| v.as_str())
                    .unwrap_or("top");
                let amount = arg_f32("amount", 0.1) as f64;
                let depth = arg_f32("depth", 0.0) as f64;
                mesh = forma_inset_faces(&mesh, sel, amount, depth)?;
            }
            "subsurf_catmull_clark" | "subsurf" => {
                let levels = arg_usize("levels", 1);
                let crease = op.args.get("creaseDeg").and_then(|v| v.as_f64());
                mesh = forma_subsurf_catmull_clark(&mesh, levels, crease)?;
            }
            "deform_simple" | "deform" => {
                let mode = op
                    .args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("bend");
                let axis = op
                    .args
                    .get("axis")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.chars().next())
                    .unwrap_or('y');
                let angle_deg = op
                    .args
                    .get("angleDeg")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(30.0);
                let factor = op
                    .args
                    .get("factor")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.5);
                let subdivs = arg_usize("subdivs", 0);
                mesh = forma_deform_simple(&mesh, mode, axis, angle_deg, factor, subdivs)?;
            }
            "decimate" => {
                let ratio = op
                    .args
                    .get("targetRatio")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.5);
                let target_faces = op
                    .args
                    .get("targetFaces")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize);
                mesh = forma_decimate(&mesh, ratio, target_faces)?;
            }
            "remesh_voxel" | "remesh" => {
                let voxel = op
                    .args
                    .get("voxelSize")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.05);
                mesh = forma_remesh_voxel(&mesh, voxel)?;
            }
            "uv_unwrap" => {
                let angle_deg = op
                    .args
                    .get("angleDeg")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(66.0);
                let margin = arg_f32("margin", 0.02);
                let (unwrapped, _stats) = forma_uv_unwrap(&mesh, angle_deg, margin)?;
                mesh = unwrapped;
            }
            other => {
                return Err(format!(
                    "[PERIKSA] UNSUPPORTED_CAPABILITY: unknown operator '{}' on '{}'",
                    other, id
                ));
            }
        }
        enforce_mesh_budget(id, &mesh)?;
    }
    Ok(mesh)
}
