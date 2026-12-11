//! Four-view warm studio clay preview PNG.
use super::lens::StudioLens;
use super::panel::render_panel_gbuffer;
use crate::io::normals::compute_crease_corner_normals;
use crate::io::prelude::*;

/// Export crisp 2Ã—2 4-View Warm Studio Clay PNG (zero GPU, zero deps):
/// Smooth crease-aware normals + 3-point Oren-Nayar lighting + 12-tap horizon SSAO + cavity darkening.
/// Top-Left: Conditioned Visual Mesh Iso | Top-Right: Color-Coded Convex Hulls (or Zebra Stripes)
/// Bottom-Left: Front Elevation Profile   | Bottom-Right: Packed UV Atlas `[0, 1]^2`
pub fn export_studio_png(asset: &AssetState, width: usize, height: usize) -> Vec<u8> {
    let mut rgb = vec![0u8; width * height * 3];
    for y in 0..height {
        let t = y as f32 / height.max(1) as f32;
        let bg = [
            (18.0 + 10.0 * (1.0 - t)) as u8,
            (21.0 + 11.0 * (1.0 - t)) as u8,
            (27.0 + 12.0 * (1.0 - t)) as u8,
        ];
        for x in 0..width {
            let o = (y * width + x) * 3;
            rgb[o] = bg[0];
            rgb[o + 1] = bg[1];
            rgb[o + 2] = bg[2];
        }
    }

    let bb = asset.mesh.aabb();
    if !bb.is_valid() {
        return encode_png_rgb(&rgb, width as u32, height as u32);
    }

    let hw = width / 2;
    let hh = height / 2;
    let diag = bb.diagonal().max(1e-5);
    let r_scale = 0.5 * diag;
    let crease_cos = 42.0_f64.to_radians().cos();
    let mesh_norms = compute_crease_corner_normals(&asset.mesh.verts, &asset.mesh.tris, crease_cos);
    let vert_h_norm: Vec<f64> = compute_vertex_mean_curvature(&asset.mesh)
        .into_iter()
        .map(|h| h * r_scale)
        .collect();

    // Warm alabaster clay default (#DDD4C8 linear), or preserved multi-material base colors
    let warm_clay: [f32; 3] = [0.72, 0.66, 0.58];
    let tri_albedos: Option<Vec<[f32; 3]>> = if asset.mesh.has_materials() {
        Some(
            (0..asset.mesh.tris.len())
                .map(|ti| {
                    asset
                        .mesh
                        .tri_material(ti)
                        .map(|pm| [pm.base_color[0], pm.base_color[1], pm.base_color[2]])
                        .unwrap_or(warm_clay)
                })
                .collect(),
        )
    } else {
        None
    };

    let iso_fwd = Vec3::new(0.62, 0.54, -0.57).norm();
    let up_z = Vec3::new(0.0, 0.0, 1.0);

    let make_bg = |y0: usize, pw: usize, ph: usize| -> Vec<u8> {
        let mut p = vec![0u8; pw * ph * 3];
        for py in 0..ph {
            let t = (y0 + py) as f32 / height.max(1) as f32;
            let bg = [
                (18.0 + 10.0 * (1.0 - t)) as u8,
                (21.0 + 11.0 * (1.0 - t)) as u8,
                (27.0 + 12.0 * (1.0 - t)) as u8,
            ];
            for px in 0..pw {
                let o = (py * pw + px) * 3;
                p[o] = bg[0];
                p[o + 1] = bg[1];
                p[o + 2] = bg[2];
            }
        }
        p
    };
    let blit_panel = |dst: &mut [u8], src: &[u8], x0: usize, y0: usize, pw: usize, ph: usize| {
        for py in 0..ph {
            let so = py * pw * 3;
            let doff = ((y0 + py) * width + x0) * 3;
            dst[doff..doff + pw * 3].copy_from_slice(&src[so..so + pw * 3]);
        }
    };

    #[cfg(not(target_arch = "wasm32"))]
    {
        let (p1, p2, p3, p4_opt) = std::thread::scope(|s| {
            let h1 = s.spawn(|| {
                let mut buf = make_bg(0, hw, hh);
                render_panel_gbuffer(
                    &mut buf,
                    hw,
                    0,
                    0,
                    hw,
                    hh,
                    bb,
                    &asset.mesh.verts,
                    &asset.mesh.tris,
                    &mesh_norms,
                    Some(&vert_h_norm),
                    tri_albedos.as_deref(),
                    warm_clay,
                    iso_fwd,
                    up_z,
                    StudioLens::StudioClay,
                );
                buf
            });
            let h2 = s.spawn(|| {
                let pw = width - hw;
                let mut buf = make_bg(0, pw, hh);
                if let Some(ref hr) = asset.hull_report {
                    const PALETTE: [[f32; 3]; 8] = [
                        [0.14, 0.56, 0.34],
                        [0.16, 0.42, 0.80],
                        [0.80, 0.38, 0.12],
                        [0.52, 0.26, 0.76],
                        [0.78, 0.20, 0.28],
                        [0.14, 0.62, 0.68],
                        [0.64, 0.60, 0.14],
                        [0.42, 0.52, 0.62],
                    ];
                    let mut hv: Vec<Vec3> = Vec::new();
                    let mut ht: Vec<[usize; 3]> = Vec::new();
                    let mut ha: Vec<[f32; 3]> = Vec::new();
                    for (hi, h) in hr.hulls.iter().enumerate() {
                        let base = hv.len();
                        hv.extend_from_slice(&h.verts);
                        let col = PALETTE[hi % PALETTE.len()];
                        for &t in &h.tris {
                            ht.push([base + t[0], base + t[1], base + t[2]]);
                            ha.push(col);
                        }
                    }
                    let h_norms = compute_crease_corner_normals(&hv, &ht, 0.99);
                    render_panel_gbuffer(
                        &mut buf,
                        pw,
                        0,
                        0,
                        pw,
                        hh,
                        bb,
                        &hv,
                        &ht,
                        &h_norms,
                        None,
                        Some(&ha),
                        warm_clay,
                        iso_fwd,
                        up_z,
                        StudioLens::StudioClay,
                    );
                } else {
                    render_panel_gbuffer(
                        &mut buf,
                        pw,
                        0,
                        0,
                        pw,
                        hh,
                        bb,
                        &asset.mesh.verts,
                        &asset.mesh.tris,
                        &mesh_norms,
                        Some(&vert_h_norm),
                        None,
                        warm_clay,
                        iso_fwd,
                        up_z,
                        StudioLens::Zebra,
                    );
                }
                buf
            });
            let h3 = s.spawn(|| {
                let ph = height - hh;
                let mut buf = make_bg(hh, hw, ph);
                render_panel_gbuffer(
                    &mut buf,
                    hw,
                    0,
                    0,
                    hw,
                    ph,
                    bb,
                    &asset.mesh.verts,
                    &asset.mesh.tris,
                    &mesh_norms,
                    Some(&vert_h_norm),
                    tri_albedos.as_deref(),
                    warm_clay,
                    Vec3::new(0.0, 1.0, 0.0),
                    up_z,
                    StudioLens::StudioClay,
                );
                buf
            });
            let h4 = if !asset.mesh.has_uvs() {
                Some(s.spawn(|| {
                    let pw = width - hw;
                    let ph = height - hh;
                    let mut buf = make_bg(hh, pw, ph);
                    render_panel_gbuffer(
                        &mut buf,
                        pw,
                        0,
                        0,
                        pw,
                        ph,
                        bb,
                        &asset.mesh.verts,
                        &asset.mesh.tris,
                        &mesh_norms,
                        Some(&vert_h_norm),
                        tri_albedos.as_deref(),
                        warm_clay,
                        Vec3::new(-1.0, 0.0, 0.0),
                        up_z,
                        StudioLens::StudioClay,
                    );
                    buf
                }))
            } else {
                None
            };
            (
                h1.join().unwrap(),
                h2.join().unwrap(),
                h3.join().unwrap(),
                h4.map(|h| h.join().unwrap()),
            )
        });
        blit_panel(&mut rgb, &p1, 0, 0, hw, hh);
        blit_panel(&mut rgb, &p2, hw, 0, width - hw, hh);
        blit_panel(&mut rgb, &p3, 0, hh, hw, height - hh);
        if let Some(p4) = p4_opt {
            blit_panel(&mut rgb, &p4, hw, hh, width - hw, height - hh);
        } else {
            let mut zbuf = vec![f64::INFINITY; width * height];
            let pad = 18usize;
            let uw = (width - hw).saturating_sub(pad * 2).max(16);
            let uh = (height - hh).saturating_sub(pad * 2).max(16);
            let sq = uw.min(uh);
            let ux0 = hw + (width - hw - sq) / 2;
            let uy0 = hh + (height - hh - sq) / 2;
            for py in uy0..(uy0 + sq) {
                for px in ux0..(ux0 + sq) {
                    let o = (py * width + px) * 3;
                    let border = px == ux0 || px == ux0 + sq - 1 || py == uy0 || py == uy0 + sq - 1;
                    if border {
                        rgb[o] = 66;
                        rgb[o + 1] = 84;
                        rgb[o + 2] = 108;
                    } else {
                        rgb[o] = 12;
                        rgb[o + 1] = 16;
                        rgb[o + 2] = 24;
                    }
                }
            }
            for (ti, uv3) in asset.mesh.uvs.iter().enumerate() {
                let p = |u: Vec2| -> (f64, f64, f64) {
                    (
                        ux0 as f64 + u.x * sq as f64,
                        uy0 as f64 + (1.0 - u.y) * sq as f64,
                        0.0,
                    )
                };
                let shade = 140 + ((ti * 37) % 85) as u8;
                let col = [64, shade, 215];
                raster_tri(
                    &mut rgb,
                    &mut zbuf,
                    width,
                    ux0,
                    uy0,
                    ux0 + sq,
                    uy0 + sq,
                    p(uv3[0]),
                    p(uv3[1]),
                    p(uv3[2]),
                    col,
                );
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = (make_bg, blit_panel);
        render_panel_gbuffer(
            &mut rgb,
            width,
            0,
            0,
            hw,
            hh,
            bb,
            &asset.mesh.verts,
            &asset.mesh.tris,
            &mesh_norms,
            Some(&vert_h_norm),
            tri_albedos.as_deref(),
            warm_clay,
            iso_fwd,
            up_z,
            StudioLens::StudioClay,
        );
        if let Some(ref hr) = asset.hull_report {
            const PALETTE: [[f32; 3]; 8] = [
                [0.14, 0.56, 0.34],
                [0.16, 0.42, 0.80],
                [0.80, 0.38, 0.12],
                [0.52, 0.26, 0.76],
                [0.78, 0.20, 0.28],
                [0.14, 0.62, 0.68],
                [0.64, 0.60, 0.14],
                [0.42, 0.52, 0.62],
            ];
            let mut hv: Vec<Vec3> = Vec::new();
            let mut ht: Vec<[usize; 3]> = Vec::new();
            let mut ha: Vec<[f32; 3]> = Vec::new();
            for (hi, h) in hr.hulls.iter().enumerate() {
                let base = hv.len();
                hv.extend_from_slice(&h.verts);
                let col = PALETTE[hi % PALETTE.len()];
                for &t in &h.tris {
                    ht.push([base + t[0], base + t[1], base + t[2]]);
                    ha.push(col);
                }
            }
            let h_norms = compute_crease_corner_normals(&hv, &ht, 0.99);
            render_panel_gbuffer(
                &mut rgb,
                width,
                hw,
                0,
                width - hw,
                hh,
                bb,
                &hv,
                &ht,
                &h_norms,
                None,
                Some(&ha),
                warm_clay,
                iso_fwd,
                up_z,
                StudioLens::StudioClay,
            );
        } else {
            render_panel_gbuffer(
                &mut rgb,
                width,
                hw,
                0,
                width - hw,
                hh,
                bb,
                &asset.mesh.verts,
                &asset.mesh.tris,
                &mesh_norms,
                Some(&vert_h_norm),
                None,
                warm_clay,
                iso_fwd,
                up_z,
                StudioLens::Zebra,
            );
        }
        render_panel_gbuffer(
            &mut rgb,
            width,
            0,
            hh,
            hw,
            height - hh,
            bb,
            &asset.mesh.verts,
            &asset.mesh.tris,
            &mesh_norms,
            Some(&vert_h_norm),
            tri_albedos.as_deref(),
            warm_clay,
            Vec3::new(0.0, 1.0, 0.0),
            up_z,
            StudioLens::StudioClay,
        );
        if asset.mesh.has_uvs() {
            let mut zbuf = vec![f64::INFINITY; width * height];
            let pad = 18usize;
            let uw = (width - hw).saturating_sub(pad * 2).max(16);
            let uh = (height - hh).saturating_sub(pad * 2).max(16);
            let sq = uw.min(uh);
            let ux0 = hw + (width - hw - sq) / 2;
            let uy0 = hh + (height - hh - sq) / 2;
            for py in uy0..(uy0 + sq) {
                for px in ux0..(ux0 + sq) {
                    let o = (py * width + px) * 3;
                    let border = px == ux0 || px == ux0 + sq - 1 || py == uy0 || py == uy0 + sq - 1;
                    if border {
                        rgb[o] = 66;
                        rgb[o + 1] = 84;
                        rgb[o + 2] = 108;
                    } else {
                        rgb[o] = 12;
                        rgb[o + 1] = 16;
                        rgb[o + 2] = 24;
                    }
                }
            }
            for (ti, uv3) in asset.mesh.uvs.iter().enumerate() {
                let p = |u: Vec2| -> (f64, f64, f64) {
                    (
                        ux0 as f64 + u.x * sq as f64,
                        uy0 as f64 + (1.0 - u.y) * sq as f64,
                        0.0,
                    )
                };
                let shade = 140 + ((ti * 37) % 85) as u8;
                let col = [64, shade, 215];
                raster_tri(
                    &mut rgb,
                    &mut zbuf,
                    width,
                    ux0,
                    uy0,
                    ux0 + sq,
                    uy0 + sq,
                    p(uv3[0]),
                    p(uv3[1]),
                    p(uv3[2]),
                    col,
                );
            }
        } else {
            render_panel_gbuffer(
                &mut rgb,
                width,
                hw,
                hh,
                width - hw,
                height - hh,
                bb,
                &asset.mesh.verts,
                &asset.mesh.tris,
                &mesh_norms,
                Some(&vert_h_norm),
                tri_albedos.as_deref(),
                warm_clay,
                Vec3::new(-1.0, 0.0, 0.0),
                up_z,
                StudioLens::StudioClay,
            );
        }
    }

    // Crisp panel dividers
    for x in 0..width {
        let o = (hh * width + x) * 3;
        rgb[o] = 48;
        rgb[o + 1] = 60;
        rgb[o + 2] = 78;
    }
    for y in 0..height {
        let o = (y * width + hw) * 3;
        rgb[o] = 48;
        rgb[o + 1] = 60;
        rgb[o + 2] = 78;
    }

    encode_png_rgb(&rgb, width as u32, height as u32)
}

fn raster_tri(
    rgb: &mut [u8],
    zbuf: &mut [f64],
    stride: usize,
    cx0: usize,
    cy0: usize,
    cx1: usize,
    cy1: usize,
    a: (f64, f64, f64),
    b: (f64, f64, f64),
    c: (f64, f64, f64),
    col: [u8; 3],
) {
    let min_x = a.0.min(b.0).min(c.0).floor().max(cx0 as f64) as usize;
    let max_x =
        a.0.max(b.0)
            .max(c.0)
            .ceil()
            .min(cx1.saturating_sub(1) as f64) as usize;
    let min_y = a.1.min(b.1).min(c.1).floor().max(cy0 as f64) as usize;
    let max_y =
        a.1.max(b.1)
            .max(c.1)
            .ceil()
            .min(cy1.saturating_sub(1) as f64) as usize;
    if min_x > max_x || min_y > max_y {
        return;
    }
    let edge = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| -> f64 {
        (r.0 - p.0) * (q.1 - p.1) - (r.1 - p.1) * (q.0 - p.0)
    };
    let area = edge((a.0, a.1), (b.0, b.1), (c.0, c.1));
    if area.abs() < 1e-6 {
        return;
    }
    let inv = 1.0 / area;
    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let p = (px as f64 + 0.5, py as f64 + 0.5);
            let w0 = edge((b.0, b.1), (c.0, c.1), p) * inv;
            let w1 = edge((c.0, c.1), (a.0, a.1), p) * inv;
            let w2 = edge((a.0, a.1), (b.0, b.1), p) * inv;
            if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                let z = w0 * a.2 + w1 * b.2 + w2 * c.2;
                let idx = py * stride + px;
                if z < zbuf[idx] {
                    zbuf[idx] = z;
                    rgb[idx * 3] = col[0];
                    rgb[idx * 3 + 1] = col[1];
                    rgb[idx * 3 + 2] = col[2];
                }
            }
        }
    }
}
