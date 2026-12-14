//! Official 6-Engine Adapters & GLB I/O (`crate::bridges`).
//!
//! Keeps `aetheria-render` 100% pure GPU rendering (zero domain-kernel dependencies),
//! while `aetheria-engine` owns all adapters connecting the 6 core engines:
//! - `forma_bridge`: Sculta / Forma geometry (`forma-core`, `forma-lang`, `forma-print`)
//! - `hullyeah_bridge`: Hullyeah mesh conditioning (`hullyeah-core`)
//! - `rig_core_bridge`: BoneDry / Rig Core skinning & arbitrary-rig GLB export
//! - `jolteon_bridge`: Jolteon BVH4 spatial ray-picking & offline CPU OpenPBR oracle
//! - `glb_reader`: Pure glTF 2.0 `.glb` reader for export roundtrip verification

pub mod forma_bridge;
pub mod glb_reader;
pub mod hullyeah_bridge;
pub mod jolteon_bridge;
pub mod rig2d_bridge;
pub mod rig_core_bridge;
