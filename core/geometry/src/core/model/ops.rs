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
pub mod dual_mesh;
pub mod extrude;
pub mod inset;
pub mod mirror_array;
pub mod smooth_repair;
pub mod subsurf;
pub mod vcolor;
pub use bevel::{
    bevel_edges, bevel_edges_ex, bevel_edges_with_curve_profile, bevel_edges_with_profile,
    bevel_edges_with_warning, bevel_edges_weighted, mark_bevel_boundary_seam,
    mark_bevel_boundary_sharp, bevel_vertices, bevel_vertices_with_warning, BevelAmountType,
    BevelMiter, BevelOptions,
};
pub use decimate::decimate_mesh;
pub use dual_mesh::dual_mesh;
pub use extrude::{extrude_edges, extrude_faces, extrude_faces_individual, extrude_verts};
pub use inset::{inset_edges, inset_faces, inset_faces_with_options, InsetOptions};
pub use mirror_array::{
    array_fit_curve, array_fit_length, array_linear, array_linear_bounded, array_radial,
    array_radial_ex, array_radial_ex_bounded, array_radial_with_radius, curve_path_length,
    mirror_mesh,
};
pub use smooth_repair::{
    bridge_edge_loops, bridge_face_loops, bridge_face_loops_ex, repair_mesh,
    taubin_smooth_in_place, BridgeOptions,
};
pub use subsurf::{
    shell_solid, subdivide_mesh_linear, subsurf_catmull_clark, subsurf_catmull_clark_creased,
    subsurf_catmull_clark_ex, try_subsurf_with_options, SubsurfBoundarySmooth, SubsurfOptions,
    SubsurfType, SubsurfUvSmooth,
};
pub use vcolor::{op_vcolor, VColorParams};
pub mod bisect_mirror;
pub mod cleanup;
pub mod connect;
pub mod convert;
pub mod create;
pub mod edge_ops;
pub mod fill_ops;
pub mod knife;
pub mod merge_ops;
pub mod placement;
pub mod region_extend;
pub mod split_separate;
pub mod subdivide_edges;
pub mod transform_verts;

pub use bisect_mirror::{bisect_plane_ex, mirror_mesh_ex};
pub use cleanup::{
    fill_attribute_alpha, flip_faces, recalc_outside_normals, remove_doubles, smooth_laplacian_verts,
};
pub use connect::{
    connect_concave, connect_nonplanar, connect_nonplanar_ex, connect_pair, connect_verts,
    curve_edge_loops_between_selected, curve_edge_loops_spline, edgenet_faces, fill_edgeloop,
};
pub use convert::{
    mesh_convert, triangulate_faces, triangulate_faces_ex, triangulate_faces_with_method,
    unsubdivide_faces, NgonTriangulateMethod,
};
pub use create::{
    create_geometry, dupe_faces, fill_grid, hull_verts, primitive_mesh, primitive_mesh_ex,
};
pub use edge_ops::{
    beautify_faces, beautify_faces_with_method, edge_loop_from_edge, rotate_edges, split_edges,
    split_edges_by_angle, subdivide_edgering, subdivide_edgering_ex, wireframe_faces,
    BeautifyMethod, EdgeRingInterp,
};
pub use fill_ops::{
    contextual_create, flip_quad_tessellation, grid_fill_loop, holes_fill_selected,
};
pub use knife::knife_cut;
pub use merge_ops::{collapse_edges, find_doubles, pointmerge_verts, weld_verts};
pub use placement::{
    apply_proportional_translation, proportional_weights, slide_vert_along_edge,
    subdivide_fractal, ProportionalFalloff,
};
pub use region_extend::{
    delete_selected, region_extend_faces, region_extend_verts, DeleteMode,
};
pub use split_separate::{
    duplicate_verts_edges_faces, separate_selected_faces, split_selected_faces,
};
pub use subdivide_edges::{
    subdivide_edge_list, subdivide_edges_ex, SubdivideOptions, SubdivideQuadCornerType,
};
pub use transform_verts::{
    circularize_verts, circularize_verts_ex, fit_edge_loops_to_annotation, flatten_verts,
    flatten_verts_ex, offset_edgeloops, offset_edgeloops_ex, planar_faces, planar_faces_ex,
    relax_edge_loops, relax_edge_loops_ex, space_edge_loops_evenly, space_edge_loops_evenly_ex,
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

/// Dissolve vertices with Blender BMesh dissolve_verts semantics
/// (audit A1 residual): non-edge-pair verts (valence != 2) are removed
/// by joining the faces across every incident edge (BM_faces_join_pair
/// with spike cleanup); edge-pair verts (exactly two incident edges)
/// collapse into their first neighbor. Degenerate corners drop with
/// their corner-layer entries; unreferenced dissolved verts compact away.
pub fn dissolve_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    for &vi in vert_indices {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] dissolve_verts index {vi} out of range"));
        }
    }
    let dissolve: std::collections::BTreeSet<usize> = vert_indices.iter().copied().collect();
    let adjacency_of = |m: &PolyMesh| -> Vec<std::collections::BTreeSet<usize>> {
        let mut adjacency: Vec<std::collections::BTreeSet<usize>> =
            vec![std::collections::BTreeSet::new(); m.verts.len()];
        for face in &m.faces {
            let k = face.verts.len();
            for i in 0..k {
                let a = face.verts[i];
                let b = face.verts[(i + 1) % k];
                if a != b && a < adjacency.len() && b < adjacency.len() {
                    adjacency[a].insert(b);
                    adjacency[b].insert(a);
                }
            }
        }
        adjacency
    };
    let orig_adjacency = adjacency_of(mesh);
    let pair_verts: std::collections::BTreeSet<usize> = dissolve
        .iter()
        .copied()
        .filter(|&v| orig_adjacency[v].len() == 2)
        .collect();

    let mut out = mesh.clone();
    // Phase 1: face joins across every edge incident to a non-pair vert.
    for &v in &dissolve {
        if pair_verts.contains(&v) {
            continue;
        }
        let neighbors: Vec<usize> = orig_adjacency[v].iter().copied().collect();
        for nbr in neighbors {
            join_pair_across_edge(&mut out, v, nbr, op_id);
        }
    }

    // Phase 2: collapse edge-pair verts into their first neighbor
    // (current adjacency), resolving chains/cycles, dropping degenerate
    // corners together with their layer entries (audit A16 theme).
    if !pair_verts.is_empty() {
        let adjacency = adjacency_of(&out);
        let mut remap: Vec<usize> = (0..out.verts.len()).collect();
        for &v in &pair_verts {
            if let Some(&first) = adjacency[v].iter().next() {
                remap[v] = first;
            }
        }
        // Resolve chains (a collapsed vert may point at another collapsed
        // vert); mutual collapses form cycles, broken at the smallest
        // index so resolution always terminates (audit A1 hang fix).
        for i in 0..remap.len() {
            let mut chain: Vec<usize> = Vec::new();
            let mut cur = i;
            let root = loop {
                if remap[cur] == cur {
                    break cur;
                }
                if let Some(pos) = chain.iter().position(|&x| x == cur) {
                    break *chain[pos..].iter().min().unwrap();
                }
                chain.push(cur);
                cur = remap[cur];
            };
            for &n in &chain {
                remap[n] = root;
            }
            remap[i] = root;
        }
        let src = std::mem::replace(&mut out, PolyMesh::new());
        fn filter_corners<T: Clone>(arr: &[T], kept: &[usize]) -> Vec<T> {
            kept.iter().map(|&p| arr[p].clone()).collect()
        }
        let mut compact: std::collections::BTreeMap<usize, usize> =
            std::collections::BTreeMap::new();
        let mut verts: Vec<Vec3> = Vec::new();
        let mut new_index = |old: usize, verts: &mut Vec<Vec3>| -> usize {
            *compact.entry(old).or_insert_with(|| {
                verts.push(src.verts[old]);
                verts.len() - 1
            })
        };
        let mut collapsed = src.clone();
        collapsed.verts.clear();
        collapsed.faces.clear();
        let mut face_sources: Vec<(usize, Vec<usize>)> = Vec::with_capacity(src.faces.len());
        for (fi, face) in src.faces.iter().enumerate() {
            let arity = face.verts.len();
            let mut mapped: Vec<usize> = Vec::new();
            let mut kept: Vec<usize> = Vec::new();
            for (pos, &vi) in face.verts.iter().enumerate() {
                let ni = new_index(remap[vi], &mut verts);
                if mapped.last() != Some(&ni) {
                    mapped.push(ni);
                    kept.push(pos);
                }
            }
            if mapped.len() >= 3 && mapped.first() == mapped.last() {
                mapped.pop();
                kept.pop();
            }
            if mapped.len() < 3 {
                continue;
            }
            let mut nf = face.clone();
            nf.verts = mapped.into_iter().collect();
            if nf.uvs.len() == arity {
                nf.uvs = filter_corners(&face.uvs, &kept);
            } else {
                nf.uvs.clear();
            }
            if nf.colors.len() == arity {
                nf.colors = filter_corners(&face.colors, &kept);
            } else {
                nf.colors.clear();
            }
            if nf.corner_normals.len() == arity {
                nf.corner_normals = filter_corners(&face.corner_normals, &kept);
            } else {
                nf.corner_normals.clear();
            }
            nf.op_id = op_id;
            collapsed.faces.push(nf);
            face_sources.push((fi, kept));
        }
        collapsed.verts = verts;
        let mut old_of_new: Vec<usize> = vec![0; collapsed.verts.len()];
        for (&old, &new_i) in &compact {
            old_of_new[new_i] = old;
        }
        let mut old_to_new: Vec<usize> = vec![usize::MAX; src.verts.len()];
        for (old, &root) in remap.iter().enumerate() {
            if let Some(&ni) = compact.get(&root) {
                old_to_new[old] = ni;
            }
        }
        PolyMesh::remap_face_corner_attrs_from_sources(&src, &mut collapsed, &face_sources);
        PolyMesh::remap_vertex_attrs(&src, &mut collapsed, &old_of_new);
        PolyMesh::remap_edge_attrs(&src, &mut collapsed, &old_to_new);
        out = collapsed;
    }

    // Phase 3: orphan dissolved verts (unreferenced after joins) compact away.
    out.compact_unused_verts();
    Ok(out)
}

/// Merge the two faces sharing the undirected edge {a, b} into one face
/// (Blender BM_faces_join_pair, audit A1 residual), splicing corner
/// arrays and named UV entries identically and despiking repeated
/// vertices. No-op unless exactly two consistently-oriented faces share
/// the edge and the merged loop despikes to a simple polygon.
fn join_pair_across_edge(out: &mut PolyMesh, a: usize, b: usize, op_id: u32) {
    let mut f_ab: Option<(usize, usize)> = None;
    let mut f_ba: Option<(usize, usize)> = None;
    let mut incident = 0usize;
    for (fi, f) in out.faces.iter().enumerate() {
        let k = f.verts.len();
        if k < 3 {
            continue;
        }
        for ci in 0..k {
            let cur = f.verts[ci];
            let nxt = f.verts[(ci + 1) % k];
            if cur == a && nxt == b {
                incident += 1;
                if f_ab.is_none() {
                    f_ab = Some((fi, ci));
                }
            } else if cur == b && nxt == a {
                incident += 1;
                if f_ba.is_none() {
                    f_ba = Some((fi, ci));
                }
            }
        }
    }
    if incident != 2 {
        return;
    }
    let (Some((f1, p1)), Some((f2, p2))) = (f_ab, f_ba) else {
        return;
    };
    if f1 == f2 {
        return;
    }
    let face1 = out.faces[f1].clone();
    let face2 = out.faces[f2].clone();
    let k1 = face1.verts.len();
    let k2 = face2.verts.len();
    // Corner refs (side, pos): side 0 = face1, 1 = face2. Sequence runs
    // from just after b in face1 (excluding a) on into face2 from just
    // after a (excluding b).
    let mut seq: Vec<(u8, usize)> = Vec::with_capacity(k1 + k2);
    for t in 1..k1 {
        seq.push((0, (p1 + t) % k1));
    }
    for t in 1..k2 {
        seq.push((1, (p2 + t) % k2));
    }
    let vert_of = |e: &(u8, usize)| -> usize {
        if e.0 == 0 { face1.verts[e.1] } else { face2.verts[e.1] }
    };
    // Despike (audit A22/A1): only single-vert backtrack spikes
    // (v, x, v) are removed, as in Blender's BM_faces_join_pair spiking
    // cleanup. Any other repeated vertex means the join would pinch
    // the loop — reject it and leave both faces untouched.
    loop {
        let mut spike: Option<(usize, usize)> = None;
        let mut reject = false;
        'outer: for i in 0..seq.len() {
            for j in (i + 1)..seq.len() {
                if vert_of(&seq[i]) == vert_of(&seq[j]) {
                    if j == i + 2 {
                        spike = Some((i, j));
                    } else {
                        reject = true;
                    }
                    break 'outer;
                }
            }
        }
        if reject {
            return;
        }
        let Some((i, j)) = spike else { break };
        seq.drain((i + 1)..=j);
        if seq.len() < 3 {
            return;
        }
    }
    if seq.len() < 3 {
        return;
    }
    let mut nf = face1.clone();
    nf.verts = seq.iter().map(|e| vert_of(e)).collect();
    nf.op_id = op_id;
    if face1.uvs.len() == k1 && face2.uvs.len() == k2 {
        nf.uvs = seq
            .iter()
            .map(|e| if e.0 == 0 { face1.uvs[e.1] } else { face2.uvs[e.1] })
            .collect();
    } else {
        nf.uvs.clear();
    }
    if face1.colors.len() == k1 && face2.colors.len() == k2 {
        nf.colors = seq
            .iter()
            .map(|e| if e.0 == 0 { face1.colors[e.1] } else { face2.colors[e.1] })
            .collect();
    } else {
        nf.colors.clear();
    }
    if face1.corner_normals.len() == k1 && face2.corner_normals.len() == k2 {
        nf.corner_normals = seq
            .iter()
            .map(|e| if e.0 == 0 { face1.corner_normals[e.1] } else { face2.corner_normals[e.1] })
            .collect();
    } else {
        nf.corner_normals.clear();
    }
    fn splice_named_layers<T: Copy>(
        layers: &mut std::collections::BTreeMap<String, Vec<Vec<T>>>,
        f1: usize,
        k1: usize,
        f2: usize,
        k2: usize,
        seq: &[(u8, usize)],
    ) {
        let (keep, drop) = if f1 < f2 { (f1, f2) } else { (f2, f1) };
        for l in layers.values_mut() {
            let entry = match (l.get(f1), l.get(f2)) {
                (Some(a1), Some(a2)) if a1.len() == k1 && a2.len() == k2 => seq
                    .iter()
                    .map(|e| if e.0 == 0 { a1[e.1] } else { a2[e.1] })
                    .collect(),
                _ => Vec::new(),
            };
            if drop < l.len() {
                l.remove(drop);
            }
            if keep < l.len() {
                l[keep] = entry;
            }
        }
    }
    let (keep, drop) = if f1 < f2 { (f1, f2) } else { (f2, f1) };
    let sharp_merged = out.sharp_faces.contains(&f1) || out.sharp_faces.contains(&f2);
    out.faces[keep] = nf;
    out.faces.remove(drop);
    splice_named_layers(&mut out.uv_layers, f1, k1, f2, k2, &seq);
    splice_named_layers(&mut out.color_layers, f1, k1, f2, k2, &seq);
    out.sharp_faces = out
        .sharp_faces
        .iter()
        .filter_map(|&fi| {
            if fi == drop {
                None
            } else if fi == keep {
                sharp_merged.then_some(keep)
            } else if fi > drop {
                Some(fi - 1)
            } else {
                Some(fi)
            }
        })
        .collect();
    if sharp_merged {
        out.sharp_faces.insert(keep);
    }
}
/// Options for spin_verts_ex (Blender BMesh spin operator slots).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpinOptions {
    pub angle_deg: f64,
    pub steps: usize,
    pub screw_offset: f64,
    /// Duplicate mode: rotated copies per step, no connecting walls.
    /// Extrude mode (false) walls consecutive rings and copies faces.
    pub duplicate: bool,
    /// Extrude mode only: splice the final step back to the originals
    /// (requires 360deg total, zero offset, steps >= 3).
    pub merge: bool,
}

impl Default for SpinOptions {
    fn default() -> Self {
        Self {
            angle_deg: 90.0,
            steps: 1,
            screw_offset: 0.0,
            duplicate: false,
            merge: false,
        }
    }
}

/// Spins selected vertices around an axis through center (Blender BMesh spin
/// operator), legacy extrude-mode entry point (audit A4): wall strips
/// between successive rotation steps plus rotated copies of incident
/// faces at each step. Prefer spin_verts_ex for duplicate/merge modes.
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
    spin_verts_ex(
        mesh,
        vert_indices,
        center,
        axis,
        &SpinOptions {
            angle_deg,
            steps,
            screw_offset,
            duplicate: false,
            merge: false,
        },
        op_id,
    )
}

fn spin_rotate_dir(v: Vec3, axis_u: Vec3, angle: f64) -> Vec3 {
    let (s, c) = angle.sin_cos();
    v * c + axis_u.cross(v) * s + axis_u * (axis_u.dot(v) * (1.0 - c))
}

pub fn spin_verts_ex(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    center: Vec3,
    axis: Vec3,
    opts: &SpinOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if vert_indices.is_empty() {
        return Err("[CHECK] spin_verts needs at least one vertex".into());
    }
    if !(axis.len() > 1e-12)
        || !center.x.is_finite()
        || !center.y.is_finite()
        || !center.z.is_finite()
        || !opts.angle_deg.is_finite()
        || !opts.screw_offset.is_finite()
    {
        return Err("[CHECK] spin_verts axis/angle/offset must be finite with non-zero axis".into());
    }
    // Audit A4: steps were silently clamped to 1..256; validate instead.
    if opts.steps == 0 {
        return Err("[CHECK] spin_verts steps must be at least 1".into());
    }
    if opts.steps > 256 {
        return Err(format!("[CHECK] spin_verts steps {} exceeds maximum 256", opts.steps));
    }
    let full_turn = {
        let m = opts.angle_deg.rem_euclid(360.0);
        m < 1e-9 || m > 360.0 - 1e-9
    };
    let merge = opts.merge && !opts.duplicate;
    if merge && !(full_turn && opts.screw_offset == 0.0 && opts.steps >= 3) {
        return Err(
            "[CHECK] spin merge requires steps >= 3, a full 360deg turn and zero screw offset"
                .into(),
        );
    }
    let axis_u = axis.normalized();
    let steps = opts.steps;
    let total_rad = opts.angle_deg.to_radians();
    let selected: std::collections::BTreeSet<usize> = vert_indices.iter().copied().collect();
    for &vi in &selected {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] spin_verts index {vi} out of range"));
        }
    }
    let rotate_at = |vi: usize, step: usize| -> Vec3 {
        let frac = step as f64 / steps as f64;
        let rel = mesh.verts[vi] - center;
        let rotated = spin_rotate_dir(rel, axis_u, total_rad * frac);
        center + rotated + axis_u * (opts.screw_offset * frac)
    };
    let mut out = mesh.clone();
    let vn_aligned = mesh.vertex_normals.len() == mesh.verts.len();
    let skin_aligned = mesh.skin_vertices.len() == mesh.verts.len();
    let mask_aligned = mesh.sculpt_mask.len() == mesh.verts.len();
    let push_vert_row = |out: &mut PolyMesh, src_vi: usize, step: usize| {
        if vn_aligned {
            let ang = total_rad * step as f64 / steps as f64;
            out.vertex_normals
                .push(spin_rotate_dir(mesh.vertex_normals[src_vi], axis_u, ang));
        }
        if skin_aligned {
            out.skin_vertices.push(mesh.skin_vertices[src_vi].clone());
        }
        if mask_aligned {
            out.sculpt_mask.push(mesh.sculpt_mask[src_vi]);
        }
        if let Some(&w) = mesh.vertex_creases.get(&src_vi) {
            let new_vi = out.verts.len();
            out.vertex_creases.insert(new_vi, w);
        }
    };
    let mut new_faces: Vec<Face> = Vec::new();
    let mut new_face_sources: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut new_vert_origins: Vec<usize> = (0..mesh.verts.len()).collect();
    let incident: Vec<bool> = mesh
        .faces
        .iter()
        .map(|f| f.verts.iter().any(|vi| selected.contains(vi)))
        .collect();
    if opts.duplicate {
        // Duplicate mode: fully disjoint rotated copies per step, no walls.
        for step in 1..=steps {
            let mut map: std::collections::BTreeMap<usize, usize> =
                std::collections::BTreeMap::new();
            for (fi, face) in mesh.faces.iter().enumerate() {
                if !incident[fi] {
                    continue;
                }
                let mut nf = face.clone();
                nf.verts = face
                    .verts
                    .iter()
                    .map(|&vi| {
                        *map.entry(vi).or_insert_with(|| {
                            push_vert_row(&mut out, vi, step);
                            new_vert_origins.push(vi);
                            let id = out.verts.len();
                            out.verts.push(rotate_at(vi, step));
                            id
                        })
                    })
                    .collect();
                nf.op_id = op_id;
                if face.corner_normals.len() == face.verts.len() {
                    let ang = total_rad * step as f64 / steps as f64;
                    for n in &mut nf.corner_normals {
                        *n = spin_rotate_dir(*n, axis_u, ang);
                    }
                }
                new_faces.push(nf);
                new_face_sources.push((fi, (0..face.verts.len()).collect()));
            }
        }
    } else {
        // Extrude mode: per-step maps for selected verts (final step maps
        // to originals when merging), face copies per step, walls between rings.
        let last_new_step = if merge { steps - 1 } else { steps };
        let mut step_maps: Vec<std::collections::BTreeMap<usize, usize>> = Vec::new();
        for step in 1..=last_new_step {
            let mut map = std::collections::BTreeMap::new();
            for &vi in &selected {
                push_vert_row(&mut out, vi, step);
                new_vert_origins.push(vi);
                let id = out.verts.len();
                out.verts.push(rotate_at(vi, step));
                map.insert(vi, id);
            }
            step_maps.push(map);
        }
        let resolve = |step_maps: &Vec<std::collections::BTreeMap<usize, usize>>,
                       ring: usize,
                       vi: usize|
         -> usize {
            if ring == 0 || !selected.contains(&vi) || (merge && ring == steps) {
                vi
            } else {
                step_maps[ring - 1][&vi]
            }
        };
        for step in 1..=steps {
            // Emit end-cap faces only on the final step when NOT merging 360deg
            // (eliminates interior partition baffles on intermediate steps, audit A4 / G-A-04).
            let emit_end_cap = !merge && step == steps;
            if emit_end_cap {
                for (fi, face) in mesh.faces.iter().enumerate() {
                    if !incident[fi] || !face.verts.iter().all(|vi| selected.contains(vi)) {
                        continue;
                    }
                    let mut nf = face.clone();
                    nf.verts = face
                        .verts
                        .iter()
                        .map(|&vi| step_maps[step - 1][&vi])
                        .collect();
                    nf.op_id = op_id;
                    if face.corner_normals.len() == face.verts.len() {
                        let ang = total_rad * step as f64 / steps as f64;
                        for n in &mut nf.corner_normals {
                            *n = spin_rotate_dir(*n, axis_u, ang);
                        }
                    }
                    new_faces.push(nf);
                    new_face_sources.push((fi, (0..face.verts.len()).collect()));
                }
            }
            // Walls between ring step-1 and ring step.
            for (fi, face) in mesh.faces.iter().enumerate() {
                let m = face.verts.len();
                if m < 2 {
                    continue;
                }
                let uv_map = op_uv_map(face);
                let has_uvs = face.uvs.len() == m;
                let has_col = face.colors.len() == m;
                let has_cn = face.corner_normals.len() == m;
                for i in 0..m {
                    let a = face.verts[i];
                    let b = face.verts[(i + 1) % m];
                    if !selected.contains(&a) && !selected.contains(&b) {
                        continue;
                    }
                    let quad = [
                        resolve(&step_maps, step - 1, a),
                        resolve(&step_maps, step, a),
                        resolve(&step_maps, step, b),
                        resolve(&step_maps, step - 1, b),
                    ];
                    if !(quad.windows(2).all(|w| w[0] != w[1]) && quad[0] != quad[3]) {
                        continue;
                    }
                    let mut nf = face.clone();
                    nf.verts = smallvec::smallvec![quad[0], quad[1], quad[2], quad[3]];
                    nf.op_id = op_id;
                    if has_uvs {
                        let (ua, ub) = (uv_map[&a], uv_map[&b]);
                        nf.uvs = vec![ua, ua, ub, ub];
                    } else {
                        nf.uvs.clear();
                    }
                    if has_col {
                        let (ca, cb) = (face.colors[i], face.colors[(i + 1) % m]);
                        nf.colors = vec![ca, ca, cb, cb];
                    } else {
                        nf.colors.clear();
                    }
                    if has_cn {
                        let (na, nb) = (face.corner_normals[i], face.corner_normals[(i + 1) % m]);
                        let a0 = total_rad * (step - 1) as f64 / steps as f64;
                        let a1 = total_rad * step as f64 / steps as f64;
                        nf.corner_normals = vec![
                            spin_rotate_dir(na, axis_u, a0),
                            spin_rotate_dir(na, axis_u, a1),
                            spin_rotate_dir(nb, axis_u, a1),
                            spin_rotate_dir(nb, axis_u, a0),
                        ];
                    } else {
                        nf.corner_normals.clear();
                    }
                    new_faces.push(nf);
                    new_face_sources.push((fi, vec![i, i, (i + 1) % m, (i + 1) % m]));
                }
            }
        }
    }
    if !vn_aligned {
        out.vertex_normals.clear();
    }
    if !skin_aligned {
        out.skin_vertices.clear();
    }
    if !mask_aligned {
        out.sculpt_mask.clear();
    }
    // Reindex Point named_attributes across newly appended vertices while keeping rotated normals.
    let mut point_pending = Vec::new();
    for (name, sattr) in mesh.named_attributes.iter() {
        if sattr.domain == crate::core::model::attributes::AttributeDomain::Point {
            let s = sattr.storage.reindex(&new_vert_origins);
            point_pending.push(crate::core::model::attributes::NamedAttribute::new(
                name.clone(),
                crate::core::model::attributes::AttributeDomain::Point,
                s,
            ));
        }
    }
    for attr in point_pending {
        let _ = out.set_named_attribute(attr);
    }
    let all_face_sources: Vec<(usize, Vec<usize>)> = (0..mesh.faces.len())
        .map(|fi| (fi, (0..mesh.faces[fi].verts.len()).collect()))
        .chain(new_face_sources)
        .collect();
    out.faces.extend(new_faces);
    PolyMesh::remap_face_corner_attrs_from_sources(mesh, &mut out, &all_face_sources);
    Ok(out)
}

pub(super) fn merge_face_pair(a: &[usize], b: &[usize], edge: (usize, usize)) -> Option<Vec<usize>> {
    let (ea, eb) = edge;
    // Directed segment of `loopv` from `from` to `to` following loop order.
    fn segment(loopv: &[usize], from: usize, to: usize) -> Option<Vec<usize>> {
        let start = loopv.iter().position(|&v| v == from)?;
        let mut out = Vec::new();
        let mut i = start;
        loop {
            out.push(loopv[i]);
            if loopv[i] == to {
                break;
            }
            i = (i + 1) % loopv.len();
            if out.len() > loopv.len() {
                return None;
            }
        }
        Some(out)
    }
    // The shared edge is traversed tail->head in each loop; for consistently
    // wound faces head_a == tail_b and tail_a == head_b, so the merged cycle
    // is segment_a(head_a -> tail_a) followed by segment_b(tail_a -> head_a)
    // (each the long way around its loop), dropping the duplicated junction
    // vertices. (The previous rotation-based construction assumed one specific
    // traversal direction for the first face and could emit a duplicated
    // vertex for the opposite winding.)
    let traverses = |loopv: &[usize], from: usize, to: usize| -> bool {
        loopv
            .iter()
            .position(|&v| v == from)
            .is_some_and(|i| loopv[(i + 1) % loopv.len()] == to)
    };
    let (head_a, tail_a) = if traverses(a, ea, eb) {
        (eb, ea)
    } else if traverses(a, eb, ea) {
        (ea, eb)
    } else {
        return None;
    };
    let a_forward = segment(a, head_a, tail_a)?;
    let b_forward = segment(b, tail_a, head_a)?;
    if a_forward.len() < 3 || b_forward.len() < 3 {
        return None;
    }
    let mut merged = a_forward;
    merged.extend_from_slice(&b_forward[1..b_forward.len() - 1]);
    if merged.len() < 3 {
        None
    } else {
        Some(merged)
    }
}

/// Boundary loop of the union of faces `f1` and `f2`: undirected loop edges
/// occurring in exactly one of the two faces, walked into a cycle (oriented
/// like `f1`). Handles faces sharing a whole path of edges, where a
/// single-edge splice would duplicate vertices. `None` when the boundary is
/// not a single simple cycle.
pub(super) fn dissolve_union_loop(mesh: &PolyMesh, f1: usize, f2: usize) -> Option<Vec<usize>> {
    let sorted = |a: usize, b: usize| if a < b { (a, b) } else { (b, a) };
    let mut count: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for fi in [f1, f2] {
        let verts = &mesh.faces[fi].verts;
        let m = verts.len();
        if m < 3 {
            return None;
        }
        for i in 0..m {
            let a = verts[i];
            let b = verts[(i + 1) % m];
            if a == b {
                return None;
            }
            *count.entry(sorted(a, b)).or_default() += 1;
        }
    }
    let mut adjacency: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (&(a, b), &c) in &count {
        if c == 1 {
            adjacency.entry(a).or_default().push(b);
            adjacency.entry(b).or_default().push(a);
        }
    }
    if adjacency.is_empty() || adjacency.values().any(|ns| ns.len() != 2) {
        return None;
    }
    let start = *adjacency.keys().next()?;
    let mut loop_out = vec![start];
    let mut prev = usize::MAX;
    let mut curr = start;
    loop {
        let ns = &adjacency[&curr];
        let next = if ns[0] != prev { ns[0] } else { ns[1] };
        if next == start {
            break;
        }
        if loop_out.contains(&next) || loop_out.len() > adjacency.len() {
            return None;
        }
        loop_out.push(next);
        prev = curr;
        curr = next;
    }
    if loop_out.len() != adjacency.len() || loop_out.len() < 3 {
        return None;
    }
    // Orient like f1: compare Newell normals.
    let newell = |verts: &[usize]| -> Vec3 {
        let mut n = Vec3::ZERO;
        let m = verts.len();
        for i in 0..m {
            let a = mesh.verts[verts[i]];
            let b = mesh.verts[verts[(i + 1) % m]];
            n += a.cross(b);
        }
        n
    };
    let a_verts: Vec<usize> = mesh.faces[f1].verts.iter().copied().collect();
    if newell(&loop_out).dot(newell(&a_verts)) < 0.0 {
        loop_out.reverse();
    }
    Some(loop_out)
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

/// Options for dissolve_edges_ex (Blender BMesh dissolve_edges slots).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DissolveEdgesOptions {
    /// Endpoint-vert dissolution angle threshold in degrees (Blender
    /// angle_threshold, default 180 = dissolve all edge-pair endpoints).
    /// Face-pair merges themselves are unconditional for selected
    /// manifold edges.
    pub angle_threshold_deg: f64,
    /// Also dissolve endpoint verts that become edge-pairs after merging.
    pub use_verts: bool,
    /// Preserve quads: do not dissolve a tri-tri corner vert when doing
    /// so would collapse the joined quad back to a triangle or wire.
    pub use_preserve_quads: bool,
}

impl Default for DissolveEdgesOptions {
    fn default() -> Self {
        Self {
            angle_threshold_deg: 180.0,
            use_verts: false,
            use_preserve_quads: false,
        }
    }
}

/// Dissolves selected edges shared by exactly two faces, merging each pair into one
/// polygon (Blender BMesh dissolve_edges; audit A3: corner layers splice
/// with the merged loop via join_pair_across_edge, named layers stay
/// aligned instead of keeping the first face's stale arrays).
pub fn dissolve_edges(mesh: &PolyMesh, sel: &EdgeSelector, op_id: u32) -> Result<PolyMesh, String> {
    dissolve_edges_ex(mesh, sel, &DissolveEdgesOptions::default(), op_id)
}

pub fn dissolve_edges_ex(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    opts: &DissolveEdgesOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !opts.angle_threshold_deg.is_finite() {
        return Err("[CHECK] dissolve_edges angle_threshold must be finite".into());
    }
    let angle_eps_rad = 1e-4f64.to_radians();
    let dissolve_all = opts.angle_threshold_deg > 180.0 - 1e-4;
    let use_verts = opts.use_verts && opts.angle_threshold_deg > 1e-4;
    let targets: BTreeSet<(usize, usize)> = sel
        .select(mesh)
        .into_iter()
        .map(|(a, b)| if a < b { (a, b) } else { (b, a) })
        .collect();

    // Mark vert-dissolve candidates on the ORIGINAL mesh (Blender marks
    // before merging): endpoints of selected manifold edges, minus the
    // preserve-quads guard. Chain following is simplified: endpoints of
    // every selected edge are marked directly (chain middles are thus
    // marked whenever consecutive chain edges are selected).
    let orig_adjacency = op_adjacency(mesh);
    let mut vert_candidates: BTreeSet<usize> = BTreeSet::new();
    let mut chain_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    if use_verts {
        let orig_map = edge_face_map(mesh);
        let mut tagged_count: std::collections::HashMap<usize, usize> =
            std::collections::HashMap::new();
        for &(a, b) in &targets {
            *tagged_count.entry(a).or_insert(0) += 1;
            *tagged_count.entry(b).or_insert(0) += 1;
            if orig_adjacency[a].len() == 2 || orig_adjacency[b].len() == 2 {
                chain_edges.insert((a, b));
            }
        }
        for &(a, b) in &targets {
            let Some(faces) = orig_map.get(&(a, b)) else {
                continue;
            };
            if faces.len() != 2 {
                continue;
            }
            for v_edge in [a, b] {
                if opts.use_preserve_quads
                    && mesh.faces[faces[0]].verts.len() == 3
                    && mesh.faces[faces[1]].verts.len() == 3
                    && tagged_count.get(&v_edge).copied().unwrap_or(0) == 1
                {
                    continue;
                }
                vert_candidates.insert(v_edge);
            }
        }
    }

    let mut out = mesh.clone();
    for &edge in &targets {
        join_pair_across_edge(&mut out, edge.0, edge.1, op_id);
    }

    if use_verts && !vert_candidates.is_empty() {
        // Angle test pass on the post-merge mesh (Blender evaluates all
        // candidates before dissolving any, so neighbors do not shift
        // each other's angles). Chain edges skip the angle test.
        let adjacency = op_adjacency(&out);
        let mut collapse: Vec<usize> = Vec::new();
        for &v in &vert_candidates {
            if v >= out.verts.len() || adjacency[v].len() != 2 {
                continue;
            }
            let mut nbrs = adjacency[v].iter().copied();
            let (n1, n2) = (nbrs.next().unwrap(), nbrs.next().unwrap());
            let canon = |x: usize, y: usize| if x < y { (x, y) } else { (y, x) };
            let is_chain = chain_edges.contains(&canon(v, n1))
                || chain_edges.contains(&canon(v, n2));
            if !dissolve_all && !is_chain {
                let blended = dissolve_edge_pair_blended_angle(&out, v, n1, n2);
                if blended > opts.angle_threshold_deg.to_radians() - angle_eps_rad {
                    continue;
                }
            }
            collapse.push(v);
        }
        if !collapse.is_empty() {
            out = dissolve_verts(&out, &collapse, op_id)?;
        }
    }
    Ok(out)
}

/// Blended edge-pair angle at vert v (deviation from straight, radians):
/// pi - raw angle, blended toward the around-normal deviation by
/// raw_factor = clamp(-dot(face normals), 0, 1) (Blender
/// bmo_vert_calc_edge_angle_blended).
fn dissolve_edge_pair_blended_angle(mesh: &PolyMesh, v: usize, n1: usize, n2: usize) -> f64 {
    let pv = mesh.verts[v];
    let e1 = mesh.verts[n1] - pv;
    let e2 = mesh.verts[n2] - pv;
    if e1.len_sq() < 1e-24 || e2.len_sq() < 1e-24 {
        return 0.0;
    }
    let raw_angle = e1
        .normalized()
        .dot(e2.normalized())
        .clamp(-1.0, 1.0)
        .acos();
    let raw = std::f64::consts::PI - raw_angle;
    // Face pair along first edge (v, n1): manifold (exactly 2 faces)?
    let mut pair: Vec<usize> = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        let k = f.verts.len();
        for ci in 0..k {
            let (a, b) = (f.verts[ci], f.verts[(ci + 1) % k]);
            if (a == v && b == n1) || (a == n1 && b == v) {
                pair.push(fi);
                break;
            }
        }
    }
    if pair.len() != 2 {
        return raw;
    }
    let na = mesh.face_normal(pair[0]);
    let nb = mesh.face_normal(pair[1]);
    let raw_factor = (-na.dot(nb)).clamp(0.0, 1.0);
    if raw_factor <= 0.0 {
        return raw;
    }
    // Vertex normal from incident faces; project edges onto its plane.
    let mut vn = Vec3::ZERO;
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.verts.contains(&v) {
            vn += mesh.face_normal(fi);
        }
    }
    if vn.len_sq() < 1e-24 {
        return raw;
    }
    let axis = vn.normalized();
    let proj = |e: Vec3| e - axis * e.dot(axis);
    let (p1, p2) = (proj(e1), proj(e2));
    if p1.len_sq() < 1e-24 || p2.len_sq() < 1e-24 {
        return raw;
    }
    let normal_angle = p1
        .normalized()
        .dot(p2.normalized())
        .clamp(-1.0, 1.0)
        .acos();
    let normal_dev = std::f64::consts::PI - normal_angle;
    raw * (1.0 - raw_factor) + normal_dev * raw_factor
}

/// Options for [`dissolve_limited`] (Blender `dissolve_limit` operator slots).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DissolveLimitedOptions {
    /// Angle limit in degrees; clamped to [0, 90] like Blender's pi/2 clamp.
    pub angle_limit_deg: f64,
    /// Never dissolve across material / analytic-surface boundaries.
    pub delimit_material: bool,
    /// Never dissolve across UV seams.
    pub delimit_uv: bool,
}

impl Default for DissolveLimitedOptions {
    fn default() -> Self {
        Self {
            angle_limit_deg: 5.0,
            delimit_material: true,
            delimit_uv: true,
        }
    }
}

fn dissolve_uv_contiguous(mesh: &PolyMesh, f1: usize, f2: usize, edge: (usize, usize)) -> bool {
    let uv_at = |fi: usize, v: usize| -> Option<[f32; 2]> {
        let f = &mesh.faces[fi];
        if f.uvs.len() != f.verts.len() {
            return None;
        }
        f.verts.iter().position(|&x| x == v).map(|i| f.uvs[i])
    };
    match (
        uv_at(f1, edge.0),
        uv_at(f2, edge.0),
        uv_at(f1, edge.1),
        uv_at(f2, edge.1),
    ) {
        (Some(a1), Some(a2), Some(b1), Some(b2)) => a1 == a2 && b1 == b2,
        _ => true,
    }
}

fn dissolve_edge_delimiter(
    mesh: &PolyMesh,
    f1: usize,
    f2: usize,
    edge: (usize, usize),
    opts: DissolveLimitedOptions,
) -> bool {
    if opts.delimit_material {
        let (fa, fb) = (&mesh.faces[f1], &mesh.faces[f2]);
        if fa.mat_id != fb.mat_id || fa.surface != fb.surface {
            return true;
        }
    }
    opts.delimit_uv && !dissolve_uv_contiguous(mesh, f1, f2, edge)
}

/// Blender `bm_edge_calc_dissolve_error`: `-dot(n1, n2)` for contiguous edges,
/// `dot(n1, n2)` otherwise; `None` for non-manifold or delimited edges.
fn dissolve_edge_cost(
    mesh: &PolyMesh,
    edge: (usize, usize),
    opts: DissolveLimitedOptions,
) -> Option<f64> {
    let map = edge_face_map(mesh);
    let faces = map.get(&edge)?;
    if faces.len() != 2 {
        return None;
    }
    let (f1, f2) = (faces[0], faces[1]);
    if dissolve_edge_delimiter(mesh, f1, f2, edge, opts) {
        return None;
    }
    let dot = mesh
        .face_normal(f1)
        .dot(mesh.face_normal(f2))
        .clamp(-1.0, 1.0);
    Some(if dissolve_uv_contiguous(mesh, f1, f2, edge) {
        -dot
    } else {
        dot
    })
}

fn dissolve_vert_neighbors(mesh: &PolyMesh, v: usize) -> Vec<usize> {
    let mut nbrs = Vec::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            if face.verts[i] == v {
                for &w in &[face.verts[(i + m - 1) % m], face.verts[(i + 1) % m]] {
                    if w != v && !nbrs.contains(&w) {
                        nbrs.push(w);
                    }
                }
            }
        }
    }
    nbrs.sort_unstable();
    nbrs
}

/// Blender `bm_vert_edge_face_angle`: (pi - angle at v) times, when the vertex
/// touches a manifold edge and is not a delimiter, the face angle across its
/// first manifold edge, normalized by pi/2.
fn dissolve_vert_cost(mesh: &PolyMesh, v: usize, opts: DissolveLimitedOptions) -> f64 {
    let nbrs = dissolve_vert_neighbors(mesh, v);
    let half_pi = std::f64::consts::FRAC_PI_2;
    let angle_edge = if nbrs.len() == 2 {
        let a = mesh.verts[nbrs[0]] - mesh.verts[v];
        let b = mesh.verts[nbrs[1]] - mesh.verts[v];
        if a.len() <= 1e-15 || b.len() <= 1e-15 {
            half_pi
        } else {
            std::f64::consts::PI - a.normalized().dot(b.normalized()).clamp(-1.0, 1.0).acos()
        }
    } else {
        half_pi
    };
    let mut face_angle: Option<f64> = None;
    let mut vert_delimiter = false;
    let mut incident: Vec<(usize, usize)> = Vec::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        if face.verts.contains(&v) {
            for i in 0..m {
                let a = face.verts[i];
                let b = face.verts[(i + 1) % m];
                if a == v || b == v {
                    let e = if a < b { (a, b) } else { (b, a) };
                    if !incident.contains(&e) {
                        incident.push(e);
                    }
                }
            }
        }
    }
    incident.sort_unstable();
    let map = edge_face_map(mesh);
    for e in incident {
        let Some(faces) = map.get(&e) else { continue };
        if faces.len() != 2 {
            continue;
        }
        if dissolve_edge_delimiter(mesh, faces[0], faces[1], e, opts) {
            vert_delimiter = true;
        }
        if face_angle.is_none() {
            let dot = mesh
                .face_normal(faces[0])
                .dot(mesh.face_normal(faces[1]))
                .clamp(-1.0, 1.0);
            face_angle = Some(dot.acos());
        }
    }
    match face_angle {
        Some(fa) if !vert_delimiter => angle_edge * fa / half_pi,
        _ => angle_edge,
    }
}

/// Limited dissolve (Blender BMesh `dissolve_limit` / `BM_mesh_decimate_dissolve_ex`,
/// kernel parity K10): steepest-first heap over edge costs `-cos(face_angle)`
/// against `-cos(angle_limit)`, merging face pairs; then a heap over degree-2
/// vertices by `bm_vert_edge_face_angle`, collapsing vertices whose cost is
/// below the angle limit. Material/surface and UV delimiters are honored when
/// enabled in `opts`.
pub fn dissolve_limited(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    opts: DissolveLimitedOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !opts.angle_limit_deg.is_finite() {
        return Err("[CHECK] dissolve_limited angle_limit must be finite".into());
    }
    let limit_rad = opts.angle_limit_deg.clamp(0.0, 90.0).to_radians();
    let threshold = -limit_rad.cos();
    let mut out = mesh.clone();
    // Track original (src_fi, src_corner) for every face corner so chained face joins
    // and degree-2 vertex collapses remap UV/color layers, sharp_faces, and NamedAttributes cleanly.
    let mut face_origins: Vec<(usize, Vec<(usize, usize)>)> = mesh
        .faces
        .iter()
        .enumerate()
        .map(|(fi, f)| (fi, (0..f.verts.len()).map(|ci| (fi, ci)).collect()))
        .collect();
    let candidate_edges: Vec<(usize, usize)> = sel.select(mesh);

    #[derive(PartialEq)]
    struct Cand {
        cost: f64,
        edge: (usize, usize),
    }
    impl Eq for Cand {}
    impl PartialOrd for Cand {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Ord for Cand {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            self.cost
                .total_cmp(&other.cost)
                .then_with(|| self.edge.cmp(&other.edge))
        }
    }
    use std::collections::BinaryHeap;
    let mut heap: BinaryHeap<std::cmp::Reverse<Cand>> = BinaryHeap::new();
    for &e in &candidate_edges {
        if let Some(c) = dissolve_edge_cost(&out, e, opts) {
            heap.push(std::cmp::Reverse(Cand { cost: c, edge: e }));
        }
    }
    while let Some(std::cmp::Reverse(cand)) = heap.pop() {
        let Some(cur) = dissolve_edge_cost(&out, cand.edge, opts) else {
            continue;
        };
        if (cur - cand.cost).abs() > 1e-15 {
            heap.push(std::cmp::Reverse(Cand {
                cost: cur,
                edge: cand.edge,
            }));
            continue;
        }
        if cur >= threshold {
            continue;
        }
        let map = edge_face_map(&out);
        let Some(faces) = map.get(&cand.edge) else {
            continue;
        };
        if faces.len() != 2 {
            continue;
        }
        let (f1, f2) = (faces[0], faces[1]);
        // Union-boundary loop: also handles faces that came to share a whole
        // path of edges through earlier merges (single-edge splice would
        // duplicate vertices there).
        let Some(merged) = dissolve_union_loop(&out, f1, f2).or_else(|| {
            merge_face_pair(
                &out.faces[f1].verts.clone(),
                &out.faces[f2].verts.clone(),
                cand.edge,
            )
        }) else {
            continue;
        };
        if merged.len() < 3 {
            continue;
        }
        let mut distinct = true;
        for i in 0..merged.len() {
            for j in (i + 1)..merged.len() {
                if merged[i] == merged[j] {
                    distinct = false;
                }
            }
        }
        if !distinct {
            continue;
        }
        let f1_ref = &out.faces[f1];
        let f2_ref = &out.faces[f2];
        let f1_orig_base = face_origins[f1].0;
        let orig_corner_for = |v: usize| -> Option<(usize, usize)> {
            if let Some(pos) = f1_ref.verts.iter().position(|&x| x == v) {
                return face_origins[f1].1.get(pos).copied();
            }
            if let Some(pos) = f2_ref.verts.iter().position(|&x| x == v) {
                return face_origins[f2].1.get(pos).copied();
            }
            None
        };
        let mut merged_origins: Vec<(usize, usize)> = Vec::with_capacity(merged.len());
        let mut merged_uvs: Vec<[f32; 2]> = Vec::with_capacity(merged.len());
        let mut merged_cols: Vec<[f32; 4]> = Vec::with_capacity(merged.len());
        let mut merged_cns: Vec<Vec3> = Vec::with_capacity(merged.len());
        let had_uvs = f1_ref.uvs.len() == f1_ref.verts.len() || f2_ref.uvs.len() == f2_ref.verts.len();
        let had_cols = f1_ref.colors.len() == f1_ref.verts.len() || f2_ref.colors.len() == f2_ref.verts.len();
        let had_cns = f1_ref.corner_normals.len() == f1_ref.verts.len() || f2_ref.corner_normals.len() == f2_ref.verts.len();
        for &v in &merged {
            let oc = orig_corner_for(v).unwrap_or((f1_orig_base, 0));
            merged_origins.push(oc);
            if had_uvs {
                let uv = f1_ref.verts.iter().position(|&x| x == v)
                    .and_then(|p| f1_ref.uvs.get(p).copied())
                    .or_else(|| f2_ref.verts.iter().position(|&x| x == v).and_then(|p| f2_ref.uvs.get(p).copied()))
                    .unwrap_or([0.0, 0.0]);
                merged_uvs.push(uv);
            }
            if had_cols {
                let col = f1_ref.verts.iter().position(|&x| x == v)
                    .and_then(|p| f1_ref.colors.get(p).copied())
                    .or_else(|| f2_ref.verts.iter().position(|&x| x == v).and_then(|p| f2_ref.colors.get(p).copied()))
                    .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                merged_cols.push(col);
            }
            if had_cns {
                let cn = f1_ref.verts.iter().position(|&x| x == v)
                    .and_then(|p| f1_ref.corner_normals.get(p).copied())
                    .or_else(|| f2_ref.verts.iter().position(|&x| x == v).and_then(|p| f2_ref.corner_normals.get(p).copied()))
                    .unwrap_or(Vec3::Z);
                merged_cns.push(cn);
            }
        }
        let mut merged_face = f1_ref.clone();
        merged_face.verts = merged.into_iter().collect();
        merged_face.op_id = op_id;
        merged_face.uvs = if had_uvs { merged_uvs } else { Vec::new() };
        merged_face.colors = if had_cols { merged_cols } else { Vec::new() };
        merged_face.corner_normals = if had_cns { merged_cns } else { Vec::new() };
        let (hi, lo) = if f1 > f2 { (f1, f2) } else { (f2, f1) };
        out.faces.remove(hi);
        face_origins.remove(hi);
        out.faces[lo] = merged_face;
        face_origins[lo] = (f1_orig_base, merged_origins);
    }

    // Vert phase: degree-2 vertices (edge pairs) by bm_vert_edge_face_angle.
    let mut vert_candidates: Vec<usize> = Vec::new();
    for &(a, b) in &candidate_edges {
        for v in [a, b] {
            if v < out.verts.len() && !vert_candidates.contains(&v) {
                vert_candidates.push(v);
            }
        }
    }
    #[derive(PartialEq)]
    struct VCand {
        cost: f64,
        vert: usize,
    }
    impl Eq for VCand {}
    impl PartialOrd for VCand {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Ord for VCand {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            self.cost.total_cmp(&other.cost).then_with(|| self.vert.cmp(&other.vert))
        }
    }
    let mut vheap: BinaryHeap<std::cmp::Reverse<VCand>> = BinaryHeap::new();
    for &v in &vert_candidates {
        vheap.push(std::cmp::Reverse(VCand {
            cost: dissolve_vert_cost(&out, v, opts),
            vert: v,
        }));
    }
    let mut dead = vec![false; out.verts.len()];
    while let Some(std::cmp::Reverse(cand)) = vheap.pop() {
        let v = cand.vert;
        if v >= out.verts.len() || dead[v] {
            continue;
        }
        let cur = dissolve_vert_cost(&out, v, opts);
        if (cur - cand.cost).abs() > 1e-15 {
            vheap.push(std::cmp::Reverse(VCand { cost: cur, vert: v }));
            continue;
        }
        if cur >= limit_rad {
            continue;
        }
        let nbrs = dissolve_vert_neighbors(&out, v);
        if nbrs.len() != 2 {
            continue;
        }
        let mut valid = true;
        for face in &out.faces {
            let count = face.verts.iter().filter(|&&x| x == v).count();
            if count > 1 || (count == 1 && face.verts.len() < 4) {
                valid = false;
                break;
            }
        }
        if !valid {
            continue;
        }
        for (fi, face) in out.faces.iter_mut().enumerate() {
            if let Some(pos) = face.verts.iter().position(|&x| x == v) {
                face.verts.remove(pos);
                if face.uvs.len() == face.verts.len() + 1 {
                    face.uvs.remove(pos);
                }
                if face.colors.len() == face.verts.len() + 1 {
                    face.colors.remove(pos);
                }
                if face.corner_normals.len() == face.verts.len() + 1 {
                    face.corner_normals.remove(pos);
                }
                if pos < face_origins[fi].1.len() {
                    face_origins[fi].1.remove(pos);
                }
                face.op_id = op_id;
            }
        }
        dead[v] = true;
        for &nb in &nbrs {
            if vert_candidates.contains(&nb) && !dead[nb] {
                vheap.push(std::cmp::Reverse(VCand {
                    cost: dissolve_vert_cost(&out, nb, opts),
                    vert: nb,
                }));
            }
        }
    }
    if dead.iter().any(|&d| d) {
        let mut remap = vec![usize::MAX; out.verts.len()];
        let mut verts = Vec::new();
        let mut new_to_old = Vec::new();
        for (i, &p) in out.verts.iter().enumerate() {
            if !dead[i] {
                remap[i] = verts.len();
                verts.push(p);
                new_to_old.push(i);
            }
        }
        out.verts = verts;
        for face in &mut out.faces {
            for vi in &mut face.verts {
                *vi = remap[*vi];
            }
        }
        PolyMesh::remap_vertex_attrs(mesh, &mut out, &new_to_old);
        PolyMesh::remap_edge_attrs(mesh, &mut out, &remap);
    }
    PolyMesh::remap_face_corner_attrs_from_corner_origins(mesh, &mut out, &face_origins);
    Ok(out)
}

/// Dissolves selected faces by joining each connected region into a
/// single face (Blender BMesh `dissolve_faces` -> `BM_faces_join`).
///
/// Audit A2: this replaces the old fan-fill-from-centroid behavior,
/// which invented a vertex and triangles Blender never creates
/// (e.g. dissolving Top+Front of a box: Blender yields 5 faces/8
/// verts with one hexagon; fan-fill yielded 10 faces/9 verts).
/// A region whose boundary is not a single loop (holes, pinched
/// vertices, duplicate loops) fails to join and its faces are kept
/// unchanged, matching Blender's post-3.0 fallback. Single-face
/// regions are unchanged. Vertices are never created or removed;
/// the joined face clears per-corner UV/color (no valid mapping
/// exists for the new loop) and its `uv_layers` entry is empty.
pub fn dissolve_faces(mesh: &PolyMesh, sel: &FaceSelector, op_id: u32) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel
        .select(mesh)
        .into_iter()
        .filter(|&fi| fi < mesh.faces.len())
        .collect();
    if selected.is_empty() {
        return Ok(mesh.clone());
    }
    // Connected regions of selected faces via shared edges.
    let map = edge_face_map(mesh);
    let mut region_of: HashMap<usize, usize> = HashMap::new();
    let mut regions: Vec<Vec<usize>> = Vec::new();
    for &start in &selected {
        if region_of.contains_key(&start) {
            continue;
        }
        let rid = regions.len();
        let mut region = vec![start];
        region_of.insert(start, rid);
        let mut stack = vec![start];
        while let Some(fi) = stack.pop() {
            let fv = &mesh.faces[fi].verts;
            let m = fv.len();
            for i in 0..m {
                let key = edge_key(fv[i], fv[(i + 1) % m]);
                if let Some(incident) = map.get(&key) {
                    for &fj in incident {
                        if selected.contains(&fj) && !region_of.contains_key(&fj) {
                            region_of.insert(fj, rid);
                            region.push(fj);
                            stack.push(fj);
                        }
                    }
                }
            }
        }
        regions.push(region);
    }
    // Try to join each multi-face region into one boundary-loop face.
    // `joined[rid] = Some(loop)` on success.
    let mut joined: HashMap<usize, Vec<usize>> = HashMap::new();
    for (rid, region) in regions.iter().enumerate() {
        if region.len() < 2 {
            continue;
        }
        if region.iter().any(|&fi| mesh.faces[fi].verts.len() < 3) {
            continue;
        }
        // Directed edges of the region; a boundary edge's reverse is absent.
        let mut directed: HashSet<(usize, usize)> = HashSet::new();
        for &fi in region {
            let fv = &mesh.faces[fi].verts;
            let m = fv.len();
            for i in 0..m {
                directed.insert((fv[i], fv[(i + 1) % m]));
            }
        }
        let mut next_of: HashMap<usize, usize> = HashMap::new();
        let mut well_formed = true;
        for &(a, b) in &directed {
            if !directed.contains(&(b, a)) {
                if next_of.insert(a, b).is_some() {
                    well_formed = false; // pinched vertex: two outgoing edges
                    break;
                }
            }
        }
        if !well_formed || next_of.is_empty() {
            continue;
        }
        // Walk the single boundary loop; it must consume every edge.
        let start = *next_of.keys().next().unwrap();
        let mut loop_verts: Vec<usize> = Vec::with_capacity(next_of.len());
        let mut current = start;
        loop {
            loop_verts.push(current);
            match next_of.get(&current) {
                Some(&n) if n != start => current = n,
                Some(_) => break,
                None => {
                    well_formed = false;
                    break;
                }
            }
            if loop_verts.len() > next_of.len() {
                well_formed = false;
                break;
            }
        }
        if !well_formed || loop_verts.len() != next_of.len() || loop_verts.len() < 3 {
            continue;
        }
        // Duplicate-loop guard (Blender `f_double` case): an existing
        // unselected face with the same cyclic loop wins; keep region.
        let is_double = mesh.faces.iter().enumerate().any(|(fi, f)| {
            !selected.contains(&fi)
                && f.verts.len() == loop_verts.len()
                && (0..loop_verts.len()).any(|shift| {
                    (0..loop_verts.len()).all(|i| f.verts[i] == loop_verts[(i + shift) % loop_verts.len()])
                })
        });
        if is_double {
            continue;
        }
        joined.insert(rid, loop_verts);
    }
    // Rebuild faces in original order; a joined region emits its single
    // face at the position of its lowest-index member.
    let mut out = mesh.clone();
    let mut new_faces: Vec<crate::mesh::Face> = Vec::with_capacity(mesh.faces.len());
    let mut src_of: Vec<Option<usize>> = Vec::with_capacity(mesh.faces.len());
    let mut emitted: HashSet<usize> = HashSet::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        match region_of.get(&fi).and_then(|rid| joined.get(rid)) {
            Some(loop_verts) => {
                let rid = region_of[&fi];
                if emitted.insert(rid) {
                    let mut jf = f.clone();
                    jf.verts = loop_verts.iter().copied().collect();
                    jf.op_id = op_id;
                    jf.uvs = Vec::new();
                    jf.colors = Vec::new();
                    new_faces.push(jf);
                    src_of.push(None);
                }
            }
            None => {
                new_faces.push(f.clone());
                src_of.push(Some(fi));
            }
        }
    }
    out.faces = new_faces;
    // Rebuild aligned uv_layers, color_layers, and sharp_faces (audit AC-N2 / A16);
    // joined faces get an empty (absent) entry.
    for layer in out.uv_layers.values_mut() {
        if layer.len() == mesh.faces.len() {
            *layer = src_of
                .iter()
                .map(|src| src.map(|fi| layer[fi].clone()).unwrap_or_default())
                .collect();
        }
    }
    for layer in out.color_layers.values_mut() {
        if layer.len() == mesh.faces.len() {
            *layer = src_of
                .iter()
                .map(|src| src.map(|fi| layer[fi].clone()).unwrap_or_default())
                .collect();
        }
    }
    out.sharp_faces = src_of
        .iter()
        .enumerate()
        .filter_map(|(new_fi, src)| src.and_then(|old_fi| mesh.sharp_faces.contains(&old_fi).then_some(new_fi)))
        .collect();
    Ok(out)
}

/// Delimiters controlling which shared triangle edges may be merged by
/// [`join_triangles_delimited`] (Blender `bmo_join_triangles.cc` `DelimitData`,
/// §1A sub-kernel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct JoinDelimit {
    pub material: bool,
    pub uv: bool,
    pub sharp: bool,
    pub seam: bool,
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

/// Error-prioritized, delimiter-aware `join_triangles` (Blender `bmo_join_triangles.cc`):
/// filters candidate triangle pairs by `delimit` (`material`, `uv`, `sharp`, `seam`),
/// `max_face_angle_rad` (dihedral angle limit), and `max_shape_angle_rad` (quad corner
/// deviation from 90 deg), then greedily merges lowest-error pairs first.
pub fn join_triangles_delimited(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    max_face_angle_rad: f64,
    max_shape_angle_rad: f64,
    delimit: JoinDelimit,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !max_face_angle_rad.is_finite() || max_face_angle_rad < 0.0 {
        return Err(format!(
            "[CHECK] join_triangles: max_face_angle_rad must be finite and >= 0 (got {max_face_angle_rad})"
        ));
    }
    if !max_shape_angle_rad.is_finite() || max_shape_angle_rad < 0.0 {
        return Err(format!(
            "[CHECK] join_triangles: max_shape_angle_rad must be finite and >= 0 (got {max_shape_angle_rad})"
        ));
    }

    let map = edge_face_map(mesh);
    let targets = sel.select(mesh);
    let mut candidates: Vec<(f64, usize, usize, (usize, usize), Vec<usize>)> = Vec::new();

    for edge in targets {
        let Some(faces) = map.get(&edge) else { continue };
        if faces.len() != 2 {
            continue;
        }
        let (f1, f2) = (faces[0], faces[1]);
        let face1 = &mesh.faces[f1];
        let face2 = &mesh.faces[f2];
        if face1.verts.len() != 3 || face2.verts.len() != 3 {
            continue;
        }
        if delimit.material && face1.mat_id != face2.mat_id {
            continue;
        }
        if (delimit.uv || delimit.seam)
            && face1.uvs.len() == face1.verts.len()
            && face2.uvs.len() == face2.verts.len()
        {
            let uv_of = |f: &Face, vi: usize| -> Option<[f32; 2]> {
                f.verts.iter().position(|&x| x == vi).map(|idx| f.uvs[idx])
            };
            let uv_mismatch = [edge.0, edge.1].iter().any(|&v| {
                match (uv_of(face1, v), uv_of(face2, v)) {
                    (Some(a), Some(b)) => ((a[0] - b[0]).abs() + (a[1] - b[1]).abs()) > 1e-4,
                    _ => false,
                }
            });
            if uv_mismatch {
                continue;
            }
        }
        let n1 = mesh.face_normal(f1).normalized();
        let n2 = mesh.face_normal(f2).normalized();
        let dihedral = if n1.len_sq() > 1e-12 && n2.len_sq() > 1e-12 {
            n1.dot(n2).clamp(-1.0, 1.0).acos()
        } else {
            PI
        };
        if dihedral > max_face_angle_rad || (delimit.sharp && dihedral > max_face_angle_rad) {
            continue;
        }
        let Some(merged) = merge_face_pair(&face1.verts, &face2.verts, edge) else {
            continue;
        };
        if merged.len() != 4 {
            continue;
        }
        // Check quad convexity & shape deviation from 90 deg at every corner.
        let quad_n = {
            let mut sum = n1 + n2;
            if sum.len_sq() > 1e-12 {
                sum = sum.normalized();
            }
            sum
        };
        let mut max_dev = 0.0f64;
        let mut concave = false;
        for i in 0..4 {
            let p_prev = mesh.verts[merged[(i + 3) % 4]];
            let p_curr = mesh.verts[merged[i]];
            let p_next = mesh.verts[merged[(i + 1) % 4]];
            let e_prev = p_prev - p_curr;
            let e_next = p_next - p_curr;
            let lp = e_prev.len();
            let ln = e_next.len();
            if lp <= 1e-12 || ln <= 1e-12 {
                concave = true;
                break;
            }
            // Cross of outgoing->incoming around CCW quad should align with quad_n.
            if (e_next / ln).cross(e_prev / lp).dot(quad_n) <= 1e-6 {
                concave = true;
                break;
            }
            let ang = (e_prev / lp).dot(e_next / ln).clamp(-1.0, 1.0).acos();
            max_dev = max_dev.max((ang - std::f64::consts::FRAC_PI_2).abs());
        }
        if concave || max_dev > max_shape_angle_rad {
            continue;
        }
        let error = dihedral + 0.5 * max_dev;
        candidates.push((error, f1, f2, edge, merged));
    }

    candidates.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| a.3.cmp(&b.3))
            .then_with(|| a.1.cmp(&b.1))
    });

    let mut used = vec![false; mesh.faces.len()];
    let mut out = mesh.clone();
    let mut to_remove: Vec<usize> = Vec::new();
    for (_err, f1, f2, _edge, merged) in candidates {
        if used[f1] || used[f2] {
            continue;
        }
        used[f1] = true;
        used[f2] = true;
        let mut uv_map = op_uv_map(&mesh.faces[f2]);
        for (k, v) in op_uv_map(&mesh.faces[f1]) {
            uv_map.insert(k, v);
        }
        let merged_sv: SmallVec<[usize; 4]> = merged.into_iter().collect();
        let merged_face = op_make_face(&mesh.faces[f1], merged_sv, op_id, &uv_map);
        let (lo, hi) = if f1 < f2 { (f1, f2) } else { (f2, f1) };
        out.faces[lo] = merged_face;
        to_remove.push(hi);
    }
    to_remove.sort_unstable();
    for fi in to_remove.into_iter().rev() {
        out.faces.remove(fi);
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
    let n = face.verts.len();
    if n < 3 {
        return Vec3::ZERO;
    }
    // Audit A18: whole-loop Newell (Blender bmesh_polygon), not the
    // first-three-verts cross with an arbitrary +Z fallback — collinear
    // leading corners of a valid n-gon must not poison callers.
    // Degenerate loops return ZERO; callers degrade gracefully
    // (projection fan fallback / planar-true / no concave corners).
    let origin = mesh.verts[face.verts[0]];
    let mut norm = Vec3::ZERO;
    for i in 0..n {
        let a = mesh.verts[face.verts[i]] - origin;
        let b = mesh.verts[face.verts[(i + 1) % n]] - origin;
        norm.x += (a.y - b.y) * (a.z + b.z);
        norm.y += (a.z - b.z) * (a.x + b.x);
        norm.z += (a.x - b.x) * (a.y + b.y);
    }
    if norm.len_sq() > 1e-24 {
        norm.normalized()
    } else {
        Vec3::ZERO
    }
}

/// Quad diagonal criterion for triangulate (Blender `BM_face_triangulate`
/// quad methods, kernel parity K9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuadTriangulateMethod {
    /// Beauty diagonal (Blender triangulate default): concave quads use
    /// the inside diagonal (`is_quad_flip_v3`), convex quads the
    /// `beautify_fill` 2D area criterion on the rotated quad.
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
                // Triangulate's beauty pass is `beautify_fill`, whose
                // criterion is the 2D area cost (not the dihedral angle
                // cost used by the Beautify modifier): flip to the
                // alternate diagonal iff `fac(2-4) - fac(1-3) <= 0` in
                // the rotated frame; `None` (degenerate new state)
                // keeps diagonal (0,2), mirroring Blender's FLT_MAX.
                match edge_ops::beautify_area_cost(p1, p2, p3, p4) {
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
    fn dissolve_faces_joins_region_into_single_face() {
        // Audit A2 regression (Blender probe): dissolving Top+Front of a
        // box joins the region into ONE hexagon — 5 faces, 8 verts, no
        // invented centroid vertex or fan triangles.
        let base = make_box(2.0, 2.0, 2.0, 1);
        let sel = FaceSelector::Or(Box::new(FaceSelector::Top), Box::new(FaceSelector::Front));
        let out = dissolve_faces(&base, &sel, 9).unwrap();
        assert_eq!(out.faces.len(), 5, "joined region replaces 2 faces with 1");
        assert_eq!(out.verts.len(), base.verts.len(), "join creates no new verts");
        assert!(
            out.faces.iter().any(|f| f.verts.len() == 6),
            "joined face must be a hexagon: {:?}",
            out.faces.iter().map(|f| f.verts.len()).collect::<Vec<_>>()
        );
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert_eq!(inv.non_manifold_edges, 0, "joined mesh stays manifold: {inv:?}");
        assert_eq!(inv.boundary_edges, 0, "joined mesh stays watertight: {inv:?}");
    }

    #[test]
    fn dissolve_faces_leaves_preexisting_holes_open() {
        // Audit AC-N2 regression: only holes created by the dissolved
        // region are fan-filled; a pre-existing open top stays open.
        let mut b = make_box(2.0, 2.0, 2.0, 1);
        b.faces.retain(|f| !f.verts.iter().all(|&vi| (b.verts[vi].z - 1.0).abs() < 1e-9));
        let before = crate::invariants::MeshInvariants::compute(&b);
        assert!(before.boundary_edges > 0, "fixture must start open: {before:?}");
        let out = dissolve_faces(&b, &FaceSelector::Front, 6).unwrap();
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(
            inv.boundary_edges > 0,
            "AC-N2: pre-existing top hole must stay open, got {inv:?}"
        );
    }

    #[test]
    fn flip_winding_reverses_uv_layers_and_negates_normals() {
        // Audit EF-N3/F4 residual: named UV layers and stored vertex
        // normals must stay consistent with flipped faces.
        let mut m = make_box(2.0, 2.0, 2.0, 1);
        m.faces[0].uvs = vec![[0.0, 0.0], [0.25, 0.0], [0.25, 0.25], [0.0, 0.25]];
        let layer0: Vec<[f32; 2]> = vec![[9.0, 9.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0]];
        m.uv_layers.insert(
            "L".to_string(),
            (0..m.faces.len()).map(|i| if i == 0 { layer0.clone() } else { vec![[0.0, 0.0]; 4] }).collect(),
        );
        m.vertex_normals = vec![Vec3::new(0.0, 0.0, 2.0); m.verts.len()];
        m.flip_winding();
        assert_eq!(m.faces[0].uvs, vec![[0.0, 0.25], [0.25, 0.25], [0.25, 0.0], [0.0, 0.0]]);
        assert_eq!(m.uv_layers["L"][0], vec![[0.0, 8.0], [8.0, 8.0], [8.0, 0.0], [9.0, 9.0]]);
        assert!(m.vertex_normals.iter().all(|n| *n == Vec3::new(0.0, 0.0, -2.0)));
    }

    #[test]
    fn dissolve_verts_keeps_corner_and_vertex_layers_aligned() {
        // Audit residual (A16 theme): dissolve_verts cloned faces but only
        // replaced `verts`, leaving uvs/colors/corner_normals at stale
        // length, uv_layers entries for dropped faces, and per-vertex
        // layers indexed against the pre-compaction vertex list.
        let mut m = make_box(2.0, 2.0, 2.0, 1);
        let mut named: Vec<Vec<[f32; 2]>> = Vec::new();
        for (fi, f) in m.faces.iter_mut().enumerate() {
            f.uvs = (0..f.verts.len()).map(|c| [fi as f32, c as f32]).collect();
            f.colors = (0..f.verts.len()).map(|c| [c as f32, fi as f32, 0.0, 1.0]).collect();
            f.corner_normals = (0..f.verts.len())
                .map(|c| Vec3::new(c as f64, fi as f64, 0.0))
                .collect();
            named.push((0..f.verts.len()).map(|c| [100.0 + c as f32, fi as f32]).collect());
        }
        m.uv_layers.insert("UVMap".to_string(), named);
        m.vertex_normals = m
            .verts
            .iter()
            .enumerate()
            .map(|(i, _)| Vec3::new(i as f64, 0.0, 0.0))
            .collect();
        m.edge_creases.insert((0, 1), 0.75);
        let dissolved = dissolve_verts(&m, &[0], 6).unwrap();
        assert!(dissolved.verts.len() < m.verts.len());
        for f in &dissolved.faces {
            assert_eq!(f.uvs.len(), f.verts.len(), "face uvs misaligned");
            assert_eq!(f.colors.len(), f.verts.len(), "face colors misaligned");
            assert_eq!(
                f.corner_normals.len(),
                f.verts.len(),
                "face corner_normals misaligned"
            );
            // Kept corners carry their ORIGINAL corner values: uv.y,
            // color.x and corner_normal.x were all encoded from the same
            // source corner position (join splicing keeps them aligned
            // per corner, across merged faces).
            for k in 0..f.verts.len() {
                assert_eq!(f.colors[k][0], f.uvs[k][1]);
                assert_eq!(f.corner_normals[k].x, f.uvs[k][1] as f64);
            }
        }
        let layers = &dissolved.uv_layers["UVMap"];
        assert_eq!(layers.len(), dissolved.faces.len(), "named uv layer misaligned");
        for (layer, f) in layers.iter().zip(&dissolved.faces) {
            assert_eq!(layer.len(), f.verts.len(), "named uv layer corners misaligned");
        }
        assert_eq!(dissolved.vertex_normals.len(), dissolved.verts.len());
        assert!(
            dissolved
                .edge_creases
                .keys()
                .all(|&(a, b)| a < b && b < dissolved.verts.len()),
            "edge crease keys not remapped: {:?}",
            dissolved.edge_creases.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn dissolve_verts_box_corner_joins_faces() {
        // Audit A1 residual: Blender dissolve_verts joins faces across
        // every edge incident to a non-edge-pair vert (BM_faces_join_pair)
        // instead of collapsing the vert into a neighbor. Dissolving a
        // cube corner merges its three incident faces into one hexagon:
        // 7 verts / 4 faces, watertight, corner vert gone.
        let base = make_box(2.0, 2.0, 2.0, 1);
        let out = dissolve_verts(&base, &[0], 6).unwrap();
        assert_eq!(out.verts.len(), 7, "corner vert removed");
        assert_eq!(out.faces.len(), 4, "three faces joined into one");
        assert!(
            !out.verts.contains(&Vec3::new(-1.0, -1.0, -1.0)),
            "dissolved corner position must be gone"
        );
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        assert!(
            out.faces.iter().any(|f| f.verts.len() == 6),
            "joined hexagon face expected"
        );
    }

    #[test]
    fn dissolve_verts_edge_pair_collapses() {
        // Audit A1 residual: valence-2 (edge-pair) verts collapse into a
        // neighbor instead of face joins. End vert of a quad strip has
        // exactly two incident edges.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(2.0, 1.0, 0.0),
        ] {
            m.add_vert(v);
        }
        m.add_face(smallvec::smallvec![0, 1, 4, 3], 1, None);
        m.add_face(smallvec::smallvec![1, 2, 5, 4], 1, None);
        let out = dissolve_verts(&m, &[0], 6).unwrap();
        assert_eq!(out.verts.len(), 5, "edge-pair vert collapsed");
        assert!(!out.verts.contains(&Vec3::new(0.0, 0.0, 0.0)));
        assert!(out.faces.iter().all(|f| f.verts.len() == 3 || f.verts.len() == 4));
    }

    #[test]
    fn op_face_normal_uses_whole_loop_newell() {
        // Audit A18: first-three-verts cross degenerates on collinear
        // leading corners and fell back to arbitrary +Z; whole-loop
        // Newell (Blender bmesh_polygon) must win.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, 1.0),
        ] {
            m.add_vert(v);
        }
        let f = m.add_face(smallvec::smallvec![0, 1, 2, 3, 4], 1, None);
        let n = op_face_normal(&m, &m.faces[f]);
        assert!(n.y.abs() > 0.999, "whole-loop normal must be +/-Y, got {n:?}");
        assert!(n.z.abs() < 1e-9, "must not fall back to +Z, got {n:?}");
    }

    #[test]
    fn unsubdivide_selection_survives_index_shifts() {
        // Audit A20: selected face indices went stale after the first
        // merge removed a face, so later selected merges were skipped
        // (or unselected faces merged). Selection must follow faces by
        // lineage identity, not pre-mutation indices.
        let mut m = PolyMesh::new();
        for i in 0..4 {
            m.add_vert(Vec3::new(i as f64, 0.0, 0.0));
        }
        for i in 0..4 {
            m.add_vert(Vec3::new(i as f64, 1.0, 0.0));
        }
        // Three quads (verts bottom 0..3, top 4..7), each two triangles.
        let quad_tris = [
            [0usize, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
        ];
        for (i, t) in quad_tris.iter().enumerate() {
            let fi = m.add_face(smallvec::smallvec![t[0], t[1], t[2]], 1, None);
            if i != 2 && i != 3 {
                m.faces[fi].tags.push("sel".to_string());
            }
        }
        let out = unsubdivide_faces(&m, &FaceSelector::Tag("sel".to_string()), 5).unwrap();
        // Quads 0 and 2 merge back; middle quad stays triangulated.
        assert_eq!(out.faces.len(), 4, "both selected quads must merge: {:?}", out.faces.len());
        assert_eq!(
            out.faces.iter().filter(|f| f.verts.len() == 4).count(),
            2,
            "exactly the two selected quads merged back"
        );
    }

    #[test]
    fn beautify_selection_survives_flip_index_shifts() {
        // Audit A20: edge flips remove+push faces, shifting indices;
        // index-based selection then skips later selected flips (or
        // flips unselected edges). Selection must follow lineages.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(7.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(6.5, 1.0, 0.0),
            Vec3::new(9.5, 1.0, 0.0),
        ] {
            m.add_vert(v);
        }
        // Trapezoid strip triangulated along the LONG (bottom-right to
        // top-left... actually top_i to bottom_{i+1}) diagonals.
        let tris = [
            [0usize, 1, 4],
            [1, 5, 4],
            [1, 2, 5],
            [2, 6, 5],
            [2, 3, 6],
            [3, 7, 6],
        ];
        for (i, t) in tris.iter().enumerate() {
            let fi = m.add_face(smallvec::smallvec![t[0], t[1], t[2]], 1, None);
            if i != 2 && i != 3 {
                m.faces[fi].tags.push("sel".to_string());
            }
        }
        let has_edge = |mesh: &PolyMesh, a: usize, b: usize| {
            mesh.faces.iter().any(|f| {
                let k = f.verts.len();
                (0..k).any(|i| {
                    let (u, v) = (f.verts[i], f.verts[(i + 1) % k]);
                    (u == a && v == b) || (u == b && v == a)
                })
            })
        };
        let out = beautify_faces_with_method(
            &m,
            &FaceSelector::Tag("sel".to_string()),
            BeautifyMethod::Area,
            5,
        )
        .unwrap();
        assert!(has_edge(&out, 0, 5), "first selected quad diagonal flipped to beauty");
        assert!(has_edge(&out, 2, 7), "last selected quad diagonal flipped despite earlier index shifts");
        assert!(has_edge(&out, 2, 5), "unselected middle quad keeps its diagonal");
        assert!(!has_edge(&out, 1, 4), "old bad diagonal of first quad gone");
    }

    #[test]
    fn split_edges_duplicates_verts_along_selected_edges() {
        // Audit A24: split_edges must duplicate verts along selected
        // edges (Blender BM_mesh_edgesplit), not midpoint-subdivide.
        // Splitting every edge of a cube: 24 corner copies, faces intact.
        let base = make_box(2.0, 2.0, 2.0, 1);
        let out = split_edges(&base, &EdgeSelector::All, 3).unwrap();
        assert_eq!(out.verts.len(), 24, "one vert copy per face corner");
        assert_eq!(out.faces.len(), 6);
        assert!(out.faces.iter().all(|f| f.verts.len() == 4), "faces keep their loops");
        // Angle variant: box dihedrals are 90deg, so 30deg splits all
        // edges (24) and 100deg splits none (8).
        let sharp = split_edges_by_angle(&base, 30.0, 3).unwrap();
        assert_eq!(sharp.verts.len(), 24);
        let smooth = split_edges_by_angle(&base, 100.0, 3).unwrap();
        assert_eq!(smooth.verts.len(), 8);
    }

    #[test]
    fn split_edges_preserves_vertex_layers() {
        // Audit A24/A16: split copies carry the source vertex layers.
        let mut base = make_box(2.0, 2.0, 2.0, 1);
        base.vertex_normals = base
            .verts
            .iter()
            .enumerate()
            .map(|(i, _)| Vec3::new(i as f64 + 1.0, 0.0, 0.0))
            .collect();
        base.skin_vertices = base
            .verts
            .iter()
            .map(|_| crate::core::mesh::SkinVertex {
                radius: [0.4, 0.4],
                root: false,
            })
            .collect();
        let orig_normals: Vec<Vec3> = base.vertex_normals.clone();
        let out = split_edges(&base, &EdgeSelector::All, 3).unwrap();
        assert_eq!(out.vertex_normals.len(), out.verts.len());
        assert_eq!(out.skin_vertices.len(), out.verts.len());
        assert!(
            out.vertex_normals.iter().all(|n| orig_normals.contains(n)),
            "split copies inherit source vertex normals"
        );
    }

    #[test]
    fn dissolve_edges_splices_corner_layers() {
        // Audit A3: merged face kept the first face's stale-length corner
        // arrays and named uv_layers kept orphan rows. Corner data must
        // splice with the merged loop.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ] {
            m.add_vert(v);
        }
        let f0 = m.add_face(smallvec::smallvec![0, 1, 2], 1, None);
        let f1 = m.add_face(smallvec::smallvec![0, 2, 3], 1, None);
        m.faces[f0].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]];
        m.faces[f1].uvs = vec![[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        m.faces[f0].corner_normals = vec![Vec3::X; 3];
        m.faces[f1].corner_normals = vec![Vec3::Y; 3];
        m.uv_layers.insert(
            "L".to_string(),
            vec![
                vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
                vec![[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            ],
        );
        let out = dissolve_edges(&m, &EdgeSelector::All, 5).unwrap();
        assert_eq!(out.faces.len(), 1, "diagonal dissolved into one quad");
        let f = &out.faces[0];
        assert_eq!(f.verts.len(), 4);
        // Loop rotation starting point is join-order dependent; compare cyclically.
        let start = f
            .uvs
            .iter()
            .position(|uv| *uv == [0.0, 0.0])
            .expect("corner uv present");
        let rotated: Vec<[f32; 2]> = (0..f.uvs.len()).map(|i| f.uvs[(start + i) % f.uvs.len()]).collect();
        assert_eq!(rotated, vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        assert_eq!(f.corner_normals.len(), 4);
        let layers = &out.uv_layers["L"];
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0], f.uvs);
    }

    #[test]
    fn dissolve_edges_use_verts_collapses_straight_endpoint() {
        // Audit A3: use_verts dissolves endpoint verts that become
        // edge-pairs after the face merge (straight-through verts at
        // the default 180deg threshold), collapsing the hexagon back
        // to the outer quad.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(2.0, 1.0, 0.0),
        ] {
            m.add_vert(v);
        }
        m.add_face(smallvec::smallvec![0, 1, 4, 3], 1, None);
        m.add_face(smallvec::smallvec![1, 2, 5, 4], 1, None);
        let opts = DissolveEdgesOptions {
            angle_threshold_deg: 180.0,
            use_verts: true,
            use_preserve_quads: false,
        };
        let out = dissolve_edges_ex(&m, &EdgeSelector::All, &opts, 5).unwrap();
        assert_eq!(out.faces.len(), 1, "merged strip is one face: {:?}", out.faces.len());
        assert_eq!(out.verts.len(), 4, "straight middle verts dissolved away");
        assert_eq!(out.faces[0].verts.len(), 4);
    }

    #[test]
    fn spin_extrude_creates_step_face_copies() {
        // Audit A4: spin only emitted wall quads — the rotated copies of
        // incident faces at each step (Blender extrude path) must exist.
        let base = make_box(2.0, 2.0, 2.0, 1);
        let top: Vec<usize> = base.faces[0].verts.iter().copied().collect();
        let out = spin_verts(&base, &top, Vec3::ZERO, Vec3::Z, 45.0, 1, 0.0, 3).unwrap();
        let n0 = base.verts.len();
        assert!(
            out.faces.iter().any(|f| f.verts.iter().all(|&vi| vi >= n0)),
            "a fully-copied step face must exist (all verts new)"
        );
    }

    #[test]
    fn spin_duplicate_mode_copies_without_walls() {
        // Audit A4: duplicate mode duplicates incident faces per step
        // with no connecting walls (Blender use_duplicate).
        let base = make_box(2.0, 2.0, 2.0, 1);
        let top: Vec<usize> = base.faces[0].verts.iter().copied().collect();
        let opts = SpinOptions {
            angle_deg: 90.0,
            steps: 2,
            screw_offset: 0.0,
            duplicate: true,
            merge: false,
        };
        let out = spin_verts_ex(&base, &top, Vec3::ZERO, Vec3::Z, &opts, 3).unwrap();
        // 5 incident faces (top + 4 sides) copied twice, plus 6 originals.
        assert_eq!(out.faces.len(), 6 + 2 * 5);
        let n0 = base.verts.len();
        assert!(
            out.faces[6..].iter().all(|f| f.verts.iter().all(|&vi| vi >= n0)),
            "duplicate copies are fully disjoint"
        );
    }

    #[test]
    fn spin_merge_closes_full_turn_and_validates() {
        // Audit A4: merge mode splices the final step back to the
        // originals (360deg, zero offset, steps>=3); invalid combos Err.
        let base = make_box(2.0, 2.0, 2.0, 1);
        let top: Vec<usize> = base.faces[0].verts.iter().copied().collect();
        let opts = SpinOptions {
            angle_deg: 360.0,
            steps: 4,
            screw_offset: 0.0,
            duplicate: false,
            merge: true,
        };
        let out = spin_verts_ex(&base, &top, Vec3::ZERO, Vec3::Z, &opts, 3).unwrap();
        // 3 intermediate steps x 4 top verts as new verts; final step reuses originals.
        assert_eq!(out.verts.len(), base.verts.len() + 12);
        let bad = SpinOptions {
            angle_deg: 360.0,
            steps: 4,
            screw_offset: 0.5,
            duplicate: false,
            merge: true,
        };
        assert!(spin_verts_ex(&base, &top, Vec3::ZERO, Vec3::Z, &bad, 3).is_err());
        assert!(spin_verts(&base, &top, Vec3::ZERO, Vec3::Z, 90.0, 0, 0.0, 3).is_err());
        assert!(spin_verts(&base, &top, Vec3::ZERO, Vec3::Z, 90.0, 257, 0.0, 3).is_err());
    }

    #[test]
    fn inset_region_outset_expands_selection() {
        // Audit A9: outset insets the complement region, expanding the
        // selected top face outward with rim walls on the sides.
        let base = make_box(2.0, 2.0, 2.0, 1);
        let opts = InsetOptions {
            amount: 0.2,
            depth: 0.0,
            individual: false,
            even_offset: true,
            relative_offset: false,
            outset: true,
            boundary: true,
            edge_rail: false,
            interpolate: true,
        };
        let out = inset_faces_with_options(&base, &FaceSelector::Top, opts, 5).unwrap();
        assert_eq!(out.faces.len(), 10, "4 rim walls added around the top face");
        assert!(
            out.verts.iter().any(|v| v.z > 0.79 && v.z < 0.81 && v.x.abs() > 0.99),
            "rim band descends the side faces"
        );
    }

    #[test]
    fn inset_region_boundary_false_leaves_mesh_edge_alone() {
        // Audit A9: without boundary inset, mesh-boundary edges of the
        // region are not split — a lone face has no interior boundary
        // and is returned unchanged.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ] {
            m.add_vert(v);
        }
        m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
        let opts = InsetOptions {
            amount: 0.2,
            depth: 0.0,
            individual: false,
            even_offset: true,
            relative_offset: false,
            outset: false,
            boundary: false,
            edge_rail: false,
            interpolate: true,
        };
        let out = inset_faces_with_options(&m, &FaceSelector::All, opts, 5).unwrap();
        assert_eq!(out.faces.len(), 1);
        assert_eq!(out.verts.len(), 4);
    }

    #[test]
    fn inset_edge_rail_slides_along_prev_edge() {
        // Audit A9: edge-rail offsets slide along the previous edge at
        // the perpendicular amount instead of the miter bisector.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ] {
            m.add_vert(v);
        }
        m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
        let opts = InsetOptions {
            amount: 0.2,
            depth: 0.0,
            individual: false,
            even_offset: true,
            relative_offset: false,
            outset: false,
            boundary: true,
            edge_rail: true,
            interpolate: true,
        };
        let out = inset_faces_with_options(&m, &FaceSelector::All, opts, 5).unwrap();
        assert!(
            out.verts
                .iter()
                .any(|v| (v.x - 0.0).abs() < 1e-9 && (v.y - 0.2).abs() < 1e-9),
            "rail corner at (0, 0.2) expected, verts: {:?}",
            out.verts
        );
    }

    #[test]
    fn inset_no_interpolate_copies_source_uvs() {
        // Audit A9: without interpolation, inner corners keep their
        // source corner UVs instead of barycentric blends.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ] {
            m.add_vert(v);
        }
        let f = m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
        m.faces[f].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let opts = InsetOptions {
            amount: 0.2,
            depth: 0.0,
            individual: false,
            even_offset: true,
            relative_offset: false,
            outset: false,
            boundary: true,
            edge_rail: false,
            interpolate: false,
        };
        let out = inset_faces_with_options(&m, &FaceSelector::All, opts, 5).unwrap();
        let inner = out
            .faces
            .iter()
            .find(|f| f.verts.len() == 4 && f.verts.iter().all(|&vi| vi >= 4))
            .expect("inner quad exists");
        assert_eq!(
            inner.uvs,
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            "inner corners copy source corner UVs without interpolation"
        );
    }

    #[test]
    fn wireframe_connected_shell_box() {
        // Audit A25: wireframe emitted one disjoint box per edge. The
        // Blender wireframe parity (audit A25): pinch-free 2-manifold frame
        // matches live Blender bmesh.ops.wireframe on a cube: 40 verts, 48 quads,
        // 0 boundary edges, 0 non-manifold edges.
        let base = make_box(2.0, 2.0, 2.0, 1);
        let out = wireframe_faces(&base, &FaceSelector::All, 0.2, 0.0, 3).unwrap();
        assert_eq!(out.verts.len(), 40, "16 outer corner pairs + 24 inner inset corners");
        assert_eq!(out.faces.len(), 48, "24 inner-to-neg + 24 inner-to-pos quads");
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert_eq!(inv.boundary_edges, 0, "{inv:?}");
        assert_eq!(inv.non_manifold_edges, 0, "{inv:?}");
    }

    #[test]
    fn wireframe_boundary_terminal_caps() {
        // Audit A25: open single-face wireframe emits outer boundary caps so
        // the shell closes watertight (12 verts, 12 quads, 0 boundary/non-manifold).
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ] {
            m.add_vert(v);
        }
        m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
        let out = wireframe_faces(&m, &FaceSelector::All, 0.2, 0.0, 3).unwrap();
        assert_eq!(out.verts.len(), 12, "8 outer corner pairs + 4 inner corners");
        assert_eq!(out.faces.len(), 12, "8 bevel quads + 4 boundary caps");
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert_eq!(inv.boundary_edges, 0, "{inv:?}");
        assert_eq!(inv.non_manifold_edges, 0, "{inv:?}");
    }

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

        // Audit A1 regression: dissolving both endpoints of an edge forms a
        // remap cycle (0 -> 1 -> 0); resolution must terminate, not hang.
        let pair = dissolve_verts(&base, &[0, 1], 6).unwrap();
        assert!(pair.verts.len() < base.verts.len());
        assert!(!pair.faces.is_empty());

        // Audit A29 regression: non-finite flatten/spin parameters error
        // instead of producing NaN or collapsed geometry.
        assert!(flatten_verts(&base, &[0], Vec3::Z, f64::NAN, 6).is_err());
        assert!(flatten_verts(&base, &[0], Vec3::new(f64::NAN, 0.0, 0.0), 0.0, 6).is_err());
        assert!(spin_verts(&base, &[0], Vec3::ZERO, Vec3::new(f64::NAN, 0.0, 0.0), 90.0, 2, 0.0, 6).is_err());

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

        // Dissolve the top face alone: a single-face region joins to
        // itself (Blender `BM_faces_join` of one face is a no-op).
        let no_top = dissolve_faces(&base, &FaceSelector::Top, 9).unwrap();
        assert_eq!(no_top.faces.len(), base.faces.len(), "single-face dissolve is unchanged");
        assert_eq!(no_top.verts.len(), base.verts.len());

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
    fn dissolve_limited_matches_blender_angle_criterion() {
        use crate::core::selector::EdgeSelector;
        let grid = |pts: &[(f64, f64, f64)], faces: &[[usize; 4]]| {
            let mut mesh = crate::mesh::PolyMesh::new();
            for &(x, y, z) in pts {
                mesh.add_vert(Vec3::new(x, y, z));
            }
            for f in faces {
                mesh.faces
                    .push(Face::new(smallvec![f[0], f[1], f[2], f[3]], 1, 1));
            }
            mesh
        };
        // Coplanar 3x3 grid (4 quads): internal edges merge, then collinear
        // boundary edge-midpoints dissolve, leaving one quad of area 4.
        let flat = grid(
            &[
                (-1.0, -1.0, 0.0),
                (0.0, -1.0, 0.0),
                (1.0, -1.0, 0.0),
                (-1.0, 0.0, 0.0),
                (0.0, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (-1.0, 1.0, 0.0),
                (0.0, 1.0, 0.0),
                (1.0, 1.0, 0.0),
            ],
            &[[0, 1, 4, 3], [1, 2, 5, 4], [3, 4, 7, 6], [4, 5, 8, 7]],
        );
        let merged = dissolve_limited(&flat, &EdgeSelector::All, DissolveLimitedOptions::default(), 9).unwrap();
        assert_eq!(merged.faces.len(), 1, "coplanar grid dissolves to one face");
        assert_eq!(merged.faces[0].verts.len(), 4, "collinear boundary verts dissolved: {:?}", merged.faces[0].verts);
        let area = (0..4)
            .map(|i| {
                let a = merged.verts[merged.faces[0].verts[i]];
                let b = merged.verts[merged.faces[0].verts[(i + 1) % 4]];
                a.x * b.y - b.x * a.y
            })
            .sum::<f64>()
            * 0.5;
        assert!((area.abs() - 4.0).abs() < 1e-12, "area {area}");

        // Cube: 90-degree face angles are never dissolved at limit 45.
        let cube = make_box(2.0, 2.0, 2.0, 1);
        let kept = dissolve_limited(
            &cube,
            &EdgeSelector::All,
            DissolveLimitedOptions { angle_limit_deg: 45.0, ..Default::default() },
            9,
        )
        .unwrap();
        assert_eq!(kept.faces.len(), cube.faces.len());

        // Folded pair at 30 degrees: limit 5 keeps, limit 45 dissolves.
        let c30 = 30f64.to_radians().cos();
        let s30 = 30f64.to_radians().sin();
        let folded = grid(
            &[
                (0.0, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (1.0, 1.0, 0.0),
                (0.0, 1.0, 0.0),
                (1.0, -c30, s30),
                (0.0, -c30, s30),
            ],
            &[[0, 1, 2, 3], [1, 0, 5, 4]],
        );
        let keep = dissolve_limited(&folded, &EdgeSelector::All, DissolveLimitedOptions::default(), 9).unwrap();
        assert_eq!(keep.faces.len(), 2, "30deg > 5deg limit");
        let gone = dissolve_limited(
            &folded,
            &EdgeSelector::All,
            DissolveLimitedOptions { angle_limit_deg: 45.0, ..Default::default() },
            9,
        )
        .unwrap();
        assert_eq!(gone.faces.len(), 1, "30deg < 45deg limit");

        // Material delimiter blocks the shared edge at any limit when enabled.
        let mut two_mat = grid(
            &[
                (0.0, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (2.0, 0.0, 0.0),
                (0.0, 1.0, 0.0),
                (1.0, 1.0, 0.0),
                (2.0, 1.0, 0.0),
            ],
            &[[0, 1, 4, 3], [1, 2, 5, 4]],
        );
        two_mat.faces[1].mat_id = 2;
        let blocked = dissolve_limited(
            &two_mat,
            &EdgeSelector::All,
            DissolveLimitedOptions { angle_limit_deg: 45.0, delimit_material: true, delimit_uv: false },
            9,
        )
        .unwrap();
        assert_eq!(blocked.faces.len(), 2, "material delimiter");
        let open = dissolve_limited(
            &two_mat,
            &EdgeSelector::All,
            DissolveLimitedOptions { angle_limit_deg: 45.0, delimit_material: false, delimit_uv: false },
            9,
        )
        .unwrap();
        assert_eq!(open.faces.len(), 1, "delimiter disabled dissolves");

        // Non-finite limit is a CHECK error.
        assert!(dissolve_limited(
            &flat,
            &EdgeSelector::All,
            DissolveLimitedOptions { angle_limit_deg: f64::NAN, ..Default::default() },
            9,
        )
        .is_err());
    }

    #[test]
    fn primitive_mesh_rejects_invalid_size_and_segments() {
        // Audit A27 residual: primitive_mesh silently substituted size=1.0
        // for invalid sizes and clamped segments=0 up — both masked caller
        // bugs as plausible geometry. Invalid input must Err.
        assert!(primitive_mesh("cube", f64::NAN, 8, 3).is_err());
        assert!(primitive_mesh("cube", 0.0, 8, 3).is_err());
        assert!(primitive_mesh("cube", -2.0, 8, 3).is_err());
        assert!(primitive_mesh("cube", 2.0, 0, 3).is_err());
        assert!(primitive_mesh("cube", 2.0, 8, 3).is_ok());
    }

    #[test]
    fn cone_cap_ends_and_cap_tris_variants() {
        // Audit A27 residual: cylinder/cone primitives always emitted
        // n-gon caps; Blender exposes cap_ends/cap_tris (defaults on/n-gon).
        let open =
            crate::core::primitives::make_cone_ex(1.0, 1.0, 2.0, 8, false, false, false, 1).unwrap();
        assert_eq!(open.faces.len(), 8, "uncapped cylinder keeps side faces only");
        assert!(open.faces.iter().all(|f| f.has_tag("side")));
        let capped =
            crate::core::primitives::make_cone_ex(1.0, 1.0, 2.0, 8, true, false, false, 1).unwrap();
        assert_eq!(capped.faces.len(), 10, "n-gon caps: 8 sides + 2 caps");
        let tris =
            crate::core::primitives::make_cone_ex(1.0, 1.0, 2.0, 8, true, true, false, 1).unwrap();
        assert_eq!(tris.faces.len(), 8 + 16, "tri caps: 8 sides + 16 fan tris");
        let cap_tris: Vec<_> = tris.faces.iter().filter(|f| !f.has_tag("side")).collect();
        assert!(cap_tris.iter().all(|f| f.verts.len() == 3));
        // Legacy constructor keeps capped n-gon defaults.
        let legacy = crate::core::primitives::make_cone(1.0, 1.0, 2.0, 8, 1);
        assert_eq!(legacy.faces.len(), 10);
        assert!(crate::core::primitives::make_cone_ex(1.0, 1.0, -2.0, 8, true, false, false, 1).is_err());
        assert!(crate::core::primitives::make_cone_ex(f64::NAN, 1.0, 2.0, 8, true, false, false, 1).is_err());
    }

    #[test]
    fn primitive_calc_uvs_variants() {
        // Audit A27 residual: Blender primitive ops generate UVs
        // (calc_uvs slot); our generators emitted none.
        let bx = crate::core::primitives::make_box_ex(2.0, 2.0, 2.0, true, 1).unwrap();
        assert!(bx.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
        assert!(bx
            .faces
            .iter()
            .flat_map(|f| f.uvs.iter())
            .all(|uv| uv[0] >= 0.0 && uv[0] <= 1.0 && uv[1] >= 0.0 && uv[1] <= 1.0));
        let bx_plain = crate::core::primitives::make_box_ex(2.0, 2.0, 2.0, false, 1).unwrap();
        assert!(bx_plain.faces.iter().all(|f| f.uvs.is_empty()));
        let sph = crate::core::primitives::make_sphere_ex(1.0, 8, 6, true, 1).unwrap();
        assert!(sph.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
        let cone =
            crate::core::primitives::make_cone_ex(1.0, 0.5, 2.0, 8, true, false, true, 1).unwrap();
        assert!(cone.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
        let tor = crate::core::primitives::make_torus_ex(1.0, 0.3, 12, 8, true, 1).unwrap();
        assert!(tor.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
        // Legacy primitive_mesh keeps the historical no-UV behavior.
        let legacy = primitive_mesh("cylinder", 2.0, 8, 3).unwrap();
        assert!(legacy.faces.iter().all(|f| f.uvs.is_empty()));
        let with_uvs = primitive_mesh_ex("cylinder", 2.0, 8, true, false, true, 3).unwrap();
        assert!(with_uvs.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
        let uncapped = primitive_mesh_ex("cylinder", 2.0, 8, false, false, true, 3).unwrap();
        assert_eq!(uncapped.faces.len(), 8);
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
        let split = subdivide_edgering(&base, &EdgeSelector::All, 2, 3).unwrap();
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
        assert!(concave_done.faces.len() > 1 && concave_done.faces.len() <= 3, "U-poly into <= 3 convex quads, got {}", concave_done.faces.len());
        assert!(concave_done.faces.iter().all(|f| f.verts.len() >= 3 && f.verts.len() <= 4));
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
        for kind in ["cube", "uv_sphere", "ico_sphere", "cylinder", "cone", "torus", "plane", "circle"] {
            let p = primitive_mesh(kind, 2.0, 8, 3).unwrap();
            assert!(!p.verts.is_empty() && !p.faces.is_empty(), "primitive {kind}");
        }
        assert!(primitive_mesh("bogus", 2.0, 8, 3).is_err());

        // GEO-09 + audit A27: ico_sphere is a true subdivided icosahedron
        // (42 verts / 80 faces at subdivisions=2), not a UV sphere (93
        // verts, poles); `segments` is the subdivisions level.
        let ico = primitive_mesh("ico_sphere", 2.0, 2, 3).unwrap();
        assert_eq!(ico.verts.len(), 42, "icosphere subdiv2 verts");
        assert_eq!(ico.faces.len(), 80, "icosphere subdiv2 faces");
        let ico_inv = crate::invariants::MeshInvariants::compute(&ico);
        assert!(ico_inv.watertight && ico_inv.non_manifold_edges == 0, "{ico_inv:?}");
        assert!(
            ico_inv.volume > 3.5 && ico_inv.volume < 4.19,
            "unit-radius icosphere polyhedron volume in (3.5, 4.19), got {}",
            ico_inv.volume
        );
        // Audit A27: higher segments = higher subdivisions level.
        let ico3 = primitive_mesh("ico_sphere", 2.0, 3, 3).unwrap();
        assert_eq!(ico3.verts.len(), 162, "icosphere subdivisions=3 verts");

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

    #[test]
    fn join_triangles_delimited_respects_material_uv_and_priority() {
        // 1) Coplanar triangulated strip with mat_id 0 (faces 0,1) vs mat_id 1 (face 2)
        // and UV seam across edge (1,4). Selecting all edges with delimiters enabled
        // must only join the two mat_id=0 triangles cleanly while keeping UV corners.
        let mut m = PolyMesh::new();
        for &(x, y) in &[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.0, 1.0), (1.0, 1.0), (2.0, 1.0)] {
            m.add_vert(Vec3::new(x, y, 0.0));
        }
        let mut f0 = Face::new(smallvec![0, 1, 4], 1, 0);
        f0.uvs = vec![[0.0, 0.0], [0.5, 0.0], [0.5, 1.0]];
        let mut f1 = Face::new(smallvec![0, 4, 3], 1, 0);
        f1.uvs = vec![[0.0, 0.0], [0.5, 1.0], [0.0, 1.0]];
        // Adjacent pair across edge (1,4) with different material AND different UV on shared vertex 1
        let mut f2 = Face::new(smallvec![1, 2, 4], 1, 1);
        f2.mat_id = 1;
        f2.uvs = vec![[0.8, 0.0], [1.0, 0.0], [0.8, 1.0]];
        let mut f3 = Face::new(smallvec![2, 5, 4], 1, 1);
        f3.mat_id = 1;
        f3.uvs = vec![[1.0, 0.0], [1.0, 1.0], [0.8, 1.0]];
        m.faces.extend([f0, f1, f2, f3]);

        let joined = join_triangles_delimited(
            &m,
            &EdgeSelector::All,
            0.7,
            0.7,
            JoinDelimit {
                material: true,
                uv: true,
                sharp: true,
                seam: true,
            },
            9,
        )
        .unwrap();
        // Should merge (f0+f1) -> quad 0 and (f2+f3) -> quad 1, never crossing material/UV boundary (f0+f2).
        assert_eq!(joined.faces.len(), 2);
        assert!(joined.faces.iter().all(|f| f.verts.len() == 4));
        assert_eq!(joined.faces[0].mat_id, 0);
        assert_eq!(joined.faces[1].mat_id, 1);
        assert_eq!(joined.faces[0].uvs.len(), 4);

        // 2) Priority check: a strip of 3 triangles sharing edges (1,4) and (1,3):
        // flat pair (0,1,3)+(1,2,3) wins priority over angled wing (1,2,4).
        let mut p = PolyMesh::new();
        p.add_vert(Vec3::new(0.0, 0.0, 0.0)); // 0
        p.add_vert(Vec3::new(1.0, 0.0, 0.0)); // 1
        p.add_vert(Vec3::new(1.0, 1.0, 0.0)); // 2
        p.add_vert(Vec3::new(0.0, 1.0, 0.0)); // 3
        p.add_vert(Vec3::new(2.0, 0.5, 0.8)); // 4 bent upward
        p.faces.push(Face::new(smallvec![0, 1, 3], 1, 0));
        p.faces.push(Face::new(smallvec![1, 2, 3], 1, 0)); // coplanar quad with above
        p.faces.push(Face::new(smallvec![1, 4, 2], 1, 0)); // angled neighbor sharing (1,2)
        let prioritized = join_triangles_delimited(
            &p,
            &EdgeSelector::All,
            1.2,
            1.2,
            JoinDelimit::default(),
            10,
        )
        .unwrap();
        assert_eq!(prioritized.faces.len(), 2);
        assert!(prioritized.faces.iter().any(|f| f.verts.len() == 4 && !f.verts.contains(&4)));
    }
}
