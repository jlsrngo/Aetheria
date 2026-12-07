//! Prompt 31 — Enhanced Forma Kernel Profile & Overlay Modules (`core/forma-core/src/enhanced/`).
//!
//! Pure-CPU, deterministic, WASM-safe algorithmic upgrades that keep the Forma-Pipe / Forma-Lang
//! language, GBNF grammar, and `KernelProfile::Upstream` outputs 100% bit-identical.

pub mod boolean;
pub mod bvh;
pub mod loft;
pub mod quality;
pub mod remesh;
pub mod repair;
pub mod sdf;
pub mod sheet;
pub mod surface_signals;
pub mod surface_view;
pub mod surfaces;
pub mod sweep;
pub mod tangents;
pub mod transfer;
pub mod uv_gbuffer;

use crate::mesh::PolyMesh;
use serde::{Deserialize, Serialize};

/// Selects between bit-identical upstream algorithms (`Upstream`) and enhanced algorithms (`Enhanced`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum KernelProfile {
    /// Bit-identical to upstream Forma Core (default for `Scene::new()` and parity tests).
    #[default]
    Upstream,
    /// Enhanced internal algorithms (monotone cubic loft, bicubic sheet, dual-contouring remesh).
    Enhanced,
}

/// Adaptive face budget cap (Prompt 31 D3): `min(max_faces_per_part, 4 * upstream_faces)`.
pub fn adaptive_face_budget(upstream_faces: usize, max_faces_per_part: usize) -> usize {
    let four_x = upstream_faces.saturating_mul(4).max(64);
    max_faces_per_part.min(four_x)
}

/// Deterministic FNV-1a 64-bit hash over vertex coordinates (IEEE-754 bits), face indices, and tags.
pub fn mesh_deterministic_hash(m: &PolyMesh) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x100000001b3);
        }
    };
    mix(&mut h, &(m.verts.len() as u64).to_le_bytes());
    for v in &m.verts {
        // Normalize -0.0 to +0.0 for cross-platform bit determinism
        let x = if v.x == 0.0 { 0.0f64 } else { v.x };
        let y = if v.y == 0.0 { 0.0f64 } else { v.y };
        let z = if v.z == 0.0 { 0.0f64 } else { v.z };
        mix(&mut h, &x.to_bits().to_le_bytes());
        mix(&mut h, &y.to_bits().to_le_bytes());
        mix(&mut h, &z.to_bits().to_le_bytes());
    }
    mix(&mut h, &(m.faces.len() as u64).to_le_bytes());
    for f in &m.faces {
        mix(&mut h, &(f.verts.len() as u64).to_le_bytes());
        for &vi in &f.verts {
            mix(&mut h, &(vi as u64).to_le_bytes());
        }
        mix(&mut h, &(f.tags.len() as u64).to_le_bytes());
        for t in &f.tags {
            mix(&mut h, t.as_bytes());
            mix(&mut h, &[0xff]);
        }
    }
    h
}
