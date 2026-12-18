//! UV island editing operations (kernel K-MAT5): stitch/weld/rip, align,
//! arrange, merge-by-distance, mirrored + graph-isomorphic copy/paste,
//! UV sculpt brushes, advanced selections, layout export (SVG/PNG), and
//! stretch heatmap/checker utilities.
//!
//! All operations work on the per-corner `Face::uvs` storage. Island =
//! face-edge-connected faces whose shared-edge corner UVs agree.

use crate::mesh::PolyMesh;
use std::collections::{BTreeSet, HashMap, VecDeque};

fn edge_faces_map(mesh: &PolyMesh) -> HashMap<(usize, usize), Vec<usize>> {
    let mut map: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for (a, b) in f.verts.iter().zip(f.verts.iter().skip(1).chain(f.verts.iter().take(1))) {
            let key = if a < b { (*a, *b) } else { (*b, *a) };
            map.entry(key).or_default().push(fi);
        }
    }
    map
}

fn uv_at(mesh: &PolyMesh, fi: usize, gv: usize) -> Option<[f64; 2]> {
    let f = &mesh.faces[fi];
    f.verts
        .iter()
        .position(|&v| v == gv)
        .filter(|&ci| ci < f.uvs.len())
        .map(|ci| f.uvs[ci].map(|x| x as f64))
}

/// Face islands connected across edges with coincident UVs.
pub fn uv_islands(mesh: &PolyMesh) -> Vec<Vec<usize>> {
    let ef = edge_faces_map(mesh);
    let mut seen = vec![false; mesh.faces.len()];
    let mut islands = Vec::new();
    let mut q: VecDeque<usize> = VecDeque::new();
    for start in 0..mesh.faces.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        q.push_back(start);
        let mut island = Vec::new();
        while let Some(fi) = q.pop_front() {
            island.push(fi);
            let f = &mesh.faces[fi];
            for (a, b) in f.verts.iter().zip(f.verts.iter().skip(1).chain(f.verts.iter().take(1))) {
                let key = if a < b { (*a, *b) } else { (*b, *a) };
                let Some(nbrs) = ef.get(&key) else { continue };
                for &nb in nbrs {
                    if nb == fi || seen[nb] {
                        continue;
                    }
                    let cont = [*a, *b].iter().all(|&gv| match (uv_at(mesh, fi, gv), uv_at(mesh, nb, gv)) {
                        (Some(p), Some(r)) => (p[0] - r[0]).abs() < 1e-6 && (p[1] - r[1]).abs() < 1e-6,
                        _ => false,
                    });
                    if cont {
                        seen[nb] = true;
                        q.push_back(nb);
                    }
                }
            }
        }
        islands.push(island);
    }
    islands
}

fn check_faces(mesh: &PolyMesh, faces: &[usize]) -> Result<(), String> {
    for &fi in faces {
        if fi >= mesh.faces.len() {
            return Err(format!("[CHECK] uv edit: face {fi} out of range"));
        }
        if mesh.faces[fi].uvs.len() != mesh.faces[fi].verts.len() {
            return Err(format!("[CHECK] uv edit: face {fi} has incomplete UVs"));
        }
    }
    Ok(())
}

/// K-MAT5 Weld (Blender `UV_OT_weld`): corners sharing a mesh vertex whose
/// UVs lie within `tolerance` are averaged together. Returns pairs merged.
pub fn uv_weld(mesh: &mut PolyMesh, faces: &[usize], tolerance: f64) -> Result<usize, String> {
    check_faces(mesh, faces)?;
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err(format!("[CHECK] uv_weld tolerance {tolerance} invalid"));
    }
    let face_set: BTreeSet<usize> = faces.iter().copied().collect();
    // Group corner positions by mesh vertex.
    let mut by_vert: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for &fi in faces {
        for (ci, &gv) in mesh.faces[fi].verts.iter().enumerate() {
            by_vert.entry(gv).or_default().push((fi, ci));
        }
    }
    let mut merged = 0usize;
    for corners in by_vert.values() {
        if corners.len() < 2 {
            continue;
        }
        // Greedy clustering within tolerance.
        let mut clusters: Vec<Vec<(usize, usize)>> = Vec::new();
        for &c in corners {
            let p = mesh.faces[c.0].uvs[c.1].map(|x| x as f64);
            let mut placed = false;
            for cl in clusters.iter_mut() {
                let q = mesh.faces[cl[0].0].uvs[cl[0].1].map(|x| x as f64);
                if (p[0] - q[0]).hypot(p[1] - q[1]) <= tolerance {
                    cl.push(c);
                    placed = true;
                    break;
                }
            }
            if !placed {
                clusters.push(vec![c]);
            }
        }
        for cl in clusters {
            if cl.len() < 2 {
                continue;
            }
            let mut avg = [0.0f64; 2];
            for &(fi, ci) in &cl {
                let uv = mesh.faces[fi].uvs[ci];
                avg[0] += uv[0] as f64;
                avg[1] += uv[1] as f64;
            }
            avg[0] /= cl.len() as f64;
            avg[1] /= cl.len() as f64;
            for &(fi, ci) in &cl {
                mesh.faces[fi].uvs[ci] = [avg[0] as f32, avg[1] as f32];
            }
            // Only count clusters inside the selection that changed values.
            if cl.iter().any(|&(fi, _)| face_set.contains(&fi)) {
                merged += cl.len() - 1;
            }
        }
    }
    Ok(merged)
}

/// K-MAT5 Stitch (Blender smart stitch essence): vertices shared between
/// two islands are pulled to their average UV. Returns stitch points.
pub fn uv_stitch_islands(mesh: &mut PolyMesh, island_a: &[usize], island_b: &[usize]) -> Result<usize, String> {
    check_faces(mesh, island_a)?;
    check_faces(mesh, island_b)?;
    let set_a: BTreeSet<usize> = island_a.iter().copied().collect();
    let set_b: BTreeSet<usize> = island_b.iter().copied().collect();
    let mut by_vert: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for &fi in island_a.iter().chain(island_b.iter()) {
        for (ci, &gv) in mesh.faces[fi].verts.iter().enumerate() {
            by_vert.entry(gv).or_default().push((fi, ci));
        }
    }
    let mut stitched = 0usize;
    for corners in by_vert.values() {
        let in_a = corners.iter().filter(|&&(fi, _)| set_a.contains(&fi)).count();
        let in_b = corners.iter().filter(|&&(fi, _)| set_b.contains(&fi)).count();
        if in_a == 0 || in_b == 0 {
            continue;
        }
        let mut avg = [0.0f64; 2];
        for &(fi, ci) in corners {
            avg[0] += mesh.faces[fi].uvs[ci][0] as f64;
            avg[1] += mesh.faces[fi].uvs[ci][1] as f64;
        }
        avg[0] /= corners.len() as f64;
        avg[1] /= corners.len() as f64;
        for &(fi, ci) in corners {
            mesh.faces[fi].uvs[ci] = [avg[0] as f32, avg[1] as f32];
        }
        stitched += 1;
    }
    Ok(stitched)
}

/// K-MAT5 Rip (Blender `UV_OT_rip`): **mutative** tear of the selected
/// faces' UVs away from their neighbors by `delta_of_the_rip_move`.
///
/// In per-corner UV storage a torn island is physically separate once its
/// corner UVs stop coinciding with the neighbor across the boundary edge,
/// so rip = validate + translate the selected faces' corner UVs by
/// `delta` (the torn piece starts moving with the rip grab, as in
/// Blender). Edits the active-layer `Face::uvs` storage, like
/// weld/stitch/align. Returns the boundary stitch count: corners on
/// selected↔unselected edges count (×2 per edge), i.e. how many corner
/// coincidences the rip separated (for `delta = 0` nothing moves but the
/// count still reports what *would* separate when the piece is grabbed).
pub fn uv_rip_island(
    mesh: &mut PolyMesh,
    faces: &[usize],
    delta: [f64; 2],
) -> Result<usize, String> {
    check_faces(mesh, faces)?;
    if !delta.iter().all(|d| d.is_finite()) {
        return Err(format!("[CHECK] uv_rip_island delta {delta:?} must be finite"));
    }
    let set: BTreeSet<usize> = faces.iter().copied().collect();
    let ef = edge_faces_map(mesh);
    let mut boundary = 0usize;
    for &fi in faces {
        let f = &mesh.faces[fi];
        for (a, b) in f.verts.iter().zip(f.verts.iter().skip(1).chain(f.verts.iter().take(1))) {
            let key = if a < b { (*a, *b) } else { (*b, *a) };
            if let Some(nbrs) = ef.get(&key) {
                if nbrs.iter().any(|&nb| !set.contains(&nb)) {
                    boundary += 2;
                }
            }
        }
    }
    if delta != [0.0, 0.0] {
        for &fi in faces {
            for uv in mesh.faces[fi].uvs.iter_mut() {
                uv[0] = (uv[0] as f64 + delta[0]) as f32;
                uv[1] = (uv[1] as f64 + delta[1]) as f32;
            }
        }
    }
    Ok(boundary)
}

/// Align mode (Blender `UV_ALIGN_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UvAlignMode {
    Auto,
    X,
    Y,
}

/// Align position anchor (Blender `UV_ALIGN_POSITION_*` subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UvAlignPosition {
    #[default]
    Corner,
    Center,
}

/// K-MAT5 Align: moves selected corners/islands so coords match the first
/// selected corner (Corner) or centers coincide (Center). Auto picks the
/// axis from the selection bbox aspect like Blender.
pub fn uv_align(
    mesh: &mut PolyMesh,
    faces: &[usize],
    mode: UvAlignMode,
    position: UvAlignPosition,
) -> Result<(), String> {
    check_faces(mesh, faces)?;
    if faces.is_empty() {
        return Err("[CHECK] uv_align: empty selection".into());
    }
    let first_face = faces[0];
    let first = mesh.faces[first_face].uvs[0].map(|x| x as f64);
    let axis = match mode {
        UvAlignMode::X => 0,
        UvAlignMode::Y => 1,
        UvAlignMode::Auto => {
            let (mut mn, mut mx) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for &fi in faces {
                for uv in &mesh.faces[fi].uvs {
                    mn[0] = mn[0].min(uv[0] as f64);
                    mn[1] = mn[1].min(uv[1] as f64);
                    mx[0] = mx[0].max(uv[0] as f64);
                    mx[1] = mx[1].max(uv[1] as f64);
                }
            }
            if mx[0] - mn[0] >= mx[1] - mn[1] { 1 } else { 0 }
        }
    };
    match position {
        UvAlignPosition::Corner => {
            for &fi in faces {
                for uv in mesh.faces[fi].uvs.iter_mut() {
                    // Skip the anchor corner itself (already equal).
                    uv[axis] = first[axis] as f32;
                }
            }
        }
        UvAlignPosition::Center => {
            // Move each island (within selection) so bbox centers coincide
            // with the first face's bbox center along the aligned axis.
            let fc = first_face;
            let mut fmn = [f64::INFINITY; 2];
            let mut fmx = [f64::NEG_INFINITY; 2];
            for uv in &mesh.faces[fc].uvs {
                fmn[0] = fmn[0].min(uv[0] as f64);
                fmx[0] = fmx[0].max(uv[0] as f64);
                fmn[1] = fmn[1].min(uv[1] as f64);
                fmx[1] = fmx[1].max(uv[1] as f64);
            }
            let target = (fmn[axis] + fmx[axis]) * 0.5;
            for island in uv_islands(mesh) {
                let sel: Vec<usize> = island.iter().copied().filter(|fi| faces.contains(fi)).collect();
                if sel.is_empty() || sel.contains(&fc) {
                    continue;
                }
                let (mut mn, mut mx) = (f64::INFINITY, f64::NEG_INFINITY);
                for &fi in &sel {
                    for uv in &mesh.faces[fi].uvs {
                        mn = mn.min(uv[axis] as f64);
                        mx = mx.max(uv[axis] as f64);
                    }
                }
                let delta = target - (mn + mx) * 0.5;
                for &fi in &sel {
                    for uv in mesh.faces[fi].uvs.iter_mut() {
                        uv[axis] = (uv[axis] as f64 + delta) as f32;
                    }
                }
            }
        }
    }
    Ok(())
}

/// K-MAT5 Arrange Islands: grid-arranges island bboxes into the unit
/// square (row packing with `margin`), preserving island shapes.
pub fn uv_arrange_islands(mesh: &mut PolyMesh, margin: f64) -> Result<usize, String> {
    if !margin.is_finite() || margin < 0.0 {
        return Err(format!("[CHECK] uv_arrange_islands margin {margin} invalid"));
    }
    let margin = margin.clamp(0.0, 0.25);
    let islands = uv_islands(mesh).into_iter().filter(|i| !i.is_empty()).collect::<Vec<_>>();
    if islands.is_empty() {
        return Ok(0);
    }
    let mut boxes: Vec<([f64; 2], [f64; 2])> = Vec::with_capacity(islands.len());
    for island in &islands {
        let (mut mn, mut mx) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for &fi in island {
            for uv in &mesh.faces[fi].uvs {
                mn[0] = mn[0].min(uv[0] as f64);
                mn[1] = mn[1].min(uv[1] as f64);
                mx[0] = mx[0].max(uv[0] as f64);
                mx[1] = mx[1].max(uv[1] as f64);
            }
        }
        boxes.push((mn, mx));
    }
    let sizes: Vec<(f64, f64)> = boxes
        .iter()
        .map(|(mn, mx)| ((mx[0] - mn[0]).max(1e-6), (mx[1] - mn[1]).max(1e-6)))
        .collect();
    // Multi-heuristic MaxRects packer with 90-degree island rotation (UV Addendum P1.1),
    // binary-searched to the tightest non-overlapping square bin.
    let total: f64 = sizes.iter().map(|(w, h)| w * h).sum();
    let max_dim = sizes.iter().map(|(w, h)| w.max(*h)).fold(1e-6f64, f64::max);
    let policy = crate::uv_policy::UvPolicy::baseline();
    let try_bin = |bin: f64| -> Option<Vec<(f64, f64, bool)>> {
        // Match Blender `PACK_MARGIN_SCALED` (and `shelf_pack` in `projections.rs`).
        let pad = margin * 0.4 * bin;
        super::pack::try_pack_maxrects(&sizes, bin, pad, &policy)
    };
    let mut lo = total.sqrt().max(max_dim).max(1e-6);
    let mut hi = (lo * 2.0 + margin * (sizes.len() as f64) * max_dim).max(max_dim * 1.5);
    let mut guard = 0usize;
    while try_bin(hi).is_none() && guard < 32 {
        hi *= 1.5;
        guard += 1;
    }
    let mut best_bin = hi;
    let Some(mut best_pack) = try_bin(hi) else {
        return Err("[CHECK] uv_arrange_islands: could not pack islands".into());
    };
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        if let Some(p) = try_bin(mid) {
            best_bin = mid;
            best_pack = p;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let inv_bin = 1.0 / best_bin.max(1e-9);
    for (idx, island) in islands.iter().enumerate() {
        let (mn, mx) = boxes[idx];
        let isl_w = mx[0] - mn[0];
        let (px, py, rot) = best_pack[idx];
        for &fi in island {
            for uv in mesh.faces[fi].uvs.iter_mut() {
                let lx = uv[0] as f64 - mn[0];
                let ly = uv[1] as f64 - mn[1];
                let (rx, ry) = if rot { (ly, isl_w - lx) } else { (lx, ly) };
                uv[0] = (((px + rx) * inv_bin).clamp(0.0, 1.0)) as f32;
                uv[1] = (((py + ry) * inv_bin).clamp(0.0, 1.0)) as f32;
            }
        }
    }
    Ok(islands.len())
}

/// K-MAT5 Copy Mirrored UVs: copies UVs from source faces to destination
/// faces matched by mirrored vertex positions (axis 0=X, 1=Y, 2=Z plane
/// through the mesh bbox center). Mirrored axis coordinate flips in UV.
pub fn copy_mirrored_uvs(
    mesh: &mut PolyMesh,
    src_faces: &[usize],
    dst_faces: &[usize],
    axis: usize,
) -> Result<usize, String> {
    check_faces(mesh, src_faces)?;
    check_faces(mesh, dst_faces)?;
    if axis > 2 {
        return Err(format!("[CHECK] copy_mirrored_uvs axis {axis} invalid"));
    }
    // Mirror plane center from all verts bbox.
    let mut mn = [f64::INFINITY; 3];
    let mut mx = [f64::NEG_INFINITY; 3];
    for v in &mesh.verts {
        let a = v.to_array();
        for i in 0..3 {
            mn[i] = mn[i].min(a[i]);
            mx[i] = mx[i].max(a[i]);
        }
    }
    let center: [f64; 3] = [(mn[0] + mx[0]) * 0.5, (mn[1] + mx[1]) * 0.5, (mn[2] + mx[2]) * 0.5];
    let mirror_pos = |p: [f64; 3]| -> [f64; 3] {
        let mut q = p;
        q[axis] = 2.0 * center[axis] - p[axis];
        q
    };
    // Destination vertex lookup by rounded position.
    let key = |p: [f64; 3]| -> (i64, i64, i64) {
        (
            (p[0] * 1e4).round() as i64,
            (p[1] * 1e4).round() as i64,
            (p[2] * 1e4).round() as i64,
        )
    };
    let mut vert_by_pos: HashMap<(i64, i64, i64), usize> = HashMap::new();
    for (vi, v) in mesh.verts.iter().enumerate() {
        vert_by_pos.insert(key(v.to_array()), vi);
    }
    // src corner uv by mesh vertex (first occurrence).
    let mut src_uv: HashMap<usize, [f32; 2]> = HashMap::new();
    for &fi in src_faces {
        for (ci, &gv) in mesh.faces[fi].verts.iter().enumerate() {
            src_uv.entry(gv).or_insert(mesh.faces[fi].uvs[ci]);
        }
    }
    let mut written = 0usize;
    for &fi in dst_faces {
        let fverts: Vec<usize> = mesh.faces[fi].verts.iter().copied().collect();
        for (ci, &gv) in fverts.iter().enumerate() {
            let mp = mirror_pos(mesh.verts[gv].to_array());
            if let Some(&svi) = vert_by_pos.get(&key(mp)) {
                if let Some(&uv) = src_uv.get(&svi) {
                    let flip_axis = if axis == 2 { 0 } else { axis };
                    let mut nuv = uv;
                    nuv[flip_axis] = 1.0 - uv[flip_axis];
                    mesh.faces[fi].uvs[ci] = nuv;
                    written += 1;
                }
            }
        }
    }
    Ok(written)
}

/// Clipboard payload for graph-isomorphic UV copy/paste.
#[derive(Debug, Clone)]
pub struct UvClipboard {
    /// Per-face (verts, uvs) in copy order.
    pub faces: Vec<(Vec<usize>, Vec<[f32; 2]>)>,
}

/// K-MAT5 Copy UVs (graph-isomorphic clipboard from `src_faces`).
pub fn copy_uvs_isomorphic(mesh: &PolyMesh, src_faces: &[usize]) -> Result<UvClipboard, String> {
    check_faces(mesh, src_faces)?;
    Ok(UvClipboard {
        faces: src_faces
            .iter()
            .map(|&fi| (mesh.faces[fi].verts.iter().copied().collect(), mesh.faces[fi].uvs.clone()))
            .collect(),
    })
}

/// K-MAT5 Paste UVs isomorphic: BFS-matches clipboard faces onto destination
/// faces by corner count + shared-edge topology; writes matched UVs.
/// K-MAT5 Paste UVs isomorphic: BFS-matches clipboard faces onto destination
/// faces by corner count + shared-edge topology (rotation offsets searched;
/// mirrored winding is not matched — documented). Returns corners written;
/// `[CHECK]` when no isomorphism covers all clipboard faces.
pub fn paste_uvs_isomorphic(
    mesh: &mut PolyMesh,
    dst_faces: &[usize],
    clip: &UvClipboard,
) -> Result<usize, String> {
    check_faces(mesh, dst_faces)?;
    if clip.faces.len() != dst_faces.len() {
        return Err(format!(
            "[CHECK] paste_uvs: clipboard {} faces != destination {} faces",
            clip.faces.len(),
            dst_faces.len()
        ));
    }
    if dst_faces.is_empty() {
        return Ok(0);
    }
    // Mesh-edge -> dst faces (within selection) and clipboard edge -> clip faces.
    let dst_edge: HashMap<(usize, usize), Vec<usize>> = {
        let mut map: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        for &fi in dst_faces {
            let f = &mesh.faces[fi];
            for (a, b) in f.verts.iter().zip(f.verts.iter().skip(1).chain(f.verts.iter().take(1))) {
                let key = if a < b { (*a, *b) } else { (*b, *a) };
                map.entry(key).or_default().push(fi);
            }
        }
        map
    };
    let clip_edge: HashMap<(usize, usize), Vec<usize>> = {
        let mut map: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        for (fi, (verts, _)) in clip.faces.iter().enumerate() {
            for (a, b) in verts.iter().zip(verts.iter().skip(1).chain(verts.iter().take(1))) {
                let key = if a < b { (*a, *b) } else { (*b, *a) };
                map.entry(key).or_default().push(fi);
            }
        }
        map
    };
    // Corner index of mesh vertex `gv` in clip face `cfi` / dst face `dfi`.
    let clip_corner = |cfi: usize, gv: usize| clip.faces[cfi].0.iter().position(|&v| v == gv);
    let dst_corner = |dfi: usize, gv: usize| mesh.faces[dfi].verts.iter().position(|&v| v == gv);

    let root_dst = dst_faces[0];
    let mut solution: Option<HashMap<usize, (usize, usize)>> = None;
    'roots: for root_clip in 0..clip.faces.len() {
        let nc0 = clip.faces[root_clip].0.len();
        if nc0 != mesh.faces[root_dst].verts.len() {
            continue;
        }
        for off in 0..nc0.max(1) {
            // map: clip face -> (dst face, offset) with dst_corner = (clip_corner + offset) % n
            let mut map: HashMap<usize, (usize, usize)> = HashMap::new();
            let mut q: VecDeque<usize> = VecDeque::new();
            map.insert(root_clip, (root_dst, off));
            q.push_back(root_clip);
            let mut ok = true;
            while let Some(cfi) = q.pop_front() {
                let (dfi, _coff) = map[&cfi];
                let nd = mesh.faces[dfi].verts.len();
                let ncl = clip.faces[cfi].0.len();
                if nd != ncl {
                    ok = false;
                    break;
                }
                // For each clip edge with a neighboring clip face:
                for cci in 0..ncl {
                    let ccj = (cci + 1) % ncl;
                    let (ga, gb) = (clip.faces[cfi].0[cci], clip.faces[cfi].0[ccj]);
                    let key = if ga < gb { (ga, gb) } else { (gb, ga) };
                    let Some(cnbrs) = clip_edge.get(&key) else { continue };
                    for &cnb in cnbrs {
                        if cnb == cfi {
                            continue;
                        }
                        // Destination neighbor sharing mesh edge {ga, gb}.
                        let Some(dnbrs) = dst_edge.get(&key) else {
                            ok = false;
                            break;
                        };
                        let Some(&dnb) = dnbrs.iter().find(|&&f| f != dfi) else {
                            ok = false;
                            break;
                        };
                        if clip.faces[cnb].0.len() != mesh.faces[dnb].verts.len() {
                            ok = false;
                            break;
                        }
                        // Offset for cnb: clip corner of ga in cnb maps to
                        // the dst corner holding mesh vertex ga in dnb.
                        let Some(corner_clip_ga) = clip_corner(cnb, ga) else {
                            ok = false;
                            break;
                        };
                        let Some(corner_dst_ga) = dst_corner(dnb, ga) else {
                            ok = false;
                            break;
                        };
                        let n2 = clip.faces[cnb].0.len();
                        let off2 = (corner_dst_ga + n2 - corner_clip_ga) % n2;
                        match map.get(&cnb) {
                            Some(&(ef, eo)) if ef != dnb || eo != off2 => {
                                ok = false;
                                break;
                            }
                            Some(_) => {}
                            None => {
                                map.insert(cnb, (dnb, off2));
                                q.push_back(cnb);
                            }
                        }
                    }
                    if !ok {
                        break;
                    }
                }
                if !ok {
                    break;
                }
            }
            if ok && map.len() == clip.faces.len() {
                solution = Some(map);
                break 'roots;
            }
        }
    }
    let Some(map) = solution else {
        return Err("[CHECK] paste_uvs: no graph-isomorphic mapping found".into());
    };
    let mut written = 0usize;
    for (cfi, (dfi, off)) in &map {
        let (_, cuv) = &clip.faces[*cfi];
        let n = mesh.faces[*dfi].verts.len();
        for ci in 0..n {
            let di = (ci + off) % n;
            mesh.faces[*dfi].uvs[di] = cuv[ci];
            written += 1;
        }
    }
    Ok(written)
}


/// K-MAT5 UV Sculpt Grab: moves corners within `radius_uv` of `center` by
/// `delta` with smooth falloff.
pub fn uv_sculpt_grab(
    mesh: &mut PolyMesh,
    faces: &[usize],
    center: [f64; 2],
    radius_uv: f64,
    delta: [f64; 2],
) -> Result<usize, String> {
    check_faces(mesh, faces)?;
    if !radius_uv.is_finite() || radius_uv <= 0.0 {
        return Err("[CHECK] uv_sculpt_grab radius invalid".into());
    }
    let mut moved = 0usize;
    for &fi in faces {
        for uv in mesh.faces[fi].uvs.iter_mut() {
            let p = [uv[0] as f64, uv[1] as f64];
            let d = (p[0] - center[0]).hypot(p[1] - center[1]);
            if d >= radius_uv {
                continue;
            }
            let t = d / radius_uv;
            let w = 1.0 - t * t * (3.0 - 2.0 * t);
            uv[0] = (p[0] + delta[0] * w) as f32;
            uv[1] = (p[1] + delta[1] * w) as f32;
            moved += 1;
        }
    }
    Ok(moved)
}

/// K-MAT5 UV Sculpt Pinch: pulls corners toward `center` by `strength`.
pub fn uv_sculpt_pinch(
    mesh: &mut PolyMesh,
    faces: &[usize],
    center: [f64; 2],
    radius_uv: f64,
    strength: f64,
) -> Result<usize, String> {
    check_faces(mesh, faces)?;
    if !radius_uv.is_finite() || radius_uv <= 0.0 || !strength.is_finite() {
        return Err("[CHECK] uv_sculpt_pinch params invalid".into());
    }
    let mut moved = 0usize;
    for &fi in faces {
        for uv in mesh.faces[fi].uvs.iter_mut() {
            let p = [uv[0] as f64, uv[1] as f64];
            let d = (p[0] - center[0]).hypot(p[1] - center[1]);
            if d >= radius_uv || d < 1e-12 {
                continue;
            }
            let t = d / radius_uv;
            let w = (1.0 - t * t * (3.0 - 2.0 * t)) * strength.clamp(-1.0, 1.0);
            uv[0] = (p[0] + (center[0] - p[0]) * w) as f32;
            uv[1] = (p[1] + (center[1] - p[1]) * w) as f32;
            moved += 1;
        }
    }
    Ok(moved)
}

/// K-MAT5 UV Sculpt Relax: island-isolated 1-ring Laplacian smoothing of
/// interior UV vertices within `radius_uv` (UV Addendum P1.4). Seam and
/// island-boundary vertices are locked so separate islands sharing a 3D mesh
/// vertex are never pulled toward each other across a UV seam.
pub fn uv_sculpt_relax(
    mesh: &mut PolyMesh,
    faces: &[usize],
    center: [f64; 2],
    radius_uv: f64,
    strength: f64,
) -> Result<usize, String> {
    check_faces(mesh, faces)?;
    if !radius_uv.is_finite() || radius_uv <= 0.0 || !strength.is_finite() {
        return Err("[CHECK] uv_sculpt_relax params invalid".into());
    }
    // Map each face to its UV island so vertices across a seam never interact.
    let all_islands = uv_islands(mesh);
    let mut face_island = vec![usize::MAX; mesh.faces.len()];
    for (iid, isl) in all_islands.iter().enumerate() {
        for &fi in isl {
            face_island[fi] = iid;
        }
    }
    // Group coincident UV corners within the same island into welded UV nodes:
    // key = (island_id, mesh_vertex, quantized_u, quantized_v).
    let qkey = |iid: usize, gv: usize, uv: [f32; 2]| -> (usize, usize, i64, i64) {
        (
            iid,
            gv,
            ((uv[0] as f64) * 1e5).round() as i64,
            ((uv[1] as f64) * 1e5).round() as i64,
        )
    };
    let mut key_to_node: HashMap<(usize, usize, i64, i64), usize> = HashMap::new();
    let mut node_pos: Vec<[f64; 2]> = Vec::new();
    let mut node_corners: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut face_nodes: Vec<Vec<usize>> = Vec::with_capacity(faces.len());
    for &fi in faces {
        let iid = face_island[fi];
        let k = mesh.faces[fi].verts.len();
        let mut fnodes = Vec::with_capacity(k);
        for ci in 0..k {
            let gv = mesh.faces[fi].verts[ci];
            let uv = mesh.faces[fi].uvs[ci];
            let key = qkey(iid, gv, uv);
            let nid = *key_to_node.entry(key).or_insert_with(|| {
                let id = node_pos.len();
                node_pos.push([uv[0] as f64, uv[1] as f64]);
                node_corners.push(Vec::new());
                id
            });
            node_corners[nid].push((fi, ci));
            fnodes.push(nid);
        }
        face_nodes.push(fnodes);
    }
    // Build directed UV edge counts within the selected faces to detect
    // boundary/seam edges (any undirected UV edge with count == 1 is boundary).
    let mut edge_count: HashMap<(usize, usize), usize> = HashMap::new();
    let mut nbrs: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); node_pos.len()];
    for fnodes in &face_nodes {
        let k = fnodes.len();
        for i in 0..k {
            let a = fnodes[i];
            let b = fnodes[(i + 1) % k];
            if a == b {
                continue;
            }
            let ek = if a < b { (a, b) } else { (b, a) };
            *edge_count.entry(ek).or_insert(0) += 1;
            nbrs[a].insert(b);
            nbrs[b].insert(a);
        }
    }
    let mut is_boundary = vec![false; node_pos.len()];
    for (&(a, b), &cnt) in &edge_count {
        if cnt < 2 {
            is_boundary[a] = true;
            is_boundary[b] = true;
        }
    }

    let mut moved = 0usize;
    let s_clamp = strength.clamp(0.0, 1.0);
    for nid in 0..node_pos.len() {
        if is_boundary[nid] || nbrs[nid].is_empty() {
            continue;
        }
        let p = node_pos[nid];
        let d = (p[0] - center[0]).hypot(p[1] - center[1]);
        if d >= radius_uv {
            continue;
        }
        let mut mean = [0.0f64; 2];
        for &nb in &nbrs[nid] {
            mean[0] += node_pos[nb][0];
            mean[1] += node_pos[nb][1];
        }
        let inv = 1.0 / (nbrs[nid].len() as f64);
        mean[0] *= inv;
        mean[1] *= inv;
        let t = d / radius_uv;
        let w = (1.0 - t * t * (3.0 - 2.0 * t)) * s_clamp;
        let new_uv = [
            (p[0] + (mean[0] - p[0]) * w) as f32,
            (p[1] + (mean[1] - p[1]) * w) as f32,
        ];
        for &(fi, ci) in &node_corners[nid] {
            mesh.faces[fi].uvs[ci] = new_uv;
            moved += 1;
        }
    }
    Ok(moved)
}

/// K-MAT5 Select by Winding: faces whose UV signed area has the same sign
/// as the seed face (Blender `UV_OT_select_winding` subset).
pub fn select_by_winding(mesh: &PolyMesh, seed: usize) -> Result<Vec<usize>, String> {
    check_faces(mesh, &[seed])?;
    let sign = |fi: usize| -> i32 {
        let mut a = 0.0f64;
        let uvs = &mesh.faces[fi].uvs;
        for i in 0..uvs.len() {
            let p = uvs[i].map(|x| x as f64);
            let q = uvs[(i + 1) % uvs.len()].map(|x| x as f64);
            a += p[0] * q[1] - q[0] * p[1];
        }
        if a > 1e-12 { 1 } else if a < -1e-12 { -1 } else { 0 }
    };
    let s0 = sign(seed);
    Ok((0..mesh.faces.len()).filter(|&fi| sign(fi) == s0).collect())
}

/// K-MAT5 Select Similar (area): faces whose 3D area is within `ratio`
/// of the seed faces' mean area, like Blender's Similar by Area.
pub fn select_similar_area(mesh: &PolyMesh, seeds: &[usize], ratio: f64) -> Result<Vec<usize>, String> {
    check_faces(mesh, seeds)?;
    if seeds.is_empty() || !ratio.is_finite() || ratio < 1.0 {
        return Err("[CHECK] select_similar_area params invalid".into());
    }
    let mean: f64 = seeds.iter().map(|&fi| mesh.face_area(fi)).sum::<f64>() / seeds.len() as f64;
    if mean <= 1e-18 {
        return Ok(Vec::new());
    }
    Ok((0..mesh.faces.len())
        .filter(|&fi| {
            let a = mesh.face_area(fi);
            a >= mean / ratio && a <= mean * ratio
        })
        .collect())
}

/// K-MAT5 Select Shortest Path: faces along the shortest mesh-edge path
/// between two vertices (Dijkstra over the vertex graph).
pub fn select_shortest_path(mesh: &PolyMesh, from_vert: usize, to_vert: usize) -> Result<Vec<usize>, String> {
    if from_vert >= mesh.verts.len() || to_vert >= mesh.verts.len() {
        return Err("[CHECK] select_shortest_path vertex out of range".into());
    }
    if from_vert == to_vert {
        return Ok(Vec::new());
    }
    // Vertex adjacency with edge lengths + incident faces.
    let mut adj: HashMap<usize, Vec<(usize, f64)>> = HashMap::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        let _ = fi;
        for (a, b) in f.verts.iter().zip(f.verts.iter().skip(1).chain(f.verts.iter().take(1))) {
            let len = (mesh.verts[*b] - mesh.verts[*a]).len().max(1e-9);
            adj.entry(*a).or_default().push((*b, len));
            adj.entry(*b).or_default().push((*a, len));
        }
    }
    let mut dist: HashMap<usize, f64> = HashMap::from([(from_vert, 0.0)]);
    let mut prev: HashMap<usize, usize> = HashMap::new();
    // Simple O(V^2) Dijkstra (deterministic tie-break by vertex id).
    let mut done: BTreeSet<usize> = BTreeSet::new();
    loop {
        let mut best: Option<(f64, usize)> = None;
        for (&v, &d) in &dist {
            if !done.contains(&v) && best.map(|(bd, _)| d < bd).unwrap_or(true) {
                best = Some((d, v));
            }
        }
        let Some((dcur, cur)) = best else { break };
        if cur == to_vert {
            break;
        }
        done.insert(cur);
        if let Some(nbrs) = adj.get(&cur).cloned() {
            for (nb, len) in nbrs {
                let nd = dcur + len;
                if nd < dist.get(&nb).copied().unwrap_or(f64::INFINITY) {
                    dist.insert(nb, nd);
                    prev.insert(nb, cur);
                }
            }
        }
    }
    if !prev.contains_key(&to_vert) && to_vert != from_vert {
        return Err("[CHECK] select_shortest_path: vertices disconnected".into());
    }
    let mut path_verts = vec![to_vert];
    let mut cur = to_vert;
    while cur != from_vert {
        cur = *prev.get(&cur).ok_or("[CHECK] select_shortest_path: broken path")?;
        path_verts.push(cur);
    }
    let path_edges: BTreeSet<(usize, usize)> = path_verts
        .windows(2)
        .map(|w| if w[0] < w[1] { (w[0], w[1]) } else { (w[1], w[0]) })
        .collect();
    let mut faces = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        let hit = f.verts.iter().zip(f.verts.iter().skip(1).chain(f.verts.iter().take(1))).any(|(a, b)| {
            path_edges.contains(&(if a < b { (*a, *b) } else { (*b, *a) }))
        });
        if hit {
            faces.push(fi);
        }
    }
    Ok(faces)
}

/// K-MAT5 Select Overlap: faces whose UV triangles overlap any other
/// face's UV triangles (bbox + triangle intersection test).
pub fn select_overlap(mesh: &PolyMesh) -> Vec<usize> {
    let tris: Vec<([f64; 2], [f64; 2], [f64; 2])> = (0..mesh.faces.len())
        .flat_map(|fi| {
            mesh.triangulate_face_corners(fi).into_iter().map(move |[a, b, c]| {
                let uvs = &mesh.faces[fi].uvs;
                (
                    uvs[a].map(|x| x as f64),
                    uvs[b].map(|x| x as f64),
                    uvs[c].map(|x| x as f64),
                )
            })
        })
        .collect();
    fn bbox(t: &([f64; 2], [f64; 2], [f64; 2])) -> (f64, f64, f64, f64) {
        (
            t.0[0].min(t.1[0]).min(t.2[0]),
            t.0[1].min(t.1[1]).min(t.2[1]),
            t.0[0].max(t.1[0]).max(t.2[0]),
            t.0[1].max(t.1[1]).max(t.2[1]),
        )
    }
    fn tri_overlap(a: &([f64; 2], [f64; 2], [f64; 2]), b: &([f64; 2], [f64; 2], [f64; 2])) -> bool {
        // Separating-axis test for 2D triangles (edges of both).
        let axes = [
            [a.1[1] - a.0[1], a.0[0] - a.1[0]],
            [a.2[1] - a.1[1], a.1[0] - a.2[0]],
            [a.0[1] - a.2[1], a.2[0] - a.0[0]],
            [b.1[1] - b.0[1], b.0[0] - b.1[0]],
            [b.2[1] - b.1[1], b.1[0] - b.2[0]],
            [b.0[1] - b.2[1], b.2[0] - b.0[0]],
        ];
        for ax in axes {
            let ax_len = ax[0].hypot(ax[1]);
            if ax_len <= 1e-12 {
                continue;
            }
            let pa = [
                a.0[0] * ax[0] + a.0[1] * ax[1],
                a.1[0] * ax[0] + a.1[1] * ax[1],
                a.2[0] * ax[0] + a.2[1] * ax[1],
            ];
            let pb = [
                b.0[0] * ax[0] + b.0[1] * ax[1],
                b.1[0] * ax[0] + b.1[1] * ax[1],
                b.2[0] * ax[0] + b.2[1] * ax[1],
            ];
            let amin = pa[0].min(pa[1]).min(pa[2]);
            let amax = pa[0].max(pa[1]).max(pa[2]);
            let bmin = pb[0].min(pb[1]).min(pb[2]);
            let bmax = pb[0].max(pb[1]).max(pb[2]);
            let eps = 1e-5 * ax_len;
            if amax <= bmin + eps || bmax <= amin + eps {
                return false;
            }
        }
        true
    }
    let face_of_tri: Vec<usize> = (0..mesh.faces.len())
        .flat_map(|fi| mesh.triangulate_face_corners(fi).into_iter().map(move |_| fi))
        .collect();
    let boxes: Vec<(f64, f64, f64, f64)> = tris.iter().map(bbox).collect();
    let mut flagged: BTreeSet<usize> = BTreeSet::new();
    for i in 0..tris.len() {
        for j in (i + 1)..tris.len() {
            if face_of_tri[i] == face_of_tri[j] {
                continue;
            }
            let (a, b) = (boxes[i], boxes[j]);
            if a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3 && tri_overlap(&tris[i], &tris[j]) {
                flagged.insert(face_of_tri[i]);
                flagged.insert(face_of_tri[j]);
            }
        }
    }
    flagged.into_iter().collect()
}

/// Per-face UV stretch heatmap colors (Blender overlay: blue = low
/// distortion -> green -> red = high). Metric: singular-value ratio of the
/// per-triangle Jacobian (1.0 = conformal).
pub fn uv_stretch_heatmap(mesh: &PolyMesh) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0f32; 3]; mesh.faces.len()];
    for fi in 0..mesh.faces.len() {
        let f = &mesh.faces[fi];
        if f.uvs.len() != f.verts.len() {
            continue;
        }
        let mut worst = 1.0f64;
        for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
            let (pa, pb, pc) = (
                mesh.verts[f.verts[ca]].to_array(),
                mesh.verts[f.verts[cb]].to_array(),
                mesh.verts[f.verts[cc]].to_array(),
            );
            let (ua, ub, uc) = (
                f.uvs[ca].map(|x| x as f64),
                f.uvs[cb].map(|x| x as f64),
                f.uvs[cc].map(|x| x as f64),
            );
            let a3 = {
                let e1 = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
                let e2 = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
                let cx = e1[1] * e2[2] - e1[2] * e2[1];
                let cy = e1[2] * e2[0] - e1[0] * e2[2];
                let cz = e1[0] * e2[1] - e1[1] * e2[0];
                0.5 * (cx * cx + cy * cy + cz * cz).sqrt()
            };
            let a2 = 0.5 * ((ub[0] - ua[0]) * (uc[1] - ua[1]) - (uc[0] - ua[0]) * (ub[1] - ua[1])).abs();
            if a3 < 1e-12 || a2 < 1e-18 {
                continue;
            }
            let q3 = {
                let e = |p: [f64; 3], q: [f64; 3]| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2);
                (e(pa, pb) + e(pa, pc) + e(pb, pc)) / (4.0 * 3.0f64.sqrt() * a3)
            };
            let q2 = {
                let e = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2);
                (e(ua, ub) + e(ua, uc) + e(ub, uc)) / (4.0 * 3.0f64.sqrt() * a2)
            };
            let ratio = (q2 / q3.max(1e-12)).max(q3 / q2.max(1e-12));
            worst = worst.max(ratio);
        }
        // Map stretch ratio [1..~4+] to blue->green->red.
        let t = ((worst - 1.0) / 2.0).clamp(0.0, 1.0) as f32;
        out[fi] = if t < 0.5 {
            let a = t * 2.0;
            [0.0, a, 1.0 - a * 0.5]
        } else {
            let a = (t - 0.5) * 2.0;
            [a, 1.0 - a, 0.5 * (1.0 - a)]
        };
    }
    out
}

/// Checker texture generator (Blender checker display texture equivalent):
/// `cells x cells` checkerboard of linear RGB texels.
pub fn checker_texture(size: u32, cells: u32, color_a: [f32; 3], color_b: [f32; 3]) -> Vec<[f32; 3]> {
    let cells = cells.max(1);
    let cell = (size / cells).max(1);
    let mut out = Vec::with_capacity((size * size) as usize);
    for y in 0..size {
        for x in 0..size {
            let p = ((x / cell) + (y / cell)) % 2 == 0;
            out.push(if p { color_a } else { color_b });
        }
    }
    out
}

/// K-MAT5 Export UV Layout as SVG (island outlines on a size x size canvas).
pub fn export_uv_layout_svg(mesh: &PolyMesh, size: u32) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{size}\" height=\"{size}\" viewBox=\"0 0 {size} {size}\">\n"
    ));
    s.push_str(&format!("<rect width=\"{size}\" height=\"{size}\" fill=\"#ffffff\"/>\n"));
    for f in &mesh.faces {
        if f.uvs.len() != f.verts.len() || f.uvs.is_empty() {
            continue;
        }
        let pts: Vec<String> = f
            .uvs
            .iter()
            .map(|&[u, v]| format!("{:.2},{:.2}", u * size as f32, (1.0 - v) * size as f32))
            .collect();
        s.push_str(&format!(
            "<polygon points=\"{}\" fill=\"none\" stroke=\"#000000\" stroke-width=\"1\"/>\n",
            pts.join(" ")
        ));
    }
    s.push_str("</svg>\n");
    s
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc.wrapping_neg() & 1));
        }
    }
    crc ^ 0xFFFF_FFFF
}

/// K-MAT5 Export UV Layout as PNG (stored-deflate, no external crates).
pub fn export_uv_layout_png(mesh: &PolyMesh, size: u32) -> Vec<u8> {
    let size = size.max(1) as usize;
    let mut px = vec![255u8; size * size * 4];
    let plot = |px: &mut Vec<u8>, x: i64, y: i64| {
        if x >= 0 && y >= 0 && (x as usize) < size && (y as usize) < size {
            let i = ((y as usize) * size + x as usize) * 4;
            px[i] = 0;
            px[i + 1] = 0;
            px[i + 2] = 0;
            px[i + 3] = 255;
        }
    };
    for f in &mesh.faces {
        if f.uvs.len() != f.verts.len() || f.uvs.len() < 2 {
            continue;
        }
        let pts: Vec<(i64, i64)> = f
            .uvs
            .iter()
            .map(|&[u, v]| {
                (
                    (u * size as f32) as i64,
                    ((1.0 - v) * size as f32) as i64,
                )
            })
            .collect();
        for w in pts.windows(2).chain(std::iter::once(&pts[..])) {
            let (mut x0, mut y0) = w[0];
            let (x1, y1) = w[1];
            let dx = (x1 - x0).abs();
            let dy = -(y1 - y0).abs();
            let sx = if x0 < x1 { 1 } else { -1 };
            let sy = if y0 < y1 { 1 } else { -1 };
            let mut err = dx + dy;
            loop {
                plot(&mut px, x0, y0);
                if x0 == x1 && y0 == y1 {
                    break;
                }
                let e2 = 2 * err;
                if e2 >= dy {
                    err += dy;
                    x0 += sx;
                }
                if e2 <= dx {
                    err += dx;
                    y0 += sy;
                }
            }
        }
    }
    // Build raw scanlines (filter byte 0 per row) and stored-deflate zlib.
    let mut raw = Vec::with_capacity(size * (1 + size * 4));
    for y in 0..size {
        raw.push(0u8);
        raw.extend_from_slice(&px[y * size * 4..(y + 1) * size * 4]);
    }
    let mut zlib: Vec<u8> = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    if chunks.peek().is_none() {
        zlib.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    let mut first = true;
    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        zlib.push(if last { 1 } else { 0 });
        let len = chunk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(chunk);
        first = false;
    }
    let _ = first;
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut png: Vec<u8> = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let chunk = |png: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]| {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        png.extend_from_slice(ty);
        png.extend_from_slice(data);
        let mut crc_data = Vec::with_capacity(4 + data.len());
        crc_data.extend_from_slice(ty);
        crc_data.extend_from_slice(data);
        png.extend_from_slice(&crc32(&crc_data).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(size as u32).to_be_bytes());
    ihdr.extend_from_slice(&(size as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;

    fn test_box() -> PolyMesh {
        let mut m = make_box(2.0, 2.0, 2.0, 1);
        crate::core::uv::unwrap_lscm(&mut m, 66.0, 0.001).unwrap();
        m
    }

    #[test]
    fn uv_rip_island_actually_tears_and_moves_selection() {
        // Addendum UV P0: rip must be mutative. Two quads sharing an edge
        // with continuous UVs form one island; ripping one quad by delta
        // moves only its UVs and splits the island in two.
        let mut mesh = PolyMesh::new();
        for &(x, y) in &[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.0, 1.0), (1.0, 1.0), (2.0, 1.0)] {
            mesh.add_vert(crate::core::math::Vec3::new(x, y, 0.0));
        }
        let mut f0 = crate::mesh::Face::new(smallvec::smallvec![0, 1, 4, 3], 1, 1);
        f0.uvs = vec![[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0]];
        let mut f1 = crate::mesh::Face::new(smallvec::smallvec![1, 2, 5, 4], 1, 1);
        f1.uvs = vec![[0.5, 0.0], [1.0, 0.0], [1.0, 1.0], [0.5, 1.0]];
        mesh.faces.push(f0);
        mesh.faces.push(f1);
        assert_eq!(uv_islands(&mesh).len(), 1, "continuous strip starts as one island");
        let other_before = mesh.faces[1].uvs.clone();
        let boundary = uv_rip_island(&mut mesh, &[0], [0.25, 0.0]).unwrap();
        assert_eq!(boundary, 2, "one shared edge = 2 stitch corners separated");
        assert_eq!(mesh.faces[1].uvs, other_before, "unselected face UVs untouched");
        assert!((mesh.faces[0].uvs[1][0] - 0.75).abs() < 1e-6, "ripped corner moved by delta: {:?}", mesh.faces[0].uvs);
        assert_eq!(uv_islands(&mesh).len(), 2, "rip must actually separate the island");
        // Zero delta still counts the boundary but moves nothing.
        let before = mesh.faces[0].uvs.clone();
        let counted = uv_rip_island(&mut mesh, &[0], [0.0, 0.0]).unwrap();
        assert_eq!(counted, 2);
        assert_eq!(mesh.faces[0].uvs, before);
        // Non-finite delta is rejected.
        assert!(uv_rip_island(&mut mesh, &[0], [f64::NAN, 0.0]).is_err());
    }

    #[test]
    fn kmot_mat5_edit_ops_roundtrip() {
        let mut mesh = test_box();
        let islands = uv_islands(&mesh);
        assert!(islands.len() >= 2, "box unwrap islands: {}", islands.len());
        // Stitch two islands that share a mesh vertex (box corners): any
        // pair sharing a vertex stitches >= 1 point or errors cleanly.
        let mut stitched = 0usize;
        'outer: for a in 0..islands.len() {
            for b in (a + 1)..islands.len() {
                let va: BTreeSet<usize> = islands[a].iter().flat_map(|&fi| mesh.faces[fi].verts.iter().copied()).collect();
                let vb: BTreeSet<usize> = islands[b].iter().flat_map(|&fi| mesh.faces[fi].verts.iter().copied()).collect();
                if !va.is_disjoint(&vb) {
                    stitched = uv_stitch_islands(&mut mesh, &islands[a].clone(), &islands[b].clone()).unwrap();
                    break 'outer;
                }
            }
        }
        assert!(stitched >= 1, "adjacent box islands must stitch");
        // Weld with 0 tolerance merges only already-equal corners.
        let all_faces: Vec<usize> = (0..mesh.faces.len()).collect();
        let welded = uv_weld(&mut mesh, &all_faces, 0.0).unwrap();
        assert!(welded < mesh.faces.len() * 4);
        // Align X collapses all selected u to the first corner's u.
        let first_u = mesh.faces[0].uvs[0][0];
        uv_align(&mut mesh, &[0], UvAlignMode::X, UvAlignPosition::Corner).unwrap();
        assert!(mesh.faces[0].uvs.iter().all(|uv| uv[0] == first_u));
        // Rip boundary count > 0 for a partial selection (delta 0 = count only).
        let rip = uv_rip_island(&mut mesh, &[0], [0.0, 0.0]).unwrap();
        assert!(rip >= 2, "single face rip boundary: {rip}");
        // Arrange keeps UVs finite.
        uv_arrange_islands(&mut mesh, 0.001).unwrap();
        assert!(mesh.faces.iter().flat_map(|f| f.uvs.iter()).all(|uv| uv.iter().all(|c| c.is_finite())));
        // Sculpt grab moves corners near center.
        let before = mesh.faces[0].uvs[0];
        uv_sculpt_grab(&mut mesh, &[0], [before[0] as f64, before[1] as f64], 0.5, [0.1, 0.0]).unwrap();
        assert!(mesh.faces[0].uvs[0][0] > before[0], "grab must move the corner");
        // Heatmap + checker + exports produce sane payloads.
        let heat = uv_stretch_heatmap(&mesh);
        assert_eq!(heat.len(), mesh.faces.len());
        let checker = checker_texture(8, 2, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        assert_eq!(checker.len(), 64);
        assert_eq!(checker[0], [1.0, 0.0, 0.0]);
        assert_eq!(checker[4], [0.0, 0.0, 1.0]);
        let svg = export_uv_layout_svg(&mesh, 128);
        assert!(svg.starts_with("<svg") && svg.contains("<polygon"));
        let png = export_uv_layout_png(&mesh, 64);
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10], "PNG magic");
        assert_eq!(&png[12..16], b"IHDR");
    }

    #[test]
    fn kmot_mat5_copy_paste_isomorphic_and_selections() {
        let mut mesh = test_box();
        let all: Vec<usize> = (0..mesh.faces.len()).collect();
        let clip = copy_uvs_isomorphic(&mesh, &all).unwrap();
        // Scramble one face, paste back isomorphically (identity topology).
        let orig = mesh.faces[0].uvs.clone();
        for uv in mesh.faces[0].uvs.iter_mut() {
            *uv = [0.13, 0.87];
        }
        let written = paste_uvs_isomorphic(&mut mesh, &all, &clip).unwrap();
        assert_eq!(written, mesh.faces.iter().map(|f| f.verts.len()).sum::<usize>());
        // Corner 0 restored to a value from the original set (rotation may differ).
        assert!(orig.contains(&mesh.faces[0].uvs[0]), "paste must restore original UVs");
        // Selections.
        let winding = select_by_winding(&mesh, 0).unwrap();
        assert!(winding.contains(&0) && !winding.is_empty());
        let similar = select_similar_area(&mesh, &[0], 1.5).unwrap();
        assert!(similar.contains(&0));
        let path = select_shortest_path(&mesh, mesh.faces[0].verts[0], mesh.faces[0].verts[1]).unwrap();
        assert!(path.contains(&0), "shortest path includes the shared face");
        let overlap = select_overlap(&mesh);
        assert!(overlap.iter().all(|&fi| fi < mesh.faces.len()));
    }

    #[test]
    fn uv_arrange_islands_maxrects_packs_in_unit_square_without_overlap() {
        // UV Addendum P1.2: 4 elongated rectangular islands (aspect 4:1)
        // overlapping initially; MaxRects + 90-deg rotation must pack them into
        // [0, 1]^2 with zero overlap.
        let mut mesh = PolyMesh::new();
        for k in 0..4 {
            let b = k * 4;
            let z = k as f64;
            mesh.add_vert(crate::core::math::Vec3::new(0.0, 0.0, z));
            mesh.add_vert(crate::core::math::Vec3::new(4.0, 0.0, z));
            mesh.add_vert(crate::core::math::Vec3::new(4.0, 1.0, z));
            mesh.add_vert(crate::core::math::Vec3::new(0.0, 1.0, z));
            let mut f = crate::mesh::Face::new(smallvec::smallvec![b, b + 1, b + 2, b + 3], 1, 1);
            f.uvs = vec![[0.0, 0.0], [0.8, 0.0], [0.8, 0.2], [0.0, 0.2]];
            mesh.faces.push(f);
        }
        assert!(!select_overlap(&mesh).is_empty(), "islands start stacked/overlapping");
        let n = uv_arrange_islands(&mut mesh, 0.02).expect("arrange islands");
        assert_eq!(n, 4);
        assert!(select_overlap(&mesh).is_empty(), "arranged islands must have 0 overlap");
        for f in &mesh.faces {
            for uv in &f.uvs {
                assert!(uv[0] >= -1e-6 && uv[0] <= 1.0 + 1e-6 && uv[1] >= -1e-6 && uv[1] <= 1.0 + 1e-6);
            }
        }
    }

    #[test]
    fn uv_weld_respects_seam_distance_and_stitch_handles_mismatched_islands() {
        // UV Addendum P1.3: two quads sharing a 3D edge [1, 4], placed on
        // separate UV islands 0.4 apart. Weld with tolerance 0.05 must NOT
        // collapse the seam; stitch must join them into 1 island.
        let mut mesh = PolyMesh::new();
        for &(x, y) in &[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.0, 1.0), (1.0, 1.0), (2.0, 1.0)] {
            mesh.add_vert(crate::core::math::Vec3::new(x, y, 0.0));
        }
        let mut f0 = crate::mesh::Face::new(smallvec::smallvec![0, 1, 4, 3], 1, 1);
        f0.uvs = vec![[0.0, 0.0], [0.2, 0.0], [0.2, 0.2], [0.0, 0.2]];
        let mut f1 = crate::mesh::Face::new(smallvec::smallvec![1, 2, 5, 4], 1, 1);
        f1.uvs = vec![[0.6, 0.0], [0.8, 0.0], [0.8, 0.2], [0.6, 0.2]];
        mesh.faces.push(f0);
        mesh.faces.push(f1);
        assert_eq!(uv_islands(&mesh).len(), 2);
        let merged_tight = uv_weld(&mut mesh, &[0, 1], 0.05).unwrap();
        assert_eq!(merged_tight, 0, "tight weld must not bridge distant UV seam");
        assert_eq!(uv_islands(&mesh).len(), 2);
        let stitched = uv_stitch_islands(&mut mesh, &[0], &[1]).unwrap();
        assert_eq!(stitched, 2);
        assert_eq!(uv_islands(&mesh).len(), 1, "stitch must unite the seam into 1 island");
    }

    #[test]
    fn uv_sculpt_relax_relaxes_interior_without_pulling_across_seams() {
        // UV Addendum P1.4: a 2x2 quad grid island (9 verts, center v4 perturbed
        // to [0.32, 0.32] instead of [0.25, 0.25]) PLUS a separate second island
        // sharing 3D boundary vertex v2 on a far-away UV region [0.7..0.9].
        // Relax must move interior v4 toward [0.25, 0.25] while leaving seam
        // corners on both islands untouched.
        let mut mesh = PolyMesh::new();
        for iy in 0..3 {
            for ix in 0..3 {
                mesh.add_vert(crate::core::math::Vec3::new(ix as f64, iy as f64, 0.0));
            }
        }
        // 3 extra verts for a second island sharing 3D vertex 2.
        mesh.add_vert(crate::core::math::Vec3::new(3.0, 0.0, 0.0)); // 9
        mesh.add_vert(crate::core::math::Vec3::new(3.0, 1.0, 0.0)); // 10
        mesh.add_vert(crate::core::math::Vec3::new(2.0, 1.0, 0.0)); // 11
        let uv_for = |vi: usize| -> [f32; 2] {
            if vi == 4 {
                [0.32, 0.32] // perturbed interior UV vertex
            } else {
                [(vi % 3) as f32 * 0.25, (vi / 3) as f32 * 0.25]
            }
        };
        for &(a, b, c, d) in &[(0, 1, 4, 3), (1, 2, 5, 4), (3, 4, 7, 6), (4, 5, 8, 7)] {
            let mut f = crate::mesh::Face::new(smallvec::smallvec![a, b, c, d], 1, 1);
            f.uvs = vec![uv_for(a), uv_for(b), uv_for(c), uv_for(d)];
            mesh.faces.push(f);
        }
        // Second island sharing 3D vertex 2 at distant UV [0.75, 0.0].
        let mut f_sep = crate::mesh::Face::new(smallvec::smallvec![2, 9, 10, 11], 1, 1);
        f_sep.uvs = vec![[0.75, 0.0], [0.95, 0.0], [0.95, 0.20], [0.75, 0.20]];
        mesh.faces.push(f_sep);

        let seam_uv_isl1_before = mesh.faces[1].uvs[1];
        let seam_uv_isl2_before = mesh.faces[4].uvs[0];
        let all: Vec<usize> = (0..mesh.faces.len()).collect();
        let moved = uv_sculpt_relax(&mut mesh, &all, [0.32, 0.32], 1.0, 1.0).unwrap();
        assert_eq!(moved, 4, "all 4 incident corners of interior vertex 4 must relax together");
        let relaxed = mesh.faces[0].uvs[2];
        assert!(
            (relaxed[0] - 0.25).abs() < 1e-4 && (relaxed[1] - 0.25).abs() < 1e-4,
            "interior vertex must relax to 1-ring centroid [0.25, 0.25], got {relaxed:?}"
        );
        assert_eq!(
            mesh.faces[1].uvs[1], seam_uv_isl1_before,
            "island 1 seam corner must not be pulled toward island 2"
        );
        assert_eq!(
            mesh.faces[4].uvs[0], seam_uv_isl2_before,
            "island 2 seam corner must not be pulled toward island 1"
        );
    }
}
