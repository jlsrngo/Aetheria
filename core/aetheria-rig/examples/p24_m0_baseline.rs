//! Prompt 24 M0 Baseline & Expressiveness Audit (NEW file only; zero existing code edits).
//! Measures:
//! 1. Row 10(a) proof: decode_rgba_image_fit resize_exact aspect distortion vs uniform scale
//! 2. Row 10(b) proof: corner RGB L1 > 42 matte false-positive on floor shadow #a09896
//! 3. Lampiran B + row 16(a)-(f): real CompiledBlueprint mini compilation tests for every primitive
//! 4. Headless GPU probe on this machine (reporting honest adapter presence)

use aetheria_rig::character_blueprint::{CharacterBlueprintSpec, CompiledBlueprint};
use aetheria_rig::face_atlas::supported_expressions;
use aetheria_rig::renderer::RigRenderer;
use aetheria_rig::silhouette_qa::{compare_silhouettes_with_overlay, decode_rgba_image_fit};
use aetheria_rig::{encode_rgba_png, RigFilmSpec, RigScene};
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
    let portrait = make_centered_circle_rgba(160, 320, 60.0, [20, 22, 26, 255], [240, 240, 240, 255]);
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
            with_shadow[p..p + 4].copy_from_slice(if in_char { &fg } else if in_shadow { &shadow } else { &bg });
        }
    }
    let (rep_sh, _) = compare_silhouettes_with_overlay(&with_shadow, &no_shadow, w, h).unwrap();
    println!(
        "ROW10_SHADOW_MATTE: #a09896 shadow on (219,216,217) paper counted as foreground -> IoU={:.4} (recall={:.4}, edge_bottom_delta={:.4})",
        rep_sh.iou, rep_sh.recall, rep_sh.edge_delta_norm[1]
    );
}

fn test_mini_blueprint(label: &str, bp_json: serde_json::Value) {
    match serde_json::from_value::<CharacterBlueprintSpec>(bp_json) {
        Err(e) => println!("AUDIT [{label}]: PARSE_ERR -> {e}"),
        Ok(spec) => match CompiledBlueprint::compile(&spec, label) {
            Ok(comp) => println!(
                "AUDIT [{label}]: COMPILE_OK (verts={}, tris={}, unifiedBase={})",
                comp.vertex_count,
                comp.triangle_count,
                comp.has_unified_base()
            ),
            Err(e) => println!("AUDIT [{label}]: COMPILE_ERR -> {e}"),
        },
    }
}

fn check_expressiveness_audit() {
    println!("\n=== P24 M0 Expressiveness Audit (Lampiran B + Row 16) ===");
    test_mini_blueprint("base_unified_morphs", json!({
        "schema": "aetheria.character-blueprint/v1",
        "name": "base_morphs",
        "base": {
            "unifiedAnime": true,
            "morphs": { "headRatio": 0.92, "cheekFullness": 0.25, "jawWidth": 0.95, "shoulderWidth": 0.95, "limbSlimness": 1.0 }
        },
        "parts": []
    }));

    test_mini_blueprint("revolve_plus_decal_repeat_hatch", json!({
        "schema": "aetheria.character-blueprint/v1",
        "name": "revolve_basket",
        "base": { "unifiedAnime": false },
        "parts": [{
            "id": "basket",
            "geometry": { "kind": "revolve", "points": [[0.10, 0.0], [0.16, 0.12], [0.14, 0.22]], "radialSegments": 16 },
            "attachBone": "Pelvis",
            "color": "#b07c56",
            "paint": {
                "version": 1, "size": [128, 128],
                "ops": [
                    { "op": "fill", "color": "#b07c56" },
                    { "op": "hatch", "x": 0, "y": 0, "w": 128, "h": 128, "spacing": 12, "angleDeg": 35.0, "color": "#7d5536", "strokeWidth": 2.0 },
                    { "op": "repeat", "count": 4, "dx": 28, "dy": 0, "op_ref": { "op": "ellipse", "cx": 16, "cy": 24, "rx": 6, "ry": 6, "color": "#1d1314" } }
                ]
            }
        }]
    }));

    // Row 16(a) check: does tube_lathe accept standard bone chain on ThighL/ShinL/FootL?
    test_mini_blueprint("row16a_tube_lathe_on_standard_leg_bones", json!({
        "schema": "aetheria.character-blueprint/v1",
        "name": "leg_lathe",
        "base": { "unifiedAnime": false },
        "parts": [{
            "id": "balloon_pant",
            "geometry": { "kind": "tube_lathe", "chain": "ThighL", "profileWidth": [0.10, 0.16, 0.06], "radialSegments": 12 },
            "skin": { "bones": ["ThighL", "ShinL", "FootL"] },
            "color": "#3a475c"
        }]
    }));

    // Row 16(a) alt: tube_lathe on custom bone chain with skin.bones including SpineUpper/Neck/Head
    test_mini_blueprint("row16a_custom_chain_plus_standard_skin_bones", json!({
        "schema": "aetheria.character-blueprint/v1",
        "name": "custom_chain",
        "skeleton": {
            "mode": "humanoid22",
            "customChains": [{
                "name": "hair_curl", "attach": "Head", "segments": 3, "length": 0.30, "dir": [0.2, -1.0, 0.0], "mirrorX": "R", "spring": "cloth"
            }]
        },
        "base": { "unifiedAnime": false },
        "parts": [{
            "id": "hair_tail",
            "geometry": { "kind": "tube_lathe", "chain": "hair_curl", "profileWidth": [0.05, 0.06, 0.03], "radialSegments": 10 },
            "skin": { "bones": ["Head", "Neck"] },
            "color": "#764c37"
        }]
    }));

    // Row 16(b): Does BlueprintPartSpec support offset on attachBone, or only origin of attachBone?
    test_mini_blueprint("row16b_attach_bone_basket_on_pelvis", json!({
        "schema": "aetheria.character-blueprint/v1",
        "name": "basket_attach",
        "base": { "unifiedAnime": false },
        "parts": [{
            "id": "basket_attach",
            "geometry": { "kind": "revolve", "points": [[0.10, 0.0], [0.16, 0.12], [0.14, 0.22]], "radialSegments": 16 },
            "attachBone": "Pelvis",
            "offset": [0.20, -0.05, 0.05],
            "color": "#b07c56"
        }]
    }));

    // Extrude bib + vector2d ribbon_2d cross straps + skin on SpineUpper/Pelvis
    test_mini_blueprint("bib_extrude_and_ribbon_straps", json!({
        "schema": "aetheria.character-blueprint/v1",
        "name": "overalls",
        "base": { "unifiedAnime": false },
        "parts": [
            {
                "id": "bib",
                "geometry": { "kind": "extrude", "points": [[-0.10, 0.0], [0.10, 0.0], [0.09, 0.18], [-0.09, 0.18]], "depth": 0.04 },
                "skin": { "bones": ["SpineUpper", "SpineLower"] },
                "color": "#3a475c"
            },
            {
                "id": "strap_x",
                "vector2d": { "shape": "ribbon", "strokePoints": [[-0.08, 0.16], [0.0, 0.06], [0.08, -0.04]], "width": 0.028 },
                "attachBone": "SpineUpper",
                "color": "#3a475c"
            }
        ]
    }));

    println!("FACE_ATLAS_EXPRESSIONS: count={}", supported_expressions().len());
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
