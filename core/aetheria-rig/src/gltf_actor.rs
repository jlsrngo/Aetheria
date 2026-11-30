//! Skeletal 4-bone Linear Blend Skinning, BlendShape expression/lip-sync morphing,
//! humanoid `WorldSkeleton` retargeting, and MToon GPU emitter for `.glb` / `.vrm` actors.

use crate::character::MESH_GROUND_QUAD;
use crate::face_atlas::{FaceState, Viseme};
use crate::gltf_model::{GltfAnimClip, GltfChannelValues, GltfPrimitive, LoadedGltfModel};
use crate::mesh::{MeshData, Vertex};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::skeleton::{BoneId, WorldSkeleton};
use crate::vrm_spring::apply_vrm_spring_bones;
use glam::{Mat4, Quat, Vec3};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn gltf_tex_key(cache_id: &str, tex_idx: usize) -> u64 {
    let mut h = DefaultHasher::new();
    0x617F_7E81u64.hash(&mut h);
    cache_id.hash(&mut h);
    tex_idx.hash(&mut h);
    h.finish()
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

fn apply_embedded_clip(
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
        let (lo, hi, alpha) = sample_keyframe_index(&ch.times, t);
        match &ch.values {
            GltfChannelValues::Translations(vs) if hi < vs.len() => {
                node_t[ch.node_idx] = vs[lo].lerp(vs[hi], alpha);
            }
            GltfChannelValues::Rotations(qs) if hi < qs.len() => {
                node_r[ch.node_idx] = qs[lo].slerp(qs[hi], alpha).normalize();
            }
            GltfChannelValues::Scales(vs) if hi < vs.len() => {
                node_s[ch.node_idx] = vs[lo].lerp(vs[hi], alpha);
            }
            _ => {}
        }
    }
}

/// Retargets Aetheria `WorldSkeleton` joint rotations onto a VRM / Mixamo humanoid hierarchy.
fn apply_world_skeleton_retarget(
    model: &LoadedGltfModel,
    skel: &WorldSkeleton,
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

    for &(bid, parent_bid) in pairs {
        let Some(&ni) = model.humanoid_map.get(&bid) else {
            continue;
        };
        let parent_rot = parent_bid
            .map(|pb| skel.bone_rot(pb))
            .unwrap_or_else(|| skel.bone_rot(BoneId::Root));
        let mut rel_delta = if parent_bid.is_none() {
            (root_rot_inv * skel.bone_rot(bid)).normalize()
        } else {
            (parent_rot.inverse() * skel.bone_rot(bid)).normalize()
        };
        // VRM/Mixamo rest pose is horizontal T-pose (±X in world space), whereas WorldSkeleton
        // rest pose hangs down (-Y). Detect horizontal world rest arm and lower it automatically.
        if matches!(bid, BoneId::UpperArmL | BoneId::UpperArmR) {
            let child_bid = if bid == BoneId::UpperArmL {
                BoneId::ForeArmL
            } else {
                BoneId::ForeArmR
            };
            if let Some(&ci) = model.humanoid_map.get(&child_bid) {
                let world_arm = model.rest_world_rots[ni] * model.nodes[ci].rest_t;
                if world_arm.x.abs() > world_arm.y.abs() * 1.15 {
                    let sign = if world_arm.x > 0.0 { -1.0f32 } else { 1.0f32 };
                    let t_to_down = Quat::from_rotation_z(sign * 1.15);
                    rel_delta = (t_to_down * rel_delta).normalize();
                }
            }
        }
        node_r[ni] = (model.nodes[ni].rest_r * rel_delta).normalize();
    }
}

fn compute_world_matrices(
    model: &LoadedGltfModel,
    node_t: &[Vec3],
    node_r: &[Quat],
    node_s: &[Vec3],
) -> Vec<Mat4> {
    let n = model.nodes.len();
    let mut mats = vec![Mat4::IDENTITY; n];
    let mut done = vec![false; n];

    fn resolve(
        i: usize,
        model: &LoadedGltfModel,
        nt: &[Vec3],
        nr: &[Quat],
        ns: &[Vec3],
        mats: &mut [Mat4],
        done: &mut [bool],
    ) {
        if done[i] {
            return;
        }
        let local_m = Mat4::from_scale_rotation_translation(ns[i], nr[i], nt[i]);
        if let Some(p) = model.nodes[i].parent {
            if p < model.nodes.len() && p != i {
                resolve(p, model, nt, nr, ns, mats, done);
                mats[i] = mats[p] * local_m;
                done[i] = true;
                return;
            }
        }
        mats[i] = local_m;
        done[i] = true;
    }

    for i in 0..n {
        resolve(i, model, node_t, node_r, node_s, &mut mats, &mut done);
    }
    mats
}

fn morph_weight_for_target(name: &str, face: &FaceState) -> f32 {
    let n = name.trim().to_ascii_lowercase();
    let expr = face.expr.trim().to_ascii_lowercase();
    let mo = face.mouth_open.clamp(0.0, 1.0);
    if n == "aa" || n == "a" || n == "vrc.v_aa" || n == "fcl_mth_a" {
        return if face.viseme == Viseme::A { mo.max(0.15) } else { 0.0 };
    }
    if n == "ih" || n == "i" || n == "vrc.v_ih" || n == "fcl_mth_i" {
        return if face.viseme == Viseme::I { mo.max(0.15) } else { 0.0 };
    }
    if n == "ou" || n == "u" || n == "vrc.v_ou" || n == "fcl_mth_u" {
        return if face.viseme == Viseme::U { mo.max(0.15) } else { 0.0 };
    }
    if n == "ee" || n == "e" || n == "vrc.v_e" || n == "fcl_mth_e" {
        return if face.viseme == Viseme::E { mo.max(0.15) } else { 0.0 };
    }
    if n == "oh" || n == "o" || n == "vrc.v_oh" || n == "fcl_mth_o" {
        return if face.viseme == Viseme::O { mo.max(0.15) } else { 0.0 };
    }
    if n.contains("blink") || n == "fcl_eye_close" {
        return face.blink.clamp(0.0, 1.0);
    }
    if (n.contains("happy") || n.contains("joy") || n.contains("smile"))
        && (expr == "senang" || expr == "semangat" || expr == "happy")
    {
        return 0.85;
    }
    if (n.contains("angry") || n.contains("anger")) && (expr == "marah" || expr == "angry") {
        return 0.85;
    }
    if (n.contains("sad") || n.contains("sorrow")) && (expr == "sedih" || expr == "sad") {
        return 0.85;
    }
    if (n.contains("surprised") || n.contains("shock")) && (expr == "kaget" || expr == "surprised") {
        return 0.85;
    }
    0.0
}

fn build_skinned_mesh(
    prim: &GltfPrimitive,
    skin_mats: Option<&[Mat4]>,
    node_mat: Mat4,
    face: &FaceState,
) -> MeshData {
    let vcount = prim.positions.len();
    let has_skin = skin_mats.is_some()
        && prim.joints.len() == vcount
        && prim.weights.len() == vcount;

    let morph_ws: Vec<f32> = prim
        .morph_targets
        .iter()
        .map(|mt| morph_weight_for_target(&mt.name, face))
        .collect();

    let mut vertices = Vec::with_capacity(vcount);
    for i in 0..vcount {
        let mut p = Vec3::from_array(prim.positions[i]);
        for (mi, mt) in prim.morph_targets.iter().enumerate() {
            let w = morph_ws[mi];
            if w > 1e-4 {
                p += Vec3::from_array(mt.pos_deltas[i]) * w;
            }
        }
        let n = Vec3::from_array(prim.normals[i]);

        let (final_p, final_n) = if has_skin {
            let mats = skin_mats.expect("checked");
            let js = prim.joints[i];
            let ws = prim.weights[i];
            let mut sum_p = Vec3::ZERO;
            let mut sum_n = Vec3::ZERO;
            let mut w_tot = 0.0f32;
            for k in 0..4 {
                let w = ws[k];
                let ji = js[k] as usize;
                if w > 1e-5 && ji < mats.len() {
                    let m = mats[ji];
                    sum_p += m.transform_point3(p) * w;
                    sum_n += m.transform_vector3(n) * w;
                    w_tot += w;
                }
            }
            if w_tot > 1e-4 {
                ((sum_p / w_tot), sum_n.normalize_or_zero())
            } else {
                (node_mat.transform_point3(p), node_mat.transform_vector3(n).normalize_or_zero())
            }
        } else {
            (
                node_mat.transform_point3(p),
                node_mat.transform_vector3(n).normalize_or_zero(),
            )
        };

        let nn = if final_n.length_squared() > 1e-6 {
            final_n
        } else {
            Vec3::Y
        };
        vertices.push(Vertex {
            pos: final_p.to_array(),
            normal: nn.to_array(),
            smooth_normal: nn.to_array(),
            uv: prim.uvs[i],
        });
    }

    let mut mesh = MeshData {
        vertices,
        indices: prim.indices.clone(),
    };
    mesh.compute_welded_smooth_normals();
    mesh
}

/// Emits a fully skinned, textured MToon anime `.glb` / `.vrm` actor standing cleanly on `y = 0`.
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
    // 1. Upload embedded textures once
    for (ti, tex) in model.textures.iter().enumerate() {
        let tk = gltf_tex_key(&model.cache_id, ti);
        if !renderer.has_texture(tk) {
            renderer.upload_rgba_texture(tk, tex.width, tex.height, &tex.rgba);
        }
    }

    // 2. Evaluate local node pose (embedded glTF clip OR humanoid WorldSkeleton retargeting)
    let mut node_t: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_t).collect();
    let mut node_r: Vec<Quat> = model.nodes.iter().map(|n| n.rest_r).collect();
    let mut node_s: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_s).collect();

    let clip_opt = explicit_anim
        .and_then(|q| model.find_animation(q))
        .or_else(|| model.find_animation(action_name));
    if let Some(clip) = clip_opt {
        apply_embedded_clip(clip, local_t, &mut node_t, &mut node_r, &mut node_s);
    } else if !model.humanoid_map.is_empty() {
        apply_world_skeleton_retarget(model, skel, &mut node_r);
    }

    let mut world_mats = compute_world_matrices(model, &node_t, &node_r, &node_s);
    if !model.spring_chains.is_empty() {
        // Transform world velocity into actor-local space before applying VRM SpringBone physics
        let local_vel = Quat::from_rotation_y(-yaw_deg.to_radians()) * actor_world_vel;
        apply_vrm_spring_bones(
            &model.spring_chains,
            &model.nodes,
            &world_mats,
            local_vel,
            global_t,
            &mut node_r,
        );
        world_mats = compute_world_matrices(model, &node_t, &node_r, &node_s);
    }

    // 3. Normalize to ~1.65m anime stature standing cleanly on y = 0 + actor root transform
    let target_h = 1.65 * scale;
    let norm_s = target_h / model.rest_height_m.max(0.1);
    let root_model = Mat4::from_translation(world_pos)
        * Mat4::from_rotation_y(yaw_deg.to_radians())
        * Mat4::from_scale(Vec3::splat(norm_s))
        * Mat4::from_translation(Vec3::new(0.0, -model.min_y, 0.0));

    // Soft radial contact shadow on ground
    out.push(DrawItem {
        mesh_key: MESH_GROUND_QUAD,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(0.68 * scale, 1.0, 0.56 * scale),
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

    // 4. Skin & emit all mesh primitives with MToon anime shading + ink outline
    for (ni, node) in model.nodes.iter().enumerate() {
        let Some(mi) = node.mesh_idx else { continue };
        let Some(mesh_def) = model.meshes.get(mi) else { continue };

        let skin_mats: Option<Vec<Mat4>> = node.skin_idx.and_then(|si| model.skins.get(si)).map(|skin| {
            skin.joints
                .iter()
                .enumerate()
                .map(|(ji, &joint_node)| {
                    let ibm = skin
                        .inverse_bind_matrices
                        .get(ji)
                        .copied()
                        .unwrap_or(Mat4::IDENTITY);
                    world_mats.get(joint_node).copied().unwrap_or(Mat4::IDENTITY) * ibm
                })
                .collect()
        });

        for (pi, prim) in mesh_def.primitives.iter().enumerate() {
            let skinned = build_skinned_mesh(prim, skin_mats.as_deref(), world_mats[ni], face);
            let mkey = gltf_mesh_key(actor_id, ni, pi);
            renderer.upload_mesh(mkey, &skinned);

            let tkey = prim.texture_idx.map(|ti| gltf_tex_key(&model.cache_id, ti));
            let mat_l = prim.material_name.to_ascii_lowercase();
            let is_eye_or_mouth = [
                "eye", "iris", "lash", "brow", "mouth", "teeth", "tongue", "highlight", "blush",
                "cheek", "tear", "sclera", "cornea", "lip",
            ]
            .iter()
            .any(|kw| mat_l.contains(kw));
            let is_face_skin = ["face", "head", "skin"].iter().any(|kw| mat_l.contains(kw));

            let (kind, outline_w) = if prim.alpha_blend && tkey.is_some() {
                (DrawKind::FacePatch, 0.0)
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

            // Emissive accents (e.g. VRM glowing details like `green_emit`): unshaded bright self-lit color
            let is_emissive = prim.emissive_factor[0] + prim.emissive_factor[1] + prim.emissive_factor[2] > 0.15
                || mat_l.contains("emit");
            let base_c = if is_emissive && tkey.is_none() {
                [
                    (prim.base_color[0] + prim.emissive_factor[0]).clamp(0.0, 1.0),
                    (prim.base_color[1] + prim.emissive_factor[1]).clamp(0.0, 1.0),
                    (prim.base_color[2] + prim.emissive_factor[2]).clamp(0.0, 1.0),
                    prim.base_color[3],
                ]
            } else {
                prim.base_color
            };

            // Warm anime cel shade multiplier (clean warm-peach tint on face, soft cool-violet on clothes/hair)
            let shade_mul = if is_emissive {
                if tkey.is_some() { [1.0, 1.0, 1.0, 1.0] } else { base_c }
            } else if tkey.is_some() {
                if is_face_skin {
                    [0.91, 0.83, 0.81, 1.0]
                } else {
                    [0.82, 0.78, 0.86, 1.0]
                }
            } else {
                crate::schema::derive_cel_shadow(base_c)
            };

            out.push(DrawItem {
                mesh_key: mkey,
                model: root_model,
                base_color: base_c,
                shadow_color: shade_mul,
                outline_color: [0.14, 0.10, 0.12, 1.0],
                outline_width: outline_w,
                rim_strength: if is_face_skin { 0.35 } else { 0.65 },
                fog_strength: 0.12,
                texture_key: tkey,
                kind,
            });
        }
    }
}
