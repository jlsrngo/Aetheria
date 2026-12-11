//! Zebra reflection and curvature diagnostic preview PNG.
use super::lens::StudioLens;
use super::panel::render_panel_gbuffer;
use crate::io::normals::compute_crease_corner_normals;
use crate::io::prelude::*;

/// Export 2Ã—2 Class-A Surface Diagnostic PNG (zero GPU, zero deps):
/// Top-Left: Zebra Reflection Stripes (Front Iso) | Top-Right: Zebra Reflection Stripes (Rear Iso)
/// Bottom-Left: Contact AO & Cavity               | Bottom-Right: Signed Mean Curvature `H` Map
pub fn export_zebra_png(asset: &AssetState, width: usize, height: usize) -> Vec<u8> {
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
    let r_scale = 0.5 * bb.diagonal().max(1e-5);
    let crease_cos = 42.0_f64.to_radians().cos();
    let mesh_norms = compute_crease_corner_normals(&asset.mesh.verts, &asset.mesh.tris, crease_cos);
    let vert_h_norm: Vec<f64> = compute_vertex_mean_curvature(&asset.mesh)
        .into_iter()
        .map(|h| h * r_scale)
        .collect();
    let warm_clay: [f32; 3] = [0.72, 0.66, 0.58];
    let iso_front = Vec3::new(0.62, 0.54, -0.57).norm();
    let iso_rear = Vec3::new(-0.62, -0.54, -0.57).norm();
    let up_z = Vec3::new(0.0, 0.0, 1.0);

    let blit_panel = |dst: &mut [u8], src: &[u8], x0: usize, y0: usize, pw: usize, ph: usize| {
        for py in 0..ph {
            let so = py * pw * 3;
            let doff = ((y0 + py) * width + x0) * 3;
            dst[doff..doff + pw * 3].copy_from_slice(&src[so..so + pw * 3]);
        }
    };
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

    #[cfg(not(target_arch = "wasm32"))]
    let (p1, p2, p3, p4) = std::thread::scope(|s| {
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
                None,
                warm_clay,
                iso_front,
                up_z,
                StudioLens::Zebra,
            );
            buf
        });
        let h2 = s.spawn(|| {
            let pw = width - hw;
            let mut buf = make_bg(0, pw, hh);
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
                iso_rear,
                up_z,
                StudioLens::Zebra,
            );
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
                None,
                warm_clay,
                iso_front,
                up_z,
                StudioLens::ContactAo,
            );
            buf
        });
        let h4 = s.spawn(|| {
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
                None,
                warm_clay,
                iso_front,
                up_z,
                StudioLens::CurvatureH,
            );
            buf
        });
        (
            h1.join().unwrap(),
            h2.join().unwrap(),
            h3.join().unwrap(),
            h4.join().unwrap(),
        )
    });
    #[cfg(not(target_arch = "wasm32"))]
    {
        blit_panel(&mut rgb, &p1, 0, 0, hw, hh);
        blit_panel(&mut rgb, &p2, hw, 0, width - hw, hh);
        blit_panel(&mut rgb, &p3, 0, hh, hw, height - hh);
        blit_panel(&mut rgb, &p4, hw, hh, width - hw, height - hh);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (blit_panel, make_bg);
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
            None,
            warm_clay,
            iso_front,
            up_z,
            StudioLens::Zebra,
        );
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
            iso_rear,
            up_z,
            StudioLens::Zebra,
        );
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
            None,
            warm_clay,
            iso_front,
            up_z,
            StudioLens::ContactAo,
        );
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
            None,
            warm_clay,
            iso_front,
            up_z,
            StudioLens::CurvatureH,
        );
    }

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
