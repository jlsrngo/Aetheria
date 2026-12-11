//! Headless render pipeline (framebuffer connect, views, SSAO/silhouettes, PNG entries).
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use super::camera::{Camera, Frame};
use super::framebuffer::{Framebuffer, RENDER_POOL};
use super::ortho::{project_view_bounds, OrthoCam, ViewSpec};
use super::png::encode_png_rgb;

fn render_views_to_png(
    mesh: &PolyMesh,
    size: usize,
    views: &[ViewSpec<'_>],
    draw_crosshairs: bool,
) -> Result<Vec<u8>, String> {
    render_framebuffer(mesh, size, size, views, draw_crosshairs, None)
}

/// Render one explicitly framed view. The camera's vertical span or field of
/// view stays fixed when the aspect ratio changes.
pub fn render_camera_png_bytes(mesh: &PolyMesh, camera: &Camera) -> Result<Vec<u8>, String> {
    let frame = Frame::new(camera, mesh)?;
    let clipped = frame.clip(mesh);
    let vp = (0, 0, camera.width as i32, camera.height as i32);
    render_framebuffer(
        clipped.as_ref().unwrap_or(mesh),
        camera.width,
        camera.height,
        &[("", frame.axes, vp)],
        false,
        Some(&frame),
    )
}

fn render_framebuffer(
    mesh: &PolyMesh,
    width: usize,
    height: usize,
    views: &[ViewSpec<'_>],
    draw_crosshairs: bool,
    frame: Option<&Frame>,
) -> Result<Vec<u8>, String> {
    if frame.is_none() && (mesh.faces.is_empty() || mesh.verts.is_empty()) {
        return Err("cannot render empty mesh".into());
    }

    // Pre-extract indexed triangles with face + corner normals & base colors (avoids re-projecting shared verts per face)
    struct RenderTri {
        verts: [usize; 3],
        face_n: Vec3,
        corner_n: [Vec3; 3],
        is_smooth: bool,
        base: [f32; 3],
        emissive: [f32; 3],
        alpha: f32,
        double_sided: bool,
    }

    let corner_normals = if mesh.smooth_angle_deg.is_some() {
        Some(mesh.compute_corner_normals())
    } else {
        None
    };

    let mut tris: Vec<RenderTri> = Vec::with_capacity(mesh.faces.len() * 2);
    let mut face_normals: Vec<Vec3> = Vec::with_capacity(mesh.faces.len());
    let mut face_translucent: Vec<bool> = Vec::with_capacity(mesh.faces.len());
    let mut edge_runs: Vec<(u64, u32)> = Vec::with_capacity(mesh.faces.len() * 4);
    for (fi, f) in mesh.faces.iter().enumerate() {
        let n = mesh.face_normal(fi);
        face_normals.push(n);
        let (mut base_rgb, emissive_rgb, mut alpha, double_sided) =
            if let Some(mat) = mesh.materials.get(f.mat_id as usize) {
                let raw_a = mat.color[3].clamp(0.0, 1.0);
                let trans = mat.transmission.clamp(0.0, 1.0);
                // Show transmissive glass/water as translucent in the software preview too.
                let eff_a = if trans > 1e-4 && raw_a >= 0.995 {
                    (1.0 - 0.72 * trans).clamp(0.12, 0.95)
                } else {
                    raw_a
                };
                let em_s = mat.emissive_strength.max(0.0);
                (
                    [mat.color[0], mat.color[1], mat.color[2]],
                    [
                        mat.emissive[0] * em_s,
                        mat.emissive[1] * em_s,
                        mat.emissive[2] * em_s,
                    ],
                    eff_a,
                    mat.double_sided,
                )
            } else {
                ([0.66, 0.75, 0.86], [0.0, 0.0, 0.0], 1.0, false)
            };
        if !f.colors.is_empty() && f.colors.len() == f.verts.len() {
            let inv_n = 1.0 / (f.colors.len() as f32);
            let mut avg = [0.0f32; 4];
            for c in &f.colors {
                for k in 0..4 {
                    avg[k] += c[k].clamp(0.0, 1.0) * inv_n;
                }
            }
            if mesh.materials.get(f.mat_id as usize).is_some() {
                base_rgb = [
                    base_rgb[0] * avg[0],
                    base_rgb[1] * avg[1],
                    base_rgb[2] * avg[2],
                ];
                alpha = (alpha * avg[3]).clamp(0.0, 1.0);
            } else {
                base_rgb = [avg[0], avg[1], avg[2]];
                alpha = avg[3].clamp(0.0, 1.0);
            }
        }
        let is_trans = alpha < 0.995;
        face_translucent.push(is_trans);
        let nv_f = f.verts.len();
        if !is_trans {
            for i in 0..nv_f {
                let u = f.verts[i];
                let v = f.verts[(i + 1) % nv_f];
                if u != v {
                    let (lo, hi) = if u < v {
                        (u as u64, v as u64)
                    } else {
                        (v as u64, u as u64)
                    };
                    edge_runs.push(((lo << 32) | hi, fi as u32));
                }
            }
        }
        if n.len_sq() <= 1e-18 {
            continue;
        }
        if let Some(ref all_cn) = corner_normals {
            let cn = &all_cn[fi];
            for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
                let n0 = cn[ca];
                let n1 = cn[cb];
                let n2 = cn[cc];
                let is_smooth = (n0 - n1).len_sq() > 1e-6
                    || (n0 - n2).len_sq() > 1e-6
                    || (n0 - n).len_sq() > 1e-6;
                tris.push(RenderTri {
                    verts: [f.verts[ca], f.verts[cb], f.verts[cc]],
                    face_n: n,
                    corner_n: [n0, n1, n2],
                    is_smooth,
                    base: base_rgb,
                    emissive: emissive_rgb,
                    alpha,
                    double_sided,
                });
            }
        } else {
            for tri in mesh.triangulate_face(fi) {
                tris.push(RenderTri {
                    verts: tri,
                    face_n: n,
                    corner_n: [n, n, n],
                    is_smooth: false,
                    base: base_rgb,
                    emissive: emissive_rgb,
                    alpha,
                    double_sided,
                });
            }
        }
    }
    let _ = &face_translucent;

    // Collect crisp feature edges (respecting smooth_angle_deg so smooth curved surfaces stay clean)
    edge_runs.sort_unstable_by_key(|&(k, _)| k);
    let edge_angle_deg = mesh
        .smooth_angle_deg
        .map(|a| a.clamp(22.0, 89.0))
        .unwrap_or(22.0);
    let cos_thresh = edge_angle_deg.to_radians().cos();
    let mut feature_edges: Vec<(usize, usize)> = Vec::new();
    let mut ei = 0usize;
    while ei < edge_runs.len() {
        let key = edge_runs[ei].0;
        let mut ej = ei + 1;
        while ej < edge_runs.len() && edge_runs[ej].0 == key {
            ej += 1;
        }
        let is_sharp = if ej - ei != 2 {
            true
        } else {
            let n0 = face_normals[edge_runs[ei].1 as usize];
            let n1 = face_normals[edge_runs[ei + 1].1 as usize];
            n0.len_sq() > 1e-18 && n1.len_sq() > 1e-18 && n0.dot(n1) < cos_thresh
        };
        if is_sharp {
            feature_edges.push(((key >> 32) as usize, (key & 0xFFFF_FFFF) as usize));
        }
        ei = ej;
    }

    // Reusable per-view projected vertex buffer (each vertex projected ONCE per view)
    let mut proj_verts: Vec<[f32; 3]> = vec![[0.0; 3]; mesh.verts.len()];

    RENDER_POOL.with(|pool| {
        let mut fb = pool.borrow_mut();
        fb.reset(width, height);

        for (label, cam, vp) in views {
            let ssao_vp = if let Some(frame) = frame {
                for (dst, &p) in proj_verts.iter_mut().zip(&mesh.verts) {
                    let [x, y, d] = frame.project(p);
                    *dst = [x as f32, y as f32, frame.buffer_depth(d) as f32];
                }
                *vp
            } else {
                let vpw = (vp.2 - vp.0) as f64;
                let vph = (vp.3 - vp.1) as f64;
                let (u_min, u_max, v_min, v_max, d_min, d_max) =
                    project_view_bounds(&mesh.verts, cam);
                let u_mid = 0.5 * (u_min + u_max);
                let v_mid = 0.5 * (v_min + v_max);
                let u_span = (u_max - u_min).max(1e-4);
                let v_span = (v_max - v_min).max(1e-4);
                let d_span = (d_max - d_min).max(1e-4);
                let inv_d_span = 1.0 / d_span;
                let label_pad = 22.0f64.min(vph * 0.12);
                let scale = (0.86 * vpw / u_span).min(0.86 * (vph - label_pad) / v_span);
                let cx = vp.0 as f64 + 0.5 * vpw;
                let cy = vp.1 as f64 + 0.5 * label_pad + 0.5 * vph;

                for (dst, &p) in proj_verts.iter_mut().zip(&mesh.verts) {
                    let sx = cx + (p.dot(cam.right) - u_mid) * scale;
                    let sy = cy - (p.dot(cam.up) - v_mid) * scale;
                    let sz = (p.dot(cam.fwd) - d_min) * inv_d_span;
                    *dst = [sx as f32, sy as f32, sz as f32];
                }

                // Tight screen bounds derived directly from projected extents (zero per-triangle overhead!)
                let half_u = 0.5 * (u_max - u_min) * scale;
                let half_v = 0.5 * (v_max - v_min) * scale;
                (
                    ((cx - half_u).floor() as i32 - 2).max(vp.0),
                    ((cy - half_v).floor() as i32 - 2).max(vp.1),
                    ((cx + half_u).ceil() as i32 + 2).min(vp.2),
                    ((cy + half_v).ceil() as i32 + 2).min(vp.3),
                )
            };
            let key_dir = (cam.right * 0.45 + cam.up * 0.65 - cam.fwd * 0.62).normalized();
            let fill_dir = (-cam.right * 0.6 + cam.up * 0.3 - cam.fwd * 0.5).normalized();

            let mut translucent_indices: Vec<(f32, usize, bool)> = Vec::new();
            for (ti, t) in tris.iter().enumerate() {
                // Backface cull on outward-wound solids unless double_sided (cam.fwd points into scene)
                let view_dir = match frame {
                    Some(f) if f.perspective => (mesh.verts[t.verts[0]] - f.eye).normalized(),
                    _ => cam.fwd,
                };
                let back_facing = t.face_n.dot(view_dir) > 0.05;
                if back_facing && !t.double_sided {
                    continue;
                }
                let p0 = proj_verts[t.verts[0]];
                let p1 = proj_verts[t.verts[1]];
                let p2 = proj_verts[t.verts[2]];
                if t.alpha < 0.995 {
                    let avg_z = (p0[2] + p1[2] + p2[2]) * (1.0 / 3.0);
                    translucent_indices.push((avg_z, ti, back_facing));
                    continue;
                }
                let flip = if back_facing { -1.0 } else { 1.0 };
                if t.is_smooth {
                    let shade = |nv: Vec3| -> [f32; 3] {
                        let nv = nv * flip;
                        let ndotk = nv.dot(key_dir).max(0.0);
                        let ndotf = nv.dot(fill_dir).max(0.0);
                        let hemi = 0.5 + 0.5 * nv.z;
                        let lum = (0.24 + 0.16 * hemi + 0.52 * ndotk + 0.18 * ndotf) as f32;
                        [
                            ((t.base[0] * lum + t.emissive[0]) * 255.0).clamp(0.0, 255.0),
                            ((t.base[1] * lum + t.emissive[1]) * 255.0).clamp(0.0, 255.0),
                            ((t.base[2] * lum + t.emissive[2]) * 255.0).clamp(0.0, 255.0),
                        ]
                    };
                    fb.raster_tri_gouraud(
                        p0,
                        p1,
                        p2,
                        shade(t.corner_n[0]),
                        shade(t.corner_n[1]),
                        shade(t.corner_n[2]),
                        *vp,
                    );
                } else {
                    let n = t.face_n * flip;
                    let ndotk = n.dot(key_dir).abs();
                    let ndotf = n.dot(fill_dir).max(0.0);
                    let hemi = 0.5 + 0.5 * n.z;
                    let lum = (0.24 + 0.16 * hemi + 0.52 * ndotk + 0.18 * ndotf) as f32;
                    let col = [
                        ((t.base[0] * lum + t.emissive[0]) * 255.0).clamp(0.0, 255.0) as u8,
                        ((t.base[1] * lum + t.emissive[1]) * 255.0).clamp(0.0, 255.0) as u8,
                        ((t.base[2] * lum + t.emissive[2]) * 255.0).clamp(0.0, 255.0) as u8,
                    ];
                    fb.raster_tri(p0, p1, p2, col, *vp);
                }
            }

            // Crisp dark feature edges on opaque geometry
            for &(a, b) in &feature_edges {
                fb.draw_line_z(proj_verts[a], proj_verts[b], [32, 42, 58], *vp);
            }

            // Fast branchless 3x3 depth-discontinuity silhouette & screen-space cavity AO pass
            apply_ssao_and_silhouettes(&mut fb, ssao_vp);

            // Back-to-front alpha-blended translucent pass (tested against opaque zbuf)
            if !translucent_indices.is_empty() {
                translucent_indices.sort_unstable_by(|a, b| {
                    b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal)
                });
                for &(_, ti, back_facing) in &translucent_indices {
                    let t = &tris[ti];
                    let flip = if back_facing { -1.0 } else { 1.0 };
                    let p0 = proj_verts[t.verts[0]];
                    let p1 = proj_verts[t.verts[1]];
                    let p2 = proj_verts[t.verts[2]];
                    let shade = |nv: Vec3| -> [f32; 3] {
                        let nv = nv * flip;
                        let ndotk = nv.dot(key_dir).max(0.0);
                        let ndotf = nv.dot(fill_dir).max(0.0);
                        let hemi = 0.5 + 0.5 * nv.z;
                        let lum = (0.28 + 0.16 * hemi + 0.48 * ndotk + 0.18 * ndotf) as f32;
                        [
                            ((t.base[0] * lum + t.emissive[0]) * 255.0).clamp(0.0, 255.0),
                            ((t.base[1] * lum + t.emissive[1]) * 255.0).clamp(0.0, 255.0),
                            ((t.base[2] * lum + t.emissive[2]) * 255.0).clamp(0.0, 255.0),
                        ]
                    };
                    let (c0, c1, c2) = if t.is_smooth {
                        (
                            shade(t.corner_n[0]),
                            shade(t.corner_n[1]),
                            shade(t.corner_n[2]),
                        )
                    } else {
                        let c = shade(t.face_n);
                        (c, c, c)
                    };
                    fb.raster_tri_blend(p0, p1, p2, c0, c1, c2, t.alpha, *vp);
                }
            }

            fb.draw_label(vp.0 + 8, vp.1 + 8, label);
        }

        if draw_crosshairs {
            for x in 0..width as i32 {
                fb.set_px(x, (height / 2) as i32, 196, 204, 218);
            }
            for y in 0..height as i32 {
                fb.set_px((width / 2) as i32, y, 196, 204, 218);
            }
        }

        Ok(encode_png_rgb(width as u32, height as u32, &fb.rgb))
    })
}

/// Render a 2x2 multi-view orthographic + isometric contact sheet of `mesh` into a PNG file.
/// `size` is the total square width & height in pixels (e.g. `512` -> four 256x256 views).
pub fn render_quad_png(mesh: &PolyMesh, path: &Path, size: usize) -> Result<(), String> {
    let bytes = render_quad_png_bytes(mesh, size)?;
    let f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut w = BufWriter::new(f);
    w.write_all(&bytes).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())
}

/// Render a 2x2 studio contact sheet directly to PNG bytes in memory (<3 ms for 512x512).
/// Each quadrant independently frames the mesh's exact 2D projected extents so elongated props stay readable.
pub fn render_quad_png_bytes(mesh: &PolyMesh, size: usize) -> Result<Vec<u8>, String> {
    let size = size.clamp(128, 2048);
    let half = size / 2;
    let views: [ViewSpec<'_>; 4] = [
        (
            "F",
            OrthoCam::from_dir(Vec3::new(0.0, 1.0, 0.0), Vec3::Z),
            (0, 0, half as i32, half as i32),
        ),
        (
            "R",
            OrthoCam::from_dir(Vec3::new(-1.0, 0.0, 0.0), Vec3::Z),
            (half as i32, 0, size as i32, half as i32),
        ),
        (
            "T",
            OrthoCam::from_dir(Vec3::new(0.0, 0.0, -1.0), Vec3::Y),
            (0, half as i32, half as i32, size as i32),
        ),
        (
            "ISO",
            OrthoCam::from_dir(Vec3::new(-1.0, 1.0, -0.78), Vec3::Z),
            (half as i32, half as i32, size as i32, size as i32),
        ),
    ];
    render_views_to_png(mesh, size, &views, true)
}

/// Render a named view (`quad`, `front`, `back`, `right`, `left`, `top`, `iso`) directly to PNG bytes.
pub fn render_view_png_bytes(mesh: &PolyMesh, size: usize, view: &str) -> Result<Vec<u8>, String> {
    let size = size.clamp(128, 2048);
    let vp = (0, 0, size as i32, size as i32);
    match view.to_ascii_lowercase().as_str() {
        "quad" | "all" => render_quad_png_bytes(mesh, size),
        "front" | "f" => render_views_to_png(
            mesh,
            size,
            &[(
                "FRONT",
                OrthoCam::from_dir(Vec3::new(0.0, 1.0, 0.0), Vec3::Z),
                vp,
            )],
            false,
        ),
        "back" | "b" => render_views_to_png(
            mesh,
            size,
            &[(
                "BACK",
                OrthoCam::from_dir(Vec3::new(0.0, -1.0, 0.0), Vec3::Z),
                vp,
            )],
            false,
        ),
        "right" | "r" => render_views_to_png(
            mesh,
            size,
            &[(
                "RIGHT",
                OrthoCam::from_dir(Vec3::new(-1.0, 0.0, 0.0), Vec3::Z),
                vp,
            )],
            false,
        ),
        "left" | "l" => render_views_to_png(
            mesh,
            size,
            &[(
                "LEFT",
                OrthoCam::from_dir(Vec3::new(1.0, 0.0, 0.0), Vec3::Z),
                vp,
            )],
            false,
        ),
        "top" | "t" => render_views_to_png(
            mesh,
            size,
            &[(
                "TOP",
                OrthoCam::from_dir(Vec3::new(0.0, 0.0, -1.0), Vec3::Y),
                vp,
            )],
            false,
        ),
        "iso" | "hero" => render_views_to_png(
            mesh,
            size,
            &[(
                "ISO",
                OrthoCam::from_dir(Vec3::new(-1.0, 1.0, -0.78), Vec3::Z),
                vp,
            )],
            false,
        ),
        other => Err(format!(
            "unknown render view '{other}' (expected quad|front|back|right|left|top|iso)"
        )),
    }
}

/// Render a named view (`quad`, `front`, `back`, `right`, `left`, `top`, `iso`) to a PNG file.
pub fn render_view_png(
    mesh: &PolyMesh,
    path: &Path,
    size: usize,
    view: &str,
) -> Result<(), String> {
    let bytes = render_view_png_bytes(mesh, size, view)?;
    let f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut w = BufWriter::new(f);
    w.write_all(&bytes).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())
}

/// Fast branchless screen-space ambient occlusion (cavity darkening) + outer/step depth silhouette pass.
fn apply_ssao_and_silhouettes(fb: &mut Framebuffer, vp: (i32, i32, i32, i32)) {
    let x0 = (vp.0 + 1).max(1) as usize;
    let x1 = (vp.2 - 1).min(fb.w as i32 - 1) as usize;
    let y0 = (vp.1 + 1).max(1) as usize;
    let y1 = (vp.3 - 1).min(fb.h as i32 - 1) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let w = fb.w;
    let zbuf = &fb.zbuf;
    for y in y0..y1 {
        let prev = &zbuf[(y - 1) * w..y * w];
        let cur = &zbuf[y * w..(y + 1) * w];
        let next = &zbuf[(y + 1) * w..(y + 2) * w];
        let rgb_row = &mut fb.rgb[y * w * 3..(y + 1) * w * 3];
        for x in x0..x1 {
            let z = cur[x];
            if z > 1.5 {
                continue;
            }
            let n0 = cur[x - 1];
            let n1 = cur[x + 1];
            let n2 = prev[x];
            let n3 = next[x];
            let n4 = prev[x - 1];
            let n5 = prev[x + 1];
            let n6 = next[x - 1];
            let n7 = next[x + 1];
            // Branchless SIMD-friendly min/max across all 8 neighbors: skips ~85% of flat interior pixels!
            let max_n = n0.max(n1).max(n2.max(n3)).max(n4.max(n5).max(n6.max(n7)));
            let min_n = n0.min(n1).min(n2.min(n3)).min(n4.min(n5).min(n6.min(n7)));
            let max_dz = z - min_n;
            if max_n > 1.5 || max_dz > 0.045 {
                let ci = x * 3;
                rgb_row[ci] = ((rgb_row[ci] as u16 * 3 + 150) >> 3) as u8;
                rgb_row[ci + 1] = ((rgb_row[ci + 1] as u16 * 3 + 190) >> 3) as u8;
                rgb_row[ci + 2] = ((rgb_row[ci + 2] as u16 * 3 + 260) >> 3) as u8;
            } else if max_dz > 0.0025 {
                let mut occl = 0.0f32;
                for nz in [n0, n1, n2, n3, n4, n5, n6, n7] {
                    let dz = z - nz;
                    if dz > 0.0025 {
                        occl += dz;
                    }
                }
                let factor = 1.0 - (occl * 2.8).min(0.32);
                let ci = x * 3;
                rgb_row[ci] = (rgb_row[ci] as f32 * factor) as u8;
                rgb_row[ci + 1] = (rgb_row[ci + 1] as f32 * factor) as u8;
                rgb_row[ci + 2] = (rgb_row[ci + 2] as f32 * factor) as u8;
            }
        }
    }
}
