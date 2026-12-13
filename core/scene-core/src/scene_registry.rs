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
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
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
    /// Branching compositor DAG forwarded to the video request (K-CMP1.4).
    pub compositor_dag: Option<crate::compositor::CompositorDag>,
    /// Production mastering settings (K-CMP17.1/K-CMP18); `None` = default.
    pub mastering: Option<crate::video_export::MasteringSettings>,
    pub lipsync_rms_track: Option<Vec<(f32, f32)>>,
    // K-REN23 production render controls (JolteonCpu backend).
    pub denoise: Option<String>,
    pub seed: Option<u32>,
    pub adaptive_threshold: Option<f32>,
    pub max_bounces: Option<u32>,
    pub time_limit_s: Option<f32>,
    pub border: Option<[f32; 4]>,
    pub tonemap: Option<String>,
    pub exposure_ev: Option<f32>,
}

/// Parses a denoise mode name for the offline backend (K-REN23).
pub fn parse_denoise_mode(name: &str) -> Result<render_cpu::ir::DenoiseMode, String> {
    use render_cpu::ir::DenoiseMode;
    match name.trim().to_ascii_lowercase().as_str() {
        "off" => Ok(DenoiseMode::Off),
        "fast_3x3" | "fast" => Ok(DenoiseMode::Fast3x3),
        "atrous_5x5" | "atrous" | "balanced" => Ok(DenoiseMode::Atrous5x5),
        "oidn_quality" | "oidn" | "high" => Ok(DenoiseMode::OidnQuality),
        other => Err(format!("[CHECK] unknown denoise mode '{other}' (use off|fast_3x3|atrous_5x5|oidn_quality)")),
    }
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
            // K-REN1/K-REN23: no silent clamp here — the bridge validates
            // (1..=8192 spp) and errors [CHECK] beyond production limits.
            spp: params.spp.unwrap_or(1),
        }
    } else {
        RenderBackend::AetheriaWgpu
    };

    let mut offline_options = crate::bridges::jolteon_bridge::OfflineRenderOptions::default();
    if let Some(d) = &params.denoise {
        offline_options.denoise = Some(parse_denoise_mode(d).map_err(|e| (400, e))?);
    }
    if let Some(seed) = params.seed {
        offline_options.seed = Some(seed);
    }
    if let Some(a) = params.adaptive_threshold {
        offline_options.adaptive_threshold = Some(a);
    }
    if let Some(b) = params.max_bounces {
        offline_options.max_bounces = Some(b);
    }
    if let Some(t) = params.time_limit_s {
        offline_options.time_limit_s = t;
    }
    if let Some(border) = params.border {
        offline_options.border = Some(border);
    }
    if let Some(ev) = params.exposure_ev {
        offline_options.exposure_ev = Some(ev);
    }
    if let Some(tm) = &params.tonemap {
        let parsed = render_cpu::ir::ToneMapper::from_str_opt(tm)
            .ok_or_else(|| (400u16, format!("[CHECK] unknown tonemap '{tm}'")))?;
        offline_options.tonemap = Some(parsed);
    }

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
        compositor_dag: params.compositor_dag,
        lipsync_rms_track: params.lipsync_rms_track,
        output_path: params.output_path,
        mastering: params.mastering.unwrap_or_default(),
        offline_options,
    };

    if use_jolteon {
        scene.render_video_mp4(None, &vreq).map_err(|e| (400, e))
    } else {
        with_cached_rig_renderer(|renderer| scene.render_video_mp4(Some(renderer), &vreq))
            .map_err(|e| (400, e))
    }
}

/// Procedural surface-scatter instance generated from an arbitrary Forma `PolyMesh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScatteredInstance {
    pub transform: [[f32; 4]; 4],
    pub normal_yup: [f32; 3],
    pub scale: f32,
    pub seed_hash: u64,
}

fn splitmix64_scatter(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

fn rand01_scatter(seed: u64, idx: usize, ch: u64) -> f32 {
    let h = splitmix64_scatter(seed ^ ((idx as u64).wrapping_mul(0x517cc1b727220a95)) ^ ch);
    ((h >> 40) as f32) / ((1u32 << 24) as f32)
}

/// Area-weighted deterministic procedural surface scatter over any Forma `PolyMesh`
/// outputting Y-up Studio column-major 4x4 instance transforms.
pub fn scatter_instances_on_mesh(
    mesh: &geometry::core::PolyMesh,
    count: usize,
    min_scale: f32,
    max_scale: f32,
    normal_align: f32,
    seed: u64,
) -> Vec<ScatteredInstance> {
    if count == 0 || mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Vec::new();
    }
    let mut tris: Vec<([Vec3; 3], Vec3, f32)> = Vec::new();
    let mut total_area = 0.0f32;
    let to_yup = |v: geometry::core::math::Vec3| -> Vec3 {
        Vec3::from_array(crate::bridges::forma_bridge::z_up_to_y_up(v))
    };
    for face in &mesh.faces {
        if face.verts.len() < 3 {
            continue;
        }
        let v0 = to_yup(mesh.verts[face.verts[0]]);
        for k in 1..(face.verts.len() - 1) {
            let v1 = to_yup(mesh.verts[face.verts[k]]);
            let v2 = to_yup(mesh.verts[face.verts[k + 1]]);
            let cross = (v1 - v0).cross(v2 - v0);
            let area = cross.length() * 0.5;
            if area > 1e-8 && area.is_finite() {
                let n = cross.normalize_or_zero();
                total_area += area;
                tris.push(([v0, v1, v2], n, total_area));
            }
        }
    }
    if tris.is_empty() || total_area <= 1e-8 {
        return Vec::new();
    }
    let lo_s = min_scale.min(max_scale).max(0.01);
    let hi_s = min_scale.max(max_scale).max(lo_s);
    let align_w = normal_align.clamp(0.0, 1.0);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let pick_a = rand01_scatter(seed, i, 1) * total_area;
        let tri_idx = tris
            .partition_point(|t| t.2 < pick_a)
            .min(tris.len().saturating_sub(1));
        let (pts, nrm, _) = tris[tri_idx];
        let r1 = rand01_scatter(seed, i, 2).sqrt();
        let r2 = rand01_scatter(seed, i, 3);
        let w0 = 1.0 - r1;
        let w1 = r1 * (1.0 - r2);
        let w2 = r1 * r2;
        let pos = pts[0] * w0 + pts[1] * w1 + pts[2] * w2;
        let up_dir = Vec3::Y.lerp(nrm, align_w).normalize_or_zero();
        let align_q = glam::Quat::from_rotation_arc(Vec3::Y, up_dir);
        let yaw_q = glam::Quat::from_rotation_y(rand01_scatter(seed, i, 4) * std::f32::consts::TAU);
        let scale = lo_s + (hi_s - lo_s) * rand01_scatter(seed, i, 5);
        let mat = glam::Mat4::from_scale_rotation_translation(
            Vec3::splat(scale),
            (align_q * yaw_q).normalize(),
            pos,
        );
        out.push(ScatteredInstance {
            transform: mat.to_cols_array_2d(),
            normal_yup: up_dir.to_array(),
            scale,
            seed_hash: splitmix64_scatter(seed ^ (i as u64)),
        });
    }
    out
}

/// Workspace-isolated reusable `ConstructionIr` asset prefab entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefabCatalogEntry {
    pub id: String,
    pub kind: String,
    pub description: String,
    pub construction_ir_json: String,
}

#[derive(Debug, Clone, Default)]
pub struct PrefabCatalog {
    pub entries: BTreeMap<String, PrefabCatalogEntry>,
}

impl PrefabCatalog {
    pub fn register(&mut self, entry: PrefabCatalogEntry) -> Result<(), String> {
        let _: crate::construction::ConstructionIr =
            serde_json::from_str(&entry.construction_ir_json)
                .map_err(|e| format!("[CHECK] prefab '{}' invalid ConstructionIr: {e}", entry.id))?;
        self.entries.insert(entry.id.clone(), entry);
        Ok(())
    }

    pub fn spawn_ir(&self, id: &str) -> Result<crate::construction::ConstructionIr, String> {
        let entry = self
            .entries
            .get(id)
            .ok_or_else(|| format!("[CHECK] prefab '{id}' not found in catalog"))?;
        serde_json::from_str(&entry.construction_ir_json)
            .map_err(|e| format!("[CHECK] prefab '{id}' parse failed: {e}"))
    }

    /// Loads a `*.prefab.json` strictly within `ws_root` using canonical prefix containment.
    pub fn load_from_workspace(
        &mut self,
        ws_root: &Path,
        rel_path: &str,
    ) -> Result<PrefabCatalogEntry, String> {
        let clean = rel_path.trim();
        if clean.is_empty() || Path::new(clean).is_absolute() {
            return Err("[CHECK] prefab rel_path must be non-empty relative path".into());
        }
        let canon_root = std::fs::canonicalize(ws_root)
            .map_err(|e| format!("[CHECK] invalid workspace root: {e}"))?;
        let candidate = ws_root.join(clean);
        let canon_file = std::fs::canonicalize(&candidate)
            .map_err(|e| format!("[CHECK] prefab file not found: {e}"))?;
        if !canon_file.starts_with(&canon_root) {
            return Err("[CHECK] workspace isolation violation for prefab path".into());
        }
        let raw = std::fs::read_to_string(&canon_file)
            .map_err(|e| format!("[CHECK] failed reading prefab: {e}"))?;
        let entry: PrefabCatalogEntry = serde_json::from_str(&raw)
            .map_err(|e| format!("[CHECK] invalid prefab json: {e}"))?;
        self.register(entry.clone())?;
        Ok(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scatter_instances_on_mesh_and_prefab_catalog_isolation_work() {
        let floor = geometry::core::primitives::make_box(4.0, 4.0, 0.2, 1);
        let instances = scatter_instances_on_mesh(&floor, 12, 0.8, 1.4, 1.0, 42);
        assert_eq!(instances.len(), 12);
        assert!(instances.iter().all(|inst| inst.transform[3][3] == 1.0));

        let mut cat = PrefabCatalog::default();
        let err = cat
            .load_from_workspace(Path::new("."), "../outside.prefab.json")
            .unwrap_err();
        assert!(err.contains("[CHECK]"));
    }
}
