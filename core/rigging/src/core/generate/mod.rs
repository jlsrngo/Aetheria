//! Rig generation (kernel parity K-RIG18: minimal Rigify-style generator).

pub mod rigify;

pub use rigify::{
    apply_ik_fk_switch, generate_rigify, RigifyOutput, RigifyWidgetSpec, WidgetKind,
};
