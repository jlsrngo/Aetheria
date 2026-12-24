use super::*;

pub(crate) fn merge_face_pair(a: &[usize], b: &[usize], edge: (usize, usize)) -> Option<Vec<usize>> {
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

pub(crate) fn dissolve_union_loop(mesh: &PolyMesh, f1: usize, f2: usize) -> Option<Vec<usize>> {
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

pub(crate) fn edge_face_map(mesh: &PolyMesh) -> BTreeMap<(usize, usize), Vec<usize>> {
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
            let (Some(n1), Some(n2)) = (nbrs.next(), nbrs.next()) else {
                continue;
            };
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
        let Some(&start) = next_of.keys().next() else {
            continue;
        };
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


pub(crate) fn op_uv_map(face: &Face) -> BTreeMap<usize, [f32; 2]> {
    let mut map = BTreeMap::new();
    if face.uvs.len() == face.verts.len() {
        for (i, &vi) in face.verts.iter().enumerate() {
            map.entry(vi).or_insert(face.uvs[i]);
        }
    }
    map
}

pub(crate) fn op_make_face(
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

pub(crate) fn op_clean_loop(verts: Vec<usize>) -> Option<SmallVec<[usize; 4]>> {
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

pub(crate) fn op_adjacency(mesh: &PolyMesh) -> Vec<BTreeSet<usize>> {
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

pub(crate) fn op_face_normal(mesh: &PolyMesh, face: &Face) -> Vec3 {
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

pub(crate) fn op_quad_diagonal(pos: [Vec3; 4], method: QuadTriangulateMethod) -> (usize, usize) {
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

pub(crate) fn op_triangulate_face(mesh: &PolyMesh, face: &Face) -> Vec<SmallVec<[usize; 4]>> {
    op_triangulate_face_with_method(mesh, face, QuadTriangulateMethod::Beauty)
}

pub(crate) fn op_triangulate_face_with_method(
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

pub(crate) fn op_is_planar(mesh: &PolyMesh, face: &Face, tol: f64) -> bool {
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

pub(crate) fn op_concave_corners(mesh: &PolyMesh, face: &Face) -> Vec<usize> {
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

pub(crate) fn op_split_loop(loop_verts: &[usize], a: usize, b: usize) -> Option<(Vec<usize>, Vec<usize>)> {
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

pub(crate) fn op_try_flip_edge(out: &mut PolyMesh, edge: (usize, usize), op_id: u32) -> bool {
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


