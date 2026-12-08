//! Jolteon CPU/WASM Offline Lookdev & Visual Oracle Bridge behind `aetheria-render` (`jolteon_bridge.rs`).
//!
//! Connects vendored internal pure-Rust CPU/WASM crates `core/jolteon-{ir,bvh,cpu}`
//! (`MIT License`, Copyright (c) 2026 Jolteon contributors, commit `b8679b9`) behind
//! `aetheria-render` strictly as an offline CPU OpenPBR studio/path-traced preview & 9-invariant
//! visual oracle — keeping `aetheria-render` (`wgpu`) as Aetheria's sole real-time GPU renderer.

use crate::camera::Camera3D;
use crate::parametric::forma_bridge::FormaSceneSession;
use jolteon_cpu::loaders::load_scene_bytes;
use jolteon_cpu::{render_scene, RenderOutput};
use jolteon_ir::{
    CameraProjection, Mat4 as JMat4, RenderConfig, RenderEngineKind, Scene, ToneMapper,
    Vec3 as JVec3,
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

/// Renders raw glTF 2.0 `.glb` bytes offline via Jolteon's pure-Rust CPU/WASM OpenPBR engine
/// (`Fast` EEVEE-lite or `Path` Cycles-lite), honoring an optional caller [`Camera3D`] (Y-up -> Z-up)
/// for exact framing parity with `aetheria-render` (`wgpu`).
pub fn render_glb_bytes_offline_cpu_with_camera(
    glb_bytes: &[u8],
    width: u32,
    height: u32,
    path_traced: bool,
    spp: u32,
    camera: Option<&Camera3D>,
) -> Result<RenderOutput, String> {
    render_glb_bytes_offline_cpu_with_camera_and_bg(
        glb_bytes,
        width,
        height,
        path_traced,
        spp,
        camera,
        false,
    )
}

/// Renders raw glTF 2.0 `.glb` bytes offline via Jolteon's pure-Rust CPU/WASM OpenPBR engine
/// (`Fast` EEVEE-lite or `Path` Cycles-lite) using automatic AABB framing.
pub fn render_glb_bytes_offline_cpu(
    glb_bytes: &[u8],
    width: u32,
    height: u32,
    path_traced: bool,
    spp: u32,
) -> Result<RenderOutput, String> {
    render_glb_bytes_offline_cpu_with_camera(glb_bytes, width, height, path_traced, spp, None)
}

/// Renders any `FormaSceneSession` offline via Jolteon's pure-Rust CPU/WASM OpenPBR engine
/// (`Fast` EEVEE-lite or `Path` Cycles-lite) and returns RGBA8 pixels + 9-invariant `RenderAudit`.
pub fn render_forma_scene_offline_cpu(
    session: &FormaSceneSession,
    width: u32,
    height: u32,
    path_traced: bool,
    spp: u32,
) -> Result<RenderOutput, String> {
    let glb_bytes = session.export_scene_glb_bytes()?;
    render_glb_bytes_offline_cpu(&glb_bytes, width, height, path_traced, spp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parametric::forma_bridge::Dialect;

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

        let out = render_forma_scene_offline_cpu(&session, 128, 96, false, 1)
            .expect("jolteon offline cpu render");
        assert_eq!(out.rgba8.len(), 128 * 96 * 4);
        assert!(!out.summary.is_empty());
        assert_eq!(out.audit.nan_count, 0);
        assert!(!out.audit.objects.is_empty(), "audit={:?}", out.audit);

        // Verify caller Camera3D orbit is honored (not overwritten by frame_aabb).
        let glb = session.export_scene_glb_bytes().expect("glb");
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
        let r_front =
            render_glb_bytes_offline_cpu_with_camera(&glb, 96, 96, false, 1, Some(&cam_front))
                .expect("front cam");
        let r_side =
            render_glb_bytes_offline_cpu_with_camera(&glb, 96, 96, false, 1, Some(&cam_side))
                .expect("side cam");
        assert_ne!(
            r_front.rgba8, r_side.rgba8,
            "Jolteon must honor caller Camera3D rather than overriding with fixed frame_aabb"
        );
    }
}
