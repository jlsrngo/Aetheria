//! Rig Graph — compositional rig DAG (`RigGraph`/`RigSystem`), skeleton FK, body colliders,
//! transactional state, low-level f64 math/mesh primitives, and the Forma<->rig bridge.

pub mod bbone;
pub mod bridge;
pub mod colliders;
pub mod math;
pub mod mesh;
pub mod rig;
pub mod rig_scene;
pub mod skeleton;
pub mod picking;
pub mod pose_library;
pub mod tx;
pub mod widgets;
