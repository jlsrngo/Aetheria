//! M2 blind A/B render package generator (imported mocap vs procedural baseline).
//! Uses identical character, stage, lighting, camera, and `RigScene` + `RigRenderer`
//! headless `wgpu` pipeline (debug build, never `--release`).
//!
//! Outputs (into gitignored `scratch/m2_ab_blind/`):
//! - Randomized MP4 pairs (3 scenes x 2 cameras for S2, plus walk_straight x 2 cameras for S3)
//! - `ab_key.json` (secret ground-truth mapping; never printed to stdout)
//! - `ab_form.md` (blind scoring sheet for the owner)

use aetheria_render::bvh::BvhClip;
use aetheria_render::motion_library::MotionLibrary;
use aetheria_render::renderer::RigRenderer;
use aetheria_render::scene::RigScene;
use aetheria_render::schema::RigFilmSpec;
use aetheria_render::skeleton::RigProportions;
use glam::Vec3;
use serde::Serialize;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const RENDER_W: u32 = 720;
const RENDER_H: u32 = 540;
const RENDER_FPS: u32 = 30;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AbKeyEntry {
    pair_id: String,
    scene: String,
    camera: String,
    source_id: String,
    clip_ids: Vec<String>,
    option_1_file: String,
    option_1_kind: String,
    option_2_file: String,
    option_2_kind: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AbKeyFile {
    generated_unix_sec: u64,
    width: u32,
    height: u32,
    fps: u32,
    pairs: Vec<AbKeyEntry>,
}

/// Writes a trimmed ASCII `.bvh` preserving exact `HIERARCHY` and `Frame Time`.
fn write_trimmed_bvh(
    src: &Path,
    dst: &Path,
    start_f: usize,
    end_f_incl: usize,
) -> Result<(), String> {
    let txt = std::fs::read_to_string(src)
        .map_err(|e| format!("Failed reading '{}': {}", src.display(), e))?;
    let mut header = Vec::new();
    let mut motion_rows = Vec::new();
    let mut frame_time_line = "Frame Time: 0.0166667".to_string();
    let mut in_motion = false;

    for line in txt.lines() {
        let tr = line.trim();
        if !in_motion {
            header.push(line);
            if tr.eq_ignore_ascii_case("MOTION") {
                in_motion = true;
            }
        } else {
            let up = tr.to_ascii_uppercase();
            if up.starts_with("FRAMES:") {
                continue;
            }
            if up.starts_with("FRAME TIME:") {
                frame_time_line = tr.to_string();
                continue;
            }
            if !tr.is_empty() {
                motion_rows.push(line);
            }
        }
    }
    if motion_rows.is_empty() {
        return Err(format!("No motion rows in '{}'", src.display()));
    }
    let s = start_f.min(motion_rows.len() - 1);
    let e = end_f_incl.min(motion_rows.len() - 1);
    if e <= s {
        return Err(format!(
            "Invalid BVH trim range {}..={} for '{}'",
            s,
            e,
            src.display()
        ));
    }
    let sliced = &motion_rows[s..=e];
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed creating '{}': {}", parent.display(), err))?;
    }
    let mut out = String::with_capacity(txt.len() / 4);
    for h in header {
        out.push_str(h);
        out.push('\n');
    }
    out.push_str(&format!("Frames: {}\n", sliced.len()));
    out.push_str(&frame_time_line);
    out.push('\n');
    for r in sliced {
        out.push_str(r);
        out.push('\n');
    }
    std::fs::write(dst, out).map_err(|err| format!("Failed writing '{}': {}", dst.display(), err))
}

/// Computes net travel distance (m) and heading yaw correction (deg) so a BVH walk travels along +Z.
fn measure_bvh_travel(path: &Path, dur_sec: f32) -> Result<(f32, f32), String> {
    let txt = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed reading '{}': {}", path.display(), e))?;
    let clip = BvhClip::parse(&txt)?;
    let props = RigProportions::default();
    let p0 = clip
        .sample_pose_grounded(0.0, Vec3::ZERO, 0.0, props, 1.0)
        .root_pos;
    let t_end = dur_sec.min(clip.duration_sec() - 0.02).max(0.05);
    let p1 = clip
        .sample_pose_grounded(t_end, Vec3::ZERO, 0.0, props, 1.0)
        .root_pos;
    let dx = p1.x - p0.x;
    let dz = p1.z - p0.z;
    let dist = (dx * dx + dz * dz).sqrt();
    let heading_deg = if dist > 0.05 {
        dx.atan2(dz).to_degrees()
    } else {
        0.0
    };
    Ok((dist, -heading_deg))
}

fn build_film_spec(
    timeline_json: serde_json::Value,
    cam_angle_deg: f32,
    duration_sec: f32,
) -> Result<RigFilmSpec, String> {
    let spec_val = serde_json::json!({
        "version": 1,
        "mode": "3d-stickman",
        "width": RENDER_W,
        "height": RENDER_H,
        "fps": RENDER_FPS,
        "stage": {
            "preset": "studio_putih",
            "sky_top": "#edf1f5",
            "sky_bottom": "#e4e9ee",
            "ground_color": "#d9dde2",
            "props": []
        },
        "actors": [{
            "id": "a",
            "preset": "mannequin",
            "pos": [0.0, 0.0, 0.0],
            "yaw": 0.0,
            "scale": 1.0
        }],
        "timeline": timeline_json,
        "camera": [{
            "t": [0.0, duration_sec],
            "mode": "track",
            "target": "a",
            "dist": 2.85,
            "height": 0.92,
            "angle_deg": cam_angle_deg,
            "fov": 36.0
        }]
    });
    serde_json::from_value(spec_val).map_err(|e| format!("Invalid RigFilmSpec JSON: {}", e))
}

fn render_spec_to_mp4(
    renderer: &mut RigRenderer,
    spec: RigFilmSpec,
    project_root: &Path,
    mp4_path: &Path,
) -> Result<(), String> {
    let dur = spec.duration_sec();
    let total_frames = ((dur * spec.fps as f32).round() as usize).max(1);
    let mut scene = RigScene::new(spec, Some(project_root.to_path_buf()))?;

    let mut child = Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{}x{}", RENDER_W, RENDER_H),
            "-r",
            &RENDER_FPS.to_string(),
            "-i",
            "-",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-preset",
            "veryfast",
            "-crf",
            "20",
            "-movflags",
            "+faststart",
        ])
        .arg(mp4_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed spawning ffmpeg: {}", e))?;

    {
        let stdin = child
            .stdin
            .as_mut()
            .ok_or_else(|| "Failed opening ffmpeg stdin".to_string())?;
        for fi in 0..total_frames {
            let t = (fi as f32) / (RENDER_FPS as f32);
            let rgba = scene.render_frame_rgba(renderer, t, RENDER_W, RENDER_H)?;
            stdin
                .write_all(&rgba)
                .map_err(|e| format!("Failed writing frame {} to ffmpeg: {}", fi, e))?;
        }
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for ffmpeg: {}", e))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "ffmpeg failed for '{}': {}",
            mp4_path.display(),
            stderr
        ));
    }
    Ok(())
}

fn hash_token(seed: u64, salt: &str) -> (u64, String) {
    let mut h = DefaultHasher::new();
    seed.hash(&mut h);
    salt.hash(&mut h);
    let val = h.finish();
    (val, format!("{:06x}", val & 0x00FF_FFFF))
}

fn run() -> Result<(), String> {
    let repo_root = PathBuf::from(".");
    let lib_path = repo_root.join("core/aetheria-render/motion_library.json");
    let lib = MotionLibrary::load_from_path(&lib_path)?;
    println!(
        "[CHECK] motion_library.json valid: {} clips, {} allowed tags (LLM view exposes id/tag/durasiDetik only)",
        lib.clips.len(),
        lib.allowed_tags.len()
    );

    // 1. Materialize trimmed BVH files into gitignored `data/motion-cache/trimmed/`
    let trims: &[(&str, &str, usize, usize)] = &[
        (
            "data/motion-cache/s2/Neutral_FW.bvh",
            "data/motion-cache/trimmed/s2_neutral_fw_477_717.bvh",
            477,
            717,
        ),
        (
            "data/motion-cache/s2/Neutral_ID.bvh",
            "data/motion-cache/trimmed/s2_neutral_id_655_895.bvh",
            655,
            895,
        ),
        (
            "data/motion-cache/s2/Proud_FW.bvh",
            "data/motion-cache/trimmed/s2_proud_fw_617_857.bvh",
            617,
            857,
        ),
        (
            "data/motion-cache/s2/Depressed_FW.bvh",
            "data/motion-cache/trimmed/s2_depressed_fw_4730_4970.bvh",
            4730,
            4970,
        ),
        (
            "data/motion-cache/s3/07_01.bvh",
            "data/motion-cache/trimmed/s3_07_01_walk.bvh",
            1,
            316,
        ),
        (
            "data/motion-cache/s3/77_02.bvh",
            "data/motion-cache/trimmed/s3_77_02_standing.bvh",
            1,
            481,
        ),
        (
            "data/motion-cache/s3/07_12.bvh",
            "data/motion-cache/trimmed/s3_07_12_brisk.bvh",
            1,
            263,
        ),
    ];
    for &(src, dst, s, e) in trims {
        write_trimmed_bvh(&repo_root.join(src), &repo_root.join(dst), s, e)?;
    }

    // 2. Initialize headless GPU renderer (report Terblokir cleanly if unavailable)
    let mut renderer =
        RigRenderer::new().map_err(|e| format!("Blocked: no GPU adapter available ({})", e))?;
    println!("GPU adapter: {}", renderer.adapter_summary());

    let out_dir = repo_root.join("scratch/m2_ab_blind");
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| format!("Failed creating '{}': {}", out_dir.display(), e))?;

    let s2_walk_rel = "data/motion-cache/trimmed/s2_neutral_fw_477_717.bvh";
    let s2_idle_rel = "data/motion-cache/trimmed/s2_neutral_id_655_895.bvh";
    let s3_walk_rel = "data/motion-cache/trimmed/s3_07_01_walk.bvh";

    let (s2_walk_dist, s2_walk_yaw) = measure_bvh_travel(&repo_root.join(s2_walk_rel), 3.4)?;
    let (s2_stop_dist, _) = measure_bvh_travel(&repo_root.join(s2_walk_rel), 2.1)?;
    let (s3_walk_dist, s3_walk_yaw) = measure_bvh_travel(&repo_root.join(s3_walk_rel), 2.5)?;

    // Define the 3 required scenes (jalan lurus, jalan lalu berhenti, idle) + S3 walk bonus
    struct SceneDef {
        id: &'static str,
        source_id: &'static str,
        clip_ids: Vec<&'static str>,
        dur: f32,
        mocap_tl: serde_json::Value,
        proc_tl: serde_json::Value,
    }
    let scenes = vec![
        SceneDef {
            id: "jalan_lurus_s2",
            source_id: "S2",
            clip_ids: vec!["s2_walk_neutral"],
            dur: 3.4,
            mocap_tl: serde_json::json!([
                {"t":[0.0, 3.4], "actor":"a", "base":"walk", "bvh": s2_walk_rel, "yaw": s2_walk_yaw}
            ]),
            proc_tl: serde_json::json!([
                {"t":[0.0, 3.4], "actor":"a", "base":"walk", "move_to":[0.0, 0.0, s2_walk_dist], "yaw": 0.0}
            ]),
        },
        SceneDef {
            id: "jalan_lalu_berhenti_s2",
            source_id: "S2",
            clip_ids: vec!["s2_walk_neutral", "s2_idle_neutral"],
            dur: 3.7,
            mocap_tl: serde_json::json!([
                {"t":[0.0, 2.1], "actor":"a", "base":"walk", "bvh": s2_walk_rel, "yaw": s2_walk_yaw},
                {"t":[2.1, 3.7], "actor":"a", "base":"idle", "bvh": s2_idle_rel, "move_to":[0.0, 0.0, s2_stop_dist], "yaw": 0.0}
            ]),
            proc_tl: serde_json::json!([
                {"t":[0.0, 2.1], "actor":"a", "base":"walk", "move_to":[0.0, 0.0, s2_stop_dist], "yaw": 0.0},
                {"t":[2.1, 3.7], "actor":"a", "base":"idle", "move_to":[0.0, 0.0, s2_stop_dist], "yaw": 0.0}
            ]),
        },
        SceneDef {
            id: "idle_s2",
            source_id: "S2",
            clip_ids: vec!["s2_idle_neutral"],
            dur: 3.2,
            mocap_tl: serde_json::json!([
                {"t":[0.0, 3.2], "actor":"a", "base":"idle", "bvh": s2_idle_rel, "yaw": 0.0}
            ]),
            proc_tl: serde_json::json!([
                {"t":[0.0, 3.2], "actor":"a", "base":"idle", "yaw": 0.0}
            ]),
        },
        SceneDef {
            id: "jalan_lurus_s3",
            source_id: "S3",
            clip_ids: vec!["s3_walk_straight"],
            dur: 2.5,
            mocap_tl: serde_json::json!([
                {"t":[0.0, 2.5], "actor":"a", "base":"walk", "bvh": s3_walk_rel, "yaw": s3_walk_yaw}
            ]),
            proc_tl: serde_json::json!([
                {"t":[0.0, 2.5], "actor":"a", "base":"walk", "move_to":[0.0, 0.0, s3_walk_dist], "yaw": 0.0}
            ]),
        },
    ];

    let cameras: &[(&str, f32)] = &[("samping", 90.0), ("3/4", 38.0)];
    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_700_000_000);
    let seed = now_unix ^ (std::process::id() as u64).rotate_left(17);

    let mut key_entries = Vec::new();
    let mut form_md = String::new();
    form_md.push_str("# Formulir Penilaian A/B Buta (M2 — STOP-2)\n\n");
    form_md.push_str("Instructions: watch **Option 1** and **Option 2** for each pair (character, camera, lighting, speed, and background are identical), then fill in the **Choice (`1` / `2` / `tie`)** and **Notes** columns. The answer key is saved separately in `ab_key.json`.\n\n");
    form_md.push_str("| Pair | Scene | Camera | Option 1 | Option 2 | Choice (`1` / `2` / `tie`) | Notes |\n");
    form_md.push_str("|---|---|---|---|---|---|---|\n");

    let mut pair_num = 0usize;
    for sc in &scenes {
        for &(cam_name, cam_angle) in cameras {
            pair_num += 1;
            let pair_id = format!("P{:02}", pair_num);
            let (flip_h, tok1) = hash_token(seed, &format!("{}_{}_a", sc.id, cam_name));
            let (_, tok2) = hash_token(seed, &format!("{}_{}_b", sc.id, cam_name));
            let mocap_is_opt1 = (flip_h & 1) == 0;

            let f1_name = format!("clip_{}.mp4", tok1);
            let f2_name = format!("clip_{}.mp4", tok2);
            let f1_path = out_dir.join(&f1_name);
            let f2_path = out_dir.join(&f2_name);

            let spec_mocap = build_film_spec(sc.mocap_tl.clone(), cam_angle, sc.dur)?;
            let spec_proc = build_film_spec(sc.proc_tl.clone(), cam_angle, sc.dur)?;

            if mocap_is_opt1 {
                render_spec_to_mp4(&mut renderer, spec_mocap, &repo_root, &f1_path)?;
                render_spec_to_mp4(&mut renderer, spec_proc, &repo_root, &f2_path)?;
            } else {
                render_spec_to_mp4(&mut renderer, spec_proc, &repo_root, &f1_path)?;
                render_spec_to_mp4(&mut renderer, spec_mocap, &repo_root, &f2_path)?;
            }

            key_entries.push(AbKeyEntry {
                pair_id: pair_id.clone(),
                scene: sc.id.to_string(),
                camera: cam_name.to_string(),
                source_id: sc.source_id.to_string(),
                clip_ids: sc.clip_ids.iter().map(|s| s.to_string()).collect(),
                option_1_file: f1_name.clone(),
                option_1_kind: if mocap_is_opt1 {
                    format!("mocap:{}", sc.source_id)
                } else {
                    "procedural".to_string()
                },
                option_2_file: f2_name.clone(),
                option_2_kind: if mocap_is_opt1 {
                    "procedural".to_string()
                } else {
                    format!("mocap:{}", sc.source_id)
                },
            });

            // Intentionally keep scene description generic (hide S2/S3 source hint in blind form)
            let blind_scene = match sc.id {
                "jalan_lurus_s2" => "Jalan lurus (A)",
                "jalan_lurus_s3" => "Jalan lurus (B)",
                "jalan_lalu_berhenti_s2" => "Jalan lalu berhenti",
                _ => "Idle / berdiri",
            };
            form_md.push_str(&format!(
                "| {} | {} | {} | `{}` | `{}` | | |\n",
                pair_id, blind_scene, cam_name, f1_name, f2_name
            ));
            println!(
                "Rendered {} ({} / {}): {} vs {}",
                pair_id, blind_scene, cam_name, f1_name, f2_name
            );
        }
    }

    let key_file = AbKeyFile {
        generated_unix_sec: now_unix,
        width: RENDER_W,
        height: RENDER_H,
        fps: RENDER_FPS,
        pairs: key_entries,
    };
    let key_json = serde_json::to_string_pretty(&key_file)
        .map_err(|e| format!("Failed serializing ab_key.json: {}", e))?;
    std::fs::write(out_dir.join("ab_key.json"), key_json)
        .map_err(|e| format!("Failed writing ab_key.json: {}", e))?;
    std::fs::write(out_dir.join("ab_form.md"), form_md)
        .map_err(|e| format!("Failed writing ab_form.md: {}", e))?;

    println!("Blind A/B package complete in '{}' ({} pairs / {} MP4 files). ab_key.json saved (not printed).", out_dir.display(), pair_num, pair_num * 2);
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("motion_m2_ab error: {}", err);
        std::process::exit(1);
    }
}
