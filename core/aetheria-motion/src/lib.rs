//! Aetheria Universal Motion Runtime & Contract (`aetheria-motion`).
//!
//! Pure-CPU, domain-agnostic motion engine decoupled from `aetheria-rig` so one
//! Universal Motion JSON drives Rig (3D/2.5D), Objects, Cameras, and 2D/HTML/SVG/Text/Shape/Effects.

pub mod contract;
pub mod coordinator;
pub mod effects;
pub mod interaction;
pub mod interpolation;
pub mod overlay;
pub mod registry;
pub mod runtime;
pub mod visual_effects;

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
pub use visual_effects::{composite_runtime_effects_rgba, composite_visual_effects_rgba};
pub use interaction::{
    evaluate_partner_handoff, resolve_local_anchor, AnchorKind, AttachmentEdge, AttachmentGraph,
    HandoffPhase, InteractionActionKind, InteractionEvent, PartnerHandoffSpec,
    PartnerHandoffState, ResolvedWorldTransform,
};
pub use interpolation::{
    eval_cubic_bezier, eval_ease, eval_penner_ease, interpolate_catmull_rom_vec3,
    interpolate_keyframes_scalar, interpolate_keyframes_wrapped_scalar, interpolate_transform3d,
    is_supported_ease, normalize_keyframes, retime_monotonic_time, sample_arc_length_path,
    sample_time_clamped, slerp_shortest_path, tangent_to_yaw_deg, PathSample, ScalarKeyframe,
    Transform3D,
};
pub use overlay::{
    evaluate_character_layer_stack, BlendMode, EvaluatedCharacterPose, LayerStage, MotionLayer,
    MotionPersonalitySpec, RootMotionState,
};
pub use registry::{
    ChannelDomainMeta, ChannelEvaluatorFn, ChannelMeta, ChannelRegistry, ChannelValueType,
    CustomBoneBinding,
};
pub use runtime::{
    CameraDomainEvaluator, DomainEvalContext, DomainEvaluator, DomainFrameOutput,
    Motion2dDomainEvaluator, ObjectDomainEvaluator, RigDomainEvaluator, UniversalFrameSnapshot,
    UniversalMotionRuntime,
};
