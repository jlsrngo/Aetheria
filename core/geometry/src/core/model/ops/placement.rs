//! Modeling placement kernels (`geometry::core::model::ops::placement`, parity K17):
//! edge sliding, seeded fractal subdivision placement, and graph-distance
//! proportional-editing weights. (Even loop-cut placement already lives in
//! `subdivide_edgering`; interactive slide cursors are editor-layer `[C]` and
//! intentionally not ported.)

use super::*;

/// Proportional-editing falloff curve family (Blender manual falloff shapes;
/// kernel parity K17). Input is normalized distance `d` in `[0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProportionalFalloff {
    /// `(1 + cos(pi d)) / 2`
    #[default]
    Smooth,
    /// `sqrt(1 - d^2)`
    Sphere,
    /// `1 - sqrt(d)`
    Root,
    /// `1 - d^3`
    Sharp,
    /// `1 - d`
    Linear,
    /// `1` inside the radius
    Constant,
}

impl ProportionalFalloff {
    pub fn evaluate(self, d: f64) -> f64 {
        let d = d.clamp(0.0, 1.0);
        match self {
            ProportionalFalloff::Smooth => 0.5 * (1.0 + (std::f64::consts::PI * d).cos()),
            ProportionalFalloff::Sphere => (1.0 - d * d).max(0.0).sqrt(),
            ProportionalFalloff::Root => 1.0 - d.sqrt(),
            ProportionalFalloff::Sharp => 1.0 - d * d * d,
            ProportionalFalloff::Linear => 1.0 - d,
            ProportionalFalloff::Constant => 1.0,
        }
    }
}

/// Slides a vertex that is an endpoint of `edge` to the point at parameter
/// `t` along the edge segment (clamped to `[0, 1]`; Blender edge-slide
/// placement kernel, parity K17). All other vertices stay fixed.
pub fn slide_vert_along_edge(
    mesh: &PolyMesh,
    vert: usize,
    edge: (usize, usize),
    t: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let _ = op_id;
    if !t.is_finite() {
        return Err("[CHECK] slide_vert_along_edge t must be finite".into());
    }
    if vert >= mesh.verts.len() || edge.0 >= mesh.verts.len() || edge.1 >= mesh.verts.len() {
        return Err("[CHECK] slide_vert_along_edge index out of range".into());
    }
    if vert != edge.0 && vert != edge.1 {
        return Err(format!(
            "[CHECK] slide_vert_along_edge vertex {vert} is not an endpoint of edge {edge:?}"
        ));
    }
    let t = t.clamp(0.0, 1.0);
    let mut out = mesh.clone();
    out.verts[vert] = mesh.verts[edge.0] + (mesh.verts[edge.1] - mesh.verts[edge.0]) * t;
    Ok(out)
}

/// Graph-distance proportional weights (Blender connected proportional editing,
/// kernel parity K17): Dijkstra over mesh edges (edge-length metric) from
/// `sources`; weight is `kind(dist / radius)` inside `radius`, else 0.
pub fn proportional_weights(
    mesh: &PolyMesh,
    sources: &[usize],
    radius: f64,
    kind: ProportionalFalloff,
) -> Result<Vec<f64>, String> {
    if !radius.is_finite() || radius <= 0.0 {
        return Err("[CHECK] proportional_weights radius must be finite and > 0".into());
    }
    let n = mesh.verts.len();
    for &s in sources {
        if s >= n {
            return Err(format!("[CHECK] proportional_weights source index {s} out of range"));
        }
    }
    // Edge graph with Euclidean lengths.
    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    let mut seen: BTreeSet<(usize, usize)> = BTreeSet::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let (a, b) = (face.verts[i], face.verts[(i + 1) % m]);
            if a == b || a >= n || b >= n {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            if seen.insert(key) {
                let len = (mesh.verts[a] - mesh.verts[b]).len();
                adj[a].push((b, len));
                adj[b].push((a, len));
            }
        }
    }
    // Dijkstra (small lazy heap).
    use std::collections::BinaryHeap;
    #[derive(PartialEq)]
    struct Cand {
        dist: f64,
        vert: usize,
    }
    impl Eq for Cand {}
    impl PartialOrd for Cand {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Ord for Cand {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            other.dist.total_cmp(&self.dist).then_with(|| self.vert.cmp(&other.vert))
        }
    }
    let mut dist = vec![f64::INFINITY; n];
    let mut heap: BinaryHeap<Cand> = BinaryHeap::new();
    for &s in sources {
        if dist[s] > 0.0 {
            dist[s] = 0.0;
            heap.push(Cand { dist: 0.0, vert: s });
        }
    }
    while let Some(c) = heap.pop() {
        if c.dist > dist[c.vert] {
            continue;
        }
        for &(nb, len) in &adj[c.vert] {
            let nd = c.dist + len;
            if nd < dist[nb] {
                dist[nb] = nd;
                heap.push(Cand { dist: nd, vert: nb });
            }
        }
    }
    Ok(dist
        .iter()
        .map(|&d| {
            if d.is_finite() && d < radius {
                kind.evaluate(d / radius)
            } else {
                0.0
            }
        })
        .collect())
}

/// Moves vertices by `translation * proportional_weight` (kernel parity K17).
pub fn apply_proportional_translation(
    mesh: &PolyMesh,
    sources: &[usize],
    radius: f64,
    kind: ProportionalFalloff,
    translation: Vec3,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let _ = op_id;
    if !translation.is_finite() {
        return Err("[CHECK] proportional translation must be finite".into());
    }
    let weights = proportional_weights(mesh, sources, radius, kind)?;
    let mut out = mesh.clone();
    for (v, &w) in out.verts.iter_mut().zip(&weights) {
        *v += translation * w;
    }
    Ok(out)
}

fn fractal_rand01(seed: u64, a: usize, b: usize, level: usize) -> f64 {
    // SplitMix64 finalizer over a mixed key: deterministic per (seed, edge, level).
    let mut z = seed
        ^ (a as u64).wrapping_mul(0x9E3779B97F4A7C15)
        ^ (b as u64).wrapping_mul(0xC2B2AE3D27D4EB4F)
        ^ (level as u64).wrapping_mul(0x165667B19E3779F9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

/// Topology-preserving seeded fractal subdivision (`use_fractal`,
/// kernel parity K17): quads split into 4 quads around the face center,
/// triangles split into 4 triangles through edge midpoints, and unselected
/// neighbor faces sharing a split edge receive the new midpoint so partial
/// face selections never introduce cracks or T-junctions.
pub fn subdivide_fractal(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    iterations: usize,
    noise: f64,
    seed: u64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !noise.is_finite() || noise < 0.0 {
        return Err("[CHECK] subdivide_fractal noise must be finite and >= 0".into());
    }
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    if selected.is_empty() {
        return Err("subdivide_fractal: face selector matched 0 faces".into());
    }
    let levels = iterations.clamp(1, 6);
    let mut cur = mesh.clone();
    let mut cur_selected: Vec<usize> = selected.into_iter().collect();
    for level in 0..levels {
        let decay = 0.5f64.powi(level as i32);
        let mut out = PolyMesh::new();
        out.verts = cur.verts.clone();
        out.materials = cur.materials.clone();
        out.smooth_angle_deg = cur.smooth_angle_deg;
        out.weighted_normals = cur.weighted_normals;
        out.surfaces = cur.surfaces.clone();
        let sel_set: BTreeSet<usize> = cur_selected.iter().copied().collect();
        let mut midpoint: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut next_selected: Vec<usize> = Vec::new();
        let get_mid = |out: &mut PolyMesh,
                       a: usize,
                       b: usize,
                       normal: Vec3,
                       level: usize,
                       decay: f64,
                       midpoint: &mut BTreeMap<(usize, usize), usize>|
         -> usize {
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(&idx) = midpoint.get(&key) {
                return idx;
            }
            let pa = cur.verts[key.0];
            let pb = cur.verts[key.1];
            let edge_len = (pb - pa).len();
            let r = fractal_rand01(seed, key.0, key.1, level);
            let disp = (r * 2.0 - 1.0) * noise * edge_len * decay;
            let idx = out.add_vert((pa + pb) * 0.5 + normal * disp);
            midpoint.insert(key, idx);
            idx
        };
        let mut face_mids: Vec<Option<(Vec<usize>, Option<usize>)>> = vec![None; cur.faces.len()];
        for (fi, face) in cur.faces.iter().enumerate() {
            if !sel_set.contains(&fi) || face.verts.len() < 3 {
                continue;
            }
            let m = face.verts.len();
            let nrm = cur.face_normal(fi);
            let mut mids = Vec::with_capacity(m);
            for i in 0..m {
                let a = face.verts[i];
                let b = face.verts[(i + 1) % m];
                mids.push(get_mid(&mut out, a, b, nrm, level, decay, &mut midpoint));
            }
            let center = if m == 3 {
                None
            } else {
                let centroid_pos = face
                    .verts
                    .iter()
                    .map(|&v| cur.verts[v])
                    .fold(Vec3::ZERO, |acc, p| acc + p)
                    * (1.0 / m as f64);
                Some(out.add_vert(centroid_pos))
            };
            face_mids[fi] = Some((mids, center));
        }
        for (fi, face) in cur.faces.iter().enumerate() {
            let m = face.verts.len();
            let Some((mids, center_opt)) = &face_mids[fi] else {
                if m < 3 || midpoint.is_empty() {
                    out.faces.push(face.clone());
                    continue;
                }
                let has_uv = face.uvs.len() == m;
                let mut new_verts: SmallVec<[usize; 4]> = SmallVec::with_capacity(m);
                let mut new_uvs: Vec<[f32; 2]> = if has_uv { Vec::with_capacity(m) } else { Vec::new() };
                for i in 0..m {
                    let a = face.verts[i];
                    let b = face.verts[(i + 1) % m];
                    new_verts.push(a);
                    if has_uv {
                        new_uvs.push(face.uvs[i]);
                    }
                    let key = if a < b { (a, b) } else { (b, a) };
                    if let Some(&mid) = midpoint.get(&key) {
                        new_verts.push(mid);
                        if has_uv {
                            let j = (i + 1) % m;
                            new_uvs.push([
                                (face.uvs[i][0] + face.uvs[j][0]) * 0.5,
                                (face.uvs[i][1] + face.uvs[j][1]) * 0.5,
                            ]);
                        }
                    }
                }
                let mut nf = face.clone();
                nf.verts = new_verts;
                nf.uvs = new_uvs;
                out.faces.push(nf);
                continue;
            };
            let uv_map = op_uv_map(face);
            let mut uv_full = uv_map.clone();
            for i in 0..m {
                let a = face.verts[i];
                let b = face.verts[(i + 1) % m];
                if let (Some(&ua), Some(&ub)) = (uv_map.get(&a), uv_map.get(&b)) {
                    uv_full.insert(
                        mids[i],
                        [(ua[0] + ub[0]) * 0.5, (ua[1] + ub[1]) * 0.5],
                    );
                }
            }
            if let Some(center) = *center_opt {
                if !face.uvs.is_empty() && face.uvs.len() == m {
                    let cu = face.uvs.iter().fold([0.0f32; 2], |acc, uv| [acc[0] + uv[0], acc[1] + uv[1]]);
                    uv_full.insert(center, [cu[0] / m as f32, cu[1] / m as f32]);
                }
                for i in 0..m {
                    let prev = (i + m - 1) % m;
                    let quad = smallvec![face.verts[i], mids[i], center, mids[prev]];
                    let qf = op_make_face(face, quad, op_id, &uv_full);
                    next_selected.push(out.faces.len());
                    out.faces.push(qf);
                }
            } else {
                let (v0, v1, v2) = (face.verts[0], face.verts[1], face.verts[2]);
                let (m0, m1, m2) = (mids[0], mids[1], mids[2]);
                for tri in [
                    smallvec![v0, m0, m2],
                    smallvec![m0, v1, m1],
                    smallvec![m2, m1, v2],
                    smallvec![m0, m1, m2],
                ] {
                    let tf = op_make_face(face, tri, op_id, &uv_full);
                    next_selected.push(out.faces.len());
                    out.faces.push(tf);
                }
            }
        }
        cur = out;
        cur_selected = next_selected;
    }
    Ok(cur)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_grid() -> PolyMesh {
        // 5x2 quad strip along X: verts (x, row), x in 0..5, row in {0,1}.
        let mut mesh = PolyMesh::new();
        for row in 0..2 {
            for x in 0..5 {
                mesh.add_vert(Vec3::new(x as f64, row as f64, 0.0));
            }
        }
        for x in 0..4 {
            let a = x;
            let b = x + 1;
            let c = x + 6;
            let d = x + 5;
            mesh.faces.push(Face::new(smallvec![a, b, c, d], 1, 1));
        }
        mesh
    }

    #[test]
    fn slide_vert_along_edge_clamps_and_validates() {
        let mut mesh = PolyMesh::new();
        mesh.add_vert(Vec3::new(0.0, 0.0, 0.0));
        mesh.add_vert(Vec3::new(2.0, 0.0, 0.0));
        mesh.add_vert(Vec3::new(0.0, 1.0, 0.0));
        let out = slide_vert_along_edge(&mesh, 0, (0, 1), 0.25, 1).unwrap();
        assert!((out.verts[0] - Vec3::new(0.5, 0.0, 0.0)).len() < 1e-12);
        let clamped = slide_vert_along_edge(&mesh, 0, (0, 1), 2.0, 1).unwrap();
        assert!((clamped.verts[0] - Vec3::new(2.0, 0.0, 0.0)).len() < 1e-12);
        assert!(slide_vert_along_edge(&mesh, 2, (0, 1), 0.5, 1).is_err());
        assert!(slide_vert_along_edge(&mesh, 0, (0, 1), f64::NAN, 1).is_err());
    }

    #[test]
    fn proportional_weights_use_graph_distance_and_falloff_curves() {
        let mesh = strip_grid();
        // Source at (0,0) idx0; radius 2.5; Smooth falloff.
        let w = proportional_weights(&mesh, &[0], 2.5, ProportionalFalloff::Smooth).unwrap();
        assert!((w[0] - 1.0).abs() < 1e-12);
        // dist 1 -> d=0.4 -> (1+cos(0.4pi))/2
        let expect1 = 0.5 * (1.0 + (std::f64::consts::PI * 0.4).cos());
        assert!((w[1] - expect1).abs() < 1e-12, "w1={} expect {expect1}", w[1]);
        // dist 2 -> d=0.8
        let expect2 = 0.5 * (1.0 + (std::f64::consts::PI * 0.8).cos());
        assert!((w[2] - expect2).abs() < 1e-12, "w2={} expect {expect2}", w[2]);
        // dist 3 > radius -> 0; diagonal neighbor (1,1) dist sqrt(2) via graph edges (1+1=2)
        assert!(w[3].abs() < 1e-12);
        let expect_diag = 0.5 * (1.0 + (std::f64::consts::PI * (2.0 / 2.5)).cos());
        assert!((w[6] - expect_diag).abs() < 1e-12, "diag w={}", w[6]);
        // Sphere and Constant families.
        let ws = proportional_weights(&mesh, &[0], 2.5, ProportionalFalloff::Sphere).unwrap();
        assert!((ws[1] - (1.0 - 0.16f64).sqrt()).abs() < 1e-12);
        let wc = proportional_weights(&mesh, &[0], 2.5, ProportionalFalloff::Constant).unwrap();
        assert!((wc[2] - 1.0).abs() < 1e-12 && wc[3].abs() < 1e-12);
        assert!(proportional_weights(&mesh, &[0], 0.0, ProportionalFalloff::Smooth).is_err());
        assert!(proportional_weights(&mesh, &[99], 2.5, ProportionalFalloff::Smooth).is_err());

        // Translation application: source moves fully, far verts untouched.
        let moved = apply_proportional_translation(
            &mesh,
            &[0],
            2.5,
            ProportionalFalloff::Smooth,
            Vec3::new(0.0, 0.0, 1.0),
            1,
        )
        .unwrap();
        assert!((moved.verts[0].z - 1.0).abs() < 1e-12);
        assert!(moved.verts[4].z.abs() < 1e-12);
    }

    #[test]
    fn subdivide_fractal_is_seeded_and_displaces_midpoints() {
        let mut mesh = PolyMesh::new();
        for &(x, y) in &[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            mesh.add_vert(Vec3::new(x, y, 0.0));
        }
        mesh.faces.push(Face::new(smallvec![0, 1, 2, 3], 1, 1));
        let a = subdivide_fractal(&mesh, &FaceSelector::All, 1, 0.2, 42, 1).unwrap();
        let b = subdivide_fractal(&mesh, &FaceSelector::All, 1, 0.2, 42, 1).unwrap();
        assert_eq!(a.verts, b.verts, "same seed must be deterministic");
        assert_eq!(a.verts.len(), 9, "4 corners + 4 midpoints + centroid");
        assert_eq!(a.faces.len(), 4, "quad-preserving fractal split produces 4 quads");
        assert!(a.faces.iter().all(|f| f.verts.len() == 4));
        let cube = crate::core::primitives::make_box(1.0, 1.0, 1.0, 1);
        let top_fractal = subdivide_fractal(&cube, &FaceSelector::Top, 1, 0.05, 11, 2).unwrap();
        let inv = crate::core::invariants::MeshInvariants::compute(&top_fractal);
        assert!(inv.watertight && inv.boundary_edges == 0, "partial fractal split must stay watertight: {inv:?}");
        // noise=0: bottom-edge midpoint lies exactly on the edge.
        let flat = subdivide_fractal(&mesh, &FaceSelector::All, 1, 0.0, 42, 1).unwrap();
        assert!(
            flat.verts
                .iter()
                .any(|&p| (p - Vec3::new(0.0, -1.0, 0.0)).len() < 1e-12),
            "zero-noise midpoint on edge"
        );
        // With noise, at least one midpoint leaves the face plane.
        assert!(a.verts.iter().any(|p| p.z.abs() > 1e-9));
        // Different seed, different placement.
        let other = subdivide_fractal(&mesh, &FaceSelector::All, 1, 0.2, 7, 1).unwrap();
        assert_ne!(a.verts, other.verts);
        assert!(subdivide_fractal(&mesh, &FaceSelector::All, 1, -1.0, 42, 1).is_err());
    }
}
