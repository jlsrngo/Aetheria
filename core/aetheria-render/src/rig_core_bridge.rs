//! Bridge from Compositional Rig Kernel (`rig-core` + `rig-lang`) and Geometry Kernel (`forma-core`)
//! into GPU-ready `MeshData` for `aetheria-render` (`wgpu` MToon + inverted-hull outline pipeline).

use crate::mesh::{MeshData, Vertex};
use forma_core::PolyMesh;
use glam::Vec3;
use rig_core::{evaluate_dqs_skinning, evaluate_lbs_skinning, RigSystem};
use rig_lang::{eval_rig_script_with_meshes, RigObservation};
use std::collections::BTreeMap;

/// Evaluates `rig` and deforms `mesh` (`part_name`) using volume-preserving DQS (or LBS)
/// into GPU-ready `MeshData` with recomputed normals and welded smooth outline normals.
pub fn build_skinned_mesh_data(
    mesh: &PolyMesh,
    rig: &mut RigSystem,
    part_name: &str,
    use_dqs: bool,
) -> Result<MeshData, String> {
    let binding = rig
        .bindings
        .get(part_name)
        .ok_or_else(|| format!("rig_core_bridge: no SkinBinding found for part '{part_name}'"))?
        .clone();

    let poses = rig.evaluate()?;
    let deformed = if use_dqs {
        evaluate_dqs_skinning(mesh, &rig.skeleton, &poses, &binding)?
    } else {
        evaluate_lbs_skinning(mesh, &poses, &binding)?
    };

    // Triangulate all polygon faces (triangle fan) and accumulate smooth vertex normals.
    let mut indices = Vec::with_capacity(mesh.faces.len() * 6);
    let mut normal_acc = vec![Vec3::ZERO; deformed.len()];

    for face in &mesh.faces {
        if face.verts.len() < 3 {
            continue;
        }
        let i0 = face.verts[0];
        if i0 >= deformed.len() {
            continue;
        }
        for k in 1..(face.verts.len() - 1) {
            let i1 = face.verts[k];
            let i2 = face.verts[k + 1];
            if i1 >= deformed.len() || i2 >= deformed.len() {
                continue;
            }
            let p0 = deformed[i0];
            let p1 = deformed[i1];
            let p2 = deformed[i2];
            let fn_vec = (p1 - p0).cross(p2 - p0);
            if fn_vec.length_squared() > 1e-12 {
                normal_acc[i0] += fn_vec;
                normal_acc[i1] += fn_vec;
                normal_acc[i2] += fn_vec;
            }
            indices.push(i0 as u32);
            indices.push(i1 as u32);
            indices.push(i2 as u32);
        }
    }

    let mut vertices = Vec::with_capacity(deformed.len());
    for (i, pos) in deformed.iter().enumerate() {
        let n = normal_acc[i].normalize_or_zero();
        let n = if n.length_squared() > 1e-6 {
            n
        } else {
            Vec3::Y
        };
        vertices.push(Vertex {
            pos: pos.to_array(),
            normal: n.to_array(),
            smooth_normal: n.to_array(),
            uv: [0.0, 0.0],
        });
    }

    let mut out = MeshData { vertices, indices };
    out.compute_welded_smooth_normals();
    Ok(out)
}

/// Evaluates a Rig-Pipe script transactionally against `meshes` and builds GPU-ready `MeshData`
/// for every bound mesh part using volume-preserving DQS.
pub fn eval_rig_pipe_to_render_meshes(
    rig: &mut RigSystem,
    rig_script: &str,
    meshes: &BTreeMap<String, PolyMesh>,
) -> Result<(RigObservation, BTreeMap<String, MeshData>), String> {
    let obs = eval_rig_script_with_meshes(rig, rig_script, meshes)?;
    let mut rendered = BTreeMap::new();
    let bound_parts: Vec<String> = rig.bindings.keys().cloned().collect();
    for part in bound_parts {
        if let Some(poly) = meshes.get(&part) {
            let md = build_skinned_mesh_data(poly, rig, &part, true)?;
            rendered.insert(part, md);
        }
    }
    Ok((obs, rendered))
}
