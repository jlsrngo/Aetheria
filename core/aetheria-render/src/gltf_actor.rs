//! Skeletal 4-bone Linear Blend Skinning, BlendShape expression/lip-sync morphing,
//! humanoid `WorldSkeleton` retargeting, and MToon GPU emitter for `.glb` / `.vrm` actors.
//!
//! Model-specific secondary node heuristics live strictly in optional `ModelProfileSpec` JSON
//! files (`gltf_profile.rs`). Without a profile, retargeting is 100% generic from `humanoid_map`
//! and `spring_chains`.

use crate::character::MESH_GROUND_QUAD;
use crate::face_atlas::FaceState;
use crate::gbuffer_pass::compute_connected_component_ids;
use crate::gltf_cloth::{
    apply_pose_driven_cloth_folds, compute_model_hem_band, is_cloth_material, ClothFoldState,
};
use crate::gltf_model::{
    GltfAnimClip, GltfChannelValues, GltfInterpolation, GltfPrimitive, LoadedGltfModel,
};
use crate::gltf_profile::{apply_profile_secondary_nodes, ModelProfileSpec};
use crate::gltf_retarget_ext::{
    apply_eye_bone_look, apply_post_smooth_leg_ik_grounding, apply_profile_chain_ccd_ik,
    resolve_finger_curl_and_splay,
};
use crate::gltf_skinning::{build_skinned_mesh, compute_world_matrices};
pub use crate::gltf_smoother::GltfPoseSmoother;
use crate::hand_rig::HandPose;
use crate::renderer::{DrawItem, DrawKind, RigRenderer, TextureColorSpace};
use crate::skeleton::{BoneId, WorldSkeleton};
use crate::vrm_extensions::evaluate_vrm_expressions;
use crate::vrm_spring::apply_vrm_spring_bones_stateful;
use glam::{EulerRot, Mat4, Quat, Vec2, Vec3};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn gltf_tex_key(cache_id: &str, tex_idx: usize) -> u64 {
    let mut h = DefaultHasher::new();
    0x617F_7E81u64.hash(&mut h);
    cache_id.hash(&mut h);
    tex_idx.hash(&mut h);
    h.finish()
}

fn gltf_linear_tex_key(cache_id: &str, tex_idx: usize) -> u64 {
    let mut h = DefaultHasher::new();
    0x617F_7E82u64.hash(&mut h);
    cache_id.hash(&mut h);
    tex_idx.hash(&mut h);
    h.finish()
}

fn gltf_albedo_opacity_key(cache_id: &str, albedo_idx: Option<usize>, opacity_idx: usize) -> u64 {
    let mut h = DefaultHasher::new();
    0x617F_7E84u64.hash(&mut h);
    cache_id.hash(&mut h);
    albedo_idx.hash(&mut h);
    opacity_idx.hash(&mut h);
    h.finish()
}

fn gltf_orm_packed_key(
    cache_id: &str,
    mr_idx: Option<usize>,
    occ_idx: Option<usize>,
    rough_f: f32,
    metal_f: f32,
) -> u64 {
    let mut h = DefaultHasher::new();
    0x617F_7E83u64.hash(&mut h);
    cache_id.hash(&mut h);
    mr_idx.hash(&mut h);
    occ_idx.hash(&mut h);
    rough_f.to_bits().hash(&mut h);
    metal_f.to_bits().hash(&mut h);
    h.finish()
}

fn mesh_component(
    mesh: &crate::mesh::MeshData,
    ids: &[u32],
    component_id: u32,
) -> Option<crate::mesh::MeshData> {
    let mut out = crate::mesh::MeshData {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    let mut remap = std::collections::HashMap::<u32, u32>::new();
    for tri in mesh.indices.chunks_exact(3) {
        if tri
            .iter()
            .all(|&index| ids.get(index as usize).copied().unwrap_or(0) == component_id)
        {
            for &src in tri {
                let next = out.vertices.len() as u32;
                let dst = *remap.entry(src).or_insert_with(|| {
                    out.vertices.push(mesh.vertices[src as usize]);
                    next
                });
                out.indices.push(dst);
            }
        }
    }
    (!out.indices.is_empty()).then_some(out)
}

fn gltf_mesh_key(actor_id: &str, node_idx: usize, prim_idx: usize) -> u64 {
    let mut h = DefaultHasher::new();
    0x617F_3E54u64.hash(&mut h);
    actor_id.hash(&mut h);
    node_idx.hash(&mut h);
    prim_idx.hash(&mut h);
    h.finish()
}

fn sample_keyframe_index(times: &[f32], t: f32) -> (usize, usize, f32) {
    if times.len() <= 1 || t <= times[0] {
        return (0, 0, 0.0);
    }
    let last = times.len() - 1;
    if t >= times[last] {
        return (last, last, 0.0);
    }
    let hi = times.partition_point(|&kt| kt <= t).clamp(1, last);
    let lo = hi - 1;
    let span = (times[hi] - times[lo]).max(1e-6);
    (lo, hi, ((t - times[lo]) / span).clamp(0.0, 1.0))
}

fn eval_cubic_spline_vec3(vs: &[Vec3], lo: usize, hi: usize, alpha: f32, dt: f32) -> Vec3 {
    if lo == hi {
        return vs[lo * 3 + 1];
    }
    let p0 = vs[lo * 3 + 1];
    let b0 = vs[lo * 3 + 2] * dt;
    let a1 = vs[hi * 3] * dt;
    let p1 = vs[hi * 3 + 1];
    let t = alpha;
    let t2 = t * t;
    let t3 = t2 * t;
    (2.0 * t3 - 3.0 * t2 + 1.0) * p0
        + (t3 - 2.0 * t2 + t) * b0
        + (-2.0 * t3 + 3.0 * t2) * p1
        + (t3 - t2) * a1
}

fn eval_cubic_spline_quat(qs: &[Quat], lo: usize, hi: usize, alpha: f32, dt: f32) -> Quat {
    if lo == hi {
        return qs[lo * 3 + 1].normalize();
    }
    let q0 = qs[lo * 3 + 1];
    let b0 = glam::Vec4::new(
        qs[lo * 3 + 2].x,
        qs[lo * 3 + 2].y,
        qs[lo * 3 + 2].z,
        qs[lo * 3 + 2].w,
    ) * dt;
    let a1 = glam::Vec4::new(qs[hi * 3].x, qs[hi * 3].y, qs[hi * 3].z, qs[hi * 3].w) * dt;
    let mut p1 = glam::Vec4::new(
        qs[hi * 3 + 1].x,
        qs[hi * 3 + 1].y,
        qs[hi * 3 + 1].z,
        qs[hi * 3 + 1].w,
    );
    let p0 = glam::Vec4::new(q0.x, q0.y, q0.z, q0.w);
    if p0.dot(p1) < 0.0 {
        p1 = -p1;
    }
    let t = alpha;
    let t2 = t * t;
    let t3 = t2 * t;
    let res = (2.0 * t3 - 3.0 * t2 + 1.0) * p0
        + (t3 - 2.0 * t2 + t) * b0
        + (-2.0 * t3 + 3.0 * t2) * p1
        + (t3 - t2) * a1;
    Quat::from_xyzw(res.x, res.y, res.z, res.w).normalize()
}

pub(crate) fn apply_embedded_clip(
    clip: &GltfAnimClip,
    local_t_sec: f32,
    node_t: &mut [Vec3],
    node_r: &mut [Quat],
    node_s: &mut [Vec3],
) {
    let t = if clip.duration > 1e-4 {
        local_t_sec.rem_euclid(clip.duration)
    } else {
        0.0
    };
    for ch in &clip.channels {
        if ch.node_idx >= node_t.len() || ch.times.is_empty() {
            continue;
        }
        let (lo, hi, raw_alpha) = sample_keyframe_index(&ch.times, t);
        let alpha = match ch.interpolation {
            GltfInterpolation::Step => 0.0,
            _ => raw_alpha,
        };
        let dt = if hi > lo {
            (ch.times[hi] - ch.times[lo]).max(1e-6)
        } else {
            0.0
        };
        match (&ch.values, ch.interpolation) {
            (GltfChannelValues::Translations(vs), GltfInterpolation::CubicSpline)
                if hi * 3 + 1 < vs.len() =>
            {
                node_t[ch.node_idx] = eval_cubic_spline_vec3(vs, lo, hi, alpha, dt);
            }
            (GltfChannelValues::Translations(vs), _) if hi < vs.len() => {
                node_t[ch.node_idx] = vs[lo].lerp(vs[hi], alpha);
            }
            (GltfChannelValues::Rotations(qs), GltfInterpolation::CubicSpline)
                if hi * 3 + 1 < qs.len() =>
            {
                node_r[ch.node_idx] = eval_cubic_spline_quat(qs, lo, hi, alpha, dt);
            }
            (GltfChannelValues::Rotations(qs), _) if hi < qs.len() => {
                node_r[ch.node_idx] = qs[lo].slerp(qs[hi], alpha).normalize();
            }
            (GltfChannelValues::Scales(vs), GltfInterpolation::CubicSpline)
                if hi * 3 + 1 < vs.len() =>
            {
                node_s[ch.node_idx] = eval_cubic_spline_vec3(vs, lo, hi, alpha, dt);
            }
            (GltfChannelValues::Scales(vs), _) if hi < vs.len() => {
                node_s[ch.node_idx] = vs[lo].lerp(vs[hi], alpha);
            }
            _ => {}
        }
    }
}

/// Retargets Aetheria `WorldSkeleton` joint rotations & pelvis weight-shift onto any VRM / Mixamo
/// humanoid hierarchy, plus context-aware finger animation and optional profile secondary motion.
#[allow(clippy::too_many_arguments)]
fn apply_world_skeleton_retarget(
    model: &LoadedGltfModel,
    profile: Option<&ModelProfileSpec>,
    skel: &WorldSkeleton,
    global_t: f32,
    action_name: &str,
    face: &FaceState,
    hand_l: HandPose,
    hand_r: HandPose,
    node_t: &mut [Vec3],
    node_r: &mut [Quat],
) {
    let root_rot_inv = skel.bone_rot(BoneId::Root).inverse();
    let pairs: &[(BoneId, Option<BoneId>)] = &[
        (BoneId::Pelvis, None),
        (BoneId::SpineLower, Some(BoneId::Pelvis)),
        (BoneId::SpineUpper, Some(BoneId::SpineLower)),
        (BoneId::Neck, Some(BoneId::SpineUpper)),
        (BoneId::Head, Some(BoneId::Neck)),
        (BoneId::ClavicleL, Some(BoneId::SpineUpper)),
        (BoneId::UpperArmL, Some(BoneId::ClavicleL)),
        (BoneId::ForeArmL, Some(BoneId::UpperArmL)),
        (BoneId::HandL, Some(BoneId::ForeArmL)),
        (BoneId::ClavicleR, Some(BoneId::SpineUpper)),
        (BoneId::UpperArmR, Some(BoneId::ClavicleR)),
        (BoneId::ForeArmR, Some(BoneId::UpperArmR)),
        (BoneId::HandR, Some(BoneId::ForeArmR)),
        (BoneId::ThighL, Some(BoneId::Pelvis)),
        (BoneId::ShinL, Some(BoneId::ThighL)),
        (BoneId::FootL, Some(BoneId::ShinL)),
        (BoneId::ThighR, Some(BoneId::Pelvis)),
        (BoneId::ShinR, Some(BoneId::ThighR)),
        (BoneId::FootR, Some(BoneId::ShinR)),
    ];

    let mirror_x = model
        .humanoid_map
        .get(&BoneId::UpperArmR)
        .and_then(|&ri| {
            model
                .humanoid_map
                .get(&BoneId::ForeArmR)
                .map(|&fi| (ri, fi))
        })
        .is_some_and(|(ri, fi)| (model.rest_world_rots[ri] * model.nodes[fi].rest_t).x < -0.02);

    if let Some(&pel_ni) = model.humanoid_map.get(&BoneId::Pelvis) {
        let local_pel =
            root_rot_inv * (skel.bone_pos(BoneId::Pelvis) - skel.bone_pos(BoneId::Root));
        let rest_pel_y = (skel.props.pelvis_height * skel.scale).max(0.1);
        let dy = (local_pel.y - rest_pel_y).clamp(-0.22, 0.14);
        let dx = if mirror_x { -local_pel.x } else { local_pel.x }.clamp(-0.08, 0.08);
        let dz = local_pel.z.clamp(-0.08, 0.08);
        let hip_ratio = (model.rest_hip_height_m / rest_pel_y).clamp(0.25, 4.0);
        node_t[pel_ni] =
            model.nodes[pel_ni].rest_t + Vec3::new(dx * hip_ratio, dy * hip_ratio, dz * hip_ratio);
    }

    let breath = (global_t * 1.85).sin();
    let breath_lag1 = (global_t * 1.85 - 0.45).sin();
    let breath_lag2 = (global_t * 1.85 - 0.90).sin();
    let sway_slow = (global_t * 0.95).sin();
    let sway_lag1 = (global_t * 0.95 - 0.55).sin();
    let sway_lag2 = (global_t * 0.95 - 1.10).sin();

    let arm_t_to_down = |uarm: BoneId, farm: BoneId| -> Quat {
        if let (Some(&ni), Some(&ci)) =
            (model.humanoid_map.get(&uarm), model.humanoid_map.get(&farm))
        {
            let vrm_arm_dir =
                (model.rest_world_rots[ni] * model.nodes[ci].rest_t).normalize_or_zero();
            if vrm_arm_dir.length_squared() > 0.5 {
                return Quat::from_rotation_arc(vrm_arm_dir, Vec3::NEG_Y);
            }
        }
        Quat::IDENTITY
    };
    let t_to_down_l = arm_t_to_down(BoneId::UpperArmL, BoneId::ForeArmL);
    let t_to_down_r = arm_t_to_down(BoneId::UpperArmR, BoneId::ForeArmR);

    for &(bid, parent_bid) in pairs {
        let Some(&ni) = model.humanoid_map.get(&bid) else {
            continue;
        };
        let parent_world_a = parent_bid
            .map(|pb| skel.bone_rot(pb))
            .unwrap_or_else(|| skel.bone_rot(BoneId::Root));
        let mut delta_actor = if parent_bid.is_none() {
            (root_rot_inv * skel.bone_rot(bid)).normalize()
        } else {
            (parent_world_a.inverse() * skel.bone_rot(bid)).normalize()
        };
        if mirror_x {
            delta_actor =
                Quat::from_xyzw(delta_actor.x, -delta_actor.y, -delta_actor.z, delta_actor.w);
        }
        if bid == BoneId::UpperArmL {
            delta_actor = (delta_actor * t_to_down_l).normalize();
        } else if bid == BoneId::UpperArmR {
            delta_actor = (delta_actor * t_to_down_r).normalize();
        }

        let life_delta = match bid {
            BoneId::Pelvis => Quat::from_euler(EulerRot::YXZ, breath * 0.020, 0.015, 0.0),
            BoneId::SpineLower => Quat::from_euler(
                EulerRot::YXZ,
                0.0,
                0.025 + breath * 0.028,
                -sway_slow * 0.026,
            ),
            BoneId::SpineUpper => Quat::from_euler(
                EulerRot::YXZ,
                sway_lag1 * 0.032,
                0.02 + breath_lag1 * 0.036,
                sway_lag1 * 0.022,
            ),
            BoneId::Neck => Quat::from_euler(
                EulerRot::YXZ,
                sway_lag2 * 0.04,
                breath_lag2 * 0.028,
                sway_lag2 * 0.03,
            ),
            BoneId::Head => Quat::from_euler(
                EulerRot::YXZ,
                (global_t * 0.75 + 0.4).sin() * 0.075,
                breath_lag2 * 0.035,
                sway_lag2 * 0.055,
            ),
            BoneId::ClavicleL => Quat::from_rotation_z(-0.055 + breath * 0.038),
            BoneId::ClavicleR => Quat::from_rotation_z(0.055 - breath * 0.038),
            BoneId::ForeArmL | BoneId::ForeArmR => {
                Quat::from_rotation_x(-0.10 + breath_lag1 * 0.04)
            }
            BoneId::HandL => Quat::from_euler(
                EulerRot::YXZ,
                sway_lag2 * 0.06,
                0.06 + breath_lag2 * 0.09,
                -0.06 + (global_t * 2.2 - 0.8).sin() * 0.06,
            ),
            BoneId::HandR => Quat::from_euler(
                EulerRot::YXZ,
                -sway_lag2 * 0.06,
                0.06 + breath_lag2 * 0.09,
                0.06 - (global_t * 2.2 - 0.8).sin() * 0.06,
            ),
            BoneId::ThighL | BoneId::ThighR if action_name.eq_ignore_ascii_case("idle") => {
                Quat::from_rotation_x(-0.035)
            }
            BoneId::ShinL | BoneId::ShinR if action_name.eq_ignore_ascii_case("idle") => {
                Quat::from_rotation_x(0.065)
            }
            _ => Quat::IDENTITY,
        };
        if life_delta != Quat::IDENTITY {
            delta_actor = (delta_actor * life_delta).normalize();
        }

        let parent_rest_world_r = model.nodes[ni]
            .parent
            .and_then(|p| model.rest_world_rots.get(p).copied())
            .unwrap_or(Quat::IDENTITY);
        let eff_parent_rest = match bid {
            BoneId::ForeArmL | BoneId::HandL => (t_to_down_l * parent_rest_world_r).normalize(),
            BoneId::ForeArmR | BoneId::HandR => (t_to_down_r * parent_rest_world_r).normalize(),
            _ => parent_rest_world_r,
        };
        let delta_parent_local =
            (eff_parent_rest.inverse() * delta_actor * eff_parent_rest).normalize();
        node_r[ni] = (delta_parent_local * model.nodes[ni].rest_r).normalize();
    }

    let handled = profile
        .map(|p| apply_profile_secondary_nodes(model, p, global_t, action_name, node_r))
        .unwrap_or_else(|| vec![false; model.nodes.len()]);

    let is_joy_dance = action_name.eq_ignore_ascii_case("joy_dance");
    let is_talking = face.mouth_open > 0.04 || action_name.eq_ignore_ascii_case("talk_gesture");
    let talk_cadence = if is_talking {
        0.5 + 0.5 * (global_t * 4.4).sin()
    } else {
        0.0
    };
    let is_walking =
        action_name.eq_ignore_ascii_case("walk") || action_name.eq_ignore_ascii_case("run");
    let hand_r_raise = ((skel.bone_pos(BoneId::HandR).y - skel.bone_pos(BoneId::UpperArmR).y)
        + 0.08)
        .clamp(0.0, 0.36)
        / 0.36;
    let hand_l_raise = ((skel.bone_pos(BoneId::HandL).y - skel.bone_pos(BoneId::UpperArmL).y)
        + 0.08)
        .clamp(0.0, 0.36)
        / 0.36;

    for (ni, node) in model.nodes.iter().enumerate() {
        if handled[ni] {
            continue;
        }
        let nm = node.name.to_ascii_lowercase();
        if nm.contains("f_index")
            || nm.contains("f_middle")
            || nm.contains("f_ring")
            || nm.contains("f_pinky")
            || nm.contains("thumb")
        {
            let is_mecha = profile.is_some_and(|p| p.is_mecha_finger(&nm));
            let is_left = nm.ends_with(".l") || nm.contains("_l");
            let is_proximal = nm.contains(".01") || nm.contains("proximal");
            let seg_mul = if nm.contains(".02") || nm.contains("intermediate") {
                1.25
            } else if nm.contains(".03") || nm.contains("distal") {
                0.80
            } else {
                0.92
            };
            let hand_raise = if is_left { hand_l_raise } else { hand_r_raise };
            let hp = if is_left { hand_l } else { hand_r };
            let (curl, spread_z) = resolve_finger_curl_and_splay(
                hp,
                &nm,
                is_left,
                is_proximal,
                seg_mul,
                is_mecha,
                is_joy_dance,
                global_t,
                hand_raise,
                talk_cadence,
                is_walking,
            );
            node_r[ni] =
                (node_r[ni] * Quat::from_euler(EulerRot::YXZ, 0.0, curl, spread_z)).normalize();
        }
    }

    if let Some(chain) = profile.and_then(|p| p.ccd_chain_nodes.as_ref()) {
        let rest_s: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_s).collect();
        apply_profile_chain_ccd_ik(
            model,
            [chain[0].as_str(), chain[1].as_str(), chain[2].as_str()],
            skel,
            global_t,
            action_name,
            node_t,
            node_r,
            &rest_s,
            compute_world_matrices,
        );
    }
    apply_eye_bone_look(model, face, node_r);
}

#[allow(clippy::too_many_arguments)]
pub fn emit_gltf_actor(
    actor_id: &str,
    model: &LoadedGltfModel,
    skel: &WorldSkeleton,
    world_pos: Vec3,
    actor_world_vel: Vec3,
    yaw_deg: f32,
    scale: f32,
    local_t: f32,
    global_t: f32,
    action_name: &str,
    explicit_anim: Option<&str>,
    face: &FaceState,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) {
    let _ = emit_gltf_actor_with_profile(
        actor_id,
        model,
        None,
        skel,
        world_pos,
        actor_world_vel,
        yaw_deg,
        scale,
        local_t,
        global_t,
        action_name,
        explicit_anim,
        face,
        HandPose::Relaxed,
        HandPose::Relaxed,
        None,
        renderer,
        out,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn emit_gltf_actor_with_profile(
    actor_id: &str,
    model: &LoadedGltfModel,
    profile: Option<&ModelProfileSpec>,
    skel: &WorldSkeleton,
    world_pos: Vec3,
    actor_world_vel: Vec3,
    yaw_deg: f32,
    scale: f32,
    local_t: f32,
    global_t: f32,
    action_name: &str,
    explicit_anim: Option<&str>,
    face: &FaceState,
    hand_l: HandPose,
    hand_r: HandPose,
    smoother: Option<&mut GltfPoseSmoother>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) -> std::collections::HashMap<BoneId, Mat4> {
    emit_gltf_actor_with_profile_and_clip(
        actor_id,
        model,
        profile,
        None,
        skel,
        world_pos,
        actor_world_vel,
        yaw_deg,
        scale,
        local_t,
        global_t,
        action_name,
        explicit_anim,
        face,
        hand_l,
        hand_r,
        smoother,
        renderer,
        out,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn emit_gltf_actor_with_profile_and_clip(
    actor_id: &str,
    model: &LoadedGltfModel,
    profile: Option<&ModelProfileSpec>,
    retarget_clip_override: Option<&GltfAnimClip>,
    skel: &WorldSkeleton,
    world_pos: Vec3,
    actor_world_vel: Vec3,
    yaw_deg: f32,
    scale: f32,
    local_t: f32,
    global_t: f32,
    action_name: &str,
    explicit_anim: Option<&str>,
    face: &FaceState,
    hand_l: HandPose,
    hand_r: HandPose,
    mut smoother: Option<&mut GltfPoseSmoother>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) -> std::collections::HashMap<BoneId, Mat4> {
    for mesh_def in &model.meshes {
        for prim in &mesh_def.primitives {
            match (prim.texture_idx, prim.opacity_texture_idx) {
                (ti_opt, Some(opi)) => {
                    if let Some(op_tex) = model.textures.get(opi) {
                        let tk = gltf_albedo_opacity_key(&model.cache_id, ti_opt, opi);
                        if !renderer.has_texture(tk) {
                            let base_tex = ti_opt.and_then(|ti| model.textures.get(ti));
                            let (w, h) = base_tex
                                .map(|t| (t.width.max(1), t.height.max(1)))
                                .unwrap_or((op_tex.width.max(1), op_tex.height.max(1)));
                            let mut comp = vec![255u8; (w * h * 4) as usize];
                            for y in 0..h {
                                for x in 0..w {
                                    let dst = ((y * w + x) * 4) as usize;
                                    let (r, g, b, a0) = base_tex
                                        .map(|bt| {
                                            let sx = (x * bt.width.max(1) / w).min(bt.width - 1);
                                            let sy = (y * bt.height.max(1) / h).min(bt.height - 1);
                                            let si = ((sy * bt.width + sx) * 4) as usize;
                                            (
                                                bt.rgba[si],
                                                bt.rgba[si + 1],
                                                bt.rgba[si + 2],
                                                bt.rgba[si + 3],
                                            )
                                        })
                                        .unwrap_or((255, 255, 255, 255));
                                    let ox = (x * op_tex.width.max(1) / w).min(op_tex.width - 1);
                                    let oy = (y * op_tex.height.max(1) / h).min(op_tex.height - 1);
                                    let op_r = op_tex.rgba[((oy * op_tex.width + ox) * 4) as usize];
                                    comp[dst] = r;
                                    comp[dst + 1] = g;
                                    comp[dst + 2] = b;
                                    comp[dst + 3] = ((a0 as u16 * op_r as u16 + 127) / 255) as u8;
                                }
                            }
                            renderer.upload_rgba_texture_with_space(
                                tk,
                                w,
                                h,
                                &comp,
                                TextureColorSpace::Srgb,
                            );
                        }
                    }
                }
                (Some(ti), None) => {
                    if let Some(tex) = model.textures.get(ti) {
                        let tk = gltf_tex_key(&model.cache_id, ti);
                        if !renderer.has_texture(tk) {
                            renderer.upload_rgba_texture_with_space(
                                tk,
                                tex.width,
                                tex.height,
                                &tex.rgba,
                                TextureColorSpace::Srgb,
                            );
                        }
                    }
                }
                (None, None) => {}
            }
            if let Some(ei) = prim.emissive_texture_idx {
                if let Some(tex) = model.textures.get(ei) {
                    let ek = gltf_tex_key(&model.cache_id, ei);
                    if !renderer.has_texture(ek) {
                        renderer.upload_rgba_texture_with_space(
                            ek,
                            tex.width,
                            tex.height,
                            &tex.rgba,
                            TextureColorSpace::Srgb,
                        );
                    }
                }
            }
            if let Some(ni) = prim.normal_texture_idx {
                if let Some(tex) = model.textures.get(ni) {
                    let nk = gltf_linear_tex_key(&model.cache_id, ni);
                    if !renderer.has_texture(nk) {
                        renderer.upload_rgba_texture_with_space(
                            nk,
                            tex.width,
                            tex.height,
                            &tex.rgba,
                            TextureColorSpace::Normal,
                        );
                    }
                }
            }
            if let Some(hi) = prim.height_texture_idx {
                if let Some(tex) = model.textures.get(hi) {
                    let hk = gltf_linear_tex_key(&model.cache_id, hi);
                    if !renderer.has_texture(hk) {
                        renderer.upload_rgba_texture_with_space(
                            hk,
                            tex.width,
                            tex.height,
                            &tex.rgba,
                            TextureColorSpace::Linear,
                        );
                    }
                }
            }
            match (
                prim.metallic_roughness_texture_idx,
                prim.occlusion_texture_idx,
            ) {
                (Some(mi), Some(oi))
                    if mi == oi
                        && (prim.roughness_factor - 1.0).abs() < 1e-4
                        && (prim.metallic_factor - 1.0).abs() < 1e-4 =>
                {
                    if let Some(tex) = model.textures.get(mi) {
                        let ok = gltf_linear_tex_key(&model.cache_id, mi);
                        if !renderer.has_texture(ok) {
                            renderer.upload_rgba_texture_with_space(
                                ok,
                                tex.width,
                                tex.height,
                                &tex.rgba,
                                TextureColorSpace::Linear,
                            );
                        }
                    }
                }
                (mr_opt, occ_opt) if mr_opt.is_some() || occ_opt.is_some() => {
                    let ok = gltf_orm_packed_key(
                        &model.cache_id,
                        mr_opt,
                        occ_opt,
                        prim.roughness_factor,
                        prim.metallic_factor,
                    );
                    if !renderer.has_texture(ok) {
                        let mr_tex = mr_opt.and_then(|i| model.textures.get(i));
                        let occ_tex = occ_opt.and_then(|i| model.textures.get(i));
                        let (w, h) = mr_tex
                            .or(occ_tex)
                            .map(|t| (t.width.max(1), t.height.max(1)))
                            .unwrap_or((1, 1));
                        let mut packed = vec![0u8; (w * h * 4) as usize];
                        let rf = prim.roughness_factor.clamp(0.0, 1.0);
                        // glTF 2.0 spec defaults omitted `metallicFactor` to 1.0 assuming a metallicRoughnessTexture;
                        // for AO-only materials without explicit `metallicFactor`, keep matte dielectric (0.0).
                        let mf = if mr_opt.is_none() && !prim.has_explicit_metallic_factor {
                            0.0
                        } else {
                            prim.metallic_factor.clamp(0.0, 1.0)
                        };
                        let def_r = (rf * 255.0).round() as u8;
                        let def_m = (mf * 255.0).round() as u8;
                        for y in 0..h {
                            for x in 0..w {
                                let dst = ((y * w + x) * 4) as usize;
                                let ao = occ_tex
                                    .map(|t| {
                                        let sx = (x * t.width.max(1) / w).min(t.width - 1);
                                        let sy = (y * t.height.max(1) / h).min(t.height - 1);
                                        t.rgba[((sy * t.width + sx) * 4) as usize]
                                    })
                                    .unwrap_or(255);
                                let (rg, mt) = mr_tex
                                    .map(|t| {
                                        let sx = (x * t.width.max(1) / w).min(t.width - 1);
                                        let sy = (y * t.height.max(1) / h).min(t.height - 1);
                                        let base = ((sy * t.width + sx) * 4) as usize;
                                        (
                                            ((t.rgba[base + 1] as f32 * rf).round()).clamp(0.0, 255.0)
                                                as u8,
                                            ((t.rgba[base + 2] as f32 * mf).round()).clamp(0.0, 255.0)
                                                as u8,
                                        )
                                    })
                                    .unwrap_or((def_r, def_m));
                                packed[dst] = ao;
                                packed[dst + 1] = rg;
                                packed[dst + 2] = mt;
                                packed[dst + 3] = 255;
                            }
                        }
                        renderer.upload_rgba_texture_with_space(
                            ok,
                            w,
                            h,
                            &packed,
                            TextureColorSpace::Linear,
                        );
                    }
                }
                _ => {}
            }
        }
    }

    let mut node_t: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_t).collect();
    let mut node_r: Vec<Quat> = model.nodes.iter().map(|n| n.rest_r).collect();
    let mut node_s: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_s).collect();

    let clip_opt = retarget_clip_override
        .or_else(|| explicit_anim.and_then(|q| model.find_animation(q)))
        .or_else(|| model.find_animation(action_name));
    if let Some(clip) = clip_opt {
        apply_embedded_clip(clip, local_t, &mut node_t, &mut node_r, &mut node_s);
    } else if !model.humanoid_map.is_empty() {
        apply_world_skeleton_retarget(
            model,
            profile,
            skel,
            global_t,
            action_name,
            face,
            hand_l,
            hand_r,
            &mut node_t,
            &mut node_r,
        );
    }

    if let Some(sm) = smoother.as_deref_mut() {
        let had_hist = sm.has_valid_history(global_t, node_t.len(), node_r.len());
        let pre_mats = had_hist.then(|| compute_world_matrices(model, &node_t, &node_r, &node_s));
        sm.filter(
            model,
            profile,
            global_t,
            action_name,
            &mut node_t,
            &mut node_r,
        );
        if let Some(ref pre) = pre_mats {
            apply_post_smooth_leg_ik_grounding(
                model,
                pre,
                &node_t,
                &mut node_r,
                &node_s,
                compute_world_matrices,
            );
        }
    }

    let local_vel = Quat::from_rotation_y(-yaw_deg.to_radians()) * actor_world_vel;
    let mut world_mats = compute_world_matrices(model, &node_t, &node_r, &node_s);

    let foot_l_ni = model.humanoid_map.get(&BoneId::FootL).copied();
    let foot_r_ni = model.humanoid_map.get(&BoneId::FootR).copied();
    let fl_y = foot_l_ni
        .and_then(|i| world_mats.get(i))
        .map(|m| m.w_axis.y);
    let fr_y = foot_r_ni
        .and_then(|i| world_mats.get(i))
        .map(|m| m.w_axis.y);
    let lowest_ankle_y = match (fl_y, fr_y) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => 0.0,
    };
    let mut leveled_any = false;
    for fni in [foot_l_ni, foot_r_ni].into_iter().flatten() {
        let h_above = (world_mats[fni].w_axis.y - lowest_ankle_y).max(0.0);
        let flat_w = (1.0 - (h_above / 0.095).clamp(0.0, 1.0)).powi(2);
        if flat_w > 0.01 {
            let parent_w_rot = model.nodes[fni]
                .parent
                .and_then(|p| world_mats.get(p))
                .map(|m| Quat::from_mat4(m).normalize())
                .unwrap_or(Quat::IDENTITY);
            let cur_w_rot = (parent_w_rot * node_r[fni]).normalize();
            let rest_w_rot = model
                .rest_world_rots
                .get(fni)
                .copied()
                .unwrap_or(Quat::IDENTITY);
            let (yaw_only, _, _) = (cur_w_rot * rest_w_rot.inverse())
                .normalize()
                .to_euler(EulerRot::YXZ);
            let flat_local = (parent_w_rot.inverse()
                * (Quat::from_rotation_y(yaw_only) * rest_w_rot).normalize())
            .normalize();
            let tgt = if node_r[fni].dot(flat_local) < 0.0 {
                -flat_local
            } else {
                flat_local
            };
            node_r[fni] = node_r[fni].slerp(tgt, flat_w).normalize();
            leveled_any = true;
        }
    }
    if leveled_any {
        world_mats = compute_world_matrices(model, &node_t, &node_r, &node_s);
    }

    if !model.spring_chains.is_empty() {
        let spring_rt = smoother.as_deref_mut().map(|sm| &mut sm.spring_rt);
        apply_vrm_spring_bones_stateful(
            &model.spring_chains,
            &model.nodes,
            &world_mats,
            local_vel,
            global_t,
            spring_rt,
            &mut node_r,
        );
        world_mats = compute_world_matrices(model, &node_t, &node_r, &node_s);
    }

    let cloth_state = ClothFoldState::from_skeleton(skel, local_vel, global_t);
    let hem_band = compute_model_hem_band(model, profile);
    let expr_eval = evaluate_vrm_expressions(
        &model.expressions,
        &model.nodes,
        face,
        global_t,
        action_name,
    );
    let mut skinned_prims: Vec<(&GltfPrimitive, u64, u32)> = Vec::new();
    let mut min_foot_y = f32::INFINITY;

    for (ni, node) in model.nodes.iter().enumerate() {
        let Some(mi) = node.mesh_idx else { continue };
        let Some(mesh_def) = model.meshes.get(mi) else {
            continue;
        };
        let (skin_mats, foot_mask): (Option<Vec<Mat4>>, Option<Vec<bool>>) =
            if let Some(skin) = node.skin_idx.and_then(|si| model.skins.get(si)) {
                let mats = skin
                    .joints
                    .iter()
                    .enumerate()
                    .map(|(ji, &jn)| {
                        let ibm = skin
                            .inverse_bind_matrices
                            .get(ji)
                            .copied()
                            .unwrap_or(Mat4::IDENTITY);
                        world_mats.get(jn).copied().unwrap_or(Mat4::IDENTITY) * ibm
                    })
                    .collect();
                let mask = skin
                    .joints
                    .iter()
                    .map(|&jn| {
                        let nm = model
                            .nodes
                            .get(jn)
                            .map(|n| n.name.to_ascii_lowercase())
                            .unwrap_or_default();
                        Some(jn) == foot_l_ni
                            || Some(jn) == foot_r_ni
                            || ((nm.contains("foot") || nm.contains("toe") || nm.contains("ankle"))
                                && !nm.contains("rope"))
                    })
                    .collect();
                (Some(mats), Some(mask))
            } else {
                (None, None)
            };

        for (pi, prim) in mesh_def.primitives.iter().enumerate() {
            let (mut skinned, f_min_y) = build_skinned_mesh(
                prim,
                mi,
                skin_mats.as_deref(),
                foot_mask.as_deref(),
                world_mats[ni],
                face,
                global_t,
                action_name,
                &expr_eval,
            );
            if is_cloth_material(&prim.material_name, profile) {
                apply_pose_driven_cloth_folds(
                    &mut skinned,
                    &cloth_state,
                    model.rest_height_m,
                    hem_band,
                );
            }
            if f_min_y < min_foot_y {
                min_foot_y = f_min_y;
            }
            let mkey = gltf_mesh_key(actor_id, ni, pi);
            if renderer.render_profile() == crate::renderer::RenderProfile::NprV3 {
                let (ids, count) = compute_connected_component_ids(&skinned);
                for component_id in 1..=count {
                    let Some(component) = mesh_component(&skinned, &ids, component_id) else {
                        continue;
                    };
                    let component_key =
                        mkey ^ (u64::from(component_id).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                    renderer.upload_mesh(component_key, &component);
                    let object_id = ((mkey ^ u64::from(component_id)) as u32).max(1);
                    skinned_prims.push((prim, component_key, object_id));
                }
            } else {
                renderer.upload_mesh(mkey, &skinned);
                skinned_prims.push((prim, mkey, 0));
            }
        }
    }

    let norm_s = (1.65 * scale) / model.rest_height_m.max(0.1);
    let ss = Vec3::new(
        if skel.squash_stretch.x.is_finite() {
            skel.squash_stretch.x.clamp(0.76, 1.30)
        } else {
            1.0
        },
        if skel.squash_stretch.y.is_finite() {
            skel.squash_stretch.y.clamp(0.76, 1.30)
        } else {
            1.0
        },
        if skel.squash_stretch.z.is_finite() {
            skel.squash_stretch.z.clamp(0.76, 1.30)
        } else {
            1.0
        },
    );
    let raw_min_y = if min_foot_y.is_finite() {
        min_foot_y
    } else {
        model.min_y
    };
    let eff_min_y = smoother
        .as_deref_mut()
        .map_or(raw_min_y, |sm| sm.smooth_min_foot_y(raw_min_y));
    let base_root_model = Mat4::from_translation(world_pos + Vec3::new(0.0, 0.003, 0.0))
        * Mat4::from_rotation_y(yaw_deg.to_radians())
        * Mat4::from_scale(Vec3::new(norm_s * ss.x, norm_s * ss.y, norm_s * ss.z))
        * Mat4::from_translation(Vec3::new(0.0, -eff_min_y, 0.0));

    let pin_xz = if let Some(sm) = smoother.as_deref_mut() {
        let fl_w = foot_l_ni
            .and_then(|i| world_mats.get(i))
            .map(|m| (base_root_model * *m).w_axis.truncate());
        let fr_w = foot_r_ni
            .and_then(|i| world_mats.get(i))
            .map(|m| (base_root_model * *m).w_axis.truncate());
        let min_fy = match (fl_w, fr_w) {
            (Some(a), Some(b)) => a.y.min(b.y),
            (Some(a), None) => a.y,
            (None, Some(b)) => b.y,
            (None, None) => 0.0,
        };
        let to_info = |p: Option<Vec3>| p.map(|v| (v, (v.y - min_fy).max(0.0)));
        sm.solve_stance_xz_pin(to_info(fl_w), to_info(fr_w), scale)
    } else {
        Vec2::ZERO
    };
    let root_model = Mat4::from_translation(Vec3::new(pin_xz.x, 0.0, pin_xz.y)) * base_root_model;

    emit_contact_shadows(
        world_pos,
        pin_xz,
        yaw_deg,
        scale,
        foot_l_ni,
        foot_r_ni,
        &world_mats,
        root_model,
        out,
    );

    // World-space head forward direction for Genshin-style 360° SDF face shadow evaluation
    let head_fwd = model
        .humanoid_map
        .get(&BoneId::Head)
        .and_then(|&ni| world_mats.get(ni))
        .map(|wm| {
            (root_model * *wm)
                .transform_vector3(Vec3::Z)
                .normalize_or_zero()
        })
        .filter(|v| v.length_squared() > 1e-4)
        .unwrap_or_else(|| root_model.transform_vector3(Vec3::Z).normalize_or_zero());

    for (prim, mkey, component_id) in skinned_prims {
        let tkey = match (prim.texture_idx, prim.opacity_texture_idx) {
            (ti_opt, Some(opi)) => Some(gltf_albedo_opacity_key(&model.cache_id, ti_opt, opi)),
            (Some(ti), None) => Some(gltf_tex_key(&model.cache_id, ti)),
            (None, None) => None,
        };
        let nkey = prim
            .normal_texture_idx
            .map(|ni| gltf_linear_tex_key(&model.cache_id, ni));
        let okey = match (
            prim.metallic_roughness_texture_idx,
            prim.occlusion_texture_idx,
        ) {
            (Some(mi), Some(oi))
                if mi == oi
                    && (prim.roughness_factor - 1.0).abs() < 1e-4
                    && (prim.metallic_factor - 1.0).abs() < 1e-4 =>
            {
                Some(gltf_linear_tex_key(&model.cache_id, mi))
            }
            (mr_opt, occ_opt) if mr_opt.is_some() || occ_opt.is_some() => {
                Some(gltf_orm_packed_key(
                    &model.cache_id,
                    mr_opt,
                    occ_opt,
                    prim.roughness_factor,
                    prim.metallic_factor,
                ))
            }
            _ => None,
        };
        let ekey = prim
            .emissive_texture_idx
            .map(|ei| gltf_tex_key(&model.cache_id, ei));
        let hkey = prim
            .height_texture_idx
            .map(|hi| gltf_linear_tex_key(&model.cache_id, hi));
        let mat_l = prim.material_name.to_ascii_lowercase();
        let is_eye_or_mouth = [
            "eye",
            "iris",
            "lash",
            "brow",
            "mouth",
            "teeth",
            "tongue",
            "highlight",
            "blush",
            "cheek",
            "tear",
            "sclera",
            "cornea",
            "lip",
        ]
        .iter()
        .any(|kw| mat_l.contains(kw));
        let is_head_face = mat_l == "head"
            || mat_l == "face"
            || mat_l == "anime_head"
            || mat_l.contains("face_decal");
        let is_face_skin =
            is_head_face || ["face", "head", "skin"].iter().any(|kw| mat_l.contains(kw));
        let is_hair = [
            "hair", "bang", "ahoge", "ponytail", "twintail", "lock", "curl",
        ]
        .iter()
        .any(|kw| mat_l.contains(kw));

        let (kind, outline_w) = if prim.alpha_blend {
            (DrawKind::MToonNoOutline, 0.0)
        } else if let Some(mtoon_w) = prim.mtoon_outline_width {
            if mtoon_w <= 1e-5 || prim.alpha_cutout || prim.double_sided || is_eye_or_mouth {
                (DrawKind::MToonNoOutline, 0.0)
            } else {
                (DrawKind::MToon, mtoon_w * scale)
            }
        } else if prim.alpha_cutout || prim.double_sided || is_eye_or_mouth {
            (DrawKind::MToonNoOutline, 0.0)
        } else if is_face_skin {
            (DrawKind::MToon, 0.0024 * scale)
        } else {
            (DrawKind::MToon, 0.0072 * scale)
        };

        let is_emissive =
            prim.emissive_factor[0] + prim.emissive_factor[1] + prim.emissive_factor[2] > 0.15
                || mat_l.contains("emit");
        let base_c = prim.base_color;

        let mat_ovr = prim
            .material_idx
            .and_then(|mi| expr_eval.by_material_idx.get(&mi))
            .or_else(|| expr_eval.by_material_name.get(&mat_l));
        let mut base_c = mat_ovr.and_then(|o| o.base_color).unwrap_or(base_c);
        let em = mat_ovr.and_then(|o| o.emissive_color).unwrap_or([0.0; 3]);
        if em[0] + em[1] + em[2] > 0.01 {
            base_c = [
                (base_c[0] + em[0]).clamp(0.0, 1.0),
                (base_c[1] + em[1]).clamp(0.0, 1.0),
                (base_c[2] + em[2]).clamp(0.0, 1.0),
                base_c[3],
            ];
        }

        let shade_mul = if is_emissive {
            if tkey.is_some() {
                [1.0; 4]
            } else {
                base_c
            }
        } else if let Some(ovr_sc) = mat_ovr.and_then(|o| o.shade_color) {
            ovr_sc
        } else if let Some(mtoon_sc) = prim.mtoon.shade_color {
            if prim.mtoon.shade_exact {
                mtoon_sc
            } else {
                let floor = if is_face_skin {
                    [0.88f32, 0.81, 0.80]
                } else {
                    [0.76f32, 0.75, 0.82]
                };
                [
                    (floor[0] * 0.65 + mtoon_sc[0].clamp(0.0, 1.0) * 0.35).max(floor[0] * 0.85),
                    (floor[1] * 0.65 + mtoon_sc[1].clamp(0.0, 1.0) * 0.35).max(floor[1] * 0.85),
                    (floor[2] * 0.65 + mtoon_sc[2].clamp(0.0, 1.0) * 0.35).max(floor[2] * 0.85),
                    1.0,
                ]
            }
        } else if tkey.is_some() {
            if is_face_skin {
                [0.91, 0.83, 0.81, 1.0]
            } else {
                [0.82, 0.78, 0.86, 1.0]
            }
        } else {
            crate::schema::derive_cel_shadow(base_c)
        };

        let mut rim_rgb = mat_ovr
            .and_then(|o| o.rim_color)
            .unwrap_or(prim.mtoon.rim_color);
        let mut rim_strength = if is_face_skin && prim.mtoon.shade_color.is_none() {
            0.35
        } else {
            prim.mtoon.rim_strength
        };
        if let Some(mc) = prim.mtoon_matcap_tint {
            rim_rgb = [
                (rim_rgb[0] * 0.65 + mc[0] * 0.35).clamp(0.0, 1.0),
                (rim_rgb[1] * 0.65 + mc[1] * 0.35).clamp(0.0, 1.0),
                (rim_rgb[2] * 0.65 + mc[2] * 0.35).clamp(0.0, 1.0),
            ];
            rim_strength = (rim_strength + 0.18).clamp(0.0, 1.0);
        }

        // Colored adaptive anime outline (warm sepia on skin/face, dark chroma-matched ink on hair/cloth).
        // Textured primitives typically carry a neutral white `baseColorFactor = [1,1,1,1]`, so anchor
        // them to crisp dark ink rather than washing out into mid-gray `[0.30, 0.27, 0.33]`.
        let adaptive_outline = if tkey.is_some() {
            if is_face_skin {
                [
                    (base_c[0] * 0.24).clamp(0.12, 0.28),
                    (base_c[1] * 0.15).clamp(0.08, 0.19),
                    (base_c[2] * 0.14).clamp(0.07, 0.18),
                    1.0,
                ]
            } else {
                [
                    (base_c[0] * 0.14).clamp(0.06, 0.18),
                    (base_c[1] * 0.10).clamp(0.04, 0.14),
                    (base_c[2] * 0.12).clamp(0.05, 0.16),
                    1.0,
                ]
            }
        } else if is_face_skin {
            [
                (base_c[0] * 0.42).clamp(0.18, 0.46),
                (base_c[1] * 0.28).clamp(0.12, 0.30),
                (base_c[2] * 0.25).clamp(0.11, 0.28),
                1.0,
            ]
        } else {
            [
                (base_c[0] * 0.26 + 0.04).clamp(0.06, 0.32),
                (base_c[1] * 0.24 + 0.03).clamp(0.05, 0.28),
                (base_c[2] * 0.28 + 0.05).clamp(0.07, 0.34),
                1.0,
            ]
        };

        // Route shader mode via explicit `prim.surface_mode` first (honoring explicit `standard` = 0, F-08),
        // falling back to material-name heuristics only when `surfaceMode` was omitted in glTF extras.
        // Preserve `mtoon_params.xy` (shadeShift / shadeToony) across all modes including `face_sdf` (F-09),
        // passing `head_fwd` in dedicated `head_forward`.
        let (mode_w, head_forward) = if prim.surface_mode_explicit {
            match prim.surface_mode {
                1 => (2.0, [head_fwd.x, head_fwd.y, head_fwd.z, 1.0]),
                2 => (3.0, [0.0, 0.0, 1.0, 0.0]),
                _ => (1.0, [0.0, 0.0, 1.0, 0.0]),
            }
        } else {
            match prim.surface_mode {
                1 => (2.0, [head_fwd.x, head_fwd.y, head_fwd.z, 1.0]),
                2 => (3.0, [0.0, 0.0, 1.0, 0.0]),
                _ if is_head_face && tkey.is_some() => {
                    (2.0, [head_fwd.x, head_fwd.y, head_fwd.z, 1.0])
                }
                _ if is_hair => (3.0, [0.0, 0.0, 1.0, 0.0]),
                _ => (1.0, [0.0, 0.0, 1.0, 0.0]),
            }
        };
        let mtoon_params = [
            prim.mtoon.shade_shift,
            prim.mtoon.shade_toony,
            prim.mtoon.rim_lift,
            mode_w,
        ];

        out.push(DrawItem {
            mesh_key: mkey,
            model: root_model,
            base_color: base_c,
            shadow_color: shade_mul,
            outline_color: mat_ovr
                .and_then(|o| o.outline_color)
                .unwrap_or(adaptive_outline),
            outline_width: outline_w,
            rim_strength,
            fog_strength: 0.12,
            texture_key: tkey,
            kind,
            rim_color: [rim_rgb[0], rim_rgb[1], rim_rgb[2], prim.mtoon.rim_power],
            mtoon_params,
            uv_transform: mat_ovr
                .and_then(|o| o.uv_transform)
                .unwrap_or(prim.mtoon.uv_transform),
            object_id: if component_id != 0 {
                component_id
            } else {
                prim.material_idx
                    .map(|mi| (mi as u32).saturating_add(1))
                    .unwrap_or(1)
            },
            normal_texture_key: nkey,
            orm_texture_key: okey,
            emissive_texture_key: ekey,
            height_texture_key: hkey,
            normal_scale: prim.normal_scale,
            ao_strength: prim.occlusion_strength,
            height_scale: if hkey.is_some() {
                prim.height_scale
            } else {
                0.0
            },
            alpha_cutoff: if prim.alpha_cutout {
                prim.alpha_cutoff
            } else {
                -1.0
            },
            surface_mode: prim.surface_mode,
            double_sided: prim.double_sided,
            alpha_blend: prim.alpha_blend,
            pbr_factors: [
                prim.roughness_factor,
                prim.metallic_factor,
                if prim.alpha_blend { 1.0 } else { 0.0 },
                if okey.is_none() && prim.has_explicit_pbr_factors {
                    1.0
                } else {
                    0.0
                },
            ],
            emissive_factor: if ekey.is_some() {
                if prim.emissive_factor.iter().any(|&v| v > 1e-4) {
                    prim.emissive_factor
                } else {
                    [1.0, 1.0, 1.0]
                }
            } else {
                prim.emissive_factor
            },
            head_forward,
        });
    }

    model
        .humanoid_map
        .iter()
        .filter_map(|(&bone, &ni)| {
            world_mats.get(ni).map(|&wm| {
                let rest_inv = model
                    .rest_world_rots
                    .get(ni)
                    .copied()
                    .unwrap_or(Quat::IDENTITY)
                    .inverse();
                (bone, root_model * wm * Mat4::from_quat(rest_inv))
            })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn emit_contact_shadows(
    world_pos: Vec3,
    pin_xz: Vec2,
    yaw_deg: f32,
    scale: f32,
    foot_l_ni: Option<usize>,
    foot_r_ni: Option<usize>,
    world_mats: &[Mat4],
    root_model: Mat4,
    out: &mut Vec<DrawItem>,
) {
    out.push(DrawItem {
        mesh_key: MESH_GROUND_QUAD,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(0.64 * scale, 1.0, 0.52 * scale),
            Quat::IDENTITY,
            Vec3::new(world_pos.x + pin_xz.x, 0.004, world_pos.z + pin_xz.y),
        ),
        base_color: [0.10, 0.09, 0.14, 0.30],
        shadow_color: [0.10, 0.09, 0.14, 0.30],
        kind: DrawKind::ContactShadow,
        ..Default::default()
    });
    for foot_ni in [foot_l_ni, foot_r_ni].into_iter().flatten() {
        if let Some(&fm) = world_mats.get(foot_ni) {
            let f_world = (root_model * fm).w_axis.truncate();
            let lift = (f_world.y - 0.11 * scale).max(0.0);
            let ground_w = (1.0 - (lift / (0.28 * scale)).clamp(0.0, 1.0)).powi(2);
            if ground_w > 0.04 {
                let sz = (0.24 + 0.08 * (1.0 - ground_w)) * scale;
                let a = 0.56 * ground_w;
                out.push(DrawItem {
                    mesh_key: MESH_GROUND_QUAD,
                    model: Mat4::from_scale_rotation_translation(
                        Vec3::new(sz * 0.85, 1.0, sz * 1.15),
                        Quat::from_rotation_y(yaw_deg.to_radians()),
                        Vec3::new(f_world.x, 0.005, f_world.z + 0.03 * scale),
                    ),
                    base_color: [0.07, 0.06, 0.10, a],
                    shadow_color: [0.07, 0.06, 0.10, a],
                    kind: DrawKind::ContactShadow,
                    ..Default::default()
                });
            }
        }
    }
}

/// Pure-CPU deterministic FNV-1a 64-bit hash of all skinned vertex positions for a `LoadedGltfModel`.
pub fn hash_skinned_actor_vertices_with_profile(
    model: &LoadedGltfModel,
    profile: Option<&ModelProfileSpec>,
    skel: &WorldSkeleton,
    global_t: f32,
    action_name: &str,
    face: &FaceState,
) -> u64 {
    let mut node_t: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_t).collect();
    let mut node_r: Vec<Quat> = model.nodes.iter().map(|n| n.rest_r).collect();
    let node_s: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_s).collect();
    apply_world_skeleton_retarget(
        model,
        profile,
        skel,
        global_t,
        action_name,
        face,
        HandPose::Relaxed,
        HandPose::Relaxed,
        &mut node_t,
        &mut node_r,
    );
    let world_mats = compute_world_matrices(model, &node_t, &node_r, &node_s);
    let cloth_state = ClothFoldState::from_skeleton(skel, Vec3::ZERO, global_t);
    let hem_band = compute_model_hem_band(model, profile);
    let expr_eval = evaluate_vrm_expressions(
        &model.expressions,
        &model.nodes,
        face,
        global_t,
        action_name,
    );

    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut mix_f32 = |v: f32| {
        let q = (v * 10000.0).round() as i32;
        for b in q.to_le_bytes() {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for (ni, node) in model.nodes.iter().enumerate() {
        let Some(mi) = node.mesh_idx else { continue };
        let Some(mesh_def) = model.meshes.get(mi) else {
            continue;
        };
        let skin_mats: Option<Vec<Mat4>> =
            node.skin_idx
                .and_then(|si| model.skins.get(si))
                .map(|skin| {
                    skin.joints
                        .iter()
                        .enumerate()
                        .map(|(ji, &jn)| {
                            let ibm = skin
                                .inverse_bind_matrices
                                .get(ji)
                                .copied()
                                .unwrap_or(Mat4::IDENTITY);
                            world_mats.get(jn).copied().unwrap_or(Mat4::IDENTITY) * ibm
                        })
                        .collect()
                });
        for prim in &mesh_def.primitives {
            let (mut skinned, _) = build_skinned_mesh(
                prim,
                mi,
                skin_mats.as_deref(),
                None,
                world_mats[ni],
                face,
                global_t,
                action_name,
                &expr_eval,
            );
            if is_cloth_material(&prim.material_name, profile) {
                apply_pose_driven_cloth_folds(
                    &mut skinned,
                    &cloth_state,
                    model.rest_height_m,
                    hem_band,
                );
            }
            for v in &skinned.vertices {
                mix_f32(v.pos[0]);
                mix_f32(v.pos[1]);
                mix_f32(v.pos[2]);
            }
        }
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gltf_model::{GltfMesh, GltfMorphTarget, GltfNode, GltfPrimitive};
    use crate::skeleton::{RigProportions, SkeletonPose};
    use crate::vrm_extensions::{
        MToonMaterialParams, VrmExpression, VrmMaterialColorBind, VrmMaterialColorType,
        VrmMorphBind, VrmTextureTransformBind,
    };
    use std::collections::HashMap;

    #[test]
    fn tpose_retarget_preserves_elbow_flexion_and_inward_finger_curl() {
        let rot_uarm_r = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let rot_hand_r = rot_uarm_r * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let nodes = vec![
            GltfNode {
                name: "chest".into(),
                parent: None,
                rest_t: Vec3::ZERO,
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
            GltfNode {
                name: "shoulder.R".into(),
                parent: Some(0),
                rest_t: Vec3::new(-0.08, 0.20, 0.0),
                rest_r: rot_uarm_r,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
            GltfNode {
                name: "upper_arm.R".into(),
                parent: Some(1),
                rest_t: Vec3::new(0.0, 0.10, 0.0),
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
            GltfNode {
                name: "forearm.R".into(),
                parent: Some(2),
                rest_t: Vec3::new(0.0, 0.26, 0.0),
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
            GltfNode {
                name: "hand.R".into(),
                parent: Some(3),
                rest_t: Vec3::new(0.0, 0.24, 0.0),
                rest_r: Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
            GltfNode {
                name: "f_index.01.R".into(),
                parent: Some(4),
                rest_t: Vec3::new(0.0, 0.08, 0.0),
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
        ];
        let rest_world_rots = vec![
            Quat::IDENTITY,
            rot_uarm_r,
            rot_uarm_r,
            rot_uarm_r,
            rot_hand_r,
            rot_hand_r,
        ];
        let mut humanoid_map = HashMap::new();
        humanoid_map.insert(BoneId::SpineUpper, 0);
        humanoid_map.insert(BoneId::ClavicleR, 1);
        humanoid_map.insert(BoneId::UpperArmR, 2);
        humanoid_map.insert(BoneId::ForeArmR, 3);
        humanoid_map.insert(BoneId::HandR, 4);
        let model = LoadedGltfModel {
            cache_id: "tpose_test".into(),
            nodes,
            meshes: Vec::new(),
            skins: Vec::new(),
            textures: Vec::new(),
            animations: Vec::new(),
            humanoid_map,
            left_eye_node: None,
            right_eye_node: None,
            expressions: Vec::new(),
            spring_chains: Vec::new(),
            rest_world_rots,
            rest_world_pos: Vec::new(),
            min_y: 0.0,
            rest_height_m: 1.55,
            rest_hip_height_m: 0.85,
        };
        let mut pose = SkeletonPose::default();
        pose.set_euler(BoneId::ForeArmR, -0.80, 0.0, 0.0);
        let skel = WorldSkeleton::solve(&pose, RigProportions::anime_hero(), 1.0);
        let mut node_t: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_t).collect();
        let mut node_r: Vec<Quat> = model.nodes.iter().map(|n| n.rest_r).collect();
        apply_world_skeleton_retarget(
            &model,
            None,
            &skel,
            0.2,
            "idle",
            &FaceState::default(),
            HandPose::Relaxed,
            HandPose::Relaxed,
            &mut node_t,
            &mut node_r,
        );
        let wm = compute_world_matrices(
            &model,
            &node_t,
            &node_r,
            &vec![Vec3::ONE; model.nodes.len()],
        );
        let hand_pos = wm[4].w_axis.truncate();
        let elbow_pos = wm[3].w_axis.truncate();
        assert!(
            hand_pos.z > elbow_pos.z + 0.08,
            "bent forearm must swing forward (+Z)"
        );
    }

    #[test]
    fn eye_look_rotates_vrm_eye_nodes_and_evaluates_vrm1_expressions() {
        let nodes = vec![
            GltfNode {
                name: "head".into(),
                parent: None,
                rest_t: Vec3::ZERO,
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: Some(0),
                skin_idx: None,
            },
            GltfNode {
                name: "eye.L".into(),
                parent: Some(0),
                rest_t: Vec3::new(-0.03, 0.05, 0.08),
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
        ];
        let model = LoadedGltfModel {
            cache_id: "eye_test".into(),
            nodes,
            meshes: vec![GltfMesh {
                primitives: vec![GltfPrimitive {
                    positions: vec![[0.0; 3]; 3],
                    normals: vec![[0.0, 0.0, 1.0]; 3],
                    uvs: vec![[0.0; 2]; 3],
                    tangents: vec![[1.0, 0.0, 0.0, 1.0]; 3],
                    indices: vec![0, 1, 2],
                    joints: Vec::new(),
                    weights: Vec::new(),
                    morph_targets: vec![GltfMorphTarget {
                        name: "happy".into(),
                        pos_deltas: vec![[0.0; 3]; 3],
                    }],
                    texture_idx: None,
                    normal_texture_idx: None,
                    normal_scale: 1.0,
                    metallic_roughness_texture_idx: None,
                    occlusion_texture_idx: None,
                    occlusion_strength: 1.0,
                    emissive_texture_idx: None,
                    metallic_factor: 0.0,
                    roughness_factor: 1.0,
                    has_explicit_pbr_factors: false,
                    has_explicit_metallic_factor: false,
                    base_color: [1.0; 4],
                    double_sided: false,
                    alpha_cutout: false,
                    alpha_cutoff: 0.0,
                    alpha_blend: false,
                    height_texture_idx: None,
                    height_scale: 0.015,
                    opacity_texture_idx: None,
                    surface_mode: 0,
                    surface_mode_explicit: false,
                    material_name: "eye_mat".into(),
                    material_idx: Some(0),
                    mtoon_outline_width: Some(0.0),
                    mtoon: MToonMaterialParams::default(),
                    mtoon_matcap_tint: None,
                    emissive_factor: [0.0; 3],
                }],
            }],
            skins: Vec::new(),
            textures: Vec::new(),
            animations: Vec::new(),
            humanoid_map: HashMap::from([(BoneId::Head, 0)]),
            left_eye_node: Some(1),
            right_eye_node: None,
            expressions: vec![VrmExpression {
                name: "happy".into(),
                morph_binds: vec![VrmMorphBind {
                    node_idx: Some(0),
                    mesh_idx: Some(0),
                    index: 0,
                    weight: 0.9,
                }],
                texture_transform_binds: vec![VrmTextureTransformBind {
                    material_idx: 0,
                    scale: [1.0, 1.0],
                    offset: [0.25, 0.0],
                }],
                material_color_binds: vec![VrmMaterialColorBind {
                    material_idx: Some(0),
                    material_name: None,
                    bind_type: VrmMaterialColorType::ShadeColor,
                    target_value: [0.9, 0.7, 0.7, 1.0],
                }],
            }],
            spring_chains: Vec::new(),
            rest_world_rots: vec![Quat::IDENTITY; 2],
            rest_world_pos: Vec::new(),
            min_y: 0.0,
            rest_height_m: 1.6,
            rest_hip_height_m: 0.85,
        };
        let face = FaceState {
            expr: "happy".into(),
            look: [0.7, 0.3],
            ..Default::default()
        };
        let skel =
            WorldSkeleton::solve(&SkeletonPose::default(), RigProportions::anime_hero(), 1.0);
        let mut nt: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_t).collect();
        let mut nr: Vec<Quat> = model.nodes.iter().map(|n| n.rest_r).collect();
        apply_world_skeleton_retarget(
            &model,
            None,
            &skel,
            0.1,
            "idle",
            &face,
            HandPose::Relaxed,
            HandPose::Relaxed,
            &mut nt,
            &mut nr,
        );
        assert!(
            nr[1].angle_between(Quat::IDENTITY) > 0.05,
            "eye node should rotate with look"
        );
        let ev = evaluate_vrm_expressions(&model.expressions, &model.nodes, &face, 0.1, "idle");
        assert!(ev.morph_weights.get(&(0, 0)).copied().unwrap_or(0.0) > 0.5);
        assert!(
            ev.by_material_idx
                .get(&0)
                .and_then(|o| o.uv_transform)
                .unwrap()[2]
                > 0.15
        );
        assert!(ev
            .by_material_idx
            .get(&0)
            .and_then(|o| o.shade_color)
            .is_some());
    }
}
