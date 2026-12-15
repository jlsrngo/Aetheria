//! Adaptive UV unwrap & pack (print-prep adapter).
//!
//! GEO-04 delegation: the canonical unwrap/pack algorithm lives in
//! `core/geometry` (`geometry::core::uv::unwrap_lscm`: dihedral chart
//! segmentation + LSCM/ARAP + policy-guided MaxRects packing). This
//! crate's former vendored policy-scored packer (and its `uv_policy`
//! micro-MLP module, which only served it) was retired;
//! `unwrap_and_pack_uvs` here converts `Mesh` <-> `PolyMesh` and
//! delegates. The K-MAT3 island utilities below (island grouping,
//! average-islands-scale, texel density, UDIM shift, overlap counting)
//! operate directly on this crate's per-triangle UVs and are retained.
//!
//! Report mapping: `coverage` is geometry's atlas utilization,
//! `texel_cv` its texel-density coefficient of variation, and
//! `overlapping_charts` is measured on the returned UVs with
//! `overlapping_island_pairs`. On delegation failure the mesh UVs are
//! cleared and a zero report returned.

use std::collections::{HashMap, VecDeque};
use crate::math::Vec2;
use crate::mesh::{Mesh, UvReport};

/// Unwrap and pack UVs by delegating to geometry's canonical
/// `unwrap_lscm` pipeline (angle-based chart segmentation, LSCM/ARAP
/// flattening, MaxRects atlas packing with the given margin).
pub fn unwrap_and_pack_uvs(mesh: &mut Mesh, max_angle_deg: f64, margin: f64) -> UvReport {
    let zero = UvReport { charts: 0, coverage: 0.0, overlapping_charts: 0, texel_cv: 0.0 };
    if mesh.tris.is_empty() || mesh.verts.is_empty() || !max_angle_deg.is_finite() {
        mesh.uvs.clear();
        return zero;
    }
    let mut poly = geometry::core::mesh::PolyMesh::new();
    for v in &mesh.verts {
        poly.add_vert(geometry::core::math::Vec3::new(v.x, v.y, v.z));
    }
    // PolyMesh face index -> original Mesh triangle index.
    let mut tri_map: Vec<usize> = Vec::new();
    for (ti, &t) in mesh.tris.iter().enumerate() {
        if t.iter().any(|&i| i >= mesh.verts.len()) || t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            continue;
        }
        poly.add_face(t.iter().copied().collect::<Vec<usize>>(), 0, Some("uv_delegate_input"));
        tri_map.push(ti);
    }
    if poly.faces.is_empty() {
        mesh.uvs.clear();
        return zero;
    }
    match geometry::core::uv::unwrap_lscm(&mut poly, max_angle_deg, margin as f32) {
        Ok(stats) => {
            let mut uvs = vec![[Vec2::ZERO; 3]; mesh.tris.len()];
            for (fi, face) in poly.faces.iter().enumerate() {
                let Some(&ti) = tri_map.get(fi) else { continue };
                if face.uvs.len() == 3 {
                    for k in 0..3 {
                        uvs[ti][k] = Vec2::new(face.uvs[k][0] as f64, face.uvs[k][1] as f64);
                    }
                }
            }
            mesh.uvs = uvs;
            let overlapping_charts = overlapping_island_pairs(mesh);
            UvReport {
                charts: stats.charts,
                coverage: stats.utilization,
                overlapping_charts,
                texel_cv: stats.texel_cv,
            }
        }
        Err(_) => {
            mesh.uvs.clear();
            zero
        }
    }
}

pub fn build_edge_tris(mesh: &Mesh) -> HashMap<(usize, usize), Vec<usize>> {
    let mut edge_tris: HashMap<(usize, usize), Vec<usize>> = HashMap::with_capacity(mesh.tris.len() * 2);
    for (ti, &t) in mesh.tris.iter().enumerate() {
        for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let key = if u < v { (u, v) } else { (v, u) };
            edge_tris.entry(key).or_default().push(ti);
        }
    }
    edge_tris
}

/// Groups triangle indices into UV islands: face-edge-connected tris whose
/// shared-edge UV coordinates agree (continuity across the seam).
pub fn uv_island_tris(mesh: &Mesh) -> Vec<Vec<usize>> {
    let n = mesh.tris.len();
    let edge_tris = build_edge_tris(mesh);
    let uv_of = |ti: usize, gv: usize| -> Option<Vec2> {
        mesh.tris[ti].iter().position(|&v| v == gv).map(|ci| mesh.uvs[ti][ci])
    };
    let mut seen = vec![false; n];
    let mut islands = Vec::new();
    let mut q: VecDeque<usize> = VecDeque::new();
    for start in 0..n {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        q.push_back(start);
        let mut island = Vec::new();
        while let Some(ti) = q.pop_front() {
            island.push(ti);
            let t = mesh.tris[ti];
            for &(a, b) in &[(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let key = if a < b { (a, b) } else { (b, a) };
                let Some(nbrs) = edge_tris.get(&key) else { continue };
                for &nb in nbrs {
                    if nb == ti || seen[nb] {
                        continue;
                    }
                    let continuous = [(a, 0), (b, 1)].iter().all(|&(gv, _)| {
                        match (uv_of(ti, gv), uv_of(nb, gv)) {
                            (Some(p), Some(r)) => (p.x - r.x).abs() < 1e-6 && (p.y - r.y).abs() < 1e-6,
                            _ => false,
                        }
                    });
                    if continuous {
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

fn island_scales(mesh: &Mesh, islands: &[Vec<usize>]) -> Vec<(f64, f64, Vec2)> {
    // (area3d, uv_area, centroid) per island.
    islands
        .iter()
        .map(|island| {
            let mut a3 = 0.0f64;
            let mut auv = 0.0f64;
            let mut cen = Vec2::ZERO;
            for &ti in island {
                a3 += mesh.tri_area(mesh.tris[ti]).max(0.0);
                let t = mesh.uvs[ti];
                auv += 0.5
                    * ((t[1].x - t[0].x) * (t[2].y - t[0].y) - (t[1].y - t[0].y) * (t[2].x - t[0].x)).abs();
                for p in t {
                    cen.x += p.x;
                    cen.y += p.y;
                }
            }
            let cnt = (island.len() * 3).max(1) as f64;
            (a3, auv, Vec2::new(cen.x / cnt, cen.y / cnt))
        })
        .collect()
}

/// K-MAT3 Average Islands Scale (Blender `UV_OT_average_islands_scale`):
/// scales every island about its centroid so all islands share the
/// area-weighted mean texel scale. Returns the mean scale applied
/// (sqrt(uv_area/area3d) units). Repack afterwards to resolve overlaps.
pub fn average_islands_scale(mesh: &mut Mesh) -> f64 {
    let islands = uv_island_tris(mesh);
    let stats = island_scales(mesh, &islands);
    let (mut wsum, mut ssum) = (0.0f64, 0.0f64);
    for (a3, auv, _) in &stats {
        if *a3 > 1e-12 && *auv > 1e-18 {
            wsum += a3;
            ssum += a3 * (auv / a3).sqrt();
        }
    }
    if wsum <= 1e-12 {
        return 0.0;
    }
    let target = ssum / wsum;
    for (island, (a3, auv, cen)) in islands.iter().zip(stats.iter()) {
        if *a3 <= 1e-12 || *auv <= 1e-18 {
            continue;
        }
        let cur = (auv / a3).sqrt();
        let f = target / cur.max(1e-12);
        if (f - 1.0).abs() < 1e-9 {
            continue;
        }
        for &ti in island {
            for uv in mesh.uvs[ti].iter_mut() {
                uv.x = cen.x + (uv.x - cen.x) * f;
                uv.y = cen.y + (uv.y - cen.y) * f;
            }
        }
    }
    target
}

/// K-MAT3 texel density in pixels per metre for an atlas of `texture_px`.
pub fn texel_density(mesh: &Mesh, texture_px: f64) -> f64 {
    let islands = uv_island_tris(mesh);
    let stats = island_scales(mesh, &islands);
    let (mut a3_tot, mut auv_tot) = (0.0f64, 0.0f64);
    for (a3, auv, _) in &stats {
        a3_tot += a3;
        auv_tot += auv;
    }
    if a3_tot <= 1e-12 {
        return 0.0;
    }
    (auv_tot / a3_tot).sqrt() * texture_px
}

/// K-MAT3 set texel density: scales each island about its centroid to the
/// target density (px/m at `texture_px`). Repack afterwards.
pub fn set_texel_density(mesh: &mut Mesh, target_px_per_m: f64, texture_px: f64) {
    if target_px_per_m <= 0.0 || texture_px <= 0.0 {
        return;
    }
    let islands = uv_island_tris(mesh);
    let stats = island_scales(mesh, &islands);
    for (island, (a3, auv, cen)) in islands.iter().zip(stats.iter()) {
        if *a3 <= 1e-12 || *auv <= 1e-18 {
            continue;
        }
        let cur = (auv / a3).sqrt() * texture_px;
        let f = target_px_per_m / cur.max(1e-12);
        if (f - 1.0).abs() < 1e-9 {
            continue;
        }
        for &ti in island {
            for uv in mesh.uvs[ti].iter_mut() {
                uv.x = cen.x + (uv.x - cen.x) * f;
                uv.y = cen.y + (uv.y - cen.y) * f;
            }
        }
    }
}

/// K-MAT3 UDIM offset: shifts all UVs into the given UDIM tile
/// (`1001 + floor(u) + floor(v)*10` targeting, Blender `setUDIMOffset`).
pub fn shift_uvs_to_udim_tile(mesh: &mut Mesh, tile: u32) {
    let d = tile as i32 - 1001;
    let (tu, tv) = (d.rem_euclid(10) as f64, d.div_euclid(10) as f64);
    for t in mesh.uvs.iter_mut() {
        for uv in t.iter_mut() {
            uv.x += tu;
            uv.y += tv;
        }
    }
}

/// Counts UV island pairs whose bounding boxes overlap (pack diagnostics;
/// Blender's "Merge Overlapping" target detection).
pub fn overlapping_island_pairs(mesh: &Mesh) -> usize {
    let islands = uv_island_tris(mesh);
    let mut boxes: Vec<(f64, f64, f64, f64)> = Vec::with_capacity(islands.len());
    for island in &islands {
        let (mut mnx, mut mny, mut mxx, mut mxy) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for &ti in island {
            for p in mesh.uvs[ti] {
                mnx = mnx.min(p.x);
                mny = mny.min(p.y);
                mxx = mxx.max(p.x);
                mxy = mxy.max(p.y);
            }
        }
        boxes.push((mnx, mny, mxx, mxy));
    }
    let mut count = 0usize;
    for i in 0..boxes.len() {
        for j in (i + 1)..boxes.len() {
            let (a, b) = (boxes[i], boxes[j]);
            if a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3 {
                count += 1;
            }
        }
    }
    count
}

#[cfg(test)]
mod island_tests {
    use super::*;

    #[test]
    fn kmot_mat3_average_scale_and_texel_density() {
        use crate::math::Vec3;
        use crate::mesh::Mesh;
        // Two disjoint triangles: A at correct density, B at 4x uv scale.
        let mut mesh = Mesh::new("density_test");
        mesh.verts = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(3.0, 1.0, 0.0),
        ];
        mesh.tris = vec![[0, 1, 2], [3, 4, 5]];
        mesh.uvs = vec![
            [Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)],
            [Vec2::new(0.0, 0.0), Vec2::new(4.0, 0.0), Vec2::new(0.0, 4.0)],
        ];
        let before = texel_density(&mesh, 1024.0);
        // Equal areas: densities are 1024 and 4096 px/m, mean sqrt-mean > 1024.
        assert!(before > 1500.0, "mixed density before averaging: {before}");
        average_islands_scale(&mut mesh);
        let after = texel_density(&mesh, 1024.0);
        // After averaging both islands share one density (~2560 px/m area-weighted of uv/area ratios).
        assert!((900.0..3000.0).contains(&after), "averaged density: {after}");
        let islands = uv_island_tris(&mesh);
        assert_eq!(islands.len(), 2);
        let scales: Vec<f64> = islands
            .iter()
            .map(|isl| {
                let ti = isl[0];
                let (a3, auv, _) = island_scales(&mesh, &vec![vec![ti]])[0];
                (auv / a3).sqrt()
            })
            .collect();
        assert!(
            (scales[0] - scales[1]).abs() < 0.05 * scales[0].max(scales[1]),
            "island scales must equalize: {scales:?}"
        );
        set_texel_density(&mut mesh, 512.0, 1024.0);
        let set_density = texel_density(&mesh, 1024.0);
        assert!((set_density - 512.0).abs() < 20.0, "set density must hit 512: {set_density}");
        shift_uvs_to_udim_tile(&mut mesh, 1003);
        assert!(mesh.uvs.iter().flat_map(|t| t.iter()).all(|p| p.x >= 2.0));
        // Centroid-scaled islands remain disjoint (0 overlapping pairs), and overlapping them yields 1.
        assert_eq!(overlapping_island_pairs(&mesh), 0);
        mesh.uvs[1] = mesh.uvs[0];
        assert_eq!(overlapping_island_pairs(&mesh), 1);
    }

}
