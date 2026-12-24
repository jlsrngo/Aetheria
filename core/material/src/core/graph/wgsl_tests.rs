use super::*;

#[test]
fn kmot_mat9_wgsl_codegen_supported_and_unsupported() {
    let json = r#"{
      "version": 1,
      "params": { "tint": [0.8, 0.2, 0.1], "glow": 0.5 },
      "nodes": {
        "p_tint": { "op": "param", "name": "tint" },
        "p_glow": { "op": "param", "name": "glow" },
        "pr": { "op": "principled", "base_color": "p_tint", "roughness": 0.4 },
        "s2r": { "op": "shader_to_rgb", "input": "pr" },
        "bc": { "op": "bright_contrast", "input": "s2r", "bright": 0.05, "contrast": 0.2 },
        "fr": { "op": "fresnel", "ior": 1.5 },
        "c": { "op": "const", "value": 0.5 }
      },
      "outputs": { "base_color": "bc", "roughness": "fr", "metallic": "c", "height": "p_glow", "ao": "c" }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse");
    let wgsl = compile_graph_wgsl(&graph).expect("wgsl compile");
    assert!(wgsl.contains("struct GraphParams"), "params struct missing");
    assert!(wgsl.contains("p_tint: vec3<f32>"), "vec3 param field missing:\n{wgsl}");
    assert!(wgsl.contains("p_glow: f32"), "scalar param field missing");
    assert!(wgsl.contains("fn eval_graph"), "entry function missing");
    assert!(wgsl.contains("fresnel_dielectric"), "fresnel helper missing");
    assert!(wgsl.contains("return GraphOut("), "return missing");

    let bad = r#"{
      "version": 1, "params": {},
      "nodes": {
        "n": { "op": "noise", "kind": "perlin", "scale": 4.0 },
        "c": { "op": "const", "value": 0.5 }
      },
      "outputs": { "base_color": "n", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }
    }"#;
    let g2: MaterialGraph = serde_json::from_str(bad).expect("parse noise");
    let noise_wgsl = compile_graph_wgsl(&g2).expect("noise must compile in WGSL");
    assert!(noise_wgsl.contains("blender_noise_fbm_3d("), "expected blender_noise_fbm_3d: {noise_wgsl}");
}

#[test]
fn bevel_and_vector_transform_eval_and_wgsl_compile() {
    let bevel_json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "c": { "op": "const", "value": 0.5 },
        "bev": { "op": "bevel", "radius": 1.0, "samples": 4 }
      },
      "outputs": { "base_color": "bev", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }
    }"#;
    let g_bev: MaterialGraph = serde_json::from_str(bevel_json).expect("parse bevel");
    let wgsl_err = compile_graph_wgsl(&g_bev).unwrap_err();
    assert!(
        wgsl_err.contains("[CHECK]") && wgsl_err.contains("'bev'"),
        "GPU WGSL must explicitly reject shader bevel node: {wgsl_err}"
    );

    let compiled = crate::core::graph::evaluator::CompiledGraph::compile(&g_bev, "test_bev").expect("compile bevel graph");
    let sample = crate::core::graph::evaluator::SurfaceSample {
        position_obj: [0.0, 0.0, 0.0],
        position_world: [0.5, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
        bent_normal: [1.0, 0.0, 0.0],
        edge_wear: 0.5,
        ..Default::default()
    };
    let out = compiled.evaluate(&sample);
    assert!(out.base_color[0] > 0.3 && out.base_color[2] > 0.3, "CPU bevel proxy nrm={:?}", out.base_color);

    let vt_json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "c": { "op": "const", "value": 0.5 },
        "vt": {
          "op": "vector_transform",
          "vector": [0.2, 0.3, 0.4],
          "kind": "point",
          "convert_from": "object",
          "convert_to": "world"
        }
      },
      "outputs": { "base_color": "vt", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }
    }"#;
    let g_vt: MaterialGraph = serde_json::from_str(vt_json).expect("parse vt");
    let wgsl = compile_graph_wgsl(&g_vt).expect("compile vector_transform wgsl");
    assert!(wgsl.contains("eval_graph"));
    let compiled_vt = crate::core::graph::evaluator::CompiledGraph::compile(&g_vt, "test_vt").expect("compile vector_transform graph");
    let out_vt = compiled_vt.evaluate(&sample);
    assert!((out_vt.base_color[0] - 0.7).abs() < 1e-5, "vt={:?}", out_vt.base_color);

    for model in ["nishita", "hosek_wilkie"] {
        let sky_json = format!(
            r#"{{
              "version": 1,
              "params": {{}},
              "context": "world",
              "nodes": {{
                "sky": {{ "op": "sky_texture", "model": "{model}", "sun_elevation": 0.5, "sun_rotation": 0.0, "turbidity": 2.2 }},
                "c": {{ "op": "const", "value": 0.5 }}
              }},
              "outputs": {{ "base_color": "sky", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }}
            }}"#
        );
        let g_sky: MaterialGraph = serde_json::from_str(&sky_json).expect("parse sky");
        if model == "nishita" {
            let gpu_wgsl = compile_graph_wgsl(&g_sky).expect("WGSL must compile nishita");
            assert!(gpu_wgsl.contains("nishita_sky("), "WGSL must emit nishita_sky: {gpu_wgsl}");
        } else {
            let cpu_err = crate::core::graph::evaluator::CompiledGraph::compile(&g_sky, "test_sky").unwrap_err();
            assert!(cpu_err.contains("[CHECK]") && cpu_err.contains("sky_texture"), "CPU must reject {model}: {cpu_err}");
            let gpu_err = compile_graph_wgsl(&g_sky).unwrap_err();
            assert!(gpu_err.contains("[CHECK]"), "WGSL must reject {model}: {gpu_err}");
        }
    }
}

#[test]
fn mat01_mat08_principled_sockets_mapping_and_normal_output_compile_and_eval() {
    let json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "uv": { "op": "uv_map", "uv_map": "UVMap" },
        "map": {
          "op": "mapping",
          "vector": "uv",
          "location": [0.1, 0.2, 0.0],
          "rotation": [0.0, 0.0, 0.0],
          "scale": [2.0, 2.0, 1.0],
          "vector_type": "point"
        },
        "nm": { "op": "normal_map", "color": [0.75, 0.5, 0.9], "strength": 1.0, "space": "tangent" },
        "pr": {
          "op": "principled",
          "base_color": [0.2, 0.4, 0.8],
          "metallic": 0.9,
          "roughness": 0.15,
          "ior": 1.65,
          "alpha": 0.7,
          "normal": "nm",
          "subsurface_weight": 0.35,
          "transmission_weight": 0.25,
          "coat_weight": 0.8,
          "coat_roughness": 0.05,
          "sheen_weight": 0.4
        }
      },
      "outputs": {
        "base_color": "pr",
        "roughness": 0.5,
        "metallic": 0.0,
        "height": 0.0,
        "ao": 1.0,
        "aovs": { "mapped": "map" }
      }
    }"#;
    let g: MaterialGraph = serde_json::from_str(json).expect("parse MAT-01/MAT-08 graph");
    let wgsl = compile_graph_wgsl(&g).expect("wgsl compile");
    assert!(wgsl.contains("euler_xyz_rotate"), "mapping rotation missing");
    assert!(wgsl.contains("normal: vec3<f32>"), "GraphOut.normal missing");

    let compiled = crate::core::graph::evaluator::CompiledGraph::compile(&g, "mat01").expect("compile mat01 graph");
    let (ev, aovs) = compiled.evaluate_with_aovs(&crate::core::graph::evaluator::SurfaceSample::default());
    assert!((ev.metallic - 0.9).abs() < 1e-5, "metallic not propagated: {}", ev.metallic);
    assert!((ev.roughness - 0.15).abs() < 1e-5, "roughness not propagated: {}", ev.roughness);
    assert!((ev.opacity - 0.7).abs() < 1e-5, "alpha not propagated: {}", ev.opacity);
    assert!((ev.ior - 1.65).abs() < 1e-5);
    assert!((ev.subsurface_weight - 0.35).abs() < 1e-5);
    assert!((ev.transmission_weight - 0.25).abs() < 1e-5);
    assert!((ev.coat_weight - 0.8).abs() < 1e-5);
    assert!((ev.coat_roughness - 0.05).abs() < 1e-5);
    assert!((ev.sheen_weight - 0.4).abs() < 1e-5);
    let nrm = ev.normal.expect("normal propagated from Principled");
    assert!(nrm[0] > 0.2 && nrm[2] > 0.5, "unexpected normal={nrm:?}");
    let mapped = aovs.get("mapped").expect("mapped AOV").as_vec3();
    assert!((mapped[0] - 1.1).abs() < 1e-5 && (mapped[1] - 1.2).abs() < 1e-5, "mapped={mapped:?}");
}

#[test]
fn mat01_mat03_all_principled_sockets_and_wave_gabor_wgsl() {
    let json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "w": { "op": "wave_texture", "scale": 4.0, "distortion": 1.2 },
        "g": { "op": "gabor_texture", "scale": 3.0, "frequency": 2.0 },
        "pr": {
          "op": "principled",
          "base_color": [0.7, 0.4, 0.2],
          "roughness": "w",
          "metallic": "g",
          "tangent": [0.0, 1.0, 0.0],
          "subsurface_radius": [0.8, 0.3, 0.2],
          "subsurface_scale": 0.12,
          "specular_ior_level": 0.65,
          "anisotropic": 0.45,
          "coat_ior": 1.75,
          "sheen_roughness": 0.28,
          "sheen_tint": [0.9, 0.6, 0.4]
        },
        "c": { "op": "const", "value": 0.5 }
      },
      "outputs": { "base_color": "pr", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse MAT-01/MAT-03 graph");
    let wgsl = compile_graph_wgsl(&graph).expect("WaveTexture + GaborTexture must compile to WGSL");
    assert!(wgsl.contains("wave_tex_fac") && wgsl.contains("gabor_tex_fac"));
    let compiled = crate::core::graph::evaluator::CompiledGraph::compile(&graph, "mat01_03").expect("compile mat01_03 graph");
    let ev = compiled.evaluate(&crate::core::graph::evaluator::SurfaceSample::default());
    assert!((ev.coat_ior - 1.75).abs() < 1e-5);
    assert!((ev.sheen_roughness - 0.28).abs() < 1e-5);
    assert!((ev.sheen_tint[0] - 0.9).abs() < 1e-5);
    assert!((ev.subsurface_scale - 0.12).abs() < 1e-5);
    assert!((ev.subsurface_radius[0] - 0.8).abs() < 1e-5);
    assert!((ev.specular_ior_level - 0.65).abs() < 1e-5);
    assert!((ev.anisotropic - 0.45).abs() < 1e-5);
    assert_eq!(ev.tangent, Some([0.0, 1.0, 0.0]));
}

#[test]
fn mat02_mat03_vector_rotate_mix_rotation_and_brick_wgsl() {
    let json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "vr": { "op": "vector_rotate", "vector": [1.0, 0.0, 0.0], "rotation": [0.0, 0.0, 1.0], "angle": 1.57, "mode": "axis_angle" },
        "mr": { "op": "mix_rotation", "a": [0.0, 0.0, 0.0], "b": [0.0, 0.0, 1.57], "t": 0.5 },
        "brk": {
          "op": "brick_texture",
          "coord": "vr",
          "color1": "mr",
          "color2": [0.2, 0.4, 0.6],
          "mortar": [0.05, 0.05, 0.05],
          "scale": 3.0,
          "mortar_size": 0.04,
          "mortar_smooth": 0.02,
          "bias": 0.1,
          "brick_width": 0.5,
          "row_height": 0.25,
          "offset": 0.5,
          "offset_frequency": 3,
          "squash": 1.5,
          "squash_frequency": 4,
          "output": "color",
          "seed": 11
        },
        "c": { "op": "const", "value": 0.5 }
      },
      "outputs": { "base_color": "brk", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse MAT-02/MAT-03 graph");
    let wgsl = compile_graph_wgsl(&graph).expect("VectorRotate + MixRotation + Brick WGSL must compile");
    assert!(wgsl.contains("vector_rotate_op"));
    assert!(wgsl.contains("mix_rotation_op"));
    assert!(wgsl.contains("brick_mortar_fac("));
}

#[test]
fn mat02_mat08_non_separable_blend_cubic_ramp_white_noise_magic_wgsl() {
    let json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "wn": { "op": "white_noise", "seed": 7 },
        "mg": { "op": "magic_texture", "scale": 2.0, "distortion": 1.5, "depth": 3 },
        "bl": { "op": "blend", "mode": "hue", "a": "mg", "b": [0.2, 0.8, 0.3], "factor": 0.6 },
        "gr": {
          "op": "gradient",
          "input": "wn",
          "interp": "cardinal",
          "stops": [
            { "pos": 0.0, "color": [0.1, 0.1, 0.2] },
            { "pos": 0.5, "color": [0.5, 0.4, 0.3] },
            { "pos": 1.0, "color": [0.9, 0.8, 0.7] }
          ]
        },
        "es": { "op": "eevee_specular", "base_color": "bl", "roughness": 0.25 },
        "ss": { "op": "subsurface_scattering", "color": "gr", "scale": 0.1 },
        "mx": { "op": "mix_shader", "fac": 0.5, "a": "es", "b": "ss" },
        "c": { "op": "const", "value": 0.5 }
      },
      "outputs": { "base_color": "mx", "roughness": "c", "metallic": "c", "height": "wn", "ao": "c" }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse MAT-02/MAT-08 graph");
    let wgsl = compile_graph_wgsl(&graph).expect("WGSL must compile non-separable blend + cardinal + white_noise + magic + eevee_specular + sss");
    assert!(wgsl.contains("blend_non_sep"));
    assert!(wgsl.contains("catmull_rom_vec3"));
    assert!(wgsl.contains("wave_hash3"));
    assert!(wgsl.contains("magic_tex_rgb"));
}

#[test]
fn mat01_mat02_mat08_wgsl_graph_out_cells_particle_point_info() {
    let json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "cel": { "op": "cells", "scale": 4.0, "jitter": 0.9, "mode": "f1" },
        "pa": { "op": "particle_info", "output": "random" },
        "pt": { "op": "point_info", "output": "radius" },
        "pr": {
          "op": "principled",
          "base_color": [0.8, 0.5, 0.3],
          "ior": 1.48,
          "coat_weight": 0.7,
          "thin_film_thickness": 320.0,
          "thin_film_ior": 1.42,
          "transmission_dispersion_scale": 0.35,
          "transmission_dispersion_abbe_number": 45.0
        },
        "c": { "op": "const", "value": 0.5 }
      },
      "outputs": { "base_color": "pr", "roughness": "cel", "metallic": "pa", "height": "pt", "ao": "c" }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse MAT-01/02/08 graph");
    let wgsl = compile_graph_wgsl(&graph).expect("WGSL must compile Cells + ParticleInfo + PointInfo + expanded GraphOut");
    assert!(wgsl.contains("voronoi_cells_eval"));
    assert!(wgsl.contains("thin_film_thickness: f32"));
    assert!(wgsl.contains("coat_weight: f32"));
    let cg = crate::core::graph::evaluator::CompiledGraph::compile(&graph, "mat01_08_exp").expect("compile mat01_08_exp graph");
    let ev = cg.evaluate(&crate::core::graph::evaluator::SurfaceSample::default());
    assert!((ev.transmission_dispersion_scale - 0.35).abs() < 1e-5);
    assert!((ev.transmission_dispersion_abbe_number - 45.0).abs() < 1e-5);
}

#[test]
fn mat06_mat08_radial_tiling_squeeze_metallic_uv_stroke_and_mips() {
    let json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "rt": { "op": "radial_tiling", "sides": 6.0, "roundness": 0.25, "normalize": true },
        "sq": { "op": "squeeze", "value": "rt", "width": 2.0, "center": 0.5 },
        "uvs": { "op": "uv_along_stroke", "use_tips": true },
        "met": { "op": "bsdf_metallic", "base_color": "uvs", "roughness": "sq" },
        "c": { "op": "const", "value": 0.5 }
      },
      "outputs": { "base_color": "met", "roughness": "sq", "metallic": "c", "height": "sq", "ao": "c" }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse MAT-08 graph");
    let wgsl = compile_graph_wgsl(&graph).expect("WGSL must compile RadialTiling + Squeeze + UvAlongStroke + BsdfMetallic");
    assert!(wgsl.contains("radial_tiling_eval"));
    let cg = crate::core::graph::evaluator::CompiledGraph::compile(&graph, "mat08_extra").expect("compile mat08_extra graph");
    let ev = cg.evaluate(&crate::core::graph::evaluator::SurfaceSample::default());
    assert!(ev.roughness.is_finite() && ev.base_color.iter().all(|c| c.is_finite()));

    let img = ImageTextureData {
        width: 4,
        height: 4,
        pixels: vec![[0.5, 0.25, 0.125]; 16],
        ..Default::default()
    };
    let mips = img.generate_mip_pyramid();
    assert_eq!(mips.len(), 3);
    assert_eq!((mips[0].0, mips[1].0, mips[2].0), (4, 2, 1));
}

#[test]
fn mat06_mat08_hdr_rgbe_loader_and_remaining_5_nodes() {
    let tmp = std::env::temp_dir().join("aetheria_mat06_hdr_test.hdr");
    let mut hdr_bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
    hdr_bytes.extend_from_slice(&[128, 64, 32, 129]);
    hdr_bytes.extend_from_slice(&[64, 128, 32, 129]);
    std::fs::write(&tmp, &hdr_bytes).expect("write temp HDR");
    let mut img = ImageTextureData {
        source_path: Some(tmp.to_string_lossy().into_owned()),
        ..Default::default()
    };
    img.load_from_source_path(None).expect("load Radiance HDR");
    let _ = std::fs::remove_file(&tmp);
    assert_eq!((img.width, img.height), (2, 1));
    assert!((img.pixels[0][0] - 1.0).abs() < 0.05);

    let json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "la": { "op": "light_accumulation" },
        "le": { "op": "light_evaluation" },
        "sr": { "op": "shadow_raycast", "only_shadow": true },
        "ol": { "op": "output_light", "surface": "le" },
        "ls": { "op": "output_line_style", "color": "ol", "alpha": "sr" },
        "c": { "op": "const", "value": 0.5 }
      },
      "outputs": { "base_color": "ls", "roughness": "la", "metallic": "c", "height": "sr", "ao": "c" }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse 5 nodes");
    let wgsl = compile_graph_wgsl(&graph).expect("WGSL must compile remaining 5 nodes");
    assert!(wgsl.contains("eval_graph"));
    let cg = crate::core::graph::evaluator::CompiledGraph::compile(&graph, "mat08_5").expect("compile mat08_5 graph");
    let ev = cg.evaluate(&crate::core::graph::evaluator::SurfaceSample::default());
    assert!(ev.base_color.iter().all(|c| c.is_finite()));
}

#[test]
fn mat02_mat07_wgsl_bump_and_generated_bbox() {
    let json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "gen": { "op": "texture_coordinate", "output": "generated" },
        "wave": { "op": "wave_texture", "coord": "gen", "scale": 4.0, "distortion": 0.0, "detail": 0.0 },
        "bmp": { "op": "bump", "height": "wave", "strength": 0.5, "distance": 0.1 }
      },
      "outputs": { "base_color": "gen", "roughness": 0.4, "metallic": 0.0, "height": "wave", "ao": 1.0, "normal": "bmp" }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse bump+generated");
    let wgsl = compile_graph_wgsl(&graph).expect("WGSL must compile Bump + TexCoord::Generated");
    assert!(wgsl.contains("bump_h_"), "bump helper missing");
    assert!(wgsl.contains("bbox_min") && wgsl.contains("bbox_size"), "generated bbox normalization missing");
}

#[test]
fn mat02_mat03_wgsl_image_and_env_texture_bindings() {
    use crate::ir::{
        CoordSpace, EnvProjection, ImageTextureData, MaterialGraph, NodeInput, NodeOp,
        OutputSlots, MATERIAL_IR_VERSION,
    };
    use std::collections::BTreeMap;
    let img = ImageTextureData {
        width: 2,
        height: 2,
        pixels: vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 1.0, 0.0]],
        ..Default::default()
    };
    let mut nodes = BTreeMap::new();
    nodes.insert(
        "tex".to_string(),
        NodeOp::ImageTexture {
            image: img.clone(),
            coord: None,
            space: CoordSpace::default(),
        },
    );
    nodes.insert(
        "env".to_string(),
        NodeOp::EnvironmentTexture {
            image: img,
            coord: None,
            projection: EnvProjection::Equirectangular,
            space: CoordSpace::Object3d,
        },
    );
    let graph = MaterialGraph {
        version: MATERIAL_IR_VERSION,
        params: BTreeMap::new(),
        nodes,
        outputs: OutputSlots {
            base_color: NodeInput::Node("tex".to_string()),
            roughness: NodeInput::Scalar(0.5),
            metallic: NodeInput::Scalar(0.0),
            height: NodeInput::Scalar(0.5),
            ao: NodeInput::Scalar(1.0),
            emissive: Some(NodeInput::Node("env".to_string())),
            opacity: None,
            normal: None,
            aovs: BTreeMap::new(),
        },
        toon: None,
        bake_lighting_into_albedo: false,
        context: crate::ir::ShaderContext::Object,
        groups: BTreeMap::new(),
    };
    let compiled = compile_graph_wgsl_with_textures(&graph).expect("WGSL texture compile");
    assert_eq!(compiled.textures.len(), 2);
    assert!(compiled.wgsl.contains("@group(1) @binding(0) var tex_0: texture_2d<f32>;"));
    assert!(compiled.wgsl.contains("@group(1) @binding(1) var tex_1: texture_2d<f32>;"));
    assert!(compiled.wgsl.contains("tex_sample_2d(") && compiled.wgsl.contains("tex_sample_env("));
}
