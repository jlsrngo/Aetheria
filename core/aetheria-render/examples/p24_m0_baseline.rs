//! Prompt 24 M0 Baseline & Expressiveness Audit.
//! Measures:
//! 1. Row 10(a) proof: decode_rgba_image_fit resize_exact aspect distortion vs uniform scale
//! 2. Row 10(b) proof: corner RGB L1 > 42 matte false-positive on floor shadow #a09896
//! 3. Forma Parametric & Bridge audit: revolve/extrude/primitive checks via `forma_bridge`
//! 4. Headless GPU probe on this machine (reporting honest adapter presence)

use aetheria_render::face_atlas::supported_expressions;
use aetheria_render::mesh::MeshData;
use aetheria_render::parametric::forma_bridge::{
    forma_check_invariants, forma_extrude_profile, forma_prim_cylinder, forma_revolve_profile,
    Profile2d,
};
use aetheria_render::renderer::RigRenderer;
use aetheria_render::silhouette_qa::{compare_silhouettes_with_overlay, decode_rgba_image_fit};
use aetheria_render::{encode_rgba_png, RigFilmSpec, RigScene};
use serde_json::json;

fn make_centered_circle_rgba(w: u32, h: u32, radius: f32, bg: [u8; 4], fg: [u8; 4]) -> Vec<u8> {
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    for y in 0..h {
        for x in 0..w {
            let p = ((y * w + x) * 4) as usize;
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            if dx * dx + dy * dy <= radius * radius {
                out[p..p + 4].copy_from_slice(&fg);
            } else {
                out[p..p + 4].copy_from_slice(&bg);
            }
        }
    }
    out
}

fn check_row10_bugs() {
    println!("=== P24 M0 Row 10 Proof (Synthetic Fixtures) ===");
    // 10(a): Same radius-60 circle in 256x256 square vs 160x320 portrait crop -> resize_exact(256, 256)
    let square = make_centered_circle_rgba(256, 256, 60.0, [20, 22, 26, 255], [240, 240, 240, 255]);
    let portrait =
        make_centered_circle_rgba(160, 320, 60.0, [20, 22, 26, 255], [240, 240, 240, 255]);
    let portrait_png = encode_rgba_png(160, 320, portrait).unwrap();
    let stretched = decode_rgba_image_fit(&portrait_png, 256, 256).unwrap();
    let (rep_stretch, _) = compare_silhouettes_with_overlay(&stretched, &square, 256, 256).unwrap();
    println!(
        "ROW10_ASPECT_DISTORTION: 160x320 portrait vs 256x256 square via decode_rgba_image_fit(256,256) -> IoU={:.4} (precision={:.4}, recall={:.4})",
        rep_stretch.iou, rep_stretch.precision, rep_stretch.recall
    );

    // 10(b): Background RGB (219, 216, 217), character block, and floor shadow #a09896 (160, 152, 150)
    let w = 160u32;
    let h = 160u32;
    let bg = [219u8, 216, 217, 255];
    let shadow = [160u8, 152, 150, 255];
    let fg = [58u8, 71, 92, 255];
    let mut with_shadow = vec![0u8; (w * h * 4) as usize];
    let mut no_shadow = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let p = ((y * w + x) * 4) as usize;
            let in_char = (55..105).contains(&x) && (20..120).contains(&y);
            let in_shadow = (35..125).contains(&x) && (120..145).contains(&y);
            no_shadow[p..p + 4].copy_from_slice(if in_char { &fg } else { &bg });
            with_shadow[p..p + 4].copy_from_slice(if in_char {
                &fg
            } else if in_shadow {
                &shadow
            } else {
                &bg
            });
        }
    }
    let (rep_sh, _) = compare_silhouettes_with_overlay(&with_shadow, &no_shadow, w, h).unwrap();
    println!(
        "ROW10_SHADOW_MATTE: #a09896 shadow on (219,216,217) paper counted as foreground -> IoU={:.4} (recall={:.4}, edge_bottom_delta={:.4})",
        rep_sh.iou, rep_sh.recall, rep_sh.edge_delta_norm[1]
    );
}

fn audit_forma_mesh(label: &str, res: Result<MeshData, String>) {
    match res {
        Err(e) => println!("AUDIT [{label}]: FORMA_ERR -> {e}"),
        Ok(mesh) => {
            let inv = forma_check_invariants(&mesh);
            println!(
                "AUDIT [{label}]: FORMA_OK (verts={}, tris={}, wt={}, nm_edges={})",
                mesh.vertices.len(),
                mesh.indices.len() / 3,
                inv.watertight,
                inv.non_manifold_edges
            );
        }
    }
}

fn check_expressiveness_audit() {
    println!("\n=== P24 M0 Expressiveness Audit (Forma Kernel) ===");
    audit_forma_mesh(
        "revolve_basket",
        forma_revolve_profile(&[(0.10, 0.0), (0.16, 0.12), (0.14, 0.22)], 16),
    );
    audit_forma_mesh("cylinder_limb", Ok(forma_prim_cylinder(0.08, 0.42, 16)));
    let prof = Profile2d {
        points: vec![
            glam::Vec2::new(-0.10, 0.0),
            glam::Vec2::new(0.10, 0.0),
            glam::Vec2::new(0.09, 0.18),
            glam::Vec2::new(-0.09, 0.18),
        ],
    };
    audit_forma_mesh("extrude_bib", forma_extrude_profile(&prof, 0.04));

    println!(
        "FACE_ATLAS_EXPRESSIONS: count={}",
        supported_expressions().len()
    );
}

fn check_gpu_baseline() {
    println!("\n=== P24 M0 Headless GPU Probe ===");
    match RigRenderer::new() {
        Ok(mut renderer) => {
            let spec: RigFilmSpec = serde_json::from_value(json!({
                "actors": [{ "id": "default_hero", "preset": "aria" }],
                "timeline": [{ "t": [0.0, 1.0], "actor": "default_hero", "base": "idle" }]
            }))
            .unwrap();
            let mut scene = RigScene::new(spec, None).unwrap();
            match scene.render_frame_rgba(&mut renderer, 0.0, 256, 256) {
                Ok(rgba) => {
                    let fg = rgba.chunks_exact(4).filter(|p| p[3] >= 128).count();
                    println!("GPU_HEADLESS_OK: rendered 256x256 (opaque_fg_pixels={fg})");
                }
                Err(e) => println!("GPU_RENDER_ERR: {e}"),
            }
        }
        Err(e) => println!("GPU_UNAVAILABLE: {e}"),
    }
}

fn main() {
    check_row10_bugs();
    check_expressiveness_audit();
    check_gpu_baseline();
}
