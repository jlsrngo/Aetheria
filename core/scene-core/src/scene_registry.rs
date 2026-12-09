//! Shared Stateful Registry for Live [`UnifiedScene`] Instances & Cached GPU [`RigRenderer`].
//!
//! Lives inside `scene-core` (zero `axum` / HTTP dependency) so both `llm-runtime` tools
//! (`rig_studio`, `universal_motion`, `render_video`) and `studio-host` HTTP routes
//! (`/api/studio/unified/*`) operate on the exact same authoritative scene instances.

use crate::unified_scene::{EvaluatedSceneFrame, RenderBackend, UnifiedScene};
use crate::video_export::{AudioTrackSpec, UnifiedVideoRenderRequest, UnifiedVideoRenderResult};
use glam::Vec3;
use render_gpu::camera::Camera3D;
use render_gpu::renderer::{RenderProfile, RigRenderer};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

pub const MAX_ACTIVE_UNIFIED_SCENES: usize = 16;

pub fn scene_registry() -> &'static Mutex<BTreeMap<String, UnifiedScene>> {
    static REGISTRY: OnceLock<Mutex<BTreeMap<String, UnifiedScene>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(BTreeMap::new()))
}

pub fn cached_rig_renderer() -> &'static Mutex<Option<RigRenderer>> {
    static RENDERER: OnceLock<Mutex<Option<RigRenderer>>> = OnceLock::new();
    RENDERER.get_or_init(|| Mutex::new(None))
}

/// Registers (or replaces) a live [`UnifiedScene`] in the bounded global scene registry.
pub fn register_unified_scene(scene_id: String, scene: UnifiedScene) {
    if let Ok(mut reg) = scene_registry().lock() {
        if reg.len() >= MAX_ACTIVE_UNIFIED_SCENES && !reg.contains_key(&scene_id) {
            if let Some(oldest_key) = reg.keys().next().cloned() {
                reg.remove(&oldest_key);
            }
        }
        reg.insert(scene_id, scene);
    }
}

/// Runs a closure with exclusive mutable access to a registered [`UnifiedScene`].
pub fn with_unified_scene_mut<F, R>(scene_id: &str, f: F) -> Result<R, String>
where
    F: FnOnce(&mut UnifiedScene) -> Result<R, String>,
{
    let mut reg = scene_registry()
        .lock()
        .map_err(|_| "UnifiedScene registry lock poisoned".to_string())?;
    let scene = reg
        .get_mut(scene_id)
        .ok_or_else(|| format!("[CHECK] UnifiedScene '{}' not found in registry", scene_id))?;
    f(scene)
}

/// Runs a closure with exclusive mutable access to the shared cached [`RigRenderer`].
pub fn with_cached_rig_renderer<F, R>(f: F) -> Result<R, String>
where
    F: FnOnce(&mut RigRenderer) -> Result<R, String>,
{
    let mut guard = cached_rig_renderer()
        .lock()
        .map_err(|_| "Unified wgpu renderer lock poisoned".to_string())?;
    if guard.is_none() {
        let mut r = RigRenderer::new()?;
        r.set_render_profile(RenderProfile::NprV2);
        *guard = Some(r);
    }
    let renderer = guard
        .as_mut()
        .ok_or_else(|| "Unified wgpu renderer unavailable".to_string())?;
    f(renderer)
}

/// Computes an automatic framing target in Y-up studio space from an evaluated frame's vertices.
pub fn compute_frame_target_yup(frame: &EvaluatedSceneFrame) -> Vec3 {
    let mut min_v = Vec3::splat(f32::INFINITY);
    let mut max_v = Vec3::splat(f32::NEG_INFINITY);
    let mut any = false;
    for part in frame.parts.values() {
        for v in &part.mesh_data.vertices {
            let p = Vec3::from_array(v.pos);
            if p.is_finite() {
                min_v = min_v.min(p);
                max_v = max_v.max(p);
                any = true;
            }
        }
    }
    if any {
        let center = (min_v + max_v) * 0.5;
        Vec3::new(
            center.x.clamp(-50.0, 50.0),
            center.y.clamp(0.2, 5.0),
            center.z.clamp(-50.0, 50.0),
        )
    } else {
        Vec3::new(0.0, 0.92, 0.0)
    }
}

/// Constructs an orbit camera around `base_target` in Y-up studio space.
pub fn build_studio_camera(
    orbit_deg: f32,
    pitch_deg: Option<f32>,
    distance: Option<f32>,
    pan: Option<[f32; 2]>,
    base_target: Vec3,
) -> Camera3D {
    let yaw = orbit_deg.to_radians();
    let pitch = pitch_deg.unwrap_or(7.0).clamp(-70.0, 75.0).to_radians();
    let dist = distance.unwrap_or(3.1).clamp(1.0, 12.0);
    let [pan_x, pan_y] = pan.unwrap_or([0.0, 0.0]);
    let target = Vec3::new(
        base_target.x + pan_x.clamp(-3.0, 3.0),
        (base_target.y + pan_y).clamp(-1.0, 4.5),
        base_target.z,
    );
    let cos_p = pitch.cos();
    let pos = target
        + Vec3::new(
            yaw.sin() * cos_p * dist,
            pitch.sin() * dist,
            yaw.cos() * cos_p * dist,
        );
    Camera3D {
        eye: pos,
        target,
        up: Vec3::Y,
        fov_deg: 40.0,
        near: 0.05,
        far: 100.0,
        roll_deg: 0.0,
        ortho_height: None,
    }
}

/// Parameters for rendering a registered scene to an already-validated output path on disk.
#[derive(Debug, Clone)]
pub struct RegisteredVideoExportParams {
    pub scene_id: String,
    pub output_path: PathBuf,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<u32>,
    pub duration_s: Option<f32>,
    pub backend: Option<String>,
    pub path_traced: bool,
    pub spp: Option<u32>,
    pub camera_orbit_deg: f32,
    pub camera_end_orbit_deg: Option<f32>,
    pub camera_pitch_deg: Option<f32>,
    pub camera_distance: Option<f32>,
    pub camera_pan: Option<[f32; 2]>,
    pub audio_tracks: Vec<AudioTrackSpec>,
    pub sequencer: Option<crate::sequencer::ShotSequencer>,
    pub compositor: Option<crate::compositor::CompositorStack>,
    pub lipsync_rms_track: Option<Vec<(f32, f32)>>,
}

/// Renders a registered [`UnifiedScene`] directly into an H.264/AAC MP4 file on disk.
/// Returns `Err((http_status_hint, message))` where `404` indicates unknown `scene_id`.
pub fn render_registered_scene_video_on_disk(
    params: RegisteredVideoExportParams,
) -> Result<UnifiedVideoRenderResult, (u16, String)> {
    let use_jolteon = params
        .backend
        .as_deref()
        .is_some_and(|b| b.eq_ignore_ascii_case("jolteon"));
    let backend = if use_jolteon {
        RenderBackend::JolteonCpu {
            path_traced: params.path_traced,
            spp: params.spp.unwrap_or(1).clamp(1, 32),
        }
    } else {
        RenderBackend::AetheriaWgpu
    };

    let mut reg = scene_registry()
        .lock()
        .map_err(|_| (500, "Unified scene registry lock poisoned".to_string()))?;
    let scene = reg
        .get_mut(&params.scene_id)
        .ok_or_else(|| (404, format!("Unknown unified sceneId '{}'", params.scene_id)))?;

    let frame0 = scene.evaluate_at(0.0).map_err(|e| (400, e))?;
    let auto_target = compute_frame_target_yup(&frame0);
    let camera_start = build_studio_camera(
        params.camera_orbit_deg,
        params.camera_pitch_deg,
        params.camera_distance,
        params.camera_pan,
        auto_target,
    );
    let camera_end = params.camera_end_orbit_deg.map(|end_orbit| {
        build_studio_camera(
            end_orbit,
            params.camera_pitch_deg,
            params.camera_distance,
            params.camera_pan,
            auto_target,
        )
    });

    let vreq = UnifiedVideoRenderRequest {
        width: params.width.unwrap_or(720),
        height: params.height.unwrap_or(720),
        fps: params.fps.unwrap_or(24),
        duration_s: params.duration_s.unwrap_or(scene.motion_duration_s.max(2.0)),
        backend,
        clear_color: scene.visual_style.background_color,
        light_dir: Vec3::new(0.42, 0.74, 0.54).normalize(),
        camera_start,
        camera_end,
        audio_tracks: params.audio_tracks,
        sequencer: params.sequencer,
        compositor: params.compositor,
        lipsync_rms_track: params.lipsync_rms_track,
        output_path: params.output_path,
    };

    if use_jolteon {
        scene.render_video_mp4(None, &vreq).map_err(|e| (400, e))
    } else {
        with_cached_rig_renderer(|renderer| scene.render_video_mp4(Some(renderer), &vreq))
            .map_err(|e| (400, e))
    }
}
