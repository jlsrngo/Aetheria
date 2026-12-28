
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
pub mod wrap_shell;

pub use bisect_mirror::{bisect_plane_ex, mirror_mesh_ex};
pub use wrap_shell::{wrap_shell, WrapShellParams};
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
                    break chain[pos..].iter().min().copied().unwrap_or(cur);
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

#[path = "ops_dissolve.rs"]
mod ops_dissolve;
pub use self::ops_dissolve::*;

#[cfg(test)]
#[path = "ops_tests.rs"]
mod bmesh_ops_tests;
