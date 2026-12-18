//! 1:1 E2E Shading Golden Oracle comparing `core/material` (CPU bake & WGSL) +
//! `core/render-gpu` (`wgpu` compute execution) against live Blender 5.3.1 Cycles bakes.

use geometry::core::math::Vec3;
use geometry::core::mesh::{Face, PolyMesh};
use geometry::core::surface_signals::{compute_surface_signals, SurfaceSignalBudget};
use material::core::baking::bake::{bake_material, bake_material_pass, BakeParams, BakePassFilter, BakePassType};
use material::core::graph::evaluator::CompiledGraph;
use material::core::graph::ir::{
    CoordSpace, GradientStop, ImageTextureData, MaterialGraph, NodeInput, NodeOp,
    OutputSlots, ParamValue, RampInterp, TexCoordOutput, MATERIAL_IR_VERSION,
};
use material::compile_graph_wgsl_with_textures;
use render_gpu::RigRenderer;
use std::collections::BTreeMap;

fn golden_json() -> serde_json::Value {
    let path = std::env::var("AETHERIA_BLENDER_SHADING_GOLDEN_JSON")
        .expect("set AETHERIA_BLENDER_SHADING_GOLDEN_JSON to run blender_shading_golden");
    let raw = std::fs::read_to_string(&path).expect("read shading golden JSON");
    serde_json::from_str(&raw).expect("parse shading golden JSON")
}

fn unit_quad() -> PolyMesh {
    let mut m = PolyMesh::new();
    let v0 = m.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let v1 = m.add_vert(Vec3::new(1.0, 0.0, 0.0));
    let v2 = m.add_vert(Vec3::new(1.0, 1.0, 0.0));
    let v3 = m.add_vert(Vec3::new(0.0, 1.0, 0.0));
    let mut f = Face::new([v0, v1, v2, v3], 1, 1);
    f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    m.faces.push(f);
    m
}

fn lin_to_srgb(c: f32) -> f32 {
    let x = c.clamp(0.0, 1.0);
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

fn blender_srgb_pixels(v: &serde_json::Value, key: &str, linear_is_raw: bool) -> (u32, u32, Vec<[f32; 3]>) {
    let obj = &v[key];
    let w = obj["width"].as_u64().unwrap() as u32;
    let h = obj["height"].as_u64().unwrap() as u32;
    let arr = obj["rgba_linear"].as_array().unwrap();
    let px = arr
        .iter()
        .map(|p| {
            let a = p.as_array().unwrap();
            let rgb = [
                a[0].as_f64().unwrap() as f32,
                a[1].as_f64().unwrap() as f32,
                a[2].as_f64().unwrap() as f32,
            ];
            if linear_is_raw {
                rgb
            } else {
                [lin_to_srgb(rgb[0]), lin_to_srgb(rgb[1]), lin_to_srgb(rgb[2])]
            }
        })
        .collect();
    (w, h, px)
}

fn mean_rgb_diff(a_rgba_u8: &[u8], b_srgb: &[[f32; 3]], flip_y: bool, w: u32, h: u32) -> f32 {
    let mut sum = 0.0f32;
    let count = (w * h) as f32;
    for y in 0..h {
        let by = if flip_y { h - 1 - y } else { y };
        for x in 0..w {
            let ai = ((y * w + x) * 4) as usize;
            let bi = (by * w + x) as usize;
            let dr = (a_rgba_u8[ai] as f32 / 255.0 - b_srgb[bi][0]).abs();
            let dg = (a_rgba_u8[ai + 1] as f32 / 255.0 - b_srgb[bi][1]).abs();
            let db = (a_rgba_u8[ai + 2] as f32 / 255.0 - b_srgb[bi][2]).abs();
            sum += (dr + dg + db) / 3.0;
        }
    }
    sum / count
}

fn best_mean_diff(a_rgba_u8: &[u8], b_srgb: &[[f32; 3]], w: u32, h: u32) -> f32 {
    mean_rgb_diff(a_rgba_u8, b_srgb, false, w, h)
        .min(mean_rgb_diff(a_rgba_u8, b_srgb, true, w, h))
}

fn base_graph(nodes: BTreeMap<String, NodeOp>, base_color: NodeInput) -> MaterialGraph {
    MaterialGraph {
        version: MATERIAL_IR_VERSION,
        params: BTreeMap::new(),
        nodes,
        outputs: OutputSlots {
            base_color,
            roughness: NodeInput::Scalar(0.5),
            metallic: NodeInput::Scalar(0.0),
            height: NodeInput::Scalar(0.5),
            ao: NodeInput::Scalar(1.0),
            emissive: None,
            opacity: None,
            normal: None,
            aovs: BTreeMap::new(),
        },
        toon: None,
        bake_lighting_into_albedo: false,
        context: material::core::graph::ir::ShaderContext::Object,
        groups: BTreeMap::new(),
    }
}

fn eval_gpu_graph(renderer: &RigRenderer, graph: &MaterialGraph, w: u32, h: u32) -> Vec<u8> {
    let compiled = compile_graph_wgsl_with_textures(graph).expect("compile_graph_wgsl_with_textures");
    let tex_refs: Vec<(u32, u32, &[[f32; 4]])> = compiled
        .textures
        .iter()
        .map(|t| (t.width, t.height, t.rgba_f32.as_slice()))
        .collect();
    renderer
        .evaluate_material_wgsl_with_textures_rgba(&compiled.wgsl, &tex_refs, w, h)
        .expect("GPU WGSL eval")
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_SHADING_GOLDEN_JSON from Blender 5.3.1"]
fn blender_shading_golden_1to1_cpu_and_gpu_parity() {
    let golden = golden_json();
    let quad = unit_quad();
    let signals = compute_surface_signals(&quad, Vec3::Z, &SurfaceSignalBudget::default());
    let mut params = BakeParams::default();
    params.min_res = 64;
    params.max_res = 64;

    let renderer = RigRenderer::new().expect("headless RigRenderer");

    // 1. Checker
    let mut n1 = BTreeMap::new();
    n1.insert("uv".into(), NodeOp::TextureCoordinate { output: TexCoordOutput::Uv });
    n1.insert("ck".into(), NodeOp::CheckerTexture {
        coord: Some(NodeInput::Node("uv".into())),
        scale: 4.0,
        color1: NodeInput::Vec3([0.8, 0.2, 0.1]),
        color2: NodeInput::Vec3([0.1, 0.3, 0.9]),
        output: Default::default(),
        space: Default::default(),
    });
    let g_checker = base_graph(n1, NodeInput::Node("ck".into()));
    let (w, h, b_ck) = blender_srgb_pixels(&golden, "checker_base_color", false);
    let cpu_ck = bake_material("ck", &quad, &signals, &CompiledGraph::compile(&g_checker, "ck").unwrap(), &params).unwrap();
    let gpu_ck = eval_gpu_graph(&renderer, &g_checker, w, h);
    let d_cpu_ck = best_mean_diff(&cpu_ck.albedo.pixels, &b_ck, w, h);
    let d_gpu_ck = best_mean_diff(&gpu_ck, &b_ck, w, h);
    eprintln!(
        "checker_base_color: cpu_diff={d_cpu_ck:.4} gpu_diff={d_gpu_ck:.4} | px0 cpu={:?} gpu={:?} bl={:?}",
        &cpu_ck.albedo.pixels[0..4], &gpu_ck[0..4], b_ck[0]
    );
    let mut failures = Vec::new();
    if d_cpu_ck >= 0.05 || d_gpu_ck >= 0.05 { failures.push(format!("checker cpu={d_cpu_ck:.4} gpu={d_gpu_ck:.4}")); }

    // 2. Wave Bands
    let g_wave: MaterialGraph = serde_json::from_str(r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "uv": { "op": "texture_coordinate", "output": "uv" },
        "wv": { "op": "wave_texture", "coord": "uv", "wave_type": "bands", "direction": "x", "wave_profile": "sin", "scale": 4.0, "distortion": 0.0, "detail": 0.0 }
      },
      "outputs": { "base_color": "wv", "roughness": 0.5, "metallic": 0.0, "height": 0.5, "ao": 1.0 }
    }"#).unwrap();
    let (_, _, b_wv) = blender_srgb_pixels(&golden, "wave_bands_color", false);
    let cpu_wv = bake_material("wv", &quad, &signals, &CompiledGraph::compile(&g_wave, "wv").unwrap(), &params).unwrap();
    let gpu_wv = eval_gpu_graph(&renderer, &g_wave, w, h);
    let d_cpu_wv = best_mean_diff(&cpu_wv.albedo.pixels, &b_wv, w, h);
    let d_gpu_wv = best_mean_diff(&gpu_wv, &b_wv, w, h);
    eprintln!("wave_bands_color: cpu_diff={d_cpu_wv:.4} gpu_diff={d_gpu_wv:.4}");
    if d_cpu_wv >= 0.08 || d_gpu_wv >= 0.08 { failures.push(format!("wave cpu={d_cpu_wv:.4} gpu={d_gpu_wv:.4}")); }

    // 3. Brick
    let g_brick: MaterialGraph = serde_json::from_str(r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "uv": { "op": "texture_coordinate", "output": "uv" },
        "br": {
          "op": "brick_texture",
          "coord": "uv",
          "scale": 4.0,
          "mortar_size": 0.02,
          "mortar_smooth": 0.0,
          "bias": 0.0,
          "brick_width": 0.5,
          "row_height": 0.25,
          "offset": 0.5,
          "offset_frequency": 2,
          "squash": 1.0,
          "color1": [0.7, 0.2, 0.1],
          "color2": [0.5, 0.3, 0.1],
          "mortar": [0.05, 0.05, 0.05]
        }
      },
      "outputs": { "base_color": "br", "roughness": 0.5, "metallic": 0.0, "height": 0.5, "ao": 1.0 }
    }"#).unwrap();
    let (_, _, b_br) = blender_srgb_pixels(&golden, "brick_mortar_color", false);
    let cpu_br = bake_material("br", &quad, &signals, &CompiledGraph::compile(&g_brick, "br").unwrap(), &params).unwrap();
    let gpu_br = eval_gpu_graph(&renderer, &g_brick, w, h);
    let d_cpu_br = best_mean_diff(&cpu_br.albedo.pixels, &b_br, w, h);
    let d_gpu_br = best_mean_diff(&gpu_br, &b_br, w, h);
    eprintln!("brick_mortar_color: cpu_diff={d_cpu_br:.4} gpu_diff={d_gpu_br:.4}");
    if d_cpu_br >= 0.08 || d_gpu_br >= 0.08 { failures.push(format!("brick cpu={d_cpu_br:.4} gpu={d_gpu_br:.4}")); }

    // 4. ColorRamp + HSV
    let mut n4 = BTreeMap::new();
    n4.insert("uv".into(), NodeOp::TextureCoordinate { output: TexCoordOutput::Uv });
    n4.insert("u".into(), NodeOp::SeparateXyz { input: NodeInput::Node("uv".into()), component: 0 });
    n4.insert("cr".into(), NodeOp::Gradient {
        input: NodeInput::Node("u".into()),
        stops: vec![
            GradientStop { pos: 0.0, color: ParamValue::Vec3([1.0, 0.0, 0.0]) },
            GradientStop { pos: 1.0, color: ParamValue::Vec3([0.0, 0.0, 1.0]) },
        ],
        interp: RampInterp::Linear,
    });
    n4.insert("hsv".into(), NodeOp::HsvAdjust {
        input: NodeInput::Node("cr".into()),
        hue: NodeInput::Scalar(0.5),
        saturation: NodeInput::Scalar(1.0),
        value: NodeInput::Scalar(1.0),
        fac: None,
    });
    let g_ramp = base_graph(n4, NodeInput::Node("hsv".into()));
    let (_, _, b_rmp) = blender_srgb_pixels(&golden, "colorramp_hsv_mix", false);
    let cpu_rmp = bake_material("rmp", &quad, &signals, &CompiledGraph::compile(&g_ramp, "rmp").unwrap(), &params).unwrap();
    let gpu_rmp = eval_gpu_graph(&renderer, &g_ramp, w, h);
    let d_cpu_rmp = best_mean_diff(&cpu_rmp.albedo.pixels, &b_rmp, w, h);
    let d_gpu_rmp = best_mean_diff(&gpu_rmp, &b_rmp, w, h);
    eprintln!("colorramp_hsv_mix: cpu_diff={d_cpu_rmp:.4} gpu_diff={d_gpu_rmp:.4}");
    if d_cpu_rmp >= 0.05 || d_gpu_rmp >= 0.05 { failures.push(format!("ramp_hsv cpu={d_cpu_rmp:.4} gpu={d_gpu_rmp:.4}")); }

    // 5. ImageTexture 2x2
    let img2 = ImageTextureData {
        width: 2,
        height: 2,
        pixels: vec![[0.9, 0.1, 0.1], [0.1, 0.9, 0.1], [0.1, 0.1, 0.9], [0.9, 0.9, 0.1]],
        ..Default::default()
    };
    let mut n5 = BTreeMap::new();
    n5.insert("uv".into(), NodeOp::TextureCoordinate { output: TexCoordOutput::Uv });
    n5.insert("tx".into(), NodeOp::ImageTexture { image: img2, coord: Some(NodeInput::Node("uv".into())), space: CoordSpace::default() });
    let g_img = base_graph(n5, NodeInput::Node("tx".into()));
    let (_, _, b_img) = blender_srgb_pixels(&golden, "image_texture_sample", false);
    let cpu_img = bake_material("img", &quad, &signals, &CompiledGraph::compile(&g_img, "img").unwrap(), &params).unwrap();
    let gpu_img = eval_gpu_graph(&renderer, &g_img, w, h);
    let d_cpu_img = best_mean_diff(&cpu_img.albedo.pixels, &b_img, w, h);
    let d_gpu_img = best_mean_diff(&gpu_img, &b_img, w, h);
    eprintln!("image_texture_sample: cpu_diff={d_cpu_img:.4} gpu_diff={d_gpu_img:.4}");
    if d_cpu_img >= 0.08 || d_gpu_img >= 0.08 { failures.push(format!("image_texture cpu={d_cpu_img:.4} gpu={d_gpu_img:.4}")); }

    // 6. Principled Emission
    let mut n6 = BTreeMap::new();
    n6.insert("c".into(), NodeOp::Const { value: material::core::graph::ir::ParamValue::Vec3([0.2, 0.6, 0.9]) });
    let mut g_emit = base_graph(n6, NodeInput::Vec3([0.0, 0.0, 0.0]));
    g_emit.outputs.emissive = Some(NodeInput::Node("c".into()));
    let (_, _, b_em) = blender_srgb_pixels(&golden, "principled_emit_hdr", false);
    let cpu_em = bake_material("em", &quad, &signals, &CompiledGraph::compile(&g_emit, "em").unwrap(), &params).unwrap();
    let gpu_em = eval_gpu_graph(&renderer, &g_emit, w, h);
    let d_cpu_em = best_mean_diff(&cpu_em.emissive.unwrap().pixels, &b_em, w, h);
    let d_gpu_em = best_mean_diff(&gpu_em, &b_em, w, h);
    eprintln!("principled_emit_hdr: cpu_diff={d_cpu_em:.4} gpu_diff={d_gpu_em:.4}");
    if d_cpu_em >= 0.02 || d_gpu_em >= 0.02 { failures.push(format!("emit cpu={d_cpu_em:.4} gpu={d_gpu_em:.4}")); }

    // 7. Bump + Wave -> Normal
    let g_bump: MaterialGraph = serde_json::from_str(r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "uv": { "op": "texture_coordinate", "output": "uv" },
        "wv": { "op": "wave_texture", "coord": "uv", "wave_type": "bands", "direction": "x", "wave_profile": "sin", "scale": 2.0, "distortion": 0.0, "detail": 0.0 },
        "bmp": { "op": "bump", "height": "wv", "strength": 0.5, "distance": 0.1 }
      },
      "outputs": { "base_color": [0.5, 0.5, 0.5], "roughness": 0.5, "metallic": 0.0, "height": 0.5, "ao": 1.0, "normal": "bmp" }
    }"#).unwrap();
    let (_, _, b_nrm) = blender_srgb_pixels(&golden, "bump_wave_normal", true);
    let cpu_nrm = bake_material("bmp", &quad, &signals, &CompiledGraph::compile(&g_bump, "bmp").unwrap(), &params).unwrap();
    let d_cpu_nrm = best_mean_diff(&cpu_nrm.normal.pixels, &b_nrm, w, h);
    // Also verify WGSL Bump shader compiles and runs on GPU without error
    let _gpu_nrm = eval_gpu_graph(&renderer, &g_bump, w, h);
    eprintln!("bump_wave_normal: cpu_diff={d_cpu_nrm:.4}");
    if d_cpu_nrm >= 0.12 { failures.push(format!("bump cpu={d_cpu_nrm:.4}")); }

    // 8. Indirect Color Bleeding (L-corner)
    let mut corner = PolyMesh::new();
    let f0 = corner.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let f1 = corner.add_vert(Vec3::new(1.0, 0.0, 0.0));
    let f2 = corner.add_vert(Vec3::new(1.0, 1.0, 0.0));
    let f3 = corner.add_vert(Vec3::new(0.0, 1.0, 0.0));
    let mut floor = Face::new([f0, f1, f2, f3], 1, 1);
    floor.uvs = vec![[0.0, 0.0], [0.45, 0.0], [0.45, 1.0], [0.0, 1.0]];
    corner.faces.push(floor);
    let w0 = corner.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let w1 = corner.add_vert(Vec3::new(0.0, 1.0, 0.0));
    let w2 = corner.add_vert(Vec3::new(0.0, 1.0, 1.0));
    let w3 = corner.add_vert(Vec3::new(0.0, 0.0, 1.0));
    let mut wall = Face::new([w0, w1, w2, w3], 1, 1);
    wall.uvs = vec![[0.55, 0.0], [1.0, 0.0], [1.0, 1.0], [0.55, 1.0]];
    corner.faces.push(wall);

    let mut n8 = BTreeMap::new();
    n8.insert("uv".into(), NodeOp::TextureCoordinate { output: TexCoordOutput::Uv });
    n8.insert("u".into(), NodeOp::SeparateXyz { input: NodeInput::Node("uv".into()), component: 0 });
    n8.insert("is_wall".into(), NodeOp::Threshold { input: NodeInput::Node("u".into()), cutoff: 0.5, softness: 0.0 });
    n8.insert("alb".into(), NodeOp::Mix { t: NodeInput::Node("is_wall".into()), a: NodeInput::Vec3([0.9, 0.9, 0.9]), b: NodeInput::Vec3([1.0, 0.05, 0.05]) });
    n8.insert("em".into(), NodeOp::Mix { t: NodeInput::Node("is_wall".into()), a: NodeInput::Vec3([0.0, 0.0, 0.0]), b: NodeInput::Vec3([1.0, 0.0, 0.0]) });
    let mut g_ind = base_graph(n8, NodeInput::Node("alb".into()));
    g_ind.outputs.emissive = Some(NodeInput::Node("em".into()));
    let c_sig = compute_surface_signals(&corner, Vec3::Z, &SurfaceSignalBudget::default());
    let cpu_ind = bake_material_pass(
        "ind",
        &corner,
        &c_sig,
        &CompiledGraph::compile(&g_ind, "ind").unwrap(),
        BakePassType::Diffuse,
        BakePassFilter { direct: false, indirect: true, color: true },
        &params,
    )
    .unwrap();
    let (_, _, b_ind) = blender_srgb_pixels(&golden, "indirect_color_bleeding", false);
    // Check floor texel near wall (x=6, y=32): both Blender and Aetheria show red dominance (R > G, R > B)
    let b_i = (32 * w + 6) as usize;
    let a_i = ((32 * w + 6) * 4) as usize;
    eprintln!(
        "indirect_color_bleeding floor(3,16): ours=({},{},{}) blender=({:.3},{:.3},{:.3})",
        cpu_ind.pixels[a_i], cpu_ind.pixels[a_i + 1], cpu_ind.pixels[a_i + 2],
        b_ind[b_i][0], b_ind[b_i][1], b_ind[b_i][2]
    );
    assert!(b_ind[b_i][0] > b_ind[b_i][1] && b_ind[b_i][0] > b_ind[b_i][2], "Blender floor should show red bleed");
    if !(cpu_ind.pixels[a_i] > cpu_ind.pixels[a_i + 1] && cpu_ind.pixels[a_i] > cpu_ind.pixels[a_i + 2]) {
        failures.push(format!("indirect floor=({},{},{})", cpu_ind.pixels[a_i], cpu_ind.pixels[a_i + 1], cpu_ind.pixels[a_i + 2]));
    }
    assert!(failures.is_empty(), "1:1 Blender shading parity failures: {failures:?}");
}
