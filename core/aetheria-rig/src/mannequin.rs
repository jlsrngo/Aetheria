//! Mannequin motion-reference utilities:
//! - Manual pose keyframe interpolation into 2-Bone IK handles (`manual_poses`)
//! - Custom anchor pointer resolution (`pointers`)
//! - LLM-authored 2.5D PNG character/prop attachments (`attachments`)
//! - Exact 3D -> 2D screen-space projection of joints & pointers for the interactive UI popup and LLM consumers.

use crate::camera::Camera3D;
use crate::character::MESH_QUAD_25D;
use crate::fcurve::eval_fcurve_ease;
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::schema::{ActorSpec, ManualPoseKeyframe, RigPointerSpec};
use crate::skeleton::{BoneId, FootIkTarget, HandIkTarget, RigProportions, SkeletonPose, WorldSkeleton};
use crate::skin25d::build_skinned_attachment_mesh;
use glam::{Mat4, Quat, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;

fn lerp_opt_vec3(a: Option<[f32; 3]>, b: Option<[f32; 3]>, p: f32) -> Option<Vec3> {
    match (a, b) {
        (Some(va), Some(vb)) => Some(Vec3::from_array(va).lerp(Vec3::from_array(vb), p)),
        (Some(va), None) => Some(Vec3::from_array(va)),
        (None, Some(vb)) => Some(Vec3::from_array(vb)),
        (None, None) => None,
    }
}

/// Interpolates `manual_poses` keyframes at time `t` and layers IK/rotation overrides onto `pose`.
pub fn apply_manual_poses(
    pose: &mut SkeletonPose,
    keyframes: &[ManualPoseKeyframe],
    props: RigProportions,
    scale: f32,
    t: f32,
) {
    if keyframes.is_empty() {
        return;
    }
    let mut sorted: Vec<&ManualPoseKeyframe> = keyframes.iter().collect();
    sorted.sort_by(|a, b| a.t.total_cmp(&b.t));

    let (k0, k1, p) = if t <= sorted[0].t {
        (sorted[0], sorted[0], 0.0f32)
    } else if t >= sorted[sorted.len() - 1].t {
        let last = sorted[sorted.len() - 1];
        (last, last, 1.0f32)
    } else {
        let mut pair = (sorted[0], sorted[0], 0.0f32);
        for w in sorted.windows(2) {
            if t >= w[0].t && t <= w[1].t {
                let dur = (w[1].t - w[0].t).max(1e-4);
                let raw = ((t - w[0].t) / dur).clamp(0.0, 1.0);
                pair = (w[0], w[1], eval_fcurve_ease(w[0].ease.as_deref(), w[0].bezier, raw));
                break;
            }
        }
        pair
    };

    let rot_y = Quat::from_rotation_y(pose.root_yaw_rad);
    let char_back = (rot_y * Vec3::NEG_Z).normalize();
    let char_right = (rot_y * Vec3::X).normalize();

    if let Some(pelvis_off) = lerp_opt_vec3(k0.pelvis, k1.pelvis, p) {
        pose.pelvis_offset += pelvis_off;
    }
    if let Some(sp) = lerp_opt_vec3(k0.spine_euler_deg, k1.spine_euler_deg, p) {
        let q = Quat::from_euler(
            glam::EulerRot::YXZ,
            sp.y.to_radians(),
            sp.x.to_radians(),
            sp.z.to_radians(),
        );
        let i = BoneId::SpineUpper.idx();
        pose.local_rot[i] = (pose.local_rot[i] * q).normalize();
    }
    if let Some(hd) = lerp_opt_vec3(k0.head_euler_deg, k1.head_euler_deg, p) {
        let q = Quat::from_euler(
            glam::EulerRot::YXZ,
            hd.y.to_radians(),
            hd.x.to_radians(),
            hd.z.to_radians(),
        );
        let i = BoneId::Head.idx();
        pose.local_rot[i] = (pose.local_rot[i] * q).normalize();
    }

    // Hand IK overrides are stored as actor-local world targets relative to `root_pos`
    if let Some(hl) = lerp_opt_vec3(k0.hand_l, k1.hand_l, p) {
        pose.hand_ik_l = Some(HandIkTarget {
            world_pos: pose.root_pos + rot_y * (hl * scale),
            pole_dir: (char_back - char_right * 0.45).normalize(),
        });
    }
    if let Some(hr) = lerp_opt_vec3(k0.hand_r, k1.hand_r, p) {
        pose.hand_ik_r = Some(HandIkTarget {
            world_pos: pose.root_pos + rot_y * (hr * scale),
            pole_dir: (char_back + char_right * 0.45).normalize(),
        });
    }
    let ankle_h = props.ankle_height * scale;
    if let Some(fl) = lerp_opt_vec3(k0.foot_l, k1.foot_l, p) {
        let wp = pose.root_pos + rot_y * (fl * scale);
        pose.foot_ik_l = Some(FootIkTarget {
            world_pos: Vec3::new(wp.x, wp.y.max(ankle_h), wp.z),
            ground_locked: wp.y <= ankle_h + 0.015,
            foot_yaw_rad: pose.root_yaw_rad,
            foot_pitch_rad: 0.0,
        });
    }
    if let Some(fr) = lerp_opt_vec3(k0.foot_r, k1.foot_r, p) {
        let wp = pose.root_pos + rot_y * (fr * scale);
        pose.foot_ik_r = Some(FootIkTarget {
            world_pos: Vec3::new(wp.x, wp.y.max(ankle_h), wp.z),
            ground_locked: wp.y <= ankle_h + 0.015,
            foot_yaw_rad: pose.root_yaw_rad,
            foot_pitch_rad: 0.0,
        });
    }
}

/// Resolves world `(pos, rot)` for every custom pointer bound to an actor's skeleton.
pub fn resolve_actor_pointers(
    pointers: &[RigPointerSpec],
    skel: &WorldSkeleton,
) -> HashMap<String, (Vec3, Quat)> {
    let mut map = HashMap::with_capacity(pointers.len());
    for ptr in pointers {
        let bone = BoneId::from_name(&ptr.bone).unwrap_or(BoneId::Head);
        let b_pos = skel.bone_pos(bone);
        let b_rot = skel.bone_rot(bone);
        let wp = b_pos + b_rot * (Vec3::from_array(ptr.offset) * skel.scale);
        map.insert(ptr.id.clone(), (wp, b_rot));
    }
    map
}

fn attachment_tex_key(path: &Path) -> u64 {
    let mut h = DefaultHasher::new();
    0xA77A_C4EDu64.hash(&mut h);
    path.to_string_lossy().hash(&mut h);
    h.finish()
}

fn skinned_mesh_key(actor_id: &str, att_id: &str) -> u64 {
    let mut h = DefaultHasher::new();
    0x5C1A_25D0u64.hash(&mut h);
    actor_id.hash(&mut h);
    att_id.hash(&mut h);
    h.finish()
}

/// Emits alpha-blended 2.5D PNG character parts / props attached to bones or custom pointers.
pub fn append_actor_attachments(
    actor: &ActorSpec,
    skel: &WorldSkeleton,
    camera: &Camera3D,
    project_root: Option<&Path>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) {
    if actor.attachments.is_empty() {
        return;
    }
    let Some(root) = project_root else {
        return;
    };
    let pointer_map = resolve_actor_pointers(&actor.pointers, skel);

    for att in &actor.attachments {
        let img_rel = att.image.trim();
        if img_rel.is_empty() || img_rel.contains("..") {
            continue;
        }
        let img_path = root.join(img_rel);
        if !img_path.is_file() {
            continue;
        }
        let key = attachment_tex_key(&img_path);
        if !renderer.has_texture(key) {
            if let Ok(img) = image::open(&img_path) {
                let rgba = img.to_rgba8();
                renderer.upload_rgba_texture(key, rgba.width(), rgba.height(), rgba.as_raw());
            } else {
                continue;
            }
        }

        // If 2+ valid `skin_bones` are declared, deform a subdivided 2.5D grid via Linear Blend Skinning!
        let skin_chain: Vec<BoneId> = att
            .skin_bones
            .iter()
            .filter_map(|name| BoneId::from_name(name))
            .collect();
        if skin_chain.len() >= 2 {
            let mesh = build_skinned_attachment_mesh(
                skel,
                &skin_chain,
                att.size,
                Vec3::from_array(att.offset),
                6,
                12,
            );
            let mkey = skinned_mesh_key(&actor.id, &att.id);
            renderer.upload_mesh(mkey, &mesh);
            out.push(DrawItem {
                mesh_key: mkey,
                model: Mat4::IDENTITY,
                base_color: [1.0, 1.0, 1.0, 1.0],
                shadow_color: [1.0; 4],
                outline_color: [0.0; 4],
                outline_width: 0.0,
                rim_strength: 0.0,
                fog_strength: 0.0,
                texture_key: Some(key),
                kind: DrawKind::FacePatch,
                ..Default::default()
            });
            continue;
        }

        let (anchor_pos, anchor_rot) = if let Some(&(p, r)) = pointer_map.get(&att.target) {
            (p, r)
        } else {
            let bone = BoneId::from_name(&att.target).unwrap_or(BoneId::Head);
            (skel.bone_pos(bone), skel.bone_rot(bone))
        };

        let world_pos = anchor_pos + anchor_rot * (Vec3::from_array(att.offset) * skel.scale);
        let roll = Quat::from_rotation_z(att.rotation_deg.to_radians());
        let rot = if att.billboard {
            let to_cam = (camera.eye - world_pos).normalize_or_zero();
            let right = Vec3::Y.cross(to_cam).normalize_or_zero();
            let up = to_cam.cross(right).normalize_or_zero();
            if right.length_squared() > 1e-4 && up.length_squared() > 1e-4 {
                Quat::from_mat3(&glam::Mat3::from_cols(right, up, to_cam)) * roll
            } else {
                roll
            }
        } else {
            anchor_rot * roll
        };

        let size = Vec3::new(
            att.size[0].clamp(0.05, 4.0) * skel.scale,
            att.size[1].clamp(0.05, 4.0) * skel.scale,
            1.0,
        );
        out.push(DrawItem {
            mesh_key: MESH_QUAD_25D,
            model: Mat4::from_scale_rotation_translation(size, rot, world_pos),
            base_color: [1.0, 1.0, 1.0, 1.0],
            shadow_color: [1.0; 4],
            outline_color: [0.0; 4],
            outline_width: 0.0,
            rim_strength: 0.0,
            fog_strength: 0.0,
            texture_key: Some(key),
            kind: DrawKind::FacePatch,
            ..Default::default()
        });
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectedJointDot {
    pub id: String,
    pub label: String,
    /// `"joint"` for built-in skeleton handles or `"pointer"` for user/LLM custom pointers.
    pub kind: String,
    pub bone: String,
    /// Normalized screen coordinate `[u, v]` in `0..1` (top-left = `[0, 0]`, bottom-right = `[1, 1]`).
    pub screen: [f32; 2],
    /// Actor-local position `[x, y, z]` in meters (matches `manual_poses` coordinate space!).
    pub local_pos: [f32; 3],
    /// World-space 3D position `[x, y, z]` in meters.
    pub world_pos: [f32; 3],
    pub draggable: bool,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectedActorRig {
    pub actor_id: String,
    pub preset: String,
    pub dots: Vec<ProjectedJointDot>,
    pub edges: Vec<[String; 2]>,
}

fn project_world_to_uv(view_proj: Mat4, world_pos: Vec3) -> [f32; 2] {
    let clip = view_proj * Vec4::new(world_pos.x, world_pos.y, world_pos.z, 1.0);
    if clip.w.abs() < 1e-5 {
        return [0.5, 0.5];
    }
    let ndc_x = clip.x / clip.w;
    let ndc_y = clip.y / clip.w;
    [(ndc_x * 0.5 + 0.5).clamp(-0.2, 1.2), (0.5 - ndc_y * 0.5).clamp(-0.2, 1.2)]
}

/// Projects all key skeleton joints and custom pointers into screen UV + 3D world/local coordinates.
pub fn project_actor_rig(
    actor: &ActorSpec,
    skel: &WorldSkeleton,
    camera: &Camera3D,
    aspect: f32,
) -> ProjectedActorRig {
    let vp = camera.view_proj(aspect);
    let root_pos = skel.bone_pos(BoneId::Root);
    let inv_root_rot = skel.bone_rot(BoneId::Root).inverse();

    let key_bones: [(BoneId, &str, bool, &str); 15] = [
        (BoneId::Pelvis, "Pinggul (Pelvis)", true, "#f59e0b"),
        (BoneId::SpineUpper, "Dada (Chest)", false, "#94a3b8"),
        (BoneId::Head, "Kepala (Head)", true, "#f97316"),
        (BoneId::UpperArmL, "Bahu Kiri", false, "#94a3b8"),
        (BoneId::ForeArmL, "Siku Kiri", false, "#94a3b8"),
        (BoneId::HandL, "Tangan Kiri (IK)", true, "#22c55e"),
        (BoneId::UpperArmR, "Bahu Kanan", false, "#94a3b8"),
        (BoneId::ForeArmR, "Siku Kanan", false, "#94a3b8"),
        (BoneId::HandR, "Tangan Kanan (IK)", true, "#22c55e"),
        (BoneId::ThighL, "Paha Kiri", false, "#94a3b8"),
        (BoneId::ShinL, "Lutut Kiri", false, "#94a3b8"),
        (BoneId::FootL, "Kaki Kiri (IK)", true, "#38bdf8"),
        (BoneId::ThighR, "Paha Kanan", false, "#94a3b8"),
        (BoneId::ShinR, "Lutut Kanan", false, "#94a3b8"),
        (BoneId::FootR, "Kaki Kanan (IK)", true, "#38bdf8"),
    ];

    let mut dots = Vec::with_capacity(key_bones.len() + actor.pointers.len());
    for (bone, label, draggable, col) in key_bones {
        let wp = skel.bone_pos(bone);
        let lp = (inv_root_rot * (wp - root_pos)) / skel.scale.max(0.2);
        dots.push(ProjectedJointDot {
            id: bone.name().to_string(),
            label: label.to_string(),
            kind: "joint".to_string(),
            bone: bone.name().to_string(),
            screen: project_world_to_uv(vp, wp),
            local_pos: lp.to_array(),
            world_pos: wp.to_array(),
            draggable,
            color: col.to_string(),
        });
    }

    let ptr_map = resolve_actor_pointers(&actor.pointers, skel);
    for ptr in &actor.pointers {
        if let Some(&(wp, _)) = ptr_map.get(&ptr.id) {
            let lp = (inv_root_rot * (wp - root_pos)) / skel.scale.max(0.2);
            dots.push(ProjectedJointDot {
                id: ptr.id.clone(),
                label: ptr.label.clone().unwrap_or_else(|| ptr.id.clone()),
                kind: "pointer".to_string(),
                bone: ptr.bone.clone(),
                screen: project_world_to_uv(vp, wp),
                local_pos: lp.to_array(),
                world_pos: wp.to_array(),
                draggable: true,
                color: ptr.color.clone().unwrap_or_else(|| "#a855f7".to_string()),
            });
        }
    }

    let mut edges: Vec<[String; 2]> = [
        ("Pelvis", "SpineUpper"),
        ("SpineUpper", "Head"),
        ("SpineUpper", "UpperArmL"),
        ("UpperArmL", "ForeArmL"),
        ("ForeArmL", "HandL"),
        ("SpineUpper", "UpperArmR"),
        ("UpperArmR", "ForeArmR"),
        ("ForeArmR", "HandR"),
        ("Pelvis", "ThighL"),
        ("ThighL", "ShinL"),
        ("ShinL", "FootL"),
        ("Pelvis", "ThighR"),
        ("ThighR", "ShinR"),
        ("ShinR", "FootR"),
    ]
    .iter()
    .map(|(a, b)| [(*a).to_string(), (*b).to_string()])
    .collect();

    for ptr in &actor.pointers {
        let parent_name = BoneId::from_name(&ptr.bone)
            .map(BoneId::name)
            .unwrap_or("Head");
        edges.push([parent_name.to_string(), ptr.id.clone()]);
    }

    ProjectedActorRig {
        actor_id: actor.id.clone(),
        preset: actor.preset.clone(),
        dots,
        edges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{ActorSpec, RigAttachmentSpec, RigFilmSpec, StageSpec};
    use crate::scene::RigScene;

    #[test]
    fn mannequin_manual_pose_ik_projection_and_png_attachment_work() {
        let tmp = std::env::temp_dir().join(format!("aetheria_mannequin_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(tmp.join("img"));
        // Create a bright magenta synthetic character head PNG to attach to the mannequin
        let mut img = image::RgbaImage::new(64, 64);
        for p in img.pixels_mut() {
            *p = image::Rgba([240, 40, 200, 255]);
        }
        img.save(tmp.join("img").join("llm_head.png")).expect("save png");

        let spec = RigFilmSpec {
            version: 1,
            mode: "3d-stickman".into(),
            width: 320,
            height: 320,
            fps: 24,
            anime_stepped_fps: None,
            render_profile: None,
            painterly_strength: None,
            audio: None,
            stage: StageSpec { preset: Some("studio_putih".into()), ..Default::default() },
            actors: vec![ActorSpec {
                id: "dummy".into(),
                preset: "mannequin".into(),
                start_pos: [0.0, 0.0, 0.0],
                start_yaw: 0.0,
                scale: 1.0,
                style_override: None,
                hide_mannequin_body: true,
                pointers: vec![RigPointerSpec {
                    id: "topi".into(),
                    label: Some("Slot Topi".into()),
                    bone: "Head".into(),
                    offset: [0.0, 0.25, 0.0],
                    color: Some("#a855f7".into()),
                }],
                attachments: vec![RigAttachmentSpec {
                    id: "att_head".into(),
                    target: "Head".into(),
                    image: "img/llm_head.png".into(),
                    size: [0.55, 0.55],
                    offset: [0.0, 0.0, 0.05],
                    billboard: true,
                    rotation_deg: 0.0,
                    skin_bones: Vec::new(),
                }],
                manual_poses: vec![
                    ManualPoseKeyframe {
                        t: 0.0,
                        hand_r: Some([0.32, 0.72, 0.15]),
                        ..Default::default()
                    },
                    ManualPoseKeyframe {
                        t: 1.0,
                        hand_r: Some([0.36, 1.32, 0.12]),
                        ..Default::default()
                    },
                ],
                spring_bones: Vec::new(),
                proportions: None,
                sprite_clips: HashMap::new(),
                model_path: None,
                model_animation: None,
                cutout_rig: None,
            control_rig_keys: Vec::new(),
        marker_track_path: None,
                ..Default::default()
            }],
            timeline: vec![],
            camera: vec![],
        };

        let mut scene = RigScene::new(spec, Some(tmp.clone())).expect("scene init");
        let proj0 = scene.evaluate_projected_joints(0.0, 320, 320);
        let proj1 = scene.evaluate_projected_joints(1.0, 320, 320);
        assert_eq!(proj0.len(), 1);
        let hr0 = proj0[0].dots.iter().find(|d| d.id == "HandR").expect("HandR dot");
        let hr1 = proj1[0].dots.iter().find(|d| d.id == "HandR").expect("HandR dot");
        // HandR moved UP in 3D world Y and UP in screen V (smaller V!)
        assert!(hr1.world_pos[1] > hr0.world_pos[1] + 0.35, "expected HandR raised by manual pose IK");
        assert!(hr1.screen[1] < hr0.screen[1] - 0.10, "expected HandR screen V moved upward");
        assert!(proj0[0].dots.iter().any(|d| d.id == "topi" && d.kind == "pointer"));

        // Verify hide_mannequin_body renders the LLM magenta PNG attachment cleanly on GPU
        let mut renderer = RigRenderer::new().expect("wgpu init");
        let rgba = scene.render_frame_rgba(&mut renderer, 0.5, 320, 320).expect("render attached");
        let magenta_px = rgba
            .chunks_exact(4)
            .filter(|p| p[0] > 180 && p[1] < 90 && p[2] > 150)
            .count();
        assert!(magenta_px > 1000, "expected attached LLM PNG artwork pixels visible, got {}", magenta_px);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
