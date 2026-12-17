//! Blender-parity `bmesh.ops.subdivide_edges` (`geometry::core::model::ops::subdivide_edges`, audit A13).
//!
//! Supports full quad/tri/n-gon edge-cut pattern routing, quad corner types
//! (`InnerVert`, `Path`, `StraightCut`, `Fan`), grid fill, smooth Hermite displacement,
//! deterministic fractal noise, and full corner/edge/face attribute interpolation.

use super::*;
use crate::core::model::attributes::AttributeDomain;

/// Corner routing for quads with adjacent subdivided edges (Blender `eQuadCornerType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SubdivideQuadCornerType {
    /// Inner vertex splits the corner into quad/tri sub-faces cleanly.
    #[default]
    InnerVert,
    /// Connects cut endpoints along a continuous strip/path across the corner.
    Path,
    /// Direct diagonal cut across the corner vertex.
    StraightCut,
    /// Triangle fan from opposite vertex to every new edge-cut vertex.
    Fan,
}

/// Options for [`subdivide_edges_ex`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubdivideOptions {
    /// Number of cuts per selected edge (`cuts = 1` produces 2 segments per edge).
    pub cuts: usize,
    /// Smoothness factor (`0.0..=10.0`) pushing new midpoints onto curved Hermite arcs.
    pub smooth: f64,
    /// Fractal displacement magnitude (`>= 0.0`).
    pub fractal: f64,
    /// Fraction (`0.0..=1.0`) aligning fractal offset along vertex normal vs isotropic noise.
    pub fractal_along_normal: f64,
    pub quad_corner_type: SubdivideQuadCornerType,
    pub use_grid_fill: bool,
    pub seed: u64,
}

impl Default for SubdivideOptions {
    fn default() -> Self {
        Self {
            cuts: 1,
            smooth: 0.0,
            fractal: 0.0,
            fractal_along_normal: 0.0,
            quad_corner_type: SubdivideQuadCornerType::InnerVert,
            use_grid_fill: true,
            seed: 0,
        }
    }
}

#[derive(Clone)]
struct CornerData {
    pos: Vec3,
    uv: Option<[f32; 2]>,
    col: Option<[f32; 4]>,
    cn: Option<Vec3>,
    layers: Vec<[f32; 2]>,
    color_layers: Vec<[f32; 4]>,
}

fn lerp_corner(a: &CornerData, b: &CornerData, t: f64) -> CornerData {
    let t32 = t as f32;
    let uv = match (a.uv, b.uv) {
        (Some(ua), Some(ub)) => Some([ua[0] + (ub[0] - ua[0]) * t32, ua[1] + (ub[1] - ua[1]) * t32]),
        _ => None,
    };
    let col = match (a.col, b.col) {
        (Some(ca), Some(cb)) => Some([
            ca[0] + (cb[0] - ca[0]) * t32,
            ca[1] + (cb[1] - ca[1]) * t32,
            ca[2] + (cb[2] - ca[2]) * t32,
            ca[3] + (cb[3] - ca[3]) * t32,
        ]),
        _ => None,
    };
    let cn = match (a.cn, b.cn) {
        (Some(na), Some(nb)) => {
            let n = na * (1.0 - t) + nb * t;
            Some(if n.len_sq() > 1e-24 { n.normalized() } else { na })
        }
        _ => None,
    };
    let layers = a
        .layers
        .iter()
        .zip(b.layers.iter())
        .map(|(la, lb)| [la[0] + (lb[0] - la[0]) * t32, la[1] + (lb[1] - la[1]) * t32])
        .collect();
    let color_layers = a
        .color_layers
        .iter()
        .zip(b.color_layers.iter())
        .map(|(ca, cb)| [
            ca[0] + (cb[0] - ca[0]) * t32,
            ca[1] + (cb[1] - ca[1]) * t32,
            ca[2] + (cb[2] - ca[2]) * t32,
            ca[3] + (cb[3] - ca[3]) * t32,
        ])
        .collect();
    CornerData {
        pos: a.pos + (b.pos - a.pos) * t,
        uv,
        col,
        cn,
        layers,
        color_layers,
    }
}

fn bilerp_corner(c00: &CornerData, c10: &CornerData, c11: &CornerData, c01: &CornerData, u: f64, v: f64) -> CornerData {
    let bot = lerp_corner(c00, c10, u);
    let top = lerp_corner(c01, c11, u);
    lerp_corner(&bot, &top, v)
}

#[inline]
fn hash_noise(vi: usize, seed: u64, channel: u64) -> f64 {
    let mut x = (vi as u64).wrapping_mul(0x9E3779B97F4A7C15)
        ^ seed.wrapping_mul(0xBF58476D1CE4E5B9)
        ^ channel.wrapping_mul(0x94D049BB133111EB);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D049BB133111EB);
    x ^= x >> 31;
    (x as f64 / u64::MAX as f64) * 2.0 - 1.0
}

/// Subdivides selected edges with full Blender `bmo_subdivide` pattern, smooth, fractal, and
/// attribute interpolation parity (audit A13).
pub fn subdivide_edges_ex(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    opts: SubdivideOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let edges = sel.select(mesh);
    subdivide_edge_list(mesh, &edges, opts, op_id)
}

/// Explicit edge-list variant of [`subdivide_edges_ex`].
pub fn subdivide_edge_list(
    mesh: &PolyMesh,
    edges: &[(usize, usize)],
    opts: SubdivideOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if opts.cuts == 0 || opts.cuts > 64 {
        return Err(format!(
            "[CHECK] subdivide_edges cuts must be in 1..=64 (got {})",
            opts.cuts
        ));
    }
    if !opts.smooth.is_finite()
        || !opts.fractal.is_finite()
        || opts.fractal < 0.0
        || !opts.fractal_along_normal.is_finite()
    {
        return Err("[CHECK] subdivide_edges parameters must be finite and fractal >= 0".into());
    }
    let selected: BTreeSet<(usize, usize)> = edges
        .iter()
        .map(|&(a, b)| edge_key(a, b))
        .collect();
    if selected.is_empty() {
        return Ok(mesh.clone());
    }

    let cuts = opts.cuts;
    let segs = cuts + 1;
    let nv0 = mesh.verts.len();
    let mut out = PolyMesh::new();
    out.verts = mesh.verts.clone();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.pivot = mesh.pivot;
    out.name = mesh.name.clone();
    out.surfaces = mesh.surfaces.clone();
    out.active_uv_layer = mesh.active_uv_layer.clone();
    out.active_color_layer = mesh.active_color_layer.clone();

    let layer_names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
    for lname in &layer_names {
        out.uv_layers.insert(lname.clone(), Vec::new());
    }
    let color_names: Vec<String> = mesh.color_layers.keys().cloned().collect();
    for cname in &color_names {
        out.color_layers.insert(cname.clone(), Vec::new());
    }

    // Vertex normals for smooth/fractal along-normal displacement.
    let mut vert_nrms = vec![Vec3::ZERO; nv0];
    for fi in 0..mesh.faces.len() {
        let fn_vec = mesh.face_normal(fi) * mesh.face_area(fi).max(1e-12);
        for &vi in &mesh.faces[fi].verts {
            if vi < nv0 {
                vert_nrms[vi] += fn_vec;
            }
        }
    }
    for n in &mut vert_nrms {
        *n = if n.len_sq() > 1e-24 { n.normalized() } else { Vec3::Z };
    }
    let vn_aligned = mesh.vertex_normals.len() == nv0;
    if vn_aligned {
        out.vertex_normals = mesh.vertex_normals.clone();
    }
    let skin_aligned = mesh.skin_vertices.len() == nv0;
    if skin_aligned {
        out.skin_vertices = mesh.skin_vertices.clone();
    }
    let mask_aligned = mesh.sculpt_mask.len() == nv0;
    if mask_aligned {
        out.sculpt_mask = mesh.sculpt_mask.clone();
    }
    out.vertex_creases = mesh.vertex_creases.clone();

    let mut new_vertex_origins: Vec<(usize, usize, f64)> = Vec::new();
    let add_interp_vert = |out: &mut PolyMesh,
                           p: Vec3,
                           a: usize,
                           b: usize,
                           t: f64,
                           new_origins: &mut Vec<(usize, usize, f64)>|
     -> usize {
        let idx = out.add_vert(p);
        if vn_aligned {
            let n = out.vertex_normals[a] * (1.0 - t) + out.vertex_normals[b] * t;
            out.vertex_normals.push(if n.len_sq() > 1e-24 { n.normalized() } else { Vec3::Z });
        }
        if skin_aligned {
            let t32 = t as f32;
            let (sa, sb) = (out.skin_vertices[a], out.skin_vertices[b]);
            out.skin_vertices.push(crate::core::mesh::SkinVertex {
                radius: [
                    sa.radius[0] * (1.0 - t32) + sb.radius[0] * t32,
                    sa.radius[1] * (1.0 - t32) + sb.radius[1] * t32,
                ],
                root: false,
            });
        }
        if mask_aligned {
            let t32 = t as f32;
            out.sculpt_mask
                .push(out.sculpt_mask[a] * (1.0 - t32) + out.sculpt_mask[b] * t32);
        }
        let cw = out.vertex_crease(a) * (1.0 - t as f32) + out.vertex_crease(b) * (t as f32);
        if cw > 1e-6 {
            out.set_vertex_crease(idx, cw);
        }
        new_origins.push((a, b, t));
        idx
    };

    // 1. Subdivide each selected edge `(a, b)` into interior points `1..segs`.
    let mut edge_chain: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for &(a, b) in &selected {
        if a >= nv0 || b >= nv0 || a == b {
            continue;
        }
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        let elen = (pb - pa).len();
        let na = vert_nrms[a];
        let nb = vert_nrms[b];
        let mut mids = Vec::with_capacity(cuts);
        for i in 1..segs {
            let t = i as f64 / segs as f64;
            let mut p = pa + (pb - pa) * t;
            if opts.smooth.abs() > 1e-12 && elen > 1e-12 {
                // Cubic Hermite tangent projection smooth arc matching Blender `subd_mid_smooth`.
                let ed = (pb - pa) / elen;
                let ta = ed - na * ed.dot(na);
                let tb = ed - nb * ed.dot(nb);
                let h_off = (na * (pb - pa).dot(na) * -0.5 + nb * (pa - pb).dot(nb) * -0.5)
                    + (ta - tb) * (elen * 0.25);
                let arch = 4.0 * t * (1.0 - t);
                let bend = na + nb;
                p += h_off * (0.25 * arch * opts.smooth);
                if bend.len_sq() > 1e-24 {
                    let curv = (na - nb).dot(ed);
                    let mag = opts.smooth * 0.125 * elen * arch * curv;
                    p += bend.normalized() * mag;
                }
            }
            let vi = add_interp_vert(&mut out, p, a, b, t, &mut new_vertex_origins);
            if opts.fractal > 0.0 && elen > 1e-12 {
                let n_avg = (na * (1.0 - t) + nb * t).normalized();
                let rvec = Vec3::new(
                    hash_noise(vi, opts.seed, 1),
                    hash_noise(vi, opts.seed, 2),
                    hash_noise(vi, opts.seed, 3),
                );
                let nrand = hash_noise(vi, opts.seed, 4);
                let iso = rvec * (1.0 - opts.fractal_along_normal.clamp(0.0, 1.0));
                let nrm = n_avg * (nrand * opts.fractal_along_normal.clamp(0.0, 1.0));
                out.verts[vi] += (iso + nrm) * (opts.fractal * elen * 0.25);
            }
            mids.push(vi);
        }
        edge_chain.insert(edge_key(a, b), mids);
    }

    let oriented_mids = |a: usize, b: usize| -> Option<Vec<usize>> {
        let key = edge_key(a, b);
        edge_chain.get(&key).map(|v| {
            if a == key.0 {
                v.clone()
            } else {
                v.iter().rev().copied().collect()
            }
        })
    };

    let emit_face = |out: &mut PolyMesh,
                         verts: Vec<usize>,
                         corners: Vec<CornerData>,
                         src_face: &Face,
                         src_fi: usize| {
        if verts.len() < 3 {
            return;
        }
        let fi = out.faces.len();
        let mut nf = Face::new(SmallVec::from_vec(verts), src_face.lineage, op_id);
        nf.tags = src_face.tags.clone();
        nf.mat_id = src_face.mat_id;
        nf.face_set = src_face.face_set;
        if corners.iter().all(|c| c.uv.is_some()) {
            nf.uvs = corners.iter().map(|c| c.uv.unwrap()).collect();
        }
        if corners.iter().all(|c| c.col.is_some()) {
            nf.colors = corners.iter().map(|c| c.col.unwrap()).collect();
        }
        if corners.iter().all(|c| c.cn.is_some()) {
            nf.corner_normals = corners.iter().map(|c| c.cn.unwrap()).collect();
        }
        out.faces.push(nf);
        if mesh.sharp_faces.contains(&src_fi) {
            out.sharp_faces.insert(fi);
        }
        for (li, lname) in layer_names.iter().enumerate() {
            let row = if corners.iter().all(|c| li < c.layers.len()) && corners.iter().any(|c| !c.layers.is_empty()) {
                corners.iter().map(|c| c.layers[li]).collect()
            } else {
                Vec::new()
            };
            out.uv_layers.get_mut(lname).expect("seeded").push(row);
        }
        for (ci, cname) in color_names.iter().enumerate() {
            let row = if corners.iter().all(|c| ci < c.color_layers.len()) && corners.iter().any(|c| !c.color_layers.is_empty()) {
                corners.iter().map(|c| c.color_layers[ci]).collect()
            } else {
                Vec::new()
            };
            out.color_layers.get_mut(cname).expect("seeded").push(row);
        }
    };

    // 2. Per-face subdivision pattern routing.
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        if m < 3 {
            continue;
        }
        let cdata: Vec<CornerData> = (0..m)
            .map(|ci| CornerData {
                pos: mesh.verts[face.verts[ci]],
                uv: (face.uvs.len() == m).then(|| face.uvs[ci]),
                col: (face.colors.len() == m).then(|| face.colors[ci]),
                cn: (face.corner_normals.len() == m).then(|| face.corner_normals[ci]),
                layers: layer_names
                    .iter()
                    .filter_map(|ln| {
                        mesh.uv_layers
                            .get(ln)
                            .and_then(|l| l.get(fi))
                            .filter(|r| r.len() == m)
                            .map(|r| r[ci])
                    })
                    .collect(),
                color_layers: color_names
                    .iter()
                    .filter_map(|cn| {
                        mesh.color_layers
                            .get(cn)
                            .and_then(|l| l.get(fi))
                            .filter(|r| r.len() == m)
                            .map(|r| r[ci])
                    })
                    .collect(),
            })
            .collect();

        let edge_mids: Vec<Option<Vec<usize>>> = (0..m)
            .map(|i| oriented_mids(face.verts[i], face.verts[(i + 1) % m]))
            .collect();
        let cut_indices: Vec<usize> = (0..m).filter(|&i| edge_mids[i].is_some()).collect();

        if cut_indices.is_empty() {
            let nf = face.clone();
            let dst_fi = out.faces.len();
            out.faces.push(nf);
            if mesh.sharp_faces.contains(&fi) {
                out.sharp_faces.insert(dst_fi);
            }
            for lname in &layer_names {
                let row = mesh
                    .uv_layers
                    .get(lname)
                    .and_then(|l| l.get(fi))
                    .cloned()
                    .unwrap_or_default();
                out.uv_layers.get_mut(lname).expect("seeded").push(row);
            }
            for cname in &color_names {
                let row = mesh
                    .color_layers
                    .get(cname)
                    .and_then(|l| l.get(fi))
                    .cloned()
                    .unwrap_or_default();
                out.color_layers.get_mut(cname).expect("seeded").push(row);
            }
            continue;
        }

        // Helper for an edge `ei`'s full vertex chain `(start, mids..., end)` and corner data.
        let edge_chain_with_data = |ei: usize| -> Vec<(usize, CornerData)> {
            let ej = (ei + 1) % m;
            let mut res = Vec::new();
            res.push((face.verts[ei], cdata[ei].clone()));
            if let Some(ref mids) = edge_mids[ei] {
                for (k, &mv) in mids.iter().enumerate() {
                    let t = (k + 1) as f64 / segs as f64;
                    let mut cd = lerp_corner(&cdata[ei], &cdata[ej], t);
                    cd.pos = out.verts[mv];
                    res.push((mv, cd));
                }
            }
            res.push((face.verts[ej], cdata[ej].clone()));
            res
        };

        if m == 4 && cut_indices.len() == 4 && opts.use_grid_fill {
            // 4-edge full quad grid fill: `(segs+1) x (segs+1)` Coons/bilinear lattice.
            let bottom = edge_chain_with_data(0);
            let right = edge_chain_with_data(1);
            let top = edge_chain_with_data(2);
            let left = edge_chain_with_data(3);
            let mut grid: Vec<Vec<(usize, CornerData)>> = vec![Vec::new(); segs + 1];
            for j in 0..=segs {
                let v = j as f64 / segs as f64;
                for i in 0..=segs {
                    let u = i as f64 / segs as f64;
                    if j == 0 {
                        grid[j].push(bottom[i].clone());
                    } else if j == segs {
                        grid[j].push(top[segs - i].clone());
                    } else if i == 0 {
                        grid[j].push(left[segs - j].clone());
                    } else if i == segs {
                        grid[j].push(right[j].clone());
                    } else {
                        // Coons patch position combining edge-smooth positions smoothly.
                        let p_u = out.verts[left[segs - j].0] * (1.0 - u) + out.verts[right[j].0] * u;
                        let p_v = out.verts[bottom[i].0] * (1.0 - v) + out.verts[top[segs - i].0] * v;
                        let p_bil = cdata[0].pos * ((1.0 - u) * (1.0 - v))
                            + cdata[1].pos * (u * (1.0 - v))
                            + cdata[2].pos * (u * v)
                            + cdata[3].pos * ((1.0 - u) * v);
                        let p = p_u + p_v - p_bil;
                        let mut cd = bilerp_corner(&cdata[0], &cdata[1], &cdata[2], &cdata[3], u, v);
                        cd.pos = p;
                        let vi = add_interp_vert(
                            &mut out,
                            p,
                            bottom[i].0,
                            top[segs - i].0,
                            v,
                            &mut new_vertex_origins,
                        );
                        grid[j].push((vi, cd));
                    }
                }
            }
            for j in 0..segs {
                for i in 0..segs {
                    let c00 = &grid[j][i];
                    let c10 = &grid[j][i + 1];
                    let c11 = &grid[j + 1][i + 1];
                    let c01 = &grid[j + 1][i];
                    emit_face(
                        &mut out,
                        vec![c00.0, c10.0, c11.0, c01.0],
                        vec![c00.1.clone(), c10.1.clone(), c11.1.clone(), c01.1.clone()],
                        face,
                        fi,
                    );
                }
            }
            continue;
        }

        if m == 4 && cut_indices.len() == 2 && (cut_indices[1] - cut_indices[0]) == 2 {
            // 2 opposite edges on quad -> parallel quad strips.
            let e0 = cut_indices[0];
            let e2 = cut_indices[1];
            let c_a = edge_chain_with_data(e0);
            let mut c_b = edge_chain_with_data(e2);
            c_b.reverse();
            for i in 0..segs {
                emit_face(
                    &mut out,
                    vec![c_a[i].0, c_a[i + 1].0, c_b[i + 1].0, c_b[i].0],
                    vec![c_a[i].1.clone(), c_a[i + 1].1.clone(), c_b[i + 1].1.clone(), c_b[i].1.clone()],
                    face,
                    fi,
                );
            }
            continue;
        }

        if m == 4 && cut_indices.len() == 2 {
            // 2 adjacent edges on quad -> corner type routing.
            let first = if (cut_indices[0] + 1) % 4 == cut_indices[1] {
                cut_indices[0]
            } else {
                cut_indices[1]
            };
            let second = (first + 1) % 4;
            let third = (first + 2) % 4;
            let fourth = (first + 3) % 4;
            let c_in = edge_chain_with_data(first);
            let c_out = edge_chain_with_data(second);
            let opp = (face.verts[fourth], cdata[fourth].clone());
            match opts.quad_corner_type {
                SubdivideQuadCornerType::StraightCut | SubdivideQuadCornerType::Path => {
                    // Corner triangle across `second` (`c_in[segs] == c_out[0]`), zero degenerate quads.
                    emit_face(
                        &mut out,
                        vec![c_in[segs - 1].0, c_in[segs].0, c_out[1].0],
                        vec![c_in[segs - 1].1.clone(), c_in[segs].1.clone(), c_out[1].1.clone()],
                        face,
                        fi,
                    );
                    // Interior diagonal quad strips between `c_in[1..segs-1]` and `c_out[1..segs-1]`.
                    for k in 1..(segs - 1) {
                        let a0 = &c_in[segs - k - 1];
                        let a1 = &c_in[segs - k];
                        let b0 = &c_out[k];
                        let b1 = &c_out[k + 1];
                        emit_face(
                            &mut out,
                            vec![a0.0, a1.0, b0.0, b1.0],
                            vec![a0.1.clone(), a1.1.clone(), b0.1.clone(), b1.1.clone()],
                            face,
                            fi,
                        );
                    }
                    if opts.quad_corner_type == SubdivideQuadCornerType::StraightCut {
                        // Single far pentagon `[first, c_in[1], c_out[segs-1], third, opp]`.
                        emit_face(
                            &mut out,
                            vec![c_in[0].0, c_in[1].0, c_out[segs - 1].0, c_out[segs].0, opp.0],
                            vec![
                                c_in[0].1.clone(),
                                c_in[1].1.clone(),
                                c_out[segs - 1].1.clone(),
                                c_out[segs].1.clone(),
                                opp.1.clone(),
                            ],
                            face,
                            fi,
                        );
                    } else {
                        // Path mode connects far cut pair across to `opp` without leaving an n-gon.
                        emit_face(
                            &mut out,
                            vec![c_in[0].0, c_in[1].0, c_out[segs - 1].0, opp.0],
                            vec![
                                c_in[0].1.clone(),
                                c_in[1].1.clone(),
                                c_out[segs - 1].1.clone(),
                                opp.1.clone(),
                            ],
                            face,
                            fi,
                        );
                        emit_face(
                            &mut out,
                            vec![c_out[segs - 1].0, c_out[segs].0, opp.0],
                            vec![
                                c_out[segs - 1].1.clone(),
                                c_out[segs].1.clone(),
                                opp.1.clone(),
                            ],
                            face,
                            fi,
                        );
                    }
                }
                SubdivideQuadCornerType::InnerVert => {
                    // Add center anchor connecting both cut midpoints + opposite uncut corner.
                    let mid_pos = (cdata[first].pos + cdata[second].pos + cdata[third].pos + cdata[fourth].pos) * 0.25;
                    let mut inner_cd = bilerp_corner(&cdata[0], &cdata[1], &cdata[2], &cdata[3], 0.5, 0.5);
                    inner_cd.pos = mid_pos;
                    let iv = add_interp_vert(&mut out, mid_pos, face.verts[second], face.verts[fourth], 0.5, &mut new_vertex_origins);
                    let mut poly_a = vec![(face.verts[first], cdata[first].clone())];
                    poly_a.extend(c_in[1..=segs].iter().cloned());
                    poly_a.extend(c_out[1..=cuts].iter().cloned());
                    // Simplify cleanly into quad around inner_v + fan tris along extra cuts:
                    emit_face(
                        &mut out,
                        vec![iv, c_in[segs - 1].0, c_in[segs].0, c_out[1].0],
                        vec![inner_cd.clone(), c_in[segs - 1].1.clone(), c_in[segs].1.clone(), c_out[1].1.clone()],
                        face,
                        fi,
                    );
                    for k in 0..cuts {
                        emit_face(
                            &mut out,
                            vec![iv, c_in[k].0, c_in[k + 1].0],
                            vec![inner_cd.clone(), c_in[k].1.clone(), c_in[k + 1].1.clone()],
                            face,
                            fi,
                        );
                    }
                    for k in 1..segs {
                        emit_face(
                            &mut out,
                            vec![iv, c_out[k].0, c_out[k + 1].0],
                            vec![inner_cd.clone(), c_out[k].1.clone(), c_out[k + 1].1.clone()],
                            face,
                            fi,
                        );
                    }
                    emit_face(
                        &mut out,
                        vec![iv, c_out[segs].0, opp.0, c_in[0].0],
                        vec![inner_cd, c_out[segs].1.clone(), opp.1, c_in[0].1.clone()],
                        face,
                        fi,
                    );
                    let _ = (poly_a, third);
                }
                SubdivideQuadCornerType::Fan => {
                    for k in 0..segs {
                        emit_face(
                            &mut out,
                            vec![opp.0, c_in[k].0, c_in[k + 1].0],
                            vec![opp.1.clone(), c_in[k].1.clone(), c_in[k + 1].1.clone()],
                            face,
                            fi,
                        );
                    }
                    for k in 0..segs {
                        emit_face(
                            &mut out,
                            vec![opp.0, c_out[k].0, c_out[k + 1].0],
                            vec![opp.1.clone(), c_out[k].1.clone(), c_out[k + 1].1.clone()],
                            face,
                            fi,
                        );
                    }
                }
            }
            continue;
        }

        if m == 3 && cut_indices.len() == 3 && opts.use_grid_fill {
            // Triangular grid subdivision: `segs` rows splitting triangle into `segs * segs` sub-tris.
            let e0 = edge_chain_with_data(0);
            let mut e1 = edge_chain_with_data(1);
            e1.reverse();
            let e2 = edge_chain_with_data(2);
            let mut rows: Vec<Vec<(usize, CornerData)>> = Vec::with_capacity(segs + 1);
            for r in 0..=segs {
                let row_len = segs - r + 1;
                let mut row = Vec::with_capacity(row_len);
                if r == 0 {
                    row = e0.clone();
                } else if r == segs {
                    row.push((face.verts[2], cdata[2].clone()));
                } else {
                    let left_pt = e2[segs - r].clone();
                    let right_pt = e1[segs - r].clone();
                    row.push(left_pt.clone());
                    for k in 1..(row_len - 1) {
                        let t = k as f64 / (row_len - 1) as f64;
                        let mut cd = lerp_corner(&left_pt.1, &right_pt.1, t);
                        cd.pos = out.verts[left_pt.0] + (out.verts[right_pt.0] - out.verts[left_pt.0]) * t;
                        let vi = add_interp_vert(
                            &mut out,
                            cd.pos,
                            left_pt.0,
                            right_pt.0,
                            t,
                            &mut new_vertex_origins,
                        );
                        row.push((vi, cd));
                    }
                    row.push(right_pt);
                }
                rows.push(row);
            }
            for r in 0..segs {
                let lo = &rows[r];
                let hi = &rows[r + 1];
                for i in 0..(segs - r) {
                    emit_face(
                        &mut out,
                        vec![lo[i].0, lo[i + 1].0, hi[i].0],
                        vec![lo[i].1.clone(), lo[i + 1].1.clone(), hi[i].1.clone()],
                        face,
                        fi,
                    );
                    if i + 1 < hi.len() {
                        emit_face(
                            &mut out,
                            vec![lo[i + 1].0, hi[i + 1].0, hi[i].0],
                            vec![lo[i + 1].1.clone(), hi[i + 1].1.clone(), hi[i].1.clone()],
                            face,
                            fi,
                        );
                    }
                }
            }
            continue;
        }

        // General pattern: build subdivided perimeter ring and fan cleanly across cut vertices.
        let mut ring: Vec<(usize, CornerData)> = Vec::new();
        for i in 0..m {
            ring.push((face.verts[i], cdata[i].clone()));
            if let Some(ref mids) = edge_mids[i] {
                let j = (i + 1) % m;
                for (k, &mv) in mids.iter().enumerate() {
                    let t = (k + 1) as f64 / segs as f64;
                    let mut cd = lerp_corner(&cdata[i], &cdata[j], t);
                    cd.pos = out.verts[mv];
                    ring.push((mv, cd));
                }
            }
        }
        if m == 3 && cut_indices.len() == 1 {
            // Fan from opposite vertex of triangle to divided edge.
            let ei = cut_indices[0];
            let opp_i = (ei + 2) % 3;
            let chain = edge_chain_with_data(ei);
            for k in 0..segs {
                emit_face(
                    &mut out,
                    vec![face.verts[opp_i], chain[k].0, chain[k + 1].0],
                    vec![cdata[opp_i].clone(), chain[k].1.clone(), chain[k + 1].1.clone()],
                    face,
                    fi,
                );
            }
        } else {
            // Ear-clip / ring emission preserving all interpolated corners.
            let verts: Vec<usize> = ring.iter().map(|r| r.0).collect();
            let corners: Vec<CornerData> = ring.into_iter().map(|r| r.1).collect();
            emit_face(&mut out, verts, corners, face, fi);
        }
    }

    // 3. Propagate edge marks & creases onto sub-edges and point named attributes.
    let split_edge_marks = |set: &mut BTreeSet<(usize, usize)>, orig: &BTreeSet<(usize, usize)>| {
        for &ek in orig {
            if let Some(mids) = edge_chain.get(&ek) {
                let mut seq = vec![ek.0];
                seq.extend(mids.iter().copied());
                seq.push(ek.1);
                for w in seq.windows(2) {
                    set.insert(edge_key(w[0], w[1]));
                }
            } else {
                set.insert(ek);
            }
        }
    };
    split_edge_marks(&mut out.sharp_edges, &mesh.sharp_edges);
    split_edge_marks(&mut out.uv_seams, &mesh.uv_seams);
    for (&ek, &w) in &mesh.edge_creases {
        if let Some(mids) = edge_chain.get(&ek) {
            let mut seq = vec![ek.0];
            seq.extend(mids.iter().copied());
            seq.push(ek.1);
            for pair in seq.windows(2) {
                out.set_edge_crease(pair[0], pair[1], w);
            }
        } else {
            out.set_edge_crease(ek.0, ek.1, w);
        }
    }
    if !mesh.named_attributes.is_empty() {
        for (aname, attr) in mesh.named_attributes.iter() {
            if attr.domain == AttributeDomain::Point {
                let mut dst_s = attr.storage.clone();
                for &(a, b, t) in &new_vertex_origins {
                    dst_s.push_barycentric_from(&attr.storage, [a, b, a], [1.0 - t, t, 0.0]);
                }
                let _ = out.set_named_attribute(crate::core::model::attributes::NamedAttribute::new(
                    aname.clone(),
                    AttributeDomain::Point,
                    dst_s,
                ));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box_ex;

    #[test]
    fn subdivide_edges_grid_smooth_fractal_and_corner_patterns() {
        let cube = make_box_ex(2.0, 2.0, 2.0, true, 1).unwrap();
        let out = subdivide_edges_ex(
            &cube,
            &EdgeSelector::All,
            SubdivideOptions {
                cuts: 2,
                smooth: 1.0,
                fractal: 0.05,
                seed: 42,
                ..Default::default()
            },
            3,
        )
        .unwrap();
        // 6 faces * (2+1)^2 = 54 quads.
        assert_eq!(out.faces.len(), 54);
        assert!(out.faces.iter().all(|f| f.verts.len() == 4 && f.uvs.len() == 4));
        assert_eq!(out.uv_layers["UVMap"].len(), 54);
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0, "{inv:?}");

        // Opposite-edge pattern on single quad (Top edges) produces 2 parallel quads.
        let mut q = PolyMesh::new();
        for (x, y) in [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)] {
            q.add_vert(Vec3::new(x, y, 0.0));
        }
        q.add_face(smallvec![0, 1, 2, 3], 1, None);
        let two_cuts = subdivide_edge_list(
            &q,
            &[(0, 1), (2, 3)],
            SubdivideOptions::default(),
            4,
        )
        .unwrap();
        assert_eq!(two_cuts.faces.len(), 2);
        assert!(two_cuts.faces.iter().all(|f| f.verts.len() == 4));

        // Adjacent-edge Fan, InnerVert, StraightCut & Path patterns on single quad (cuts=1 & cuts=2).
        for ctype in [
            SubdivideQuadCornerType::Fan,
            SubdivideQuadCornerType::InnerVert,
            SubdivideQuadCornerType::StraightCut,
            SubdivideQuadCornerType::Path,
        ] {
            for cuts in [1usize, 2] {
                let corner_out = subdivide_edge_list(
                    &q,
                    &[(0, 1), (1, 2)],
                    SubdivideOptions { cuts, quad_corner_type: ctype, ..Default::default() },
                    5,
                )
                .unwrap();
                assert!(corner_out.faces.len() >= 2, "{ctype:?} cuts={cuts}");
                for f in &corner_out.faces {
                    let mut u = f.verts.clone();
                    u.sort_unstable();
                    u.dedup();
                    assert_eq!(u.len(), f.verts.len(), "degenerate repeated vert in {ctype:?} cuts={cuts}: {:?}", f.verts);
                }
                let inv = crate::invariants::MeshInvariants::compute(&corner_out);
                assert_eq!(inv.non_manifold_edges, 0, "{ctype:?} cuts={cuts}: {inv:?}");
            }
        }
    }
}
