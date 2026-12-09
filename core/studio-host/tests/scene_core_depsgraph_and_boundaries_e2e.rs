//! Fase 1 & Fase 2 Verification Suite:
//! - Fase 1: Strict architectural boundary isolation (`scene_core` has zero imports from `llm_runtime`, `studio_host`, or `axum`)
//! - Fase 2: Incremental `SceneDepsgraph` & `DatablockStore` proving material edits, pose edits,
//!   and single-part geometry edits skip unchanged pipeline stages deterministically.

use studio_host::scene_core::construction::{
    ComponentNode, ConstructionIr, GeometryIntent, MaterialSpec, PrimitiveKind, SpatialRelation,
};
use studio_host::scene_core::unified_scene::{BoneKeyframe, UnifiedScene};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect_rs_files(&p, out);
            } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(p);
            }
        }
    }
}

#[test]
fn fase1_scene_core_boundary_isolation_guard() {
    let core_dir = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("core dir");
    let engine_dir = core_dir.join("scene-core").join("src");
    let mut files = Vec::new();
    collect_rs_files(&engine_dir, &mut files);
    assert!(
        !files.is_empty(),
        "expected Rust source files under core/scene-core/src"
    );

    const FORBIDDEN_PATTERNS: &[&str] = &[
        "llm_runtime::",
        "studio_host::",
        "crate::session",
        "crate::provider",
        "crate::tool",
        "crate::mcp",
        "crate::bridge::",
        "use crate::bridge;",
        "crate::cred_store",
        "crate::knowledge",
        "crate::question",
        "crate::studio",
        "crate::desktop",
        "crate::http_guard",
        "crate::server_auth",
        "crate::engine_endpoints",
        "crate::film",
        "use axum",
        "axum::",
    ];

    let mut violations = Vec::new();
    for file in files {
        let src = std::fs::read_to_string(&file).expect("read scene-core source file");
        for (idx, line) in src.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            for &pat in FORBIDDEN_PATTERNS {
                if trimmed.contains(pat) {
                    violations.push(format!("{}:{}: forbidden '{}'", file.display(), idx + 1, pat));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "scene-core must remain isolated from llm-runtime, studio-host, and axum:\n{}",
        violations.join("\n")
    );

    // Verify scene-core/Cargo.toml itself declares zero axum / llm-runtime / studio-host deps.
    let sc_cargo = std::fs::read_to_string(core_dir.join("scene-core").join("Cargo.toml"))
        .expect("read scene-core/Cargo.toml");
    for forbidden in ["axum", "llm-runtime", "studio-host", "tao", "wry"] {
        assert!(
            !sc_cargo.contains(forbidden),
            "scene-core/Cargo.toml must not depend on `{forbidden}`"
        );
    }

    // Smoke-verify the 3 canonical architectural facade modules compile and resolve cleanly.
    let _tool_def = studio_host::llm_runtime::tool::film_audio::film_audio_tool_definition();
    let _router = studio_host::studio_host::studio::router();
}

fn sample_three_part_ir() -> ConstructionIr {
    let mut materials = BTreeMap::new();
    materials.insert(
        "hull_metal".to_string(),
        MaterialSpec {
            color: [0.42, 0.56, 0.72],
            roughness: 0.35,
            metallic: 0.7,
            alpha: 1.0,
            double_sided: false,
        },
    );
    materials.insert(
        "accent_paint".to_string(),
        MaterialSpec {
            color: [0.85, 0.34, 0.22],
            roughness: 0.55,
            metallic: 0.1,
            alpha: 1.0,
            double_sided: false,
        },
    );

    ConstructionIr {
        object_id: "depsgraph_drone".to_string(),
        description: "Three-part assembly for incremental depsgraph verification".to_string(),
        unit: "m".to_string(),
        overall_bounds: None,
        reference_hints: None,
        materials,
        components: vec![
            ComponentNode {
                id: "base_body".to_string(),
                role: "chassis".to_string(),
                parent: None,
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.6, 0.5, 0.35],
                    segments: None,
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.2],
                },
                material: Some("hull_metal".to_string()),
                rig_group: None,
            },
            ComponentNode {
                id: "left_wing".to_string(),
                role: "wing".to_string(),
                parent: Some("base_body".to_string()),
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.4, 0.18, 0.08],
                    segments: None,
                },
                modifiers: vec![],
                placement: SpatialRelation::RelativeTo {
                    target: "base_body".to_string(),
                    offset: [-0.45, 0.0, 0.02],
                },
                material: Some("accent_paint".to_string()),
                rig_group: None,
            },
            ComponentNode {
                id: "antenna".to_string(),
                role: "sensor".to_string(),
                parent: Some("base_body".to_string()),
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.06, 0.06, 0.32],
                    segments: Some(12),
                },
                modifiers: vec![],
                placement: SpatialRelation::OnTopOf {
                    target: "base_body".to_string(),
                    gap: 0.0,
                    xy_offset: [0.0, 0.0],
                },
                material: Some("accent_paint".to_string()),
                rig_group: None,
            },
        ],
        constraints: vec![],
    }
}

#[test]
fn fase2_incremental_depsgraph_skips_unchanged_stages_on_material_pose_and_single_part_edits() {
    let ir = sample_three_part_ir();
    let mut scene = UnifiedScene::from_construction_ir_with_auto_rig_and_materials(&ir, None)
        .expect("build multi-part UnifiedScene");

    // Initial build already baked all 3 parts and populated DatablockStore.
    let s0 = scene.depsgraph.stats();
    assert_eq!(s0.material_bake_misses, 3);
    assert_eq!(scene.datablocks.summary().material_entries, 3);

    // A. No-op re-bake hits all 3 material datablocks and skips UV unwrap.
    scene.depsgraph.reset_stats();
    let baked_count = scene.bake_materials().expect("idempotent bake");
    assert_eq!(baked_count, 3);
    let s_noop = scene.depsgraph.stats();
    assert_eq!(s_noop.material_bake_misses, 0, "clean scene must not re-bake");
    assert_eq!(s_noop.material_bake_hits, 3, "all 3 parts must hit material cache");
    assert_eq!(s_noop.uv_misses, 0, "clean UVs must not re-unwrap");
    assert_eq!(s_noop.uv_hits, 3);

    // B. Pose / Keyframe edit bumps ONLY pose_rev, never invalidating geometry/UV/rig/materials.
    let rev_before_pose = scene.depsgraph.revisions();
    scene.depsgraph.reset_stats();
    scene.set_bone_keyframes(vec![
        BoneKeyframe {
            bone: "antenna".to_string(),
            time_s: 0.0,
            rotation_deg: [0.0, 0.0, 0.0],
            position_offset: None,
            ease: Some("linear".to_string()),
        },
        BoneKeyframe {
            bone: "antenna".to_string(),
            time_s: 1.0,
            rotation_deg: [0.0, 35.0, 0.0],
            position_offset: Some([0.0, 0.0, 0.08]),
            ease: Some("linear".to_string()),
        },
    ]);
    let rev_after_pose = scene.depsgraph.revisions();
    assert_eq!(rev_after_pose.geom_rev, rev_before_pose.geom_rev);
    assert_eq!(rev_after_pose.uv_rev, rev_before_pose.uv_rev);
    assert_eq!(rev_after_pose.rig_rev, rev_before_pose.rig_rev);
    assert_eq!(rev_after_pose.mat_rev, rev_before_pose.mat_rev);
    assert_eq!(rev_after_pose.pose_rev, rev_before_pose.pose_rev + 1);

    // Material bake after pose edit must remain 100% cache-hit.
    scene.bake_materials().expect("bake after pose edit");
    let s_pose_bake = scene.depsgraph.stats();
    assert_eq!(s_pose_bake.material_bake_misses, 0);
    assert_eq!(s_pose_bake.material_bake_hits, 3);

    // Evaluating the same timestamp twice hits the shared Arc<EvaluatedSceneFrame> cache.
    let f1 = scene.evaluate_at_shared(0.5).expect("eval t=0.5 #1");
    let f2 = scene.evaluate_at_shared(0.5).expect("eval t=0.5 #2");
    assert!(
        Arc::ptr_eq(&f1, &f2),
        "repeated evaluation at identical (pose_rev, time) must share the same Arc frame"
    );
    let f3 = scene.evaluate_at_shared(1.0).expect("eval t=1.0");
    assert!(!Arc::ptr_eq(&f1, &f3));
    let s_eval = scene.depsgraph.stats();
    assert_eq!(s_eval.pose_eval_misses, 2);
    assert_eq!(s_eval.pose_eval_hits, 1);

    // C. Single-part geometry edit invalidates ONLY "antenna" (siblings hit material & UV cache).
    scene.depsgraph.reset_stats();
    let mut edited_antenna = (*scene.session.get_poly_part("antenna").expect("get antenna")).clone();
    for v in &mut edited_antenna.verts {
        v.z += 0.05;
    }
    let changed = scene
        .update_part_geometry("antenna", edited_antenna)
        .expect("update antenna geometry");
    assert!(changed);
    assert!(scene.depsgraph.entity_flags("antenna").unwrap().material_dirty);
    assert!(!scene.depsgraph.entity_flags("base_body").unwrap().material_dirty);
    assert!(!scene.depsgraph.entity_flags("left_wing").unwrap().material_dirty);

    scene.bake_materials().expect("incremental single-part bake");
    let s_part_edit = scene.depsgraph.stats();
    assert_eq!(
        s_part_edit.material_bake_misses, 1,
        "only the edited part 'antenna' should re-bake"
    );
    assert_eq!(
        s_part_edit.material_bake_hits, 2,
        "untouched siblings 'base_body' and 'left_wing' must hit DatablockStore cache"
    );

    // D. Material-only edit bumps mat_rev without invalidating geometry, UV, rig, or pose.
    let rev_before_mat = scene.depsgraph.revisions();
    scene.depsgraph.reset_stats();
    let updated_mat_doc = serde_json::json!({
        "version": 1,
        "materials": {
            "m_fresh": {
                "preset": "woven_plain",
                "params": { "base_color": [0.22, 0.78, 0.45] }
            }
        },
        "bindings": [
            { "select": { "part": "base_body" }, "material": "m_fresh" },
            { "select": { "part": "left_wing" }, "material": "m_fresh" },
            { "select": { "part": "antenna" }, "material": "m_fresh" }
        ]
    });
    scene
        .set_material_doc(&updated_mat_doc.to_string())
        .expect("set updated material doc");
    let rev_after_mat = scene.depsgraph.revisions();
    assert_eq!(rev_after_mat.geom_rev, rev_before_mat.geom_rev);
    assert_eq!(rev_after_mat.uv_rev, rev_before_mat.uv_rev);
    assert_eq!(rev_after_mat.rig_rev, rev_before_mat.rig_rev);
    assert_eq!(rev_after_mat.pose_rev, rev_before_mat.pose_rev);
    assert_eq!(rev_after_mat.mat_rev, rev_before_mat.mat_rev + 1);

    scene.bake_materials().expect("bake updated materials");
    let s_mat_only = scene.depsgraph.stats();
    assert_eq!(s_mat_only.uv_misses, 0, "material edit must not re-unwrap UVs");
    assert_eq!(s_mat_only.material_bake_misses, 3);
}

#[test]
fn fase2_static_parts_reuse_canonical_rest_mesh_datablocks_across_frames() {
    let ir = sample_three_part_ir();
    let scene = UnifiedScene::from_construction_ir(&ir).expect("build unrigged UnifiedScene");
    assert!(scene.rig.is_none());

    let _f0 = scene.evaluate_at_shared(0.0).expect("eval frame 0");
    let s1 = scene.depsgraph.stats();
    assert_eq!(s1.mesh_view_misses, 3);
    assert_eq!(s1.mesh_view_hits, 0);
    assert_eq!(scene.datablocks.summary().rest_mesh_entries, 3);

    // Different timestamp triggers a new frame entry, but rest meshes for all 3 static parts
    // are served directly from DatablockStore without reconverting PolyMesh -> MeshData.
    let _f1 = scene.evaluate_at_shared(0.75).expect("eval frame 1");
    let s2 = scene.depsgraph.stats();
    assert_eq!(s2.mesh_view_misses, 3);
    assert_eq!(s2.mesh_view_hits, 3);
}
