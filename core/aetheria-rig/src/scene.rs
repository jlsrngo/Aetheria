//! High-level `RigScene` orchestrator combining stage, actors, multi-layer motion,
//! stateless deterministic spring physics, cached 2D curved faces, and 3D camera.

use crate::animation_state::{AnimationState, EvaluatedClipExtras, TrackPlayOptions};
use crate::angular_spring::{apply_angular_springs, AngularSpringConfig};
use crate::bvh::BvhClip;
use crate::camera::{evaluate_camera_with_overrides, Camera3D};
use crate::camera_fit::{accumulate_skeleton_aabb, solve_union_fit_camera, WorldAabb};
use crate::character::{
    build_character_draw_items_with_hands, build_verlet_cloth_draw_items, ensure_shared_meshes,
    resolve_character_style, CharacterStyle,
};
use crate::control_rig::sample_control_rig_meta;
use crate::cutout_rig::{append_cutout_actor_draw_items_full, LoadedCutoutRig};
use crate::face_atlas::{rasterize_face_rgba, FaceState, Viseme, FACE_TEX_SIZE};
use crate::gltf_actor::{emit_gltf_actor_with_profile_and_clip, GltfPoseSmoother};
use crate::gltf_model::{GltfAnimClip, LoadedGltfModel};
use crate::gltf_profile::ModelProfileSpec;
use crate::hand_rig::resolve_hand_poses;
use crate::lipsync::LipSyncTrack;
use crate::mannequin::{
    append_actor_attachments, apply_manual_poses, project_actor_rig, ProjectedActorRig,
};
use crate::motion::{evaluate_actor_timeline, organic_blink_at};
use crate::motion_clip_def::MotionClipDef;
use crate::part_attach::PreparedPartSet;
use crate::physics::{evaluate_verlet_chain, VerletChainParams};
use crate::procedural::build_procedural_pose;
use crate::renderer::{DrawItem, RigRenderer};
use crate::scene_assets::{preload_scene_assets, resolve_actor_styles};
use crate::schema::{ActorSpec, PropSpec, RigFilmSpec};
use crate::skeleton::{BoneId, RigProportions, WorldSkeleton};
use crate::spring::{evaluate_stateless_spring, SpringParams};
use crate::sprite_clip::{emit_sprite_clip_actor, LoadedSpriteClip};
use crate::stage::{build_stage_draw_items_at, build_stage_props_only, resolve_stage_environment};
use crate::universal_motion::{
    apply_beat_semantic_targets, apply_channel_motion_overlay, resolve_scene_props_with_history,
};
use glam::{Quat, Vec3};
use std::collections::HashMap;
use std::path::PathBuf;

pub use crate::demo_spec::demo_12s_film_spec;

pub struct RigScene {
    pub spec: RigFilmSpec,
    pub project_root: Option<PathBuf>,
    props_rig: RigProportions,
    actor_styles: HashMap<String, CharacterStyle>,
    bvh_cache: HashMap<String, BvhClip>,
    motion_clips_cache: HashMap<String, MotionClipDef>,
    sprite_clips_cache: HashMap<String, LoadedSpriteClip>,
    gltf_models_cache: HashMap<String, LoadedGltfModel>,
    model_profiles_cache: HashMap<String, ModelProfileSpec>,
    gltf_smoother_cache: HashMap<String, GltfPoseSmoother>,
    cutout_rigs_cache: HashMap<String, LoadedCutoutRig>,
    marker_tracks_cache: HashMap<String, crate::marker_solver::MarkerTrack>,
    channel_motions_cache: HashMap<String, crate::channel_motion::CompiledChannelMotion>,
    beat_intents_cache: HashMap<usize, Vec<(f32, crate::channel_motion::CompiledChannelMotion)>>,
    pub(crate) beat_intent_warnings: Vec<String>,
    part_sets_cache: HashMap<String, PreparedPartSet>,
    blueprints_cache: HashMap<String, crate::character_blueprint::CompiledBlueprint>,
    unified_rigs_cache: HashMap<String, crate::unified_anime_base::UnifiedAnimeRig>,
    retargeted_clips_cache: HashMap<String, GltfAnimClip>,
    union_fit_cameras: HashMap<usize, Camera3D>,
    baked_cloth_meshes: Vec<crate::scene_physics::BakedSceneCloth>,
    baked_physics: Option<std::sync::Arc<crate::bake::PhysicsBake>>,
    vo_lipsync: Option<LipSyncTrack>,
}

impl RigScene {
    pub fn new(mut spec: RigFilmSpec, project_root: Option<PathBuf>) -> Result<Self, String> {
        crate::world_catalog::apply_style_pack_to_spec(&mut spec, project_root.as_deref())?;
        spec.validate()?;
        let actor_styles = resolve_actor_styles(&spec, project_root.as_deref())?;
        let caches = preload_scene_assets(&spec, project_root.as_deref(), &actor_styles)?;
        let baked_physics =
            crate::scene_physics::prebake_scene_physics_with_root(&spec, project_root.as_deref())?;
        let baked_cloth_meshes = crate::scene_physics::prebake_scene_cloth_meshes_with_physics(
            &spec,
            baked_physics.as_deref(),
        )?;

        let mut scene = Self {
            spec,
            project_root,
            props_rig: RigProportions::default(),
            actor_styles,
            bvh_cache: caches.bvh_cache,
            motion_clips_cache: caches.motion_clips_cache,
            sprite_clips_cache: caches.sprite_clips_cache,
            gltf_models_cache: caches.gltf_models_cache,
            model_profiles_cache: caches.model_profiles_cache,
            gltf_smoother_cache: HashMap::new(),
            cutout_rigs_cache: caches.cutout_rigs_cache,
            marker_tracks_cache: caches.marker_tracks_cache,
            channel_motions_cache: caches.channel_motions_cache,
            beat_intents_cache: caches.beat_intents_cache,
            beat_intent_warnings: caches.beat_intent_warnings,
            part_sets_cache: caches.part_sets_cache,
            blueprints_cache: caches.blueprints_cache,
            unified_rigs_cache: caches.unified_rigs_cache,
            retargeted_clips_cache: caches.retargeted_clips_cache,
            union_fit_cameras: HashMap::new(),
            baked_cloth_meshes,
            baked_physics,
            vo_lipsync: caches.vo_lipsync,
        };
        scene.validate_skin_presets()?;
        scene.precompute_union_fit_cameras();
        Ok(scene)
    }

    fn validate_skin_presets(&self) -> Result<(), String> {
        for actor in &self.spec.actors {
            let mut requested: Vec<&str> = Vec::new();
            if let Some(sp) = actor.skin_preset.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                requested.push(sp);
            }
            for b in &self.spec.timeline {
                if b.actor == actor.id {
                    if let Some(sp) = b.skin_preset.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        requested.push(sp);
                    }
                }
            }
            if requested.is_empty() {
                continue;
            }
            let cutout_presets = actor
                .cutout_rig
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|rel| self.cutout_rigs_cache.get(rel))
                .map(|c| &c.spec.skin_presets);
            let bp_presets = actor
                .blueprint_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|rel| self.blueprints_cache.get(rel))
                .or_else(|| {
                    actor
                        .inline_blueprint
                        .as_ref()
                        .and_then(|_| self.blueprints_cache.get(&format!("inline:{}", actor.id)))
                })
                .map(|bp| &bp.skin_presets);

            for req_id in requested {
                let in_cutout = cutout_presets.is_some_and(|list| list.iter().any(|p| p.id == req_id));
                let in_bp = bp_presets.is_some_and(|list| list.iter().any(|p| p.id == req_id));
                if !in_cutout && !in_bp {
                    return Err(format!(
                        "[PERIKSA] Actor '{}' merujuk skin_preset '{}' yang tidak ditemukan pada cutoutRig/blueprint",
                        actor.id, req_id
                    ));
                }
            }
        }
        Ok(())
    }

    /// Precomputes fixed Global Union-AABB cameras for any `CameraBeat { mode: "union_fit" }`.
    fn precompute_union_fit_cameras(&mut self) {
        let aspect = (self.spec.width.max(1) as f32) / (self.spec.height.max(1) as f32);
        let prop_map: HashMap<String, &PropSpec> = self
            .spec
            .stage
            .props
            .iter()
            .map(|p| (p.id.clone(), p))
            .collect();
        let mut computed: HashMap<usize, Camera3D> = HashMap::new();
        for (bi, beat) in self.spec.camera.iter().enumerate() {
            if !beat.mode.trim().eq_ignore_ascii_case("union_fit") {
                continue;
            }
            let samples = beat.fit_samples.unwrap_or(24).clamp(2, 256);
            let target_actors: Vec<&ActorSpec> = match beat.target.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(tid) => {
                    let matched: Vec<&ActorSpec> = self.spec.actors.iter().filter(|a| a.id == tid).collect();
                    if matched.is_empty() {
                        self.spec.actors.iter().collect()
                    } else {
                        matched
                    }
                }
                None => self.spec.actors.iter().collect(),
            };
            let mut aabb = WorldAabb::empty();
            for s in 0..samples {
                let u = if samples > 1 { s as f32 / (samples - 1) as f32 } else { 0.0 };
                let ts = beat.t[0] + (beat.t[1] - beat.t[0]).max(0.0) * u;
                for &actor in &target_actors {
                    let (_, pose) = self.eval_actor_pose_at(actor, &prop_map, ts, None);
                    let a_props = self.actor_props(actor);
                    let mut skel = WorldSkeleton::solve(&pose, a_props, actor.scale);
            crate::scene_physics::apply_actor_constraints_to_skeleton(&mut skel, &actor.constraints);
                    let actor_h = actor
                        .model_path
                        .as_deref()
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .and_then(|rel| {
                            let mk = if actor.variant.is_some() {
                                format!("{}::actor::{}", rel, actor.id)
                            } else {
                                rel.to_string()
                            };
                            self.gltf_models_cache.get(&mk).or_else(|| self.gltf_models_cache.get(rel))
                        })
                        .map(|m| m.rest_height_m);
                    accumulate_skeleton_aabb(&skel, actor.scale, actor_h, &mut aabb);
                }
                if let Some(ref tid) = beat.target {
                    let resolved_ts = self.resolve_prop_transforms_at(ts);
                    if let Some(&(p, _, _)) = resolved_ts.get(tid) {
                        aabb.include_sphere(p, 0.35);
                    }
                }
            }
            let cam = solve_union_fit_camera(
                aabb,
                beat.angle_deg.unwrap_or(0.0),
                beat.pitch_deg.unwrap_or(8.0),
                beat.fov.unwrap_or(38.0),
                aspect,
                beat.margin.unwrap_or(0.08),
                beat.roll_deg.unwrap_or(0.0),
            );
            computed.insert(bi, cam);
        }
        self.union_fit_cameras = computed;
    }

    pub fn props_rig(&self) -> RigProportions {
        self.props_rig
    }

    /// Resolves per-actor proportions (e.g. Chibi 3D-stickman vs 6.5-head Anime Hero `aria`,
    /// or `cutout-rig.json`'s declared proportions when `actor.proportions` is unset).
    pub fn actor_props(&self, actor: &ActorSpec) -> RigProportions {
        let cutout_prop = actor
            .cutout_rig
            .as_deref()
            .map(str::trim)
            .and_then(|rel| self.cutout_rigs_cache.get(rel))
            .map(|r| r.spec.proportions.as_str());
        RigProportions::for_preset(
            &actor.preset,
            actor.proportions.as_deref().or(cutout_prop),
        )
    }

    /// Public pose evaluator used by the pure-CPU motion QA verifier (`crate::qa`).
    pub fn eval_actor_pose_public(
        &self,
        actor: &ActorSpec,
        prop_map: &HashMap<String, &PropSpec>,
        t: f32,
    ) -> (crate::motion::ActorTimelineState, crate::skeleton::SkeletonPose) {
        self.eval_actor_pose_at(actor, prop_map, t, None)
    }

    pub(crate) fn actor_channel_motion(
        &self,
        actor: &ActorSpec,
    ) -> Option<&crate::channel_motion::CompiledChannelMotion> {
        self.channel_motions_cache
            .get(&format!("inline:{}", actor.id))
            .or_else(|| {
                actor
                    .channel_motion_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .and_then(|rel| self.channel_motions_cache.get(rel))
            })
    }

    fn eval_raw_pose(
        &self,
        tl: &crate::motion::ActorTimelineState,
        a_props: RigProportions,
        scale: f32,
        t: f32,
    ) -> crate::skeleton::SkeletonPose {
        if let Some(ref mc_rel) = tl.motion_clip {
            if let Some(clip) = self.motion_clips_cache.get(mc_rel) {
                let mut pose = clip.sample_pose(
                    tl.local_t,
                    tl.pos,
                    tl.yaw_deg.to_radians(),
                    a_props,
                    scale,
                );
                if tl.upper_action.is_some() && tl.upper_weight > 0.01 {
                    let upper_pose = build_procedural_pose(tl, a_props, scale, t);
                    pose.blend_upper(&upper_pose, tl.upper_weight);
                }
                return pose;
            }
            if let Some(cm) = self.channel_motions_cache.get(mc_rel) {
                let reg = crate::control_channels::ControlChannels::load_embedded();
                let (rig_pose, _) = cm.sample_with_meta(reg, tl.local_t);
                let mut pose = crate::control_rig::solve_control_rig_pose(
                    rig_pose,
                    tl.pos,
                    tl.yaw_deg.to_radians(),
                    a_props,
                    scale,
                );
                crate::custom_bone_channels::apply_bone_channel_euler_deltas(
                    &mut pose,
                    &cm.sample_custom_bone_values(tl.local_t),
                );
                if tl.upper_action.is_some() && tl.upper_weight > 0.01 {
                    let upper_pose = build_procedural_pose(tl, a_props, scale, t);
                    pose.blend_upper(&upper_pose, tl.upper_weight);
                }
                return pose;
            }
        }
        if let Some(ref bvh_rel) = tl.bvh_path {
            if let Some(clip) = self.bvh_cache.get(bvh_rel) {
                let mut pose = clip.sample_pose_grounded(
                    tl.local_t,
                    tl.pos,
                    tl.yaw_deg.to_radians(),
                    a_props,
                    scale,
                );
                if tl.upper_action.is_some() && tl.upper_weight > 0.01 {
                    let upper_pose = build_procedural_pose(tl, a_props, scale, t);
                    pose.blend_upper(&upper_pose, tl.upper_weight);
                }
                return pose;
            }
        }
        build_procedural_pose(tl, a_props, scale, t)
    }

    fn apply_vo_talk_overlay(
        tl: &crate::motion::ActorTimelineState,
        pose: &mut crate::skeleton::SkeletonPose,
        a_props: RigProportions,
        scale: f32,
        t: f32,
        auto_vo: Option<(f32, Viseme)>,
        arms_locked: bool,
        preserve_arms: bool,
        head_locked: bool,
    ) {
        if tl.upper_action.is_none() && auto_vo.is_some_and(|(open, _)| open > 0.14) {
            let preserve_l = preserve_arms || pose.hand_ik_l.is_some();
            let preserve_r = preserve_arms || pose.hand_ik_r.is_some();
            let saved_l = if preserve_l {
                Some([
                    pose.local_rot[BoneId::UpperArmL.idx()],
                    pose.local_rot[BoneId::ForeArmL.idx()],
                    pose.local_rot[BoneId::HandL.idx()],
                ])
            } else {
                None
            };
            let saved_r = if preserve_r {
                Some([
                    pose.local_rot[BoneId::UpperArmR.idx()],
                    pose.local_rot[BoneId::ForeArmR.idx()],
                    pose.local_rot[BoneId::HandR.idx()],
                ])
            } else {
                None
            };
            let saved_head = if head_locked || tl.focus_target.is_some() {
                Some([pose.local_rot[BoneId::Neck.idx()], pose.local_rot[BoneId::Head.idx()]])
            } else {
                None
            };
            let mut talk_tl = tl.clone();
            talk_tl.upper_action = Some("talk_gesture".into());
            let w = if arms_locked { 0.22 } else { 0.45 };
            talk_tl.upper_weight = w;
            let talk_pose = build_procedural_pose(&talk_tl, a_props, scale, t);
            pose.blend_upper(&talk_pose, w);
            if let Some(sa) = saved_l {
                for (b, q) in [BoneId::UpperArmL, BoneId::ForeArmL, BoneId::HandL].into_iter().zip(sa) {
                    pose.local_rot[b.idx()] = q;
                }
            }
            if let Some(sa) = saved_r {
                for (b, q) in [BoneId::UpperArmR, BoneId::ForeArmR, BoneId::HandR].into_iter().zip(sa) {
                    pose.local_rot[b.idx()] = q;
                }
            }
            if let Some([neck_q, head_q]) = saved_head {
                pose.local_rot[BoneId::Neck.idx()] = neck_q;
                pose.local_rot[BoneId::Head.idx()] = head_q;
            }
        }
    }

    /// Resolves unified world `(pos, rot, scale)` for every prop at time `t`
    /// including active `attachTo` carry constraints and post-release pose persistence.
    pub fn resolve_prop_transforms_at(&self, t_sec: f32) -> HashMap<String, (Vec3, Quat, f32)> {
        let t = t_sec.max(0.0);
        let prop_map: HashMap<String, &PropSpec> = self
            .spec
            .stage
            .props
            .iter()
            .map(|p| (p.id.clone(), p))
            .collect();
        let mut skels = HashMap::with_capacity(self.spec.actors.len());
        for actor in &self.spec.actors {
            let a_props = self.actor_props(actor);
            let (_, pose, _, _) = self.eval_actor_pose_inner(actor, &prop_map, None, false, t, None);
            skels.insert(actor.id.clone(), WorldSkeleton::solve(&pose, a_props, actor.scale));
        }
        let sample_actor = |aid: &str, tau: f32| -> Option<WorldSkeleton> {
            self.spec.actors.iter().find(|a| a.id == aid).map(|a| {
                let a_props = self.actor_props(a);
                let (_, p, _, _) = self.eval_actor_pose_inner(a, &prop_map, None, false, tau, None);
                WorldSkeleton::solve(&p, a_props, a.scale)
            })
        };
        let mut resolved =
            resolve_scene_props_with_history(&self.spec.stage.props, &skels, Some(&sample_actor), t);
        if let Some(ref bake) = self.baked_physics {
            crate::scene_physics::apply_physics_bake_to_props(bake, &self.spec, t, &mut resolved);
        }
        resolved
    }

    /// Evaluates an actor's smoothly crossfaded pose plus BVH/clip retargeting, ControlRig keyframes,
    /// overlays, semantic targets, VO talk, and manual F-Curve IK.
    fn eval_actor_pose_at(
        &self,
        actor: &ActorSpec,
        prop_map: &HashMap<String, &PropSpec>,
        t: f32,
        auto_vo: Option<(f32, Viseme)>,
    ) -> (crate::motion::ActorTimelineState, crate::skeleton::SkeletonPose) {
        let props = self.resolve_prop_transforms_at(t);
        let (tl, pose, _, _) = self.eval_actor_pose_inner(actor, prop_map, Some(&props), true, t, auto_vo);
        (tl, pose)
    }

    fn eval_actor_pose_inner(
        &self,
        actor: &ActorSpec,
        prop_map: &HashMap<String, &PropSpec>,
        resolved_props: Option<&HashMap<String, (Vec3, Quat, f32)>>,
        apply_semantics: bool,
        t: f32,
        auto_vo: Option<(f32, Viseme)>,
    ) -> (crate::motion::ActorTimelineState, crate::skeleton::SkeletonPose, bool, bool) {
        let a_props = self.actor_props(actor);
        let mut tl = evaluate_actor_timeline(actor, &self.spec.timeline, prop_map, t);
        if let Some(rel_mk) = actor.marker_track_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(track) = self.marker_tracks_cache.get(rel_mk) {
                let mut pose = track.sample_pose(t, tl.pos, tl.yaw_deg.to_radians(), a_props, actor.scale);
                tl.yaw_deg = pose.root_yaw_rad.to_degrees();
                tl.pos = pose.root_pos;
                Self::apply_vo_talk_overlay(&tl, &mut pose, a_props, actor.scale, t, auto_vo, true, false, false);
                apply_manual_poses(&mut pose, &actor.manual_poses, a_props, actor.scale, t);
                return (tl, pose, true, false);
            }
        }
        let cm_compiled = self.actor_channel_motion(actor);
        if let Some(compiled) = cm_compiled {
            if !compiled.is_overlay() {
                let reg = crate::control_channels::ControlChannels::load_embedded();
                let (rig_pose, (_, cm_hp, cm_hl, cm_hr)) = compiled.sample_with_meta(reg, t);
                let mut pose = crate::control_rig::solve_control_rig_pose(
                    rig_pose,
                    tl.pos,
                    tl.yaw_deg.to_radians(),
                    a_props,
                    actor.scale,
                );
                crate::custom_bone_channels::apply_bone_channel_euler_deltas(
                    &mut pose,
                    &compiled.sample_custom_bone_values(t),
                );
                if tl.hand_pose.is_none() { tl.hand_pose = cm_hp; }
                if tl.hand_l_pose.is_none() { tl.hand_l_pose = cm_hl; }
                if tl.hand_r_pose.is_none() { tl.hand_r_pose = cm_hr; }
                tl.yaw_deg = pose.root_yaw_rad.to_degrees();
                tl.pos = pose.root_pos;
                let mut head_locked = compiled.doc.tracks.iter().any(|tr| tr.ch.starts_with("head"));
                if apply_semantics {
                    head_locked |= apply_beat_semantic_targets(
                        &mut pose, &tl, &actor.id, &self.spec.actors, &self.spec.timeline,
                        prop_map, resolved_props, a_props, actor.scale, t,
                    );
                }
                Self::apply_vo_talk_overlay(&tl, &mut pose, a_props, actor.scale, t, auto_vo, true, false, head_locked);
                apply_manual_poses(&mut pose, &actor.manual_poses, a_props, actor.scale, t);
                return (tl, pose, true, head_locked);
            }
        }
        let cr_is_overlay = actor
            .control_rig_layer_mode
            .as_deref()
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("overlay"));
        if !actor.control_rig_keys.is_empty() && !cr_is_overlay {
            let mut pose = crate::control_rig::evaluate_control_rig_pose(
                &actor.control_rig_keys,
                t,
                tl.pos,
                tl.yaw_deg.to_radians(),
                a_props,
                actor.scale,
            );
            let (_, ck_hp, ck_hl, ck_hr) = sample_control_rig_meta(&actor.control_rig_keys, t);
            if tl.hand_pose.is_none() { tl.hand_pose = ck_hp; }
            if tl.hand_l_pose.is_none() { tl.hand_l_pose = ck_hl; }
            if tl.hand_r_pose.is_none() { tl.hand_r_pose = ck_hr; }
            tl.yaw_deg = pose.root_yaw_rad.to_degrees();
            tl.pos = pose.root_pos;
            let mut head_locked = false;
            if apply_semantics {
                head_locked |= apply_beat_semantic_targets(
                    &mut pose, &tl, &actor.id, &self.spec.actors, &self.spec.timeline,
                    prop_map, resolved_props, a_props, actor.scale, t,
                );
            }
            Self::apply_vo_talk_overlay(&tl, &mut pose, a_props, actor.scale, t, auto_vo, true, false, head_locked);
            apply_manual_poses(&mut pose, &actor.manual_poses, a_props, actor.scale, t);
            return (tl, pose, true, head_locked);
        }
        let mut pose = self.eval_raw_pose(&tl, a_props, actor.scale, t);

        // Smooth 0.45s full-body pose crossfade across both procedural & BVH beats so actions flow organically
        const BEAT_BLEND_SEC: f32 = 0.45;
        if tl.local_t < BEAT_BLEND_SEC && t > 0.02 {
            let prev_t = (t - tl.local_t - 0.002).max(0.0);
            let prev_tl = evaluate_actor_timeline(actor, &self.spec.timeline, prop_map, prev_t);
            if prev_tl.base_action != tl.base_action
                || prev_tl.upper_action != tl.upper_action
                || prev_tl.bvh_path != tl.bvh_path
                || prev_tl.motion_clip != tl.motion_clip
            {
                let mut prev_anchor_tl = prev_tl;
                prev_anchor_tl.pos = tl.pos;
                prev_anchor_tl.yaw_deg = tl.yaw_deg;
                let prev_pose = self.eval_raw_pose(&prev_anchor_tl, a_props, actor.scale, prev_t);
                let w = crate::motion::eval_ease(
                    Some("in_out_cubic"),
                    (tl.local_t / BEAT_BLEND_SEC).clamp(0.0, 1.0),
                );
                pose = prev_pose.blend_full(&pose, w);
            }
        }

        let mut arms_locked = tl.upper_action.is_some();
        let mut head_locked = false;
        if cr_is_overlay && !actor.control_rig_keys.is_empty() {
            let reg = crate::control_channels::ControlChannels::load_embedded();
            let (al, hl) = crate::universal_motion::apply_control_rig_keys_overlay(
                &mut pose,
                &actor.control_rig_keys,
                reg,
                &mut tl,
                a_props,
                actor.scale,
                t,
            );
            arms_locked |= al;
            head_locked |= hl;
        }

        if let Some(compiled) = cm_compiled {
            if compiled.is_overlay() {
                let reg = crate::control_channels::ControlChannels::load_embedded();
                let (al, hl) = apply_channel_motion_overlay(&mut pose, compiled, reg, &mut tl, a_props, actor.scale, t);
                arms_locked |= al;
                head_locked |= hl;
            }
        }
        // Beat-level `intent` overlays run in beat-local `(tl.local_t - start_sec)` AFTER actor-level
        // overlays and crossfade, and BEFORE beat semantic targets (`focusTarget` / `reachProp`).
        if let Some(bi) = tl.beat_idx {
            if let Some(intents) = self.beat_intents_cache.get(&bi) {
                let reg = crate::control_channels::ControlChannels::load_embedded();
                for (start_sec, compiled) in intents {
                    let intent_t = tl.local_t - *start_sec;
                    if intent_t >= -1e-4 {
                        let (al, hl) = apply_channel_motion_overlay(
                            &mut pose,
                            compiled,
                            reg,
                            &mut tl,
                            a_props,
                            actor.scale,
                            intent_t.max(0.0),
                        );
                        arms_locked |= al;
                        head_locked |= hl;
                    }
                }
            }
        }
        if apply_semantics {
            head_locked |= apply_beat_semantic_targets(
                &mut pose,
                &tl,
                &actor.id,
                &self.spec.actors,
                &self.spec.timeline,
                prop_map,
                resolved_props,
                a_props,
                actor.scale,
                t,
            );
        }
        if !actor.animation_tracks.is_empty() {
            let (anim_pose, _) = self.eval_actor_animation_state(
                actor,
                &pose,
                tl.pos,
                tl.yaw_deg.to_radians(),
                a_props,
                t,
            );
            pose = anim_pose;
        }
        Self::apply_vo_talk_overlay(&tl, &mut pose, a_props, actor.scale, t, auto_vo, arms_locked, arms_locked, head_locked);
        apply_manual_poses(&mut pose, &actor.manual_poses, a_props, actor.scale, t);
        (tl, pose, arms_locked, head_locked)
    }

    fn resolve_track_clip(&self, item: &crate::schema::AnimationTrackItemSpec) -> Option<MotionClipDef> {
        if let Some(ref ic) = item.inline_clip {
            return Some(ic.clone());
        }
        item.clip_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|rel| self.motion_clips_cache.get(rel).cloned())
    }

    /// Evaluates declarative `actor.animation_tracks` deterministically via `AnimationState`.
    pub fn eval_actor_animation_state(
        &self,
        actor: &ActorSpec,
        base_pose: &crate::skeleton::SkeletonPose,
        anchor_pos: Vec3,
        base_yaw_rad: f32,
        a_props: RigProportions,
        t: f32,
    ) -> (crate::skeleton::SkeletonPose, EvaluatedClipExtras) {
        if actor.animation_tracks.is_empty() {
            return (base_pose.clone(), EvaluatedClipExtras::default());
        }
        let mut by_track: std::collections::BTreeMap<usize, Vec<&crate::schema::AnimationTrackItemSpec>> =
            std::collections::BTreeMap::new();
        for item in &actor.animation_tracks {
            by_track.entry(item.track).or_default().push(item);
        }
        let mut st = AnimationState::new();
        for (track_idx, mut list) in by_track {
            list.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec));
            let active_list: Vec<_> = list
                .into_iter()
                .filter(|item| item.start_sec <= t + 1e-5 && item.end_sec.map_or(true, |e| t <= e + item.mix_duration.max(0.05)))
                .collect();
            let Some(cur_item) = active_list.last().copied() else {
                continue;
            };
            let Some(cur_clip) = self.resolve_track_clip(cur_item) else {
                continue;
            };
            let cur_opts = TrackPlayOptions {
                looped: cur_item.looped,
                mix_duration: cur_item.mix_duration.max(0.0),
                alpha: cur_item.alpha.clamp(0.0, 1.0),
                time_scale: cur_item.time_scale.max(0.0),
                additive: cur_item.additive,
                hold_last: cur_item.hold_last,
            };
            if active_list.len() >= 2 && cur_item.mix_duration > 1e-5 {
                let prev_item = active_list[active_list.len() - 2];
                if let Some(prev_clip) = self.resolve_track_clip(prev_item) {
                    let _ = st.set_animation(
                        track_idx,
                        prev_clip,
                        TrackPlayOptions {
                            looped: prev_item.looped,
                            mix_duration: 0.0,
                            alpha: prev_item.alpha.clamp(0.0, 1.0),
                            time_scale: prev_item.time_scale.max(0.0),
                            additive: prev_item.additive,
                            hold_last: prev_item.hold_last,
                        },
                    );
                    let _ = st.scrub((cur_item.start_sec - prev_item.start_sec).max(0.0));
                }
            }
            if st.set_animation(track_idx, cur_clip, cur_opts).is_ok() {
                let local_t = (t - cur_item.start_sec).max(0.0);
                let _ = st.update(local_t);
            }
        }
        st.apply_pose_and_slots(base_pose, anchor_pos, base_yaw_rad, a_props, actor.scale)
    }

    /// Renders a single frame at `t_sec` into a tightly packed `width * height * 4` RGBA8 buffer.
    pub fn render_frame_rgba(
        &mut self,
        renderer: &mut RigRenderer,
        t_sec: f32,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        self.render_frame_rgba_with_visemes(renderer, t_sec, width, height, None)
    }

    /// Renders a single frame with optional per-actor VO lipsync overrides `(mouth_open, viseme)`.
    pub fn render_frame_rgba_with_visemes(
        &mut self,
        renderer: &mut RigRenderer,
        t_sec: f32,
        width: u32,
        height: u32,
        vo_mouth: Option<(f32, Viseme)>,
    ) -> Result<Vec<u8>, String> {
        self.render_frame_rgba_with_hook(renderer, t_sec, width, height, vo_mouth, |_, _, _, _| {})
    }

    /// Renders a single frame with an optional per-actor extra `DrawItem` hook (Opsi A spike hook).
    pub fn render_frame_rgba_with_hook<F>(
        &mut self,
        renderer: &mut RigRenderer,
        t_sec: f32,
        width: u32,
        height: u32,
        vo_mouth: Option<(f32, Viseme)>,
        extra_draw_hook: F,
    ) -> Result<Vec<u8>, String>
    where
        F: FnMut(&ActorSpec, &WorldSkeleton, &mut RigRenderer, &mut Vec<DrawItem>),
    {
        self.render_frame_rgba_inner(
            renderer,
            t_sec,
            width,
            height,
            vo_mouth,
            None,
            None,
            true,
            extra_draw_hook,
        )
    }

    /// Renders a single frame from an explicit `Camera3D` (e.g. locked orthographic turnaround baking),
    /// optionally overriding clear color (`[0,0,0,0]` for alpha sprites) and hiding sky/floor cards.
    pub fn render_frame_rgba_with_camera(
        &mut self,
        renderer: &mut RigRenderer,
        t_sec: f32,
        width: u32,
        height: u32,
        camera: Camera3D,
        clear_color_override: Option<[f32; 4]>,
        include_backdrop: bool,
    ) -> Result<Vec<u8>, String> {
        self.render_frame_rgba_inner(
            renderer,
            t_sec,
            width,
            height,
            None,
            Some(camera),
            clear_color_override,
            include_backdrop,
            |_, _, _, _| {},
        )
    }

    /// Estimates the world AABB covering all solved actors at `t_sec` (or fallback prop stage volume).
    pub fn estimate_subject_aabb_at(&self, t_sec: f32) -> WorldAabb {
        let t = t_sec.max(0.0);
        let prop_map: HashMap<String, &PropSpec> = self
            .spec
            .stage
            .props
            .iter()
            .map(|p| (p.id.clone(), p))
            .collect();
        let mut aabb = WorldAabb::empty();
        for actor in &self.spec.actors {
            let props = RigProportions::for_preset(&actor.preset, actor.proportions.as_deref());
            let (_, pose, _, _) = self.eval_actor_pose_inner(actor, &prop_map, None, false, t, None);
            let skel = WorldSkeleton::solve(&pose, props, actor.scale);
            accumulate_skeleton_aabb(&skel, actor.scale, None, &mut aabb);
        }
        if aabb.is_valid() {
            // Pad head height & limb width slightly for hair/sleeves/silhouettes.
            aabb.include_point(aabb.min - Vec3::new(0.18, 0.04, 0.18));
            aabb.include_point(aabb.max + Vec3::new(0.18, 0.20, 0.18));
            aabb
        } else {
            WorldAabb::from_min_max(Vec3::new(-0.55, 0.0, -0.55), Vec3::new(0.55, 1.75, 0.55))
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_frame_rgba_inner<F>(
        &mut self,
        renderer: &mut RigRenderer,
        t_sec: f32,
        width: u32,
        height: u32,
        vo_mouth: Option<(f32, Viseme)>,
        camera_override: Option<Camera3D>,
        clear_color_override: Option<[f32; 4]>,
        include_backdrop: bool,
        mut extra_draw_hook: F,
    ) -> Result<Vec<u8>, String>
    where
        F: FnMut(&ActorSpec, &WorldSkeleton, &mut RigRenderer, &mut Vec<DrawItem>),
    {
        if renderer.render_profile() == crate::renderer::RenderProfile::NprV3 {
            renderer.set_npr_v3_settings(self.spec.npr_v3_settings);
        }
        ensure_shared_meshes(renderer);
        let t = t_sec.max(0.0);
        // Optional Japanese anime "on-2s" stepped actor timing + per-beat stepOffset & noise F-modifier
        let active_beat = self
            .spec
            .timeline
            .iter()
            .find(|b| t >= b.t[0] && t <= b.t[1]);
        let step_off = active_beat.and_then(|b| b.step_offset).unwrap_or(0.0);
        let noise_str = active_beat
            .and_then(|b| b.noise_strength)
            .map(|s| s.clamp(0.0, 0.25))
            .unwrap_or(0.0);
        let base_stepped = match self.spec.anime_stepped_fps {
            Some(sfps) if sfps >= 4 && sfps < self.spec.fps => {
                crate::fcurve::eval_stepped_time(t, sfps as f32, step_off)
            }
            _ => t,
        };
        let t_pose = (base_stepped
            + crate::fcurve::eval_noise_fmodifier(t, 0.35, noise_str, 0.0, 3))
        .max(0.0);
        let fps = self.spec.fps.max(12) as f32;

        let prop_map: HashMap<String, &PropSpec> = self
            .spec
            .stage
            .props
            .iter()
            .map(|p| (p.id.clone(), p))
            .collect();

        // 1a. Evaluate base poses (with unified resolved props) & collect actor root positions
        let resolved_props_at_t = self.resolve_prop_transforms_at(t);
        let mut actor_positions: HashMap<String, Vec3> = HashMap::new();
        let mut base_evals: Vec<(
            &ActorSpec,
            crate::motion::ActorTimelineState,
            crate::skeleton::SkeletonPose,
            Option<(f32, Viseme)>,
            bool,
        )> = Vec::with_capacity(self.spec.actors.len());

        for actor in &self.spec.actors {
            let auto_vo = vo_mouth.or_else(|| self.vo_lipsync.as_ref().map(|tr| tr.sample(t_pose)));
            let (tl, pose, _, head_locked) = self.eval_actor_pose_inner(
                actor,
                &prop_map,
                Some(&resolved_props_at_t),
                true,
                t_pose,
                auto_vo,
            );
            actor_positions.insert(actor.id.clone(), pose.root_pos);
            base_evals.push((actor, tl, pose, auto_vo, head_locked));
        }

        // 1b. Evaluate active camera using the SAME unified prop transforms (zero divergence with renderer!)
        let pre_prop_pos_map: HashMap<String, Vec3> = resolved_props_at_t
            .iter()
            .map(|(k, &(p, _, _))| (k.clone(), p))
            .collect();
        let pre_camera = evaluate_camera_with_overrides(
            &self.spec.camera,
            &actor_positions,
            Some(&pre_prop_pos_map),
            Some(&self.union_fit_cameras),
            t,
        );
        let env = resolve_stage_environment(&self.spec.stage);

        let mut solved_actors: Vec<(
            &ActorSpec,
            crate::motion::ActorTimelineState,
            WorldSkeleton,
            Vec3,
            Vec3,
            Vec<Vec3>,
            Vec<Vec3>,
            FaceState,
            u64,
        )> = Vec::with_capacity(base_evals.len());

        for (actor, mut tl, mut pose, auto_vo, head_locked) in base_evals {
            let a_props = self.actor_props(actor);
            let look_cam = tl.focus_target.is_none()
                && !head_locked
                && ((!actor.control_rig_keys.is_empty()
                    && sample_control_rig_meta(&actor.control_rig_keys, t_pose).0)
                    || self.actor_channel_motion(actor).is_some_and(|cm| cm.sample_events_at(t_pose).0));
            if look_cam {
                let pre_skel = WorldSkeleton::solve(&pose, a_props, actor.scale);
                let head_pos = pre_skel.bone_pos(BoneId::Head);
                let to_cam = pre_camera.eye - head_pos;
                let horiz = (to_cam.x * to_cam.x + to_cam.z * to_cam.z).sqrt().max(1e-4);
                let cam_yaw = to_cam.x.atan2(to_cam.z);
                let rel_yaw = (cam_yaw - pose.root_yaw_rad + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                let neck_yaw = rel_yaw.clamp(-1.22, 1.22);
                let pitch = (-to_cam.y.atan2(horiz)).clamp(-0.52, 0.52);
                pose.set_euler(BoneId::Neck, pitch * 0.35, neck_yaw * 0.38, 0.0);
                pose.set_euler(BoneId::Head, pitch * 0.65, neck_yaw * 0.62, 0.0);
                let rem_yaw = (rel_yaw - neck_yaw * 0.85).clamp(-0.45, 0.45);
                tl.look_at = [
                    (rem_yaw / 0.45).clamp(-1.0, 1.0),
                    (-pitch / 0.52).clamp(-1.0, 1.0),
                ];
            }

            // Chained stateless angular pendulum follow-through (preserving Hand IK & focusTarget locks!)
            let mut spring_cfgs = AngularSpringConfig::from_specs(&actor.spring_bones);
            spring_cfgs.retain(|cfg| {
                !((pose.hand_ik_l.is_some() && cfg.bone == BoneId::ForeArmL)
                    || (pose.hand_ik_r.is_some() && cfg.bone == BoneId::ForeArmR)
                    || ((head_locked || tl.focus_target.is_some() || look_cam) && cfg.bone == BoneId::Head))
            });
            apply_angular_springs(
                &mut pose,
                t_pose,
                fps,
                a_props,
                actor.scale,
                &spring_cfgs,
                |tau| self.eval_actor_pose_inner(actor, &prop_map, None, false, tau, None).1,
            );
            let mut skel = WorldSkeleton::solve(&pose, a_props, actor.scale);
            crate::scene_physics::apply_actor_constraints_to_skeleton(&mut skel, &actor.constraints);

            // Stateless deterministic spring-bone bounce for hair & bowtie (params from character data)
            let style_ref = self.actor_styles.get(&actor.id);
            let hair_params = style_ref
                .map(|s| s.hair_spring)
                .unwrap_or(SpringParams::DEFAULT_SECONDARY);
            let hair_offset = evaluate_stateless_spring(t_pose, fps, hair_params, 10, |tau| {
                let (_, p_tau, _, _) = self.eval_actor_pose_inner(actor, &prop_map, None, false, tau, None);
                let w_tau = WorldSkeleton::solve(&p_tau, a_props, actor.scale);
                w_tau.bone_pos(BoneId::Head)
            });
            let bowtie_offset = evaluate_stateless_spring(t_pose, fps, SpringParams::BOWTIE, 8, |tau| {
                let (_, p_tau, _, _) = self.eval_actor_pose_inner(actor, &prop_map, None, false, tau, None);
                let w_tau = WorldSkeleton::solve(&p_tau, a_props, actor.scale);
                w_tau.bone_pos(BoneId::Neck)
            });

            // Stateless deterministic Verlet cloth chains (scarf & cape) driven by `style.cloth`
            let (scarf_nodes, cape_nodes) = if style_ref.is_some_and(|s| s.cloth.is_some()) {
                let scarf = evaluate_verlet_chain(
                    t_pose,
                    fps,
                    VerletChainParams::hero_scarf(actor.scale),
                    |tau| {
                        let (_, p_tau, _, _) = self.eval_actor_pose_inner(actor, &prop_map, None, false, tau, None);
                        let w_tau = WorldSkeleton::solve(&p_tau, a_props, actor.scale);
                        let neck_p = w_tau.bone_pos(BoneId::Neck);
                        let chest_r = w_tau.bone_rot(BoneId::SpineUpper);
                        let back = -(chest_r * Vec3::Z).normalize_or_zero();
                        let right = (chest_r * Vec3::X).normalize_or_zero();
                        (neck_p + back * (0.09 * actor.scale), back, right)
                    },
                );
                let cape = evaluate_verlet_chain(
                    t_pose,
                    fps,
                    VerletChainParams::hero_cape(actor.scale),
                    |tau| {
                        let (_, p_tau, _, _) = self.eval_actor_pose_inner(actor, &prop_map, None, false, tau, None);
                        let w_tau = WorldSkeleton::solve(&p_tau, a_props, actor.scale);
                        let neck_p = w_tau.bone_pos(BoneId::Neck);
                        let chest_r = w_tau.bone_rot(BoneId::SpineUpper);
                        let back = -(chest_r * Vec3::Z).normalize_or_zero();
                        let right = (chest_r * Vec3::X).normalize_or_zero();
                        (
                            neck_p + back * (0.11 * actor.scale) + Vec3::new(0.0, -0.04 * actor.scale, 0.0),
                            back,
                            right,
                        )
                    },
                );
                (scarf, cape)
            } else {
                (Vec::new(), Vec::new())
            };

            // Face atlas lookup/rasterize (cached in GPU texture map)
            let style = match self.actor_styles.get(&actor.id) {
                Some(st) => st.clone(),
                None => resolve_character_style(&actor.preset, actor.style_override.as_ref())?,
            };

            let (mouth_open, viseme) = if let Some((mo, v)) = auto_vo {
                (mo, v)
            } else if tl.speaking {
                let osc = ((t_pose * 14.0).sin() * 0.5 + 0.5) * 0.72;
                let v = if osc > 0.52 {
                    Viseme::A
                } else if osc > 0.30 {
                    Viseme::O
                } else if osc > 0.14 {
                    Viseme::E
                } else {
                    Viseme::M
                };
                (osc, v)
            } else {
                (0.0, Viseme::Rest)
            };

            let face_state = FaceState {
                expr: tl.expr.clone(),
                blink: organic_blink_at(&actor.id, t_pose),
                look: tl.look_at,
                mouth_open,
                viseme,
                glasses: style.glasses,
                ink_rgb: [
                    (style.outline[0] * 255.0) as u8,
                    (style.outline[1] * 255.0) as u8,
                    (style.outline[2] * 255.0) as u8,
                ],
            };
            let face_key = face_state.cache_key();
            if !renderer.has_texture(face_key) {
                let rgba = rasterize_face_rgba(&face_state);
                renderer.upload_rgba_texture(face_key, FACE_TEX_SIZE, FACE_TEX_SIZE, &rgba);
            }

            solved_actors.push((
                actor,
                tl,
                skel,
                hair_offset,
                bowtie_offset,
                scarf_nodes,
                cape_nodes,
                face_state,
                face_key,
            ));
        }

        // 2. Compute SINGLE final resolved prop transforms shared verbatim by Camera3D and Stage Renderer
        let actor_skel_map: HashMap<String, WorldSkeleton> = solved_actors
            .iter()
            .map(|(a, _, sk, ..)| (a.id.clone(), sk.clone()))
            .collect();
        let sample_actor_hist = |aid: &str, tau: f32| -> Option<WorldSkeleton> {
            self.spec.actors.iter().find(|a| a.id == aid).map(|a| {
                let a_props = self.actor_props(a);
                let (_, p, _, _) = self.eval_actor_pose_inner(a, &prop_map, None, false, tau, None);
                WorldSkeleton::solve(&p, a_props, a.scale)
            })
        };
        let mut prop_overrides = resolve_scene_props_with_history(
            &self.spec.stage.props,
            &actor_skel_map,
            Some(&sample_actor_hist),
            t,
        );
        if let Some(ref bake) = self.baked_physics {
            crate::scene_physics::apply_physics_bake_to_props(
                bake,
                &self.spec,
                t,
                &mut prop_overrides,
            );
        }
        let final_prop_pos_map: HashMap<String, Vec3> = prop_overrides
            .iter()
            .map(|(k, &(p, _, _))| (k.clone(), p))
            .collect();
        let camera = camera_override.unwrap_or_else(|| {
            evaluate_camera_with_overrides(
                &self.spec.camera,
                &actor_positions,
                Some(&final_prop_pos_map),
                Some(&self.union_fit_cameras),
                t,
            )
        });
        let mut items: Vec<DrawItem> = Vec::with_capacity(96);
        if include_backdrop {
            build_stage_draw_items_at(
                &self.spec.stage,
                &self.spec.mode,
                &env,
                &camera,
                self.project_root.as_deref(),
                Some(&prop_overrides),
                renderer,
                &mut items,
            )?;
        } else {
            build_stage_props_only(
                &self.spec.stage,
                self.project_root.as_deref(),
                Some(&prop_overrides),
                renderer,
                &mut items,
            )?;
        }

        // 3. Emit 2.5D SpriteClip OR .glb/.vrm MToon Anime model OR 3D toon character meshes + attachments
        for (actor, tl, skel, hair_off, bt_off, scarf_nodes, cape_nodes, face_state, face_key) in &solved_actors {
            if !actor.sprite_clips.is_empty() {
                let action_key = tl.base_action.trim().to_ascii_lowercase();
                let clip_rel = actor
                    .sprite_clips
                    .get(&action_key)
                    .or_else(|| actor.sprite_clips.get("idle"))
                    .or_else(|| actor.sprite_clips.values().next());
                if let Some(rel) = clip_rel {
                    if let Some(loaded) = self.sprite_clips_cache.get(rel) {
                        emit_sprite_clip_actor(
                            loaded,
                            tl.pos,
                            tl.yaw_deg,
                            actor.scale,
                            tl.local_t,
                            &camera,
                            renderer,
                            &mut items,
                        );
                        continue;
                    }
                }
            }
            let hands_dist = skel.bone_pos(BoneId::HandL).distance(skel.bone_pos(BoneId::HandR));
            let (hand_l, hand_r) = resolve_hand_poses(
                tl.upper_action.as_deref(),
                tl.hand_pose.as_deref(),
                tl.hand_l_pose.as_deref(),
                tl.hand_r_pose.as_deref(),
                hands_dist,
                actor.scale,
            );
            if let Some(rel_model) = actor.model_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let model_key = if actor.variant.is_some() {
                    format!("{}::actor::{}", rel_model, actor.id)
                } else {
                    rel_model.to_string()
                };
                if let Some(loaded_model) = self.gltf_models_cache.get(&model_key).or_else(|| self.gltf_models_cache.get(rel_model)) {
                    let profile = actor
                        .model_profile
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .and_then(|p| self.model_profiles_cache.get(p));
                    let vel_dt = 0.04f32;
                    let prev_t = (t - vel_dt).max(0.0);
                    let (prev_tl, prev_pose) = self.eval_actor_pose_at(actor, &prop_map, prev_t, None);
                    let prev_skel = WorldSkeleton::solve(&prev_pose, self.actor_props(actor), actor.scale);
                    let dt_eff = t.min(vel_dt).max(1e-3);
                    // Measure true 3D head/body velocity (horizontal walk + vertical jump/hop bounce!)
                    // so VRM SpringBone hair & cables fly up on descent and lag down on takeoff under gravity!
                    let actor_world_vel = if t > 1e-4 {
                        let root_v = (tl.pos - prev_tl.pos) / dt_eff;
                        let head_local_v = (skel.bone_pos(BoneId::Head) - prev_skel.bone_pos(BoneId::Head)) / dt_eff;
                        Vec3::new(
                            root_v.x + head_local_v.x * 0.55,
                            head_local_v.y,
                            root_v.z + head_local_v.z * 0.55,
                        )
                    } else {
                        Vec3::ZERO
                    };
                    let retarget_clip_override = self
                        .spec
                        .timeline
                        .iter()
                        .find(|b| b.actor == actor.id && t >= b.t[0] && t <= b.t[1])
                        .and_then(|b| b.retarget_clip_path.as_deref())
                        .or(actor.retarget_clip_path.as_deref())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .and_then(|rel_rc| self.retargeted_clips_cache.get(&format!("{}::{}", actor.id, rel_rc)));
                    let smoother = self
                        .gltf_smoother_cache
                        .entry(actor.id.clone())
                        .or_default();
                    let vrm_joints = emit_gltf_actor_with_profile_and_clip(
                        &actor.id,
                        loaded_model,
                        profile,
                        retarget_clip_override,
                        skel,
                        tl.pos,
                        actor_world_vel,
                        tl.yaw_deg,
                        actor.scale,
                        tl.local_t,
                        t,
                        &tl.base_action,
                        actor.model_animation.as_deref(),
                        face_state,
                        hand_l,
                        hand_r,
                        Some(smoother),
                        renderer,
                        &mut items,
                    );
                    append_actor_attachments(
                        actor,
                        skel,
                        &camera,
                        self.project_root.as_deref(),
                        renderer,
                        &mut items,
                    );
                    if let Some(rel_ps) = actor.part_set.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        let ps_key = format!("{}::{}", rel_ps, actor.id);
                        if let Some(ps) = self.part_sets_cache.get(&ps_key) {
                            ps.emit_draw_items_on_joints(&vrm_joints, actor.scale, renderer, &mut items);
                        }
                    }
                    if actor.inline_part_set.is_some() {
                        if let Some(ps) = self.part_sets_cache.get(&format!("inline:{}", actor.id)) {
                            ps.emit_draw_items_on_joints(&vrm_joints, actor.scale, renderer, &mut items);
                        }
                    }
                    extra_draw_hook(actor, skel, renderer, &mut items);
                    continue;
                }
            }
            let actor_beat = self
                .spec
                .timeline
                .iter()
                .find(|b| b.actor == actor.id && t >= b.t[0] && t <= b.t[1]);
            let active_skin_preset = actor_beat
                .and_then(|b| b.skin_preset.as_deref())
                .or(actor.skin_preset.as_deref());
            let active_palette_swap = actor_beat
                .and_then(|b| b.palette_swap.as_ref())
                .or(actor.palette_swap.as_ref());

            if let Some(rel_cutout) = actor.cutout_rig.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(loaded_cutout) = self.cutout_rigs_cache.get(rel_cutout) {
                    let clip_extras = if actor.animation_tracks.is_empty() {
                        None
                    } else {
                        let (_, ex) = self.eval_actor_animation_state(
                            actor,
                            &crate::skeleton::SkeletonPose::default(),
                            tl.pos,
                            tl.yaw_deg.to_radians(),
                            self.actor_props(actor),
                            t,
                        );
                        Some(ex)
                    };
                    append_cutout_actor_draw_items_full(
                        &actor.id,
                        loaded_cutout,
                        skel,
                        &camera,
                        active_skin_preset,
                        active_palette_swap,
                        actor_beat.map(|beat| &beat.part_pivots),
                        clip_extras.as_ref(),
                        renderer,
                        &mut items,
                    );
                    append_actor_attachments(
                        actor,
                        skel,
                        &camera,
                        self.project_root.as_deref(),
                        renderer,
                        &mut items,
                    );
                    continue;
                }
            }
            let active_bp = actor
                .blueprint_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|rel| self.blueprints_cache.get(rel))
                .or_else(|| {
                    actor
                        .inline_blueprint
                        .as_ref()
                        .and_then(|_| self.blueprints_cache.get(&format!("inline:{}", actor.id)))
                });
            let suppress_mannequin_by_bp = active_bp.is_some_and(|bp| bp.has_unified_base());
            if let Some(bp) = active_bp {
                bp.emit_draw_items_with_skin(
                    &actor.id,
                    skel,
                    t,
                    self.actor_styles.get(&actor.id),
                    active_skin_preset,
                    active_palette_swap,
                    renderer,
                    &mut items,
                );
            }
            if !actor.hide_mannequin_body && !suppress_mannequin_by_bp {
                if let (Some(unified), Some(style)) = (self.unified_rigs_cache.get(&actor.id), self.actor_styles.get(&actor.id)) {
                    unified.emit_draw_items(&actor.id, skel, style, [false; 4], renderer, &mut items);
                } else if let Some(style) = self.actor_styles.get(&actor.id) {
                    build_character_draw_items_with_hands(
                        skel,
                        style,
                        *hair_off,
                        *bt_off,
                        *face_key,
                        hand_l,
                        hand_r,
                        &mut items,
                    );
                    if style.cloth.is_some() {
                        build_verlet_cloth_draw_items(skel, style, scarf_nodes, cape_nodes, &mut items);
                    }
                }
            }
            append_actor_attachments(
                actor,
                skel,
                &camera,
                self.project_root.as_deref(),
                renderer,
                &mut items,
            );
            if let Some(rel_ps) = actor.part_set.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let ps_key = format!("{}::{}", rel_ps, actor.id);
                if let Some(ps) = self.part_sets_cache.get(&ps_key) {
                    ps.emit_draw_items_with_springs(skel, *hair_off, *bt_off, renderer, &mut items);
                }
            }
            if actor.inline_part_set.is_some() {
                if let Some(ps) = self.part_sets_cache.get(&format!("inline:{}", actor.id)) {
                    ps.emit_draw_items_with_springs(skel, *hair_off, *bt_off, renderer, &mut items);
                }
            }
            extra_draw_hook(actor, skel, renderer, &mut items);
        }

        if !self.baked_cloth_meshes.is_empty() {
            crate::scene_physics::emit_baked_cloth_draw_items(
                &self.baked_cloth_meshes,
                t,
                renderer,
                &mut items,
            );
        }

        if !self.spec.emitters.is_empty() {
            for (e_idx, em) in self.spec.emitters.iter().enumerate() {
                if t < em.t[0] || t > em.t[1] {
                    continue;
                }
                let preset = crate::particle_3d::load_emitter_preset(&em.emitter)?;
                let origin = match &em.at {
                    crate::schema::ParticleEmitterAtSpec::World { pos } => Vec3::from_array(*pos),
                    crate::schema::ParticleEmitterAtSpec::ActorBone {
                        actor: actor_id,
                        bone,
                        offset,
                    } => {
                        let actor = self
                            .spec
                            .actors
                            .iter()
                            .find(|a| a.id == *actor_id)
                            .ok_or_else(|| {
                                format!("[PERIKSA] emitter '{}' references unknown actor '{}'", em.emitter, actor_id)
                            })?;
                        let b_id = BoneId::from_name(bone).ok_or_else(|| {
                            format!("[PERIKSA] emitter '{}' references unknown bone '{}'", em.emitter, bone)
                        })?;
                        let prop_map: HashMap<String, &PropSpec> = self
                            .spec
                            .stage
                            .props
                            .iter()
                            .map(|p| (p.id.clone(), p))
                            .collect();
                        let (_, pose) = self.eval_actor_pose_public(actor, &prop_map, t);
                        let props = self.actor_props(actor);
                        let skel = WorldSkeleton::solve(&pose, props, actor.scale);
                        skel.world_pos[b_id.idx()]
                            + skel.world_rot[b_id.idx()] * Vec3::from_array(*offset)
                    }
                };
                let dur = (em.t[1] - em.t[0]).max(0.01);
                let samples = crate::particle_3d::evaluate_emitter_particles(
                    preset,
                    origin,
                    t - em.t[0],
                    dur,
                    em.intensity,
                    em.seed,
                )?;
                if samples.is_empty() {
                    continue;
                }
                let color = samples[0].color;
                let mesh = crate::particle_3d::build_billboard_mesh(&samples, &camera);
                let mesh_key = 0xE317_0000_0000_u64 + e_idx as u64;
                let mut tex_key = 0xE317_5700_0000_u64;
                for &b in preset.sprite_kind.as_bytes() {
                    tex_key = tex_key.wrapping_mul(0x100000001b3) ^ b as u64;
                }
                if !renderer.has_texture(tex_key) {
                    let (tw, th, trgba) =
                        crate::particle_3d::build_particle_sprite_rgba(&preset.sprite_kind);
                    renderer.upload_rgba_texture(tex_key, tw, th, &trgba);
                }
                renderer.upload_mesh(mesh_key, &mesh);
                items.push(DrawItem {
                    mesh_key,
                    model: glam::Mat4::IDENTITY,
                    base_color: color,
                    shadow_color: crate::schema::derive_cel_shadow(color),
                    outline_width: 0.0,
                    rim_strength: 0.0,
                    fog_strength: 0.0,
                    texture_key: Some(tex_key),
                    kind: crate::renderer::DrawKind::MToonNoOutline,
                    ..Default::default()
                });
            }
        }

        let cc = clear_color_override.unwrap_or(env.clear_color);
        renderer.render_frame_rgba(width, height, cc, env.light_dir, &camera, &items)
    }

    /// Evaluates screen-space 2D + 3D world/local coordinates of all key skeleton joints and custom
    /// pointers at time `t_sec` (without GPU rendering), used by both the interactive Mannequin popup
    /// and LLM motion-tracking workflows.
    pub fn evaluate_projected_joints(
        &self,
        t_sec: f32,
        width: u32,
        height: u32,
    ) -> Vec<ProjectedActorRig> {
        let t = t_sec.max(0.0);
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let prop_map: HashMap<String, &PropSpec> = self
            .spec
            .stage
            .props
            .iter()
            .map(|p| (p.id.clone(), p))
            .collect();

        let mut actor_positions: HashMap<String, Vec3> = HashMap::new();
        let mut solved: Vec<(&ActorSpec, WorldSkeleton)> = Vec::with_capacity(self.spec.actors.len());
        for actor in &self.spec.actors {
            let a_props = self.actor_props(actor);
            let (_, pose) = self.eval_actor_pose_at(actor, &prop_map, t, None);
            let mut skel = WorldSkeleton::solve(&pose, a_props, actor.scale);
            crate::scene_physics::apply_actor_constraints_to_skeleton(&mut skel, &actor.constraints);
            actor_positions.insert(actor.id.clone(), pose.root_pos);
            solved.push((actor, skel));
        }

        let resolved_props = self.resolve_prop_transforms_at(t);
        let prop_pos_map: HashMap<String, Vec3> = resolved_props
            .iter()
            .map(|(k, &(p, _, _))| (k.clone(), p))
            .collect();
        let camera = evaluate_camera_with_overrides(
            &self.spec.camera,
            &actor_positions,
            Some(&prop_pos_map),
            Some(&self.union_fit_cameras),
            t,
        );
        solved
            .into_iter()
            .map(|(actor, skel)| project_actor_rig(actor, &skel, &camera, aspect))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control_rig::{ControlRigKeyframe, ControlRigPose};
    use crate::part_spec::{PartSetSpec, PartSpec};

    #[test]
    fn scene_wires_inline_part_set_look_at_camera_and_talk_overlay_on_control_rig() {
        let mut spec = demo_12s_film_spec();
        spec.timeline.truncate(1);
        spec.timeline[0].t = [0.0, 2.0];
        spec.timeline[0].upper = None;
        spec.actors[0].control_rig_keys = vec![ControlRigKeyframe {
            t: 0.0,
            hand_pose: Some("peace".into()),
            pose: ControlRigPose {
                turn_yaw_deg: 90.0,
                look_at_camera: true,
                ..Default::default()
            },
            ..Default::default()
        }];
        spec.actors[0].inline_part_set = Some(PartSetSpec {
            version: 1,
            parts: vec![PartSpec {
                id: "hero_shield".into(),
                bone: "ForeArmL".into(),
                prim: "box".into(),
                size: Some([0.12, 0.22, 0.04]),
                round: Some(0.01),
                profile: None,
                path: None,
                radius_profile: None,
                color: "#d97706".into(),
                at: [0.0, 0.0, 0.08],
                rot_deg: [0.0, 0.0, 0.0],
                rel: None,
                decal: None,
                mirror_bone: None,
                modifiers: Vec::new(),
                spring: None,
            }],
        });

        let mut scene = RigScene::new(spec, None).expect("scene init");
        assert!(scene.part_sets_cache.contains_key("inline:kribo"));

        // Evaluate VO talk overlay on ControlRigKeyframe without dropping handPose
        let prop_map = HashMap::new();
        let (tl_talk, pose_talk) = scene.eval_actor_pose_at(
            &scene.spec.actors[0],
            &prop_map,
            0.4,
            Some((0.65, Viseme::A)),
        );
        let (_tl_silent, pose_silent) = scene.eval_actor_pose_at(
            &scene.spec.actors[0],
            &prop_map,
            0.4,
            None,
        );
        assert_eq!(tl_talk.hand_pose.as_deref(), Some("peace"));
        assert!(
            pose_talk.local_rot[BoneId::ForeArmL.idx()]
                .angle_between(pose_silent.local_rot[BoneId::ForeArmL.idx()])
                > 0.03,
            "VO talk_gesture should still animate upper body during ControlRigKeyframe"
        );

        // Render frame and assert PartSet item emitted AND Head turned back toward camera (+Z) despite +90° body yaw
        let mut renderer = RigRenderer::new().expect("wgpu init");
        let mut head_rot_observed = glam::Quat::IDENTITY;
        let mut saw_part_mesh = false;
        let _rgba = scene
            .render_frame_rgba_with_hook(&mut renderer, 0.4, 160, 120, None, |_a, skel, _r, items| {
                head_rot_observed = skel.bone_rot(BoneId::Head);
                if items.len() > 20 {
                    saw_part_mesh = true;
                }
            })
            .expect("render frame");
        assert!(saw_part_mesh, "expected inline PartSet draw item emitted");
        let head_fwd = head_rot_observed * Vec3::Z;
        assert!(
            head_fwd.z > 0.20,
            "expected lookAtCamera to turn Head back toward camera (+Z) despite 90 deg torso yaw, got {head_fwd:?}"
        );

        // Path traversal in part_set must be rejected cleanly
        let mut bad = demo_12s_film_spec();
        bad.actors[0].part_set = Some("../../secret-parts.json".into());
        assert!(bad.validate().is_err());
    }

    #[test]
    fn scene_drives_declarative_multi_track_animation_tracks_and_renders() {
        let mut spec = demo_12s_film_spec();
        spec.actors.truncate(1);
        spec.timeline.clear();
        spec.actors[0].preset = "aria".into();
        spec.actors[0].animation_tracks = vec![
            crate::schema::AnimationTrackItemSpec {
                track: 0,
                clip_path: Some("embedded:joy_dance".into()),
                inline_clip: None,
                start_sec: 0.0,
                end_sec: None,
                mix_duration: 0.0,
                alpha: 1.0,
                time_scale: 1.0,
                looped: true,
                additive: false,
                hold_last: true,
            },
            crate::schema::AnimationTrackItemSpec {
                track: 1,
                clip_path: None,
                inline_clip: Some(
                    MotionClipDef::from_json_str(
                        &serde_json::json!({
                            "version": 1,
                            "id": "wave_add",
                            "durationSec": 1.0,
                            "keys": [
                                { "t": 0.0, "armR": { "raise": 0.0 } },
                                { "t": 1.0, "armR": { "raise": 0.9 } }
                            ]
                        })
                        .to_string(),
                    )
                    .unwrap(),
                ),
                start_sec: 0.1,
                end_sec: None,
                mix_duration: 0.2,
                alpha: 0.85,
                time_scale: 1.0,
                looped: false,
                additive: true,
                hold_last: true,
            },
        ];

        let mut scene = RigScene::new(spec, None).expect("scene init");
        let prop_map = HashMap::new();
        let (_, pose_a) = scene.eval_actor_pose_at(&scene.spec.actors[0], &prop_map, 0.8, None);
        let (_, pose_b) = scene.eval_actor_pose_at(&scene.spec.actors[0], &prop_map, 0.8, None);
        assert_eq!(pose_a.local_rot, pose_b.local_rot, "scene scrub must be deterministic");

        let mut renderer = RigRenderer::new().expect("wgpu init");
        let rgba = scene.render_frame_rgba(&mut renderer, 0.8, 160, 120).expect("render");
        assert_eq!(rgba.len(), 160 * 120 * 4);
    }
}
