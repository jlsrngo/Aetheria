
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PokeCenterMode {
    #[default]
    Median,
    MedianWeighted,
    Bounds,
}

pub fn poke_faces(mesh: &PolyMesh, sel: &FaceSelector, op_id: u32) -> Result<PolyMesh, String> {
    poke_faces_with_mode(mesh, sel, PokeCenterMode::Median, false, 0.0, op_id)
}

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
    for &v in &dissolve {
        if pair_verts.contains(&v) {
            continue;
        }
        let neighbors: Vec<usize> = orig_adjacency[v].iter().copied().collect();
        for nbr in neighbors {
            join_pair_across_edge(&mut out, v, nbr, op_id);
        }
    }

    if !pair_verts.is_empty() {
        let adjacency = adjacency_of(&out);
        let mut remap: Vec<usize> = (0..out.verts.len()).collect();
        for &v in &pair_verts {
            if let Some(&first) = adjacency[v].iter().next() {
                remap[v] = first;
            }
        }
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

    out.compact_unused_verts();
    Ok(out)
}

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
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpinOptions {
    pub angle_deg: f64,
    pub steps: usize,
    pub screw_offset: f64,
    pub duplicate: bool,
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DissolveEdgesOptions {
    pub angle_threshold_deg: f64,
    pub use_verts: bool,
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DissolveLimitedOptions {
    pub angle_limit_deg: f64,
    pub delimit_material: bool,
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

pub fn dissolve_faces(mesh: &PolyMesh, sel: &FaceSelector, op_id: u32) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel
        .select(mesh)
        .into_iter()
        .filter(|&fi| fi < mesh.faces.len())
        .collect();
    if selected.is_empty() {
        return Ok(mesh.clone());
    }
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
    let mut joined: HashMap<usize, Vec<usize>> = HashMap::new();
    for (rid, region) in regions.iter().enumerate() {
        if region.len() < 2 {
            continue;
        }
        if region.iter().any(|&fi| mesh.faces[fi].verts.len() < 3) {
            continue;
        }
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
                    well_formed = false;
                    break;
                }
            }
        }
        if !well_formed || next_of.is_empty() {
            continue;
        }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct JoinDelimit {
    pub material: bool,
    pub uv: bool,
    pub sharp: bool,
    pub seam: bool,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuadTriangulateMethod {
    #[default]
    Beauty,
    Fixed,
    Alternate,
    ShortEdge,
    LongEdge,
}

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
            let (p1, p2, p3, p4) = (pos[1], pos[2], pos[3], pos[0]);
            let flip = op_is_quad_flip(p1, p2, p3, p4);
            if flip & (1 << 0) != 0 {
                (0, 2)
            } else if flip & (1 << 1) != 0 {
                (1, 3)
            } else {
                match edge_ops::beautify_area_cost(p1, p2, p3, p4) {
                    Some(cost) if cost <= 0.0 => (1, 3),
                    _ => (0, 2),
                }
            }
        }
    }
}

pub(super) fn op_triangulate_face(mesh: &PolyMesh, face: &Face) -> Vec<SmallVec<[usize; 4]>> {
    op_triangulate_face_with_method(mesh, face, QuadTriangulateMethod::Beauty)
}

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
#[path = "ops_tests.rs"]
mod bmesh_ops_tests;
