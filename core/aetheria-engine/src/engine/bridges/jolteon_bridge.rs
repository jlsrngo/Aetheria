//! Jolteon CPU/WASM Offline Lookdev & Visual Oracle Bridge behind `aetheria-render` (`jolteon_bridge.rs`).
//!
//! Connects vendored internal pure-Rust CPU/WASM crates `core/jolteon-{ir,bvh,cpu}`
//! (`MIT License`, Copyright (c) 2026 Jolteon contributors, commit `138fa41`) behind
//! `aetheria-render` strictly as an offline CPU OpenPBR studio/path-traced preview & 9-invariant
//! visual oracle — keeping `aetheria-render` (`wgpu`) as Aetheria's sole real-time GPU renderer.

use aetheria_render::camera::Camera3D;
use aetheria_render::mesh::MeshData;
use jolteon_bvh::SceneBvh;
use jolteon_cpu::loaders::load_scene_bytes;
use jolteon_cpu::{render_scene, RenderOutput};
use jolteon_ir::{
    CameraProjection, Mat4 as JMat4, Mesh as JMesh, Ray as JRay, RenderConfig, RenderEngineKind,
    Scene, SceneObject, ToneMapper, Vec3 as JVec3,
};

/// Renders raw glTF 2.0 `.glb` bytes offline via Jolteon's pure-Rust CPU/WASM OpenPBR engine
/// (`Fast` EEVEE-lite or `Path` Cycles-lite), honoring an optional caller [`Camera3D`] (Y-up -> Z-up)
/// and optional `transparent_bg` alpha channel for exact parity with `aetheria-render` (`wgpu`).
pub fn render_glb_bytes_offline_cpu_with_camera_and_bg(
    glb_bytes: &[u8],
    width: u32,
    height: u32,
    path_traced: bool,
    spp: u32,
    camera: Option<&Camera3D>,
    transparent_bg: bool,
) -> Result<RenderOutput, String> {
    let mut scene = Scene::default();
    let loaded = load_scene_bytes(&mut scene, glb_bytes, "glb", "aetheria_scene")?;
    if loaded.is_empty() {
        return Err("[CHECK] Jolteon bridge: GLB contained no renderable meshes".into());
    }
    let aspect = (width.max(32) as f32) / (height.max(32) as f32);
    if let Some(cam) = camera {
        let dir_len = (cam.target - cam.eye).length();
        if dir_len > 1e-4 && cam.eye.is_finite() && cam.target.is_finite() {
            let y2z = JMat4::yup_to_zup();
            scene.camera.pos = y2z.transform_point(JVec3::new(cam.eye.x, cam.eye.y, cam.eye.z));
            scene.camera.target =
                y2z.transform_point(JVec3::new(cam.target.x, cam.target.y, cam.target.z));
            let up_z = y2z.transform_vector(JVec3::new(cam.up.x, cam.up.y, cam.up.z));
            scene.camera.up = if up_z.len() > 1e-5 {
                up_z.normalize()
            } else {
                JVec3::Z
            };
            scene.camera.fov_y_deg = cam.fov_deg.clamp(10.0, 120.0);
            scene.camera.z_near = cam.near.max(1e-3);
            scene.camera.z_far = cam.far.max(scene.camera.z_near + 1.0);
            scene.camera.projection = if let Some(oh) = cam.ortho_height {
                CameraProjection::Orthographic {
                    ortho_scale: oh.max(0.05),
                }
            } else {
                CameraProjection::Perspective
            };
        } else {
            let bounds = scene.hero_bounds(false, 0);
            scene.camera.frame_aabb(bounds, 0.72, 32.0, 22.0, aspect);
        }
    } else {
        let bounds = scene.hero_bounds(false, 0);
        scene.camera.frame_aabb(bounds, 0.72, 32.0, 22.0, aspect);
    }

    let cfg = RenderConfig {
        width: width.clamp(32, 1024),
        height: height.clamp(32, 1024),
        engine: if path_traced {
            RenderEngineKind::Path
        } else {
            RenderEngineKind::Fast
        },
        spp: spp.clamp(1, 64),
        tonemap: ToneMapper::Agx,
        transparent_bg,
        ..RenderConfig::default()
    };

    Ok(render_scene(&scene, &cfg))
}

/// Spatial ray-picking across named evaluated [`MeshData`] parts using Jolteon's authoritative
/// 16-bin SAH `BVH4` + Woop (2013) watertight `Tri4SoA` + 4-wide SIMD accelerator (`jolteon-bvh`).
///
/// Replaces ad-hoc brute-force triangle raycast loops in `aetheria-engine` so spatial ray queries
/// use the single authoritative Jolteon BVH kernel.
pub fn pick_meshes_with_jolteon_bvh(
    named_meshes: &[(&str, &MeshData)],
    ray_origin: glam::Vec3,
    ray_dir: glam::Vec3,
) -> Option<(String, f32)> {
    let dir = ray_dir.normalize_or_zero();
    if dir.length_squared() < 1e-8 || named_meshes.is_empty() {
        return None;
    }
    let mut scene = Scene::default();
    let mut added_any = false;
    for &(name, mesh_data) in named_meshes {
        if mesh_data.vertices.is_empty() || mesh_data.indices.len() < 3 {
            continue;
        }
        let positions: Vec<JVec3> = mesh_data
            .vertices
            .iter()
            .map(|v| JVec3::new(v.pos[0], v.pos[1], v.pos[2]))
            .collect();
        let indices: Vec<[u32; 3]> = mesh_data
            .indices
            .chunks_exact(3)
            .filter_map(|c| {
                let (a, b, c2) = (c[0] as usize, c[1] as usize, c[2] as usize);
                if a < positions.len() && b < positions.len() && c2 < positions.len() {
                    Some([c[0], c[1], c[2]])
                } else {
                    None
                }
            })
            .collect();
        if indices.is_empty() {
            continue;
        }
        let mut jm = JMesh {
            name: name.to_string(),
            positions,
            indices,
            ..JMesh::default()
        };
        jm.recompute_bounds();
        let mesh_idx = scene.add_mesh(jm);
        scene.add_object(SceneObject::new(0, name, mesh_idx));
        added_any = true;
    }
    if !added_any {
        return None;
    }
    let bvh = SceneBvh::build(&scene, false, 0);
    let ray = JRay::new(
        JVec3::new(ray_origin.x, ray_origin.y, ray_origin.z),
        JVec3::new(dir.x, dir.y, dir.z),
        1e-4,
        f32::INFINITY,
    );
    let hit = bvh.intersect_closest(&ray)?;
    let tri = bvh.tris.get(hit.tri_idx as usize)?;
    let obj = scene.objects.get(tri.obj_idx as usize)?;
    Some((obj.name.clone(), hit.t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::forma_bridge::{Dialect, FormaSceneSession};

    #[test]
    fn jolteon_bridge_renders_forma_scene_and_passes_visual_oracle() {
        let mut session = FormaSceneSession::new();
        session
            .eval_script(
                Dialect::Pipe,
                r#"
                pedestal = box(0.8, 0.8, 0.2) | bevel("all", w=0.02, segs=2) | move(0, 0, 0.1) | mat(name="stone", color=(0.72, 0.70, 0.66), metallic=0.05, roughness=0.7)
                orb = sphere(r=0.25, segs=20) | on(pedestal) | mat(name="gold", color=(0.90, 0.72, 0.30), metallic=0.85, roughness=0.25)
                "#,
                true,
            )
            .expect("forma scene eval");

        let glb = session.export_scene_glb_bytes().expect("glb");
        let out = render_glb_bytes_offline_cpu_with_camera_and_bg(&glb, 128, 96, false, 1, None, false)
            .expect("jolteon offline cpu render");
        assert_eq!(out.rgba8.len(), 128 * 96 * 4);
        assert!(!out.summary.is_empty());
        assert_eq!(out.audit.nan_count, 0);
        assert!(!out.audit.objects.is_empty(), "audit={:?}", out.audit);

        // Verify caller Camera3D orbit is honored (not overwritten by frame_aabb).
        let cam_front = Camera3D {
            eye: glam::Vec3::new(0.0, 0.7, 2.2),
            target: glam::Vec3::new(0.0, 0.3, 0.0),
            up: glam::Vec3::Y,
            fov_deg: 40.0,
            near: 0.05,
            far: 50.0,
            roll_deg: 0.0,
            ortho_height: None,
        };
        let cam_side = Camera3D {
            eye: glam::Vec3::new(2.2, 1.2, 0.2),
            ..cam_front
        };
        let r_front = render_glb_bytes_offline_cpu_with_camera_and_bg(
            &glb,
            96,
            96,
            false,
            1,
            Some(&cam_front),
            false,
        )
        .expect("front cam");
        let r_side = render_glb_bytes_offline_cpu_with_camera_and_bg(
            &glb,
            96,
            96,
            false,
            1,
            Some(&cam_side),
            false,
        )
        .expect("side cam");
        assert_ne!(
            r_front.rgba8, r_side.rgba8,
            "Jolteon must honor caller Camera3D rather than overriding with fixed frame_aabb"
        );
    }
}
