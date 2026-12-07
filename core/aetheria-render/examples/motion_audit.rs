//! M0 compatibility audit CLI for `.bvh` and `.glb`/`.gltf` motion sources.
//! Runs purely on existing `aetheria_render` loaders without modifying any rig module.
//!
//! Usage:
//!   cargo run -p aetheria-render --example motion_audit -- [--json] <file1> [file2 ...]

use aetheria_render::bvh::{map_bvh_joint_to_bone, BvhChannel, BvhClip, BvhJoint};
use aetheria_render::gltf_model::{GltfAnimClip, GltfChannelValues, LoadedGltfModel};
use aetheria_render::skeleton::{BoneId, RigProportions, WorldSkeleton};
use glam::{Quat, Vec3};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct JumpStat {
    joint_name: String,
    frame_from: usize,
    delta_deg: f32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RootMotionStat {
    raw_path_xz: f32,
    scaled_path_xz_m: f32,
    scaled_net_xz_m: f32,
    scaled_mean_speed_mps: f32,
    in_place: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LoopStat {
    all_mean_deg: f32,
    all_max_deg: f32,
    mapped_mean_deg: f32,
    mapped_max_deg: f32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GroundedProbeStat {
    samples: usize,
    nan_count: usize,
    min_lower_foot_y_m: f32,
    max_lower_foot_y_m: f32,
    min_knee_l_deg: f32,
    max_knee_l_deg: f32,
    min_knee_r_deg: f32,
    max_knee_r_deg: f32,
    pelvis_y_clamp_hits: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BvhAuditReport {
    file: String,
    format: &'static str,
    frames: usize,
    frame_time_sec: f32,
    fps: f32,
    duration_sec: f32,
    total_channels: usize,
    joint_count: usize,
    max_offset_raw: f32,
    auto_scale: f32,
    scale_heuristic: &'static str,
    mapped_joints: Vec<(String, String)>,
    unmapped_joints: Vec<String>,
    duplicate_bone_targets: Vec<(String, Vec<String>)>,
    root_motion_all: RootMotionStat,
    root_motion_from_frame1: RootMotionStat,
    loop_f0_to_end: LoopStat,
    loop_f1_to_end: LoopStat,
    max_jump_all_joints: JumpStat,
    max_jump_all_joints_from_f1: JumpStat,
    max_jump_mapped_from_f1: JumpStat,
    grounded_probe: GroundedProbeStat,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GltfClipStat {
    name: String,
    duration_sec: f32,
    channels: usize,
    max_keyframes: usize,
    median_dt_sec: f32,
    fps_est: f32,
    root_node_used: String,
    root_path_xz_m: f32,
    root_net_xz_m: f32,
    root_mean_speed_mps: f32,
    in_place: bool,
    loop_mean_deg: f32,
    loop_max_deg: f32,
    max_jump: JumpStat,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GltfAuditReport {
    file: String,
    format: &'static str,
    node_count: usize,
    mesh_count: usize,
    skin_count: usize,
    animation_count: usize,
    min_y_m: f32,
    rest_height_m: f32,
    skin_joint_count: usize,
    humanoid_mapped: Vec<(String, String)>,
    unmapped_skin_joints: Vec<String>,
    bvh_mapper_matched_skin_joints: Vec<(String, String)>,
    bvh_mapper_unmapped_skin_joints: Vec<String>,
    clips: Vec<GltfClipStat>,
}

fn quat_angle_deg(a: Quat, b: Quat) -> f32 {
    let dot = a.normalize().dot(b.normalize()).abs().clamp(0.0, 1.0);
    2.0 * dot.acos().to_degrees()
}

fn eval_bvh_joint_local(row: &[f32], j: &BvhJoint) -> (Option<Vec3>, Quat) {
    let mut pos = Vec3::ZERO;
    let mut has_pos = false;
    let mut q = Quat::IDENTITY;
    for (ci, &ch) in j.channels.iter().enumerate() {
        let val = row.get(j.channel_start + ci).copied().unwrap_or(0.0);
        match ch {
            BvhChannel::Xpos => {
                pos.x = val;
                has_pos = true;
            }
            BvhChannel::Ypos => {
                pos.y = val;
                has_pos = true;
            }
            BvhChannel::Zpos => {
                pos.z = val;
                has_pos = true;
            }
            BvhChannel::Xrot => q *= Quat::from_rotation_x(val.to_radians()),
            BvhChannel::Yrot => q *= Quat::from_rotation_y(val.to_radians()),
            BvhChannel::Zrot => q *= Quat::from_rotation_z(val.to_radians()),
        }
    }
    (if has_pos { Some(pos) } else { None }, q.normalize())
}

fn knee_bend_deg(skel: &WorldSkeleton, thigh: BoneId, shin: BoneId, foot: BoneId) -> f32 {
    let u = (skel.bone_pos(shin) - skel.bone_pos(thigh)).normalize_or_zero();
    let v = (skel.bone_pos(foot) - skel.bone_pos(shin)).normalize_or_zero();
    if u.length_squared() < 1e-6 || v.length_squared() < 1e-6 {
        return 0.0;
    }
    u.dot(v).clamp(-1.0, 1.0).acos().to_degrees()
}

fn compute_bvh_root_motion(clip: &BvhClip, root_idx: usize, start_f: usize) -> RootMotionStat {
    let n = clip.frames.len();
    if n <= start_f + 1 || root_idx >= clip.joints.len() {
        return RootMotionStat {
            raw_path_xz: 0.0,
            scaled_path_xz_m: 0.0,
            scaled_net_xz_m: 0.0,
            scaled_mean_speed_mps: 0.0,
            in_place: true,
        };
    }
    let j = &clip.joints[root_idx];
    let pos_at = |fi: usize| {
        eval_bvh_joint_local(&clip.frames[fi], j)
            .0
            .unwrap_or(Vec3::ZERO)
    };
    let first = pos_at(start_f);
    let mut prev = first;
    let mut raw_path = 0.0f32;
    for fi in (start_f + 1)..n {
        let cur = pos_at(fi);
        raw_path += Vec3::new(cur.x - prev.x, 0.0, cur.z - prev.z).length();
        prev = cur;
    }
    let raw_net = Vec3::new(prev.x - first.x, 0.0, prev.z - first.z).length();
    let scaled_path = raw_path * clip.auto_scale;
    let scaled_net = raw_net * clip.auto_scale;
    let dur = ((n - 1 - start_f) as f32 * clip.frame_time).max(1e-4);
    RootMotionStat {
        raw_path_xz: raw_path,
        scaled_path_xz_m: scaled_path,
        scaled_net_xz_m: scaled_net,
        scaled_mean_speed_mps: scaled_path / dur,
        in_place: scaled_net < 0.05 && scaled_path < 0.15,
    }
}

fn compute_bvh_loop(clip: &BvhClip, f_start: usize, f_end: usize) -> LoopStat {
    let (mut all_sum, mut all_max, mut all_cnt) = (0.0f32, 0.0f32, 0usize);
    let (mut map_sum, mut map_max, mut map_cnt) = (0.0f32, 0.0f32, 0usize);
    if f_start < clip.frames.len() && f_end < clip.frames.len() {
        for j in &clip.joints {
            if !j
                .channels
                .iter()
                .any(|c| matches!(c, BvhChannel::Xrot | BvhChannel::Yrot | BvhChannel::Zrot))
            {
                continue;
            }
            let (_, q0) = eval_bvh_joint_local(&clip.frames[f_start], j);
            let (_, q1) = eval_bvh_joint_local(&clip.frames[f_end], j);
            let deg = quat_angle_deg(q0, q1);
            all_sum += deg;
            all_max = all_max.max(deg);
            all_cnt += 1;
            if j.mapped_bone.is_some() {
                map_sum += deg;
                map_max = map_max.max(deg);
                map_cnt += 1;
            }
        }
    }
    LoopStat {
        all_mean_deg: if all_cnt > 0 {
            all_sum / all_cnt as f32
        } else {
            0.0
        },
        all_max_deg: all_max,
        mapped_mean_deg: if map_cnt > 0 {
            map_sum / map_cnt as f32
        } else {
            0.0
        },
        mapped_max_deg: map_max,
    }
}

fn compute_bvh_max_jump(clip: &BvhClip, start_f: usize, mapped_only: bool) -> JumpStat {
    let mut best = JumpStat {
        joint_name: String::new(),
        frame_from: start_f,
        delta_deg: 0.0,
    };
    if clip.frames.len() <= start_f + 1 {
        return best;
    }
    for j in &clip.joints {
        if mapped_only && j.mapped_bone.is_none() {
            continue;
        }
        let (_, mut prev_q) = eval_bvh_joint_local(&clip.frames[start_f], j);
        for fi in (start_f + 1)..clip.frames.len() {
            let (_, cur_q) = eval_bvh_joint_local(&clip.frames[fi], j);
            let d = quat_angle_deg(prev_q, cur_q);
            if d > best.delta_deg {
                best = JumpStat {
                    joint_name: j.name.clone(),
                    frame_from: fi - 1,
                    delta_deg: d,
                };
            }
            prev_q = cur_q;
        }
    }
    best
}

fn audit_bvh(path: &Path) -> Result<BvhAuditReport, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read BVH '{}': {}", path.display(), e))?;
    let clip = BvhClip::parse(&text)
        .map_err(|e| format!("Failed to parse BVH '{}': {}", path.display(), e))?;

    let max_offset_raw = clip
        .joints
        .iter()
        .map(|j| j.offset.length())
        .fold(0.0f32, f32::max);
    let scale_heuristic = if max_offset_raw > 5.0 {
        "cm (>5 -> 0.006)"
    } else {
        "m (<=5 -> 0.62)"
    };

    let mut mapped_joints = Vec::new();
    let mut unmapped_joints = Vec::new();
    let mut by_bone: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for j in &clip.joints {
        match j.mapped_bone {
            Some(bid) => {
                let bname = format!("{:?}", bid);
                mapped_joints.push((j.name.clone(), bname.clone()));
                by_bone.entry(bname).or_default().push(j.name.clone());
            }
            None => unmapped_joints.push(j.name.clone()),
        }
    }
    let duplicate_bone_targets = by_bone.into_iter().filter(|(_, v)| v.len() > 1).collect();

    let root_idx = clip
        .joints
        .iter()
        .position(|j| {
            j.channels
                .iter()
                .any(|c| matches!(c, BvhChannel::Xpos | BvhChannel::Ypos | BvhChannel::Zpos))
        })
        .unwrap_or(0);
    let last_f = clip.frames.len().saturating_sub(1);
    let f1 = 1usize.min(last_f);

    let props = RigProportions::default();
    let sample_n = 30usize;
    let dur = clip.duration_sec().max(clip.frame_time);
    let mut nan_count = 0usize;
    let mut min_fy = f32::INFINITY;
    let mut max_fy = f32::NEG_INFINITY;
    let (mut min_kl, mut max_kl) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_kr, mut max_kr) = (f32::INFINITY, f32::NEG_INFINITY);
    let mut pelvis_y_clamp_hits = 0usize;
    for si in 0..sample_n {
        let t = dur * (si as f32) / (sample_n.saturating_sub(1).max(1) as f32);
        let raw_p = clip.sample_pose(t, Vec3::ZERO, 0.0);
        if raw_p.pelvis_offset.y <= -0.2799 || raw_p.pelvis_offset.y >= 0.2499 {
            pelvis_y_clamp_hits += 1;
        }
        let pose = clip.sample_pose_grounded(t, Vec3::ZERO, 0.0, props, 1.0);
        let skel = WorldSkeleton::solve(&pose, props, 1.0);
        let fl = skel.bone_pos(BoneId::FootL);
        let fr = skel.bone_pos(BoneId::FootR);
        if !fl.is_finite() || !fr.is_finite() || !pose.root_pos.is_finite() {
            nan_count += 1;
            continue;
        }
        let lower_y = fl.y.min(fr.y);
        min_fy = min_fy.min(lower_y);
        max_fy = max_fy.max(lower_y);
        let kl = knee_bend_deg(&skel, BoneId::ThighL, BoneId::ShinL, BoneId::FootL);
        let kr = knee_bend_deg(&skel, BoneId::ThighR, BoneId::ShinR, BoneId::FootR);
        min_kl = min_kl.min(kl);
        max_kl = max_kl.max(kl);
        min_kr = min_kr.min(kr);
        max_kr = max_kr.max(kr);
    }

    Ok(BvhAuditReport {
        file: path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown.bvh")
            .to_string(),
        format: "bvh",
        frames: clip.frames.len(),
        frame_time_sec: clip.frame_time,
        fps: if clip.frame_time > 1e-6 {
            1.0 / clip.frame_time
        } else {
            0.0
        },
        duration_sec: clip.duration_sec(),
        total_channels: clip.total_channels,
        joint_count: clip.joints.len(),
        max_offset_raw,
        auto_scale: clip.auto_scale,
        scale_heuristic,
        mapped_joints,
        unmapped_joints,
        duplicate_bone_targets,
        root_motion_all: compute_bvh_root_motion(&clip, root_idx, 0),
        root_motion_from_frame1: compute_bvh_root_motion(&clip, root_idx, f1),
        loop_f0_to_end: compute_bvh_loop(&clip, 0, last_f),
        loop_f1_to_end: compute_bvh_loop(&clip, f1, last_f),
        max_jump_all_joints: compute_bvh_max_jump(&clip, 0, false),
        max_jump_all_joints_from_f1: compute_bvh_max_jump(&clip, f1, false),
        max_jump_mapped_from_f1: compute_bvh_max_jump(&clip, f1, true),
        grounded_probe: GroundedProbeStat {
            samples: sample_n,
            nan_count,
            min_lower_foot_y_m: if min_fy.is_finite() { min_fy } else { 0.0 },
            max_lower_foot_y_m: if max_fy.is_finite() { max_fy } else { 0.0 },
            min_knee_l_deg: if min_kl.is_finite() { min_kl } else { 0.0 },
            max_knee_l_deg: if max_kl.is_finite() { max_kl } else { 0.0 },
            min_knee_r_deg: if min_kr.is_finite() { min_kr } else { 0.0 },
            max_knee_r_deg: if max_kr.is_finite() { max_kr } else { 0.0 },
            pelvis_y_clamp_hits,
        },
    })
}

fn audit_gltf_clip(model: &LoadedGltfModel, clip: &GltfAnimClip) -> GltfClipStat {
    let mut dts: Vec<f32> = Vec::new();
    let mut max_kf = 0usize;
    let mut loop_sum = 0.0f32;
    let mut loop_max = 0.0f32;
    let mut loop_cnt = 0usize;
    let mut max_jump = JumpStat {
        joint_name: String::new(),
        frame_from: 0,
        delta_deg: 0.0,
    };

    // Prefer Pelvis/hips translation channel, otherwise any translation channel with largest XZ motion.
    let pelvis_node = model.humanoid_map.get(&BoneId::Pelvis).copied();
    let mut best_trans: Option<(String, f32, f32, bool)> = None;

    for ch in &clip.channels {
        max_kf = max_kf.max(ch.times.len());
        for w in ch.times.windows(2) {
            let dt = w[1] - w[0];
            if dt > 1e-5 {
                dts.push(dt);
            }
        }
        let nname = model
            .nodes
            .get(ch.node_idx)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| format!("node_{}", ch.node_idx));
        match &ch.values {
            GltfChannelValues::Rotations(qs) if qs.len() >= 2 => {
                let ld = quat_angle_deg(qs[0], qs[qs.len() - 1]);
                loop_sum += ld;
                loop_max = loop_max.max(ld);
                loop_cnt += 1;
                for i in 1..qs.len() {
                    let d = quat_angle_deg(qs[i - 1], qs[i]);
                    if d > max_jump.delta_deg {
                        max_jump = JumpStat {
                            joint_name: nname.clone(),
                            frame_from: i - 1,
                            delta_deg: d,
                        };
                    }
                }
            }
            GltfChannelValues::Translations(vs) if vs.len() >= 2 => {
                let mut path = 0.0f32;
                for i in 1..vs.len() {
                    path += Vec3::new(vs[i].x - vs[i - 1].x, 0.0, vs[i].z - vs[i - 1].z).length();
                }
                let net = Vec3::new(
                    vs[vs.len() - 1].x - vs[0].x,
                    0.0,
                    vs[vs.len() - 1].z - vs[0].z,
                )
                .length();
                let is_pelvis = pelvis_node == Some(ch.node_idx)
                    || nname.to_ascii_lowercase().contains("hip")
                    || nname.to_ascii_lowercase().contains("root");
                let replace = match &best_trans {
                    None => true,
                    Some((_, prev_p, _, prev_is_p)) => {
                        (is_pelvis && !prev_is_p) || (is_pelvis == *prev_is_p && path > *prev_p)
                    }
                };
                if replace {
                    best_trans = Some((nname, path, net, is_pelvis));
                }
            }
            _ => {}
        }
    }
    dts.sort_by(|a, b| a.total_cmp(b));
    let median_dt = if dts.is_empty() {
        0.0
    } else {
        dts[dts.len() / 2]
    };
    let (root_node_used, root_path_xz_m, root_net_xz_m) = best_trans
        .map(|(n, p, net, _)| (n, p, net))
        .unwrap_or_else(|| ("<none>".to_string(), 0.0, 0.0));
    let dur = clip.duration.max(1e-4);
    GltfClipStat {
        name: clip.name.clone(),
        duration_sec: clip.duration,
        channels: clip.channels.len(),
        max_keyframes: max_kf,
        median_dt_sec: median_dt,
        fps_est: if median_dt > 1e-5 {
            1.0 / median_dt
        } else {
            0.0
        },
        root_node_used,
        root_path_xz_m,
        root_net_xz_m,
        root_mean_speed_mps: root_path_xz_m / dur,
        in_place: root_net_xz_m < 0.05 && root_path_xz_m < 0.15,
        loop_mean_deg: if loop_cnt > 0 {
            loop_sum / loop_cnt as f32
        } else {
            0.0
        },
        loop_max_deg: loop_max,
        max_jump,
    }
}

fn audit_gltf(path: &Path) -> Result<GltfAuditReport, String> {
    let model = LoadedGltfModel::load_from_path(path)?;
    let mut skin_joint_indices: Vec<usize> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    for sk in &model.skins {
        for &ji in &sk.joints {
            if seen.insert(ji) {
                skin_joint_indices.push(ji);
            }
        }
    }
    let mapped_node_set: HashMap<usize, BoneId> =
        model.humanoid_map.iter().map(|(&b, &ni)| (ni, b)).collect();
    let mut humanoid_mapped: Vec<(String, String)> = model
        .humanoid_map
        .iter()
        .map(|(bid, &ni)| {
            let n = model
                .nodes
                .get(ni)
                .map(|x| x.name.clone())
                .unwrap_or_default();
            (format!("{:?}", bid), n)
        })
        .collect();
    humanoid_mapped.sort();

    let mut unmapped_skin_joints = Vec::new();
    let mut bvh_mapper_matched_skin_joints = Vec::new();
    let mut bvh_mapper_unmapped_skin_joints = Vec::new();
    for &ji in &skin_joint_indices {
        let nname = model
            .nodes
            .get(ji)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| format!("node_{}", ji));
        if !mapped_node_set.contains_key(&ji) {
            unmapped_skin_joints.push(nname.clone());
        }
        match map_bvh_joint_to_bone(&nname) {
            Some(bid) => bvh_mapper_matched_skin_joints.push((nname, format!("{:?}", bid))),
            None => bvh_mapper_unmapped_skin_joints.push(nname),
        }
    }

    let clips = model
        .animations
        .iter()
        .map(|c| audit_gltf_clip(&model, c))
        .collect();
    Ok(GltfAuditReport {
        file: path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown.glb")
            .to_string(),
        format: "gltf",
        node_count: model.nodes.len(),
        mesh_count: model.meshes.len(),
        skin_count: model.skins.len(),
        animation_count: model.animations.len(),
        min_y_m: model.min_y,
        rest_height_m: model.rest_height_m,
        skin_joint_count: skin_joint_indices.len(),
        humanoid_mapped,
        unmapped_skin_joints,
        bvh_mapper_matched_skin_joints,
        bvh_mapper_unmapped_skin_joints,
        clips,
    })
}

fn run() -> Result<(), String> {
    let mut as_json = false;
    let mut files: Vec<String> = Vec::new();
    for arg in std::env::args().skip(1) {
        if arg == "--json" {
            as_json = true;
        } else {
            files.push(arg);
        }
    }
    if files.is_empty() {
        return Err("Usage: motion_audit [--json] <file1.bvh|glb|gltf> [file2 ...]".to_string());
    }

    let mut json_items: Vec<serde_json::Value> = Vec::new();
    for f in &files {
        let p = Path::new(f);
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "bvh" => {
                let rep = audit_bvh(p)?;
                if as_json {
                    json_items.push(
                        serde_json::to_value(&rep)
                            .map_err(|e| format!("JSON serialize failed: {}", e))?,
                    );
                } else {
                    println!("=== BVH: {} ===", rep.file);
                    println!("  frames={} | frame_time={:.6}s ({:.2} fps) | duration={:.3}s | channels={}", rep.frames, rep.frame_time_sec, rep.fps, rep.duration_sec, rep.total_channels);
                    println!("  joints={} (mapped={}, unmapped={}) | max_offset={:.3} | auto_scale={} [{}]", rep.joint_count, rep.mapped_joints.len(), rep.unmapped_joints.len(), rep.max_offset_raw, rep.auto_scale, rep.scale_heuristic);
                    println!("  unmapped: {:?}", rep.unmapped_joints);
                    println!("  duplicates: {:?}", rep.duplicate_bone_targets);
                    println!("  root[0..N]: raw={:.2}, scaled={:.3}m, net={:.3}m, speed={:.3}m/s, in_place={}", rep.root_motion_all.raw_path_xz, rep.root_motion_all.scaled_path_xz_m, rep.root_motion_all.scaled_net_xz_m, rep.root_motion_all.scaled_mean_speed_mps, rep.root_motion_all.in_place);
                    println!("  root[1..N]: raw={:.2}, scaled={:.3}m, net={:.3}m, speed={:.3}m/s, in_place={}", rep.root_motion_from_frame1.raw_path_xz, rep.root_motion_from_frame1.scaled_path_xz_m, rep.root_motion_from_frame1.scaled_net_xz_m, rep.root_motion_from_frame1.scaled_mean_speed_mps, rep.root_motion_from_frame1.in_place);
                    println!("  loop(0->end): all_mean={:.2} deg, all_max={:.2} deg | mapped_mean={:.2} deg, mapped_max={:.2} deg", rep.loop_f0_to_end.all_mean_deg, rep.loop_f0_to_end.all_max_deg, rep.loop_f0_to_end.mapped_mean_deg, rep.loop_f0_to_end.mapped_max_deg);
                    println!("  loop(1->end): all_mean={:.2} deg, all_max={:.2} deg | mapped_mean={:.2} deg, mapped_max={:.2} deg", rep.loop_f1_to_end.all_mean_deg, rep.loop_f1_to_end.all_max_deg, rep.loop_f1_to_end.mapped_mean_deg, rep.loop_f1_to_end.mapped_max_deg);
                    println!(
                        "  max_jump[0..N] all: {} @f{} = {:.2} deg",
                        rep.max_jump_all_joints.joint_name,
                        rep.max_jump_all_joints.frame_from,
                        rep.max_jump_all_joints.delta_deg
                    );
                    println!(
                        "  max_jump[1..N] all: {} @f{} = {:.2} deg | mapped: {} @f{} = {:.2} deg",
                        rep.max_jump_all_joints_from_f1.joint_name,
                        rep.max_jump_all_joints_from_f1.frame_from,
                        rep.max_jump_all_joints_from_f1.delta_deg,
                        rep.max_jump_mapped_from_f1.joint_name,
                        rep.max_jump_mapped_from_f1.frame_from,
                        rep.max_jump_mapped_from_f1.delta_deg
                    );
                    println!("  grounded_probe({}): NaN={} | lower_foot_y=[{:.4}..{:.4}]m | kneeL=[{:.1}..{:.1}] deg | kneeR=[{:.1}..{:.1}] deg | pelvis_y_clamp_hits={}", rep.grounded_probe.samples, rep.grounded_probe.nan_count, rep.grounded_probe.min_lower_foot_y_m, rep.grounded_probe.max_lower_foot_y_m, rep.grounded_probe.min_knee_l_deg, rep.grounded_probe.max_knee_l_deg, rep.grounded_probe.min_knee_r_deg, rep.grounded_probe.max_knee_r_deg, rep.grounded_probe.pelvis_y_clamp_hits);
                }
            }
            "glb" | "gltf" => {
                let rep = audit_gltf(p)?;
                if as_json {
                    json_items.push(
                        serde_json::to_value(&rep)
                            .map_err(|e| format!("JSON serialize failed: {}", e))?,
                    );
                } else {
                    println!("=== GLTF: {} ===", rep.file);
                    println!("  nodes={} | meshes={} | skins={} | animations={} | min_y={:.4}m | rest_height={:.4}m", rep.node_count, rep.mesh_count, rep.skin_count, rep.animation_count, rep.min_y_m, rep.rest_height_m);
                    println!(
                        "  skin_joints={} | humanoid_mapped={} | unmapped_skin_joints={}",
                        rep.skin_joint_count,
                        rep.humanoid_mapped.len(),
                        rep.unmapped_skin_joints.len()
                    );
                    println!("  humanoid_mapped: {:?}", rep.humanoid_mapped);
                    println!("  unmapped_skin_joints: {:?}", rep.unmapped_skin_joints);
                    println!(
                        "  bvh_mapper_matched: {} | bvh_mapper_unmapped: {:?}",
                        rep.bvh_mapper_matched_skin_joints.len(),
                        rep.bvh_mapper_unmapped_skin_joints
                    );
                    for c in &rep.clips {
                        println!("  CLIP '{}' | dur={:.3}s | kf={} | dt={:.4}s (~{:.1}fps) | ch={} | root({}) path={:.3}m net={:.3}m v={:.3}m/s in_place={} | loop={:.2}/{:.2} deg | max_jump={} @k{} {:.2} deg",
                            c.name, c.duration_sec, c.max_keyframes, c.median_dt_sec, c.fps_est, c.channels,
                            c.root_node_used, c.root_path_xz_m, c.root_net_xz_m, c.root_mean_speed_mps, c.in_place,
                            c.loop_mean_deg, c.loop_max_deg, c.max_jump.joint_name, c.max_jump.frame_from, c.max_jump.delta_deg);
                    }
                }
            }
            other => return Err(format!("Unsupported extension '.{}' for '{}'", other, f)),
        }
    }
    if as_json {
        let out = serde_json::to_string_pretty(&json_items)
            .map_err(|e| format!("JSON format failed: {}", e))?;
        println!("{}", out);
    }
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("motion_audit error: {}", err);
        std::process::exit(1);
    }
}
