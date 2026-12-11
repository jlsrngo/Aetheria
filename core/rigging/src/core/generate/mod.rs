//! Rig generation (kernel parity K-RIG18: minimal Rigify-style generator).

pub mod catalog;
pub mod rigify;

pub use catalog::{
    add_limb_feature, add_spine_head_feature, build_metarig, metarig_catalog, tag_metarig_bones,
};
pub use rigify::{
    apply_ik_fk_switch, generate_rigify, RigifyOutput, RigifyWidgetSpec, WidgetKind,
};
