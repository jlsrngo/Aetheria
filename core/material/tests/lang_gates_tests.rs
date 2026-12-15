use geometry::core::math::Vec3;
use geometry::core::mesh::{Face, Material, PolyMesh};
use material::PresetRegistry;
use material::lang::{
    eval_material_doc, resolve_binding, MaterialSystem, SPEC_MATERIAL, SPEC_MATERIAL_GBNF,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[test]
fn g7_material_lang_and_gbnf_have_zero_object_nouns() {
    let forbidden = [
        "hair", "skirt", "cloak", "boot", "belt", "staff", "skin", "leather", "wood", "stone",
        "tunic", "sleeve", "blade", "sword",
    ];
    for path in ["src/lib.rs", "../../grammar/aetheria_material.gbnf"] {
        let src = fs::read_to_string(path).expect("read material-lang source/gbnf");
        let low = src.to_ascii_lowercase();
        for kw in forbidden {
            assert!(
                !low.contains(kw),
                "G7 violation in {path}: found forbidden object noun '{kw}'"
            );
        }
    }
}

#[test]
fn g8_grammar_spec_size_and_30_valid_30_invalid_plus_rollback() {
    assert!(!SPEC_MATERIAL_GBNF.trim().is_empty());
    assert!(SPEC_MATERIAL_GBNF.contains("root"));
    assert!(SPEC_MATERIAL_GBNF.contains("materials-kv"));
    assert!(SPEC_MATERIAL_GBNF.contains("bindings-kv"));
    assert!(SPEC_MATERIAL_GBNF.contains("selector"));

    let approx_tokens = SPEC_MATERIAL.len() / 4;
    assert!(
        approx_tokens <= 1500,
        "SPEC_MATERIAL too long: ~{approx_tokens} tokens (> 1500)"
    );

    let reg = PresetRegistry::builtin();
    let presets = [
        "woven_plain",
        "woven_bordered",
        "draped_weave",
        "pebbled_hide",
        "anisotropic_fiber",
        "anisotropic_alloy",
        "ringed_grain",
        "veined_mineral",
        "matte_subsurface",
        "dappled_organic",
    ];

    // 1. 30 valid documents
    let mut valid_docs = Vec::with_capacity(30);
    for (i, p) in presets.iter().enumerate() {
        valid_docs.push(format!(
            r#"{{
              "version": 1,
              "materials": {{ "m_{i}": {{ "preset": "{p}", "params": {{ "roughness": {:.2} }} }} }},
              "bindings": [ {{ "select": "all", "material": "m_{i}" }} ]
            }}"#,
            0.2 + 0.05 * i as f32
        ));
    }
    for (i, sel) in [
        r#"{"tag":"seam_edge"}"#,
        r#"{"group":"hero/upper"}"#,
        r#"{"mat_id":"mat_alpha"}"#,
        r#"{"part":"mesh_0"}"#,
        r#""all""#,
    ]
    .iter()
    .enumerate()
    {
        valid_docs.push(format!(
            r#"{{
              "version": 1,
              "materials": {{ "s_{i}": {{ "preset": "woven_plain" }} }},
              "bindings": [ {{ "select": {sel}, "material": "s_{i}" }} ]
            }}"#
        ));
    }
    // 15 more valid docs testing inline graphs, toon overrides, color overrides, multi-bindings
    for i in 0..15 {
        let scale = 8.0 + i as f32 * 2.5;
        let rough = 0.25 + (i as f32) * 0.04;
        valid_docs.push(format!(
            r#"{{
              "version": 1,
              "materials": {{
                "inline_{i}": {{
                  "version": 1,
                  "params": {{ "tint": [0.4, 0.5, 0.6], "rough": {rough:.3} }},
                  "nodes": {{
                    "p": {{ "op": "param", "name": "tint" }},
                    "r": {{ "op": "param", "name": "rough" }},
                    "n": {{ "op": "noise", "kind": "perlin", "scale": {scale:.1}, "octaves": 3, "seed": {i} }},
                    "ao": {{ "op": "attr", "attr": "ao" }}
                  }},
                  "outputs": {{
                    "base_color": "p",
                    "roughness": "r",
                    "metallic": 0.1,
                    "height": "n",
                    "ao": "ao"
                  }},
                  "toon": {{ "shadeShift": 0.05, "shadeToony": 0.85, "surfaceMode": "standard" }}
                }}
              }},
              "bindings": [
                {{ "select": {{ "tag": "t_{i}" }}, "material": "inline_{i}" }},
                {{ "select": "all", "material": {{ "preset": "matte_subsurface" }} }}
              ]
            }}"#
        ));
    }
    assert_eq!(valid_docs.len(), 30);
    for (idx, doc) in valid_docs.iter().enumerate() {
        let mut sys = MaterialSystem::new();
        let obs = eval_material_doc(&mut sys, &reg, doc)
            .unwrap_or_else(|e| panic!("valid doc #{idx} failed: {e}"));
        assert!(obs.material_count >= 1);
        assert!(obs.binding_count >= 1);
    }

    // 2. 30 invalid documents — each must return Err starting with [CHECK]
    let invalid_docs = vec![
        "",
        "   \n  ",
        "{not json",
        "[]",
        "{}",
        r#"{"version": 2, "materials": {"a":{"preset":"woven_plain"}}, "bindings":[]}"#,
        r#"{"version": 0, "materials": {"a":{"preset":"woven_plain"}}, "bindings":[]}"#,
        r#"{"version": 1, "materials": {}, "bindings": []}"#,
        r#"{"version": 1, "materials": {" ": {"preset": "woven_plain"}}, "bindings": []}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "nonexistent_preset"}}, "bindings": []}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":"all","material":"missing_ref"}]}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":"all","material":""}]}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":{"tag":""},"material":"a"}]}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":{"group":" "},"material":"a"}]}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":{"mat_id":""},"material":"a"}]}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":{"part":""},"material":"a"}]}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":"everywhere","material":"a"}]}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":{"foo":"bar"},"material":"a"}]}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":{"tag":"a","part":"b"},"material":"a"}]}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":{"tag":123},"material":"a"}]}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":"all","material":{"preset":"bogus"}}]}"#,
        r#"{"version": 1, "materials": {"g": {"version": 9, "nodes": {}, "outputs": {"base_color":0,"roughness":0.5,"metallic":0,"height":0,"ao":1}}}, "bindings": []}"#,
        r#"{"version": 1, "materials": {"g": {"version": 1, "nodes": {}, "outputs": {"base_color":"missing","roughness":0.5,"metallic":0,"height":0,"ao":1}}}, "bindings": []}"#,
        r#"{"version": 1, "materials": {"g": {"version": 1, "nodes": {"a":{"op":"invert","input":"a"}}, "outputs": {"base_color":"a","roughness":0.5,"metallic":0,"height":0,"ao":1}}}, "bindings": []}"#,
        r#"{"version": 1, "materials": {"g": {"version": 1, "nodes": {"a":{"op":"invert","input":"b"},"b":{"op":"invert","input":"a"}}, "outputs": {"base_color":"a","roughness":0.5,"metallic":0,"height":0,"ao":1}}}, "bindings": []}"#,
        r#"{"version": 1, "materials": {"g": {"version": 1, "nodes": {"a":{"op":"unknown_op"}}, "outputs": {"base_color":"a","roughness":0.5,"metallic":0,"height":0,"ao":1}}}, "bindings": []}"#,
        r#"{"version": 1, "materials": {"g": {"version": 1, "nodes": {}, "outputs": {"base_color":[0.5,0.5],"roughness":0.5,"metallic":0,"height":0,"ao":1}}}, "bindings": []}"#,
        r#"{"version": 1, "materials": {"g": {"version": 1, "nodes": {"a":{"op":"param","name":"undeclared_p"}}, "outputs": {"base_color":[0.5,0.5,0.5],"roughness":0.5,"metallic":0,"height":"a","ao":1}}}, "bindings": []}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}, "bad": {"preset": "no_such"}}, "bindings": [{"select":"all","material":"a"}]}"#,
        r#"{"version": 1, "materials": {"a": {"preset": "woven_plain"}}, "bindings": [{"select":"all","material":"a"}, {"select":{"tag":"ok"},"material":"dangling"}]}"#,
    ];
    assert_eq!(invalid_docs.len(), 30);

    // Prepare seeded system and verify EVERY invalid doc leaves state_hash untouched (transactional rollback)
    let mut sys = MaterialSystem::new();
    eval_material_doc(&mut sys, &reg, &valid_docs[0]).expect("seed sys");
    let baseline_hash = sys.state_hash();
    let baseline_count = sys.materials.len();

    for (idx, bad) in invalid_docs.iter().enumerate() {
        let err = eval_material_doc(&mut sys, &reg, bad)
            .expect_err(&format!("invalid doc #{idx} unexpectedly succeeded"));
        assert!(
            err.contains("[CHECK]"),
            "invalid doc #{idx} error missing [CHECK]: {err}"
        );
        assert_eq!(
            sys.state_hash(),
            baseline_hash,
            "invalid doc #{idx} mutated MaterialSystem instead of rolling back!"
        );
        assert_eq!(sys.materials.len(), baseline_count);
    }
}

#[test]
fn sidecar_fixture_material_docs_compile_and_resolve_without_substrings() {
    let reg = PresetRegistry::builtin();
    for rel in [
        "../../benchmarks/anime-quality/fixtures/anime_ranger.material.json",
        "../../benchmarks/anime-quality/fixtures/chibi_mage.material.json",
    ] {
        let src = fs::read_to_string(Path::new(rel)).expect("read sidecar");
        let mut sys = MaterialSystem::new();
        let obs = eval_material_doc(&mut sys, &reg, &src)
            .unwrap_or_else(|e| panic!("sidecar {rel} failed: {e}"));
        assert!(obs.material_count >= 9);
        assert!(obs.binding_count >= 9);
    }

    // Verify specificity & zero substring behavior on resolve_binding:
    let doc = r#"{
      "version": 1,
      "materials": {
        "m_weave": { "preset": "woven_plain" },
        "m_alloy": { "preset": "anisotropic_alloy" }
      },
      "bindings": [
        { "select": { "mat_id": "woven_slot" }, "material": "m_weave" },
        { "select": { "tag": "accent_tag" }, "material": "m_alloy" }
      ]
    }"#;
    let mut sys = MaterialSystem::new();
    eval_material_doc(&mut sys, &reg, doc).expect("eval");

    let mut mesh = PolyMesh::new();
    mesh.verts = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ];
    mesh.materials.push(Material {
        name: "woven_slot".into(),
        ..Material::default()
    });
    let mut f = Face::new([0usize, 1, 2].as_slice(), 1, 1);
    f.mat_id = 0;
    mesh.faces.push(f);

    // Even with a noisy part name, resolves strictly via mat_id
    let r1 = resolve_binding(
        &sys,
        &reg,
        &mesh,
        Some("unrelated_name"),
        None,
        &BTreeMap::new(),
    )
    .expect("resolve mat_id")
    .expect("bound via mat_id");
    assert_eq!(r1.material_id, "m_weave");

    // Adding tag overrides mat_id because Tag specificity > MatId specificity
    mesh.faces[0].add_tag("accent_tag");
    let r2 = resolve_binding(&sys, &reg, &mesh, None, None, &BTreeMap::new())
        .expect("resolve tag")
        .expect("bound via tag");
    assert_eq!(r2.material_id, "m_alloy");

    // Unbound material slot without tag stays None
    let mut unbound = PolyMesh::new();
    unbound.verts = mesh.verts.clone();
    unbound.materials.push(Material {
        name: "other_slot".into(),
        ..Material::default()
    });
    unbound
        .faces
        .push(Face::new([0usize, 1, 2].as_slice(), 2, 1));
    assert!(
        resolve_binding(&sys, &reg, &unbound, Some("part_x"), None, &BTreeMap::new())
            .expect("resolve unbound")
            .is_none()
    );

    // F-24: per-face Tag/MatId resolution partitions one multi-face mesh into distinct material regions
    let mut multi = PolyMesh::new();
    multi.verts.push(Vec3::new(0.0, 0.0, 0.0));
    multi.verts.push(Vec3::new(1.0, 0.0, 0.0));
    multi.verts.push(Vec3::new(0.0, 1.0, 0.0));
    multi.verts.push(Vec3::new(1.0, 1.0, 0.0));
    multi.materials.push(Material {
        name: "woven_slot".into(),
        ..Material::default()
    });
    let mut f0 = Face::new([0usize, 1, 2].as_slice(), 1, 1);
    f0.mat_id = 0;
    let mut f1 = Face::new([1usize, 3, 2].as_slice(), 1, 1);
    f1.mat_id = 0;
    f1.add_tag("accent_tag");
    multi.faces.push(f0);
    multi.faces.push(f1);

    let regions = material::lang::resolve_face_bindings(
        &sys,
        &reg,
        &multi,
        Some("multi_part"),
        None,
        &BTreeMap::new(),
    )
    .expect("resolve per-face regions");
    assert_eq!(
        regions.len(),
        2,
        "F-24: expected 2 distinct per-face material regions, got {}",
        regions.len()
    );
    let by_id: BTreeMap<String, Vec<usize>> = regions
        .into_iter()
        .map(|r| (r.material_id, r.face_indices))
        .collect();
    assert_eq!(by_id.get("m_weave").map(Vec::as_slice), Some(&[0usize][..]));
    assert_eq!(by_id.get("m_alloy").map(Vec::as_slice), Some(&[1usize][..]));
}

#[test]
fn neutral_fiber_and_strand_info_aliases_compile_and_preserve_g7() {
    let reg = PresetRegistry::builtin();
    let doc = r#"{
      "version": 1,
      "materials": {
        "strand_mat": {
          "version": 1,
          "nodes": {
            "info": { "op": "strand_info", "output": "intercept" },
            "c1": { "op": "fiber_bsdf", "color": [0.6, 0.4, 0.3] },
            "c2": { "op": "principled_fiber", "color": [0.5, 0.3, 0.2], "roughness": "info" }
          },
          "outputs": {
            "base_color": [0.5, 0.3, 0.2],
            "roughness": "info",
            "metallic": 0.0,
            "height": 0.0,
            "ao": 1.0,
            "shader": "c2"
          }
        }
      },
      "bindings": [{ "select": "all", "material": "strand_mat" }]
    }"#;
    let mut sys = MaterialSystem::new();
    let obs = eval_material_doc(&mut sys, &reg, doc).expect("neutral fiber/strand_info should compile");
    assert_eq!(obs.material_count, 1);
}
