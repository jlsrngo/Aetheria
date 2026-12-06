use material_core::{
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
        err.starts_with("[PERIKSA]"),
        "err must start with [PERIKSA]: {err}"
    );
    assert!(CompiledGraph::compile(&g, "test.cyclic").is_err());

    let ref_missing: MaterialRef =
        serde_json::from_str(r#"{ "preset": "nonexistent_x" }"#).unwrap();
    let err2 = reg
        .compile_ref(&ref_missing, "test.missing", &BTreeMap::new())
        .unwrap_err();
    assert!(err2.starts_with("[PERIKSA]"));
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
