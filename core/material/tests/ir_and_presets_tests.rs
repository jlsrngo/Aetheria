use material::{
    evaluate_swatch_bundle, validate_graph, CompiledGraph, MaterialGraph, MaterialRef,
    PresetRegistry, SurfaceSample,
};
use std::collections::BTreeMap;
use std::fs;

#[test]
fn g7_new_ir_modules_have_zero_object_nouns() {
    let forbidden = [
        "hair", "skirt", "cloak", "boot", "belt", "staff", "skin", "leather", "wood", "stone",
        "tunic", "sleeve", "blade", "sword",
    ];
    for entry in fs::read_dir("src").expect("read src dir") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let src = fs::read_to_string(&path).expect("read module source");
        let low = src.to_ascii_lowercase();
        for kw in forbidden {
            assert!(
                !low.contains(kw),
                "G7 violation in {}: found forbidden object noun '{kw}'",
                path.display()
            );
        }
    }
}

#[test]
fn g7_loads_runtime_rust_patina_and_scaled_hide_json_without_rust_changes() {
    let rust_patina_json = r#"{
      "version": 1,
      "params": {
        "metal_rgb": [0.55, 0.57, 0.60],
        "oxide_rgb": [0.48, 0.22, 0.10]
      },
      "nodes": {
        "p_m": { "op": "param", "name": "metal_rgb" },
        "p_o": { "op": "param", "name": "oxide_rgb" },
        "a_ao": { "op": "attr", "attr": "ao" },
        "a_wear": { "op": "attr", "attr": "edge_wear" },
        "n": { "op": "noise", "kind": "perlin", "scale": 18.0, "octaves": 4, "seed": 77 },
        "mask": { "op": "smoothstep", "input": "n", "edge0": 0.42, "edge1": 0.68 },
        "wear_inv": { "op": "invert", "input": "a_wear" },
        "oxide_t": { "op": "mul", "a": "mask", "b": "wear_inv" },
        "col": { "op": "mix", "a": "p_m", "b": "p_o", "t": "oxide_t" },
        "rough": { "op": "mix", "a": 0.28, "b": 0.88, "t": "oxide_t" },
        "metal": { "op": "mix", "a": 0.92, "b": 0.08, "t": "oxide_t" }
      },
      "outputs": {
        "base_color": "col",
        "roughness": "rough",
        "metallic": "metal",
        "height": "oxide_t",
        "ao": "a_ao"
      }
    }"#;

    let scaled_hide_json = r#"{
      "version": 1,
      "params": {
        "scale_rgb": [0.16, 0.44, 0.30],
        "seam_rgb": [0.06, 0.16, 0.12]
      },
      "nodes": {
        "p_s": { "op": "param", "name": "scale_rgb" },
        "p_g": { "op": "param", "name": "seam_rgb" },
        "a_ao": { "op": "attr", "attr": "ao" },
        "f1": { "op": "cells", "scale": 28.0, "jitter": 0.75, "seed": 91, "mode": "f1" },
        "edge": { "op": "cells", "scale": 28.0, "jitter": 0.75, "seed": 91, "mode": "f2_minus_f1" },
        "bevel": { "op": "smoothstep", "input": "edge", "edge0": 0.15, "edge1": 0.55 },
        "col": { "op": "mix", "a": "p_g", "b": "p_s", "t": "bevel" },
        "rough": { "op": "mix", "a": 0.72, "b": 0.34, "t": "bevel" }
      },
      "outputs": {
        "base_color": "col",
        "roughness": "rough",
        "metallic": 0.05,
        "height": "f1",
        "ao": "a_ao"
      }
    }"#;

    let mut reg = PresetRegistry::builtin();
    reg.register_json_str("rust_patina", rust_patina_json)
        .expect("register rust_patina");
    reg.register_json_str("scaled_hide", scaled_hide_json)
        .expect("register scaled_hide");

    for pname in ["rust_patina", "scaled_hide"] {
        let compiled = reg
            .compile_preset(pname, &BTreeMap::new())
            .expect("compile runtime preset");
        let b1 = evaluate_swatch_bundle(&compiled, 64);
        let b2 = evaluate_swatch_bundle(&compiled, 64);
        assert_eq!(b1.albedo, b2.albedo, "preset {pname} must be deterministic");
        assert!(b1.normal.is_some() && b1.roughness_metallic.is_some());
    }
}

#[test]
fn preset_composition_and_validation_reject_cycles_with_periksa() {
    let mut reg = PresetRegistry::builtin();
    let composed = r#"{ "preset": "woven_plain", "params": { "base_color": [0.75, 0.22, 0.18] } }"#;
    reg.register_json_str("crimson_weave", composed)
        .expect("composed preset");
    let c = reg
        .compile_preset("crimson_weave", &BTreeMap::new())
        .expect("compile composed");
    let res = c.evaluate(&SurfaceSample::default());
    assert!(res.base_color[0] > res.base_color[1] * 2.0);

    let cyclic_json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "a": { "op": "add", "a": "b", "b": 0.1 },
        "b": { "op": "mul", "a": "a", "b": 0.5 }
      },
      "outputs": {
        "base_color": "a",
        "roughness": 0.5,
        "metallic": 0.0,
        "height": 0.5,
        "ao": 1.0
      }
    }"#;
    let g: MaterialGraph = serde_json::from_str(cyclic_json).expect("json parse");
    let err = validate_graph(&g, "test.cyclic").expect_err("must reject cycle");
    assert!(
        err.starts_with("[CHECK]"),
        "err must start with [CHECK]: {err}"
    );
    assert!(CompiledGraph::compile(&g, "test.cyclic").is_err());

    let ref_missing: MaterialRef =
        serde_json::from_str(r#"{ "preset": "nonexistent_x" }"#).unwrap();
    let err2 = reg
        .compile_ref(&ref_missing, "test.missing", &BTreeMap::new())
        .unwrap_err();
    assert!(err2.starts_with("[CHECK]"));
}

#[test]
fn g10_no_baked_lighting_or_highlight_band_in_albedo() {
    let reg = PresetRegistry::builtin();
    for pname in [
        "anisotropic_fiber",
        "matte_subsurface",
        "woven_plain",
        "pebbled_hide",
    ] {
        let compiled = reg
            .compile_preset(pname, &BTreeMap::new())
            .expect("compile");
        assert!(
            !compiled.bake_lighting_into_albedo,
            "G10: bake_lighting_into_albedo must default false"
        );

        let mut lum_vals = Vec::new();
        let mut ao_vals = Vec::new();
        for iy in 0..32 {
            let v = iy as f32 / 31.0;
            for ix in 0..32 {
                let u = ix as f32 / 31.0;
                // Sweep AO across U to verify albedo luminance does not correlate with AO!
                let sample = SurfaceSample {
                    position_obj: [u - 0.5, 0.0, v],
                    position_world: [u - 0.5, 0.0, v],
                    uv: [u, v],
                    axis_height: v,
                    ao: u,
                    ..SurfaceSample::default()
                };
                let res = compiled.evaluate(&sample);
                let luma = 0.2126 * res.base_color[0]
                    + 0.7152 * res.base_color[1]
                    + 0.0722 * res.base_color[2];
                lum_vals.push(luma);
                ao_vals.push(res.ao);
            }
        }
        let n = lum_vals.len() as f32;
        let mean_l = lum_vals.iter().sum::<f32>() / n;
        let mean_a = ao_vals.iter().sum::<f32>() / n;
        let mut cov = 0.0f32;
        let mut var_l = 0.0f32;
        let mut var_a = 0.0f32;
        for i in 0..lum_vals.len() {
            let dl = lum_vals[i] - mean_l;
            let da = ao_vals[i] - mean_a;
            cov += dl * da;
            var_l += dl * dl;
            var_a += da * da;
        }
        let corr = if var_l > 1e-8 && var_a > 1e-8 {
            (cov / (var_l.sqrt() * var_a.sqrt())).abs()
        } else {
            0.0
        };
        assert!(
            corr < 0.20,
            "G10 failed on {pname}: albedo luminance correlates with AO (r={corr:.3})"
        );
        let max_l = lum_vals.iter().copied().fold(0.0f32, f32::max);
        assert!(
            max_l - mean_l < 0.25,
            "G10 failed on {pname}: suspicious bright specular peak baked into albedo (max={max_l:.3}, mean={mean_l:.3})"
        );
    }
}

#[test]
fn kmot_mat14_graph_math_and_color_nodes_evaluate() {
    // K-MAT14: Blender Math pingpong -> MapRange stepped -> height;
    // Blackbody 6500K -> base color; Ease ColorRamp (Gradient) -> roughness.
    let json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "t": { "op": "math", "operation": "pingpong", "a": 2.5, "b": 1.0 },
        "h": { "op": "map_range", "input": "t", "from_min": 0.0, "from_max": 1.0, "to_min": 0.2, "to_max": 0.8, "interp": "stepped", "clamp": true },
        "bb": { "op": "blackbody", "temperature": 6500.0 },
        "ramp_in": { "op": "math", "operation": "multiply_add", "a": 0.5, "b": 1.0, "c": 0.0 },
        "ramp": { "op": "gradient", "input": "ramp_in", "interp": "ease", "stops": [
          { "pos": 0.0, "color": [0.0, 0.0, 0.0] },
          { "pos": 1.0, "color": [1.0, 1.0, 1.0] }
        ] },
        "vm": { "op": "vector_math", "operation": "length", "a": [0.3, 0.4, 0.0] },
        "m": { "op": "const", "value": 0.0 },
        "ao": { "op": "const", "value": 1.0 }
      },
      "outputs": {
        "base_color": "bb",
        "roughness": "vm",
        "metallic": "m",
        "height": "h",
        "ao": "ao"
      }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse K-MAT14 graph");
    let compiled = CompiledGraph::compile(&graph, "kmat14").expect("compile K-MAT14 graph");
    let out = compiled.evaluate(&SurfaceSample::default());
    // pingpong(2.5, 1) = 0.5 -> stepped map_range t=0.5 -> floor=0 -> to_min 0.2.
    assert!((out.height - 0.2).abs() < 1e-6, "stepped map_range height: {}", out.height);
    // VectorMath length(0.3,0.4,0) = 0.5 (as roughness passthrough).
    assert!((out.roughness - 0.5).abs() < 1e-6, "vector length: {}", out.roughness);
    // Blackbody 6500K near-white.
    assert!(out.base_color.iter().all(|c| *c > 0.7), "blackbody base: {:?}", out.base_color);

    // Invalid separate component and degenerate map_range are [CHECK] errors.
    let bad1: MaterialGraph = serde_json::from_str(
        r#"{"version":1,"params":{},"nodes":{"s":{"op":"separate_xyz","input":[1.0,2.0,3.0],"component":5},"c":{"op":"const","value":0.0}},"outputs":{"base_color":"c","roughness":"c","metallic":"c","height":"s","ao":"c"}}"#,
    )
    .expect("parse");
    assert!(validate_graph(&bad1, "bad").unwrap_err().contains("[CHECK]"));
    let bad2: MaterialGraph = serde_json::from_str(
        r#"{"version":1,"params":{},"nodes":{"s":{"op":"map_range","input":0.5,"from_min":1.0,"from_max":1.0},"c":{"op":"const","value":0.0}},"outputs":{"base_color":"c","roughness":"c","metallic":"c","height":"s","ao":"c"}}"#,
    )
    .expect("parse");
    assert!(validate_graph(&bad2, "bad").unwrap_err().contains("[CHECK]"));
}

#[test]
fn kmot_mat12plus_graph_inputs_voronoi_bump_and_curves() {
    // Geometry/Fresnel inputs, GradientTexture, Voronoi distance-to-edge,
    // FloatCurve, and Bump (flat height keeps normal; ramp tilts it).
    let json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "fr": { "op": "fresnel", "ior": 1.5 },
        "gt": { "op": "gradient_texture", "kind": "linear", "space": "uv", "coord": [0.4, 0.0, 0.0] },
        "ve": { "op": "cells", "scale": 3.0, "mode": "distance_to_edge", "space": "uv" },
        "fc": { "op": "float_curve", "input": "fr", "points": [[0.0, 0.0], [1.0, 1.0]] },
        "hflat": { "op": "const", "value": 0.5 },
        "bump_flat": { "op": "bump", "height": "hflat", "strength": 1.0, "distance": 1.0 },
        "ao": { "op": "const", "value": 1.0 },
        "zero": { "op": "const", "value": 0.0 }
      },
      "outputs": {
        "base_color": "bump_flat",
        "roughness": "fc",
        "metallic": "gt",
        "height": "ve",
        "ao": "ao"
      }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse");
    let compiled = CompiledGraph::compile(&graph, "kmat12").expect("compile");
    let mut sample = SurfaceSample::default();
    sample.normal = [0.0, 0.0, 1.0];
    sample.tangent = [1.0, 0.0, 0.0];
    sample.bitangent = [0.0, 1.0, 0.0];
    sample.incoming = [0.0, 0.0, 1.0];
    sample.uv = [0.5, 0.5];
    let out = compiled.evaluate(&sample);
    // Fresnel at normal incidence = 0.04, identity curve passes it through;
    // roughness clamps to min 0.04.
    assert!((out.roughness - 0.04).abs() < 1e-6, "fresnel->curve roughness: {}", out.roughness);
    // GradientTexture linear at [0.4,0,0] = 0.4 (metallic passthrough).
    assert!((out.metallic - 0.4).abs() < 1e-6, "gradient metallic: {}", out.metallic);
    // Bump with flat height must keep the base normal (0,0,1) encoded color.
    assert!(
        (out.base_color[2] - 1.0).abs() < 1e-4 && out.base_color[0].abs() < 1e-4,
        "flat bump must not tilt: {:?}",
        out.base_color
    );
    // Distance-to-edge is a raw Blender distance in [0, ~0.5] at this scale.
    assert!(out.height >= 0.0 && out.height < 1.0, "voronoi edge height: {}", out.height);

    // Ramp height (gradient texture as height) must tilt the bump normal in -T.
    let json2 = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "h": { "op": "gradient_texture", "kind": "linear", "space": "uv" },
        "bump": { "op": "bump", "height": "h", "strength": 1.0, "distance": 1.0 },
        "c": { "op": "const", "value": 0.5 }
      },
      "outputs": { "base_color": "bump", "roughness": "c", "metallic": "c", "height": "h", "ao": "c" }
    }"#;
    let graph2: MaterialGraph = serde_json::from_str(json2).expect("parse2");
    let compiled2 = CompiledGraph::compile(&graph2, "kmat12b").expect("compile2");
    let out2 = compiled2.evaluate(&sample);
    // EvalResult clamps color channels to [0,1], so the -T tilt shows as a
    // dropped Z (flat bump kept Z=1 above; ramped height tilts to ~0.707).
    assert!(
        out2.base_color[2] < 0.9 && out2.base_color[2] > 0.5,
        "ramp bump must tilt the normal (Z drops): {:?}",
        out2.base_color
    );

    // Attribute unknown name + bad curve points are [CHECK] errors.
    let bad: MaterialGraph = serde_json::from_str(
        r#"{"version":1,"params":{},"nodes":{"s":{"op":"attribute","name":"no_such_attr"},"c":{"op":"const","value":0.0}},"outputs":{"base_color":"c","roughness":"c","metallic":"c","height":"s","ao":"c"}}"#,
    )
    .expect("parse bad");
    assert!(validate_graph(&bad, "bad").unwrap_err().contains("[CHECK]"));
}

#[test]
fn kmot_mat15_node_groups_expand_and_evaluate() {
    // Group "lerp2": mix(base, amount, 0.5) with interface inputs base/amount
    // and an internal param `bias` defaulting to 0.1 (added to amount).
    let json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "g": { "op": "group", "name": "lerp2", "inputs": { "base": 0.0, "amount": 1.0 } },
        "c": { "op": "const", "value": 0.5 },
        "col": { "op": "const", "value": [0.1, 0.2, 0.3] }
      },
      "groups": {
        "lerp2": {
          "inputs": ["base", "amount"],
          "output": "res",
          "graph": {
            "version": 1,
            "params": { "bias": 0.1 },
            "nodes": {
              "p_base": { "op": "param", "name": "base" },
              "p_amount": { "op": "param", "name": "amount" },
              "p_bias": { "op": "param", "name": "bias" },
              "amt": { "op": "add", "a": "p_amount", "b": "p_bias" },
              "res": { "op": "mix", "a": "p_base", "b": "amt", "t": 0.5 }
            },
            "outputs": { "base_color": "res", "roughness": "res", "metallic": "res", "height": "res", "ao": "res" }
          }
        }
      },
      "outputs": { "base_color": "col", "roughness": "g", "metallic": "c", "height": "g", "ao": "c" }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse grouped graph");
    let expanded = graph.expand_groups().expect("expand");
    assert!(expanded.groups.is_empty(), "expanded graph has no groups left");
    assert!(expanded.nodes.keys().any(|k| k.starts_with("g__")), "nodes prefixed: {:?}", expanded.nodes.keys().collect::<Vec<_>>());
    let compiled = CompiledGraph::compile(&graph, "kmat15").expect("compile grouped");
    let out = compiled.evaluate(&SurfaceSample::default());
    // mix(0, 1.0+0.1, 0.5) = 0.55 -> roughness (clamped view of same value).
    assert!((out.roughness - 0.55).abs() < 1e-6, "group result: {}", out.roughness);
    assert!((out.height - 0.55).abs() < 1e-6);

    // Nested groups: outer group wraps inner group.
    let nested = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "g": { "op": "group", "name": "outer", "inputs": { "x": 2.0 } },
        "c": { "op": "const", "value": 0.5 }
      },
      "groups": {
        "inner": {
          "inputs": ["x"], "output": "res",
          "graph": {
            "version": 1, "params": {},
            "nodes": {
              "p": { "op": "param", "name": "x" },
              "res": { "op": "double", "a": "p" }
            },
            "outputs": { "base_color": "res", "roughness": "res", "metallic": "res", "height": "res", "ao": "res" }
          }
        },
        "outer": {
          "inputs": ["x"], "output": "res",
          "graph": {
            "version": 1, "params": {},
            "nodes": {
              "p": { "op": "param", "name": "x" },
              "inner_g": { "op": "group", "name": "inner", "inputs": { "x": "p" } },
              "res": { "op": "group", "name": "inner", "inputs": { "x": "inner_g" } }
            },
            "outputs": { "base_color": "res", "roughness": "res", "metallic": "res", "height": "res", "ao": "res" }
          }
        }
      },
      "outputs": { "base_color": "g", "roughness": "c", "metallic": "c", "height": "g", "ao": "c" }
    }"#;
    // Note: "double" is not an op; use math multiply instead in a fixed variant below.
    let nested_fixed = nested.replace(
        r#""res": { "op": "double", "a": "p" }"#,
        r#""res": { "op": "math", "operation": "multiply", "a": "p", "b": 2.0 }"#,
    );
    let graph2: MaterialGraph = serde_json::from_str(&nested_fixed).expect("parse nested");
    let compiled2 = CompiledGraph::compile(&graph2, "kmat15n").expect("compile nested");
    let out2 = compiled2.evaluate(&SurfaceSample::default());
    // inner(2)=4, outer applies inner again -> 8, height clamps to 1 in EvalResult.
    assert!((out2.height - 1.0).abs() < 1e-6, "nested group height (clamped): {}", out2.height);

    // Cyclic group definitions are [CHECK] errors.
    let cyclic = r#"{
      "version": 1, "params": {},
      "nodes": { "g": { "op": "group", "name": "selfish", "inputs": {} }, "c": { "op": "const", "value": 0.5 } },
      "groups": {
        "selfish": {
          "inputs": [], "output": "res",
          "graph": {
            "version": 1, "params": {},
            "nodes": { "res": { "op": "group", "name": "selfish", "inputs": {} } },
            "outputs": { "base_color": "res", "roughness": "res", "metallic": "res", "height": "res", "ao": "res" }
          }
        }
      },
      "outputs": { "base_color": "c", "roughness": "c", "metallic": "c", "height": "g", "ao": "c" }
    }"#;
    let g3: MaterialGraph = serde_json::from_str(cyclic).expect("parse cyclic");
    assert!(g3.expand_groups().unwrap_err().contains("[CHECK]"), "cyclic group must error");
}

#[test]
fn kmot_mat9plus_closures_sky_aov_evaluate() {
    // Principled -> ShaderToRGB -> base color; LightFalloff -> height;
    // SkyTexture -> roughness (world graph semantics in bake evaluator);
    // OutputAov passthrough registered by name.
    let json = r#"{
      "version": 1,
      "params": {},
      "context": "world",
      "nodes": {
        "pr": { "op": "principled", "base_color": [0.8, 0.2, 0.1], "metallic": 0.9, "roughness": 0.3, "emission": [0.1, 0.0, 0.0], "emission_strength": 2.0 },
        "s2r": { "op": "shader_to_rgb", "input": "pr" },
        "lf": { "op": "light_falloff", "kind": "quadratic", "strength": 4.0, "distance": 2.0 },
        "sky": { "op": "sky_texture", "model": "preetham", "sun_elevation": 0.785398, "sun_rotation": 0.0, "turbidity": 2.2, "coord": [0.0, 0.0, 1.0] },
        "aov": { "op": "output_aov", "input": "lf", "name": "custom_mask" },
        "c": { "op": "const", "value": 0.5 }
      },
      "outputs": { "base_color": "s2r", "roughness": "sky", "metallic": "c", "height": "aov", "ao": "c" }
    }"#;
    let graph: MaterialGraph = serde_json::from_str(json).expect("parse closure graph");
    assert_eq!(graph.context, material::ShaderContext::World);
    let compiled = CompiledGraph::compile(&graph, "kmat9").expect("compile closures");
    let (out, aovs) = compiled.evaluate_with_aovs(&SurfaceSample::default());
    // Principled bake color = base + emission*strength = [0.8+0.2, 0.2, 0.1].
    assert!((out.base_color[0] - 1.0).abs() < 1e-6, "principled+s2r red: {:?}", out.base_color);
    assert!((out.base_color[1] - 0.2).abs() < 1e-6 && (out.base_color[2] - 0.1).abs() < 1e-6);
    // LightFalloff quadratic: 4 / 2^2 = 1 -> AOV + height (clamped in EvalResult height to [0,1]).
    let aov_v = aovs["custom_mask"].as_scalar();
    assert!((aov_v - 1.0).abs() < 1e-6, "custom AOV falloff: {aov_v}");
    assert!((out.height - 1.0).abs() < 1e-6);
    // Sky at zenith looking at sun-ish direction must be bright (roughness passthrough of sky luminance via vec3->scalar luma, clamped [0.04,1]).
    assert!(out.roughness > 0.04, "sky roughness channel: {}", out.roughness);

    // MixShader/AddShader + Toon stepped response.
    let json2 = r#"{
      "version": 1, "params": {},
      "nodes": {
        "toon": { "op": "toon", "color": [1.0, 0.0, 0.0], "kind": "diffuse", "size": 0.5, "smooth": 0.0 },
        "emit": { "op": "emission", "color": [0.0, 1.0, 0.0], "strength": 0.5 },
        "mixs": { "op": "mix_shader", "fac": 0.5, "a": "toon", "b": "emit" },
        "c": { "op": "const", "value": 0.5 }
      },
      "outputs": { "base_color": "mixs", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }
    }"#;
    let g2: MaterialGraph = serde_json::from_str(json2).expect("parse2");
    let compiled2 = CompiledGraph::compile(&g2, "kmat11").expect("compile2");
    let mut sample = SurfaceSample::default();
    sample.normal = [0.0, 0.0, 1.0];
    sample.incoming = [0.0, 0.0, 1.0]; // cosi = 1 > size 0.5 -> toon lit (factor 1)
    let out2 = compiled2.evaluate(&sample);
    // mix(toon=[1,0,0], emit=[0,0.5,0], 0.5) = [0.5, 0.25, 0]
    assert!((out2.base_color[0] - 0.5).abs() < 1e-6, "mix shader: {:?}", out2.base_color);
    assert!((out2.base_color[1] - 0.25).abs() < 1e-6);
    // Facing away: toon factor 0 -> mix gives half emission green.
    sample.incoming = [0.0, 0.0, -1.0];
    let out3 = compiled2.evaluate(&sample);
    assert!(out3.base_color[0].abs() < 1e-6, "back-facing toon must vanish: {:?}", out3.base_color);
}
