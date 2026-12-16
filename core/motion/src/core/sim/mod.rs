//! Motion Simulation — JoltPhysics rigid bodies, XPBD cloth/strands, secondary springs,
//! Eulerian smoke/fluid volumes, stylized particles, and Forma collider bridging.

pub mod boids;
pub mod force_fields;
pub mod fracture;
pub mod dynamicpaint;
pub mod fluid_liquid;
pub mod secondary_particles;
pub mod ocean;
pub mod forma_bridge;
pub mod jolt_physics;
pub(crate) mod marching_cubes;
pub mod mesh_collider;
pub mod particles;
pub(crate) mod pcg;
pub mod particle_hair;
pub mod particle_sim;
pub mod physics;
pub mod pointcache;
pub mod secondary_physics;
pub mod softbody;
pub mod volume_sim;
pub mod xpbd_softbody;
