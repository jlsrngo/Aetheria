//! Aetheria Universal Motion Runtime & Contract (`aetheria-motion`).
//!
//! Pure-CPU, domain-agnostic motion engine decoupled from `aetheria-render` so one
//! Universal Motion JSON drives Rig (3D/2.5D), Objects, Cameras, and 2D/HTML/SVG/Text/Shape/Effects.

pub mod character_actions;
pub mod contract;
pub mod coordinator;
pub mod effects;
pub mod forma_bridge;
pub mod interaction;
pub mod interpolation;
pub mod jolt_physics;
pub mod kernel;
pub mod lang;
pub mod motion_ir;
pub mod overlay;
pub mod particles;
pub mod physics;
pub mod registry;
pub mod runtime;
pub mod secondary_physics;
pub mod visual_effects;
pub mod world;
pub mod xpbd_softbody;

pub use character_actions::{
    compile_character_action_sequence, parse_action_sequence_from_prompt, CharacterActionKind,
    CharacterActionSequence, CharacterActionStep, CompiledActionTimeline,
};
pub use contract::{
    migrate_universal_motion_json, validate_universal_motion_doc,
    validate_universal_motion_doc_with_registry, AttachmentSpec, CameraTrackingExtensionSpec,
    FacialExtensionSpec, MocapExtensionSpec, MotionExtensionsSpec, PhysicsExtensionSpec,
    PhysicsMode, RigExtensionSpec, SecondaryExtensionSpec, TransformSpec, UniversalAction,
    UniversalActor, UniversalCamera, UniversalChannelTrack, UniversalDomain, UniversalKeyframe,
    UniversalMotionDoc, UniversalObject, UniversalTarget, UniversalTimelineItem,
    CURRENT_SCHEMA_VERSION, UNIVERSAL_MOTION_SCHEMA,
};
pub use coordinator::{
    coordinate_motion_claims, ArbitrationRecord, CoordinatedExecutionPlan, CoordinatorPassStage,
    JointGroup, KinematicsSource, MotionClaim, ScheduledMotionPass,
};
pub use effects::{
    composite_effects_rgba, eval_effect_at_time, evaluate_effect_stack, hash_effects_prefix,
    validate_effects, DeferredPassSpec, EffectExecutionStep, EffectMoves, EffectPrefixCache,
    EffectSpec, EffectStackEvaluation, EvaluatedEffectSample, PrefixCacheKey,
};
pub use forma_bridge::{collider_from_forma_mesh, rigid_body_from_forma_mesh};
pub use interaction::{
    evaluate_partner_handoff, resolve_local_anchor, AnchorKind, AttachmentEdge, AttachmentGraph,
    HandoffPhase, InteractionActionKind, InteractionEvent, PartnerHandoffSpec, PartnerHandoffState,
    ResolvedWorldTransform,
};
pub use interpolation::{
    eval_cubic_bezier, eval_ease, eval_penner_ease, interpolate_catmull_rom_vec3,
    interpolate_keyframes_scalar, interpolate_keyframes_wrapped_scalar, interpolate_transform3d,
    is_supported_ease, normalize_keyframes, retime_monotonic_time, sample_arc_length_path,
    sample_time_clamped, slerp_shortest_path, tangent_to_yaw_deg, PathSample, ScalarKeyframe,
    Transform3D,
};
pub use jolt_physics::{
    BodyCreationSettings, BroadPhaseLayer, GroundState, JoltBody, JoltBodyId,
    JoltCharacterVirtual, JoltConstraint, JoltContactManifold, JoltPhysicsSystem, JoltRagdoll,
    JoltShape, MotionType, PhysicsAdapter,
};
pub use kernel::{
    compose_hierarchy, evaluate_motion_op, KinematicChain, KinematicJoint, TransformState,
};
pub use motion_ir::{
    parse_universal_doc_to_ir, topo_sort_entities, MotionEntityIr, MotionIrProgram, MotionOpIr,
    MotionOpKind, SolverConfigIr, MOTION_GRAMMAR_SPEC,
};
pub use overlay::{
    evaluate_character_layer_stack, evaluate_nla_timeline, extract_root_motion, BlendMode,
    EvaluatedCharacterPose, LayerStage, MotionLayer, MotionPersonalitySpec, NlaMotionClip,
    RootMotionState,
};
pub use particles::{
    available_emitter_ids, evaluate_emitter_particles, extract_particle_render_instances,
    load_emitter_preset, resolve_multi_character_capsule_separation, validate_emitter_spec,
    CharacterCapsule, EmitterSourceShape, EmitterSpecV1, Particle3dSample,
    ParticleRenderInstance, GRAVITY_Y, MAX_PARTICLES_3D,
};
pub use physics::{ClothSim, ContactEvent};
pub use registry::{
    ChannelDomainMeta, ChannelEvaluatorFn, ChannelMeta, ChannelRegistry, ChannelValueType,
    CustomBoneBinding,
};
pub use runtime::{
    domain_summary, evaluate_universal_motion_json, CameraDomainEvaluator, DomainEvalContext,
    DomainEvaluator, DomainFrameOutput, Motion2dDomainEvaluator, ObjectDomainEvaluator,
    RigDomainEvaluator, UniversalFrameSnapshot, UniversalMotionRuntime,
};
pub use secondary_physics::{
    angular_omega, angular_window_taper, angular_zeta, evaluate_ballistic_jump,
    evaluate_stateless_spring, evaluate_vrm_spring_bone_tip, push_spring_tip_out_of_colliders,
    step_angular_pendulum_substeps, volume_preserving_squash, AngularPendulumState,
    BallisticJumpSample, SpringBoneCollider, SpringBoneJointParams, SpringParams, GRAVITY_M_S2,
};
pub use visual_effects::{composite_runtime_effects_rgba, composite_visual_effects_rgba};
pub use world::{SimulationWorld, WorldSnapshot};
pub use xpbd_softbody::{
    apply_pose_driven_cloth_folds_to_buffers, evaluate_xpbd_strand_chain, PoseClothFoldParams,
    XpbdCapsuleCollider, XpbdDihedralBendConstraint, XpbdEdgeConstraint, XpbdLraConstraint,
    XpbdSkinBackstop, XpbdSoftBody, XpbdSoftBodyConfig, XpbdSphereCollider, XpbdStrandParams,
};
