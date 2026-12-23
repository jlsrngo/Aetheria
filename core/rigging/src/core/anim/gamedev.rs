
use crate::core::d2::math::Vec2;
use crate::core::d2::Mesh2D;
use crate::core::math::{Quat, Vec3};
use crate::core::mesh::TriMesh;
use crate::core::rig::LinkId;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Socket3D {
    pub name: String,
    pub parent: LinkId,
    pub local_offset: Vec3,
    pub local_rot: Quat,
    pub scale: Vec3,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Socket2D {
    pub name: String,
    pub parent: LinkId,
    pub local_offset: Vec2,
    pub local_angle: f64,
    pub scale: Vec2,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnimEvent {
    pub time: f64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HitboxKind {
    #[default]
    Hitbox,
    Hurtbox,
    IFrame,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HitboxWindow3D {
    pub name: String,
    pub bone: LinkId,
    pub start_time: f64,
    pub end_time: f64,
    pub local_offset: Vec3,
    pub radius: f64,
    pub damage: f64,
    pub kind: HitboxKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HitboxWindow2D {
    pub name: String,
    pub bone: LinkId,
    pub start_time: f64,
    pub end_time: f64,
    pub local_offset: Vec2,
    pub radius: f64,
    pub damage: f64,
    pub kind: HitboxKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlotSwap2D {
    pub time: f64,
    pub slot: String,
    pub attachment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmearArc2D {
    pub name: String,
    pub bone: LinkId,
    pub start_time: f64,
    pub end_time: f64,
    pub base_local: Vec2,
    pub tip_local: Vec2,
    pub color: [f32; 4],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmearArc3D {
    pub name: String,
    pub bone: LinkId,
    pub start_time: f64,
    pub end_time: f64,
    pub base_local: Vec3,
    pub tip_local: Vec3,
    pub color: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RootMotionMode {
    #[default]
    None,
    InPlace,
    Extract,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EquippedProp3D {
    pub name: String,
    pub socket_name: String,
    pub parent: LinkId,
    pub local_offset: Vec3,
    pub local_rot: Quat,
    #[serde(skip)]
    pub mesh: Arc<TriMesh>,
    pub base_local: Vec3,
    pub tip_local: Vec3,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offhand_grip_local: Option<Vec3>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EquippedProp2D {
    pub name: String,
    pub socket_name: String,
    pub parent: LinkId,
    pub local_offset: Vec2,
    pub local_angle: f64,
    #[serde(skip)]
    pub mesh: Arc<Mesh2D>,
    pub base_local: Vec2,
    pub tip_local: Vec2,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offhand_grip_local: Option<Vec2>,
    pub z_order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateNodeSpec {
    pub name: String,
    pub clip_name: String,
    pub looped: bool,
    pub position: [f32; 2],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateTransitionSpec {
    pub from: String,
    pub to: String,
    pub blend_s: f64,
    pub condition: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_time: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateMachineSpec {
    pub name: String,
    pub entry_state: String,
    pub states: Vec<StateNodeSpec>,
    pub transitions: Vec<StateTransitionSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FacialTrack {
    pub blink_weights: Vec<f32>,
    pub jaw_open: Vec<f32>,
    pub mouth_smile: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub visemes: Vec<String>,
}
