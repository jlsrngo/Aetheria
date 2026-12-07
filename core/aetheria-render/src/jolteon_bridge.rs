//! Jolteon CPU/WASM Offline Lookdev & Visual Oracle Bridge behind `aetheria-render` (`jolteon_bridge.rs`).
//!
//! Connects vendored internal pure-Rust CPU/WASM crates `core/jolteon-{ir,bvh,cpu}`
//! (`MIT License`, Copyright (c) 2026 Jolteon contributors, commit `b8679b9`) behind
//! `aetheria-render` strictly as an offline CPU OpenPBR studio/path-traced preview & 9-invariant
//! visual oracle — keeping `aetheria-render` (`wgpu`) as Aetheria's sole real-time GPU renderer.

use crate::parametric::forma_bridge::FormaSceneSession;
use jolteon_cpu::loaders::load_scene_bytes;
use jolteon_cpu::{render_scene, RenderOutput};
use jolteon_ir::{RenderConfig, RenderEngineKind, Scene, ToneMapper};

/// Renders raw glTF 2.0 `.glb` bytes offline via Jolteon's pure-Rust CPU/WASM OpenPBR engine
/// (`Fast` EEVEE-lite or `Path` Cycles-lite) and returns RGBA8 pixels + 9-invariant `RenderAudit`.
/// Used by `UnifiedScene::render_frame_with_backend` to render evaluated deformed & textured scenes.
pub fn render_glb_bytes_offline_cpu(
    glb_bytes: &[u8],
    width: u32,
    height: u32,
    path_traced: bool,
    spp: u32,
) -> Result<RenderOutput, String> {
    let mut scene = Scene::default();
    let loaded = load_scene_bytes(&mut scene, glb_bytes, "glb", "aetheria_scene")?;
    if loaded.is_empty() {
        return Err("[CHECK] Jolteon bridge: GLB contained no renderable meshes".into());
    }
    let bounds = scene.hero_bounds(false, 0);
    let aspect = (width.max(32) as f32) / (height.max(32) as f32);
    scene.camera.frame_aabb(bounds, 0.72, 32.0, 22.0, aspect);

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
        ..RenderConfig::default()
    };

    Ok(render_scene(&scene, &cfg))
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
    }
}
