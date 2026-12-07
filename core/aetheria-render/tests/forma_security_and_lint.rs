use aetheria_render::mesh::box_mesh;
use aetheria_render::parametric::forma_bridge::{
    forma_mesh_to_glb, FormaSceneSession, MAX_FORMA_SCRIPT_BYTES,
};
use aetheria_render::parametric::grammar::facade_division;
use forma_lang::Dialect;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn g9_forma_scene_sandbox_blocks_fs_import_size_and_triangle_abuse() {
    let mut sess = FormaSceneSession::new();
    assert!(
        !sess.scene.allow_fs_import,
        "sandbox must disable fs import"
    );

    // Arbitrary OS/relative file loads must be rejected
    for bad in [
        "a = load(\"/etc/hostname\")",
        "a = load(\"C:\\\\Windows\\\\win.ini\")",
        "a = load(\"../x.glb\")",
    ] {
        let err = sess.eval_script(Dialect::Pipe, bad, true).unwrap_err();
        assert!(
            err.contains("filesystem import disabled") || err.contains("load"),
            "expected sandbox error for `{bad}`, got: {err}"
        );
    }

    // Valid in-memory asset via insert_workspace_asset works
    let tmp = std::env::temp_dir().join("aetheria_forma_sandbox_test");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let glb = forma_mesh_to_glb(&box_mesh([0.5, 0.5, 0.5])).unwrap();
    std::fs::write(tmp.join("box.glb"), &glb).unwrap();

    // Traversal must be rejected by insert_workspace_asset
    assert!(sess.insert_workspace_asset(&tmp, "../outside.glb").is_err());
    sess.insert_workspace_asset(&tmp, "box.glb").unwrap();
    let loaded = sess
        .eval_script(Dialect::Pipe, "p = load(\"box.glb\")", true)
        .expect("in-memory workspace asset should load");
    assert_eq!(loaded.observation.parts.len(), 1);
    let _ = std::fs::remove_dir_all(&tmp);

    // > 64 KiB script must be rejected
    let huge = format!(
        "b = box(1,1,1)\n{}",
        "# pad\n".repeat(MAX_FORMA_SCRIPT_BYTES / 5)
    );
    assert!(huge.len() > MAX_FORMA_SCRIPT_BYTES);
    let err_sz = sess.eval_script(Dialect::Pipe, &huge, true).unwrap_err();
    assert!(
        err_sz.contains("64 KiB"),
        "expected 64 KiB limit error, got: {err_sz}"
    );

    // > MAX_GENERATED_TRIS must be rejected cleanly
    let mut sess_tri = FormaSceneSession::new();
    let err_tri = sess_tri
        .eval_script(
            Dialect::Pipe,
            "s = sphere(1, 32) | subsurf(levels=4)",
            false,
        )
        .unwrap_err();
    assert!(
        err_tri.contains("MAX_GENERATED_TRIS") || err_tri.contains("exceeds"),
        "expected triangle budget error, got: {err_tri}"
    );
}

#[test]
fn m1_facade_division_propagates_errors_without_silent_empty_fallback() {
    assert!(facade_division(0.0, 3.0, 4, 2, 0.1, 0.1).is_err());
    assert!(facade_division(4.0, -1.0, 4, 2, 0.1, 0.1).is_err());
}

#[test]
fn g3_no_unsandboxed_scene_new_and_no_deleted_modeler_refs() {
    let root = repo_root();
    let mut stack = vec![
        root.join("core/aetheria-render/src"),
        root.join("core/aetheria-engine/src"),
    ];
    let mut scene_new_sites = Vec::new();
    let forbidden = [
        "cutout_rig",
        "cutout_slice",
        "cutout_bind",
        "sdf_extrude",
        "visual_hull",
        "auto_rig_hull",
        "sculpt25d",
        "character_blueprint",
        "CharacterBlueprintSpec",
        "CompiledBlueprint",
        "AutoRigHullOptions",
    ];
    let mut bad_refs = Vec::new();

    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
                let rel = p
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let text = std::fs::read_to_string(&p).unwrap();
                for (ln, line) in text.lines().enumerate() {
                    if line.contains("Scene::new()")
                        && rel != "core/aetheria-render/src/parametric/forma_bridge.rs"
                    {
                        scene_new_sites.push(format!("{rel}:{}", ln + 1));
                    }
                    for tok in forbidden {
                        if line.contains(tok)
                            && !line.contains("!unconf[\"error\"]")
                            && !line.contains("removed visual_hull")
                        {
                            bad_refs.push(format!("{rel}:{}: {tok}", ln + 1));
                        }
                    }
                }
            }
        }
    }
    assert!(
        scene_new_sites.is_empty(),
        "unsandboxed Scene::new() found: {:?}",
        scene_new_sites
    );
    assert!(
        bad_refs.is_empty(),
        "deleted modeler refs found: {:?}",
        bad_refs
    );
    assert!(!Path::new(&root.join("scripts/test-rig-cutout-e2e.mjs")).exists());
    assert!(!Path::new(&root.join("scripts/test-part-tree-skin-e2e.mjs")).exists());
    assert!(!Path::new(&root.join("scripts/blender/rig_visual_hull_template.py")).exists());
}
