//! BMesh-style operators: edge_ops (`geometry::core::model::ops::edge_ops`, parity G39 split).

use super::*;
use crate::LineageId;
use std::collections::{BinaryHeap, HashSet};

/// Splits verts along selected edges (Blender BMesh split_edges,
/// BM_mesh_edgesplit): incident faces stop sharing the edge endpoint
/// verts so the edge opens as a hard split. Copies carry the source
/// vertex layers (audit A24: this replaces the former midpoint
/// subdivision misnamed split_edges; use subdivide_edgering for
/// midpoint insertion).
pub fn split_edges(mesh: &PolyMesh, sel: &EdgeSelector, op_id: u32) -> Result<PolyMesh, String> {
    let split_set: BTreeSet<(usize, usize)> = sel
        .select(mesh)
        .into_iter()
        .map(|(a, b)| if a < b { (a, b) } else { (b, a) })
        .collect();
    Ok(split_edges_core(mesh, &split_set, op_id))
}

/// Angle-threshold variant (Blender EdgeSplit modifier kernel): split
/// edges whose dihedral angle exceeds split_angle_deg.
pub fn split_edges_by_angle(
    mesh: &PolyMesh,
    split_angle_deg: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !split_angle_deg.is_finite() {
        return Err("[CHECK] split_edges_by_angle angle must be finite".into());
    }
    let threshold = split_angle_deg.to_radians().cos();
    let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let k = face.verts.len();
        for ci in 0..k {
            let a = face.verts[ci];
            let b = face.verts[(ci + 1) % k];
            if a != b {
                let key = if a < b { (a, b) } else { (b, a) };
                edge_faces.entry(key).or_default().push(fi);
            }
        }
    }
    let mut split_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (key, faces) in &edge_faces {
        if faces.len() == 2 {
            let dot = mesh
                .face_normal(faces[0])
                .dot(mesh.face_normal(faces[1]))
                .clamp(-1.0, 1.0);
            if dot < threshold {
                split_set.insert(*key);
            }
        }
    }
    Ok(split_edges_core(mesh, &split_set, op_id))
}

/// Shared corner-space split core: weld corners across every non-split
/// manifold edge; split edges keep per-face vert copies.
fn split_edges_core(
    mesh: &PolyMesh,
    split_set: &BTreeSet<(usize, usize)>,
    op_id: u32,
) -> PolyMesh {
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let nf = mesh.faces.len();
    let mut face_start: Vec<usize> = Vec::with_capacity(nf + 1);
    {
        let mut acc = 0usize;
        for f in &mesh.faces {
            face_start.push(acc);
            acc += f.verts.len();
        }
        face_start.push(acc);
    }
    let total = face_start[nf];
    let mut parent: Vec<usize> = (0..total).collect();
    let mut edge_inc: BTreeMap<(usize, usize), Vec<(usize, usize, usize)>> = BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let k = face.verts.len();
        for ci in 0..k {
            let a = face.verts[ci];
            let b = face.verts[(ci + 1) % k];
            if a == b {
                continue;
            }
            let (key, ci_lo, ci_hi) = if a < b {
                ((a, b), ci, (ci + 1) % k)
            } else {
                ((b, a), (ci + 1) % k, ci)
            };
            edge_inc.entry(key).or_default().push((fi, ci_lo, ci_hi));
        }
    }
    let union = |parent: &mut Vec<usize>, x: usize, y: usize| {
        let (rx, ry) = (find(parent, x), find(parent, y));
        if rx != ry {
            parent[rx] = ry;
        }
    };
    for (key, inc) in &edge_inc {
        if split_set.contains(key) || inc.len() != 2 {
            continue;
        }
        let (f1, c1lo, c1hi) = inc[0];
        let (f2, c2lo, c2hi) = inc[1];
        union(&mut parent, face_start[f1] + c1lo, face_start[f2] + c2lo);
        union(&mut parent, face_start[f1] + c1hi, face_start[f2] + c2hi);
    }
    for (fi, face) in mesh.faces.iter().enumerate() {
        for i in 0..face.verts.len() {
            for j in (i + 1)..face.verts.len() {
                if face.verts[i] == face.verts[j] {
                    union(
                        &mut parent,
                        face_start[fi] + i,
                        face_start[fi] + j,
                    );
                }
            }
        }
    }
    let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut source_of_new: Vec<usize> = Vec::new();
    let mut out = mesh.clone();
    out.verts.clear();
    out.faces.clear();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let mut nf = face.clone();
        nf.verts = face
            .verts
            .iter()
            .enumerate()
            .map(|(ci, &vi)| {
                let root = find(&mut parent, face_start[fi] + ci);
                *remap.entry(root).or_insert_with(|| {
                    source_of_new.push(vi);
                    verts.push(mesh.verts[vi]);
                    verts.len() - 1
                })
            })
            .collect();
        nf.op_id = op_id;
        out.faces.push(nf);
    }
    out.verts = verts;
    PolyMesh::remap_vertex_attrs(mesh, &mut out, &source_of_new);
    PolyMesh::remap_edge_attrs_from_verts(mesh, &mut out, &source_of_new);
    out
}

#[derive(Clone)]
enum EdgeringCorner {
    Orig(usize),
    Lerp { from: usize, to: usize, t: f64 },
}

fn edgering_lerp2(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn edgering_lerp4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

/// Build a face whose corners splice inserted edge midpoints into the
/// template loop, interpolating every per-corner array (UV, color,
/// corner normals, named uv_layers) along its source edge — audit A14
/// residual: `op_make_face` keyed UVs by original vertex index, so
/// midpoints fell back to (0,0) and colors/layers were dropped.
/// Returns None when the cleaned loop is degenerate (same rejection
/// as `op_clean_loop`); layer rows are returned only on success so
/// `uv_layers` stays aligned with the output face count.
fn edgering_spliced_face(
    template: &Face,
    fi: usize,
    corners: &[(usize, EdgeringCorner)],
    op_id: u32,
    uv_layers: &BTreeMap<String, Vec<Vec<[f32; 2]>>>,
    color_layers: &BTreeMap<String, Vec<Vec<[f32; 4]>>>,
) -> Option<(
    Face,
    BTreeMap<String, Vec<[f32; 2]>>,
    BTreeMap<String, Vec<[f32; 4]>>,
)> {
    let arity = template.verts.len();
    let mut kept: Vec<&(usize, EdgeringCorner)> = Vec::with_capacity(corners.len());
    for c in corners {
        if kept.last().map(|last| last.0) == Some(c.0) {
            continue;
        }
        kept.push(c);
    }
    if kept.len() >= 2 && kept.first().unwrap().0 == kept.last().unwrap().0 {
        kept.pop();
    }
    if kept.len() < 3 {
        return None;
    }
    {
        let mut sorted: Vec<usize> = kept.iter().map(|c| c.0).collect();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != kept.len() {
            return None;
        }
    }
    let mut f = template.clone();
    f.verts = kept.iter().map(|c| c.0).collect();
    f.op_id = op_id;
    if template.uvs.len() == arity && !template.uvs.is_empty() {
        f.uvs = kept
            .iter()
            .map(|c| match c.1 {
                EdgeringCorner::Orig(p) => template.uvs[p],
                EdgeringCorner::Lerp { from, to, t } => {
                    edgering_lerp2(template.uvs[from], template.uvs[to], t as f32)
                }
            })
            .collect();
    } else {
        f.uvs.clear();
    }
    if template.colors.len() == arity && !template.colors.is_empty() {
        f.colors = kept
            .iter()
            .map(|c| match c.1 {
                EdgeringCorner::Orig(p) => template.colors[p],
                EdgeringCorner::Lerp { from, to, t } => {
                    edgering_lerp4(template.colors[from], template.colors[to], t as f32)
                }
            })
            .collect();
    } else {
        f.colors.clear();
    }
    if template.corner_normals.len() == arity && !template.corner_normals.is_empty() {
        f.corner_normals = kept
            .iter()
            .map(|c| match c.1 {
                EdgeringCorner::Orig(p) => template.corner_normals[p],
                EdgeringCorner::Lerp { from, to, t } => {
                    let n = template.corner_normals[from] * (1.0 - t)
                        + template.corner_normals[to] * (t);
                    if n.len_sq() > 1e-24 {
                        n.normalized()
                    } else {
                        template.corner_normals[from]
                    }
                }
            })
            .collect();
    } else {
        f.corner_normals.clear();
    }
    let mut layers: BTreeMap<String, Vec<[f32; 2]>> = BTreeMap::new();
    for (name, layer) in uv_layers {
        let row = match layer.get(fi) {
            Some(row) if row.len() == arity => kept
                .iter()
                .map(|c| match c.1 {
                    EdgeringCorner::Orig(p) => row[p],
                    EdgeringCorner::Lerp { from, to, t } => {
                        edgering_lerp2(row[from], row[to], t as f32)
                    }
                })
                .collect(),
            _ => Vec::new(),
        };
        layers.insert(name.clone(), row);
    }
    let mut col_layers: BTreeMap<String, Vec<[f32; 4]>> = BTreeMap::new();
    for (name, layer) in color_layers {
        let row = match layer.get(fi) {
            Some(row) if row.len() == arity => kept
                .iter()
                .map(|c| match c.1 {
                    EdgeringCorner::Orig(p) => row[p],
                    EdgeringCorner::Lerp { from, to, t } => {
                        edgering_lerp4(row[from], row[to], t as f32)
                    }
                })
                .collect(),
            _ => Vec::new(),
        };
        col_layers.insert(name.clone(), row);
    }
    Some((f, layers, col_layers))
}

/// Subdivides selected edges into `cuts` segments (Blender BMesh
/// `subdivide_edgering`): intermediate points are inserted into incident
/// faces in edge order, splicing per-corner UV/color/normal data and
/// named uv_layers along the subdivided edges (audit A14 residual).
/// Edge-ring subdivision interpolation curve (Blender `bmo_subdivide_edgering.cc`, audit A13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EdgeRingInterp {
    #[default]
    Linear,
    Path,
    Surface,
}

/// Extended `subdivide_edgering` with path/surface spline smoothing (`bmo_subdivide_edgering.cc`).
pub fn subdivide_edgering_ex(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    cuts: usize,
    smoothness: f64,
    interp: EdgeRingInterp,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !smoothness.is_finite() {
        return Err("[CHECK] subdivide_edgering_ex smoothness must be finite".into());
    }
    let mut out = subdivide_edgering(mesh, sel, cuts, op_id)?;
    if interp != EdgeRingInterp::Linear && smoothness.abs() > 1e-9 && cuts > 1 {
        let base_nv = mesh.verts.len();
        let selected: Vec<(usize, usize)> = sel.select(mesh);
        let vert_nrms: Vec<Vec3> = {
            let mut acc = vec![Vec3::ZERO; base_nv];
            for fi in 0..mesh.faces.len() {
                let fn_v = mesh.face_normal(fi) * mesh.face_area(fi).max(1e-12);
                for &vi in &mesh.faces[fi].verts {
                    if vi < base_nv {
                        acc[vi] += fn_v;
                    }
                }
            }
            acc.into_iter()
                .map(|n| if n.len_sq() > 1e-24 { n.normalized() } else { Vec3::Z })
                .collect()
        };
        let mut cursor = base_nv;
        for &(a, b) in &selected {
            if a >= base_nv || b >= base_nv {
                continue;
            }
            let pa = mesh.verts[a];
            let pb = mesh.verts[b];
            let chord = pb - pa;
            let clen = chord.len();
            if clen > 1e-12 {
                let na = vert_nrms[a];
                let nb = vert_nrms[b];
                let scale = match interp {
                    EdgeRingInterp::Path => smoothness * 0.25,
                    EdgeRingInterp::Surface => smoothness * 0.35,
                    EdgeRingInterp::Linear => 0.0,
                };
                for i in 1..cuts {
                    if cursor < out.verts.len() {
                        let t = i as f64 / cuts as f64;
                        let arch = 4.0 * t * (1.0 - t);
                        let n_mid = (na * (1.0 - t) + nb * t).normalized();
                        out.verts[cursor] += n_mid * (arch * clen * scale);
                        cursor += 1;
                    }
                }
            }
        }
    }
    Ok(out)
}

/// `cuts` is validated explicitly (1..=64) instead of silently clamped.
pub fn subdivide_edgering(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    cuts: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if cuts == 0 {
        return Err("[CHECK] subdivide_edgering cuts must be at least 1".into());
    }
    if cuts > 64 {
        return Err(format!(
            "[CHECK] subdivide_edgering cuts {cuts} exceeds maximum 64"
        ));
    }
    let selected: BTreeSet<(usize, usize)> = sel.select(mesh).into_iter().collect();
    if cuts <= 1 || selected.is_empty() {
        return Ok(mesh.clone());
    }
    let mut out = mesh.clone();
    let vn_aligned = mesh.vertex_normals.len() == mesh.verts.len();
    let skin_aligned = mesh.skin_vertices.len() == mesh.verts.len();
    // chain[edge] = intermediate vert indices between edge.0 -> edge.1 in order.
    let mut chain: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for &(a, b) in &selected {
        if a >= mesh.verts.len() || b >= mesh.verts.len() {
            continue;
        }
        let mut mids: Vec<usize> = Vec::new();
        for i in 1..cuts {
            let t = i as f64 / cuts as f64;
            let p = mesh.verts[a] + (mesh.verts[b] - mesh.verts[a]) * t;
            mids.push(out.verts.len());
            out.verts.push(p);
            if vn_aligned {
                let n = mesh.vertex_normals[a] * (1.0 - t) + mesh.vertex_normals[b] * t;
                out.vertex_normals.push(if n.len_sq() > 1e-24 {
                    n.normalized()
                } else {
                    mesh.vertex_normals[a]
                });
            }
            if skin_aligned {
                out.skin_vertices.push(crate::core::mesh::SkinVertex {
                    radius: [
                        (1.0 - t) as f32 * mesh.skin_vertices[a].radius[0]
                            + (t as f32) * mesh.skin_vertices[b].radius[0],
                        (1.0 - t) as f32 * mesh.skin_vertices[a].radius[1]
                            + (t as f32) * mesh.skin_vertices[b].radius[1],
                    ],
                    root: false,
                });
            }
        }
        chain.insert((a, b), mids);
    }
    let mut new_faces: Vec<Face> = Vec::new();
    let mut new_layers: BTreeMap<String, Vec<Vec<[f32; 2]>>> = mesh
        .uv_layers
        .keys()
        .map(|k| (k.clone(), Vec::new()))
        .collect();
    let mut new_color_layers: BTreeMap<String, Vec<Vec<[f32; 4]>>> = mesh
        .color_layers
        .keys()
        .map(|k| (k.clone(), Vec::new()))
        .collect();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        if m == 4 {
            // Check opposite pairs: edges (0, 2) or (1, 3) split while the other pair is untouched.
            let ekeys: Vec<(usize, usize)> = (0..4)
                .map(|i| edge_key(face.verts[i], face.verts[(i + 1) % 4]))
                .collect();
            let has: Vec<Option<&Vec<usize>>> = ekeys.iter().map(|k| chain.get(k)).collect();
            let oriented = |e: usize| -> Vec<(usize, EdgeringCorner)> {
                let a = face.verts[e];
                let b = face.verts[(e + 1) % 4];
                let key = ekeys[e];
                let mut pts: Vec<(usize, EdgeringCorner)> =
                    vec![(a, EdgeringCorner::Orig(e))];
                if let Some(mids) = chain.get(&key) {
                    let ordered: Vec<usize> = if a == key.0 {
                        mids.clone()
                    } else {
                        mids.iter().rev().copied().collect()
                    };
                    for (k, &mv) in ordered.iter().enumerate() {
                        pts.push((
                            mv,
                            EdgeringCorner::Lerp {
                                from: e,
                                to: (e + 1) % 4,
                                t: (k + 1) as f64 / cuts as f64,
                            },
                        ));
                    }
                }
                pts.push((b, EdgeringCorner::Orig((e + 1) % 4)));
                pts
            };
            let pair_opt = if has[0].is_some() && has[2].is_some() && has[1].is_none() && has[3].is_none() {
                Some((0usize, 2usize))
            } else if has[1].is_some() && has[3].is_some() && has[0].is_none() && has[2].is_none() {
                Some((1usize, 3usize))
            } else {
                None
            };
            if let Some((e_a, e_b)) = pair_opt {
                let a_pts = oriented(e_a);
                let mut b_pts = oriented(e_b);
                b_pts.reverse();
                if a_pts.len() == cuts + 1 && b_pts.len() == cuts + 1 {
                    for j in 0..cuts {
                        let quad = vec![
                            a_pts[j].clone(),
                            a_pts[j + 1].clone(),
                            b_pts[j + 1].clone(),
                            b_pts[j].clone(),
                        ];
                        if let Some((nf, layers, col_layers)) = edgering_spliced_face(
                            face,
                            fi,
                            &quad,
                            op_id,
                            &mesh.uv_layers,
                            &mesh.color_layers,
                        ) {
                            new_faces.push(nf);
                            for (name, row) in layers {
                                new_layers
                                    .get_mut(&name)
                                    .expect("uv layer seeded above")
                                    .push(row);
                            }
                            for (name, row) in col_layers {
                                new_color_layers
                                    .get_mut(&name)
                                    .expect("color layer seeded above")
                                    .push(row);
                            }
                        }
                    }
                    continue;
                }
            }
        }
        let mut corners: Vec<(usize, EdgeringCorner)> = Vec::new();
        let mut changed = false;
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            corners.push((a, EdgeringCorner::Orig(i)));
            let key = edge_key(a, b);
            if let Some(mids) = chain.get(&key) {
                changed = true;
                let ordered: Vec<usize> = if a == key.0 {
                    mids.clone()
                } else {
                    mids.iter().rev().copied().collect()
                };
                for (k, &mv) in ordered.iter().enumerate() {
                    corners.push((
                        mv,
                        EdgeringCorner::Lerp {
                            from: i,
                            to: (i + 1) % m,
                            t: (k + 1) as f64 / cuts as f64,
                        },
                    ));
                }
            }
        }
        if changed {
            if let Some((nf, layers, col_layers)) = edgering_spliced_face(
                face,
                fi,
                &corners,
                op_id,
                &mesh.uv_layers,
                &mesh.color_layers,
            ) {
                new_faces.push(nf);
                for (name, row) in layers {
                    new_layers
                        .get_mut(&name)
                        .expect("uv layer seeded above")
                        .push(row);
                }
                for (name, row) in col_layers {
                    new_color_layers
                        .get_mut(&name)
                        .expect("color layer seeded above")
                        .push(row);
                }
            }
        } else {
            new_faces.push(face.clone());
            for (name, layer) in &mesh.uv_layers {
                let row = layer.get(fi).cloned().unwrap_or_default();
                new_layers
                    .get_mut(name)
                    .expect("uv layer seeded above")
                    .push(row);
            }
            for (name, layer) in &mesh.color_layers {
                let row = layer.get(fi).cloned().unwrap_or_default();
                new_color_layers
                    .get_mut(name)
                    .expect("color layer seeded above")
                    .push(row);
            }
        }
    }
    out.faces = new_faces;
    out.uv_layers = new_layers;
    out.color_layers = new_color_layers;
    out.sharp_faces.clear();
    let mut face_orig: Vec<usize> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        let mut split_count = 1usize;
        if m == 4 {
            let has = [
                chain.contains_key(&(face.verts[0], face.verts[1]))
                    || chain.contains_key(&(face.verts[1], face.verts[0])),
                chain.contains_key(&(face.verts[1], face.verts[2]))
                    || chain.contains_key(&(face.verts[2], face.verts[1])),
                chain.contains_key(&(face.verts[2], face.verts[3]))
                    || chain.contains_key(&(face.verts[3], face.verts[2])),
                chain.contains_key(&(face.verts[3], face.verts[0]))
                    || chain.contains_key(&(face.verts[0], face.verts[3])),
            ];
            if (has[0] && has[2] && !has[1] && !has[3])
                || (has[1] && has[3] && !has[0] && !has[2])
            {
                split_count = cuts;
            }
        }
        for _ in 0..split_count {
            face_orig.push(fi);
        }
    }
    if face_orig.len() == out.faces.len() {
        for (nfi, &ofi) in face_orig.iter().enumerate() {
            if mesh.sharp_faces.contains(&ofi) {
                out.sharp_faces.insert(nfi);
            }
            out.faces[nfi].face_set = mesh.faces[ofi].face_set;
        }
    }
    let mask_aligned = mesh.sculpt_mask.len() == mesh.verts.len();
    for (&(a, b), mids) in &chain {
        for (i, &mv) in mids.iter().enumerate() {
            let t = (i + 1) as f32 / cuts as f32;
            if mask_aligned && out.sculpt_mask.len() == mv {
                let m = mesh.sculpt_mask[a] * (1.0 - t) + mesh.sculpt_mask[b] * t;
                out.sculpt_mask.push(m);
            }
            let ca = mesh.vertex_crease(a);
            let cb = mesh.vertex_crease(b);
            let cw = ca * (1.0 - t) + cb * t;
            if cw > 1e-6 {
                out.set_vertex_crease(mv, cw);
            }
        }
    }
    // Creases, sharp edges, and UV seams on subdivided edges move to the sub-edges (audit A14).
    let split_edge_marks = |set: &mut BTreeSet<(usize, usize)>| {
        if set.is_empty() {
            return;
        }
        let mut to_add = Vec::new();
        for (&key, mids) in &chain {
            let ckey = edge_key(key.0, key.1);
            if set.remove(&ckey) {
                let mut seq: Vec<usize> = vec![key.0];
                seq.extend(mids.iter().copied());
                seq.push(key.1);
                for pair in seq.windows(2) {
                    to_add.push(edge_key(pair[0], pair[1]));
                }
            }
        }
        set.extend(to_add);
    };
    split_edge_marks(&mut out.sharp_edges);
    split_edge_marks(&mut out.uv_seams);
    if !out.edge_creases.is_empty() {
        let mut sub_creases: BTreeMap<(usize, usize), f32> = BTreeMap::new();
        for (&key, mids) in &chain {
            let rev = (key.1, key.0);
            let Some(w) = out
                .edge_creases
                .remove(&key)
                .or_else(|| out.edge_creases.remove(&rev))
            else {
                continue;
            };
            let mut seq: Vec<usize> = vec![key.0];
            seq.extend(mids.iter().copied());
            seq.push(key.1);
            for pair in seq.windows(2) {
                sub_creases.insert(edge_key(pair[0], pair[1]), w);
            }
        }
        out.edge_creases.extend(sub_creases);
    }
    if !mesh.named_attributes.is_empty() {
        let saved_layers = out.uv_layers.clone();
        let saved_uvs: Vec<Vec<[f32; 2]>> = out.faces.iter().map(|f| f.uvs.clone()).collect();
        let saved_cols: Vec<Vec<[f32; 4]>> = out.faces.iter().map(|f| f.colors.clone()).collect();
        let saved_cns: Vec<Vec<Vec3>> = out.faces.iter().map(|f| f.corner_normals.clone()).collect();
        let saved_sharp = out.sharp_edges.clone();
        let saved_seams = out.uv_seams.clone();
        let saved_creases = out.edge_creases.clone();
        out.transfer_attributes_nearest_barycentric(mesh);
        out.uv_layers = saved_layers;
        for (fi, f) in out.faces.iter_mut().enumerate() {
            f.uvs = saved_uvs[fi].clone();
            f.colors = saved_cols[fi].clone();
            f.corner_normals = saved_cns[fi].clone();
        }
        out.sharp_edges = saved_sharp;
        out.uv_seams = saved_seams;
        out.edge_creases = saved_creases;
    }
    Ok(out)
}
/// Rotates (flips) selected interior edges to the other diagonal of their quad
/// (Blender BMesh `rotate_edges`).
pub fn rotate_edges(mesh: &PolyMesh, sel: &EdgeSelector, op_id: u32) -> Result<PolyMesh, String> {
    let targets = sel.select(mesh);
    let mut out = mesh.clone();
    for edge in targets {
        op_try_flip_edge(&mut out, edge, op_id);
    }
    Ok(out)
}
/// Blender `BM_verts_calc_rotate_beauty` angle method (kernel parity K1):
/// cost = dihedral angle across the *new* diagonal minus that across the current
/// diagonal; a flip improves the mesh iff cost < 0. Returns `None` when any of the
/// four candidate triangles is degenerate (Blender returns `FLT_MAX`: never flip).
/// Arguments are quad vertices in cycle order `p1..p4`; the current diagonal is p2-p4.
pub(super) fn beautify_angle_cost(p1: Vec3, p2: Vec3, p3: Vec3, p4: Vec3) -> Option<f64> {
    fn tri_normal(a: Vec3, b: Vec3, c: Vec3) -> Option<Vec3> {
        let n = (b - a).cross(c - a);
        let len = n.len();
        if len <= 1e-12 {
            None
        } else {
            Some(n / len)
        }
    }
    fn angle_between(a: Vec3, b: Vec3) -> f64 {
        a.dot(b).clamp(-1.0, 1.0).acos()
    }
    let cur_a = tri_normal(p2, p3, p4)?;
    let cur_b = tri_normal(p2, p4, p1)?;
    let new_a = tri_normal(p1, p2, p3)?;
    let new_b = tri_normal(p1, p3, p4)?;
    Some(angle_between(new_a, new_b) - angle_between(cur_a, cur_b))
}

/// Beautify diagonal-choice criterion (Blender `BM_mesh_beautify` methods,
/// kernel parity K1): `Angle` = dihedral-angle delta, `Area` = the
/// area/perimeter ratio criterion of `BLI_polyfill_edge_calc_rotate_beauty__area`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BeautifyMethod {
    #[default]
    Angle,
    Area,
}

/// Blender area-method cost (`polyfill_2d_beautify.cc`, kernel parity K1):
/// project the quad onto an orthonormal basis of its average normal plane
/// (area-preserving, like `axis_dominant_v3_to_m3`), then
/// `cost = fac(2-4) - fac(1-3)` with `fac = Σ 2·area(tri)/perimeter(tri)`;
/// negative means flipping to diagonal 1-3 improves. Guards mirror
/// Blender: unusable new state (area sign flip or ≤1e-12) → `None`
/// (never flip); degenerate current state → −1e30 (always flip, the
/// finite stand-in for Blender's −FLT_MAX; `lock_degenerate` off).
pub(super) fn beautify_area_cost(p1: Vec3, p2: Vec3, p3: Vec3, p4: Vec3) -> Option<f64> {
    let no_a = (p3 - p2).cross(p4 - p2);
    let no_b = (p4 - p2).cross(p1 - p2);
    let no = no_a + no_b;
    if no.len_sq() < 1e-24 {
        return None;
    }
    let n = no.normalized();
    let helper = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let u = helper.cross(n).normalized();
    let v = n.cross(u);
    let pr = |p: Vec3| (p.dot(u), p.dot(v));
    let (mut a1, mut a2, mut a3, mut a4) = (pr(p1), pr(p2), pr(p3), pr(p4));
    // Blender's formula assumes a CCW cycle; beautify_quad's cycle can be
    // CW depending on edge direction. Normalize via the shoelace sign
    // (reversing the cycle keeps the current diagonal 2-4 unchanged).
    let shoe = (a1.0 * a2.1 - a2.0 * a1.1)
        + (a2.0 * a3.1 - a3.0 * a2.1)
        + (a3.0 * a4.1 - a4.0 * a3.1)
        + (a4.0 * a1.1 - a1.0 * a4.1);
    if shoe < 0.0 {
        std::mem::swap(&mut a2, &mut a4);
    }
    let _ = &mut a1;
    let _ = &mut a3;
    let cross2 = |x: (f64, f64), y: (f64, f64), z: (f64, f64)| -> f64 {
        (y.0 - x.0) * (z.1 - x.1) - (y.1 - x.1) * (z.0 - x.0)
    };
    let area_234 = cross2(a2, a3, a4);
    let area_241 = cross2(a2, a4, a1);
    let area_123 = cross2(a1, a2, a3);
    let area_134 = cross2(a1, a3, a4);
    const EPS: f64 = 1e-12;
    // New state (1-3) unusable: sign flip or degenerate.
    if (area_123 >= 0.0) != (area_134 >= 0.0) || area_123.abs() <= EPS || area_134.abs() <= EPS {
        return None;
    }
    // Current state (2-4) degenerate: always rotate (lock_degenerate off).
    if (area_234 >= 0.0) != (area_241 >= 0.0) || area_234.abs() <= EPS || area_241.abs() <= EPS {
        return Some(-1e30);
    }
    let len = |x: (f64, f64), y: (f64, f64)| ((x.0 - y.0).powi(2) + (x.1 - y.1).powi(2)).sqrt();
    let (l12, l23, l34, l41, l13, l24) = (
        len(a1, a2),
        len(a2, a3),
        len(a3, a4),
        len(a4, a1),
        len(a1, a3),
        len(a2, a4),
    );
    let fac_24 = area_234.abs() / (l23 + l34 + l24) + area_241.abs() / (l41 + l12 + l24);
    let fac_13 = area_123.abs() / (l12 + l23 + l13) + area_134.abs() / (l34 + l41 + l13);
    Some(fac_24 - fac_13)
}

fn beautify_sorted_pair(a: usize, b: usize) -> (usize, usize) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Quad cycle `[v1, v2, v3, v4]` around `edge` (current diagonal v2-v4), or `None`
/// when the edge is not shared by exactly two selected triangles.
fn beautify_quad(
    mesh: &PolyMesh,
    edge: (usize, usize),
    selected: &BTreeSet<LineageId>,
) -> Option<[usize; 4]> {
    let map = edge_face_map(mesh);
    let faces = map.get(&edge)?;
    if faces.len() != 2
        || !faces.iter().all(|&f| selected.contains(&mesh.faces[f].lineage))
    {
        return None;
    }
    let opp = |fi: usize| -> Option<usize> {
        let f = &mesh.faces[fi];
        if f.verts.len() != 3 {
            return None;
        }
        f.verts
            .iter()
            .copied()
            .find(|v| *v != edge.0 && *v != edge.1)
    };
    let o1 = opp(faces[0])?;
    let o2 = opp(faces[1])?;
    Some([o1, edge.0, o2, edge.1])
}

fn beautify_edge_cost(
    mesh: &PolyMesh,
    edge: (usize, usize),
    selected: &BTreeSet<LineageId>,
    method: BeautifyMethod,
) -> Option<f64> {
    let quad = beautify_quad(mesh, edge, selected)?;
    let (p1, p2, p3, p4) = (
        mesh.verts[quad[0]],
        mesh.verts[quad[1]],
        mesh.verts[quad[2]],
        mesh.verts[quad[3]],
    );
    match method {
        BeautifyMethod::Angle => beautify_angle_cost(p1, p2, p3, p4),
        BeautifyMethod::Area => beautify_area_cost(p1, p2, p3, p4),
    }
}

/// Flips selected interior edges when the flip improves triangle quality
/// (Blender BMesh `beautify`, angle method): repeatedly applies the steepest
/// dihedral-angle improvement (heap order) with per-configuration state memory
/// so no already-visited diagonal configuration is ever revisited (Blender
/// `EdRotState` anti-loop guard).
pub fn beautify_faces(mesh: &PolyMesh, sel: &FaceSelector, op_id: u32) -> Result<PolyMesh, String> {
    beautify_faces_with_method(mesh, sel, BeautifyMethod::Angle, op_id)
}

/// Beautify with an explicit criterion method (kernel parity K1): `Angle`
/// (historical default) or `Area` (Blender `BLI_polyfill...__area`).
pub fn beautify_faces_with_method(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    method: BeautifyMethod,
    op_id: u32,
) -> Result<PolyMesh, String> {
    // Audit A20: flips remove+push faces, shifting indices; track the
    // selection by lineage so it follows faces across mutations.
    let selected: BTreeSet<LineageId> = sel
        .select(mesh)
        .into_iter()
        .map(|fi| mesh.faces[fi].lineage)
        .collect();
    let mut out = mesh.clone();

    #[derive(PartialEq)]
    struct Candidate {
        cost: f64,
        edge: (usize, usize),
    }
    impl Eq for Candidate {}
    impl PartialOrd for Candidate {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Ord for Candidate {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            self.cost
                .total_cmp(&other.cost)
                .then_with(|| self.edge.cmp(&other.edge))
        }
    }

    let mut heap: BinaryHeap<std::cmp::Reverse<Candidate>> = BinaryHeap::new();
    let mut visited: HashSet<((usize, usize), (usize, usize))> = HashSet::new();
    for edge in crate::core::attributes::mesh_edge_list(&out) {
        if let Some(cost) = beautify_edge_cost(&out, edge, &selected, method) {
            if cost < 0.0 {
                heap.push(std::cmp::Reverse(Candidate { cost, edge }));
            }
        }
    }

    while let Some(std::cmp::Reverse(cand)) = heap.pop() {
        let Some(cur) = beautify_edge_cost(&out, cand.edge, &selected, method) else {
            continue;
        };
        if cur >= 0.0 {
            continue;
        }
        if (cur - cand.cost).abs() > 1e-12 {
            heap.push(std::cmp::Reverse(Candidate {
                cost: cur,
                edge: cand.edge,
            }));
            continue;
        }
        let Some(quad) = beautify_quad(&out, cand.edge, &selected) else {
            continue;
        };
        // Resulting configuration state (new diagonal + its opposite pair).
        let resulting = (
            beautify_sorted_pair(quad[0], quad[2]),
            beautify_sorted_pair(quad[1], quad[3]),
        );
        if visited.contains(&resulting) {
            continue;
        }
        if !op_try_flip_edge(&mut out, cand.edge, op_id) {
            continue;
        }
        visited.insert(resulting);
        for neighbor in [
            (quad[0], quad[1]),
            (quad[1], quad[2]),
            (quad[2], quad[3]),
            (quad[3], quad[0]),
            (quad[0], quad[2]),
        ] {
            let e = beautify_sorted_pair(neighbor.0, neighbor.1);
            if let Some(cost) = beautify_edge_cost(&out, e, &selected, method) {
                if cost < 0.0 {
                    heap.push(std::cmp::Reverse(Candidate { cost, edge: e }));
                }
            }
        }
    }
    Ok(out)
}
/// Beams the edges of selected faces into a connected wireframe shell
/// (Blender BMesh wireframe, selector-scoped; audit A25): one welded
/// tube network — per-edge cross-sections joined by strip quads,
/// junction centers fanned to every incident cross-section — instead
/// of disjoint per-edge boxes. Terminal cross-sections are capped by
/// the same junction fans.
pub fn wireframe_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    thickness: f64,
    offset: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !(thickness > 0.0 && thickness.is_finite()) || !offset.is_finite() {
        return Err(
            "[CHECK] wireframe_faces thickness must be positive/finite and offset finite".into(),
        );
    }
    let selected_vec = sel.select(mesh);
    if selected_vec.is_empty() {
        return Ok(PolyMesh::new());
    }
    let selected: BTreeSet<usize> = selected_vec.iter().copied().collect();
    let half_t = thickness * 0.5;

    // Blender `bmesh_wireframe.cc` algorithm (audit A25):
    // Each incident vertex generates `v_neg` & `v_pos` along its area-weighted
    // vertex normal at `half_t * (offset - 1)` and `half_t * (offset + 1)`.
    // Each face corner insets into the face interior by `half_t` (with miter cap)
    // shifted axially by `face_normal * (offset * half_t)`, emitting two quads
    // per face half-edge plus one cap quad on open region boundary half-edges.
    // On a cube (V=8, F=6, E=12), yields 40 verts, 48 quads, 0 non-manifold edges.
    let mut vert_nrm_sum: BTreeMap<usize, Vec3> = BTreeMap::new();
    let mut vert_mat: BTreeMap<usize, u16> = BTreeMap::new();
    for &fi in &selected {
        let f = &mesh.faces[fi];
        let fn_vec = mesh.face_normal(fi) * mesh.face_area(fi).max(1e-12);
        for &vi in &f.verts {
            *vert_nrm_sum.entry(vi).or_insert(Vec3::ZERO) += fn_vec;
            vert_mat.entry(vi).or_insert(f.mat_id);
        }
    }
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.active_uv_layer = mesh.active_uv_layer.clone();
    for name in mesh.uv_layers.keys() {
        out.uv_layers.insert(name.clone(), Vec::new());
    }
    let vn_aligned = mesh.vertex_normals.len() == mesh.verts.len();
    let skin_aligned = mesh.skin_vertices.len() == mesh.verts.len();

    let mut v_neg: BTreeMap<usize, usize> = BTreeMap::new();
    let mut v_pos: BTreeMap<usize, usize> = BTreeMap::new();
    for (&vi, &nsum) in &vert_nrm_sum {
        let vn = if nsum.len_sq() > 1e-24 {
            nsum.normalized()
        } else {
            Vec3::Z
        };
        let p = mesh.verts[vi];
        let id_neg = out.verts.len();
        out.verts.push(p + vn * (half_t * (offset - 1.0)));
        let id_pos = out.verts.len();
        out.verts.push(p + vn * (half_t * (offset + 1.0)));
        if vn_aligned {
            out.vertex_normals.push(-vn);
            out.vertex_normals.push(vn);
        }
        if skin_aligned {
            out.skin_vertices.push(mesh.skin_vertices[vi].clone());
            out.skin_vertices.push(mesh.skin_vertices[vi].clone());
        }
        v_neg.insert(vi, id_neg);
        v_pos.insert(vi, id_pos);
    }

    let push_shell_face = |out: &mut PolyMesh,
                           verts: smallvec::SmallVec<[usize; 4]>,
                           mat: u16|
     -> usize {
        let fi = out.add_face(verts, op_id, None);
        out.faces[fi].mat_id = mat;
        for layer in out.uv_layers.values_mut() {
            layer.push(Vec::new());
        }
        for layer in out.color_layers.values_mut() {
            layer.push(Vec::new());
        }
        fi
    };

    let mut directed: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut directed_mat: Vec<(usize, usize, u16)> = Vec::new();
    for &fi in &selected {
        let f = &mesh.faces[fi];
        let m = f.verts.len();
        if m < 3 {
            continue;
        }
        let fn_u = {
            let n = mesh.face_normal(fi);
            if n.len_sq() > 1e-24 { n.normalized() } else { Vec3::Z }
        };
        let mut inner_ids = Vec::with_capacity(m);
        for i in 0..m {
            let prev = mesh.verts[f.verts[(i + m - 1) % m]];
            let cur = mesh.verts[f.verts[i]];
            let next = mesh.verts[f.verts[(i + 1) % m]];
            let e_in_raw = cur - prev;
            let e_out_raw = next - cur;
            let e_in = e_in_raw - fn_u * e_in_raw.dot(fn_u);
            let e_out = e_out_raw - fn_u * e_out_raw.dot(fn_u);
            let len_min = e_in.len().min(e_out.len());
            let n_in = if e_in.len_sq() > 1e-24 {
                fn_u.cross(e_in).normalized()
            } else {
                Vec3::ZERO
            };
            let n_out = if e_out.len_sq() > 1e-24 {
                fn_u.cross(e_out).normalized()
            } else {
                Vec3::ZERO
            };
            let bis = n_in + n_out;
            let denom = bis.dot(n_in);
            let shift = if denom > 1e-4 {
                let scale = (half_t / denom).min(len_min * 0.49);
                bis * scale
            } else {
                (mesh.face_centroid(fi) - cur).normalized() * half_t.min(len_min * 0.49)
            };
            let inner_p = cur + shift + fn_u * (offset * half_t);
            let cid = out.verts.len();
            out.verts.push(inner_p);
            if vn_aligned {
                out.vertex_normals.push(fn_u);
            }
            if skin_aligned {
                out.skin_vertices.push(mesh.skin_vertices[f.verts[i]].clone());
            }
            inner_ids.push(cid);
        }
        for i in 0..m {
            let j = (i + 1) % m;
            let a = f.verts[i];
            let b = f.verts[j];
            directed.insert((a, b));
            directed_mat.push((a, b, f.mat_id));
            let va_n = v_neg[&a];
            let vb_n = v_neg[&b];
            let va_p = v_pos[&a];
            let vb_p = v_pos[&b];
            let ia = inner_ids[i];
            let ib = inner_ids[j];
            push_shell_face(&mut out, smallvec::smallvec![va_p, vb_p, ib, ia], f.mat_id);
            push_shell_face(&mut out, smallvec::smallvec![ia, ib, vb_n, va_n], f.mat_id);
        }
    }
    // Cap open boundary half-edges so open surfaces stay closed & 2-manifold.
    for (a, b, mat) in directed_mat {
        if !directed.contains(&(b, a)) {
            let va_n = v_neg[&a];
            let vb_n = v_neg[&b];
            let va_p = v_pos[&a];
            let vb_p = v_pos[&b];
            push_shell_face(&mut out, smallvec::smallvec![vb_p, va_p, va_n, vb_n], mat);
        }
    }
    out.ensure_outward_winding();
    Ok(out)
}

/// Walks the edge loop containing `start_edge` (shared utility core for
/// loop-based operators; Blender BMesh `utils` loop extraction equivalent).
pub fn edge_loop_from_edge(mesh: &PolyMesh, start_edge: (usize, usize)) -> Vec<usize> {
    let adjacency = op_adjacency(mesh);
    // Boundary-aware walk: prefer neighbors that keep a single-face boundary
    // chain when available, else any unvisited neighbor (deterministic order).
    let mut edge_faces: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_faces.entry(key).or_insert(0) += 1;
        }
    }
    let key = if start_edge.0 < start_edge.1 {
        start_edge
    } else {
        (start_edge.1, start_edge.0)
    };
    if !edge_faces.contains_key(&key) {
        return Vec::new();
    }
    let mut loop_verts: Vec<usize> = vec![key.0, key.1];
    // Extend forward from key.1.
    let mut current = key.1;
    loop {
        let next = adjacency[current]
            .iter()
            .copied()
            .filter(|&n| !loop_verts.contains(&n))
            .find(|&n| {
                let k = if current < n {
                    (current, n)
                } else {
                    (n, current)
                };
                edge_faces.get(&k).copied().unwrap_or(0) == 1
            })
            .or_else(|| {
                adjacency[current]
                    .iter()
                    .copied()
                    .find(|&n| !loop_verts.contains(&n))
            });
        match next {
            Some(n) if !(loop_verts.len() > 2 && n == loop_verts[0]) => {
                loop_verts.push(n);
                current = n;
            }
            _ => break,
        }
        if loop_verts.len() > mesh.verts.len() + 2 {
            break;
        }
    }
    loop_verts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_tri_quad(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> PolyMesh {
        let mut mesh = PolyMesh::new();
        let va = mesh.add_vert(a);
        let vb = mesh.add_vert(b);
        let vc = mesh.add_vert(c);
        let vd = mesh.add_vert(d);
        mesh.faces.push(Face::new(smallvec::smallvec![va, vb, vc], 1, 1));
        mesh.faces.push(Face::new(smallvec::smallvec![va, vc, vd], 1, 1));
        mesh
    }

    #[test]
    fn wireframe_offset_shifts_along_vertex_normal() {
        // Blender parity (`bmesh_wireframe.cc`): offset shifts vertex shells along
        // vertex normal (for an XY quad, offset=1 shifts z into [0.0, 0.2]).
        let mut mesh = PolyMesh::new();
        for &(x, y) in &[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            mesh.add_vert(Vec3::new(x, y, 0.0));
        }
        mesh.faces.push(Face::new(smallvec::smallvec![0, 1, 2, 3], 1, 1));
        let out = wireframe_faces(&mesh, &FaceSelector::All, 0.2, 1.0, 1).unwrap();
        let min_z = out.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
        let max_z = out.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        assert!((min_z - 0.0).abs() < 1e-6 && (max_z - 0.2).abs() < 1e-6);
    }

    fn has_diagonal(mesh: &PolyMesh, x: usize, y: usize) -> bool {
        mesh.faces
            .iter()
            .any(|f| f.verts.contains(&x) && f.verts.contains(&y))
    }

    #[test]
    fn beautify_angle_cost_signs_match_blender_kernel() {
        // Cycle order [opp1, e0, opp2, e1] = [B, A, D, C] for diagonal A-C fixtures.
        // Fixture B (Blender flips, Delaunay does not): cost < 0.
        let b = Vec3::new(0.0, 1.0, 3.0);
        let a = Vec3::new(-1.0, 0.0, 0.0);
        let d = Vec3::new(0.0, -1.0, 1.0);
        let c = Vec3::new(1.0, 0.0, 0.0);
        assert!(beautify_angle_cost(b, a, d, c).unwrap() < 0.0);
        // Fixture A (Delaunay would flip, Blender angle cost does not): cost > 0.
        let b2 = Vec3::new(0.0, 1.0, 1.5);
        let d2 = Vec3::new(0.0, -1.0, 0.1);
        assert!(beautify_angle_cost(b2, a, d2, c).unwrap() > 0.0);
        // Planar square: both diagonals equivalent, cost == 0.
        let p1 = Vec3::new(0.0, 1.0, 0.0);
        let p2 = Vec3::new(0.0, 0.0, 0.0);
        let p3 = Vec3::new(1.0, 1.0, 0.0);
        let p4 = Vec3::new(1.0, 0.0, 0.0);
        assert!(beautify_angle_cost(p1, p2, p3, p4).unwrap().abs() < 1e-12);
        // Degenerate replacement triangle -> None (never flip).
        assert!(beautify_angle_cost(Vec3::ZERO, Vec3::ZERO, Vec3::X, Vec3::Y).is_none());
    }

    #[test]
    fn beautify_area_cost_matches_blender_kernel() {
        // Kernel parity K1 area method (polyfill_2d_beautify.cc):
        // planar CCW square — both diagonals equivalent, cost == 0.
        let p1 = Vec3::new(0.0, 0.0, 0.0);
        let p2 = Vec3::new(1.0, 0.0, 0.0);
        let p3 = Vec3::new(1.0, 1.0, 0.0);
        let p4 = Vec3::new(0.0, 1.0, 0.0);
        assert!(beautify_area_cost(p1, p2, p3, p4).unwrap().abs() < 1e-12);
        // Convex kite (cycle p1=b, p2=a, p3=d, p4=c): fac24 - fac13 =
        // -0.14719302904170029 (computed independently from Blender's
        // formula, no guard triggered) -> flip improves.
        let b = Vec3::new(1.0, -0.2, 0.0);
        let a = Vec3::new(0.0, 0.0, 0.0);
        let d = Vec3::new(1.0, 1.0, 0.0);
        let c = Vec3::new(2.0, 0.0, 0.0);
        let cost = beautify_area_cost(b, a, d, c).unwrap();
        assert!((cost - (-0.147_193_029_041_700_29)).abs() < 1e-9, "area cost oracle: {cost}");
        // Degenerate replacement triangle -> None (never flip).
        assert!(beautify_area_cost(Vec3::ZERO, Vec3::ZERO, Vec3::X, Vec3::Y).is_none());
    }

    #[test]
    fn beautify_faces_area_method_flips_thin_quad() {
        let mesh = two_tri_quad(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, -0.2, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
        );
        assert!(has_diagonal(&mesh, 0, 2));
        let out = beautify_faces_with_method(&mesh, &FaceSelector::All, BeautifyMethod::Area, 1).unwrap();
        assert!(has_diagonal(&out, 1, 3), "area method must flip to the short B-D diagonal");
        assert!(!has_diagonal(&out, 0, 2));
        assert_eq!(out.faces.len(), 2);
    }

    #[test]
    fn beautify_faces_matches_blender_angle_method_on_skew_quads() {
        // Diagonal A-C is the ridge; Blender angle cost improves by flipping to B-D,
        // while the opposite-angle (Delaunay) sum stays below 180 degrees.
        let mesh = two_tri_quad(
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 1.0),
        );
        let out = beautify_faces(&mesh, &FaceSelector::All, 1).unwrap();
        assert!(has_diagonal(&out, 1, 3), "expected flip to B-D diagonal");
        assert!(!has_diagonal(&out, 0, 2));

        // Opposite-angle sum > 180 degrees (Delaunay would flip) but Blender
        // angle cost > 0 (no flip): the A-C diagonal must be retained.
        let mesh = two_tri_quad(
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 1.5),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 0.1),
        );
        let out = beautify_faces(&mesh, &FaceSelector::All, 1).unwrap();
        assert!(has_diagonal(&out, 0, 2), "expected A-C diagonal retained");
        assert!(!has_diagonal(&out, 1, 3));
    }

    #[test]
    fn subdivide_edgering_splits_quad_ring_into_quad_strips() {
        let box_mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let vertical_sel = EdgeSelector::Vertical;
        let out = subdivide_edgering(&box_mesh, &vertical_sel, 3, 7).unwrap();
        // 4 side quads * 3 cuts + 2 caps = 14 faces, all strictly 4-sided quads (0 n-gons).
        assert_eq!(out.faces.len(), 14);
        assert!(out.faces.iter().all(|f| f.verts.len() == 4));
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        // Verify intermediate Z rings exist at -1/3 and +1/3.
        assert!(out.verts.iter().any(|v| (v.z - (-1.0 / 3.0)).abs() < 1e-9));
        assert!(out.verts.iter().any(|v| (v.z - (1.0 / 3.0)).abs() < 1e-9));
    }

    #[test]
    fn subdivide_edgering_interpolates_corner_data_at_midpoints() {
        // Audit A14 residual: inserted midpoints used to fall back to
        // UV (0,0) via op_make_face, colors were cleared, named
        // uv_layers went stale, and aligned vertex layers
        // (vertex_normals/skin_vertices) were not extended.
        let mut mesh = PolyMesh::new();
        for &(x, y) in &[(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)] {
            mesh.add_vert(Vec3::new(x, y, 0.0));
        }
        let mut face = Face::new(smallvec::smallvec![0, 1, 2, 3], 1, 1);
        face.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        face.colors = vec![
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
        ];
        face.corner_normals = vec![Vec3::X, Vec3::Y, Vec3::Z, -Vec3::X];
        mesh.faces.push(face);
        mesh.vertex_normals = vec![Vec3::X, Vec3::Y, Vec3::Z, -Vec3::X];
        mesh.skin_vertices = (0..4)
            .map(|i| crate::core::mesh::SkinVertex {
                radius: [0.2 + 0.2 * i as f32, 0.2 + 0.2 * i as f32],
                root: false,
            })
            .collect();
        mesh.uv_layers.insert(
            "UVMap2".to_string(),
            vec![vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]]],
        );
        mesh.edge_creases.insert((0, 1), 0.5);

        let out = subdivide_edgering(&mesh, &EdgeSelector::All, 2, 7).unwrap();
        assert_eq!(out.faces.len(), 1);
        let f = &out.faces[0];
        assert_eq!(f.verts.len(), 8, "one midpoint per edge");
        let mid = out
            .verts
            .iter()
            .position(|v| v.x == 1.0 && v.y == 0.0 && v.z == 0.0)
            .expect("midpoint of edge (0,1) exists");
        let ci = f.verts.iter().position(|&v| v == mid).unwrap();
        let approx = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert_eq!(f.uvs.len(), 8, "corner UVs must splice, not drop: {:?}", f.uvs);
        assert!(approx(f.uvs[ci][0], 0.5) && approx(f.uvs[ci][1], 0.0), "midpoint UV lerped: {:?}", f.uvs[ci]);
        assert_eq!(f.colors.len(), 8, "corner colors must splice, not clear");
        assert!(approx(f.colors[ci][0], 0.5) && approx(f.colors[ci][1], 0.5), "midpoint color lerped: {:?}", f.colors[ci]);
        assert_eq!(f.corner_normals.len(), 8, "corner normals must splice");
        let cn = f.corner_normals[ci];
        assert!((cn.x - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6 && (cn.y - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6 && cn.z.abs() < 1e-6, "midpoint corner normal normalized lerp: {cn:?}");
        // Named layers rebuilt aligned with the new face count/arity.
        let layer = &out.uv_layers["UVMap2"];
        assert_eq!(layer.len(), out.faces.len());
        assert_eq!(layer[0].len(), 8);
        assert!(approx(layer[0][ci][0], 1.0) && approx(layer[0][ci][1], 0.0), "layer midpoint lerped: {:?}", layer[0][ci]);
        // Per-vertex layers extended for the inserted midpoints.
        assert_eq!(out.vertex_normals.len(), out.verts.len());
        let vn = out.vertex_normals[mid];
        assert!((vn.x - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6 && (vn.y - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6, "midpoint vertex normal: {vn:?}");
        assert_eq!(out.skin_vertices.len(), out.verts.len());
        assert!(approx(out.skin_vertices[mid].radius[0], 0.3), "midpoint skin radius averaged: {:?}", out.skin_vertices[mid].radius);
        // Crease on a subdivided edge moves to the sub-edges.
        assert_eq!(out.edge_creases.get(&(0, mid)), Some(&0.5));
        assert_eq!(out.edge_creases.get(&(1, mid)), Some(&0.5));
        assert!(!out.edge_creases.contains_key(&(0, 1)));
        // cuts validation is explicit, not a silent clamp.
        assert!(subdivide_edgering(&mesh, &EdgeSelector::All, 0, 1).is_err());
        assert!(subdivide_edgering(&mesh, &EdgeSelector::All, 65, 1).is_err());
        assert_eq!(subdivide_edgering(&mesh, &EdgeSelector::All, 1, 1).unwrap().faces.len(), 1);
    }

    #[test]
    fn subdivide_edgering_grid_path_interpolates_strip_uvs() {
        // Audit A14 residual, quad-pair grid path: strip corners at
        // inserted ring midpoints must carry lerped UV/color, never
        // the (0,0) fallback or cleared colors.
        let mut mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        for f in &mut mesh.faces {
            f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            f.colors = vec![
                [1.0, 0.0, 0.0, 1.0],
                [0.0, 1.0, 0.0, 1.0],
                [0.0, 0.0, 1.0, 1.0],
                [1.0, 1.0, 0.0, 1.0],
            ];
        }
        let nv0 = mesh.verts.len();
        let out = subdivide_edgering(&mesh, &EdgeSelector::Vertical, 3, 7).unwrap();
        assert_eq!(out.faces.len(), 14);
        for f in &out.faces {
            assert_eq!(f.uvs.len(), f.verts.len(), "strip UVs spliced");
            assert_eq!(f.colors.len(), f.verts.len(), "strip colors spliced");
            for (ci, &vi) in f.verts.iter().enumerate() {
                if vi >= nv0 {
                    assert_ne!(f.uvs[ci], [0.0, 0.0], "midpoint UV fell back to (0,0)");
                    let y = f.uvs[ci][1];
                    assert!((y - 1.0 / 3.0).abs() < 1e-6 || (y - 2.0 / 3.0).abs() < 1e-6, "ring midpoint uv.y in thirds: {y}");
                }
            }
        }
    }
}
