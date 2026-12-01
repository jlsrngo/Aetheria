//! Aetheria Universal Motion Runtime & Contract (`aetheria-motion`).
//!
//! Pure-CPU, domain-agnostic motion engine decoupled from `aetheria-rig` so one
//! Universal Motion JSON drives Rig (3D/2.5D), Objects, Cameras, and 2D/HTML/SVG/Text/Shape/Effects.

pub mod contract;
pub mod effects;
pub mod interaction;
pub mod interpolation;
pub mod overlay;
pub mod registry;
pub mod runtime;

pub use contract::{
    migrate_universal_motion_json, validate_universal_motion_doc, AttachmentSpec, TransformSpec,
    UniversalAction, UniversalActor, UniversalCamera, UniversalChannelTrack, UniversalDomain,
    UniversalKeyframe, UniversalMotionDoc, UniversalObject, UniversalTarget,
    UniversalTimelineItem, CURRENT_SCHEMA_VERSION, UNIVERSAL_MOTION_SCHEMA,
};
pub use effects::{
    composite_effects_rgba, eval_effect_at_time, evaluate_effect_stack, hash_effects_prefix,
    validate_effects, DeferredPassSpec, EffectExecutionStep, EffectMoves, EffectPrefixCache,
    EffectSpec, EffectStackEvaluation, EvaluatedEffectSample, PrefixCacheKey,
};
pub use interaction::{
    resolve_local_anchor, AnchorKind, AttachmentEdge, AttachmentGraph, InteractionActionKind,
    InteractionEvent, ResolvedWorldTransform,
};
pub use interpolation::{
    eval_cubic_bezier, eval_ease, eval_penner_ease, interpolate_catmull_rom_vec3,
    interpolate_keyframes_scalar, interpolate_transform3d, normalize_keyframes,
    sample_time_clamped, slerp_shortest_path, ScalarKeyframe, Transform3D,
};
pub use overlay::{
    evaluate_character_layer_stack, BlendMode, EvaluatedCharacterPose, LayerStage, MotionLayer,
    RootMotionState,
};
pub use registry::{
    ChannelDomainMeta, ChannelEvaluatorFn, ChannelMeta, ChannelRegistry, ChannelValueType,
};
pub use runtime::{
    CameraDomainEvaluator, DomainEvalContext, DomainEvaluator, DomainFrameOutput,
    Motion2dDomainEvaluator, ObjectDomainEvaluator, RigDomainEvaluator, UniversalFrameSnapshot,
    UniversalMotionRuntime,
};
