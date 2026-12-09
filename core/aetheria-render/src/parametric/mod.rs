//! Canonical Geometry & Mesh-Conditioning Bridges (`forma_bridge` & `hullyeah_bridge`).
//!
//! All 3D geometry construction is strictly owned by Sculta/Forma (`forma-core`/`forma-lang`)
//! planned via Construction IR; Hullyeah (`hullyeah-core`) strictly performs mesh conditioning.

pub mod forma_bridge;
pub mod hullyeah_bridge;
