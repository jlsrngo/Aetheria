//! Watertight topological & geometric modeling operations operating via semantic selectors.
//! Includes: extrude, inset, bevel (exact circular/chamfer fillets + general polyhedral bevel),
//! Catmull-Clark subdivision, shell/hollow, mirror, linear/radial/grid arrays, and relational placement.

use crate::analytic::{AnalyticSurface, SurfaceRef};
use crate::boolean::{boolean_op, BoolOp};
use crate::curves::{
    make_extrude_2d_with_holes, poly_area_2d, segs_properly_intersect,
    triangulate_polygon_with_holes_2d,
};
use crate::invariants::MeshInvariants;
use crate::math::Vec3;
use crate::mesh::{edge_key, Face, PolyMesh};
use crate::primitives::make_extrude_2d;
use crate::selector::{EdgeSelector, FaceSelector};
use smallvec::{smallvec, SmallVec};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::f64::consts::PI;

pub mod bevel;
pub mod decimate;
pub mod extrude;
pub mod inset;
pub mod mirror_array;
pub mod smooth_repair;
pub mod subsurf;
pub mod vcolor;
pub use bevel::{bevel_edges, bevel_edges_with_warning};
pub use decimate::decimate_mesh;
pub use extrude::extrude_faces;
pub use inset::inset_faces;
pub use mirror_array::{
    array_linear, array_linear_bounded, array_radial, array_radial_ex, array_radial_ex_bounded,
    array_radial_with_radius, mirror_mesh,
};
pub use smooth_repair::{bridge_face_loops, repair_mesh, taubin_smooth_in_place};
pub use subsurf::{shell_solid, subsurf_catmull_clark, subsurf_catmull_clark_creased};
pub use vcolor::{op_vcolor, VColorParams};
pub mod cleanup;
pub mod connect;
pub mod convert;
pub mod create;
pub mod edge_ops;
pub mod transform_verts;

pub use cleanup::{
    fill_attribute_alpha, flip_faces, recalc_outside_normals, remove_doubles, smooth_laplacian_verts,
};
pub use connect::{
    connect_concave, connect_nonplanar, connect_pair, connect_verts,
    curve_edge_loops_between_selected, edgenet_faces, fill_edgeloop,
};
pub use convert::{
    mesh_convert, triangulate_faces, triangulate_faces_with_method, unsubdivide_faces,
};
pub use create::{create_geometry, dupe_faces, fill_grid, hull_verts, primitive_mesh};
pub use edge_ops::{
    beautify_faces, edge_loop_from_edge, rotate_edges, split_edges, subdivide_edgering,
    wireframe_faces,
};
pub use transform_verts::{
    circularize_verts, fit_edge_loops_to_annotation, flatten_verts, offset_edgeloops, planar_faces,
    relax_edge_loops, space_edge_loops_evenly,
};

/// Center calculation mode for [`poke_faces_with_mode`]
/// (Blender BMesh `poke` center modes, `BM_face_calc_center_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PokeCenterMode {
    /// Average of the face vertices (`BM_face_calc_center_median`).
    #[default]
    Median,
    /// Average weighted by the lengths of the two incident face edges per
    /// vertex (`BM_face_calc_center_median_weighted`).
    MedianWeighted,
    /// Midpoint of the face vertices' axis-aligned bounding box
    /// (`BM_face_calc_center_bounds`).
    Bounds,
}

/// Pokes selected faces around a new center vertex (Blender BMesh `poke` operator).
/// Equivalent to `poke_faces_with_mode(.., Median, false, 0.0, ..)`.
pub fn poke_faces(mesh: &PolyMesh, sel: &FaceSelector, op_id: u32) -> Result<PolyMesh, String> {
    poke_faces_with_mode(mesh, sel, PokeCenterMode::Median, false, 0.0, op_id)
}

/// Pokes selected faces around a new center vertex computed per `center_mode`,
/// displaced along the face normal by `offset` (scaled by the average
/// center-to-vertex distance when `use_relative_offset` is set, matching
/// Blender BMesh `poke` semantics).
pub fn poke_faces_with_mode(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    center_mode: PokeCenterMode,
    use_relative_offset: bool,
    offset: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !offset.is_finite() {
        return Err(format!("poke: offset must be finite (got {offset})"));
    }
    let selected: std::collections::BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let mut new_faces = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        if !selected.contains(&fi) {
            new_faces.push(face.clone());
            continue;
        }
        if face.verts.len() < 3 {
            new_faces.push(face.clone());
            continue;
        }
        let n = face.verts.len();
        // Per-vertex weights for the weighted median (lengths of the two
        // incident face edges), mirroring `BM_face_calc_center_median_weighted`.
        let weights: Vec<f64> = (0..n)
            .map(|i| {
                let prev = face.verts[(i + n - 1) % n];
                let curr = face.verts[i];
                let next = face.verts[(i + 1) % n];
                (mesh.verts[curr] - mesh.verts[prev]).len()
                    + (mesh.verts[next] - mesh.verts[curr]).len()
            })
            .collect();
        let center = match center_mode {
            PokeCenterMode::Median => {
                face.verts
                    .iter()
                    .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
                    * (1.0 / n as f64)
            }
            PokeCenterMode::MedianWeighted => {
                let totw: f64 = weights.iter().sum();
                if totw != 0.0 {
                    face.verts
                        .iter()
                        .zip(&weights)
                        .fold(Vec3::ZERO, |acc, (&vi, &w)| acc + mesh.verts[vi] * w)
                        * (1.0 / totw)
                } else {
                    // Blender leaves the zero-initialized center untouched here.
                    Vec3::ZERO
                }
            }
            PokeCenterMode::Bounds => {
                let (mut lo, mut hi) = (Vec3::splat(f64::INFINITY), Vec3::splat(f64::NEG_INFINITY));
                for &vi in &face.verts {
                    let v = mesh.verts[vi];
                    lo = Vec3::new(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z));
                    hi = Vec3::new(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z));
                }
                (lo + hi) * 0.5
            }
        };
        let offset_fac = if use_relative_offset {
            face.verts
                .iter()
                .map(|&vi| (mesh.verts[vi] - center).len())
                .sum::<f64>()
                / n as f64
        } else {
            1.0
        };
        let center = center + mesh.face_normal(fi) * (offset * offset_fac);
        let center_idx = out.verts.len();
        out.verts.push(center);
        let center_uv = if face.uvs.len() == n && !face.uvs.is_empty() {
            match center_mode {
                PokeCenterMode::MedianWeighted => {
                    let totw: f64 = weights.iter().sum();
                    if totw != 0.0 {
                        let mut sum = [0.0f32; 2];
                        for (uv, &w) in face.uvs.iter().zip(&weights) {
                            sum[0] += uv[0] * w as f32;
                            sum[1] += uv[1] * w as f32;
                        }
                        [sum[0] / totw as f32, sum[1] / totw as f32]
                    } else {
                        [0.0, 0.0]
                    }
                }
                PokeCenterMode::Bounds => {
                    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
                    for uv in &face.uvs {
                        lo[0] = lo[0].min(uv[0]);
                        lo[1] = lo[1].min(uv[1]);
                        hi[0] = hi[0].max(uv[0]);
                        hi[1] = hi[1].max(uv[1]);
                    }
                    [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5]
                }
                PokeCenterMode::Median => {
                    let mut sum = [0.0f32; 2];
                    for uv in &face.uvs {
                        sum[0] += uv[0];
                        sum[1] += uv[1];
                    }
                    [sum[0] / n as f32, sum[1] / n as f32]
                }
            }
        } else {
            [0.0, 0.0]
        };
        for i in 0..n {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % n];
            let mut tri = face.clone();
            tri.verts = smallvec![center_idx, a, b];
            tri.op_id = op_id;
            if face.uvs.len() == n {
                tri.uvs = vec![center_uv, face.uvs[i], face.uvs[(i + 1) % n]];
            }
            new_faces.push(tri);
        }
    }
    out.faces = new_faces;
    Ok(out)
}

/// Dissolves vertices by merging each into its first neighbor (Blender BMesh `dissolve_verts`,
/// valence-agnostic merge form); degenerate faces are dropped and verts compacted.
pub fn dissolve_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut adjacency: Vec<std::collections::BTreeSet<usize>> =
        vec![std::collections::BTreeSet::new(); mesh.verts.len()];
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b && a < adjacency.len() && b < adjacency.len() {
                adjacency[a].insert(b);
                adjacency[b].insert(a);
            }
        }
    }
    let mut remap: Vec<usize> = (0..mesh.verts.len()).collect();
    for &vi in vert_indices {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] dissolve_verts index {vi} out of range"));
        }
        if let Some(&first) = adjacency[vi].iter().next() {
            remap[vi] = first;
        }
    }
    // Resolve chains (a dissolved vert may point at another dissolved vert).
    for i in 0..remap.len() {
        let mut cur = i;
        while remap[cur] != cur {
            cur = remap[cur];
        }
        remap[i] = cur;
    }
    let mut compact: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut new_index = |old: usize, verts: &mut Vec<Vec3>| -> usize {
        *compact.entry(old).or_insert_with(|| {
            verts.push(mesh.verts[old]);
            verts.len() - 1
        })
    };
    let mut out = mesh.clone();
    out.verts.clear();
    out.faces.clear();
    for face in &mesh.faces {
        let mut mapped: Vec<usize> = Vec::new();
        for &vi in &face.verts {
            let ni = new_index(remap[vi], &mut verts);
            if mapped.last() != Some(&ni) {
                mapped.push(ni);
            }
        }
        if mapped.len() >= 3 && mapped.first() == mapped.last() {
            mapped.pop();
        }
        if mapped.len() < 3 {
            continue;
        }
        let mut nf = face.clone();
        nf.verts = mapped.into_iter().collect();
        nf.op_id = op_id;
        out.faces.push(nf);
    }
    out.verts = verts;
    Ok(out)
}

/// Spins selected vertices around an axis through `center` (Blender BMesh `spin` operator),
/// emitting quad strips between successive rotation steps along `axis` by `screw_offset`.
pub fn spin_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    center: Vec3,
    axis: Vec3,
    angle_deg: f64,
    steps: usize,
    screw_offset: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if vert_indices.is_empty() {
        return Err("[CHECK] spin_verts needs at least one vertex".into());
    }
    if axis.len() <= 1e-12 || !angle_deg.is_finite() || !screw_offset.is_finite() {
        return Err("[CHECK] spin_verts axis/angle/offset must be finite with non-zero axis".into());
    }
    let axis_u = axis.normalized();
    let steps = steps.clamp(1, 256);
    let selected: std::collections::BTreeSet<usize> = vert_indices.iter().copied().collect();
    for &vi in &selected {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] spin_verts index {vi} out of range"));
        }
    }
    let mut out = mesh.clone();
    // step_copies[s] maps original vert -> new vert index at step s (step 0 = original).
    let mut step_copies: Vec<std::collections::BTreeMap<usize, usize>> = Vec::with_capacity(steps);
    for s in 1..=steps {
        let frac = s as f64 / steps as f64;
        let angle = angle_deg.to_radians() * frac;
        let (sin_a, cos_a) = angle.sin_cos();
        let mut map = std::collections::BTreeMap::new();
        for &vi in &selected {
            let rel = mesh.verts[vi] - center;
            let rotated = rel * cos_a + axis_u.cross(rel) * sin_a + axis_u * (rel.dot(axis_u) * (1.0 - cos_a));
            let moved = center + rotated + axis_u * (screw_offset * frac);
            map.insert(vi, out.verts.len());
            out.verts.push(moved);
        }
        step_copies.push(map);
    }
    for step in 0..steps {
        for face in &mesh.faces {
            let m = face.verts.len();
            if m < 2 {
                continue;
            }
            for i in 0..m {
                let a = face.verts[i];
                let b = face.verts[(i + 1) % m];
                if !selected.contains(&a) && !selected.contains(&b) {
                    continue;
                }
                let resolve = |step: usize, vi: usize| -> usize {
                    if step == 0 || !selected.contains(&vi) {
                        vi
                    } else {
                        step_copies[step - 1][&vi]
                    }
                };
                let quad = [resolve(step, a), resolve(step + 1, a), resolve(step + 1, b), resolve(step, b)];
                if quad.windows(2).all(|w| w[0] != w[1]) && quad[0] != quad[3] {
                    let mut nf = face.clone();
                    nf.verts = smallvec![quad[0], quad[1], quad[2], quad[3]];
                    nf.op_id = op_id;
                    out.faces.push(nf);
                }
            }
        }
    }
    Ok(out)
}

fn rotate_loop_to(loop_verts: &[usize], start: usize) -> Option<Vec<usize>> {
    let pos = loop_verts.iter().position(|&v| v == start)?;
    let mut out: Vec<usize> = loop_verts[pos..].to_vec();
    out.extend_from_slice(&loop_verts[..pos]);
    Some(out)
}

pub(super) fn merge_face_pair(a: &[usize], b: &[usize], edge: (usize, usize)) -> Option<Vec<usize>> {
    let (ea, eb) = edge;
    let a_rot = rotate_loop_to(a, eb)?;
    let b_rot = rotate_loop_to(b, ea)?;
    // a_rot: [eb, ..., ea], b_rot: [ea, ..., eb]; merged drops b_rot's first (ea dup)
    // and last (eb dup of merged start).
    if a_rot.len() < 2 || b_rot.len() < 2 {
        return None;
    }
    let mut merged = a_rot;
    merged.extend_from_slice(&b_rot[1..b_rot.len() - 1]);
    if merged.len() < 3 {
        None
    } else {
        Some(merged)
    }
}

pub(super) fn edge_face_map(mesh: &PolyMesh) -> BTreeMap<(usize, usize), Vec<usize>> {
    let mut map: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b {
                let key = if a < b { (a, b) } else { (b, a) };
                map.entry(key).or_default().push(fi);
            }
        }
    }
    map
}

/// Dissolves selected edges shared by exactly two faces, merging each pair into one
/// polygon (Blender BMesh `dissolve_edges`).
pub fn dissolve_edges(mesh: &PolyMesh, sel: &EdgeSelector, op_id: u32) -> Result<PolyMesh, String> {
    use crate::core::selector::EdgeSelector;
    let _ = sel;
    let targets = sel.select(mesh);
    let mut out = mesh.clone();
    for edge in targets {
        let map = edge_face_map(&out);
        let Some(faces) = map.get(&edge) else { continue };
        if faces.len() != 2 {
            continue;
        }
        let (f1, f2) = (faces[0], faces[1]);
        let Some(merged) = merge_face_pair(
            &out.faces[f1].verts.clone(),
            &out.faces[f2].verts.clone(),
            edge,
        ) else {
            continue;
        };
        let mut merged_face = out.faces[f1].clone();
        merged_face.verts = merged.into_iter().collect();
        merged_face.op_id = op_id;
        let (hi, lo) = if f1 > f2 { (f1, f2) } else { (f2, f1) };
        out.faces.remove(hi);
        out.faces[lo] = merged_face;
    }
    Ok(out)
}

/// Dissolves selected faces, fan-filling the resulting holes (Blender BMesh `dissolve_faces`).
pub fn dissolve_faces(mesh: &PolyMesh, sel: &FaceSelector, op_id: u32) -> Result<PolyMesh, String> {
    let removed: std::collections::BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    if removed.is_empty() {
        return Ok(mesh.clone());
    }
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.verts = mesh.verts.clone();
    out.faces = mesh
        .faces
        .iter()
        .enumerate()
        .filter(|(fi, _)| !removed.contains(fi))
        .map(|(_, f)| f.clone())
        .collect();
    // Boundary edges of the remaining mesh (single-face edges) form hole loops.
    let map = edge_face_map(&out);
    let mut adjacency: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for ((a, b), faces) in &map {
        if faces.len() == 1 {
            adjacency.entry(*a).or_default().push(*b);
            adjacency.entry(*b).or_default().push(*a);
        }
    }
    for v in adjacency.values_mut() {
        v.sort_unstable();
        v.dedup();
    }
    let mut visited: BTreeSet<usize> = BTreeSet::new();
    let template_face = mesh.faces[removed.iter().next().copied().unwrap_or(0)].clone();
    for &start in adjacency.keys() {
        if visited.contains(&start) {
            continue;
        }
        // Walk the loop.
        let mut loop_verts: Vec<usize> = Vec::new();
        let mut current = start;
        loop {
            loop_verts.push(current);
            visited.insert(current);
            let next = adjacency
                .get(&current)
                .and_then(|ns| ns.iter().copied().find(|n| !visited.contains(n)));
            match next {
                Some(n) if n != start => current = n,
                _ => break,
            }
        }
        if loop_verts.len() < 3 {
            continue;
        }
        let centroid = loop_verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + out.verts[vi])
            * (1.0 / loop_verts.len() as f64);
        let center_idx = out.verts.len();
        out.verts.push(centroid);
        for i in 0..loop_verts.len() {
            let a = loop_verts[i];
            let b = loop_verts[(i + 1) % loop_verts.len()];
            let mut tri = template_face.clone();
            tri.verts = smallvec![center_idx, a, b];
            tri.op_id = op_id;
            tri.uvs = Vec::new();
            tri.colors = Vec::new();
            out.faces.push(tri);
        }
    }
    Ok(out)
}

/// Joins triangle pairs sharing selected edges into quads (Blender BMesh `join_triangles`).
pub fn join_triangles(mesh: &PolyMesh, sel: &EdgeSelector, op_id: u32) -> Result<PolyMesh, String> {
    let targets = sel.select(mesh);
    let mut out = mesh.clone();
    for edge in targets {
        let map = edge_face_map(&out);
        let Some(faces) = map.get(&edge) else { continue };
        if faces.len() != 2 {
            continue;
        }
        let (f1, f2) = (faces[0], faces[1]);
        if out.faces[f1].verts.len() != 3 || out.faces[f2].verts.len() != 3 {
            continue;
        }
        let Some(merged) = merge_face_pair(
            &out.faces[f1].verts.clone(),
            &out.faces[f2].verts.clone(),
            edge,
        ) else {
            continue;
        };
        let mut merged_face = out.faces[f1].clone();
        merged_face.verts = merged.into_iter().collect();
        merged_face.op_id = op_id;
        let (hi, lo) = if f1 > f2 { (f1, f2) } else { (f2, f1) };
        out.faces.remove(hi);
        out.faces[lo] = merged_face;
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Additional BMesh-style operators (parity G37, Tables 3-4 completion).
// Conventions follow the existing ops above: clone base mesh, rebuild faces,
// stamp op_id on produced faces, `[CHECK]` errors on invalid input. UVs are
// remapped per-vertex when the source face carries them; colors clear when
// their length no longer matches the rebuilt face.

pub(super) fn op_uv_map(face: &Face) -> BTreeMap<usize, [f32; 2]> {
    let mut map = BTreeMap::new();
    if face.uvs.len() == face.verts.len() {
        for (i, &vi) in face.verts.iter().enumerate() {
            map.entry(vi).or_insert(face.uvs[i]);
        }
    }
    map
}

pub(super) fn op_make_face(
    template: &Face,
    verts: SmallVec<[usize; 4]>,
    op_id: u32,
    uv_map: &BTreeMap<usize, [f32; 2]>,
) -> Face {
    let mut f = template.clone();
    let had_uvs = f.uvs.len() == f.verts.len() && !f.uvs.is_empty();
    f.verts = verts;
    f.op_id = op_id;
    if had_uvs {
        f.uvs = f
            .verts
            .iter()
            .map(|v| uv_map.get(v).copied().unwrap_or([0.0, 0.0]))
            .collect();
    } else {
        f.uvs.clear();
    }
    if f.colors.len() != f.verts.len() {
        f.colors.clear();
    }
    f
}

pub(super) fn op_clean_loop(verts: Vec<usize>) -> Option<SmallVec<[usize; 4]>> {
    let mut out: Vec<usize> = Vec::new();
    for v in verts {
        if out.last() != Some(&v) {
            out.push(v);
        }
    }
    if out.len() >= 2 && out.first() == out.last() {
        out.pop();
    }
    if out.len() < 3 {
        return None;
    }
    let mut sorted = out.clone();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.len() != out.len() {
        return None;
    }
    Some(out.into_iter().collect())
}

pub(super) fn op_adjacency(mesh: &PolyMesh) -> Vec<BTreeSet<usize>> {
    let mut adjacency: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); mesh.verts.len()];
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b && a < adjacency.len() && b < adjacency.len() {
                adjacency[a].insert(b);
                adjacency[b].insert(a);
            }
        }
    }
    adjacency
}

pub(super) fn op_face_normal(mesh: &PolyMesh, face: &Face) -> Vec3 {
    if face.verts.len() < 3 {
        return Vec3::Z;
    }
    let a = mesh.verts[face.verts[0]];
    let n = (mesh.verts[face.verts[1]] - a).cross(mesh.verts[face.verts[2]] - a);
    if n.len() > 1e-15 {
        n.normalized()
    } else {
        Vec3::Z
    }
}

/// Quad diagonal criterion for triangulate (Blender `BM_face_triangulate`
/// quad methods, kernel parity K9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuadTriangulateMethod {
    /// Angle-beauty diagonal (Blender default): concave quads use the inside
    /// diagonal (`is_quad_flip_v3`), convex quads the diagonal whose flip
    /// would increase the dihedral angle across it (`BM_verts_calc_rotate_beauty`).
    #[default]
    Beauty,
    /// Always the first diagonal (verts 0-2).
    Fixed,
    /// Always the alternate diagonal (verts 1-3).
    Alternate,
    /// Shorter diagonal (ties go to Alternate, matching Blender's strict `>`).
    ShortEdge,
    /// Longer diagonal (ties go to Alternate, matching Blender's strict `<`).
    LongEdge,
}

/// Blender `is_quad_flip_v3`: bit 0 / bit 1 mark which diagonal of the
/// (possibly concave) quad in cycle order `v1..v4` lies inside the quad.
/// Arguments are positions in cycle order.
fn op_is_quad_flip(v1: Vec3, v2: Vec3, v3: Vec3, v4: Vec3) -> u32 {
    let d12 = v1 - v2;
    let d23 = v2 - v3;
    let d34 = v3 - v4;
    let d41 = v4 - v1;
    let mut ret = 0u32;
    if d12.cross(d23).dot(d34.cross(d41)) < 0.0 {
        ret |= 1 << 0;
    }
    if d23.cross(d34).dot(d41.cross(d12)) < 0.0 {
        ret |= 1 << 1;
    }
    ret
}

/// Chooses the diagonal (local index pair `(0, 2)` or `(1, 3)`) for a quad
/// with positions in face cycle order, per Blender `BM_face_triangulate`.
pub(super) fn op_quad_diagonal(pos: [Vec3; 4], method: QuadTriangulateMethod) -> (usize, usize) {
    match method {
        QuadTriangulateMethod::Fixed => (0, 2),
        QuadTriangulateMethod::Alternate => (1, 3),
        QuadTriangulateMethod::ShortEdge => {
            let d02 = (pos[0] - pos[2]).len_sq();
            let d13 = (pos[1] - pos[3]).len_sq();
            if d13 > d02 {
                (0, 2)
            } else {
                (1, 3)
            }
        }
        QuadTriangulateMethod::LongEdge => {
            let d02 = (pos[0] - pos[2]).len_sq();
            let d13 = (pos[1] - pos[3]).len_sq();
            if d13 < d02 {
                (0, 2)
            } else {
                (1, 3)
            }
        }
        QuadTriangulateMethod::Beauty => {
            // Blender evaluates the flip flags and beauty cost on the quad
            // rotated by one vertex: (1, 2, 3, 0) in face-local indices.
            let (p1, p2, p3, p4) = (pos[1], pos[2], pos[3], pos[0]);
            let flip = op_is_quad_flip(p1, p2, p3, p4);
            if flip & (1 << 0) != 0 {
                (0, 2)
            } else if flip & (1 << 1) != 0 {
                (1, 3)
            } else {
                // `Some(cost) > 0` keeps diagonal (0,2); `None` is Blender's
                // FLT_MAX degenerate cost, which also keeps (0,2).
                match edge_ops::beautify_angle_cost(p1, p2, p3, p4) {
                    Some(cost) if cost <= 0.0 => (1, 3),
                    _ => (0, 2),
                }
            }
        }
    }
}

/// Ear-clips a face in its local 2D plane (shared by triangulate/connect ops);
/// quads use the Beauty diagonal criterion (kernel parity K9).
pub(super) fn op_triangulate_face(mesh: &PolyMesh, face: &Face) -> Vec<SmallVec<[usize; 4]>> {
    op_triangulate_face_with_method(mesh, face, QuadTriangulateMethod::Beauty)
}

/// Triangulates one face; quads follow `method` (kernel parity K9), n-gons
/// keep the local-plane ear-clip path.
pub(super) fn op_triangulate_face_with_method(
    mesh: &PolyMesh,
    face: &Face,
    method: QuadTriangulateMethod,
) -> Vec<SmallVec<[usize; 4]>> {
    let n = face.verts.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![face.verts.clone()];
    }
    if n == 4 {
        let (a, b, c, d) = (face.verts[0], face.verts[1], face.verts[2], face.verts[3]);
        let pos = [mesh.verts[a], mesh.verts[b], mesh.verts[c], mesh.verts[d]];
        return match op_quad_diagonal(pos, method) {
            (0, 2) => vec![smallvec![a, b, c], smallvec![a, c, d]],
            _ => vec![smallvec![b, c, d], smallvec![b, d, a]],
        };
    }
    let origin = mesh.verts[face.verts[0]];
    let normal = op_face_normal(mesh, face);
    let mut u = mesh.verts[face.verts[1]] - origin;
    if u.len() <= 1e-15 {
        u = Vec3::X;
    }
    let u = u.normalized();
    let w = normal.cross(u);
    let pts2d: Vec<Vec3> = face
        .verts
        .iter()
        .map(|&vi| {
            let rel = mesh.verts[vi] - origin;
            Vec3::new(rel.dot(u), rel.dot(w), 0.0)
        })
        .collect();
    let tris = crate::grease_pencil::triangulate_fill(&pts2d);
    if tris.is_empty() {
        // Fan fallback for degenerate projections.
        return (1..n - 1)
            .map(|i| smallvec![face.verts[0], face.verts[i], face.verts[i + 1]])
            .collect();
    }
    tris.iter()
        .map(|t| smallvec![face.verts[t[0]], face.verts[t[1]], face.verts[t[2]]])
        .collect()
}

pub(super) fn op_is_planar(mesh: &PolyMesh, face: &Face, tol: f64) -> bool {
    if face.verts.len() < 3 {
        return true;
    }
    let centroid = face
        .verts
        .iter()
        .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
        * (1.0 / face.verts.len() as f64);
    let n = op_face_normal(mesh, face);
    face.verts
        .iter()
        .all(|&vi| (mesh.verts[vi] - centroid).dot(n).abs() <= tol)
}

pub(super) fn op_concave_corners(mesh: &PolyMesh, face: &Face) -> Vec<usize> {
    // Interior angle > 180 degrees in the face plane, via signed 2D cross.
    let m = face.verts.len();
    if m < 4 {
        return Vec::new();
    }
    let normal = op_face_normal(mesh, face);
    let mut out = Vec::new();
    for i in 0..m {
        let prev = mesh.verts[face.verts[(i + m - 1) % m]];
        let curr = mesh.verts[face.verts[i]];
        let next = mesh.verts[face.verts[(i + 1) % m]];
        let e1 = curr - prev;
        let e2 = next - curr;
        if e1.cross(e2).dot(normal) < -1e-12 {
            out.push(i);
        }
    }
    out
}

/// Splits the polygon loop along diagonal (a, b) (both vertices of the loop);
/// returns the two sub-polygons. Used by connect-style operators.
pub(super) fn op_split_loop(loop_verts: &[usize], a: usize, b: usize) -> Option<(Vec<usize>, Vec<usize>)> {
    let ia = loop_verts.iter().position(|&v| v == a)?;
    let ib = loop_verts.iter().position(|&v| v == b)?;
    if ia == ib {
        return None;
    }
    let (lo, hi) = if ia < ib { (ia, ib) } else { (ib, ia) };
    let first: Vec<usize> = loop_verts[lo..=hi].to_vec();
    let mut second: Vec<usize> = loop_verts[hi..].to_vec();
    second.extend_from_slice(&loop_verts[..=lo]);
    if first.len() < 3 || second.len() < 3 {
        return None;
    }
    Some((first, second))
}

/// Flips one interior edge when the shared quad is convex; returns true if flipped.
/// Shared core of rotate-edges and beautify. The replacement triangles use the
/// *other* diagonal of the quad (opposite vertices), unlike a merge-and-resplit
/// along the same diagonal.
pub(super) fn op_try_flip_edge(out: &mut PolyMesh, edge: (usize, usize), op_id: u32) -> bool {
    let map = edge_face_map(out);
    let Some(faces) = map.get(&edge) else {
        return false;
    };
    if faces.len() != 2 {
        return false;
    }
    let (f1, f2) = (faces[0], faces[1]);
    if out.faces[f1].verts.len() != 3 || out.faces[f2].verts.len() != 3 {
        return false;
    }
    let opp = |fi: usize| -> Option<usize> {
        out.faces[fi]
            .verts
            .iter()
            .copied()
            .find(|v| *v != edge.0 && *v != edge.1)
    };
    let (Some(o1), Some(o2)) = (opp(f1), opp(f2)) else {
        return false;
    };
    // Quad cycle is [edge.0, o1, edge.1, o2]; the flip replaces diagonal
    // (edge.0, edge.1) with (o1, o2). Both replacement triangles must be
    // non-degenerate (convex quad, new diagonal inside the quad).
    let tri_area = |a: usize, b: usize, c: usize, mesh: &PolyMesh| {
        (mesh.verts[b] - mesh.verts[a])
            .cross(mesh.verts[c] - mesh.verts[a])
            .len()
            * 0.5
    };
    if tri_area(edge.0, o1, o2, out) <= 1e-12 || tri_area(o1, edge.1, o2, out) <= 1e-12 {
        return false;
    }
    let mut uv_map = op_uv_map(&out.faces[f1].clone());
    uv_map.extend(op_uv_map(&out.faces[f2].clone()));
    let template1 = out.faces[f1].clone();
    let template2 = out.faces[f2].clone();
    let t1 = op_make_face(
        &template1,
        smallvec![edge.0, o1, o2],
        op_id,
        &uv_map,
    );
    let t2 = op_make_face(
        &template2,
        smallvec![o1, edge.1, o2],
        op_id,
        &uv_map,
    );
    let (hi, lo) = if f1 > f2 { (f1, f2) } else { (f2, f1) };
    out.faces.remove(hi);
    out.faces[lo] = t1;
    out.faces.push(t2);
    true
}

#[cfg(test)]
mod bmesh_ops_tests {
    use super::*;
    use crate::core::model::primitives::make_box;

    #[test]
    fn poke_dissolve_and_spin_work() {
        let base = make_box(2.0, 2.0, 2.0, 1);
        let poked = poke_faces(&base, &FaceSelector::All, 5).unwrap();
        assert!(poked.faces.len() > base.faces.len());
        assert!(poked.faces.iter().all(|f| f.verts.len() == 3));
        assert!(poked.verts.len() > base.verts.len());

        // Dissolve vert 0 into its first neighbor: verts shrink, faces drop degenerates.
        let dissolved = dissolve_verts(&base, &[0], 6).unwrap();
        assert!(dissolved.verts.len() < base.verts.len());
        assert!(!dissolved.faces.is_empty());
        assert!(dissolve_verts(&base, &[9999], 6).is_err());

        // Spin the +X face verts of a box around Z by 90deg in 2 steps.
        let top_face_verts: Vec<usize> = {
            let mut v: Vec<usize> = base.faces[0].verts.iter().copied().collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let spun = spin_verts(
            &base,
            &top_face_verts,
            Vec3::ZERO,
            Vec3::Z,
            90.0,
            2,
            0.0,
            7,
        )
        .unwrap();
        assert!(spun.verts.len() > base.verts.len());
        assert!(spun.faces.len() > base.faces.len());
        assert!(spin_verts(&base, &[], Vec3::ZERO, Vec3::Z, 90.0, 2, 0.0, 7).is_err());
    }
    #[test]
    fn poke_center_modes_match_blender_formulas() {
        // Asymmetric quad: median != bounds != median-weighted centers.
        let mut mesh = PolyMesh::new();
        let a = mesh.add_vert(Vec3::new(0.0, 0.0, 0.0));
        let b = mesh.add_vert(Vec3::new(3.0, 0.0, 0.0));
        let c = mesh.add_vert(Vec3::new(1.0, 1.0, 0.0));
        let d = mesh.add_vert(Vec3::new(0.0, 1.0, 0.0));
        let mut f = Face::new(smallvec::smallvec![a, b, c, d], 1, 1);
        f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        mesh.faces.push(f);

        let center_of = |mode, relative, offset| {
            let out =
                poke_faces_with_mode(&mesh, &FaceSelector::All, mode, relative, offset, 1).unwrap();
            out.verts[4]
        };
        let median = center_of(PokeCenterMode::Median, false, 0.0);
        assert!(
            (median.x - 1.0).abs() < 1e-12 && (median.y - 0.5).abs() < 1e-12 && median.z.abs() < 1e-12,
            "median {median:?}"
        );
        let bounds = center_of(PokeCenterMode::Bounds, false, 0.0);
        assert!(
            (bounds.x - 1.5).abs() < 1e-12 && (bounds.y - 0.5).abs() < 1e-12,
            "bounds {bounds:?}"
        );
        let weighted = center_of(PokeCenterMode::MedianWeighted, false, 0.0);
        assert!(
            (weighted.x - 1.309017).abs() < 1e-5 && (weighted.y - 0.361806).abs() < 1e-5,
            "weighted {weighted:?}"
        );
        // Relative offset: displacement = offset * avg(center->verts distance) along +Z.
        let rel = center_of(PokeCenterMode::Median, true, 0.1);
        assert!((rel.z - 0.119941).abs() < 1e-5, "relative offset z {rel:?}");
        // Absolute offset ignores distance scaling.
        let abs = center_of(PokeCenterMode::Median, false, 0.2);
        assert!((abs.z - 0.2).abs() < 1e-12, "absolute offset z {abs:?}");
    }

    #[test]
    fn dissolve_edges_faces_and_join_triangles_work() {
        use crate::core::selector::EdgeSelector;
        let base = make_box(2.0, 2.0, 2.0, 1);

        // Dissolve one vertical edge of the box: two side faces merge into one.
        let one_edge = EdgeSelector::Vertical;
        let dissolved = dissolve_edges(&base, &one_edge, 9).unwrap();
        assert!(dissolved.faces.len() < base.faces.len(), "faces {} -> {}", base.faces.len(), dissolved.faces.len());
        assert!(dissolved.faces.iter().any(|f| f.verts.len() > 4), "merged face is a hexagon");

        // Dissolve the top face: hole fan-filled, faces stay non-empty.
        let no_top = dissolve_faces(&base, &FaceSelector::Top, 9).unwrap();
        assert!(!no_top.faces.is_empty());
        assert!(no_top.faces.len() >= base.faces.len(), "hole fan replaces 1 face with a fan");

        // Join triangles: triangulate box manually via poke-free fan split on first face,
        // then join its diagonal back into a quad.
        let mut manual = base.clone();
        let first = manual.faces[0].clone();
        manual.faces.remove(0);
        for i in 1..first.verts.len() - 1 {
            let mut tri = first.clone();
            tri.verts = smallvec![first.verts[0], first.verts[i], first.verts[i + 1]];
            manual.faces.push(tri);
        }
        let joined = join_triangles(&manual, &EdgeSelector::All, 9).unwrap();
        assert!(joined.faces.len() < manual.faces.len(), "joined {} vs {}", joined.faces.len(), manual.faces.len());
        assert!(joined.faces.iter().any(|f| f.verts.len() == 4), "a quad is re-formed");
    }

    #[test]
    fn parity_g37_operators_work() {
        let base = make_box(2.0, 2.0, 2.0, 1);
        let top_face = base
            .faces
            .iter()
            .max_by(|a, b| {
                let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
                let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
                ca.z.partial_cmp(&cb.z).unwrap()
            })
            .unwrap()
            .clone();
        let top_verts: Vec<usize> = top_face.verts.iter().copied().collect();

        // Triangulate / convert / rotate / beautify / unsubdivide roundtrips.
        let tris = triangulate_faces(&base, &FaceSelector::All, 3).unwrap();
        assert!(tris.faces.iter().all(|f| f.verts.len() == 3));
        assert!(tris.faces.len() > base.faces.len());
        let rotated = rotate_edges(&tris, &EdgeSelector::All, 3).unwrap();
        assert_eq!(rotated.faces.len(), tris.faces.len());
        assert!(rotated.faces.iter().all(|f| f.verts.len() == 3));
        let beautified = beautify_faces(&tris, &FaceSelector::All, 3).unwrap();
        assert_eq!(beautified.faces.len(), tris.faces.len());
        let unsub = unsubdivide_faces(&tris, &FaceSelector::All, 3).unwrap();
        assert!(unsub.faces.len() < tris.faces.len(), "unsubdivide merges some tris: {} vs {}", unsub.faces.len(), tris.faces.len());
        let quads = mesh_convert(&tris, "quads", 3).unwrap();
        assert!(quads.faces.iter().any(|f| f.verts.len() == 4));
        assert!(mesh_convert(&base, "bogus", 3).is_err());

        // Split / subdivide edges insert verts into incident faces.
        let split = split_edges(&base, &EdgeSelector::All, 3).unwrap();
        assert!(split.verts.len() > base.verts.len());
        assert!(split.faces.iter().any(|f| f.verts.len() > 4));
        let ring = subdivide_edgering(&base, &EdgeSelector::All, 3, 3).unwrap();
        assert!(ring.verts.len() > split.verts.len());

        // Connect a diagonal of the top face; invalid pairs error.
        let connected = connect_verts(&base, &[(top_verts[0], top_verts[2])], 3).unwrap();
        assert_eq!(connected.faces.len(), base.faces.len() + 1);
        assert!(connect_verts(&base, &[(0, 9999)], 3).is_err());

        // Dupe selected faces with offset.
        let duped = dupe_faces(&base, &FaceSelector::Top, Vec3::new(0.0, 0.0, 1.0), 3).unwrap();
        assert_eq!(duped.faces.len(), base.faces.len() + 1);
        assert!(duped.verts.len() > base.verts.len());

        // Create appends geometry and validates indices.
        let created = create_geometry(
            &base,
            &[Vec3::new(3.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0), Vec3::new(3.0, 1.0, 0.0)],
            &[vec![0, 1, 2]],
            3,
        )
        .unwrap();
        assert_eq!(created.verts.len(), base.verts.len() + 3);
        assert!(create_geometry(&base, &[Vec3::ZERO], &[vec![0, 5, 9]], 3).is_err());

        // Fill edgeloop between top and bottom loops; fill grid appends a patch.
        let bottom_face = base
            .faces
            .iter()
            .min_by(|a, b| {
                let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
                let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
                ca.z.partial_cmp(&cb.z).unwrap()
            })
            .unwrap();
        let looped = fill_edgeloop(&base, &top_verts, &bottom_face.verts.clone(), 3).unwrap();
        assert!(looped.faces.len() > base.faces.len());
        let grid = fill_grid(&base, Vec3::new(-1.0, -1.0, 2.0), Vec3::new(2.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0), 2, 2, 3).unwrap();
        assert_eq!(grid.verts.len(), base.verts.len() + 9);
        assert_eq!(grid.faces.len(), base.faces.len() + 4);

        // Planar/flatten/circularize restore exact coordinates.
        let mut perturbed = base.clone();
        let pv = top_verts[0];
        perturbed.verts[pv].z += 0.3;
        let planared = planar_faces(&perturbed, &FaceSelector::Top, 3).unwrap();
        assert!(planared.verts[pv] != perturbed.verts[pv], "planar moves the perturbed vert");
        // Resulting top face is coplanar (zero tetra volume).
        let top_after = planared
            .faces
            .iter()
            .max_by(|a, b| {
                let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + planared.verts[vi]);
                let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + planared.verts[vi]);
                ca.z.partial_cmp(&cb.z).unwrap()
            })
            .unwrap()
            .clone();
        let (p0, p1, p2, p3) = (
            planared.verts[top_after.verts[0]],
            planared.verts[top_after.verts[1]],
            planared.verts[top_after.verts[2]],
            planared.verts[top_after.verts[3]],
        );
        assert!((p1 - p0).cross(p2 - p0).dot(p3 - p0).abs() < 1e-9, "top face coplanar after planar_faces");
        let flattened = flatten_verts(&base, &[pv], Vec3::Z, 0.5, 3).unwrap();
        assert!((flattened.verts[pv].z - 0.5).abs() < 1e-12);
        let circled = circularize_verts(&base, &top_verts, Vec3::ZERO, Vec3::Z, 2.0, 3).unwrap();
        for &vi in &top_verts {
            let r = (circled.verts[vi].x.powi(2) + circled.verts[vi].y.powi(2)).sqrt();
            assert!((r - 2.0).abs() < 1e-9, "circularized radius {r}");
        }

        // Concave connect on a U-shaped octagon (two concave corners);
        // nonplanar connect on a warped quad.
        let empty = PolyMesh::new();
        let hex = create_geometry(
            &empty,
            &[
                Vec3::new(0.0, 0.0, 0.0), Vec3::new(3.0, 0.0, 0.0), Vec3::new(3.0, 2.0, 0.0),
                Vec3::new(2.0, 2.0, 0.0), Vec3::new(2.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(1.0, 2.0, 0.0), Vec3::new(0.0, 2.0, 0.0),
            ],
            &[vec![0, 1, 2, 3, 4, 5, 6, 7]],
            3,
        )
        .unwrap();
        let concave_done = connect_concave(&hex, &FaceSelector::All, 3).unwrap();
        assert!(concave_done.faces.len() > 1);
        assert!(concave_done.faces.iter().all(|f| f.verts.len() == 3));
        let mut warped = base.clone();
        warped.verts[top_verts[0]].z += 0.5;
        let warped_done = connect_nonplanar(&warped, &FaceSelector::Top, 3).unwrap();
        assert!(warped_done.faces.len() > base.faces.len());

        // Annotation fit snaps Y/Z to the annotation segment.
        let fitted = fit_edge_loops_to_annotation(&base, &[0], &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)], 3).unwrap();
        assert_eq!(fitted.verts[0].y, 0.0);
        assert_eq!(fitted.verts[0].z, 0.0);

        // Hull appends extremal faces over the original mesh.
        let all_verts: Vec<usize> = (0..base.verts.len()).collect();
        let hulled = hull_verts(&base, &all_verts, 3).unwrap();
        assert!(hulled.faces.len() > base.faces.len());

        // Offset/relax/space loops move loop verts.
        let offsetted = offset_edgeloops(&base, &[top_verts.clone()], 0.5, 3).unwrap();
        let before_r = (base.verts[top_verts[0]].x.powi(2) + base.verts[top_verts[0]].y.powi(2)).sqrt();
        let after_r = (offsetted.verts[top_verts[0]].x.powi(2) + offsetted.verts[top_verts[0]].y.powi(2)).sqrt();
        assert!(after_r > before_r, "offset loop expands: {before_r} -> {after_r}");
        let relaxed = relax_edge_loops(&base, &[top_verts.clone()], 1, 3).unwrap();
        assert!(relaxed.verts.iter().zip(base.verts.iter()).any(|(a, b)| a != b));
        let spaced = space_edge_loops_evenly(&perturbed, &[top_verts.clone()], 3).unwrap();
        assert!(spaced.verts.iter().zip(perturbed.verts.iter()).any(|(a, b)| a != b));

        // Fill attribute alpha on top faces.
        let filled_attr = fill_attribute_alpha(&base, &FaceSelector::Top, 0.5, 3).unwrap();
        let top_after = filled_attr
            .faces
            .iter()
            .max_by(|a, b| {
                let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + filled_attr.verts[vi]);
                let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + filled_attr.verts[vi]);
                ca.z.partial_cmp(&cb.z).unwrap()
            })
            .unwrap();
        assert!(top_after.colors.iter().all(|c| (c[3] - 0.5).abs() < 1e-7));

        // Primitives.
        for kind in ["cube", "uv_sphere", "cylinder", "cone", "torus", "plane", "circle"] {
            let p = primitive_mesh(kind, 2.0, 8, 3).unwrap();
            assert!(!p.verts.is_empty() && !p.faces.is_empty(), "primitive {kind}");
        }
        assert!(primitive_mesh("bogus", 2.0, 8, 3).is_err());

        // Wireframe beams from box edges.
        let wired = wireframe_faces(&base, &FaceSelector::All, 0.1, 0.0, 3).unwrap();
        assert!(!wired.verts.is_empty() && wired.faces.len() > base.faces.len());

        // Remove doubles collapses an appended duplicate vertex.
        let mut with_dup = base.clone();
        let dup_src = with_dup.verts[0];
        with_dup.verts.push(dup_src);
        let cleaned = remove_doubles(&with_dup, 0.1, 3).unwrap();
        assert_eq!(cleaned.verts.len(), base.verts.len());
        assert!(remove_doubles(&base, -1.0, 3).is_err());

        // Laplacian smooth (Blender implicit cotangent system): with every
        // vertex selected the mesh smooths; a lone selected vertex has no
        // selected face and stays fixed (kernel parity K8).
        let all_verts: Vec<usize> = (0..base.verts.len()).collect();
        let smoothed = smooth_laplacian_verts(&base, &all_verts, 1.0, 1, 3).unwrap();
        assert!(smoothed.verts.iter().zip(&base.verts).any(|(a, b)| a != b));
        let single = smooth_laplacian_verts(&base, &[0], 1.0, 1, 3).unwrap();
        assert_eq!(single.verts, base.verts);

        // Flip reverses top face winding; recalc runs clean.
        let flipped = flip_faces(&base, &FaceSelector::Top, 3).unwrap();
        let top_flipped = flipped
            .faces
            .iter()
            .max_by(|a, b| {
                let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + flipped.verts[vi]);
                let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + flipped.verts[vi]);
                ca.z.partial_cmp(&cb.z).unwrap()
            })
            .unwrap();
        let mut expected: Vec<usize> = top_verts.clone();
        expected.reverse();
        assert_eq!(top_flipped.verts.iter().copied().collect::<Vec<_>>(), expected);
        let recalculated = recalc_outside_normals(&flipped, 3).unwrap();
        assert_eq!(recalculated.faces.len(), flipped.faces.len());

        // Curve chain connects ordered co-face pairs; edgenet runs; loop util walks.
        let chained = curve_edge_loops_between_selected(&base, &[top_verts[0], top_verts[2]], 3).unwrap();
        assert!(chained.faces.len() > base.faces.len());
        let disjoint_pair = (0..base.verts.len())
            .flat_map(|a| (a + 1..base.verts.len()).map(move |b| (a, b)))
            .find(|&(a, b)| !base.faces.iter().any(|f| f.verts.contains(&a) && f.verts.contains(&b)))
            .expect("box has opposite corners sharing no face");
        assert!(curve_edge_loops_between_selected(&base, &[disjoint_pair.0, disjoint_pair.1], 3).is_err(), "opposite corners share no face");
        let netted = edgenet_faces(&base, &EdgeSelector::All, 3).unwrap();
        assert!(netted.faces.len() >= base.faces.len());
        let first_edge = crate::core::attributes::mesh_edge_list(&base)[0];
        let walked = edge_loop_from_edge(&base, first_edge);
        assert!(walked.len() >= 3, "edge loop walk: {walked:?}");
    }
}
