//! Shape Grammar & Construction Planning (Part 8/19):
//! `repeat_grid`, `mirror`, `along_path`, `inset`, `facade_division`, `snap_to_floor`,
//! and declarative `OperatorSpec` execution on `MeshData`.

use crate::mesh::MeshData;
use crate::parametric::forma_bridge::{
    forma_bevel, forma_extrude_faces, forma_inset_faces, forma_shell, forma_subsurf_catmull_clark,
};
use crate::parametric::generator::{enforce_mesh_budget, OperatorSpec};
use crate::parametric::geometry_core::{
    merge_meshes, prim_box, subdivide_midpoint, transform_mesh,
};
use glam::{Mat4, Quat, Vec3};

pub fn repeat_grid(
    mesh: &MeshData,
    counts: [usize; 3],
    spacing: [f32; 3],
) -> MeshData {
    let nx = counts[0].clamp(1, 32);
    let ny = counts[1].clamp(1, 32);
    let nz = counts[2].clamp(1, 32);
    let mut parts = Vec::with_capacity(nx * ny * nz);
    let ox = -0.5 * (nx as f32 - 1.0) * spacing[0];
    let oz = -0.5 * (nz as f32 - 1.0) * spacing[2];
    for iy in 0..ny {
        for iz in 0..nz {
            for ix in 0..nx {
                let xf = Mat4::from_translation(Vec3::new(
                    ox + ix as f32 * spacing[0],
                    iy as f32 * spacing[1],
                    oz + iz as f32 * spacing[2],
                ));
                parts.push(transform_mesh(mesh, xf));
            }
        }
    }
    merge_meshes(&parts)
}

pub fn mirror_mesh(mesh: &MeshData, mirror_x: bool, mirror_y: bool, mirror_z: bool) -> MeshData {
    let mut parts = vec![mesh.clone()];
    if mirror_x {
        parts.push(flip_axis(mesh, Vec3::new(-1.0, 1.0, 1.0)));
    }
    if mirror_y {
        parts.push(flip_axis(mesh, Vec3::new(1.0, -1.0, 1.0)));
    }
    if mirror_z {
        parts.push(flip_axis(mesh, Vec3::new(1.0, 1.0, -1.0)));
    }
    merge_meshes(&parts)
}

fn flip_axis(mesh: &MeshData, s: Vec3) -> MeshData {
    let mut out = transform_mesh(mesh, Mat4::from_scale(s));
    let neg_count = (s.x < 0.0) as u8 + (s.y < 0.0) as u8 + (s.z < 0.0) as u8;
    if neg_count % 2 == 1 {
        for tri in out.indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
    }
    out
}

pub fn distribute_along_path(mesh: &MeshData, path: &[Vec3]) -> MeshData {
    if path.is_empty() {
        return mesh.clone();
    }
    let mut parts = Vec::with_capacity(path.len());
    for (i, &p) in path.iter().enumerate() {
        let dir = if i + 1 < path.len() {
            (path[i + 1] - p).normalize_or_zero()
        } else if i > 0 {
            (p - path[i - 1]).normalize_or_zero()
        } else {
            Vec3::Z
        };
        let yaw = dir.x.atan2(dir.z);
        let xf = Mat4::from_rotation_translation(Quat::from_rotation_y(yaw), p);
        parts.push(transform_mesh(mesh, xf));
    }
    merge_meshes(&parts)
}

pub fn facade_division(
    width: f32,
    floor_height: f32,
    cols: usize,
    floors: usize,
    mullion_depth: f32,
    mullion_width: f32,
) -> MeshData {
    let c = cols.clamp(1, 24);
    let f = floors.clamp(1, 32);
    let mw = mullion_width.clamp(0.02, 0.4);
    let md = mullion_depth.clamp(0.02, 0.5);
    let total_h = f as f32 * floor_height;
    let mut parts = Vec::new();

    // Vertical mullions
    let col_step = width / c as f32;
    for i in 0..=c {
        let x = -0.5 * width + i as f32 * col_step;
        let bar = prim_box([mw, total_h, md]);
        parts.push(transform_mesh(
            &bar,
            Mat4::from_translation(Vec3::new(x, total_h * 0.5, 0.0)),
        ));
    }
    // Horizontal floor ledges
    for j in 0..=f {
        let y = j as f32 * floor_height;
        let bar = prim_box([width + mw, mw, md]);
        parts.push(transform_mesh(
            &bar,
            Mat4::from_translation(Vec3::new(0.0, y, 0.0)),
        ));
    }
    merge_meshes(&parts)
}

pub fn snap_to_floor(mesh: &MeshData, floor_y: f32) -> MeshData {
    let min_y = mesh
        .vertices
        .iter()
        .map(|v| v.pos[1])
        .fold(f32::INFINITY, f32::min);
    if !min_y.is_finite() {
        return mesh.clone();
    }
    transform_mesh(mesh, Mat4::from_translation(Vec3::new(0.0, floor_y - min_y, 0.0)))
}

pub fn apply_operators(
    id: &str,
    mut mesh: MeshData,
    ops: &[OperatorSpec],
) -> Result<MeshData, String> {
    for op in ops {
        let arg_f32 = |k: &str, d: f32| -> f32 {
            op.args.get(k).and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(d)
        };
        let arg_usize = |k: &str, d: usize| -> usize {
            op.args.get(k).and_then(|v| v.as_u64()).map(|v| v as usize).unwrap_or(d)
        };
        match op.kind.trim() {
            "repeat_grid" => {
                let nx = arg_usize("nx", 1);
                let ny = arg_usize("ny", 1);
                let nz = arg_usize("nz", 1);
                let sx = arg_f32("sx", 1.0);
                let sy = arg_f32("sy", 1.0);
                let sz = arg_f32("sz", 1.0);
                mesh = repeat_grid(&mesh, [nx, ny, nz], [sx, sy, sz]);
            }
            "mirror" => {
                let mx = op.args.get("x").and_then(|v| v.as_bool()).unwrap_or(true);
                let my = op.args.get("y").and_then(|v| v.as_bool()).unwrap_or(false);
                let mz = op.args.get("z").and_then(|v| v.as_bool()).unwrap_or(false);
                mesh = mirror_mesh(&mesh, mx, my, mz);
            }
            "snap_to_floor" => {
                let fy = arg_f32("floorY", 0.0);
                mesh = snap_to_floor(&mesh, fy);
            }
            "subdivide" | "subdivide_midpoint" => {
                let levels = arg_usize("levels", 1).clamp(1, 3);
                mesh = subdivide_midpoint(&mesh, levels);
            }
            "facade_division" => {
                let w = arg_f32("width", 4.0).max(0.5);
                let floor_h = arg_f32("floorHeight", 3.0).max(0.5);
                let cols = arg_usize("cols", 3).clamp(1, 24);
                let floors = arg_usize("floors", 2).clamp(1, 32);
                let md = arg_f32("mullionDepth", 0.12);
                let mw = arg_f32("mullionWidth", 0.12);
                let div = facade_division(w, floor_h, cols, floors, md, mw);
                mesh = if mesh.vertices.is_empty() {
                    div
                } else {
                    merge_meshes(&[mesh, div])
                };
            }
            "distribute_along_path" | "along_path" => {
                let count = arg_usize("count", 4).clamp(1, 32);
                let step_z = arg_f32("stepZ", 1.5);
                let path: Vec<Vec3> = (0..count)
                    .map(|i| Vec3::new(0.0, 0.0, i as f32 * step_z))
                    .collect();
                mesh = distribute_along_path(&mesh, &path);
            }
            "translate" => {
                let x = arg_f32("x", 0.0);
                let y = arg_f32("y", 0.0);
                let z = arg_f32("z", 0.0);
                mesh = transform_mesh(&mesh, Mat4::from_translation(Vec3::new(x, y, z)));
            }
            "scale" => {
                let sx = arg_f32("x", arg_f32("uniform", 1.0));
                let sy = arg_f32("y", arg_f32("uniform", 1.0));
                let sz = arg_f32("z", arg_f32("uniform", 1.0));
                mesh = transform_mesh(&mesh, Mat4::from_scale(Vec3::new(sx, sy, sz)));
            }
            "rotate_y" => {
                let deg = arg_f32("deg", 0.0);
                mesh = transform_mesh(&mesh, Mat4::from_rotation_y(deg.to_radians()));
            }
            "bevel_edges" | "bevel" => {
                let sel = op.args.get("selector").and_then(|v| v.as_str()).unwrap_or("all");
                let width = op.args.get("width").and_then(|v| v.as_f64()).unwrap_or(0.05);
                let segs = arg_usize("segments", 1);
                mesh = forma_bevel(&mesh, sel, width, segs)?;
            }
            "shell_solid" | "shell" => {
                let thickness = op.args.get("thickness").and_then(|v| v.as_f64()).unwrap_or(0.05);
                let open_top = op.args.get("openTop").and_then(|v| v.as_bool()).unwrap_or(true);
                mesh = forma_shell(&mesh, thickness, open_top)?;
            }
            "extrude_faces" => {
                let sel = op.args.get("selector").and_then(|v| v.as_str()).unwrap_or("top");
                let dist = op.args.get("dist").and_then(|v| v.as_f64()).unwrap_or(0.25);
                mesh = forma_extrude_faces(&mesh, sel, dist)?;
            }
            "inset_faces" => {
                let sel = op.args.get("selector").and_then(|v| v.as_str()).unwrap_or("top");
                let amount = op.args.get("amount").and_then(|v| v.as_f64()).unwrap_or(0.1);
                let depth = op.args.get("depth").and_then(|v| v.as_f64()).unwrap_or(0.0);
                mesh = forma_inset_faces(&mesh, sel, amount, depth)?;
            }
            "subsurf_catmull_clark" | "subsurf" => {
                let levels = arg_usize("levels", 1);
                let crease_deg = op.args.get("creaseDeg").and_then(|v| v.as_f64());
                mesh = forma_subsurf_catmull_clark(&mesh, levels, crease_deg)?;
            }
            other => {
                return Err(format!(
                    "[PERIKSA] Unknown grammar operator '{}' on generator '{}'",
                    other, id
                ));
            }
        }
        enforce_mesh_budget(id, &mesh)?;
    }
    Ok(mesh)
}
