//! Aetheria Rig — Pure-Rust 3D & 2.5D rigging, IK, motion, and headless `wgpu` toon renderer.

pub mod angular_spring;
pub mod animation_state;
pub mod asset_manifest;
pub mod auto_rig_hull;
pub mod bake;
pub mod bvh;
pub mod bvh_retarget;
pub mod camera;
pub mod camera_fit;
pub mod catalog_meta;
pub mod channel_motion;
mod channel_motion_parse;
pub mod character;
pub mod character_cloth;
pub mod character_def;
mod character_head;
mod character_limbs;
pub mod character_presets;
pub mod cloth_sim;
pub mod constraints;
pub mod auto_weight;
pub mod character_blueprint;
pub mod control_channels;
pub mod control_rig;
pub mod custom_bone_channels;
pub mod custom_skeleton;
pub mod atlas_packer;
pub mod cutout_assist;
pub mod cutout_rig;
pub mod cutout_slice;
pub mod decal_paint;
mod decal_paint_brushes;
pub mod demo_spec;
pub mod face_atlas;
pub mod fcurve;
pub mod gbuffer_pass;
pub mod gltf_actor;
pub mod gltf_clip_retarget;
mod gltf_cloth;
pub mod gltf_model;
pub mod gltf_profile;
mod gltf_retarget_ext;
mod gltf_skinning;
pub mod gltf_smoother;
pub mod gltf_variant;
pub mod hand_rig;
pub mod ik;
pub mod intent_feedback;
pub mod job_ledger;
pub mod lipsync;
pub mod mannequin;
pub mod marker_solver;
pub mod mesh;
pub mod mesh_deform_qa;
pub mod mesh_modifiers;
pub mod motion;
pub mod motion_adapter;
pub mod motion_clip_def;
pub mod motion_library;
pub mod motion_path;
pub mod motion_qa;
pub mod oklab;
pub mod parametric;
pub mod part_attach;
pub mod part_mesh;
pub mod part_spec;
pub mod part_tree;
pub mod particle_3d;
pub mod physics;
pub mod physics_intent;
pub mod procedural;
pub mod procedural_locomotion;
pub mod qa;
pub mod qa_channels;
pub mod raster_vectorize;
mod raster_vectorize_grid;
pub mod recipe;
pub mod renderer;
pub mod rigid_body;
pub mod scene;
mod scene_assets;
mod scene_physics;
pub mod sdf_extrude;
pub mod schema;
pub mod sculpt25d;
pub mod sheet_ingest;
pub mod sheet_palette;
pub mod sheet_split;
pub mod silhouette_qa;
pub mod sim_core;
pub mod skeleton;
pub mod soft_body;
pub mod skin25d;
#[cfg(feature = "spine-importer")]
pub mod spine_importer;
pub mod unified_anime_base;
pub mod vector2d;
pub mod view_compare;
pub mod visual_hull;
pub mod warp25d;
pub mod spring;
pub mod sprite_actor;
pub mod sprite_clip;
pub mod stage;
pub mod turnaround_bake;
pub mod universal_motion;
pub mod vrm_extensions;
pub mod vrm_spring;
pub mod world_catalog;

pub use angular_spring::{apply_angular_springs, AngularSpringConfig};
pub use bvh::BvhClip;
pub use camera::Camera3D;
pub use camera_fit::{accumulate_skeleton_aabb, solve_union_fit_camera, WorldAabb};
pub use gltf_clip_retarget::{normalize_bone_key, retarget_gltf_clip_to_target};
pub use catalog_meta::{CatalogMeta, StageMetaEntry};
pub use channel_motion::{
    sample_channel_motion, ChannelEvent, ChannelFollowSpec, ChannelKey, ChannelMotionDoc,
    ChannelOscSpec, ChannelRateSpec, ChannelTrack, CompiledChannelMotion, EventValue,
    TimeValueTuple,
};
pub use character::{
    build_character_draw_items, build_verlet_cloth_draw_items, ensure_shared_meshes,
    list_character_presets, resolve_character_from_def, resolve_character_style,
    CharacterPresetInfo, CharacterStyle,
};
pub use character_def::{CharacterCatalog, CharacterDef, CharacterModule};
pub use control_channels::{ChannelAnchor, ChannelDef, ControlChannels};
pub use custom_bone_channels::{BoneAxis, CustomBoneChannelDef};
pub use control_rig::{
    evaluate_control_rig_pose, sample_control_rig_meta, solve_control_rig_pose, ArmControl,
    ControlRigKeyframe, ControlRigPose, LegControl, CHANNEL_ACCESSOR_IDS,
};
pub use marker_solver::{MarkerFrameDoc, MarkerTrack, MarkerTrackDoc};
pub use gltf_skinning::{
    compute_vrm_humanoid_joint_matrices, count_inverted_triangles, count_model_inverted_triangles,
};
pub use gltf_variant::{
    build_gltf_model_variant, composite_decal_onto_rgba, measure_proportion_scale_experiment,
    recolor_rgba_copy, suggest_recolors_from_silhouette, GltfVariantSpec, MaterialDecalSpec,
    MaterialRecolorSpec, ProportionExperimentReport,
};
pub use motion_clip_def::MotionClipDef;
pub use motion_qa::{evaluate_motion_clip_qa, MotionKinematicsQa};
pub use cutout_rig::{
    append_cutout_actor_draw_items, append_cutout_actor_draw_items_with_pivots, auto_fit_part_size, bind_cutout_rig, default_pivot_for_bone,
    default_z_order_for_bone, CutoutBindInput, CutoutPartSpec, CutoutRigSpec, CutoutViewsSpec,
    LoadedCutoutRig,
};
pub use cutout_slice::{
    slice_cutout_sheet, slice_cutout_sheet_with_atlas, CutoutSliceManifest, CutoutSliceOptions,
    CutoutSlicePart,
};
pub use oklab::Oklab;
pub use part_tree::{
    apply_palette_swap_rgba, eval_part_tree_world, validate_part_tree_and_skins, CutoutSkinSpec,
    PaletteSwapEntry, PaletteSwapSpec, PartTreeNodeSpec, SkinPresetSpec, SkinSlotOverrideSpec,
};
pub use cloth_sim::{
    simulate_cloth_mesh, validate_cloth_spec, CapsuleCollider, ClothBakeResult, ClothFrameSnapshot,
    ClothMeshSim, ClothMeshSpec, MAX_CLOTH_PARTICLES,
};
pub use constraints::{
    apply_rig_constraints, validate_rig_constraint_stack, CopyRotationMix, RigBonePose,
    RigConstraintKind, RigConstraintSpec, TrackAxis,
};
pub use physics_intent::{
    compile_physics_intent_json, evaluate_physics_intent_cached, validate_intent_json_raw,
    PhysicsIntentDoc, PhysicsIntentResult, PhysicsObjectParams,
};
pub use bake::{
    compute_physics_bake_key, PhysicsBake, PhysicsBakeCache, DEFAULT_BAKE_CACHE_MAX_BYTES,
    DEFAULT_BAKE_CACHE_MAX_ENTRIES,
};
pub use rigid_body::{
    simulate_physics_scene, validate_physics_scene, BodyPoseSnapshot, CompoundPartSpec,
    ContactEventRecord, PhysicsBodyKind, PhysicsBodySpec, PhysicsJointKind, PhysicsJointSpec,
    PhysicsSceneSpec, PhysicsShapeSpec, PhysicsSimResult, PhysicsStepFrame, PhysicsWorld,
    RigidBody, DEFAULT_FIXED_DT, DEFAULT_GRAVITY_M_S2, PHYSICS_SOLVER_VERSION,
};
pub use scene_physics::{
    bake_actor_bone_bound_cloth, build_skeleton_capsules, load_collider_profile,
    resolve_physics_mesh_refs,
};
pub use raster_vectorize::{
    apply_temporal_majority, quantize_oklab_regions, vectorize_rgba_part, PaletteEdits,
    VectorizeOptions, VectorizeResult, VectorizedRegion, TEMPORAL_MAJORITY_OKLAB_TOL,
};
pub use face_atlas::{rasterize_face_rgba, supported_expressions, FaceState, GlassesStyle, Viseme};
pub use fcurve::{eval_cubic_bezier, eval_fcurve_ease};
pub use gbuffer_pass::compute_connected_component_ids;
pub use gltf_actor::emit_gltf_actor;
pub use gltf_model::LoadedGltfModel;
pub use hand_rig::HandPose;
pub use ik::{solve_ccd_ik_chain, JointLimits};
pub use lipsync::{analyze_pcm_lipsync, load_wav_lipsync_track, parse_wav_mono_f32, LipSyncTrack};
pub use mannequin::{ProjectedActorRig, ProjectedJointDot};
pub use mesh::{MeshData, Vertex};
pub use motion_adapter::{rig_film_to_universal_motion, universal_motion_to_rig_film};
pub use motion_library::{LlmClipView, MotionClipEntry, MotionLibrary};
pub use motion_path::{eval_penner_ease, sample_arc_length_path, PathSample};
pub use particle_3d::{
    available_emitter_ids, build_billboard_mesh, evaluate_emitter_particles, load_emitter_preset,
    EmitterSourceShape, EmitterSpecV1, Particle3dSample, MAX_PARTICLES_3D,
};
pub use physics::{
    evaluate_ballistic_jump, evaluate_verlet_chain, volume_preserving_squash, BallisticJumpSample,
    VerletChainParams, GRAVITY_M_S2,
};
pub use qa::{
    evaluate_rig_channel_qa, evaluate_rig_motion_qa, render_travel_qa_strip_png, ActorQaMetrics,
    RigQaReport,
};
pub use qa_channels::{
    evaluate_channel_qa, ChannelQaMetric, ChannelQaReport, FootQaSummary, JointQaMetric,
    SeamSummary,
};
pub use renderer::{DrawItem, DrawKind, RenderProfile, RigRenderer};
pub use scene::{demo_12s_film_spec, RigScene};
pub use schema::{
    ActorSpec, AudioSpec, BackdropLayerSpec, BoneSpringSpec, CameraBeat, ClothMeshSceneSpec,
    ClothPinBinding, ManualPoseKeyframe, PropSpec, RigAttachmentSpec, RigFilmSpec,
    RigPointerSpec, StageSpec, StyleOverride, TimelineBeat,
};
pub use skeleton::{BoneId, FootIkTarget, HandIkTarget, RigProportions, SkeletonPose, WorldSkeleton};
pub use skin25d::{
    build_skinned_attachment_mesh, build_skinned_attachment_mesh_with_pivot, compute_auto_weights,
    BoneInfluence, DualQuat,
};
pub use spring::{evaluate_stateless_spring, SpringParams};
pub use sprite_clip::{
    detect_corner_key_rgb, emit_sprite_clip_actor, estimate_contact_foot_stride,
    pick_best_loop_window, register_and_crop_frames, soft_matte_key_frame,
    write_sprite_clip_package, LoadedSpriteClip, RgbaFrame, SpriteClipManifest,
    SpriteIngestOptions,
};
pub use stage::{build_stage_draw_items, build_stage_draw_items_at, resolve_stage_environment};
pub use universal_motion::{
    evaluate_prop_transform, resolve_scene_props_at, validate_universal_spec, PropAttachmentSpec,
    PropTransformKey,
};
pub use vrm_spring::{apply_vrm_spring_bones, parse_vrm_spring_chains, VrmSpringChain, VrmSpringJoint};

/// Encodes a tightly packed RGBA8 buffer (`width * height * 4`) into PNG bytes.
pub fn encode_rgba_png(width: u32, height: u32, rgba: Vec<u8>) -> Result<Vec<u8>, String> {
    let mut png_bytes: Vec<u8> = Vec::with_capacity((width * height) as usize);
    let mut cursor = std::io::Cursor::new(&mut png_bytes);
    let img = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "Failed to wrap rendered RGBA frame".to_string())?;
    img.write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| format!("PNG encode failed: {}", e))?;
    Ok(png_bytes)
}

/// Decodes any supported raster image (PNG, JPEG, WebP, etc.) into `(width, height, rgba8)`.
pub fn decode_rgba_image(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("Image decode failed: {}", e))?
        .to_rgba8();
    let w = img.width();
    let h = img.height();
    Ok((w, h, img.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Mat4, Quat, Vec3};
    use std::time::Instant;

    #[test]
    fn wgsl_shaders_validate_with_naga() {
        for (name, src) in [
            ("outline.wgsl", renderer::OUTLINE_WGSL),
            ("toon.wgsl", renderer::TOON_WGSL),
            ("shadow_25d.wgsl", renderer::SHADOW_25D_WGSL),
            ("shadow_depth.wgsl", renderer::SHADOW_DEPTH_WGSL),
            ("kuwahara.wgsl", renderer::KUWAHARA_WGSL),
            ("toon_gbuffer.wgsl", gbuffer_pass::TOON_GBUFFER_WGSL),
            ("gbuffer_outline.wgsl", gbuffer_pass::GBUFFER_OUTLINE_WGSL),
            ("medoid_resolve.wgsl", gbuffer_pass::MEDOID_RESOLVE_WGSL),
        ] {
            let module = naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|e| panic!("WGSL parse failed for {}: {}", name, e.emit_to_string(src)));
            let mut validator = naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            );
            validator
                .validate(&module)
                .unwrap_or_else(|e| panic!("WGSL validation failed for {}: {:?}", name, e));
        }
    }

    #[test]
    fn headless_wgpu_renders_toon_sphere_with_cel_shading_and_outline() {
        let mut renderer = RigRenderer::new().expect("headless wgpu renderer init");
        let sphere = mesh::uv_sphere(0.65, 24, 32);
        renderer.upload_mesh(1, &sphere);

        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.2, 2.6),
            target: Vec3::ZERO,
            fov_deg: 38.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 1,
            model: Mat4::IDENTITY,
            base_color: [0.96, 0.78, 0.62, 1.0],
            shadow_color: schema::derive_cel_shadow([0.96, 0.78, 0.62, 1.0]),
            outline_color: [0.16, 0.12, 0.10, 1.0],
            outline_width: 0.018,
            rim_strength: 0.5,
            fog_strength: 0.0,
            texture_key: None,
            kind: DrawKind::Toon,
            ..Default::default()
        };

        let _ = renderer
            .render_frame_rgba(512, 512, [0.85, 0.92, 0.98, 1.0], Vec3::new(0.6, 0.85, 0.55), &cam, &[item.clone()])
            .expect("warmup render");

        let t0 = Instant::now();
        let rgba = renderer
            .render_frame_rgba(512, 512, [0.85, 0.92, 0.98, 1.0], Vec3::new(0.6, 0.85, 0.55), &cam, &[item])
            .expect("steady render");
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!(
            "[fase0_smoke] adapter={} | 512x512 toon+outline frame = {:.2} ms",
            renderer.adapter_summary(),
            elapsed_ms
        );

        assert_eq!(rgba.len(), 512 * 512 * 4);
        let px = |x: u32, y: u32| -> [u8; 4] {
            let idx = ((y * 512 + x) * 4) as usize;
            [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
        };
        let bg = px(8, 8);
        assert!(bg[2] > 235 && bg[0] > 205);

        let (mut lit_cnt, mut shadow_cnt, mut outline_cnt) = (0usize, 0usize, 0usize);
        for y in 0..512 {
            for x in 0..512 {
                let p = px(x, y);
                if p[0] > 220 && p[1] > 180 && p[2] < 195 {
                    lit_cnt += 1;
                } else if p[0] > 135 && p[0] < 200 && p[1] > 105 && p[1] < 170 {
                    shadow_cnt += 1;
                } else if p[0] < 65 && p[1] < 55 && p[2] < 50 {
                    outline_cnt += 1;
                }
            }
        }
        assert!(lit_cnt > 10_000);
        assert!(shadow_cnt > 5_000);
        assert!(outline_cnt > 1_200);
    }

    #[test]
    fn fase1_renders_6_pose_qc_sheet_with_ground_lock_and_curved_face() {
        let mut renderer = RigRenderer::new().expect("wgpu init");
        ensure_shared_meshes(&mut renderer);
        let props = RigProportions::default();
        let ankle_h = props.ankle_height;

        // 6 canonical poses: wave, walk-contact, walk-passing, sit-front, side-profile (habibie), back-view (nadia)
        let make_pose = |kind: usize| -> (&'static str, SkeletonPose, FaceState) {
            let mut p = SkeletonPose::default();
            let mut f = FaceState::default();
            match kind {
                0 => {
                    // Wave front (Kribo)
                    p.foot_ik_l = Some(FootIkTarget { world_pos: Vec3::new(-0.10, ankle_h, 0.0), ground_locked: true, foot_yaw_rad: 0.0, foot_pitch_rad: 0.0 });
                    p.foot_ik_r = Some(FootIkTarget { world_pos: Vec3::new(0.10, ankle_h, 0.0), ground_locked: true, foot_yaw_rad: 0.0, foot_pitch_rad: 0.0 });
                    p.set_euler(BoneId::UpperArmR, -0.3, 0.0, 2.35);
                    p.set_euler(BoneId::ForeArmR, 0.0, 0.0, 0.55);
                    p.set_euler(BoneId::UpperArmL, 0.08, 0.0, -0.22);
                    f.expr = "semangat".into();
                    f.viseme = Viseme::A;
                    ("kribo", p, f)
                }
                1 => {
                    // Walk contact stride (Kribo, yaw 75 deg)
                    p.root_yaw_rad = 75.0f32.to_radians();
                    p.pelvis_offset = Vec3::new(0.0, -0.025, 0.0);
                    let r_rot = Quat::from_rotation_y(p.root_yaw_rad);
                    p.foot_ik_l = Some(FootIkTarget { world_pos: r_rot * Vec3::new(-0.095, ankle_h, 0.16), ground_locked: true, foot_yaw_rad: p.root_yaw_rad, foot_pitch_rad: -0.15 });
                    p.foot_ik_r = Some(FootIkTarget { world_pos: r_rot * Vec3::new(0.095, ankle_h, -0.16), ground_locked: true, foot_yaw_rad: p.root_yaw_rad, foot_pitch_rad: 0.22 });
                    p.set_euler(BoneId::UpperArmL, -0.45, 0.0, -0.15);
                    p.set_euler(BoneId::UpperArmR, 0.52, 0.0, 0.15);
                    f.expr = "senang".into();
                    ("kribo", p, f)
                }
                2 => {
                    // Walk passing upright (Kribo, yaw 90 deg)
                    p.root_yaw_rad = 90.0f32.to_radians();
                    p.pelvis_offset = Vec3::new(0.0, 0.015, 0.0);
                    let r_rot = Quat::from_rotation_y(p.root_yaw_rad);
                    p.foot_ik_l = Some(FootIkTarget { world_pos: r_rot * Vec3::new(-0.095, ankle_h, 0.0), ground_locked: true, foot_yaw_rad: p.root_yaw_rad, foot_pitch_rad: 0.0 });
                    p.foot_ik_r = Some(FootIkTarget { world_pos: r_rot * Vec3::new(0.095, ankle_h + 0.09, 0.03), ground_locked: false, foot_yaw_rad: p.root_yaw_rad, foot_pitch_rad: 0.12 });
                    f.expr = "fokus".into();
                    ("kribo", p, f)
                }
                3 => {
                    // Seated front 0 deg (Kribo)
                    p.pelvis_offset = Vec3::new(0.0, -0.24, -0.05);
                    p.foot_ik_l = Some(FootIkTarget { world_pos: Vec3::new(-0.11, ankle_h, 0.20), ground_locked: true, foot_yaw_rad: 0.0, foot_pitch_rad: 0.0 });
                    p.foot_ik_r = Some(FootIkTarget { world_pos: Vec3::new(0.11, ankle_h, 0.20), ground_locked: true, foot_yaw_rad: 0.0, foot_pitch_rad: 0.0 });
                    p.set_euler(BoneId::UpperArmL, -0.55, 0.0, -0.18);
                    p.set_euler(BoneId::ForeArmL, -0.35, 0.0, 0.2);
                    p.set_euler(BoneId::UpperArmR, -0.55, 0.0, 0.18);
                    p.set_euler(BoneId::ForeArmR, -0.35, 0.0, -0.2);
                    f.expr = "tenang".into();
                    ("kribo", p, f)
                }
                4 => {
                    // Habibie with round glasses & side-3/4 view
                    p.root_yaw_rad = 32.0f32.to_radians();
                    let r_rot = Quat::from_rotation_y(p.root_yaw_rad);
                    p.foot_ik_l = Some(FootIkTarget { world_pos: r_rot * Vec3::new(-0.10, ankle_h, 0.0), ground_locked: true, foot_yaw_rad: p.root_yaw_rad, foot_pitch_rad: 0.0 });
                    p.foot_ik_r = Some(FootIkTarget { world_pos: r_rot * Vec3::new(0.10, ankle_h, 0.0), ground_locked: true, foot_yaw_rad: p.root_yaw_rad, foot_pitch_rad: 0.0 });
                    p.set_euler(BoneId::UpperArmR, -0.85, 0.0, 0.25);
                    p.set_euler(BoneId::ForeArmR, -0.95, 0.0, 0.0);
                    f.expr = "mikir".into();
                    f.glasses = GlassesStyle::Round;
                    ("habibie", p, f)
                }
                _ => {
                    // Nadia (Ghibli hijab) 3/4 view
                    p.root_yaw_rad = -28.0f32.to_radians();
                    let r_rot = Quat::from_rotation_y(p.root_yaw_rad);
                    p.foot_ik_l = Some(FootIkTarget { world_pos: r_rot * Vec3::new(-0.10, ankle_h, 0.0), ground_locked: true, foot_yaw_rad: p.root_yaw_rad, foot_pitch_rad: 0.0 });
                    p.foot_ik_r = Some(FootIkTarget { world_pos: r_rot * Vec3::new(0.10, ankle_h, 0.0), ground_locked: true, foot_yaw_rad: p.root_yaw_rad, foot_pitch_rad: 0.0 });
                    p.set_euler(BoneId::UpperArmL, -0.2, 0.0, -0.35);
                    p.set_euler(BoneId::UpperArmR, -0.4, 0.0, 1.85);
                    f.expr = "senang".into();
                    ("nadia", p, f)
                }
            }
        };

        let tile_w = 320u32;
        let tile_h = 360u32;
        let sheet_w = tile_w * 3;
        let sheet_h = tile_h * 2;
        let mut sheet = image::RgbaImage::new(sheet_w, sheet_h);

        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.92, 2.85),
            target: Vec3::new(0.0, 0.72, 0.0),
            fov_deg: 36.0,
            ..Default::default()
        };

        for idx in 0..6 {
            let (preset_id, pose, face_st) = make_pose(idx);
            let skel = WorldSkeleton::solve(&pose, props, 1.0);
            // Assert ground-lock accuracy < 1mm on all ground-locked feet
            if let Some(fl) = pose.foot_ik_l {
                if fl.ground_locked {
                    assert!((skel.bone_pos(BoneId::FootL).y - ankle_h).abs() < 0.001);
                }
            }
            if let Some(fr) = pose.foot_ik_r {
                if fr.ground_locked {
                    assert!((skel.bone_pos(BoneId::FootR).y - ankle_h).abs() < 0.001);
                }
            }

            let style = resolve_character_style(preset_id, None).expect("valid preset");
            let mut face_st = face_st;
            face_st.glasses = style.glasses;
            let fkey = face_st.cache_key();
            if !renderer.has_texture(fkey) {
                let frgba = rasterize_face_rgba(&face_st);
                renderer.upload_rgba_texture(fkey, face_atlas::FACE_TEX_SIZE, face_atlas::FACE_TEX_SIZE, &frgba);
            }

            let mut items = Vec::new();
            // Warm cream studio ground floor
            items.push(DrawItem {
                mesh_key: character::MESH_GROUND_QUAD,
                model: Mat4::from_scale_rotation_translation(Vec3::new(8.0, 1.0, 8.0), Quat::IDENTITY, Vec3::ZERO),
                base_color: [0.89, 0.87, 0.82, 1.0],
                shadow_color: [0.82, 0.80, 0.75, 1.0],
                outline_color: [0.0; 4],
                outline_width: 0.0,
                rim_strength: 0.0,
                fog_strength: 0.3,
                texture_key: None,
                kind: DrawKind::ToonNoOutline,
                ..Default::default()
            });
            build_character_draw_items(&skel, &style, Vec3::ZERO, Vec3::ZERO, fkey, &mut items);

            let rgba = renderer
                .render_frame_rgba(
                    tile_w,
                    tile_h,
                    [0.86, 0.92, 0.96, 1.0],
                    Vec3::new(0.55, 0.85, 0.65),
                    &cam,
                    &items,
                )
                .expect("qc tile render");

            let col = (idx as u32) % 3;
            let row = (idx as u32) / 3;
            for y in 0..tile_h {
                for x in 0..tile_w {
                    let i = ((y * tile_w + x) * 4) as usize;
                    sheet.put_pixel(
                        col * tile_w + x,
                        row * tile_h + y,
                        image::Rgba([rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]),
                    );
                }
            }
        }

        // Optionally write QC sheet when AETHERIA_RIG_QC_OUT is set (for visual inspection in scratch/)
        if let Ok(out_p) = std::env::var("AETHERIA_RIG_QC_OUT") {
            sheet.save(&out_p).expect("save qc sheet png");
        }
        assert_eq!(sheet.width(), 960);
        assert_eq!(sheet.height(), 720);
    }
}
