//! Prompt 19 — M0 Baseline & Measurement Harness for "Mesin Lukis Terbuka" spike.
//!
//! Modes:
//! - `cargo run -p aetheria-render --example part_spike -- --probe-gpu`
//! - `cargo run -p aetheria-render --example part_spike -- baseline --ref <path>` (or `REF_IMG` env)
//!
//! Outputs (into gitignored `scratch/part_spike/`):
//! - `ref_mask.png`, `baseline_yaw_000.png`..`baseline_yaw_180.png`
//! - `baseline_contact_sheet.png` (ref crop | 0° | 45° | 90° | 180°)
//! - `baseline.json` (IoU, OKLab chamfer, hashes, adapter summary, fixed palette mapping)

use aetheria_render::decal_paint::{paint_to_rgba, PaintOp, PaintSpec, PathCmd, StrokeSpec};
use aetheria_render::part_attach::{prepare_part_set, G4WalkMetrics};
use aetheria_render::part_spec::{PartDecalRef, PartRelSpec, PartSetSpec, PartSpec};
use aetheria_render::renderer::RigRenderer;
use aetheria_render::scene::{demo_12s_film_spec, RigScene};
use aetheria_render::schema::{
    ActorSpec, CameraBeat, RigFilmSpec, StageSpec, StyleOverride, TimelineBeat,
};
use aetheria_render::skeleton::WorldSkeleton;
use image::{ImageBuffer, Rgba, RgbaImage};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

struct RgbaFrame {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn detect_corner_key_rgb(frame: &RgbaFrame) -> [u8; 3] {
    let w = frame.width.max(1) as usize;
    let h = frame.height.max(1) as usize;
    let sample = |x: usize, y: usize| -> [u32; 3] {
        let i = (y * w + x) * 4;
        [
            frame.rgba.get(i).copied().unwrap_or(255) as u32,
            frame.rgba.get(i + 1).copied().unwrap_or(255) as u32,
            frame.rgba.get(i + 2).copied().unwrap_or(255) as u32,
        ]
    };
    let corners = [
        sample(0, 0),
        sample(w - 1, 0),
        sample(0, h - 1),
        sample(w - 1, h - 1),
    ];
    let mut sum = [0u32; 3];
    for c in corners {
        sum[0] += c[0];
        sum[1] += c[1];
        sum[2] += c[2];
    }
    [(sum[0] / 4) as u8, (sum[1] / 4) as u8, (sum[2] / 4) as u8]
}

fn soft_matte_key_frame(frame: &mut RgbaFrame, key_rgb: [u8; 3], tolerance: f32) {
    let tol = tolerance.max(1e-4);
    let kr = key_rgb[0] as f32 / 255.0;
    let kg = key_rgb[1] as f32 / 255.0;
    let kb = key_rgb[2] as f32 / 255.0;
    for px in frame.rgba.chunks_exact_mut(4) {
        let dr = px[0] as f32 / 255.0 - kr;
        let dg = px[1] as f32 / 255.0 - kg;
        let db = px[2] as f32 / 255.0 - kb;
        let dist = ((dr * dr + dg * dg + db * db) / 3.0).sqrt();
        if dist <= tol * 0.5 {
            px[3] = 0;
        } else if dist < tol {
            let t = ((dist - tol * 0.5) / (tol * 0.5)).clamp(0.0, 1.0);
            px[3] = ((px[3] as f32) * t).round() as u8;
        }
    }
}

const RENDER_W: u32 = 512;
const RENDER_H: u32 = 512;
const CLEAR_BG: [u8; 3] = [235, 240, 245];
const YAWS_DEG: [f32; 4] = [0.0, 45.0, 90.0, 180.0];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PaletteMapping {
    rule: String,
    hair: String,
    skin: String,
    shirt: String,
    pants: String,
    shoes: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AngleReport {
    yaw_deg: f32,
    file: String,
    fnv1a_hex: String,
    fg_pixels: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BaselineReport {
    head_commit: String,
    adapter_summary: String,
    ref_width: u32,
    ref_height: u32,
    ref_fg_pixels: usize,
    palette_mapping: PaletteMapping,
    front_iou_256: f32,
    chamfer_ref_to_render_oklab100: f32,
    chamfer_render_to_ref_oklab100: f32,
    angles: Vec<AngleReport>,
    contact_sheet: String,
}

fn fnv1a_64_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn rgb_u8_to_oklab(rgb: [u8; 3]) -> [f32; 3] {
    let r = srgb_to_linear(rgb[0] as f32 / 255.0);
    let g = srgb_to_linear(rgb[1] as f32 / 255.0);
    let b = srgb_to_linear(rgb[2] as f32 / 255.0);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn oklab_to_hex(lab: [f32; 3]) -> String {
    let l_ = lab[0] + 0.3963377774 * lab[1] + 0.2158037573 * lab[2];
    let m_ = lab[0] - 0.1055613458 * lab[1] - 0.0638541728 * lab[2];
    let s_ = lab[0] - 0.0894841775 * lab[1] - 1.2914855480 * lab[2];
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    let r = linear_to_srgb(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s);
    let g = linear_to_srgb(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s);
    let b = linear_to_srgb(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s);
    format!(
        "#{:02x}{:02x}{:02x}",
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8
    )
}

fn oklab_dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dl = a[0] - b[0];
    let da = a[1] - b[1];
    let db = a[2] - b[2];
    dl * dl + da * da + db * db
}

/// Deterministic farthest-point-seeded k-means in OKLab space. Returns `(center, weight)` sorted by weight desc.
fn deterministic_oklab_kmeans(samples: &[[f32; 3]], k: usize) -> Vec<([f32; 3], f32)> {
    if samples.is_empty() || k == 0 {
        return vec![([0.5, 0.0, 0.0], 1.0)];
    }
    let k = k.min(samples.len());
    let mut centers = Vec::with_capacity(k);
    centers.push(samples[0]);
    while centers.len() < k {
        let mut best_idx = 0usize;
        let mut best_d = -1.0f32;
        for (i, &p) in samples.iter().enumerate() {
            let min_d = centers
                .iter()
                .map(|&c| oklab_dist2(p, c))
                .fold(f32::INFINITY, f32::min);
            if min_d > best_d {
                best_d = min_d;
                best_idx = i;
            }
        }
        centers.push(samples[best_idx]);
    }

    let mut counts = vec![0usize; k];
    for _ in 0..12 {
        let mut sums = vec![[0.0f32; 3]; k];
        counts.fill(0);
        for &p in samples {
            let mut bi = 0usize;
            let mut bd = f32::INFINITY;
            for (ci, &c) in centers.iter().enumerate() {
                let d = oklab_dist2(p, c);
                if d < bd {
                    bd = d;
                    bi = ci;
                }
            }
            sums[bi][0] += p[0];
            sums[bi][1] += p[1];
            sums[bi][2] += p[2];
            counts[bi] += 1;
        }
        for ci in 0..k {
            if counts[ci] > 0 {
                let inv = 1.0 / counts[ci] as f32;
                centers[ci] = [sums[ci][0] * inv, sums[ci][1] * inv, sums[ci][2] * inv];
            }
        }
    }

    let total = samples.len() as f32;
    let mut out: Vec<([f32; 3], f32)> = centers
        .into_iter()
        .zip(counts)
        .filter(|&(_, c)| c > 0)
        .map(|(cen, c)| (cen, c as f32 / total))
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

fn chamfer_oklab100(src: &[([f32; 3], f32)], dst: &[([f32; 3], f32)]) -> f32 {
    if src.is_empty() || dst.is_empty() {
        return 100.0;
    }
    let mut sum = 0.0f32;
    for &(c, w) in src {
        let min_d = dst
            .iter()
            .map(|&(d, _)| oklab_dist2(c, d).sqrt())
            .fold(f32::INFINITY, f32::min);
        sum += w * min_d;
    }
    sum * 100.0
}

fn mask_bbox(mask: &[bool], w: u32, h: u32) -> Option<[u32; 4]> {
    let (mut min_x, mut min_y) = (w, h);
    let (mut max_x, mut max_y) = (0u32, 0u32);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if mask[(y * w + x) as usize] {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if any {
        Some([min_x, min_y, max_x - min_x + 1, max_y - min_y + 1])
    } else {
        None
    }
}

/// Letterboxes a foreground mask bbox onto a 256x256 canonical canvas (aspect preserved).
fn rasterize_mask_256(mask: &[bool], w: u32, h: u32, bbox: [u32; 4]) -> Vec<bool> {
    let mut out = vec![false; 256 * 256];
    let [bx, by, bw, bh] = bbox;
    let scale = (256.0 / bw.max(1) as f32).min(256.0 / bh.max(1) as f32);
    let dw = (bw as f32 * scale).round().max(1.0) as u32;
    let dh = (bh as f32 * scale).round().max(1.0) as u32;
    let ox = (256 - dw.min(256)) / 2;
    let oy = (256 - dh.min(256)) / 2;
    for dy in 0..dh.min(256) {
        let sy = by + ((dy as f32 + 0.5) / scale).floor() as u32;
        if sy >= h {
            continue;
        }
        for dx in 0..dw.min(256) {
            let sx = bx + ((dx as f32 + 0.5) / scale).floor() as u32;
            if sx >= w {
                continue;
            }
            if mask[(sy * w + sx) as usize] {
                out[((oy + dy) * 256 + (ox + dx)) as usize] = true;
            }
        }
    }
    out
}

fn compute_iou_256(a: &[bool], b: &[bool]) -> f32 {
    let mut inter = 0usize;
    let mut uni = 0usize;
    for (&x, &y) in a.iter().zip(b.iter()) {
        if x && y {
            inter += 1;
        }
        if x || y {
            uni += 1;
        }
    }
    if uni == 0 {
        0.0
    } else {
        inter as f32 / uni as f32
    }
}

fn dominant_band_hex(
    rgba: &[u8],
    mask: &[bool],
    w: u32,
    bbox: [u32; 4],
    y_lo_frac: f32,
    y_hi_frac: f32,
) -> String {
    let [bx, by, bw, bh] = bbox;
    let y0 = by + (bh as f32 * y_lo_frac).floor() as u32;
    let y1 = (by + (bh as f32 * y_hi_frac).ceil() as u32).min(by + bh);
    let mut samples = Vec::new();
    let step = ((bw * bh) / 12000).max(1) as usize;
    let mut seen = 0usize;
    for y in y0..y1 {
        for x in bx..(bx + bw) {
            let idx = (y * w + x) as usize;
            if mask[idx] {
                if seen % step == 0 {
                    let p = idx * 4;
                    samples.push(rgb_u8_to_oklab([rgba[p], rgba[p + 1], rgba[p + 2]]));
                }
                seen += 1;
            }
        }
    }
    let clusters = deterministic_oklab_kmeans(&samples, 3);
    oklab_to_hex(clusters[0].0)
}

fn build_aria_baseline_spec(yaw_deg: f32, pal: &PaletteMapping) -> Result<RigFilmSpec, String> {
    let spec = RigFilmSpec {
        version: 1,
        mode: "3d-stickman".into(),
        width: RENDER_W,
        height: RENDER_H,
        fps: 30,
        anime_stepped_fps: None,
        render_profile: None,
        painterly_strength: None,
        npr_v3_settings: None,
        audio: None,
        stage: StageSpec {
            preset: Some("studio_putih".into()),
            backdrop_25d: None,
            backdrop_layers: Vec::new(),
            sky_top: Some("#ebf0f5".into()),
            sky_bottom: Some("#ebf0f5".into()),
            ground_color: Some("#dfe6ed".into()),
            props: Vec::new(),
            ..Default::default()
        },
        actors: vec![ActorSpec {
            id: "hero".into(),
            preset: "aria".into(),
            start_pos: [0.0, 0.0, 0.0],
            start_yaw: yaw_deg,
            scale: 1.0,
            style_override: Some(StyleOverride {
                hair: Some(pal.hair.clone()),
                skin: Some(pal.skin.clone()),
                shirt: Some(pal.shirt.clone()),
                pants: Some(pal.pants.clone()),
                shoes: Some(pal.shoes.clone()),
                ..Default::default()
            }),
            hide_mannequin_body: false,
            pointers: Vec::new(),
            attachments: Vec::new(),
            manual_poses: Vec::new(),
            spring_bones: Vec::new(),
            proportions: None,
            model_path: None,
            model_animation: None,
            control_rig_keys: Vec::new(),
            ..Default::default()
        }],
        timeline: vec![TimelineBeat {
            t: [0.0, 1.0],
            actor: "hero".into(),
            base: "idle".into(),
            upper: None,
            upper_weight: None,
            yaw: Some(yaw_deg),
            yaw_to: Some(yaw_deg),
            move_to: None,
            path_points: None,
            orient_to_path: None,
            bvh: None,
            clip_id: None,
            motion_clip: None,
            target_prop: None,
            expr: Some("neutral".into()),
            speaking: None,
            hand_pose: None,
            hand_l_pose: None,
            hand_r_pose: None,
            look_at: None,
            ease: None,
            ..Default::default()
        }],
        camera: vec![CameraBeat {
            t: [0.0, 1.0],
            mode: "static_track".into(),
            target: Some("hero".into()),
            target_pos: Some([0.0, 0.88, 0.0]),
            eye_pos: Some([0.0, 0.96, 2.55]),
            dist: Some(2.55),
            dist_to: None,
            height: Some(0.18),
            angle_deg: Some(0.0),
            angle_to_deg: None,
            fov: Some(36.0),
            roll_deg: None,
            shake: None,
            ease: None,
            ..Default::default()
        }],
        ..Default::default()
    };
    spec.validate()?;
    Ok(spec)
}

fn save_rgba_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let img: RgbaImage = ImageBuffer::from_raw(w, h, rgba.to_vec())
        .ok_or_else(|| format!("Invalid RGBA buffer size for {}x{}", w, h))?;
    img.save(path)
        .map_err(|e| format!("Failed saving '{}': {}", path.display(), e))?;
    std::fs::read(path).map_err(|e| format!("Failed reading '{}': {}", path.display(), e))
}

fn run_baseline(ref_path: &Path) -> Result<(), String> {
    if !ref_path.exists() || !ref_path.is_file() {
        return Err(format!(
            "[PERIKSA] --ref / REF_IMG tidak ditemukan atau bukan berkas: '{}'",
            ref_path.display()
        ));
    }

    let dyn_img = image::open(ref_path).map_err(|e| {
        format!(
            "[PERIKSA] gagal membaca gambar acuan '{}': {}",
            ref_path.display(),
            e
        )
    })?;
    let ref_rgba_img = dyn_img.to_rgba8();
    let (rw, rh) = ref_rgba_img.dimensions();
    let mut ref_frame = RgbaFrame {
        width: rw,
        height: rh,
        rgba: ref_rgba_img.as_raw().clone(),
    };
    let key_rgb = detect_corner_key_rgb(&ref_frame);
    soft_matte_key_frame(&mut ref_frame, key_rgb, 0.14);

    let ref_mask: Vec<bool> = ref_frame
        .rgba
        .chunks_exact(4)
        .map(|px| px[3] > 96)
        .collect();
    let ref_fg_pixels = ref_mask.iter().filter(|&&b| b).count();
    let ref_bbox = mask_bbox(&ref_mask, rw, rh)
        .ok_or_else(|| "[PERIKSA] mask latar-depan gambar acuan kosong".to_string())?;

    let pal = PaletteMapping {
        rule: "5-band vertical bbox dominant OKLab k=3 (hair 0-22%, skin 22-38%, shirt 38-62%, pants 62-82%, shoes 82-100%)".to_string(),
        hair: dominant_band_hex(&ref_frame.rgba, &ref_mask, rw, ref_bbox, 0.00, 0.22),
        skin: dominant_band_hex(&ref_frame.rgba, &ref_mask, rw, ref_bbox, 0.22, 0.38),
        shirt: dominant_band_hex(&ref_frame.rgba, &ref_mask, rw, ref_bbox, 0.38, 0.62),
        pants: dominant_band_hex(&ref_frame.rgba, &ref_mask, rw, ref_bbox, 0.62, 0.82),
        shoes: dominant_band_hex(&ref_frame.rgba, &ref_mask, rw, ref_bbox, 0.82, 1.00),
    };

    let mut renderer = RigRenderer::new()?;
    let adapter_summary = renderer.adapter_summary().to_string();

    let out_dir = PathBuf::from("scratch/part_spike");
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| format!("Failed creating '{}': {}", out_dir.display(), e))?;

    // Save ref mask visualization
    let mut mask_rgba = vec![0u8; (rw * rh * 4) as usize];
    for (i, &fg) in ref_mask.iter().enumerate() {
        let p = i * 4;
        let v = if fg { 255 } else { 0 };
        mask_rgba[p..p + 4].copy_from_slice(&[v, v, v, 255]);
    }
    save_rgba_png(&out_dir.join("ref_mask.png"), rw, rh, &mask_rgba)?;

    let mut angles = Vec::new();
    let mut rendered_imgs: Vec<RgbaImage> = Vec::new();
    let mut front_iou = 0.0f32;
    let mut front_render_samples: Vec<[f32; 3]> = Vec::new();

    for &yaw in &YAWS_DEG {
        let spec = build_aria_baseline_spec(yaw, &pal)?;
        let mut scene = RigScene::new(spec, None)?;
        let rgba = scene.render_frame_rgba(&mut renderer, 0.0, RENDER_W, RENDER_H)?;
        let fname = format!("baseline_yaw_{:03}.png", yaw as u32);
        let png_bytes = save_rgba_png(&out_dir.join(&fname), RENDER_W, RENDER_H, &rgba)?;

        let r_mask: Vec<bool> = rgba
            .chunks_exact(4)
            .map(|px| {
                (px[0] as i32 - CLEAR_BG[0] as i32).abs()
                    + (px[1] as i32 - CLEAR_BG[1] as i32).abs()
                    + (px[2] as i32 - CLEAR_BG[2] as i32).abs()
                    > 18
            })
            .collect();
        let fg_pixels = r_mask.iter().filter(|&&b| b).count();

        if yaw == 0.0 {
            if let Some(rb) = mask_bbox(&r_mask, RENDER_W, RENDER_H) {
                let m_ref = rasterize_mask_256(&ref_mask, rw, rh, ref_bbox);
                let m_ren = rasterize_mask_256(&r_mask, RENDER_W, RENDER_H, rb);
                front_iou = compute_iou_256(&m_ref, &m_ren);
            }
            let step = (fg_pixels / 8000).max(1);
            let mut seen = 0usize;
            for (i, &fg) in r_mask.iter().enumerate() {
                if fg {
                    if seen % step == 0 {
                        let p = i * 4;
                        front_render_samples.push(rgb_u8_to_oklab([
                            rgba[p],
                            rgba[p + 1],
                            rgba[p + 2],
                        ]));
                    }
                    seen += 1;
                }
            }
        }

        let img = ImageBuffer::from_raw(RENDER_W, RENDER_H, rgba)
            .ok_or_else(|| "Failed building render image".to_string())?;
        rendered_imgs.push(img);
        angles.push(AngleReport {
            yaw_deg: yaw,
            file: fname,
            fnv1a_hex: fnv1a_64_hex(&png_bytes),
            fg_pixels,
        });
    }

    // OKLab k=6 palette chamfer
    let mut ref_samples = Vec::new();
    let r_step = (ref_fg_pixels / 8000).max(1);
    let mut r_seen = 0usize;
    for (i, &fg) in ref_mask.iter().enumerate() {
        if fg {
            if r_seen % r_step == 0 {
                let p = i * 4;
                ref_samples.push(rgb_u8_to_oklab([
                    ref_frame.rgba[p],
                    ref_frame.rgba[p + 1],
                    ref_frame.rgba[p + 2],
                ]));
            }
            r_seen += 1;
        }
    }
    let ref_pal = deterministic_oklab_kmeans(&ref_samples, 6);
    let ren_pal = deterministic_oklab_kmeans(&front_render_samples, 6);
    let chamfer_r2m = chamfer_oklab100(&ref_pal, &ren_pal);
    let chamfer_m2r = chamfer_oklab100(&ren_pal, &ref_pal);

    // Build 5-panel contact sheet: [ref crop | 0° | 45° | 90° | 180°]
    let [bx, by, bw, bh] = ref_bbox;
    let cropped_ref = image::imageops::crop_imm(&ref_rgba_img, bx, by, bw, bh).to_image();
    let ref_panel = image::imageops::resize(
        &cropped_ref,
        RENDER_W,
        RENDER_H,
        image::imageops::FilterType::Triangle,
    );
    let mut sheet = RgbaImage::from_pixel(RENDER_W * 5, RENDER_H, Rgba([24, 24, 28, 255]));
    image::imageops::overlay(&mut sheet, &ref_panel, 0, 0);
    for (idx, im) in rendered_imgs.iter().enumerate() {
        image::imageops::overlay(&mut sheet, im, ((idx + 1) as u32 * RENDER_W) as i64, 0);
    }
    let sheet_path = out_dir.join("baseline_contact_sheet.png");
    sheet
        .save(&sheet_path)
        .map_err(|e| format!("Failed saving contact sheet: {}", e))?;

    let report = BaselineReport {
        head_commit: "93ca8e6".to_string(),
        adapter_summary,
        ref_width: rw,
        ref_height: rh,
        ref_fg_pixels,
        palette_mapping: pal,
        front_iou_256: front_iou,
        chamfer_ref_to_render_oklab100: chamfer_r2m,
        chamfer_render_to_ref_oklab100: chamfer_m2r,
        angles,
        contact_sheet: sheet_path.display().to_string(),
    };
    let json_txt = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("Failed serializing baseline report: {}", e))?;
    std::fs::write(out_dir.join("baseline.json"), &json_txt)
        .map_err(|e| format!("Failed writing baseline.json: {}", e))?;

    println!("{}", json_txt);
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct M1DecalReport {
    name: String,
    size: [u32; 2],
    op_count: usize,
    spec_bytes: usize,
    raster_ms: f64,
    fnv1a_run1: String,
    fnv1a_run2: String,
    g1_deterministic: bool,
    g3_under_500ms: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct M1Summary {
    head_commit: String,
    decals: Vec<M1DecalReport>,
    contact_sheet: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct M2AngleMetric {
    yaw_deg: f32,
    fnv1a_hex: String,
    render_ms: f64,
    changed_pixels_vs_baseline: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct M2TargetReport {
    name: String,
    part_count: usize,
    total_vertices: usize,
    total_indices: usize,
    spec_bytes: usize,
    cpu_mesh_fnv1a: String,
    g3_verts_ok: bool,
    g5_all_angles_changed: bool,
    angles: Vec<M2AngleMetric>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct M2Summary {
    head_commit: String,
    adapter_summary: String,
    g6_ref_status: String,
    g7_baseline_invariance_ok: bool,
    g7_baseline_hashes: Vec<String>,
    g4_walk_120f: G4WalkMetrics,
    targets: Vec<M2TargetReport>,
    ab_sheet: String,
}

fn default_spike_palette() -> PaletteMapping {
    PaletteMapping {
        rule: "spike-fixed-5band-aria-traveler".to_string(),
        hair: "#2a2438".to_string(),
        skin: "#f2cfb6".to_string(),
        shirt: "#2d3b5e".to_string(),
        pants: "#3a3646".to_string(),
        shoes: "#4a3222".to_string(),
    }
}

fn stroke(color: &str, w: f32) -> Option<StrokeSpec> {
    Some(StrokeSpec {
        color: color.into(),
        w,
    })
}

fn build_m1_decals() -> HashMap<String, PaintSpec> {
    let mut map = HashMap::new();

    // 1. cloak_border.json — deep indigo cloth + woven gold geometric border + repeating diamonds
    map.insert(
        "cloak_border.json".to_string(),
        PaintSpec {
            version: 1,
            size: [512, 512],
            ops: vec![
                PaintOp::GradLinear {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 0.0,
                    y1: 512.0,
                    stops: vec![
                        (0.0, "#242c47".into()),
                        (0.65, "#1c2238".into()),
                        (1.0, "#15192b".into()),
                    ],
                    rect: None,
                },
                PaintOp::Rect {
                    x: 0.0,
                    y: 410.0,
                    w: 512.0,
                    h: 18.0,
                    radius: 0.0,
                    color: Some("#d4a243".into()),
                    stroke: stroke("#1a1622", 3.0),
                },
                PaintOp::Rect {
                    x: 0.0,
                    y: 472.0,
                    w: 512.0,
                    h: 14.0,
                    radius: 0.0,
                    color: Some("#d4a243".into()),
                    stroke: stroke("#1a1622", 2.5),
                },
                PaintOp::Repeat {
                    count: 8,
                    dx: 64.0,
                    dy: 0.0,
                    op_ref: Box::new(PaintOp::Poly {
                        points: vec![[32.0, 432.0], [54.0, 450.0], [32.0, 468.0], [10.0, 450.0]],
                        color: Some("#e8dec8".into()),
                        stroke: stroke("#d4a243", 3.0),
                    }),
                },
                PaintOp::Path {
                    d: vec![
                        PathCmd::MoveOrLine(("M".into(), 0.0, 396.0)),
                        PathCmd::MoveOrLine(("L".into(), 512.0, 396.0)),
                    ],
                    fill: None,
                    stroke: stroke("#e8dec8", 4.0),
                },
            ],
        },
    );

    // 2. satchel_flap.json — warm leather grain + stitched cream border + brass buckle clasp
    map.insert(
        "satchel_flap.json".to_string(),
        PaintSpec {
            version: 1,
            size: [512, 512],
            ops: vec![
                PaintOp::GradLinear {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 0.0,
                    y1: 512.0,
                    stops: vec![
                        (0.0, "#7d5536".into()),
                        (0.6, "#664329".into()),
                        (1.0, "#4f321e".into()),
                    ],
                    rect: None,
                },
                PaintOp::Rect {
                    x: 24.0,
                    y: 24.0,
                    w: 464.0,
                    h: 464.0,
                    radius: 28.0,
                    color: None,
                    stroke: stroke("#e8dec8", 7.0),
                },
                PaintOp::Rect {
                    x: 212.0,
                    y: 300.0,
                    w: 88.0,
                    h: 132.0,
                    radius: 14.0,
                    color: Some("#d4a243".into()),
                    stroke: stroke("#1a1622", 8.0),
                },
                PaintOp::Rect {
                    x: 234.0,
                    y: 326.0,
                    w: 44.0,
                    h: 76.0,
                    radius: 6.0,
                    color: Some("#4f321e".into()),
                    stroke: stroke("#1a1622", 4.0),
                },
                PaintOp::Ellipse {
                    cx: 256.0,
                    cy: 364.0,
                    rx: 10.0,
                    ry: 10.0,
                    color: Some("#e8dec8".into()),
                    stroke: stroke("#1a1622", 3.0),
                },
            ],
        },
    );

    // 3. boot_trim.json — dark espresso leather cuff + gold lacing studs & trim band
    map.insert(
        "boot_trim.json".to_string(),
        PaintSpec {
            version: 1,
            size: [512, 512],
            ops: vec![
                PaintOp::Fill {
                    color: "#4a3222".into(),
                },
                PaintOp::Rect {
                    x: 0.0,
                    y: 44.0,
                    w: 512.0,
                    h: 64.0,
                    radius: 0.0,
                    color: Some("#d4a243".into()),
                    stroke: stroke("#1a1622", 6.0),
                },
                PaintOp::Rect {
                    x: 0.0,
                    y: 130.0,
                    w: 512.0,
                    h: 22.0,
                    radius: 0.0,
                    color: Some("#e8dec8".into()),
                    stroke: None,
                },
                PaintOp::Repeat {
                    count: 8,
                    dx: 64.0,
                    dy: 0.0,
                    op_ref: Box::new(PaintOp::Ellipse {
                        cx: 32.0,
                        cy: 76.0,
                        rx: 12.0,
                        ry: 12.0,
                        color: Some("#1a1622".into()),
                        stroke: stroke("#e8dec8", 3.0),
                    }),
                },
                PaintOp::Path {
                    d: vec![
                        PathCmd::MoveOrLine(("M".into(), 0.0, 420.0)),
                        PathCmd::Cubic(("C".into(), 128.0, 380.0, 384.0, 460.0, 512.0, 420.0)),
                        PathCmd::MoveOrLine(("L".into(), 512.0, 512.0)),
                        PathCmd::MoveOrLine(("L".into(), 0.0, 512.0)),
                        PathCmd::Close(["Z".into()]),
                    ],
                    fill: Some("#2b1c14".into()),
                    stroke: stroke("#1a1622", 4.0),
                },
            ],
        },
    );

    map
}

fn build_satchel_parts() -> Vec<PartSpec> {
    vec![
        PartSpec {
            id: "satchel_body".into(),
            bone: "Pelvis".into(),
            prim: "box".into(),
            size: Some([0.15, 0.16, 0.08]),
            round: Some(0.014),
            profile: None,
            path: None,
            radius_profile: None,
            color: "#6b4a2f".into(),
            at: [0.16, -0.02, 0.02],
            rot_deg: [0.0, 90.0, -6.0],
            rel: None,
            decal: None,
            mirror_bone: None,
            modifiers: Vec::new(),
            spring: None,
        },
        PartSpec {
            id: "satchel_flap".into(),
            bone: "Pelvis".into(),
            prim: "box".into(),
            size: Some([0.155, 0.09, 0.028]),
            round: Some(0.008),
            profile: None,
            path: None,
            radius_profile: None,
            color: "#8a623f".into(),
            at: [0.02, -0.02, 0.0],
            rot_deg: [0.0, 90.0, -6.0],
            rel: Some(PartRelSpec {
                place_on: Some("satchel_body".into()),
                face: Some("+y".into()),
                gap: -0.015,
                align_axis: None,
                align_to: None,
            }),
            decal: Some(PartDecalRef {
                target_face: Some("+z".into()),
                paint: "satchel_flap.json".into(),
            }),
            mirror_bone: None,
            modifiers: Vec::new(),
            spring: None,
        },
        PartSpec {
            id: "satchel_strap".into(),
            bone: "SpineUpper".into(),
            prim: "sweep".into(),
            size: Some([0.04, 0.04, 0.012]),
            round: None,
            profile: None,
            path: Some(vec![
                [-0.14, 0.18, 0.07],
                [-0.04, 0.08, 0.125],
                [0.06, -0.06, 0.12],
                [0.14, -0.22, 0.06],
                [0.16, -0.34, 0.01],
            ]),
            radius_profile: Some(vec![0.022, 0.024, 0.024, 0.022, 0.020]),
            color: "#4a3222".into(),
            at: [0.0, 0.0, 0.0],
            rot_deg: [0.0, 0.0, 0.0],
            rel: None,
            decal: None,
            mirror_bone: None,
            modifiers: Vec::new(),
            spring: None,
        },
    ]
}

fn build_boots_parts() -> Vec<PartSpec> {
    vec![
        PartSpec {
            id: "boot_shaft_l".into(),
            bone: "FootL".into(),
            prim: "lathe".into(),
            size: None,
            round: None,
            profile: Some(vec![
                [0.18, 0.066],
                [0.12, 0.056],
                [0.05, 0.052],
                [0.0, 0.064],
            ]),
            path: None,
            radius_profile: None,
            color: "#4a3222".into(),
            at: [0.0, -0.02, -0.01],
            rot_deg: [0.0, 0.0, 0.0],
            rel: None,
            decal: None,
            mirror_bone: Some("FootR".into()),
            modifiers: Vec::new(),
            spring: None,
        },
        PartSpec {
            id: "boot_toe_l".into(),
            bone: "FootL".into(),
            prim: "box".into(),
            size: Some([0.11, 0.075, 0.15]),
            round: Some(0.022),
            profile: None,
            path: None,
            radius_profile: None,
            color: "#3b2619".into(),
            at: [0.0, -0.06, -0.03],
            rot_deg: [0.0, 0.0, 0.0],
            rel: Some(PartRelSpec {
                place_on: Some("boot_shaft_l".into()),
                face: Some("+z".into()),
                gap: -0.04,
                align_axis: None,
                align_to: None,
            }),
            decal: None,
            mirror_bone: Some("FootR".into()),
            modifiers: Vec::new(),
            spring: None,
        },
        PartSpec {
            id: "boot_cuff_l".into(),
            bone: "FootL".into(),
            prim: "lathe".into(),
            size: None,
            round: None,
            profile: Some(vec![[0.21, 0.076], [0.16, 0.072]]),
            path: None,
            radius_profile: None,
            color: "#d4a243".into(),
            at: [0.0, -0.02, -0.01],
            rot_deg: [0.0, 0.0, 0.0],
            rel: None,
            decal: Some(PartDecalRef {
                target_face: None,
                paint: "boot_trim.json".into(),
            }),
            mirror_bone: Some("FootR".into()),
            modifiers: Vec::new(),
            spring: None,
        },
    ]
}

fn build_cloak_rigid_parts() -> Vec<PartSpec> {
    vec![
        PartSpec {
            id: "cloak_back".into(),
            bone: "SpineUpper".into(),
            prim: "sweep".into(),
            size: Some([0.36, 0.06, 0.028]),
            round: None,
            profile: None,
            path: Some(vec![
                [0.0, 0.18, -0.10],
                [0.0, 0.04, -0.17],
                [0.0, -0.18, -0.22],
                [0.0, -0.44, -0.27],
                [0.0, -0.68, -0.31],
            ]),
            radius_profile: Some(vec![0.18, 0.22, 0.27, 0.32, 0.36]),
            color: "#242c47".into(),
            at: [0.0, 0.0, 0.0],
            rot_deg: [0.0, 0.0, 0.0],
            rel: None,
            decal: Some(PartDecalRef {
                target_face: None,
                paint: "cloak_border.json".into(),
            }),
            mirror_bone: None,
            modifiers: Vec::new(),
            spring: None,
        },
        PartSpec {
            id: "cloak_clasp".into(),
            bone: "SpineUpper".into(),
            prim: "sphere".into(),
            size: Some([0.055, 0.055, 0.032]),
            round: None,
            profile: None,
            path: None,
            radius_profile: None,
            color: "#d4a243".into(),
            at: [0.0, 0.16, 0.11],
            rot_deg: [0.0, 0.0, 0.0],
            rel: None,
            decal: None,
            mirror_bone: None,
            modifiers: Vec::new(),
            spring: None,
        },
    ]
}

fn count_changed_pixels(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(pa, pb)| {
            (pa[0] as i32 - pb[0] as i32).abs()
                + (pa[1] as i32 - pb[1] as i32).abs()
                + (pa[2] as i32 - pb[2] as i32).abs()
                > 12
        })
        .count()
}

fn eval_g4_on_demo_walk(
    prepared: &aetheria_render::part_attach::PreparedPartSet,
) -> Result<G4WalkMetrics, String> {
    let film = demo_12s_film_spec();
    let scene = RigScene::new(film, None)?;
    let actor = &scene.spec.actors[0];
    let a_props = scene.actor_props(actor);
    let prop_map: HashMap<String, &aetheria_render::schema::PropSpec> = scene
        .spec
        .stage
        .props
        .iter()
        .map(|p| (p.id.clone(), p))
        .collect();
    let mut skeletons = Vec::with_capacity(120);
    for f in 0..120 {
        let t = f as f32 / 30.0;
        let (_, pose) = scene.eval_actor_pose_public(actor, &prop_map, t);
        skeletons.push(WorldSkeleton::solve(&pose, a_props, actor.scale));
    }
    Ok(prepared.evaluate_g4_over_frames(&skeletons))
}

fn run_spike() -> Result<(), String> {
    let out_dir = PathBuf::from("scratch/part_spike");
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| format!("Failed creating {}: {}", out_dir.display(), e))?;

    // === M1: 3 Decals ===
    let decals_map = build_m1_decals();
    let decal_order = ["cloak_border.json", "satchel_flap.json", "boot_trim.json"];
    let mut m1_reports = Vec::new();
    let mut m1_sheet = RgbaImage::from_pixel(512 * 3, 512, Rgba([20, 20, 26, 255]));

    for (idx, name) in decal_order.iter().enumerate() {
        let spec = &decals_map[*name];
        let spec_json = serde_json::to_string_pretty(spec)
            .map_err(|e| format!("Serialize decal {} failed: {}", name, e))?;
        std::fs::write(out_dir.join(name), &spec_json)
            .map_err(|e| format!("Write decal {} failed: {}", name, e))?;

        let t0 = Instant::now();
        let rgba1 = paint_to_rgba(spec)?;
        let raster_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let rgba2 = paint_to_rgba(spec)?;
        let h1 = fnv1a_64_hex(&rgba1);
        let h2 = fnv1a_64_hex(&rgba2);

        let img: RgbaImage = ImageBuffer::from_raw(spec.size[0], spec.size[1], rgba1)
            .ok_or_else(|| format!("Bad decal buffer for {}", name))?;
        image::imageops::overlay(&mut m1_sheet, &img, (idx as u32 * 512) as i64, 0);

        m1_reports.push(M1DecalReport {
            name: (*name).to_string(),
            size: spec.size,
            op_count: spec.ops.len(),
            spec_bytes: spec_json.len(),
            raster_ms,
            fnv1a_run1: h1.clone(),
            fnv1a_run2: h2.clone(),
            g1_deterministic: h1 == h2,
            g3_under_500ms: raster_ms <= 500.0,
        });
    }

    let m1_sheet_path = out_dir.join("m1_decal_sheet.png");
    m1_sheet
        .save(&m1_sheet_path)
        .map_err(|e| format!("Failed saving m1_decal_sheet.png: {}", e))?;
    let m1_summary = M1Summary {
        head_commit: "93ca8e6".to_string(),
        decals: m1_reports,
        contact_sheet: m1_sheet_path.display().to_string(),
    };
    let m1_json = serde_json::to_string_pretty(&m1_summary)
        .map_err(|e| format!("Serialize m1.json failed: {}", e))?;
    std::fs::write(out_dir.join("m1.json"), &m1_json)
        .map_err(|e| format!("Write m1.json failed: {}", e))?;

    // === M2: Baseline + 3 Targets + Combined ===
    let mut renderer = RigRenderer::new()?;
    let adapter_summary = renderer.adapter_summary().to_string();
    let pal = default_spike_palette();
    let tile_w: u32 = 384;
    let tile_h: u32 = 384;

    let mut baseline_frames: Vec<Vec<u8>> = Vec::new();
    let mut g7_hashes: Vec<String> = Vec::new();
    let mut g7_ok = true;
    let mut ab_sheet = RgbaImage::from_pixel(tile_w * 4, tile_h * 5, Rgba([22, 22, 28, 255]));

    for (ci, &yaw) in YAWS_DEG.iter().enumerate() {
        let film = build_aria_baseline_spec(yaw, &pal)?;
        let mut scene_a = RigScene::new(film.clone(), None)?;
        let mut scene_b = RigScene::new(film, None)?;
        let rgba_orig = scene_a.render_frame_rgba(&mut renderer, 0.0, tile_w, tile_h)?;
        let rgba_noop = scene_b.render_frame_rgba_with_hook(
            &mut renderer,
            0.0,
            tile_w,
            tile_h,
            None,
            |_, _, _, _| {},
        )?;
        let h_orig = fnv1a_64_hex(&rgba_orig);
        let h_noop = fnv1a_64_hex(&rgba_noop);
        if h_orig != h_noop {
            g7_ok = false;
        }
        g7_hashes.push(h_orig);
        let img = ImageBuffer::from_raw(tile_w, tile_h, rgba_orig.clone())
            .ok_or_else(|| "Bad baseline tile".to_string())?;
        image::imageops::overlay(&mut ab_sheet, &img, (ci as u32 * tile_w) as i64, 0);
        baseline_frames.push(rgba_orig);
    }

    let mut combined_parts = Vec::new();
    combined_parts.extend(build_satchel_parts());
    combined_parts.extend(build_boots_parts());
    combined_parts.extend(build_cloak_rigid_parts());

    let target_specs: Vec<(&str, PartSetSpec)> = vec![
        (
            "satchel",
            PartSetSpec {
                version: 1,
                parts: build_satchel_parts(),
            },
        ),
        (
            "boots",
            PartSetSpec {
                version: 1,
                parts: build_boots_parts(),
            },
        ),
        (
            "cloak_rigid",
            PartSetSpec {
                version: 1,
                parts: build_cloak_rigid_parts(),
            },
        ),
        (
            "combined",
            PartSetSpec {
                version: 1,
                parts: combined_parts,
            },
        ),
    ];

    let mut target_reports = Vec::new();
    let mut g4_combined: Option<G4WalkMetrics> = None;

    for (ri, (name, spec)) in target_specs.iter().enumerate() {
        let spec_json = serde_json::to_string_pretty(spec)
            .map_err(|e| format!("Serialize {} failed: {}", name, e))?;
        if *name == "combined" {
            std::fs::write(out_dir.join("sample_combined_spec.json"), &spec_json)
                .map_err(|e| format!("Write sample_combined_spec.json failed: {}", e))?;
        }
        let prepared = prepare_part_set(spec, &decals_map, None)?;
        let mut cpu_bytes = Vec::new();
        for p in &prepared.parts {
            cpu_bytes.extend_from_slice(bytemuck::cast_slice(&p.mesh.vertices));
            cpu_bytes.extend_from_slice(bytemuck::cast_slice(&p.mesh.indices));
        }
        let cpu_mesh_fnv1a = fnv1a_64_hex(&cpu_bytes);

        if *name == "combined" {
            g4_combined = Some(eval_g4_on_demo_walk(&prepared)?);
        }

        let mut angles = Vec::new();
        let mut all_changed = true;
        for (ci, &yaw) in YAWS_DEG.iter().enumerate() {
            let film = build_aria_baseline_spec(yaw, &pal)?;
            let mut scene = RigScene::new(film, None)?;
            let t0 = Instant::now();
            let rgba = scene.render_frame_rgba_with_hook(
                &mut renderer,
                0.0,
                tile_w,
                tile_h,
                None,
                |_actor, skel, rend, items| {
                    prepared.emit_draw_items(skel, rend, items);
                },
            )?;
            let render_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let changed = count_changed_pixels(&baseline_frames[ci], &rgba);
            if changed == 0 {
                all_changed = false;
            }
            let img = ImageBuffer::from_raw(tile_w, tile_h, rgba.clone())
                .ok_or_else(|| format!("Bad tile for {}", name))?;
            image::imageops::overlay(
                &mut ab_sheet,
                &img,
                (ci as u32 * tile_w) as i64,
                ((ri + 1) as u32 * tile_h) as i64,
            );
            angles.push(M2AngleMetric {
                yaw_deg: yaw,
                fnv1a_hex: fnv1a_64_hex(&rgba),
                render_ms,
                changed_pixels_vs_baseline: changed,
            });
        }

        target_reports.push(M2TargetReport {
            name: (*name).to_string(),
            part_count: prepared.parts.len(),
            total_vertices: prepared.total_vertices,
            total_indices: prepared.total_indices,
            spec_bytes: spec_json.len(),
            cpu_mesh_fnv1a,
            g3_verts_ok: prepared.total_vertices <= 20_000,
            g5_all_angles_changed: all_changed,
            angles,
        });
    }

    let ab_sheet_path = out_dir.join("m2_ab_sheet.png");
    ab_sheet
        .save(&ab_sheet_path)
        .map_err(|e| format!("Failed saving m2_ab_sheet.png: {}", e))?;

    let m2_summary = M2Summary {
        head_commit: "93ca8e6".to_string(),
        adapter_summary,
        g6_ref_status: "Terblokir — tidak ada REF_IMG dari owner".to_string(),
        g7_baseline_invariance_ok: g7_ok,
        g7_baseline_hashes: g7_hashes,
        g4_walk_120f: g4_combined.ok_or_else(|| "Missing G4 combined result".to_string())?,
        targets: target_reports,
        ab_sheet: ab_sheet_path.display().to_string(),
    };
    let m2_json = serde_json::to_string_pretty(&m2_summary)
        .map_err(|e| format!("Serialize m2.json failed: {}", e))?;
    std::fs::write(out_dir.join("m2.json"), &m2_json)
        .map_err(|e| format!("Write m2.json failed: {}", e))?;

    println!("{}", m2_json);
    Ok(())
}

fn run_validate_render(spec_path: &Path, out_dir: &Path) -> Result<(), String> {
    let raw = std::fs::read_to_string(spec_path)
        .map_err(|e| format!("[PERIKSA] gagal membaca '{}': {}", spec_path.display(), e))?;
    let spec: PartSetSpec = serde_json::from_str(&raw)
        .map_err(|e| format!("[PERIKSA] JSON PartSetSpec tidak valid: {}", e))?;
    let base_dir = spec_path.parent();
    let prepared = prepare_part_set(&spec, &HashMap::new(), base_dir)?;
    let g4 = eval_g4_on_demo_walk(&prepared)?;

    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("Failed creating {}: {}", out_dir.display(), e))?;
    let mut renderer = RigRenderer::new()?;
    let pal = default_spike_palette();
    let tile_w: u32 = 384;
    let tile_h: u32 = 384;
    let mut sheet = RgbaImage::from_pixel(tile_w * 4, tile_h, Rgba([22, 22, 28, 255]));
    let mut hashes = Vec::new();

    for (ci, &yaw) in YAWS_DEG.iter().enumerate() {
        let film = build_aria_baseline_spec(yaw, &pal)?;
        let mut scene = RigScene::new(film, None)?;
        let rgba = scene.render_frame_rgba_with_hook(
            &mut renderer,
            0.0,
            tile_w,
            tile_h,
            None,
            |_actor, skel, rend, items| {
                prepared.emit_draw_items(skel, rend, items);
            },
        )?;
        hashes.push(fnv1a_64_hex(&rgba));
        let img = ImageBuffer::from_raw(tile_w, tile_h, rgba)
            .ok_or_else(|| "Bad validate tile".to_string())?;
        image::imageops::overlay(&mut sheet, &img, (ci as u32 * tile_w) as i64, 0);
    }

    let sheet_path = out_dir.join("validate_sheet.png");
    sheet
        .save(&sheet_path)
        .map_err(|e| format!("Failed saving validate_sheet.png: {}", e))?;
    let report = serde_json::json!({
        "status": "OK",
        "specPath": spec_path.display().to_string(),
        "partCount": prepared.parts.len(),
        "totalVertices": prepared.total_vertices,
        "g4Walk120f": g4,
        "angleHashes": hashes,
        "sheet": sheet_path.display().to_string(),
    });
    let txt = serde_json::to_string_pretty(&report).unwrap_or_default();
    std::fs::write(out_dir.join("validate_metrics.json"), &txt)
        .map_err(|e| format!("Failed writing validate_metrics.json: {}", e))?;
    println!("{}", txt);
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--probe-gpu") {
        match RigRenderer::new() {
            Ok(r) => {
                println!("GPU_OK: {}", r.adapter_summary());
                return;
            }
            Err(e) => {
                eprintln!("GPU_BLOCKED: {}", e);
                std::process::exit(2);
            }
        }
    }

    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("baseline");
    match mode {
        "spike" => {
            if let Err(err) = run_spike() {
                eprintln!("{}", err);
                std::process::exit(1);
            }
        }
        "validate-render" => {
            let mut spec_arg: Option<String> = None;
            let mut out_arg: Option<String> = None;
            for i in 1..args.len() {
                if args[i] == "--spec" {
                    spec_arg = args.get(i + 1).cloned();
                } else if args[i] == "--out" {
                    out_arg = args.get(i + 1).cloned();
                }
            }
            let Some(spec_str) = spec_arg else {
                eprintln!("[PERIKSA] --spec <path> wajib untuk mode validate-render");
                std::process::exit(1);
            };
            let out_dir = out_arg
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("scratch/part_spike/validate"));
            if let Err(err) = run_validate_render(Path::new(&spec_str), &out_dir) {
                eprintln!("{}", err);
                std::process::exit(1);
            }
        }
        "baseline" => {
            let mut ref_arg: Option<String> = None;
            for i in 1..args.len() {
                if args[i] == "--ref" {
                    ref_arg = args.get(i + 1).cloned();
                }
            }
            let ref_path_str = ref_arg.or_else(|| std::env::var("REF_IMG").ok());
            let Some(ref_str) = ref_path_str.filter(|s| !s.trim().is_empty()) else {
                eprintln!("[PERIKSA] --ref <path> atau env REF_IMG wajib diisi untuk mode baseline (M0 Terblokir tanpa berkas acuan owner)");
                std::process::exit(1);
            };

            if let Err(err) = run_baseline(Path::new(&ref_str)) {
                eprintln!("{}", err);
                std::process::exit(1);
            }
        }
        other => {
            eprintln!(
                "[PERIKSA] mode '{}' tidak dikenal (gunakan 'spike', 'validate-render --spec <path>', 'baseline --ref <path>', atau '--probe-gpu')",
                other
            );
            std::process::exit(1);
        }
    }
}
