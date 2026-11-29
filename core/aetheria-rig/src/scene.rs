//! High-level `RigScene` orchestrator combining stage, actors, multi-layer motion,
//! stateless deterministic spring physics, cached 2D curved faces, and 3D camera.

use crate::angular_spring::{apply_angular_springs, AngularSpringConfig};
use crate::bvh::BvhClip;
use crate::camera::evaluate_camera;
use crate::character::{
    build_character_draw_items, build_verlet_cloth_draw_items, ensure_shared_meshes,
    resolve_character_style, CharacterStyle,
};
use crate::face_atlas::{rasterize_face_rgba, FaceState, Viseme, FACE_TEX_SIZE};
use crate::lipsync::{load_wav_lipsync_track, LipSyncTrack};
use crate::mannequin::{
    append_actor_attachments, apply_manual_poses, project_actor_rig, ProjectedActorRig,
};
use crate::motion::{evaluate_actor_timeline, organic_blink_at};
use crate::physics::{evaluate_verlet_chain, VerletChainParams};
use crate::procedural::build_procedural_pose;
use crate::renderer::{DrawItem, RigRenderer};
use crate::schema::{ActorSpec, CameraBeat, PropSpec, RigFilmSpec, StageSpec, StyleOverride, TimelineBeat};
use crate::skeleton::{BoneId, RigProportions, WorldSkeleton};
use crate::spring::{evaluate_stateless_spring, SpringParams};
use crate::sprite_clip::{emit_sprite_clip_actor, LoadedSpriteClip};
use crate::stage::{build_stage_draw_items, resolve_stage_environment};
use glam::Vec3;
use std::collections::HashMap;
use std::path::PathBuf;

pub struct RigScene {
    pub spec: RigFilmSpec,
    pub project_root: Option<PathBuf>,
    props_rig: RigProportions,
    actor_styles: HashMap<String, CharacterStyle>,
    bvh_cache: HashMap<String, BvhClip>,
    sprite_clips_cache: HashMap<String, LoadedSpriteClip>,
    vo_lipsync: Option<LipSyncTrack>,
}

impl RigScene {
    pub fn new(spec: RigFilmSpec, project_root: Option<PathBuf>) -> Result<Self, String> {
        spec.validate()?;
        let mut actor_styles = HashMap::new();
        for a in &spec.actors {
            let st = resolve_character_style(&a.preset, a.style_override.as_ref());
            actor_styles.insert(a.id.clone(), st);
        }

        // Preload any referenced `.bvh` mocap clips safely relative to project_root
        let mut bvh_cache = HashMap::new();
        if let Some(ref root) = project_root {
            for beat in &spec.timeline {
                if let Some(ref rel) = beat.bvh {
                    if !bvh_cache.contains_key(rel) {
                        let p = root.join(rel);
                        if p.is_file() {
                            if let Ok(txt) = std::fs::read_to_string(&p) {
                                if let Ok(clip) = BvhClip::parse(&txt) {
                                    bvh_cache.insert(rel.clone(), clip);
                                }
                            }
                        }
                    }
                }
            }
        }

        // Preload any referenced 2.5D animated SpriteClip manifests (`actor.sprite_clips`)
        let mut sprite_clips_cache = HashMap::new();
        if let Some(ref root) = project_root {
            for a in &spec.actors {
                for rel_dir in a.sprite_clips.values() {
                    if !rel_dir.trim().is_empty()
                        && !rel_dir.contains("..")
                        && !sprite_clips_cache.contains_key(rel_dir)
                    {
                        let p = root.join(rel_dir);
                        if let Some(loaded) = LoadedSpriteClip::load_from_dir(&p) {
                            sprite_clips_cache.insert(rel_dir.clone(), loaded);
                        }
                    }
                }
            }
        }

        // Auto-load VO WAV lipsync track if `audio.vo` points to a `.wav` file
        let vo_lipsync = project_root.as_ref().and_then(|root| {
            let vo_rel = spec.audio.as_ref()?.vo.as_deref()?;
            let vo_path = root.join(vo_rel);
            if vo_path.is_file() && vo_rel.to_ascii_lowercase().ends_with(".wav") {
                load_wav_lipsync_track(&vo_path, spec.fps).ok()
            } else {
                None
            }
        });

        Ok(Self {
            spec,
            project_root,
            props_rig: RigProportions::default(),
            actor_styles,
            bvh_cache,
            sprite_clips_cache,
            vo_lipsync,
        })
    }

    pub fn props_rig(&self) -> RigProportions {
        self.props_rig
    }

    /// Resolves per-actor proportions (e.g. Chibi 3D-stickman vs 6.5-head Anime Hero `aria`).
    pub fn actor_props(&self, actor: &ActorSpec) -> RigProportions {
        RigProportions::for_preset(&actor.preset, actor.proportions.as_deref())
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

    /// Evaluates an actor's smoothly crossfaded pose (0.28s full-body C1 blend across beat transitions)
    /// plus BVH retargeting, auto talk micro-gestures, and manual IK pose keyframes.
    fn eval_actor_pose_at(
        &self,
        actor: &ActorSpec,
        prop_map: &HashMap<String, &PropSpec>,
        t: f32,
        auto_vo: Option<(f32, Viseme)>,
    ) -> (crate::motion::ActorTimelineState, crate::skeleton::SkeletonPose) {
        let a_props = self.actor_props(actor);
        let tl = evaluate_actor_timeline(actor, &self.spec.timeline, prop_map, t);
        let mut pose = if let Some(ref bvh_rel) = tl.bvh_path {
            if let Some(clip) = self.bvh_cache.get(bvh_rel) {
                clip.sample_pose(tl.local_t, tl.pos, tl.yaw_deg.to_radians())
            } else {
                build_procedural_pose(&tl, a_props, actor.scale, t)
            }
        } else {
            build_procedural_pose(&tl, a_props, actor.scale, t)
        };

        // Smooth 0.28s full-body pose crossfade at every beat entry so actions never snap!
        const BEAT_BLEND_SEC: f32 = 0.28;
        if tl.local_t < BEAT_BLEND_SEC && t > 0.02 {
            let prev_t = (t - tl.local_t - 0.002).max(0.0);
            let prev_tl = evaluate_actor_timeline(actor, &self.spec.timeline, prop_map, prev_t);
            if prev_tl.base_action != tl.base_action || prev_tl.upper_action != tl.upper_action {
                let mut prev_anchor_tl = prev_tl;
                prev_anchor_tl.pos = tl.pos;
                prev_anchor_tl.yaw_deg = tl.yaw_deg;
                let prev_pose = build_procedural_pose(&prev_anchor_tl, a_props, actor.scale, prev_t);
                let w = crate::motion::eval_ease(
                    Some("in_out_cubic"),
                    (tl.local_t / BEAT_BLEND_SEC).clamp(0.0, 1.0),
                );
                pose = prev_pose.blend_full(&pose, w);
            }
        }

        if tl.upper_action.is_none() && auto_vo.is_some_and(|(open, _)| open > 0.14) {
            let mut talk_tl = tl.clone();
            talk_tl.upper_action = Some("talk_gesture".into());
            talk_tl.upper_weight = 0.45;
            let talk_pose = build_procedural_pose(&talk_tl, a_props, actor.scale, t);
            pose.blend_upper(&talk_pose, 0.45);
        }
        apply_manual_poses(&mut pose, &actor.manual_poses, a_props, actor.scale, t);
        (tl, pose)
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
        ensure_shared_meshes(renderer);
        let t = t_sec.max(0.0);
        let fps = self.spec.fps.max(12) as f32;

        let prop_map: HashMap<String, &PropSpec> = self
            .spec
            .stage
            .props
            .iter()
            .map(|p| (p.id.clone(), p))
            .collect();

        // 1. Evaluate all actor timelines & skeletons
        let mut actor_positions: HashMap<String, Vec3> = HashMap::new();
        let mut solved_actors: Vec<(
            &ActorSpec,
            crate::motion::ActorTimelineState,
            WorldSkeleton,
            Vec3,
            Vec3,
            Vec<Vec3>,
            Vec<Vec3>,
            u64,
        )> = Vec::new();

        for actor in &self.spec.actors {
            let a_props = self.actor_props(actor);
            let auto_vo = vo_mouth.or_else(|| self.vo_lipsync.as_ref().map(|tr| tr.sample(t)));
            let (tl, mut pose) = self.eval_actor_pose_at(actor, &prop_map, t, auto_vo);
            // Chained stateless angular pendulum follow-through (Head, ForeArms, or custom spring_bones)
            let spring_cfgs = AngularSpringConfig::from_specs(&actor.spring_bones);
            apply_angular_springs(
                &mut pose,
                t,
                fps,
                a_props,
                actor.scale,
                &spring_cfgs,
                |tau| self.eval_actor_pose_at(actor, &prop_map, tau, None).1,
            );
            let skel = WorldSkeleton::solve(&pose, a_props, actor.scale);
            actor_positions.insert(actor.id.clone(), pose.root_pos);

            // Stateless deterministic spring-bone bounce for hair & bowtie
            let style_ref = self.actor_styles.get(&actor.id);
            let hair_params = match style_ref
                .map(|s| s.hair_style)
                .unwrap_or(crate::character::HairStyle::Afro)
            {
                crate::character::HairStyle::Hijab | crate::character::HairStyle::Ponytail => {
                    SpringParams::HIJAB_PONYTAIL
                }
                _ => SpringParams::AFRO_HAIR,
            };
            let hair_offset = evaluate_stateless_spring(t, fps, hair_params, 10, |tau| {
                let (_, p_tau) = self.eval_actor_pose_at(actor, &prop_map, tau, None);
                let w_tau = WorldSkeleton::solve(&p_tau, a_props, actor.scale);
                w_tau.bone_pos(BoneId::Head)
            });
            let bowtie_offset = evaluate_stateless_spring(t, fps, SpringParams::BOWTIE, 8, |tau| {
                let (_, p_tau) = self.eval_actor_pose_at(actor, &prop_map, tau, None);
                let w_tau = WorldSkeleton::solve(&p_tau, a_props, actor.scale);
                w_tau.bone_pos(BoneId::Neck)
            });

            // Stateless deterministic Verlet cloth chains (scarf & cape) for hero characters like `aria`
            let (scarf_nodes, cape_nodes) = if style_ref.is_some_and(|s| s.has_hero_cloth) {
                let scarf = evaluate_verlet_chain(
                    t,
                    fps,
                    VerletChainParams::hero_scarf(actor.scale),
                    |tau| {
                        let (_, p_tau) = self.eval_actor_pose_at(actor, &prop_map, tau, None);
                        let w_tau = WorldSkeleton::solve(&p_tau, a_props, actor.scale);
                        let neck_p = w_tau.bone_pos(BoneId::Neck);
                        let chest_r = w_tau.bone_rot(BoneId::SpineUpper);
                        let back = -(chest_r * Vec3::Z).normalize_or_zero();
                        let right = (chest_r * Vec3::X).normalize_or_zero();
                        (neck_p + back * (0.09 * actor.scale), back, right)
                    },
                );
                let cape = evaluate_verlet_chain(
                    t,
                    fps,
                    VerletChainParams::hero_cape(actor.scale),
                    |tau| {
                        let (_, p_tau) = self.eval_actor_pose_at(actor, &prop_map, tau, None);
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
            let style = self
                .actor_styles
                .get(&actor.id)
                .cloned()
                .unwrap_or_else(|| resolve_character_style(&actor.preset, actor.style_override.as_ref()));

            let (mouth_open, viseme) = if let Some((mo, v)) = auto_vo {
                (mo, v)
            } else if tl.speaking {
                let osc = ((t * 14.0).sin() * 0.5 + 0.5) * 0.72;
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
                blink: organic_blink_at(&actor.id, t),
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
                face_key,
            ));
        }

        // 2. Evaluate camera & stage
        let camera = evaluate_camera(&self.spec.camera, &actor_positions, t);
        let env = resolve_stage_environment(&self.spec.stage);

        let mut items: Vec<DrawItem> = Vec::with_capacity(96);
        build_stage_draw_items(
            &self.spec.stage,
            &self.spec.mode,
            &env,
            &camera,
            self.project_root.as_deref(),
            renderer,
            &mut items,
        );

        // 3. Emit 2.5D SpriteClip actors OR 3D toon character meshes + attachments
        for (actor, tl, skel, hair_off, bt_off, scarf_nodes, cape_nodes, face_key) in &solved_actors {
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
            if !actor.hide_mannequin_body {
                if let Some(style) = self.actor_styles.get(&actor.id) {
                    build_character_draw_items(skel, style, *hair_off, *bt_off, *face_key, &mut items);
                    if style.has_hero_cloth {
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
        }

        renderer.render_frame_rgba(width, height, env.clear_color, env.light_dir, &camera, &items)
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
            let skel = WorldSkeleton::solve(&pose, a_props, actor.scale);
            actor_positions.insert(actor.id.clone(), pose.root_pos);
            solved.push((actor, skel));
        }

        let camera = evaluate_camera(&self.spec.camera, &actor_positions, t);
        solved
            .into_iter()
            .map(|(actor, skel)| project_actor_rig(actor, &skel, &camera, aspect))
            .collect()
    }
}

/// Canonical 12-second 1280x720 @ 24fps demo film matching §4 of the roadmap:
/// wave -> turn 90° -> upright walk to park bench -> turn 0° -> sit front -> stand & spin 360°.
pub fn demo_12s_film_spec() -> RigFilmSpec {
    RigFilmSpec {
        version: 1,
        mode: "3d-stickman".into(),
        width: 1280,
        height: 720,
        fps: 24,
        audio: None,
        stage: StageSpec {
            preset: Some("taman_ghibli_sore".into()),
            backdrop_25d: None,
            backdrop_layers: Vec::new(),
            sky_top: None,
            sky_bottom: None,
            ground_color: None,
            props: vec![
                PropSpec {
                    id: "bangku_1".into(),
                    kind: "park_bench".into(),
                    pos: [1.6, 0.0, -0.24],
                    yaw: 0.0,
                    scale: 1.0,
                    seat_height: Some(0.28),
                    color: None,
                },
                PropSpec {
                    id: "pohon_1".into(),
                    kind: "tree".into(),
                    pos: [-1.45, 0.0, -1.65],
                    yaw: 0.0,
                    scale: 1.0,
                    seat_height: None,
                    color: None,
                },
                PropSpec {
                    id: "lampu_1".into(),
                    kind: "street_lamp".into(),
                    pos: [2.75, 0.0, -0.95],
                    yaw: 0.0,
                    scale: 1.0,
                    seat_height: None,
                    color: None,
                },
            ],
        },
        actors: vec![ActorSpec {
            id: "kribo".into(),
            preset: "kribo".into(),
            start_pos: [0.0, 0.0, 0.0],
            start_yaw: 0.0,
            scale: 1.0,
            style_override: Some(StyleOverride {
                shirt: Some("#2c2e34".into()),
                bowtie: Some("#448a90".into()),
                pants: Some("#a4a8ae".into()),
                outline: Some("#2a201c".into()),
                ..Default::default()
            }),
            hide_mannequin_body: false,
            pointers: Vec::new(),
            attachments: Vec::new(),
            manual_poses: Vec::new(),
            spring_bones: Vec::new(),
            proportions: None,
            sprite_clips: HashMap::new(),
        }],
        timeline: vec![
            TimelineBeat {
                t: [0.0, 1.5],
                actor: "kribo".into(),
                base: "idle".into(),
                upper: Some("wave".into()),
                upper_weight: Some(1.0),
                yaw: Some(0.0),
                yaw_to: Some(0.0),
                move_to: None,
                path_points: None,
                orient_to_path: None,
                target_prop: None,
                expr: Some("senang".into()),
                look_at: None,
                bvh: None,
                ease: None,
                speaking: None,
            },
            TimelineBeat {
                t: [1.5, 2.0],
                actor: "kribo".into(),
                base: "turn".into(),
                upper: None,
                upper_weight: None,
                yaw: Some(0.0),
                yaw_to: Some(90.0),
                move_to: None,
                path_points: None,
                orient_to_path: None,
                target_prop: None,
                expr: Some("fokus".into()),
                look_at: None,
                bvh: None,
                ease: None,
                speaking: None,
            },
            TimelineBeat {
                t: [2.0, 5.5],
                actor: "kribo".into(),
                base: "walk".into(),
                upper: None,
                upper_weight: None,
                yaw: Some(90.0),
                yaw_to: Some(90.0),
                move_to: Some([1.6, 0.0, 0.0]),
                path_points: None,
                orient_to_path: None,
                target_prop: None,
                expr: Some("senang".into()),
                look_at: None,
                bvh: None,
                ease: None,
                speaking: None,
            },
            TimelineBeat {
                t: [5.5, 6.2],
                actor: "kribo".into(),
                base: "turn".into(),
                upper: None,
                upper_weight: None,
                yaw: Some(90.0),
                yaw_to: Some(0.0),
                move_to: Some([1.6, 0.0, -0.14]),
                path_points: None,
                orient_to_path: None,
                target_prop: None,
                expr: Some("tenang".into()),
                look_at: None,
                bvh: None,
                ease: None,
                speaking: None,
            },
            TimelineBeat {
                t: [6.2, 9.3],
                actor: "kribo".into(),
                base: "sit_front".into(),
                upper: None,
                upper_weight: None,
                yaw: Some(0.0),
                yaw_to: Some(0.0),
                move_to: None,
                path_points: None,
                orient_to_path: None,
                target_prop: Some("bangku_1".into()),
                expr: Some("tenang".into()),
                look_at: None,
                bvh: None,
                ease: None,
                speaking: None,
            },
            TimelineBeat {
                t: [9.3, 12.0],
                actor: "kribo".into(),
                base: "stand_then_turn_360".into(),
                upper: None,
                upper_weight: None,
                yaw: Some(0.0),
                yaw_to: Some(360.0),
                move_to: Some([1.6, 0.0, 0.16]),
                path_points: None,
                orient_to_path: None,
                target_prop: Some("bangku_1".into()),
                expr: Some("semangat".into()),
                look_at: None,
                bvh: None,
                ease: None,
                speaking: None,
            },
        ],
        camera: vec![
            CameraBeat {
                t: [0.0, 6.2],
                mode: "track".into(),
                target: Some("kribo".into()),
                target_pos: None,
                eye_pos: None,
                dist: Some(3.8),
                dist_to: None,
                height: Some(0.32),
                angle_deg: Some(0.0),
                angle_to_deg: None,
                fov: Some(38.0),
                roll_deg: None,
                shake: None,
                ease: None,
            },
            CameraBeat {
                t: [6.2, 9.3],
                mode: "orbit".into(),
                target: Some("kribo".into()),
                target_pos: None,
                eye_pos: None,
                dist: Some(3.5),
                dist_to: None,
                height: Some(0.30),
                angle_deg: Some(-14.0),
                angle_to_deg: Some(18.0),
                fov: Some(38.0),
                roll_deg: None,
                shake: None,
                ease: None,
            },
            CameraBeat {
                t: [9.3, 12.0],
                mode: "static_track".into(),
                target: Some("kribo".into()),
                target_pos: None,
                eye_pos: None,
                dist: Some(3.8),
                dist_to: None,
                height: Some(0.34),
                angle_deg: Some(0.0),
                angle_to_deg: None,
                fov: Some(38.0),
                roll_deg: None,
                shake: None,
                ease: None,
            },
        ],
    }
}
