//! Pure-Rust Deterministic Multi-View Visual Hull 3D Reconstruction (`visual_hull.rs`).
//!
//! Tier 2 non-AI path (`RASTER-TO-360-RESEARCH.md §5.1, §9.1 F3`): carves a watertight 3D voxel
//! silhouette intersection across 2..=12 directional orthographic views (`front`, `side`, `back`,
//! `3/4`, etc.), surfaces via Naive Surface Nets, and builds a normal-projected multi-view UV
//! texture atlas so back/side faces sample their actual back/side views instead of mirroring front.

use crate::camera_fit::camera_basis_from_yaw_pitch;
use crate::mesh::{MeshData, Vertex};
use crate::sdf_extrude::{
    bilinear_sample_sdf, compute_2d_alpha_sdf, dilate_opaque_rgb_solid, emit_surface_nets_quad,
    field_gradient, mesh_to_textured_glb, prepare_keyed_cropped_rgba_with_offset, CORNERS, EDGES,
    MAX_GRID_POINTS,
};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct VisualHullView {
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub centerline_x_norm: Option<f32>,
}

#[derive(Debug, Clone)]
pub struct VisualHullOptions {
    pub voxel_size: f32,
    pub world_height_m: f32,
    pub atlas_tile_height: u32,
    pub auto_mirror: bool,
}

impl Default for VisualHullOptions {
    fn default() -> Self {
        Self {
            voxel_size: 0.026,
            world_height_m: 1.60,
            atlas_tile_height: 384,
            auto_mirror: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualHullViewIoU {
    pub angle_deg: f32,
    pub mirrored: bool,
    pub iou: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualHullQaReport {
    pub view_count: usize,
    pub auto_mirrored_angles: Vec<f32>,
    pub mean_silhouette_iou: f32,
    pub min_silhouette_iou: f32,
    pub per_view: Vec<VisualHullViewIoU>,
}

struct PreparedView {
    cw: u32,
    ch: u32,
    crop_rgba: Vec<u8>,
    sdf_px: Vec<f32>,
    right: Vec3,
    up: Vec3,
    view_dir: Vec3,
    world_w: f32,
    px_to_m: f32,
    center_u_norm: f32,
    yaw_deg: f32,
}

fn mirror_rgba_horizontal(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let wu = w as usize;
    let hu = h as usize;
    let mut out = vec![0u8; wu * hu * 4];
    for y in 0..hu {
        for x in 0..wu {
            let s = (y * wu + (wu - 1 - x)) * 4;
            let d = (y * wu + x) * 4;
            out[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
        }
    }
    out
}

fn angle_diff_deg(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// Fills missing opposite-side angles (`225/270/315` etc.) by horizontally mirroring
/// views in `5..175` deg when no explicit views exist in `185..355` deg.
pub fn expand_views_with_auto_mirror(views: &[VisualHullView]) -> (Vec<VisualHullView>, Vec<f32>) {
    let mut out = views.to_vec();
    let has_back_half = views.iter().any(|v| {
        let y = v.yaw_deg.rem_euclid(360.0);
        y > 185.0 && y < 355.0
    });
    if has_back_half {
        return (out, Vec::new());
    }
    let mut mirrored_angles = Vec::new();
    for v in views {
        if out.len() >= 12 {
            break;
        }
        let y = v.yaw_deg.rem_euclid(360.0);
        if y <= 5.0 || y >= 175.0 {
            continue;
        }
        let target_yaw = (360.0 - y).rem_euclid(360.0);
        if out.iter().any(|e| angle_diff_deg(e.yaw_deg, target_yaw) < 8.0) {
            continue;
        }
        out.push(VisualHullView {
            yaw_deg: target_yaw,
            pitch_deg: v.pitch_deg,
            width: v.width,
            height: v.height,
            rgba: mirror_rgba_horizontal(v.width, v.height, &v.rgba),
            centerline_x_norm: v.centerline_x_norm.map(|c| (1.0 - c).clamp(0.1, 0.9)),
        });
        mirrored_angles.push(target_yaw);
    }
    (out, mirrored_angles)
}

fn bilinear_resize_rgba(src_w: u32, src_h: u32, src: &[u8], dst_w: u32, dst_h: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    let swu = src_w as usize;
    let shu = src_h as usize;
    for y in 0..dst_h {
        let fy = ((y as f32 + 0.5) * (src_h as f32 / dst_h as f32) - 0.5).clamp(0.0, (shu - 1) as f32);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(shu - 1);
        let ty = fy - y0 as f32;
        for x in 0..dst_w {
            let fx = ((x as f32 + 0.5) * (src_w as f32 / dst_w as f32) - 0.5).clamp(0.0, (swu - 1) as f32);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(swu - 1);
            let tx = fx - x0 as f32;
            let i00 = (y0 * swu + x0) * 4;
            let i10 = (y0 * swu + x1) * 4;
            let i01 = (y1 * swu + x0) * 4;
            let i11 = (y1 * swu + x1) * 4;
            let d = ((y as usize) * (dst_w as usize) + (x as usize)) * 4;
            for c in 0..4 {
                let top = src[i00 + c] as f32 + (src[i10 + c] as f32 - src[i00 + c] as f32) * tx;
                let bot = src[i01 + c] as f32 + (src[i11 + c] as f32 - src[i01 + c] as f32) * tx;
                out[d + c] = (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

fn prepare_hull_views(views: &[VisualHullView], world_h: f32) -> Result<(Vec<PreparedView>, f32), String> {
    let mut prep = Vec::with_capacity(views.len());
    let mut max_half_r = 0.25f32;

    for (vi, v) in views.iter().enumerate() {
        let (cw, ch, crop_x0, mut crop_rgba) =
            prepare_keyed_cropped_rgba_with_offset(v.width, v.height, &v.rgba)
                .map_err(|e| format!("View #{vi} (yaw {}): {e}", v.yaw_deg))?;
        let (sdf_px, _) = compute_2d_alpha_sdf(cw as usize, ch as usize, &crop_rgba);
        dilate_opaque_rgb_solid(cw as usize, ch as usize, &mut crop_rgba, 16);
        let px_to_m = world_h / (ch as f32).max(1.0);
        let world_w = (cw as f32) * px_to_m;
        let center_u_norm = match v.centerline_x_norm {
            Some(c_norm) => {
                let c_src_px = c_norm * (v.width as f32);
                ((c_src_px - crop_x0 as f32) / (cw as f32).max(1.0)).clamp(0.15, 0.85)
            }
            None => 0.5,
        };
        max_half_r = max_half_r
            .max(world_w * center_u_norm)
            .max(world_w * (1.0 - center_u_norm));
        let (right, up, fwd) = camera_basis_from_yaw_pitch(v.yaw_deg, v.pitch_deg);
        let view_dir = (-fwd).normalize_or_zero();
        prep.push(PreparedView {
            cw,
            ch,
            crop_rgba,
            sdf_px,
            right,
            up,
            view_dir,
            world_w,
            px_to_m,
            center_u_norm,
            yaw_deg: v.yaw_deg,
        });
    }
    Ok((prep, max_half_r))
}

/// Reconstructs a watertight textured `MeshData` + packed multi-view texture atlas (`atlas_w, atlas_h, atlas_rgba`)
/// from 2..=12 calibrated directional raster views via pure-Rust Visual Hull SDF intersection.
pub fn reconstruct_visual_hull(
    views: &[VisualHullView],
    options: &VisualHullOptions,
) -> Result<(MeshData, u32, u32, Vec<u8>), String> {
    let (expanded_views, _) = if options.auto_mirror {
        expand_views_with_auto_mirror(views)
    } else {
        (views.to_vec(), Vec::new())
    };
    if expanded_views.len() < 2 {
        return Err("[PERIKSA] visual_hull memerlukan minimal 2 gambar view arah berbeda (mis. front + side atau front + side + back).".into());
    }
    if expanded_views.len() > 12 {
        return Err("[PERIKSA] visual_hull mendukung maksimal 12 views.".into());
    }
    let world_h = options.world_height_m.clamp(0.4, 4.0);
    let (prep, max_half_r) = prepare_hull_views(&expanded_views, world_h)?;

    let bound_r = (max_half_r * 1.35).max(world_h * 0.48);
    let margin = 0.08f32;
    let center = Vec3::new(0.0, world_h * 0.5, 0.0);
    let min_pt = Vec3::new(-bound_r - margin, -margin, -bound_r - margin);
    let max_pt = Vec3::new(bound_r + margin, world_h + margin, bound_r + margin);

    let mut pitch = options.voxel_size.clamp(0.018, 0.08);
    let dims = loop {
        let d = [
            ((max_pt.x - min_pt.x) / pitch).ceil() as usize + 1,
            ((max_pt.y - min_pt.y) / pitch).ceil() as usize + 1,
            ((max_pt.z - min_pt.z) / pitch).ceil() as usize + 1,
        ];
        if d.iter().product::<usize>() <= MAX_GRID_POINTS {
            break d;
        }
        pitch *= (d.iter().product::<usize>() as f64 / MAX_GRID_POINTS as f64).cbrt() as f32 * 1.005;
    };

    let at = |x: usize, y: usize, z: usize| -> Vec3 {
        min_pt + Vec3::new(x as f32, y as f32, z as f32) * pitch
    };
    let index = |x: usize, y: usize, z: usize| (z * dims[1] + y) * dims[0] + x;
    let mut field = vec![0.0f32; dims.iter().product()];

    for z in 0..dims[2] {
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                let p = at(x, y, z);
                let rel = p - center;
                let mut d_hull = (-p.y).max(p.y - world_h);
                for vw in &prep {
                    let u = (rel.dot(vw.right) / vw.world_w.max(1e-5)) + vw.center_u_norm;
                    let v_top = 0.5 - (rel.dot(vw.up) / world_h);
                    let d_view =
                        bilinear_sample_sdf(&vw.sdf_px, vw.cw as usize, vw.ch as usize, u, v_top)
                            * vw.px_to_m;
                    d_hull = d_hull.max(d_view);
                }
                field[index(x, y, z)] = d_hull;
            }
        }
    }

    let sample = |x: usize, y: usize, z: usize| field[index(x, y, z)];
    let mut cell_map = vec![u32::MAX; (dims[0] - 1) * (dims[1] - 1) * (dims[2] - 1)];
    let ci = |x: usize, y: usize, z: usize| (z * (dims[1] - 1) + y) * (dims[0] - 1) + x;
    let mut raw_mesh = MeshData {
        vertices: Vec::new(),
        indices: Vec::new(),
    };

    for z in 0..dims[2] - 1 {
        for y in 0..dims[1] - 1 {
            for x in 0..dims[0] - 1 {
                let vals = CORNERS.map(|c| sample(x + c[0], y + c[1], z + c[2]));
                if vals.iter().all(|v| *v >= 0.0) || vals.iter().all(|v| *v < 0.0) {
                    continue;
                }
                let mut pos = Vec3::ZERO;
                let mut count = 0.0f32;
                for &(a, b) in &EDGES {
                    let (va, vb) = (vals[a], vals[b]);
                    if (va < 0.0) != (vb < 0.0) {
                        let t = (va / (va - vb)).clamp(0.0, 1.0);
                        let ca = CORNERS[a];
                        let cb = CORNERS[b];
                        pos += at(x + ca[0], y + ca[1], z + ca[2])
                            .lerp(at(x + cb[0], y + cb[1], z + cb[2]), t);
                        count += 1.0;
                    }
                }
                pos /= count.max(1.0);
                let grad = Vec3::new(
                    field_gradient(&sample, x, y, z, 0, dims),
                    field_gradient(&sample, x, y, z, 1, dims),
                    field_gradient(&sample, x, y, z, 2, dims),
                )
                .normalize_or_zero();
                let idx = raw_mesh.vertices.len() as u32;
                raw_mesh.vertices.push(Vertex {
                    pos: pos.to_array(),
                    normal: grad.to_array(),
                    smooth_normal: grad.to_array(),
                    uv: [0.5, 0.5],
                });
                cell_map[ci(x, y, z)] = idx;
            }
        }
    }

    for axis in 0..3 {
        let lim = [dims[0] - 1, dims[1] - 1, dims[2] - 1];
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let p = [x, y, z];
                    if p[axis] + 1 >= dims[axis] {
                        continue;
                    }
                    let mut q = p;
                    q[axis] += 1;
                    if (sample(x, y, z) < 0.0) == (sample(q[0], q[1], q[2]) < 0.0) {
                        continue;
                    }
                    let (a, b, c, d) = match axis {
                        0 if y > 0 && z > 0 => {
                            ([x, y - 1, z - 1], [x, y, z - 1], [x, y, z], [x, y - 1, z])
                        }
                        1 if x > 0 && z > 0 => {
                            ([x - 1, y, z - 1], [x - 1, y, z], [x, y, z], [x, y, z - 1])
                        }
                        2 if x > 0 && y > 0 => {
                            ([x - 1, y - 1, z], [x, y - 1, z], [x, y, z], [x - 1, y, z])
                        }
                        _ => continue,
                    };
                    if [a, b, c, d]
                        .iter()
                        .any(|v| v[0] >= lim[0] || v[1] >= lim[1] || v[2] >= lim[2])
                    {
                        continue;
                    }
                    let ids = [
                        cell_map[ci(a[0], a[1], a[2])],
                        cell_map[ci(b[0], b[1], b[2])],
                        cell_map[ci(c[0], c[1], c[2])],
                        cell_map[ci(d[0], d[1], d[2])],
                    ];
                    if ids.contains(&u32::MAX) {
                        continue;
                    }
                    let edge = match axis {
                        0 => Vec3::X,
                        1 => Vec3::Y,
                        _ => Vec3::Z,
                    } * (sample(q[0], q[1], q[2]) - sample(x, y, z));
                    emit_surface_nets_quad(&mut raw_mesh, ids, edge);
                }
            }
        }
    }

    if raw_mesh.indices.is_empty() {
        return Err("Visual hull intersection produced no overlapping foreground volume".into());
    }
    raw_mesh.compute_welded_smooth_normals();

    // Pack all view crop textures into one horizontal strip atlas preserving aspect ratio.
    let tile_h = options.atlas_tile_height.clamp(64, 512);
    let mut tile_widths = Vec::with_capacity(prep.len());
    let mut atlas_w = 0u32;
    for vw in &prep {
        let tw = (((vw.cw as f32) * (tile_h as f32) / (vw.ch as f32).max(1.0)).round() as u32)
            .clamp(32, 1024);
        tile_widths.push((atlas_w, tw));
        atlas_w += tw;
    }
    atlas_w = atlas_w.max(32);
    let mut atlas_rgba = vec![0u8; (atlas_w as usize) * (tile_h as usize) * 4];
    for (vi, vw) in prep.iter().enumerate() {
        let (x_off, tw) = tile_widths[vi];
        let resized = bilinear_resize_rgba(vw.cw, vw.ch, &vw.crop_rgba, tw, tile_h);
        for y in 0..tile_h {
            let s = (y as usize) * (tw as usize) * 4;
            let d = ((y as usize) * (atlas_w as usize) + (x_off as usize)) * 4;
            atlas_rgba[d..d + (tw as usize) * 4].copy_from_slice(&resized[s..s + (tw as usize) * 4]);
        }
    }

    // Step 1: initial per-triangle view assignment via normal alignment, then smooth view labels
    // across shared edges to suppress noisy single-triangle tile oscillation along limb boundaries.
    let tris: Vec<[u32; 3]> = raw_mesh.indices.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
    let mut tri_view = Vec::with_capacity(tris.len());
    let mut tri_normals = Vec::with_capacity(tris.len());
    let mut vert_to_tris: Vec<Vec<usize>> = vec![Vec::new(); raw_mesh.vertices.len()];
    for (ti, tri) in tris.iter().enumerate() {
        let p0 = Vec3::from_array(raw_mesh.vertices[tri[0] as usize].pos);
        let p1 = Vec3::from_array(raw_mesh.vertices[tri[1] as usize].pos);
        let p2 = Vec3::from_array(raw_mesh.vertices[tri[2] as usize].pos);
        let n0 = Vec3::from_array(raw_mesh.vertices[tri[0] as usize].smooth_normal);
        let n1 = Vec3::from_array(raw_mesh.vertices[tri[1] as usize].smooth_normal);
        let n2 = Vec3::from_array(raw_mesh.vertices[tri[2] as usize].smooth_normal);
        let face_n = (p1 - p0).cross(p2 - p0).normalize_or_zero();
        let avg_n = (n0 + n1 + n2).normalize_or_zero();
        let qn = if avg_n.length_squared() > 0.1 { avg_n } else { face_n };
        let mut best_k = 0usize;
        let mut best_dot = f32::NEG_INFINITY;
        for (ki, vw) in prep.iter().enumerate() {
            let d = qn.dot(vw.view_dir);
            if d > best_dot {
                best_dot = d;
                best_k = ki;
            }
        }
        tri_view.push(best_k);
        tri_normals.push(qn);
        for &vi in tri {
            vert_to_tris[vi as usize].push(ti);
        }
    }
    for _pass in 0..2 {
        let prev = tri_view.clone();
        for (ti, tri) in tris.iter().enumerate() {
            let cur_k = prev[ti];
            let cur_dot = tri_normals[ti].dot(prep[cur_k].view_dir);
            let mut counts: Vec<(usize, usize)> = Vec::new();
            for &vi in tri {
                for &nb_t in &vert_to_tris[vi as usize] {
                    if nb_t == ti {
                        continue;
                    }
                    let nk = prev[nb_t];
                    if let Some(entry) = counts.iter_mut().find(|(k, _)| *k == nk) {
                        entry.1 += 1;
                    } else {
                        counts.push((nk, 1));
                    }
                }
            }
            if let Some(&(maj_k, maj_cnt)) = counts.iter().max_by_key(|(_, c)| *c) {
                if maj_k != cur_k && maj_cnt >= 4 {
                    let maj_dot = tri_normals[ti].dot(prep[maj_k].view_dir);
                    if maj_dot >= cur_dot - 0.25 {
                        tri_view[ti] = maj_k;
                    }
                }
            }
        }
    }

    let mut out_mesh = MeshData {
        vertices: Vec::with_capacity(raw_mesh.vertices.len()),
        indices: Vec::with_capacity(raw_mesh.indices.len()),
    };
    let mut vert_cache: HashMap<(u32, usize), u32> = HashMap::with_capacity(raw_mesh.vertices.len());
    for (ti, tri) in tris.iter().enumerate() {
        let best_k = tri_view[ti];
        let vw = &prep[best_k];
        let (x_off, tw) = tile_widths[best_k];
        let u0 = x_off as f32 / atlas_w as f32;
        let uw = tw as f32 / atlas_w as f32;

        for &orig_idx in tri {
            let key = (orig_idx, best_k);
            let mapped = if let Some(&cached) = vert_cache.get(&key) {
                cached
            } else {
                let mut v = raw_mesh.vertices[orig_idx as usize];
                let rel = Vec3::from_array(v.pos) - center;
                let u_loc = ((rel.dot(vw.right) / vw.world_w.max(1e-5)) + vw.center_u_norm).clamp(0.01, 0.99);
                let v_loc = (0.5 - (rel.dot(vw.up) / world_h)).clamp(0.01, 0.99);
                v.uv = [u0 + u_loc * uw, v_loc];
                let ni = out_mesh.vertices.len() as u32;
                out_mesh.vertices.push(v);
                vert_cache.insert(key, ni);
                ni
            };
            out_mesh.indices.push(mapped);
        }
    }

    Ok((out_mesh, atlas_w, tile_h, atlas_rgba))
}

/// Reconstructs multi-view visual hull directly into a textured binary glTF 2.0 `.glb`.
pub fn reconstruct_visual_hull_glb(
    views: &[VisualHullView],
    options: &VisualHullOptions,
) -> Result<(MeshData, Vec<u8>), String> {
    let (mesh, aw, ah, atlas_rgba) = reconstruct_visual_hull(views, options)?;
    let glb = mesh_to_textured_glb(&mesh, aw, ah, &atlas_rgba)?;
    Ok((mesh, glb))
}

fn rasterize_mesh_silhouette_view(mesh: &MeshData, vw: &PreparedView, world_h: f32) -> Vec<bool> {
    let cw = vw.cw as usize;
    let ch = vw.ch as usize;
    let mut mask = vec![false; cw * ch];
    let center = Vec3::new(0.0, world_h * 0.5, 0.0);

    let proj = |pos: [f32; 3]| -> [f32; 2] {
        let rel = Vec3::from_array(pos) - center;
        let u = (rel.dot(vw.right) / vw.world_w.max(1e-5)) + vw.center_u_norm;
        let v = 0.5 - (rel.dot(vw.up) / world_h);
        [u * cw as f32, v * ch as f32]
    };

    for tri in mesh.indices.chunks_exact(3) {
        let a = proj(mesh.vertices[tri[0] as usize].pos);
        let b = proj(mesh.vertices[tri[1] as usize].pos);
        let c = proj(mesh.vertices[tri[2] as usize].pos);
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-4 {
            continue;
        }
        let sign = area.signum();
        let x0 = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
        let x1 = a[0].max(b[0]).max(c[0]).ceil().min((cw - 1) as f32) as usize;
        let y0 = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
        let y1 = a[1].max(b[1]).max(c[1]).ceil().min((ch - 1) as f32) as usize;
        for y in y0..=y1 {
            let py = y as f32 + 0.5;
            for x in x0..=x1 {
                let px = x as f32 + 0.5;
                let e0 = ((b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0])) * sign;
                let e1 = ((c[0] - b[0]) * (py - b[1]) - (c[1] - b[1]) * (px - b[0])) * sign;
                let e2 = ((a[0] - c[0]) * (py - c[1]) - (a[1] - c[1]) * (px - c[0])) * sign;
                if e0 >= -0.25 && e1 >= -0.25 && e2 >= -0.25 {
                    mask[y * cw + x] = true;
                }
            }
        }
    }
    mask
}

/// Evaluates orthographic silhouette IoU of a reconstructed mesh against each calibration view.
pub fn evaluate_visual_hull_view_iou(
    mesh: &MeshData,
    views: &[VisualHullView],
    options: &VisualHullOptions,
) -> Result<VisualHullQaReport, String> {
    let (expanded_views, mirrored_angles) = if options.auto_mirror {
        expand_views_with_auto_mirror(views)
    } else {
        (views.to_vec(), Vec::new())
    };
    let world_h = options.world_height_m.clamp(0.4, 4.0);
    let (prep, _) = prepare_hull_views(&expanded_views, world_h)?;

    let mut per_view = Vec::with_capacity(prep.len());
    let mut sum_iou = 0.0f32;
    let mut min_iou = 1.0f32;

    for (vi, vw) in prep.iter().enumerate() {
        let rendered = rasterize_mesh_silhouette_view(mesh, vw, world_h);
        let mut inter = 0usize;
        let mut uni = 0usize;
        for i in 0..rendered.len() {
            let gt = vw.sdf_px[i] <= 0.0;
            let pr = rendered[i];
            if gt && pr {
                inter += 1;
            }
            if gt || pr {
                uni += 1;
            }
        }
        let iou = if uni > 0 { inter as f32 / uni as f32 } else { 0.0 };
        sum_iou += iou;
        min_iou = min_iou.min(iou);
        per_view.push(VisualHullViewIoU {
            angle_deg: vw.yaw_deg,
            mirrored: vi >= views.len(),
            iou: (iou * 1000.0).round() / 1000.0,
        });
    }

    let mean_iou = if per_view.is_empty() {
        0.0
    } else {
        sum_iou / per_view.len() as f32
    };
    Ok(VisualHullQaReport {
        view_count: per_view.len(),
        auto_mirrored_angles: mirrored_angles,
        mean_silhouette_iou: (mean_iou * 1000.0).round() / 1000.0,
        min_silhouette_iou: (min_iou * 1000.0).round() / 1000.0,
        per_view,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::RigRenderer;
    use crate::turnaround_bake::{bake_mesh_turnaround, TurnaroundBakeConfig};

    fn solid_silhouette_view(yaw_deg: f32, fill: [u8; 3]) -> VisualHullView {
        let w = 96u32;
        let h = 128u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 16..112 {
            for x in 24..72 {
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = fill[0];
                rgba[i + 1] = fill[1];
                rgba[i + 2] = fill[2];
                rgba[i + 3] = 255;
            }
        }
        VisualHullView {
            yaw_deg,
            pitch_deg: 0.0,
            width: w,
            height: h,
            rgba,
            centerline_x_norm: None,
        }
    }

    #[test]
    fn rejects_single_view_cleanly_with_periksa() {
        let err = reconstruct_visual_hull(
            &[solid_silhouette_view(0.0, [220, 40, 40])],
            &VisualHullOptions::default(),
        )
        .unwrap_err();
        assert!(err.contains("[PERIKSA]"));
    }

    #[test]
    fn four_view_hull_preserves_distinct_front_side_back_colors_without_front_mirroring() {
        let views = vec![
            solid_silhouette_view(0.0, [230, 35, 35]),   // Front: RED
            solid_silhouette_view(90.0, [40, 210, 50]),  // Right: GREEN
            solid_silhouette_view(180.0, [40, 80, 235]), // Back: BLUE
            solid_silhouette_view(270.0, [235, 200, 30]), // Left: YELLOW
        ];
        let (mesh, glb) = reconstruct_visual_hull_glb(&views, &VisualHullOptions::default())
            .expect("reconstruct 4-view hull");
        assert!(glb.starts_with(b"glTF"));
        assert!(!mesh.vertices.is_empty());

        let (loaded, tex_opt) =
            crate::stage::load_static_glb_prop_mesh(&glb, "hull-test.glb").expect("load hull glb");
        let (tw, th, trgb) = tex_opt.expect("hull texture");
        let mut renderer = RigRenderer::new().expect("renderer");
        renderer.upload_mesh(8801, &loaded);
        renderer.upload_rgba_texture(8802, tw, th, &trgb);
        let cfg = TurnaroundBakeConfig {
            frame_width: 128,
            frame_height: 128,
            frame_count: 4,
            angle_offset_deg: 0.0,
            pitch_deg: 0.0,
            ortho: true,
            margin: 0.08,
            columns: Some(4),
            source_type: "visual_hull".into(),
            pixel_quantize: None,
        };
        let baked = bake_mesh_turnaround(
            &mut renderer,
            8801,
            Some(8802),
            &loaded,
            [1.0, 1.0, 1.0, 1.0],
            &cfg,
        )
        .expect("bake hull turnaround");
        assert_eq!(baked.metadata.qa.missing_frames, 0);

        let avg_rgb = |rgba: &[u8]| -> [f32; 3] {
            let mut sum = [0f32; 3];
            let mut cnt = 0f32;
            for px in rgba.chunks_exact(4) {
                if px[3] > 200 {
                    sum[0] += px[0] as f32;
                    sum[1] += px[1] as f32;
                    sum[2] += px[2] as f32;
                    cnt += 1.0;
                }
            }
            [sum[0] / cnt.max(1.0), sum[1] / cnt.max(1.0), sum[2] / cnt.max(1.0)]
        };
        let front = avg_rgb(&baked.frames_rgba[0]);
        let right = avg_rgb(&baked.frames_rgba[1]);
        let back = avg_rgb(&baked.frames_rgba[2]);
        let left = avg_rgb(&baked.frames_rgba[3]);

        assert!(front[0] > front[2] + 60.0, "front should be RED, got {:?}", front);
        assert!(right[1] > right[0] + 50.0, "right should be GREEN, got {:?}", right);
        assert!(back[2] > back[0] + 60.0, "back should be BLUE (not front RED), got {:?}", back);
        assert!(left[0] > 140.0 && left[1] > 120.0 && left[2] < 100.0, "left should be YELLOW, got {:?}", left);
    }

    #[test]
    fn auto_mirror_synthesizes_back_half_angles_and_achieves_high_silhouette_iou() {
        // Only 0..180 deg provided (5-view character sheet style)
        let views = vec![
            solid_silhouette_view(0.0, [220, 60, 60]),
            solid_silhouette_view(45.0, [200, 120, 50]),
            solid_silhouette_view(90.0, [60, 200, 70]),
            solid_silhouette_view(135.0, [50, 140, 210]),
            solid_silhouette_view(180.0, [70, 70, 220]),
        ];
        let opts = VisualHullOptions {
            voxel_size: 0.032,
            auto_mirror: true,
            ..Default::default()
        };
        let (mesh, _, _, _) = reconstruct_visual_hull(&views, &opts).expect("hull auto mirror");
        let qa = evaluate_visual_hull_view_iou(&mesh, &views, &opts).expect("iou qa");
        assert_eq!(qa.view_count, 8, "should auto-mirror 45/90/135 -> 315/270/225 for 8 total views");
        assert_eq!(qa.auto_mirrored_angles, vec![315.0, 270.0, 225.0]);
        assert!(
            qa.mean_silhouette_iou >= 0.85,
            "mean silhouette IoU should be >= 0.85, got {} ({:?})",
            qa.mean_silhouette_iou,
            qa.per_view
        );
    }

    #[test]
    fn centerline_x_norm_preserves_axis_alignment_with_asymmetric_side_extension() {
        // Front view centered around x=48 in 96x128
        let front = solid_silhouette_view(0.0, [220, 80, 80]);
        // Side view has main body at x=36..60 (center=48 -> 0.5), PLUS a prop protruding left x=8..24
        // so naive crop center shifts left, while centerline_x_norm=Some(0.5) keeps torso centered!
        let w = 96u32;
        let h = 128u32;
        let mut s_rgba = vec![0u8; (w * h * 4) as usize];
        for y in 16..112 {
            for x in 28..68 {
                let i = ((y * w + x) * 4) as usize;
                s_rgba[i..i + 4].copy_from_slice(&[60, 200, 90, 255]);
            }
        }
        // Asymmetric extended arm/basket on one side only
        for y in 54..90 {
            for x in 4..28 {
                let i = ((y * w + x) * 4) as usize;
                s_rgba[i..i + 4].copy_from_slice(&[180, 140, 60, 255]);
            }
        }
        let side = VisualHullView {
            yaw_deg: 90.0,
            pitch_deg: 0.0,
            width: w,
            height: h,
            rgba: s_rgba,
            centerline_x_norm: Some(0.5),
        };
        let opts = VisualHullOptions {
            voxel_size: 0.032,
            ..Default::default()
        };
        let (mesh, _, _, _) = reconstruct_visual_hull(&[front.clone(), side.clone()], &opts).expect("prop centerline hull");
        let qa = evaluate_visual_hull_view_iou(&mesh, &[front, side], &opts).expect("iou");
        assert!(
            qa.min_silhouette_iou >= 0.85,
            "aligned centerline should preserve silhouette alignment >= 0.85: {:?}",
            qa
        );
    }
}
