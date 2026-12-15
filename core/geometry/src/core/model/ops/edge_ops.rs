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
    // Per-vertex layers follow the split copies (source vert rows).
    if mesh.vertex_normals.len() == mesh.verts.len() {
        out.vertex_normals = source_of_new
            .iter()
            .map(|&old| mesh.vertex_normals[old])
            .collect();
    } else {
        out.vertex_normals.clear();
    }
    if mesh.skin_vertices.len() == mesh.verts.len() {
        out.skin_vertices = source_of_new
            .iter()
            .map(|&old| mesh.skin_vertices[old].clone())
            .collect();
    } else {
        out.skin_vertices.clear();
    }
    if !mesh.edge_creases.is_empty() {
        let mut copies: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
        for (new_i, &old) in source_of_new.iter().enumerate() {
            copies[old].push(new_i);
        }
        let mut new_creases: BTreeMap<(usize, usize), f32> = BTreeMap::new();
        for (&(a, b), &w) in &mesh.edge_creases {
            if a >= copies.len() || b >= copies.len() {
                continue;
            }
            for &ca in &copies[a] {
                for &cb in &copies[b] {
                    if ca == cb {
                        continue;
                    }
                    let key = if ca <= cb { (ca, cb) } else { (cb, ca) };
                    let e = new_creases.entry(key).or_insert(w);
                    if w > *e {
                        *e = w;
                    }
                }
            }
        }
        out.edge_creases = new_creases;
    }
    out
}
/// Subdivides selected edges into `cuts` segments (Blender BMesh
/// `subdivide_edgering`): intermediate points are inserted into incident
/// faces in edge order.
pub fn subdivide_edgering(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    cuts: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let cuts = cuts.clamp(1, 64);
    let selected: BTreeSet<(usize, usize)> = sel.select(mesh).into_iter().collect();
    if cuts <= 1 || selected.is_empty() {
        return Ok(mesh.clone());
    }
    let mut out = mesh.clone();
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
        }
        chain.insert((a, b), mids);
    }
    let mut new_faces: Vec<Face> = Vec::new();
    for face in &mesh.faces {
        let uv_map = op_uv_map(face);
        let m = face.verts.len();
        if m == 4 {
            // Check opposite pairs: edges (0, 2) or (1, 3) split while the other pair is untouched.
            let ekeys: Vec<(usize, usize)> = (0..4)
                .map(|i| edge_key(face.verts[i], face.verts[(i + 1) % 4]))
                .collect();
            let has: Vec<Option<&Vec<usize>>> = ekeys.iter().map(|k| chain.get(k)).collect();
            let oriented_chain = |i: usize| -> Vec<usize> {
                let a = face.verts[i];
                let b = face.verts[(i + 1) % 4];
                let key = ekeys[i];
                let mut pts = Vec::with_capacity(cuts + 1);
                pts.push(a);
                if let Some(mids) = chain.get(&key) {
                    if a == key.0 {
                        pts.extend(mids.iter().copied());
                    } else {
                        pts.extend(mids.iter().rev().copied());
                    }
                }
                pts.push(b);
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
                let a_pts = oriented_chain(e_a);
                let mut b_pts = oriented_chain(e_b);
                b_pts.reverse();
                if a_pts.len() == cuts + 1 && b_pts.len() == cuts + 1 {
                    for j in 0..cuts {
                        let quad = vec![a_pts[j], a_pts[j + 1], b_pts[j + 1], b_pts[j]];
                        if let Some(clean) = op_clean_loop(quad) {
                            new_faces.push(op_make_face(face, clean, op_id, &uv_map));
                        }
                    }
                    continue;
                }
            }
        }
        let mut loop_verts: Vec<usize> = Vec::new();
        let mut changed = false;
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            loop_verts.push(a);
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(mids) = chain.get(&key) {
                changed = true;
                if a == key.0 {
                    loop_verts.extend(mids.iter().copied());
                } else {
                    loop_verts.extend(mids.iter().rev().copied());
                }
            }
        }
        if changed {
            if let Some(clean) = op_clean_loop(loop_verts) {
                new_faces.push(op_make_face(face, clean, op_id, &uv_map));
            }
        } else {
            new_faces.push(face.clone());
        }
    }
    out.faces = new_faces;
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
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut edge_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &fi in &selected {
        let face = &mesh.faces[fi];
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b {
                edge_set.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
    // First selected face per undirected edge (offset direction + material).
    let mut edge_face: std::collections::HashMap<(usize, usize), (usize, bool)> =
        std::collections::HashMap::new();
    for &fi in &selected {
        let face = &mesh.faces[fi];
        let m = face.verts.len();
        for i in 0..m {
            let (x, y) = (face.verts[i], face.verts[(i + 1) % m]);
            let key = if x < y { (x, y) } else { (y, x) };
            edge_face.entry(key).or_insert((fi, x == key.0));
        }
    }
    let off_dir_of = |edge: (usize, usize)| -> Vec3 {
        let pa = mesh.verts[edge.0];
        let pb = mesh.verts[edge.1];
        let dir = pb - pa;
        let len = dir.len();
        if len <= 1e-12 {
            return Vec3::ZERO;
        }
        let diru = dir * (1.0 / len);
        match edge_face.get(&edge) {
            Some(&(fi, forward)) => {
                let fdir = if forward { diru } else { -diru };
                let n = fdir.cross(mesh.face_normal(fi));
                if n.len_sq() > 1e-24 { n.normalized() } else { Vec3::ZERO }
            }
            None => Vec3::ZERO,
        }
    };
    let mut vert_edges: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for &e in &edge_set {
        vert_edges.entry(e.0).or_default().push(e);
        vert_edges.entry(e.1).or_default().push(e);
    }
    let h = thickness * 0.5;
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    for name in mesh.uv_layers.keys() {
        out.uv_layers.insert(name.clone(), Vec::new());
    }
    out.active_uv_layer = mesh.active_uv_layer.clone();
    let vn_aligned = mesh.vertex_normals.len() == mesh.verts.len();
    let skin_aligned = mesh.skin_vertices.len() == mesh.verts.len();
    // Junction centers (one per mesh vert incident to selected edges).
    let mut junction_center_id: BTreeMap<usize, usize> = BTreeMap::new();
    for (&v, edges) in &vert_edges {
        let mut off_sum = Vec3::ZERO;
        for &e in edges {
            off_sum += off_dir_of(e);
        }
        let center = if off_sum.len_sq() > 1e-24 {
            mesh.verts[v] + off_sum.normalized() * (offset * thickness * 0.5)
        } else {
            mesh.verts[v]
        };
        let cid = out.verts.len();
        out.verts.push(center);
        junction_center_id.insert(v, cid);
        if vn_aligned {
            let mut nsum = Vec3::ZERO;
            for (fi, f) in mesh.faces.iter().enumerate() {
                if selected.contains(&fi) && f.verts.contains(&v) {
                    nsum += mesh.face_normal(fi);
                }
            }
            out.vertex_normals.push(if nsum.len_sq() > 1e-24 {
                nsum.normalized()
            } else {
                Vec3::Z
            });
        }
        if skin_aligned {
            out.skin_vertices.push(mesh.skin_vertices[v].clone());
        }
    }
    // Per-edge cross-sections (4 corners CCW around the edge direction).
    // Keyed by (edge, end-is-b).
    let mut cross: BTreeMap<(usize, usize, bool), [usize; 4]> = BTreeMap::new();
    for &(a, b) in &edge_set {
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        let dir = pb - pa;
        let len = dir.len();
        if len <= 1e-12 {
            continue;
        }
        let diru = dir * (1.0 / len);
        let reference = if diru.z.abs() > 0.9 { Vec3::X } else { Vec3::Z };
        let u_axis = diru.cross(reference).normalized();
        let w_axis = diru.cross(u_axis);
        let off = off_dir_of((a, b)) * (offset * thickness * 0.5);
        for (is_b, base) in [(false, pa), (true, pb)] {
            let center = base + off;
            let mut ids = [0usize; 4];
            for (k, &(su, sw)) in [(1.0f64, 1.0f64), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
                .iter()
                .enumerate()
            {
                let corner = center + u_axis * (su * h) + w_axis * (sw * h);
                ids[k] = out.verts.len();
                out.verts.push(corner);
                if vn_aligned {
                    out.vertex_normals.push((corner - center).normalized());
                }
                if skin_aligned {
                    let src_v = if is_b { b } else { a };
                    out.skin_vertices.push(mesh.skin_vertices[src_v].clone());
                }
            }
            cross.insert((a, b, is_b), ids);
        }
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
        fi
    };
    // Tube strips along each selected edge (corner correspondence by
    // construction order in the shared edge frame).
    for &(a, b) in &edge_set {
        let (Some(ca), Some(cb)) = (cross.get(&(a, b, false)), cross.get(&(a, b, true))) else {
            continue;
        };
        let mat = edge_face
            .get(&(a, b))
            .map(|&(fi, _)| mesh.faces[fi].mat_id)
            .unwrap_or(0);
        for i in 0..4 {
            let j = (i + 1) % 4;
            push_shell_face(&mut out, smallvec::smallvec![ca[i], ca[j], cb[j], cb[i]], mat);
        }
    }
    // Junction fans: center fanned to every incident cross-section ring
    // (winding flipped at the a-end so fan normals point outward).
    for (&v, edges) in &vert_edges {
        let center_id = junction_center_id[&v];
        let mat = edges
            .first()
            .and_then(|e| edge_face.get(e))
            .map(|&(fi, _)| mesh.faces[fi].mat_id)
            .unwrap_or(0);
        for &e in edges {
            for is_b in [false, true] {
                let Some(ring) = cross.get(&(e.0, e.1, is_b)).copied() else {
                    continue;
                };
                let at_this_end = (is_b && e.1 == v) || (!is_b && e.0 == v);
                if !at_this_end {
                    continue;
                }
                for k in 0..4 {
                    let j = (k + 1) % 4;
                    let verts = if is_b {
                        smallvec::smallvec![center_id, ring[k], ring[j]]
                    } else {
                        smallvec::smallvec![center_id, ring[j], ring[k]]
                    };
                    push_shell_face(&mut out, verts, mat);
                }
            }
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
    fn wireframe_offset_shifts_along_face_perpendicular() {
        // Audit AC-N4 regression: offset must shift beams in the face
        // plane (outward for +1), not along world +Z.
        let mut mesh = PolyMesh::new();
        for &(x, y) in &[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            mesh.add_vert(Vec3::new(x, y, 0.0));
        }
        mesh.faces.push(Face::new(smallvec::smallvec![0, 1, 2, 3], 1, 1));
        let out = wireframe_faces(&mesh, &FaceSelector::All, 0.2, 1.0, 1).unwrap();
        let max_y = out.verts.iter().map(|v| v.y).fold(f64::NEG_INFINITY, f64::max);
        assert!(max_y > 1.15, "AC-N4: offset beam must shift outward in-plane, max_y={max_y}");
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
}
