//! Dynamic-topology sculpt support (`geometry::core::dyntopo`, roadmap M28).
//!
//! Blender dyntopo retessellates continuously while sculpting so detail can be added
//! anywhere. This module provides the deterministic core of that workflow on top of the
//! existing sculpt deformers: detect over-long edges inside a brush region after a
//! stroke, then retessellate the sculpted result with the voxel remesher at the target
//! edge resolution (displacement is preserved because remeshing runs on sculpted verts).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::core::math::Vec3;
use crate::core::mesh::PolyMesh;
use crate::core::shaping::deform::{deform_sculpt, SculptMode};
use crate::core::shaping::remesh::remesh_voxel;

/// Retessellation target for dyntopo strokes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DyntopoSettings {
    /// Retessellate when an edge inside the brush region exceeds this length.
    pub max_edge_length: f64,
    /// Voxel size for the retessellation remesh (clamped to `max_edge_length`).
    pub voxel_size: f64,
}

impl Default for DyntopoSettings {
    fn default() -> Self {
        Self {
            max_edge_length: 0.5,
            voxel_size: 0.35,
        }
    }
}

fn collect_edges(mesh: &PolyMesh) -> Vec<(usize, usize)> {
    let mut edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for face in &mesh.faces {
        let n = face.verts.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % n];
            if a != b {
                edges.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
    edges.into_iter().collect()
}

/// Longest edge with both endpoints inside `radius` of `center` (whole mesh when `radius` is infinite).
pub fn longest_edge_in_region(mesh: &PolyMesh, center: Vec3, radius: f64) -> f64 {
    let mut longest = 0.0f64;
    for (a, b) in collect_edges(mesh) {
        let (va, vb) = (mesh.verts[a], mesh.verts[b]);
        if (va - center).len() <= radius && (vb - center).len() <= radius {
            longest = longest.max((vb - va).len());
        }
    }
    longest
}

/// Splits every edge longer than `max_edge_length` (both endpoints within `radius` of
/// `center`) by inserting its midpoint into adjacent face loops. Local retessellation
/// that preserves the sculpted surface exactly along split edges.
pub fn split_long_edges(
    mesh: &PolyMesh,
    center: Vec3,
    radius: f64,
    max_edge_length: f64,
    op_id: u32,
) -> PolyMesh {
    let mut midpoints: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut verts = mesh.verts.clone();
    for (a, b) in collect_edges(mesh) {
        let (va, vb) = (mesh.verts[a], mesh.verts[b]);
        if (va - center).len() <= radius
            && (vb - center).len() <= radius
            && (vb - va).len() > max_edge_length
        {
            midpoints.insert((a, b), verts.len());
            verts.push((va + vb) * 0.5);
        }
    }
    let mut out = mesh.clone();
    out.verts = verts;
    out.faces.clear();
    for face in &mesh.faces {
        let m = face.verts.len();
        let mut new_verts = Vec::with_capacity(m);
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            new_verts.push(a);
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(&mid) = midpoints.get(&key) {
                new_verts.push(mid);
            }
        }
        let mut nf = face.clone();
        nf.verts = new_verts.into_iter().collect::<smallvec::SmallVec<[usize; 4]>>();
        nf.op_id = op_id;
        out.faces.push(nf);
    }
    out
}

/// Whether any edge in the region exceeds `settings.max_edge_length`.
pub fn needs_retessellation(
    mesh: &PolyMesh,
    center: Vec3,
    radius: f64,
    settings: &DyntopoSettings,
) -> bool {
    longest_edge_in_region(mesh, center, radius) > settings.max_edge_length
}

/// Retessellates `mesh` when it has over-long edges anywhere; otherwise returns a clone.
pub fn dyntopo_retessellate(
    mesh: &PolyMesh,
    settings: &DyntopoSettings,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] dyntopo: empty mesh".into());
    }
    if !(settings.max_edge_length > 0.0 && settings.max_edge_length.is_finite())
        || !(settings.voxel_size > 0.0 && settings.voxel_size.is_finite())
    {
        return Err("[CHECK] dyntopo: edge length and voxel size must be positive and finite".into());
    }
    let center = mesh
        .verts
        .iter()
        .fold(Vec3::new(0.0, 0.0, 0.0), |acc, v| acc + *v)
        * (1.0 / mesh.verts.len() as f64);
    if !needs_retessellation(mesh, center, f64::INFINITY, settings) {
        return Ok(mesh.clone());
    }
    let voxel = settings.voxel_size.min(settings.max_edge_length);
    remesh_voxel(mesh, voxel, op_id)
}

/// One dyntopo sculpt stroke: apply the sculpt deformer, then retessellate when the
/// brush region ended up with over-long edges. Returns `(result_mesh, retessellated)`.
pub fn sculpt_dyntopo(
    mesh: &PolyMesh,
    mode: SculptMode,
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    settings: &DyntopoSettings,
    op_id: u32,
) -> Result<(PolyMesh, bool), String> {
    let mut current = deform_sculpt(mesh, mode, center, radius, strength, dir, 0, op_id)?;
    // First try local edge splits (exact surface preservation), voxel-remesh only as fallback.
    let mut did_split = false;
    for _ in 0..6 {
        if !needs_retessellation(&current, center, radius, settings) {
            break;
        }
        current = split_long_edges(&current, center, radius, settings.max_edge_length, op_id);
        did_split = true;
    }
    if needs_retessellation(&current, center, radius, settings) {
        Ok((dyntopo_retessellate(&current, settings, op_id)?, true))
    } else {
        Ok((current, did_split))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::primitives::{make_box, make_sphere};

    fn bounds(mesh: &PolyMesh) -> (Vec3, Vec3) {
        let mut min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for v in &mesh.verts {
            min.x = min.x.min(v.x);
            min.y = min.y.min(v.y);
            min.z = min.z.min(v.z);
            max.x = max.x.max(v.x);
            max.y = max.y.max(v.y);
            max.z = max.z.max(v.z);
        }
        (min, max)
    }

    #[test]
    fn coarse_mesh_needs_retessellation_and_gains_detail() {
        let coarse = make_box(4.0, 4.0, 4.0, 1);
        let center = Vec3::new(0.0, 2.0, 0.0);
        let settings = DyntopoSettings {
            max_edge_length: 0.5,
            voxel_size: 0.35,
        };
        assert!(needs_retessellation(&coarse, center, 10.0, &settings));

        let (sculpted, retessellated) = sculpt_dyntopo(
            &coarse,
            SculptMode::Grab,
            center,
            3.0,
            0.5,
            Vec3::new(0.0, 1.0, 0.0),
            &settings,
            2,
        )
        .unwrap();
        assert!(retessellated, "coarse box stroke must trigger retessellation");
        assert!(
            sculpted.verts.len() > coarse.verts.len() * 4,
            "retessellated verts {} vs coarse {}",
            sculpted.verts.len(),
            coarse.verts.len()
        );
        let (mn, mx) = bounds(&sculpted);
        // Pull +Y by stroke strength in the top region; overall extent stays near the box.
        assert!(mx.y > 2.0, "grab must lift the top: max y={}", mx.y);
        assert!(mn.y > -2.6 && mx.x < 2.6 && mn.x > -2.6);
    }

    #[test]
    fn fine_mesh_skips_retessellation() {
        let fine = make_sphere(1.0, 48, 24, 1);
        let settings = DyntopoSettings {
            max_edge_length: 0.5,
            voxel_size: 0.35,
        };
        let center = Vec3::new(0.0, 1.0, 0.0);
        assert!(!needs_retessellation(&fine, center, 10.0, &settings));
        let out = dyntopo_retessellate(&fine, &settings, 2).unwrap();
        assert_eq!(out.verts.len(), fine.verts.len(), "no-op retessellation returns a clone");

        assert!(dyntopo_retessellate(&PolyMesh::new(), &settings, 1).is_err());
        assert!(dyntopo_retessellate(
            &fine,
            &DyntopoSettings { max_edge_length: 0.0, voxel_size: 0.1 },
            1
        )
        .is_err());
    }
}
