//! Orthographic N-angle Turnaround Atlas Baker & QA (`turnaround_bake.rs`).
//!
//! Bakes any 3D asset (VRM/GLB character, `UnifiedAnimeBase`, `CharacterBlueprint`, `CutoutRig`,
//! `visual_hull` mesh, or `sdf_extrude` relief) into a locked-framing N-angle orthographic PNG sprite
//! sheet + `"aetheria.turnaround-atlas/v1"` metadata JSON + Chickxel-style QA report (`pivotDriftPx`,
//! `bboxHeightVarPct`, `missingFrames`, `adjacentSilhouetteIou`).

use crate::camera::Camera3D;
use crate::camera_fit::{solve_ortho_turnaround_camera, solve_union_fit_camera, WorldAabb};
use crate::mesh::MeshData;
use crate::oklab::{oklab_dist_sq, oklab_to_srgb_u8, srgb_u8_to_oklab};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::scene::RigScene;
use crate::schema::{derive_cel_shadow, RigFilmSpec};
use crate::silhouette_qa::extract_silhouette_mask;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnaroundPixelQuantize {
    pub target_w: u32,
    pub target_h: u32,
    #[serde(default)]
    pub max_colors: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnaroundBakeConfig {
    pub frame_width: u32,
    pub frame_height: u32,
    pub frame_count: usize,
    pub angle_offset_deg: f32,
    pub pitch_deg: f32,
    pub ortho: bool,
    pub margin: f32,
    pub columns: Option<usize>,
    pub source_type: String,
    pub pixel_quantize: Option<TurnaroundPixelQuantize>,
}

impl Default for TurnaroundBakeConfig {
    fn default() -> Self {
        Self {
            frame_width: 256,
            frame_height: 256,
            frame_count: 8,
            angle_offset_deg: 0.0,
            pitch_deg: 0.0,
            ortho: true,
            margin: 0.08,
            columns: None,
            source_type: "procedural".to_string(),
            pixel_quantize: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnaroundFrameMeta {
    pub index: usize,
    pub angle_deg: f32,
    pub u: f32,
    pub v: f32,
    pub w: f32,
    pub h: f32,
    pub bbox: [u32; 4],
    pub foot_y_px: f32,
    pub height_px: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnaroundQaReport {
    pub pivot_drift_px: f32,
    pub bbox_height_var_pct: f32,
    pub missing_frames: usize,
    pub adjacent_silhouette_iou: f32,
    pub passed: bool,
    pub strict_passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnaroundAtlasMetadata {
    pub version: String,
    pub source_type: String,
    pub honest_tier: String,
    pub frame_count: usize,
    pub angle_step_deg: f32,
    pub angle_offset_deg: f32,
    pub pitch_deg: f32,
    pub ortho: bool,
    pub frame_width: u32,
    pub frame_height: u32,
    pub columns: usize,
    pub rows: usize,
    pub atlas_width: u32,
    pub atlas_height: u32,
    pub pivot: [f32; 2],
    pub frames: Vec<TurnaroundFrameMeta>,
    pub qa: TurnaroundQaReport,
}

#[derive(Debug, Clone)]
pub struct TurnaroundBakeResult {
    pub frames_rgba: Vec<Vec<u8>>,
    pub atlas_rgba: Vec<u8>,
    pub metadata: TurnaroundAtlasMetadata,
}

pub fn mesh_world_aabb(mesh: &MeshData) -> WorldAabb {
    let mut aabb = WorldAabb::empty();
    for v in &mesh.vertices {
        aabb.include_point(Vec3::from_array(v.pos));
    }
    aabb
}

fn honest_tier_for_source(source_type: &str) -> String {
    match source_type {
        "glb" | "vrm" | "procedural" => "tier0_true_3d".to_string(),
        "image_to_3d" => "tier1_ai_3d_sidecar".to_string(),
        "visual_hull" => "tier2_multiview_visual_hull".to_string(),
        "cutout_25d" => "tier3_discrete_cutout_25d".to_string(),
        "sdf_relief" => "tier3_single_view_relief".to_string(),
        _ => "tier0_true_3d".to_string(),
    }
}

fn build_camera_for_angle(
    aabb: WorldAabb,
    yaw_deg: f32,
    config: &TurnaroundBakeConfig,
    frame_count: usize,
) -> Camera3D {
    let aspect = config.frame_width.max(1) as f32 / config.frame_height.max(1) as f32;
    if config.ortho {
        solve_ortho_turnaround_camera(
            aabb,
            yaw_deg,
            config.pitch_deg,
            aspect,
            config.margin,
            frame_count,
        )
    } else {
        solve_union_fit_camera(
            aabb,
            yaw_deg,
            config.pitch_deg,
            32.0,
            aspect,
            config.margin,
            0.0,
        )
    }
}

fn apply_pixel_quantize_pass(
    rgba: &[u8],
    w: u32,
    h: u32,
    pq: &TurnaroundPixelQuantize,
) -> Vec<u8> {
    let tw = pq.target_w.clamp(16, w.max(16));
    let th = pq.target_h.clamp(16, h.max(16));
    let wu = w as usize;
    let hu = h as usize;
    let twu = tw as usize;
    let thu = th as usize;
    let mut small = vec![0u8; twu * thu * 4];

    for dy in 0..thu {
        let sy = ((dy as f32 + 0.5) * (hu as f32 / thu as f32))
            .floor()
            .clamp(0.0, (hu - 1) as f32) as usize;
        for dx in 0..twu {
            let sx = ((dx as f32 + 0.5) * (wu as f32 / twu as f32))
                .floor()
                .clamp(0.0, (wu - 1) as f32) as usize;
            let src_i = (sy * wu + sx) * 4;
            let dst_i = (dy * twu + dx) * 4;
            if rgba[src_i + 3] >= 128 {
                small[dst_i..dst_i + 3].copy_from_slice(&rgba[src_i..src_i + 3]);
                small[dst_i + 3] = 255;
            }
        }
    }

    if pq.max_colors >= 2 {
        let k = pq.max_colors.min(64);
        let mut samples = Vec::new();
        for px in small.chunks_exact(4) {
            if px[3] >= 128 {
                samples.push(srgb_u8_to_oklab([px[0], px[1], px[2]]));
            }
        }
        if !samples.is_empty() {
            let step = (samples.len() / k).max(1);
            let mut centers: Vec<_> = samples.iter().step_by(step).take(k).copied().collect();
            if !centers.is_empty() {
                for _ in 0..6 {
                    let mut sums = vec![(0.0f32, 0.0f32, 0.0f32, 0usize); centers.len()];
                    for &s in &samples {
                        let mut best_c = 0usize;
                        let mut best_d = f32::INFINITY;
                        for (ci, &c) in centers.iter().enumerate() {
                            let d = oklab_dist_sq(s, c);
                            if d < best_d {
                                best_d = d;
                                best_c = ci;
                            }
                        }
                        sums[best_c].0 += s.l;
                        sums[best_c].1 += s.a;
                        sums[best_c].2 += s.b;
                        sums[best_c].3 += 1;
                    }
                    for (ci, c) in centers.iter_mut().enumerate() {
                        if sums[ci].3 > 0 {
                            let n = sums[ci].3 as f32;
                            c.l = sums[ci].0 / n;
                            c.a = sums[ci].1 / n;
                            c.b = sums[ci].2 / n;
                        }
                    }
                }
                let center_rgb: Vec<[u8; 3]> = centers.iter().map(|&c| oklab_to_srgb_u8(c)).collect();
                for px in small.chunks_exact_mut(4) {
                    if px[3] >= 128 {
                        let lab = srgb_u8_to_oklab([px[0], px[1], px[2]]);
                        let mut best_c = 0usize;
                        let mut best_d = f32::INFINITY;
                        for (ci, &c) in centers.iter().enumerate() {
                            let d = oklab_dist_sq(lab, c);
                            if d < best_d {
                                best_d = d;
                                best_c = ci;
                            }
                        }
                        px[0..3].copy_from_slice(&center_rgb[best_c]);
                    }
                }
            }
        }
    }

    let mut up = vec![0u8; wu * hu * 4];
    for y in 0..hu {
        let sy = ((y as f32 + 0.5) * (thu as f32 / hu as f32))
            .floor()
            .clamp(0.0, (thu - 1) as f32) as usize;
        for x in 0..wu {
            let sx = ((x as f32 + 0.5) * (twu as f32 / wu as f32))
                .floor()
                .clamp(0.0, (twu - 1) as f32) as usize;
            let s = (sy * twu + sx) * 4;
            let d = (y * wu + x) * 4;
            up[d..d + 4].copy_from_slice(&small[s..s + 4]);
        }
    }
    up
}

pub fn measure_rgba_bbox_and_foot(rgba: &[u8], w: u32, h: u32) -> (Option<[u32; 4]>, f32, f32, usize) {
    let (mask, bbox) = extract_silhouette_mask(rgba, w, h);
    let fg_count = mask.iter().filter(|&&b| b).count();
    if fg_count < 8 {
        return (None, 0.0, 0.0, fg_count);
    }
    let foot_y = bbox[3] as f32;
    let height_px = (bbox[3].saturating_sub(bbox[1]) + 1) as f32;
    (Some(bbox), foot_y, height_px, fg_count)
}

pub fn compute_turnaround_qa(
    frames_rgba: &[Vec<u8>],
    w: u32,
    h: u32,
) -> (Vec<([u32; 4], f32, f32)>, TurnaroundQaReport) {
    let mut per_frame = Vec::with_capacity(frames_rgba.len());
    let mut masks = Vec::with_capacity(frames_rgba.len());
    let mut foot_ys = Vec::new();
    let mut heights = Vec::new();
    let mut missing_frames = 0usize;

    for rgba in frames_rgba {
        let (mask, _) = extract_silhouette_mask(rgba, w, h);
        let (bbox_opt, foot_y, height_px, fg_count) = measure_rgba_bbox_and_foot(rgba, w, h);
        if fg_count < 8 {
            missing_frames += 1;
            per_frame.push(([0, 0, 0, 0], 0.0, 0.0));
        } else {
            let bbox = bbox_opt.unwrap_or([0, 0, 0, 0]);
            foot_ys.push(foot_y);
            heights.push(height_px);
            per_frame.push((bbox, foot_y, height_px));
        }
        masks.push(mask);
    }

    let pivot_drift_px = if foot_ys.is_empty() {
        h as f32
    } else {
        let mut sorted = foot_ys.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let median = sorted[sorted.len() / 2];
        foot_ys
            .iter()
            .map(|y| (y - median).abs())
            .fold(0.0f32, f32::max)
    };

    let bbox_height_var_pct = if heights.is_empty() {
        100.0
    } else {
        let mean_h = (heights.iter().sum::<f32>() / heights.len() as f32).max(1.0);
        let min_h = heights.iter().copied().fold(f32::INFINITY, f32::min);
        let max_h = heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        ((max_h - min_h) / mean_h) * 100.0
    };

    let mut min_adj_iou = if masks.len() >= 2 { 1.0f32 } else { 0.0f32 };
    if masks.len() >= 2 {
        for i in 0..masks.len() {
            let a = &masks[i];
            let b = &masks[(i + 1) % masks.len()];
            let mut inter = 0usize;
            let mut uni = 0usize;
            for idx in 0..a.len() {
                if a[idx] && b[idx] {
                    inter += 1;
                }
                if a[idx] || b[idx] {
                    uni += 1;
                }
            }
            let iou = if uni > 0 { inter as f32 / uni as f32 } else { 0.0 };
            min_adj_iou = min_adj_iou.min(iou);
        }
    }

    let passed = missing_frames == 0 && pivot_drift_px <= 2.0 && bbox_height_var_pct <= 4.0;
    let strict_passed = missing_frames == 0
        && pivot_drift_px <= 1.0
        && bbox_height_var_pct <= 2.0
        && min_adj_iou >= 0.75;

    (
        per_frame,
        TurnaroundQaReport {
            pivot_drift_px,
            bbox_height_var_pct,
            missing_frames,
            adjacent_silhouette_iou: min_adj_iou,
            passed,
            strict_passed,
        },
    )
}

fn assemble_atlas_and_metadata(
    frames_rgba: Vec<Vec<u8>>,
    angles_deg: &[f32],
    config: &TurnaroundBakeConfig,
) -> TurnaroundBakeResult {
    let n = frames_rgba.len().max(1);
    let fw = config.frame_width.clamp(32, 1024);
    let fh = config.frame_height.clamp(32, 1024);
    let cols = config
        .columns
        .unwrap_or_else(|| {
            if n <= 4 {
                n
            } else if n <= 8 {
                4
            } else if n <= 16 {
                4
            } else {
                8
            }
        })
        .clamp(1, n);
    let rows = (n + cols - 1) / cols;
    let atlas_w = fw * (cols as u32);
    let atlas_h = fh * (rows as u32);
    let mut atlas_rgba = vec![0u8; (atlas_w as usize) * (atlas_h as usize) * 4];

    for (idx, frame) in frames_rgba.iter().enumerate() {
        let col = (idx % cols) as u32;
        let row = (idx / cols) as u32;
        let dst_x0 = (col * fw) as usize;
        let dst_y0 = (row * fh) as usize;
        for y in 0..(fh as usize) {
            let src_off = y * (fw as usize) * 4;
            let dst_off = ((dst_y0 + y) * (atlas_w as usize) + dst_x0) * 4;
            atlas_rgba[dst_off..dst_off + (fw as usize) * 4]
                .copy_from_slice(&frame[src_off..src_off + (fw as usize) * 4]);
        }
    }

    let (per_frame, qa) = compute_turnaround_qa(&frames_rgba, fw, fh);
    let mut valid_foots: Vec<f32> = per_frame
        .iter()
        .filter_map(|&(b, fy, h)| if h > 0.0 && b[3] > 0 { Some(fy) } else { None })
        .collect();
    valid_foots.sort_by(|a, b| a.total_cmp(b));
    let pivot_y_norm = if valid_foots.is_empty() {
        0.92
    } else {
        (valid_foots[valid_foots.len() / 2] / (fh as f32)).clamp(0.1, 0.99)
    };

    let frames = (0..frames_rgba.len())
        .map(|i| {
            let col = (i % cols) as u32;
            let row = (i / cols) as u32;
            let (bbox, foot_y_px, height_px) = per_frame[i];
            TurnaroundFrameMeta {
                index: i,
                angle_deg: angles_deg[i],
                u: (col * fw) as f32 / (atlas_w as f32),
                v: (row * fh) as f32 / (atlas_h as f32),
                w: (fw as f32) / (atlas_w as f32),
                h: (fh as f32) / (atlas_h as f32),
                bbox,
                foot_y_px,
                height_px,
            }
        })
        .collect();

    let step_deg = 360.0 / (n as f32);
    TurnaroundBakeResult {
        frames_rgba,
        atlas_rgba,
        metadata: TurnaroundAtlasMetadata {
            version: "aetheria.turnaround-atlas/v1".to_string(),
            source_type: config.source_type.clone(),
            honest_tier: honest_tier_for_source(&config.source_type),
            frame_count: n,
            angle_step_deg: step_deg,
            angle_offset_deg: config.angle_offset_deg,
            pitch_deg: config.pitch_deg,
            ortho: config.ortho,
            frame_width: fw,
            frame_height: fh,
            columns: cols,
            rows,
            atlas_width: atlas_w,
            atlas_height: atlas_h,
            pivot: [0.5, pivot_y_norm],
            frames,
            qa,
        },
    }
}

/// Bakes an already uploaded `MeshData` (+ optional texture key) across N orthographic/perspective angles.
pub fn bake_mesh_turnaround(
    renderer: &mut RigRenderer,
    mesh_key: u64,
    tex_key: Option<u64>,
    mesh: &MeshData,
    base_color: [f32; 4],
    config: &TurnaroundBakeConfig,
) -> Result<TurnaroundBakeResult, String> {
    let n = config.frame_count.clamp(4, 64);
    let fw = config.frame_width.clamp(32, 1024);
    let fh = config.frame_height.clamp(32, 1024);
    let aabb = mesh_world_aabb(mesh);
    let item = DrawItem {
        mesh_key,
        object_id: 2,
        model: Mat4::IDENTITY,
        base_color,
        shadow_color: derive_cel_shadow(base_color),
        outline_color: [0.18, 0.14, 0.12, 1.0],
        outline_width: 0.008,
        rim_strength: 0.25,
        fog_strength: 0.0,
        texture_key: tex_key,
        kind: if tex_key.is_some() {
            DrawKind::MToon
        } else {
            DrawKind::Toon
        },
        ..Default::default()
    };

    let mut frames_rgba = Vec::with_capacity(n);
    let mut angles_deg = Vec::with_capacity(n);
    let step = 360.0 / (n as f32);
    for i in 0..n {
        let yaw = (config.angle_offset_deg + step * (i as f32)).rem_euclid(360.0);
        let cam = build_camera_for_angle(aabb, yaw, config, n);
        let light_dir = (cam.eye - cam.target + Vec3::new(0.35, 0.9, 0.35)).normalize_or_zero();
        let mut rgba = renderer.render_frame_rgba(
            fw,
            fh,
            [0.0, 0.0, 0.0, 0.0],
            light_dir,
            &cam,
            std::slice::from_ref(&item),
        )?;
        if let Some(ref pq) = config.pixel_quantize {
            rgba = apply_pixel_quantize_pass(&rgba, fw, fh, pq);
        }
        frames_rgba.push(rgba);
        angles_deg.push(yaw);
    }
    Ok(assemble_atlas_and_metadata(frames_rgba, &angles_deg, config))
}

/// Bakes any `RigFilmSpec` scene (procedural/blueprint/VRM/GLB/cutout/props) at `t_sec`
/// across N orthographic/perspective turnaround angles with transparent background.
pub fn bake_scene_turnaround(
    renderer: &mut RigRenderer,
    spec: &RigFilmSpec,
    project_root: Option<&Path>,
    t_sec: f32,
    config: &TurnaroundBakeConfig,
    aabb_override: Option<WorldAabb>,
) -> Result<TurnaroundBakeResult, String> {
    let n = config.frame_count.clamp(4, 64);
    let fw = config.frame_width.clamp(32, 1024);
    let fh = config.frame_height.clamp(32, 1024);
    let mut scene = RigScene::new(spec.clone(), project_root.map(Path::to_path_buf))?;
    let aabb = aabb_override.unwrap_or_else(|| scene.estimate_subject_aabb_at(t_sec));

    let mut frames_rgba = Vec::with_capacity(n);
    let mut angles_deg = Vec::with_capacity(n);
    let step = 360.0 / (n as f32);
    for i in 0..n {
        let yaw = (config.angle_offset_deg + step * (i as f32)).rem_euclid(360.0);
        let cam = build_camera_for_angle(aabb, yaw, config, n);
        let mut rgba = scene.render_frame_rgba_with_camera(
            renderer,
            t_sec,
            fw,
            fh,
            cam,
            Some([0.0, 0.0, 0.0, 0.0]),
            false,
        )?;
        if let Some(ref pq) = config.pixel_quantize {
            rgba = apply_pixel_quantize_pass(&rgba, fw, fh, pq);
        }
        frames_rgba.push(rgba);
        angles_deg.push(yaw);
    }
    Ok(assemble_atlas_and_metadata(frames_rgba, &angles_deg, config))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::ActorSpec;

    #[test]
    fn ortho_turnaround_bake_16_angles_passes_qa_thresholds() {
        let mut renderer = RigRenderer::new().expect("renderer");
        let spec = RigFilmSpec {
            version: 1,
            width: 256,
            height: 256,
            fps: 24,
            mode: "procedural".into(),
            actors: vec![ActorSpec {
                id: "hero".into(),
                preset: "aria".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let cfg = TurnaroundBakeConfig {
            frame_width: 192,
            frame_height: 192,
            frame_count: 16,
            angle_offset_deg: 0.0,
            pitch_deg: 0.0,
            ortho: true,
            margin: 0.08,
            columns: Some(4),
            source_type: "procedural".into(),
            pixel_quantize: None,
        };
        let res = bake_scene_turnaround(&mut renderer, &spec, None, 0.0, &cfg, None)
            .expect("bake turnaround");
        assert_eq!(res.metadata.frame_count, 16);
        assert_eq!(res.metadata.atlas_width, 192 * 4);
        assert_eq!(res.metadata.atlas_height, 192 * 4);
        assert_eq!(res.metadata.qa.missing_frames, 0);
        assert!(
            res.metadata.qa.pivot_drift_px <= 1.0,
            "pivot drift {}px exceeded 1.0px",
            res.metadata.qa.pivot_drift_px
        );
        assert!(
            res.metadata.qa.bbox_height_var_pct <= 2.0,
            "bbox height var {}% exceeded 2%",
            res.metadata.qa.bbox_height_var_pct
        );
        assert!(
            res.metadata.qa.adjacent_silhouette_iou >= 0.75,
            "adjacent silhouette IoU {} < 0.75",
            res.metadata.qa.adjacent_silhouette_iou
        );
        assert!(res.metadata.qa.strict_passed);
    }

    #[test]
    fn pixel_quantize_produces_crisp_snapped_transparent_atlas() {
        let mut renderer = RigRenderer::new().expect("renderer");
        let sphere = crate::mesh::uv_sphere(0.6, 16, 24);
        renderer.upload_mesh(7001, &sphere);
        let cfg = TurnaroundBakeConfig {
            frame_width: 128,
            frame_height: 128,
            frame_count: 8,
            angle_offset_deg: 0.0,
            pitch_deg: 0.0,
            ortho: true,
            margin: 0.1,
            columns: Some(4),
            source_type: "glb".into(),
            pixel_quantize: Some(TurnaroundPixelQuantize {
                target_w: 32,
                target_h: 32,
                max_colors: 8,
            }),
        };
        let res = bake_mesh_turnaround(
            &mut renderer,
            7001,
            None,
            &sphere,
            [0.92, 0.42, 0.38, 1.0],
            &cfg,
        )
        .expect("bake quantized mesh");
        assert_eq!(res.frames_rgba.len(), 8);
        assert_eq!(res.metadata.qa.missing_frames, 0);
        assert!(res.metadata.qa.pivot_drift_px <= 1.0);
        // Corner pixel stays fully transparent.
        assert_eq!(res.atlas_rgba[3], 0);
    }
}
