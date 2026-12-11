//! Quad valence regularity diagnostics.
use crate::mesh::Mesh;

use super::field::edge_key_u64;
use super::types::QuadReport;

/// Summary of quad-mesh pole regularity (MIT/Apache pure-Rust diagnostic).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QuadValenceStats {
    pub interior_verts: usize,
    pub regular_4_verts: usize,
    pub pole_3_or_5_verts: usize,
    pub extreme_pole_verts: usize,
}

/// Computes vertex valence regularity metrics across an extracted quad topology (`QuadReport`).
pub fn count_quad_valence_stats(mesh: &Mesh, qr: &QuadReport) -> QuadValenceStats {
    let nv = mesh.verts.len();
    let mut deg = vec![0usize; nv];
    let mut is_edge_cnt: std::collections::HashMap<u64, usize> = std::collections::HashMap::new();
    for q in &qr.quads {
        for k in 0..4 {
            let u = q.verts[k];
            let v = q.verts[(k + 1) & 3];
            *is_edge_cnt.entry(edge_key_u64(u, v)).or_insert(0) += 1;
        }
    }
    let mut boundary_v = vec![false; nv];
    for (&ek, &cnt) in &is_edge_cnt {
        let u = (ek >> 32) as usize;
        let v = (ek & 0xFFFF_FFFF) as usize;
        if u < nv {
            deg[u] += 1;
        }
        if v < nv {
            deg[v] += 1;
        }
        if cnt == 1 {
            if u < nv {
                boundary_v[u] = true;
            }
            if v < nv {
                boundary_v[v] = true;
            }
        }
    }
    let mut stats = QuadValenceStats::default();
    for v in 0..nv {
        if deg[v] == 0 || boundary_v[v] {
            continue;
        }
        stats.interior_verts += 1;
        if deg[v] == 4 {
            stats.regular_4_verts += 1;
        } else if deg[v] == 3 || deg[v] == 5 {
            stats.pole_3_or_5_verts += 1;
        } else {
            stats.extreme_pole_verts += 1;
        }
    }
    stats
}
