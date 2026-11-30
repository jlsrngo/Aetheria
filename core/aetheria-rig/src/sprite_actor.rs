//! 2.5D Animated SpriteClip runtime loader & GPU billboard actor emitter for `RigScene`.

use crate::camera::Camera3D;
use crate::character::{MESH_GROUND_QUAD, MESH_QUAD_25D};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::sprite_clip::SpriteClipManifest;
use glam::{Mat4, Quat, Vec3};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct LoadedSpriteClip {
    pub dir: PathBuf,
    pub manifest: SpriteClipManifest,
}

impl LoadedSpriteClip {
    pub fn load_from_dir(dir: &Path) -> Option<Self> {
        let txt = std::fs::read_to_string(dir.join("sprite-clip.json")).ok()?;
        let manifest: SpriteClipManifest = serde_json::from_str(&txt).ok()?;
        if manifest.frames.is_empty() {
            return None;
        }
        Some(Self {
            dir: dir.to_path_buf(),
            manifest,
        })
    }
}

fn sprite_frame_tex_key(path: &Path) -> u64 {
    let mut h = DefaultHasher::new();
    0x5B17_EC1Du64.hash(&mut h);
    path.to_string_lossy().hash(&mut h);
    h.finish()
}

/// Emits a 2.5D animated SpriteClip actor (contact shadow + camera-facing transparent frame card)
/// standing cleanly on `y = 0` with automatic facing flip & zero-slide loop timing.
pub fn emit_sprite_clip_actor(
    clip: &LoadedSpriteClip,
    world_pos: Vec3,
    yaw_deg: f32,
    scale: f32,
    local_t: f32,
    camera: &Camera3D,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) {
    let n = clip.manifest.frames.len();
    if n == 0 {
        return;
    }
    let fps = clip.manifest.fps.max(6) as f32;
    let raw_idx = (local_t.max(0.0) * fps).floor() as usize;
    let frame_idx = if clip.manifest.mode.eq_ignore_ascii_case("loop") {
        raw_idx % n
    } else {
        raw_idx.min(n - 1)
    };
    let frame_path = clip.dir.join(&clip.manifest.frames[frame_idx]);
    let tex_key = sprite_frame_tex_key(&frame_path);
    if !renderer.has_texture(tex_key) {
        if let Ok(img) = image::open(&frame_path) {
            let rgba = img.to_rgba8();
            renderer.upload_rgba_texture(tex_key, rgba.width(), rgba.height(), rgba.as_raw());
        } else {
            return;
        }
    }

    let h_m = clip.manifest.world_height_m.clamp(0.4, 4.0) * scale;
    let aspect = clip.manifest.width.max(1) as f32 / clip.manifest.height.max(1) as f32;
    let w_m = h_m * aspect;

    // Grounded soft radial contact shadow at y = 0.004
    out.push(DrawItem {
        mesh_key: MESH_GROUND_QUAD,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(w_m * 0.72, 1.0, w_m * 0.48),
            Quat::IDENTITY,
            Vec3::new(world_pos.x, 0.004, world_pos.z),
        ),
        base_color: [0.10, 0.09, 0.14, 0.42],
        shadow_color: [0.10, 0.09, 0.14, 0.42],
        outline_color: [0.0; 4],
        outline_width: 0.0,
        rim_strength: 0.0,
        fog_strength: 0.0,
        texture_key: None,
        kind: DrawKind::ContactShadow,
        ..Default::default()
    });

    // Camera-facing billboard plane anchored cleanly on ground (`center_y = h_m * 0.5`)
    let center = Vec3::new(world_pos.x, world_pos.y + h_m * 0.5, world_pos.z);
    let to_cam = Vec3::new(camera.eye.x - center.x, 0.0, camera.eye.z - center.z).normalize_or_zero();
    let right = Vec3::Y.cross(to_cam).normalize_or_zero();
    let rot = if right.length_squared() > 1e-4 {
        Quat::from_mat3(&glam::Mat3::from_cols(right, Vec3::Y, to_cam))
    } else {
        Quat::IDENTITY
    };

    // Auto horizontal flip when actor faces left relative to camera right vector
    let actor_fwd = Quat::from_rotation_y(yaw_deg.to_radians()) * Vec3::Z;
    let flip_x = if actor_fwd.dot(right) < -0.15 { -1.0 } else { 1.0 };

    out.push(DrawItem {
        mesh_key: MESH_QUAD_25D,
        model: Mat4::from_scale_rotation_translation(Vec3::new(w_m * flip_x, h_m, 1.0), rot, center),
        base_color: [1.0, 1.0, 1.0, 1.0],
        shadow_color: [1.0; 4],
        outline_color: [0.0; 4],
        outline_width: 0.0,
        rim_strength: 0.0,
        fog_strength: 0.0,
        texture_key: Some(tex_key),
        kind: DrawKind::FacePatch,
        ..Default::default()
    });
}
