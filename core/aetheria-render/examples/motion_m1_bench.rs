//! M1 pure-CPU numerical benchmark harness (30 fps & 240 fps, no GPU).
//! Compares procedural baseline (Lampiran A) vs imported S2 (100STYLE) & S3 (CMU) BVH clips
//! through `BvhClip::sample_pose_grounded` + `WorldSkeleton::solve`.
//!
//! Usage:
//!   cargo run -p aetheria-render --example motion_m1_bench -- [--cache data/motion-cache]

use aetheria_render::bvh::{BvhChannel, BvhClip};
use aetheria_render::motion::evaluate_actor_timeline;
use aetheria_render::procedural::build_procedural_pose;
use aetheria_render::schema::{ActorSpec, TimelineBeat};
use aetheria_render::skeleton::{BoneId, RigProportions, SkeletonPose, WorldSkeleton};
use glam::Vec3;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
struct BenchMetrics {
    fps: u32,
    samples: usize,
    body_speed_mps: f32,
    min_foot_speed_mean_mps: f32,
    foot_lock_ratio: f32,
    still_foot_share: f32,
    lower_ankle_min_m: f32,
    lower_ankle_max_m: f32,
    lower_ankle_max_dev_m: f32,
    knee_l_min_deg: f32,
    knee_l_mean_deg: f32,
    knee_l_max_deg: f32,
    knee_l_lt5_frac: f32,
    knee_delta_max_deg: f32,
    knee_delta_median_deg: f32,
    knee_continuity_ratio: f32,
    explosions: usize,
}

fn knee_bend_deg(skel: &WorldSkeleton, thigh: BoneId, shin: BoneId, foot: BoneId) -> f32 {
    let u = (skel.bone_pos(shin) - skel.bone_pos(thigh)).normalize_or_zero();
    let v = (skel.bone_pos(foot) - skel.bone_pos(shin)).normalize_or_zero();
    if u.length_squared() < 1e-6 || v.length_squared() < 1e-6 {
        return 0.0;
    }
    u.dot(v).clamp(-1.0, 1.0).acos().to_degrees()
}

fn median_f32(vals: &[f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut s = vals.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let mid = s.len() / 2;
    if s.len() % 2 == 1 {
        s[mid]
    } else {
        0.5 * (s[mid - 1] + s[mid])
    }
}

fn evaluate_stream<F>(
    t_start: f32,
    t_end: f32,
    fps: u32,
    props: RigProportions,
    mut sample_fn: F,
) -> BenchMetrics
where
    F: FnMut(f32) -> SkeletonPose,
{
    let dur = (t_end - t_start).max(1e-3);
    let dt = 1.0 / (fps as f32);
    let steady_t0 = t_start + dur * 0.12;
    let steady_t1 = t_start + dur * 0.88;
    let steps = (((steady_t1 - steady_t0) / dt).floor() as usize).max(2);

    let mut prev_root = Vec3::ZERO;
    let mut prev_fl = Vec3::ZERO;
    let mut prev_fr = Vec3::ZERO;
    let mut prev_kl = 0.0f32;
    let mut have_prev = false;

    let mut root_path_xz = 0.0f32;
    let mut min_foot_speeds: Vec<f32> = Vec::with_capacity(steps);
    let mut knee_deltas: Vec<f32> = Vec::with_capacity(steps);
    let mut lower_min = f32::INFINITY;
    let mut lower_max = f32::NEG_INFINITY;
    let mut kl_min = f32::INFINITY;
    let mut kl_max = f32::NEG_INFINITY;
    let mut kl_sum = 0.0f32;
    let mut kl_lt5 = 0usize;
    let mut kl_cnt = 0usize;
    let mut explosions = 0usize;

    for i in 0..=steps {
        let t = steady_t0 + (i as f32) * dt;
        let pose = sample_fn(t);
        let w = WorldSkeleton::solve(&pose, props, 1.0);
        let fl = w.bone_pos(BoneId::FootL);
        let fr = w.bone_pos(BoneId::FootR);
        let kl = knee_bend_deg(&w, BoneId::ThighL, BoneId::ShinL, BoneId::FootL);
        let kr = knee_bend_deg(&w, BoneId::ThighR, BoneId::ShinR, BoneId::FootR);

        let valid = fl.is_finite()
            && fr.is_finite()
            && pose.root_pos.is_finite()
            && kl.is_finite()
            && kr.is_finite()
            && (0.0..=150.0).contains(&kl)
            && (0.0..=150.0).contains(&kr);
        if !valid {
            explosions += 1;
            continue;
        }

        let lower_y = fl.y.min(fr.y);
        lower_min = lower_min.min(lower_y);
        lower_max = lower_max.max(lower_y);
        kl_min = kl_min.min(kl);
        kl_max = kl_max.max(kl);
        kl_sum += kl;
        if kl < 5.0 {
            kl_lt5 += 1;
        }
        kl_cnt += 1;

        if have_prev {
            root_path_xz += Vec3::new(
                pose.root_pos.x - prev_root.x,
                0.0,
                pose.root_pos.z - prev_root.z,
            )
            .length();
            let vl = Vec3::new(fl.x - prev_fl.x, 0.0, fl.z - prev_fl.z).length() / dt;
            let vr = Vec3::new(fr.x - prev_fr.x, 0.0, fr.z - prev_fr.z).length() / dt;
            min_foot_speeds.push(vl.min(vr));
            knee_deltas.push((kl - prev_kl).abs());
        }
        prev_root = pose.root_pos;
        prev_fl = fl;
        prev_fr = fr;
        prev_kl = kl;
        have_prev = true;
    }

    let steady_dur = (min_foot_speeds.len() as f32 * dt).max(1e-4);
    let body_speed_mps = root_path_xz / steady_dur;
    let min_foot_speed_mean_mps = if min_foot_speeds.is_empty() {
        0.0
    } else {
        min_foot_speeds.iter().sum::<f32>() / min_foot_speeds.len() as f32
    };
    let foot_lock_ratio = if body_speed_mps > 0.05 {
        min_foot_speed_mean_mps / body_speed_mps
    } else {
        0.0
    };
    let still_foot_share = if min_foot_speeds.is_empty() {
        0.0
    } else {
        min_foot_speeds.iter().filter(|&&v| v < 0.10).count() as f32 / min_foot_speeds.len() as f32
    };
    let knee_delta_max_deg = knee_deltas.iter().copied().fold(0.0f32, f32::max);
    let knee_delta_median_deg = median_f32(&knee_deltas);
    let knee_continuity_ratio = if knee_delta_median_deg > 1e-4 {
        knee_delta_max_deg / knee_delta_median_deg
    } else {
        0.0
    };
    let ankle_ref = props.ankle_height;
    let lower_ankle_min_m = if lower_min.is_finite() {
        lower_min
    } else {
        0.0
    };
    let lower_ankle_max_m = if lower_max.is_finite() {
        lower_max
    } else {
        0.0
    };
    let lower_ankle_max_dev_m = (lower_ankle_min_m - ankle_ref)
        .abs()
        .max((lower_ankle_max_m - ankle_ref).abs());

    BenchMetrics {
        fps,
        samples: kl_cnt,
        body_speed_mps,
        min_foot_speed_mean_mps,
        foot_lock_ratio,
        still_foot_share,
        lower_ankle_min_m,
        lower_ankle_max_m,
        lower_ankle_max_dev_m,
        knee_l_min_deg: if kl_min.is_finite() { kl_min } else { 0.0 },
        knee_l_mean_deg: if kl_cnt > 0 {
            kl_sum / kl_cnt as f32
        } else {
            0.0
        },
        knee_l_max_deg: if kl_max.is_finite() { kl_max } else { 0.0 },
        knee_l_lt5_frac: if kl_cnt > 0 {
            kl_lt5 as f32 / kl_cnt as f32
        } else {
            0.0
        },
        knee_delta_max_deg,
        knee_delta_median_deg,
        knee_continuity_ratio,
        explosions,
    }
}

/// Finds the straightest `window_frames`-long sub-window inside `[lo..=hi]` of a BVH clip
/// (maximizing straightness `net_xz / path_xz` while requiring real walking travel).
fn find_straight_walk_window(
    clip: &BvhClip,
    lo: usize,
    hi: usize,
    window_frames: usize,
) -> (usize, usize) {
    let hi = hi.min(clip.frames.len().saturating_sub(1));
    let lo = lo.min(hi);
    if hi <= lo + window_frames {
        return (lo, hi);
    }
    let root_j = &clip.joints[0];
    let pos_at = |fi: usize| -> Vec3 {
        let row = &clip.frames[fi];
        let mut p = Vec3::ZERO;
        for (ci, &ch) in root_j.channels.iter().enumerate() {
            let val = row.get(root_j.channel_start + ci).copied().unwrap_or(0.0);
            match ch {
                BvhChannel::Xpos => p.x = val,
                BvhChannel::Ypos => p.y = val,
                BvhChannel::Zpos => p.z = val,
                _ => {}
            }
        }
        p
    };

    let step = (window_frames / 8).max(10);
    let mut best = (lo, lo + window_frames);
    let mut best_score = -1.0f32;
    let mut s = lo;
    while s + window_frames <= hi {
        let e = s + window_frames;
        let p0 = pos_at(s);
        let mut prev = p0;
        let mut path = 0.0f32;
        for fi in (s + 1)..=e {
            let cur = pos_at(fi);
            path += Vec3::new(cur.x - prev.x, 0.0, cur.z - prev.z).length();
            prev = cur;
        }
        let net = Vec3::new(prev.x - p0.x, 0.0, prev.z - p0.z).length();
        if path > 1e-3 {
            let straight = net / path;
            // Prefer straight high-travel segments (straightness * net displacement)
            let score = straight * straight * net;
            if straight > 0.96 && score > best_score {
                best_score = score;
                best = (s, e);
            }
        }
        s += step;
    }
    best
}

fn parse_frame_cuts(
    csv_path: &Path,
) -> Result<HashMap<String, (usize, usize, usize, usize)>, String> {
    let text = std::fs::read_to_string(csv_path)
        .map_err(|e| format!("Failed to read '{}': {}", csv_path.display(), e))?;
    let mut out = HashMap::new();
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split(',').collect();
        if cols.len() >= 11 {
            let style = cols[0].trim().to_string();
            let fw_s = cols[7].trim().parse::<usize>().unwrap_or(0);
            let fw_e = cols[8].trim().parse::<usize>().unwrap_or(0);
            let id_s = cols[9].trim().parse::<usize>().unwrap_or(0);
            let id_e = cols[10].trim().parse::<usize>().unwrap_or(0);
            out.insert(style, (fw_s, fw_e, id_s, id_e));
        }
    }
    Ok(out)
}

fn print_report(
    label: &str,
    range_note: &str,
    m30: &BenchMetrics,
    m240: &BenchMetrics,
    is_idle: bool,
) {
    let pass_lock = is_idle || m30.foot_lock_ratio <= 0.05;
    let pass_still = m30.still_foot_share >= 0.90;
    let pass_ankle = m30.lower_ankle_max_dev_m <= 0.01 && m240.lower_ankle_max_dev_m <= 0.01;
    let pass_cont = is_idle || m240.knee_continuity_ratio <= 4.0;
    let pass_exp = m30.explosions == 0 && m240.explosions == 0;
    let verdict = if pass_lock && pass_still && pass_ankle && pass_cont && pass_exp {
        "PASS"
    } else {
        "FAIL"
    };

    println!("=== {} [{}] ({}) ===", label, verdict, range_note);
    for m in [m30, m240] {
        println!(
            "  @{}fps (n={}): v_body={:.3}m/s | min_v_foot={:.4}m/s | lock_ratio={:.4} | still(<0.10)={:.3} | lower_ankle=[{:.4}..{:.4}]m (dev={:.4}m) | kneeL={:.1}/{:.1}/{:.1} deg (<5: {:.2}) | dKnee max={:.3}/med={:.3} ({:.2}x) | exp={}",
            m.fps, m.samples, m.body_speed_mps, m.min_foot_speed_mean_mps, m.foot_lock_ratio,
            m.still_foot_share, m.lower_ankle_min_m, m.lower_ankle_max_m, m.lower_ankle_max_dev_m,
            m.knee_l_min_deg, m.knee_l_mean_deg, m.knee_l_max_deg, m.knee_l_lt5_frac,
            m.knee_delta_max_deg, m.knee_delta_median_deg, m.knee_continuity_ratio, m.explosions
        );
    }
}

fn bench_bvh(
    label: &str,
    path: &Path,
    slice: Option<(usize, usize)>,
    is_idle: bool,
    props: RigProportions,
) -> Result<(), String> {
    let txt = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read '{}': {}", path.display(), e))?;
    let full = BvhClip::parse(&txt)?;
    let (clip, note) = match slice {
        Some((s, e)) => (
            full.slice_frames(s, e)?,
            format!(
                "frames {}..={} ({:.2}s)",
                s,
                e,
                (e - s) as f32 * full.frame_time
            ),
        ),
        None => {
            let d = full.duration_sec();
            (full, format!("full auto-trimmed ({:.2}s)", d))
        }
    };
    let dur = clip.duration_sec();
    let m30 = evaluate_stream(0.0, dur, 30, props, |t| {
        clip.sample_pose_grounded(t, Vec3::ZERO, 0.0, props, 1.0)
    });
    let m240 = evaluate_stream(0.0, dur, 240, props, |t| {
        clip.sample_pose_grounded(t, Vec3::ZERO, 0.0, props, 1.0)
    });
    print_report(label, &note, &m30, &m240, is_idle);
    Ok(())
}

fn run() -> Result<(), String> {
    let mut cache_dir = PathBuf::from("data/motion-cache");
    let args: Vec<String> = std::env::args().skip(1).collect();
    for i in 0..args.len() {
        if args[i] == "--cache" {
            if let Some(v) = args.get(i + 1) {
                cache_dir = PathBuf::from(v);
            }
        }
    }

    let props = RigProportions::default();

    // 1. Procedural baseline (Lampiran A: walk 1.15 m/s, t=[1.0, 13.0], move_to=[0, 0, 13.8])
    let actor: ActorSpec = serde_json::from_str(r#"{"id":"a","preset":"mannequin"}"#)
        .map_err(|e| format!("ActorSpec JSON error: {}", e))?;
    let beat: TimelineBeat = serde_json::from_str(
        r#"{"t":[1.0,13.0],"actor":"a","base":"walk","move_to":[0.0,0.0,13.8]}"#,
    )
    .map_err(|e| format!("TimelineBeat JSON error: {}", e))?;
    let empty_props = HashMap::new();
    let base30 = evaluate_stream(1.0, 13.0, 30, props, |t| {
        let st = evaluate_actor_timeline(&actor, std::slice::from_ref(&beat), &empty_props, t);
        build_procedural_pose(&st, props, 1.0, t)
    });
    let base240 = evaluate_stream(1.0, 13.0, 240, props, |t| {
        let st = evaluate_actor_timeline(&actor, std::slice::from_ref(&beat), &empty_props, t);
        build_procedural_pose(&st, props, 1.0, t)
    });
    print_report(
        "BASELINE_PROCEDURAL (walk 1.15 m/s)",
        "t=1.0..13.0s",
        &base30,
        &base240,
        false,
    );

    // 2. S2 — 100STYLE (using Frame_Cuts.csv + deterministic straight-walk 4s window)
    let cuts = parse_frame_cuts(&cache_dir.join("s2/Frame_Cuts.csv"))?;
    for (style, file, is_idle) in [
        ("Neutral", "s2/Neutral_FW.bvh", false),
        ("Neutral", "s2/Neutral_ID.bvh", true),
        ("Proud", "s2/Proud_FW.bvh", false),
        ("Depressed", "s2/Depressed_FW.bvh", false),
    ] {
        let p = cache_dir.join(file);
        let txt = std::fs::read_to_string(&p)
            .map_err(|e| format!("Failed to read '{}': {}", p.display(), e))?;
        let full = BvhClip::parse(&txt)?;
        let &(fw_s, fw_e, id_s, id_e) = cuts
            .get(style)
            .ok_or_else(|| format!("Style '{}' missing in Frame_Cuts.csv", style))?;
        let (s, e) = if is_idle {
            (id_s, (id_s + 240).min(id_e))
        } else {
            find_straight_walk_window(&full, fw_s, fw_e, 240)
        };
        let label = format!(
            "S2_{}",
            file.trim_start_matches("s2/").trim_end_matches(".bvh")
        );
        bench_bvh(&label, &p, Some((s, e)), is_idle, props)?;
    }

    // 3. S3 — CMU cgspeed 2010 (walk, standing idle, brisk walk)
    bench_bvh(
        "S3_07_01_walk",
        &cache_dir.join("s3/07_01.bvh"),
        None,
        false,
        props,
    )?;
    bench_bvh(
        "S3_77_02_standing",
        &cache_dir.join("s3/77_02.bvh"),
        Some((1, 481)),
        true,
        props,
    )?;
    bench_bvh(
        "S3_07_12_brisk_walk",
        &cache_dir.join("s3/07_12.bvh"),
        None,
        false,
        props,
    )?;

    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("motion_m1_bench error: {}", err);
        std::process::exit(1);
    }
}
