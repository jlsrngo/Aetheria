//! Aetheria Universal Motion Runtime & Contract (`aetheria-motion`).
//!
//! Pure-CPU, domain-agnostic motion engine decoupled from `aetheria-render` so one
//! Universal Motion JSON drives Rig (3D/2.5D), Objects, Cameras, and 2D/HTML/SVG/Text/Shape/Effects.

pub mod core;
pub mod lang;

pub use core::{
    character_actions, contract, coordinator, effects, forma_bridge, interaction, interpolation,
    jolt_physics, kernel, motion_ir, overlay, particles, physics, registry, runtime,
    secondary_physics, visual_effects, volume_sim, world, xpbd_softbody,
};

pub use core::timeline::action::{
    ActionChannelBag, ActionClip, ActionGroup, ActionMarker, ActionMarkerKind,
};
pub use core::timeline::anim_data::{bake_physics_to_action, evaluate_anim_data, AnimData, AnimEvalOutput};
pub use core::character_actions::{
    compile_action_sequence_to_action_and_nla, compile_character_action_sequence,
    parse_action_sequence_from_prompt, CharacterActionKind, CharacterActionSequence,
    CharacterActionStep, CompiledActionTimeline,
};
pub use core::contract::{
    migrate_universal_motion_json, validate_universal_motion_doc,
    validate_universal_motion_doc_with_registry, AttachmentSpec, CameraTrackingExtensionSpec,
    FacialExtensionSpec, FcurveChannelSpec, MocapExtensionSpec, MotionExtensionsSpec,
    PhysicsExtensionSpec, PhysicsMode, RigExtensionSpec, SecondaryExtensionSpec, TransformSpec,
    UniversalAction,
    UniversalActor, UniversalCamera, UniversalChannelTrack, UniversalDomain, UniversalKeyframe,
    UniversalMotionDoc, UniversalObject, UniversalTarget, UniversalTimelineItem,
    CURRENT_SCHEMA_VERSION, UNIVERSAL_MOTION_SCHEMA,
};
pub use core::coordinator::{
    coordinate_motion_claims, ArbitrationRecord, CoordinatedExecutionPlan, CoordinatorPassStage,
    JointGroup, KinematicsSource, MotionClaim, ScheduledMotionPass,
};
pub use core::effects::{
    composite_effects_rgba, eval_effect_at_time, evaluate_effect_stack, hash_effects_prefix,
    validate_effects, DeferredPassSpec, EffectExecutionStep, EffectMoves, EffectPrefixCache,
    EffectSpec, EffectStackEvaluation, EvaluatedEffectSample, PrefixCacheKey,
};
pub use core::forma_bridge::{collider_from_forma_mesh, rigid_body_from_forma_mesh};
pub use core::interaction::{
    evaluate_partner_handoff, resolve_local_anchor, AnchorKind, AttachmentEdge, AttachmentGraph,
    HandoffPhase, InteractionActionKind, InteractionEvent, PartnerHandoffSpec, PartnerHandoffState,
    ResolvedWorldTransform,
};
pub use core::interpolation::{
    correct_bezpart, eval_back_param, eval_bezier_segment_2d, eval_cubic_bezier, eval_ease,
    eval_elastic_param, eval_penner_ease, interpolate_catmull_rom_vec3,
    interpolate_keyframes_scalar, interpolate_keyframes_scalar_ex,
    interpolate_keyframes_wrapped_scalar, interpolate_transform3d, is_supported_ease,
    gaussian_smooth_at, normalize_keyframes, recompute_auto_handles, retime_monotonic_time,
    sample_arc_length_path, sample_time_clamped, slerp_shortest_path, tangent_to_yaw_deg,
    CycleRepeatMode, EasingDir, ExtrapolationMode, FcurveModifier, FcurveModifierEntry,
    FcurveSpec, FnGeneratorKind, HandleType, InterpMode, KeyframeType, NoiseBlendMode,
    PathSample, ScalarKeyframe, Transform3D,
};
pub use core::timeline::dope_ops::{
    active_camera_at, cycle_aware_lock, markers_from_words_json, retime_range_keys,
    shift_keys, snap_keys_to_frame, stagger_channels, KeyingSet, MarkerKind, TimelineMarker,
};
pub use core::timeline::curve_ops::{
    bake_fcurve_to_samples, bake_sound_to_fcurve, bake_sound_to_samples, clean_keyframes,
    equalize_handles, euler_discontinuity_filter, euler_discontinuity_filter_report,
    keys_to_samples, mirror_keys, samples_to_fcurve_spec, samples_to_keys, simplify_fcurve,
    sound_to_fcurve, smooth_keys, SoundToSamplesConfig,
};
pub use core::timeline::camera_solve::{
    bundle_adjust, mean_reprojection_error, solve_camera_pnp, triangulate_point, BundleAdjustmentConfig,
    CameraPose,
};
pub use core::timeline::driver_eval::{
    evaluate_all_drivers, evaluate_driver, evaluate_driver_expression, evaluate_scene_driver,
    resolve_driver_variables, DriverKind, DriverSpec, DriverVarBinding, DriverVarSource,
    DriverVariable, SceneDriverSpec, SceneEvalContext,
};
pub use core::timeline::mocap_import::{
    bvh_frame_positions, bvh_joint_names, bvh_to_scalar_tracks, parse_bvh, BvhClip, BvhJoint,
};
pub use core::timeline::tracking_solve::{
    autotrack_sequence, detect_corners, track_patch, track_sequence, FeatureTrack, GrayImage,
    TrackPoint, TrackingConfig,
};
pub use core::jolt_physics::{
    constraint_bodies, constraint_meta, mass_from_mesh, BodyCreationSettings, BroadPhaseLayer,
    BrokenConstraintEvent, CompoundChild, GroundState, JoltBody, JoltBodyId, JoltBodySnapshot,
    JoltCharacterVirtual, JoltConstraint, JoltContactManifold, JoltPhysicsSystem, JoltRagdoll,
    JoltShape, JoltWorldSnapshot, MotionType, PhysicsAdapter,
};
pub use core::kernel::{
    compose_hierarchy, evaluate_motion_op, KinematicChain, KinematicJoint, TransformState,
};
pub use core::motion_ir::{
    parse_universal_doc_to_ir, topo_sort_entities, MotionEntityIr, MotionIrProgram, MotionOpIr,
    MotionOpKind, SolverConfigIr, MOTION_GRAMMAR_SPEC,
};
pub use core::overlay::{
    auto_blend_transitions, bake_nla_to_action, evaluate_character_layer_stack,
    evaluate_nla_stack, evaluate_nla_timeline, extract_root_motion, AnimatedCurve, BlendMode,
    EvaluatedCharacterPose, LayerStage, MotionLayer, MotionPersonalitySpec, NlaBlendMode,
    NlaExtendMode, NlaMotionClip, NlaStack, NlaStrip, NlaStripKind, NlaTrack, RootMotionState,
};
pub use core::particles::{
    available_emitter_ids, evaluate_emitter_particles, extract_particle_render_instances,
    load_emitter_preset, resolve_multi_character_capsule_separation, validate_emitter_spec,
    CharacterCapsule, EmitterSourceShape, EmitterSpecV1, Particle3dSample, ParticleTextureSlots,
    ParticleRenderInstance, GRAVITY_Y, MAX_PARTICLES_3D,
};
pub use core::physics::{ClothSim, ContactEvent};
pub use core::sim::mesh_collider::MeshBvhCollider;
pub use core::sim::particle_hair::{
    build_hair_children, collide_hair_system_mesh_bvh, emit_hair_roots, generate_hair_system,
    hair_params_from_spring_bone, push_point_out_of_colliders, step_hair_system,
    step_hair_system_xpbd, step_hair_system_xpbd_with_mesh_colliders, HairDistribution,
    HairEmitterSpec, HairSimParams, HairStrand, HairSystem, HairVolumeGrid,
};
pub use core::sim::pointcache::{
    frame_from_cloth, frame_from_named_series, frame_from_particles, series_from_rigid_transforms,
    CacheExtrapolation, PointCache, PointCacheFrame, PointCacheSet,
};
pub use core::sim::force_fields::{
    eval_force_field, eval_force_fields, falloff_func, EffectedPoint, FieldFalloff, FieldShape,
    ForceFieldKind, ForceFieldSpec, TextureMode, ZDir,
};
pub use core::sim::boids::{
    BoidAgent, BoidMode, BoidRule, BoidSettings, BoidSystem, RulesetType,
};
pub use core::sim::particle_sim::{
    morph_keyed_samples, CollisionMode, ParticleSim, ParticleSimConfig, ParticleState,
    RotationMode, SphFluid,
};
pub use core::sim::softbody::{BodySpring, SoftBody, SoftBodyConfig, SpringKind};
pub use core::sim::fracture::{glue_fragments, voronoi_fracture, FractureResult};
pub use core::sim::secondary_particles::{SecondaryConfig, SecondaryKind, SecondaryParticle, SecondarySystem};
pub use core::sim::fluid_liquid::{
    FlowSource, GuideVolume, LiquidConfig, LiquidParticle, LiquidSim, LiquidTransferMode, SolidShape,
};
pub use core::sim::dynamicpaint::{
    dp_blend_colors, dp_mix_colors, dp_value_dissolve, BrushConfig, BrushSourceKind, CanvasSlotConfig,
    CanvasSurfaceKind, DynamicPaintCanvas, WaveBrushMode,
};
pub use core::sim::ocean::{
    displace_mesh_by_ocean_frame, ocean_spectrum, wave_modifier_amplitude, OceanConfig, OceanFrame,
    OceanSim, OceanSpectrumKind, WaveModifierConfig,
};
pub use core::registry::{
    ChannelDomainMeta, ChannelEvaluatorFn, ChannelMeta, ChannelRegistry, ChannelValueType,
    CustomBoneBinding,
};
pub use core::runtime::{
    domain_summary, evaluate_universal_motion_json, CameraDomainEvaluator, DomainEvalContext,
    DomainEvaluator, DomainFrameOutput, Motion2dDomainEvaluator, ObjectDomainEvaluator,
    RigDomainEvaluator, UniversalFrameSnapshot, UniversalMotionRuntime,
};
pub use core::secondary_physics::{
    angular_omega, angular_window_taper, angular_zeta, evaluate_ballistic_jump,
    evaluate_stateless_spring, evaluate_vrm_spring_bone_tip, push_spring_tip_out_of_colliders,
    step_angular_pendulum_substeps, volume_preserving_squash, AngularPendulumState,
    BallisticJumpSample, SpringBoneCollider, SpringBoneJointParams, SpringParams, GRAVITY_M_S2,
};
pub use core::visual_effects::{composite_runtime_effects_rgba, composite_visual_effects_rgba};
pub use core::volume_sim::{VolumeEmitter, VolumeGrid3D, VolumeSimConfig};
pub use core::world::{SimulationWorld, WorldSnapshot};
pub use core::xpbd_softbody::{
    apply_pose_driven_cloth_folds_to_buffers, evaluate_xpbd_strand_chain, PoseClothFoldParams,
    XpbdCapsuleCollider, XpbdDihedralBendConstraint, XpbdEdgeConstraint, XpbdLraConstraint,
    XpbdSkinBackstop, XpbdSoftBody, XpbdSoftBodyConfig, XpbdSphereCollider, XpbdStrandParams,
};
