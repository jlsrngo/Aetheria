//! Pure-Rust `video2dsprite` pipeline & 2.5D Animated SpriteClip runtime
//! (adapted from Agent Sprite Forge `video2dsprite` & `sheet_qc.py` concepts):
//! - Border-connected Soft-Matte Background Keying + edge color de-spill
//! - Ground-baseline registration & uniform bounding-box cropping
//! - Auto-Loop Seam Picker (finds minimum end->start L1 visual seam window)
//! - Bottom-18% contact-foot stride speed estimator
//! - `sprite-clip.json` packager + 2.5D GPU billboard actor emitter for `RigScene`

use crate::camera::Camera3D;
use crate::character::{MESH_GROUND_QUAD, MESH_QUAD_25D};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpriteClipManifest {
    pub schema: String,
    pub name: String,
    pub mode: String,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub world_height_m: f32,
    pub stride_m_per_cycle: f32,
    pub loop_range: [usize; 2],
    pub loop_seam_score: f32,
    pub key_color_hex: String,
    pub frames: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SpriteIngestOptions {
    pub name: String,
    pub mode: String, // "loop" | "one_shot"
    pub fps: u32,
    pub world_height_m: f32,
    /// Optional explicit background key color `[r, g, b]` (`None` = auto-detect from corners).
    pub key_rgb: Option<[u8; 3]>,
    /// Color distance threshold `0.05..=0.65` (default `0.20`).
    pub tolerance: f32,
    pub min_loop_frames: usize,
}

impl Default for SpriteIngestOptions {
    fn default() -> Self {
        Self {
            name: "clip".to_string(),
            mode: "loop".to_string(),
            fps: 24,
            world_height_m: 1.65,
            key_rgb: None,
            tolerance: 0.20,
            min_loop_frames: 10,
        }
    }
}

/// Estimates the background RGB color by taking the median of the four `6x6` corner patches.
pub fn detect_corner_key_rgb(frame: &RgbaFrame) -> [u8; 3] {
    let w = frame.width;
    let h = frame.height;
    if w == 0 || h == 0 {
        return [0, 0, 0];
    }
    let patch = 6.min(w).min(h);
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    let corners = [
        (0, 0),
        (w - patch, 0),
        (0, h - patch),
        (w - patch, h - patch),
    ];
    for (ox, oy) in corners {
        for dy in 0..patch {
            for dx in 0..patch {
                let i = (((oy + dy) * w + (ox + dx)) * 4) as usize;
                rs.push(frame.rgba[i]);
                gs.push(frame.rgba[i + 1]);
                bs.push(frame.rgba[i + 2]);
            }
        }
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    [rs[mid], gs[mid], bs[mid]]
}

fn color_dist_norm(r: u8, g: u8, b: u8, key: [u8; 3]) -> f32 {
    let dr = (r as f32 - key[0] as f32) / 255.0;
    let dg = (g as f32 - key[1] as f32) / 255.0;
    let db = (b as f32 - key[2] as f32) / 255.0;
    // Perceptually weighted Euclidean RGB distance (normalized 0..~1)
    (0.30 * dr * dr + 0.59 * dg * dg + 0.11 * db * db).sqrt()
}

/// Border-connected soft-matte background keyer with smooth edge alpha & color de-spill.
/// Only keys out pixels reachable from the frame perimeter (protecting interior clothes/eyes
/// that happen to share the background color!).
pub fn soft_matte_key_frame(frame: &mut RgbaFrame, key_rgb: [u8; 3], tolerance: f32) {
    let w = frame.width as usize;
    let h = frame.height as usize;
    if w == 0 || h == 0 {
        return;
    }
    let tol_hi = tolerance.clamp(0.05, 0.70);
    let tol_lo = tol_hi * 0.52;

    // 1. Flood-fill exterior mask from all 4 borders through pixels within `tol_hi`
    let mut exterior = vec![false; w * h];
    let mut q = VecDeque::with_capacity((w + h) * 2);
    let try_seed = |x: usize, y: usize, ext: &mut [bool], q: &mut VecDeque<(usize, usize)>| {
        let idx = y * w + x;
        if ext[idx] {
            return;
        }
        let p = idx * 4;
        let d = color_dist_norm(frame.rgba[p], frame.rgba[p + 1], frame.rgba[p + 2], key_rgb);
        if d <= tol_hi {
            ext[idx] = true;
            q.push_back((x, y));
        }
    };
    for x in 0..w {
        try_seed(x, 0, &mut exterior, &mut q);
        try_seed(x, h - 1, &mut exterior, &mut q);
    }
    for y in 0..h {
        try_seed(0, y, &mut exterior, &mut q);
        try_seed(w - 1, y, &mut exterior, &mut q);
    }
    while let Some((x, y)) = q.pop_front() {
        for (nx, ny) in [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ] {
            if nx < w && ny < h {
                try_seed(nx, ny, &mut exterior, &mut q);
            }
        }
    }

    // 2. Apply smooth soft-matte alpha + edge color de-spill on exterior-connected pixels
    let kr = key_rgb[0] as f32;
    let kg = key_rgb[1] as f32;
    let kb = key_rgb[2] as f32;
    for idx in 0..(w * h) {
        if !exterior[idx] {
            continue;
        }
        let p = idx * 4;
        let d = color_dist_norm(frame.rgba[p], frame.rgba[p + 1], frame.rgba[p + 2], key_rgb);
        if d <= tol_lo {
            frame.rgba[p] = 0;
            frame.rgba[p + 1] = 0;
            frame.rgba[p + 2] = 0;
            frame.rgba[p + 3] = 0;
        } else {
            let a = ((d - tol_lo) / (tol_hi - tol_lo).max(1e-4)).clamp(0.0, 1.0);
            let smooth_a = a * a * (3.0 - 2.0 * a);
            // Un-mix key color spill from semi-transparent edge pixels
            let inv_a = 1.0 / smooth_a.max(0.15);
            let r = ((frame.rgba[p] as f32 - (1.0 - smooth_a) * kr) * inv_a).clamp(0.0, 255.0);
            let g = ((frame.rgba[p + 1] as f32 - (1.0 - smooth_a) * kg) * inv_a).clamp(0.0, 255.0);
            let b = ((frame.rgba[p + 2] as f32 - (1.0 - smooth_a) * kb) * inv_a).clamp(0.0, 255.0);
            frame.rgba[p] = r as u8;
            frame.rgba[p + 1] = g as u8;
            frame.rgba[p + 2] = b as u8;
            frame.rgba[p + 3] = (smooth_a * frame.rgba[p + 3] as f32).round() as u8;
        }
    }
}

/// Crops & aligns all frames into one shared tight bounding box preserving intentional jumps/bob
/// relative to the shared ground baseline.
pub fn register_and_crop_frames(frames: &[RgbaFrame]) -> Vec<RgbaFrame> {
    if frames.is_empty() {
        return Vec::new();
    }
    let w = frames[0].width;
    let h = frames[0].height;
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;

    for fr in frames {
        for y in 0..fr.height {
            for x in 0..fr.width {
                let a = fr.rgba[((y * fr.width + x) * 4 + 3) as usize];
                if a >= 128 {
                    if x < min_x { min_x = x; }
                    if y < min_y { min_y = y; }
                    if x > max_x { max_x = x; }
                    if y > max_y { max_y = y; }
                }
            }
        }
    }

    if min_x > max_x || min_y > max_y {
        return frames.to_vec();
    }

    let pad = 4u32;
    let x0 = min_x.saturating_sub(pad);
    let y0 = min_y.saturating_sub(pad);
    let x1 = (max_x + pad).min(w.saturating_sub(1));
    let y1 = (max_y + pad).min(h.saturating_sub(1));
    let cw = (x1 - x0 + 1).max(2);
    let ch = (y1 - y0 + 1).max(2);

    frames
        .iter()
        .map(|fr| {
            let mut out = vec![0u8; (cw * ch * 4) as usize];
            for y in 0..ch {
                let sy = (y0 + y).min(fr.height - 1);
                let src_row = ((sy * fr.width + x0) * 4) as usize;
                let dst_row = (y * cw * 4) as usize;
                let copy_len = ((fr.width - x0).min(cw) * 4) as usize;
                out[dst_row..dst_row + copy_len].copy_from_slice(&fr.rgba[src_row..src_row + copy_len]);
            }
            RgbaFrame {
                width: cw,
                height: ch,
                rgba: out,
            }
        })
        .collect()
}

fn frame_signature_32(fr: &RgbaFrame) -> Vec<f32> {
    let grid = 32usize;
    let mut sig = vec![0.0f32; grid * grid * 2];
    for gy in 0..grid {
        let sy = ((gy as f32 + 0.5) / grid as f32 * fr.height as f32).min(fr.height.saturating_sub(1) as f32) as u32;
        for gx in 0..grid {
            let sx = ((gx as f32 + 0.5) / grid as f32 * fr.width as f32).min(fr.width.saturating_sub(1) as f32) as u32;
            let i = ((sy * fr.width + sx) * 4) as usize;
            let a = fr.rgba[i + 3] as f32 / 255.0;
            let lum = (0.299 * fr.rgba[i] as f32 + 0.587 * fr.rgba[i + 1] as f32 + 0.114 * fr.rgba[i + 2] as f32) / 255.0;
            let o = (gy * grid + gx) * 2;
            sig[o] = lum * a;
            sig[o + 1] = a;
        }
    }
    sig
}

fn sig_l1(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = 0.0f32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        acc += (x - y).abs();
    }
    acc / a.len().max(1) as f32
}

/// Auto-Loop Seam Picker: finds the cleanest seamless `[start..end)` sub-cycle (length >= `min_frames`)
/// minimizing visual jump + velocity discontinuity across the loop boundary (end -> start).
pub fn pick_best_loop_window(frames: &[RgbaFrame], min_frames: usize) -> (usize, usize, f32) {
    let n = frames.len();
    if n <= 3 {
        return (0, n, 0.0);
    }
    let min_len = min_frames.clamp(4, n);
    let sigs: Vec<Vec<f32>> = frames.iter().map(frame_signature_32).collect();

    let mut best = (0usize, n, f32::INFINITY);
    // Evaluate loop closures `(start, end)` where frame `end` matches `start` (so slice `[start..end)` loops seamlessly!)
    for start in 0..n.saturating_sub(min_len) {
        for end in (start + min_len)..n {
            let d0 = sig_l1(&sigs[end], &sigs[start]);
            let d_prev = if end > 0 && start + 1 < n {
                sig_l1(&sigs[end - 1], &sigs[start])
            } else {
                d0
            };
            let score = d0 * 0.72 + d_prev * 0.28;
            if score < best.2 {
                best = (start, end, score);
            }
        }
    }

    if !best.2.is_finite() {
        let d = sig_l1(&sigs[n - 1], &sigs[0]);
        return (0, n, d);
    }
    best
}

/// Estimates natural stride length in meters per cycle by measuring horizontal foot-band activity
/// in the bottom 18% of solid body height (adapted from Agent Sprite Forge `PHASE_SAMPLE_BAND`).
pub fn estimate_contact_foot_stride(frames: &[RgbaFrame], world_height_m: f32) -> f32 {
    if frames.len() < 4 {
        return 0.0;
    }
    let h = frames[0].height;
    let w = frames[0].width;
    if h < 8 || w < 8 {
        return 0.0;
    }
    let band_y0 = ((h as f32) * 0.82) as u32;
    let mut xs = Vec::with_capacity(frames.len());
    for fr in frames {
        let mut min_x = w;
        let mut max_x = 0u32;
        for y in band_y0..h {
            for x in 0..w {
                if fr.rgba[((y * w + x) * 4 + 3) as usize] >= 128 {
                    if x < min_x { min_x = x; }
                    if x > max_x { max_x = x; }
                }
            }
        }
        if min_x <= max_x {
            xs.push((max_x - min_x) as f32);
        }
    }
    if xs.is_empty() {
        return 0.0;
    }
    let max_span_px = xs.iter().copied().fold(0.0f32, f32::max);
    let min_span_px = xs.iter().copied().fold(f32::INFINITY, f32::min);
    let stride_px = (max_span_px - min_span_px * 0.5).max(0.0);
    let meters_per_px = world_height_m / h.max(1) as f32;
    ((stride_px * meters_per_px * 2.0) * 100.0).round() / 100.0
}

/// Runs the complete `video2dsprite` pipeline on raw RGBA frames and writes:
/// - `<out_dir>/frames/f000.png` .. `fNNN.png` (clean transparent RGBA PNGs)
/// - `<out_dir>/review-sheet.png` (up to 12 frames tiled for instant visual review)
/// - `<out_dir>/sprite-clip.json` (`SpriteClipManifest`)
pub fn write_sprite_clip_package(
    mut raw_frames: Vec<RgbaFrame>,
    opts: &SpriteIngestOptions,
    out_dir: &Path,
) -> Result<SpriteClipManifest, String> {
    if raw_frames.is_empty() {
        return Err("No frames decoded from input video/animation".to_string());
    }
    let key_rgb = opts.key_rgb.unwrap_or_else(|| detect_corner_key_rgb(&raw_frames[0]));
    for fr in &mut raw_frames {
        soft_matte_key_frame(fr, key_rgb, opts.tolerance);
    }

    let registered = register_and_crop_frames(&raw_frames);
    let is_loop = opts.mode.eq_ignore_ascii_case("loop");
    let (start_i, end_i, seam_score) = if is_loop && registered.len() >= opts.min_loop_frames + 2 {
        pick_best_loop_window(&registered, opts.min_loop_frames)
    } else {
        (0, registered.len(), 0.0)
    };
    let chosen = &registered[start_i..end_i.min(registered.len())];
    if chosen.is_empty() {
        return Err("Empty frame range after sprite registration".to_string());
    }

    let stride_m = estimate_contact_foot_stride(chosen, opts.world_height_m);
    let frames_dir = out_dir.join("frames");
    std::fs::create_dir_all(&frames_dir)
        .map_err(|e| format!("Failed creating sprite frames dir: {}", e))?;

    let mut rel_paths = Vec::with_capacity(chosen.len());
    for (idx, fr) in chosen.iter().enumerate() {
        let rel = format!("frames/f{:03}.png", idx);
        let png = crate::encode_rgba_png(fr.width, fr.height, fr.rgba.clone())?;
        std::fs::write(out_dir.join(&rel), png)
            .map_err(|e| format!("Failed writing sprite frame '{}': {}", rel, e))?;
        rel_paths.push(rel);
    }

    // Build compact review sheet (up to 12 evenly spaced frames over dark checker background)
    let tile_count = chosen.len().min(12);
    let cols = 4u32.min(tile_count as u32).max(1);
    let rows = ((tile_count as u32) + cols - 1) / cols;
    let tw = chosen[0].width;
    let th = chosen[0].height;
    let sw = cols * tw;
    let sh = rows * th;
    let mut sheet = vec![0u8; (sw * sh * 4) as usize];
    // Subtle dark checker backdrop so alpha edges are immediately visible
    for y in 0..sh {
        for x in 0..sw {
            let chk = (((x / 8) + (y / 8)) % 2) as u8;
            let bg = if chk == 0 { 36u8 } else { 48u8 };
            let i = ((y * sw + x) * 4) as usize;
            sheet[i] = bg;
            sheet[i + 1] = bg;
            sheet[i + 2] = bg + 4;
            sheet[i + 3] = 255;
        }
    }
    for k in 0..tile_count {
        let src_idx = if tile_count > 1 {
            k * (chosen.len() - 1) / (tile_count - 1)
        } else {
            0
        };
        let fr = &chosen[src_idx];
        let ox = (k as u32 % cols) * tw;
        let oy = (k as u32 / cols) * th;
        for y in 0..th {
            for x in 0..tw {
                let si = ((y * tw + x) * 4) as usize;
                let a = fr.rgba[si + 3] as f32 / 255.0;
                if a <= 0.001 {
                    continue;
                }
                let di = (((oy + y) * sw + (ox + x)) * 4) as usize;
                for c in 0..3 {
                    let fg = fr.rgba[si + c] as f32;
                    let bg = sheet[di + c] as f32;
                    sheet[di + c] = (fg * a + bg * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    let review_png = crate::encode_rgba_png(sw, sh, sheet)?;
    std::fs::write(out_dir.join("review-sheet.png"), review_png)
        .map_err(|e| format!("Failed writing sprite review-sheet.png: {}", e))?;

    let manifest = SpriteClipManifest {
        schema: "aetheria.sprite_clip.v1".to_string(),
        name: opts.name.clone(),
        mode: if is_loop { "loop".into() } else { "one_shot".into() },
        fps: opts.fps.clamp(6, 60),
        width: tw,
        height: th,
        world_height_m: opts.world_height_m,
        stride_m_per_cycle: stride_m,
        loop_range: [start_i, end_i],
        loop_seam_score: (seam_score * 10000.0).round() / 10000.0,
        key_color_hex: format!("#{:02x}{:02x}{:02x}", key_rgb[0], key_rgb[1], key_rgb[2]),
        frames: rel_paths,
    };
    let json_txt = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Failed serializing sprite-clip.json: {}", e))?;
    std::fs::write(out_dir.join("sprite-clip.json"), json_txt)
        .map_err(|e| format!("Failed writing sprite-clip.json: {}", e))?;

    Ok(manifest)
}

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
/// standing cleanly on `y = 0` with automatic facing flip & zero-slide loop timing!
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
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_matte_keying_and_auto_loop_picker_extract_exact_transparent_cycle() {
        // Synthesize a 30-frame magenta-screen animation with true period = 12 frames
        let w = 64u32;
        let h = 64u32;
        let period = 12usize;
        let mut raw = Vec::new();
        for f in 0..30 {
            let phase = (f % period) as f32 / period as f32 * std::f32::consts::TAU;
            let bob_y = (phase.sin() * 4.0).round() as i32;
            let foot_dx = (phase.cos() * 6.0).round() as i32;
            let mut rgba = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    let i = ((y * w + x) * 4) as usize;
                    // Magenta chroma background (#ff00ff)
                    rgba[i] = 255;
                    rgba[i + 1] = 0;
                    rgba[i + 2] = 255;
                    rgba[i + 3] = 255;
                    // Teal hero torso + moving boots
                    let ix = x as i32;
                    let iy = y as i32;
                    let in_body = ix >= 24 && ix <= 40 && iy >= (18 + bob_y) && iy <= (42 + bob_y);
                    let in_foot_l = (ix - (28 + foot_dx)).abs() <= 4 && iy >= 43 && iy <= 56;
                    let in_foot_r = (ix - (36 - foot_dx)).abs() <= 4 && iy >= 43 && iy <= 56;
                    if in_body || in_foot_l || in_foot_r {
                        rgba[i] = 45;
                        rgba[i + 1] = 140;
                        rgba[i + 2] = 155;
                        rgba[i + 3] = 255;
                    }
                }
            }
            raw.push(RgbaFrame { width: w, height: h, rgba });
        }

        let tmp = std::env::temp_dir().join(format!("aetheria_sprite_clip_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let opts = SpriteIngestOptions {
            name: "test_walk".into(),
            mode: "loop".into(),
            fps: 24,
            world_height_m: 1.65,
            key_rgb: None, // auto-detect magenta!
            tolerance: 0.22,
            min_loop_frames: 10,
        };
        let manifest = write_sprite_clip_package(raw, &opts, &tmp).expect("package clip");
        assert_eq!(manifest.key_color_hex, "#ff00ff");
        assert_eq!(manifest.frames.len(), period, "auto-loop picker must find exact 12-frame period");
        assert!(manifest.loop_seam_score < 0.005, "expected near-zero seam score, got {}", manifest.loop_seam_score);
        assert!(tmp.join("sprite-clip.json").is_file());
        assert!(tmp.join("review-sheet.png").is_file());

        // Verify corner pixel in packaged frame 0 is completely transparent
        let f0 = image::open(tmp.join(&manifest.frames[0])).expect("open f0").to_rgba8();
        assert_eq!(f0.get_pixel(0, 0)[3], 0, "background corner must be transparent");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
