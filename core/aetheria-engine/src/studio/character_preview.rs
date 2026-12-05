//! GPU MToon cel-shaded preview of a rigged character `.glb` (front / three-quarter / back panels).
//!
//! Re-imports the exported rigged glTF through `LoadedGltfModel` and renders it with Aetheria's
//! `wgpu` `RigRenderer` (projected source texture + MToon toon ramp + G-buffer ink outlines).
//! Returns `Err` when no GPU adapter is available so callers can keep the Forma CPU preview.

use aetheria_rig::{
    emit_gltf_actor, encode_rgba_png, ensure_shared_meshes, Camera3D, FaceState, LoadedGltfModel,
    RigRenderer, WorldSkeleton,
};
use glam::Vec3;

/// Renders `yaws_deg.len()` side-by-side square panels of the rigged character and encodes a PNG.
pub fn render_rigged_character_preview_png(
    glb_bytes: &[u8],
    rest_skel: &WorldSkeleton,
    height_m: f32,
    panel_px: u32,
    yaws_deg: &[f32],
) -> Result<Vec<u8>, String> {
    let model = LoadedGltfModel::load_from_bytes(glb_bytes, "image_to_3d_preview.glb")?;
    let mut renderer = RigRenderer::new()?;
    ensure_shared_meshes(&mut renderer);
    let face = FaceState::default();
    let panel = panel_px.clamp(128, 1024);
    let n = yaws_deg.len().max(1) as u32;
    // `emit_gltf_actor` normalizes rendered actor height to `1.65 * scale` metres (with feet at y=0).
    let _ = height_m;
    let render_h = 1.65f32;
    let cam = Camera3D {
        eye: Vec3::new(0.0, render_h * 0.54, render_h * 2.55),
        target: Vec3::new(0.0, render_h * 0.51, 0.0),
        fov_deg: 31.0,
        ..Default::default()
    };
    let bg = [0.93, 0.91, 0.87, 1.0];
    let light = Vec3::new(0.45, 0.85, 0.65);

    let row_bytes = (panel * n * 4) as usize;
    let mut sheet = vec![0u8; row_bytes * panel as usize];
    for (i, yaw) in yaws_deg.iter().enumerate() {
        let mut items = Vec::new();
        emit_gltf_actor(
            "image_to_3d_preview",
            &model,
            rest_skel,
            Vec3::ZERO,
            Vec3::ZERO,
            *yaw,
            1.0,
            0.0,
            0.0,
            "idle",
            None,
            &face,
            &mut renderer,
            &mut items,
        );
        if items.is_empty() {
            return Err("[PERIKSA] MToon preview produced no draw items".into());
        }
        let rgba = renderer.render_frame_rgba(panel, panel, bg, light, &cam, &items)?;
        let src_row = (panel * 4) as usize;
        for y in 0..panel as usize {
            let dst = y * row_bytes + i * src_row;
            sheet[dst..dst + src_row].copy_from_slice(&rgba[y * src_row..(y + 1) * src_row]);
        }
    }
    encode_rgba_png(panel * n, panel, sheet)
}
