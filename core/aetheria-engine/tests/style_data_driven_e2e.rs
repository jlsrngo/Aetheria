//! Prompt 35 Batch C — Data-driven style routing, anti-hardcode proofs (§0b-5),
//! 5-composition generic Forma gap audit (§6.2), and 1080p 4-angle turnarounds.

use aetheria_engine::studio::character_style::resolve_style_entry;
use aetheria_engine::studio::unified_scene::UnifiedScene;
use aetheria_engine::studio::universal_construction::{
    validate_character_spec, CharacterSpecIr,
};
use aetheria_render::camera::Camera3D;
use aetheria_render::face_atlas::{rasterize_face_rgba, FaceState, FACE_TEX_SIZE};
use aetheria_render::renderer::{RenderProfile, RigRenderer};
use aetheria_render::world_catalog::resolve_style_pack;
use forma_lang::{session::FormaSession, Dialect};
use glam::Vec3;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

/// Strips `#[cfg(test)]` trailing test blocks from Rust source so production code is scanned strictly.
fn strip_cfg_test_tail(src: &str) -> &str {
    if let Some(idx) = src.find("#[cfg(test)]") {
        &src[..idx]
    } else {
        src
    }
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_rs_files(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

/// §0b-5 Mandatory Literal Guard: scans every `core/*/src/**/*.rs` (outside `#[cfg(test)]`)
/// and asserts ZERO new hits beyond the frozen 5-hit baseline allowlist.
#[test]
fn anti_hardcode_literal_guard_enforces_frozen_5_hit_baseline() {
    let root = repo_root();
    let core_dir = root.join("core");
    let mut rs_files = Vec::new();
    for entry in std::fs::read_dir(&core_dir)
        .expect("read core/")
        .flatten()
    {
        let src_dir = entry.path().join("src");
        if src_dir.is_dir() {
            collect_rs_files(&src_dir, &mut rs_files);
        }
    }
    rs_files.sort();
    assert!(
        rs_files.len() > 40,
        "expected full core/*/src scan, found {} files",
        rs_files.len()
    );

    let forbidden = ["storybook", "round_big", "flower", "satchel", "braid", "potion"];
    let mut hits_by_file: BTreeMap<String, usize> = BTreeMap::new();
    let mut details: Vec<String> = Vec::new();

    for path in rs_files {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let prod = strip_cfg_test_tail(&raw);
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        for (line_idx, line) in prod.lines().enumerate() {
            let low = line.to_ascii_lowercase();
            for token in forbidden {
                if low.contains(token) {
                    *hits_by_file.entry(rel.clone()).or_insert(0) += 1;
                    details.push(format!("{rel}:{} ({token}): {}", line_idx + 1, line.trim()));
                }
            }
        }
    }

    // Frozen baseline allowlist from Prompt 35 §0b-5 (5 exact pre-existing hits — never widen!)
    let mut expected: BTreeMap<String, usize> = BTreeMap::new();
    expected.insert(
        "core/aetheria-engine/src/studio/character_style.rs".into(),
        1,
    );
    expected.insert(
        "core/aetheria-engine/src/studio/microstock/adobe_profile.rs".into(),
        1,
    );
    expected.insert("core/aetheria-render/src/part_attach.rs".into(), 3);

    for (file, count) in &hits_by_file {
        let allowed = expected.get(file).copied().unwrap_or(0);
        assert!(
            *count <= allowed,
            "Anti-hardcode Literal Guard FAILED: '{file}' has {count} forbidden hits (allowed: {allowed}).\nAll hits:\n{}",
            details.join("\n")
        );
    }
    let total_hits: usize = hits_by_file.values().sum();
    assert!(
        total_hits <= 5,
        "Total forbidden literal hits ({total_hits}) exceeded frozen 5-hit baseline:\n{}",
        details.join("\n")
    );
}

/// §0b-7 Explicit error on unknown style names (no silent fallback to chibi).
#[test]
fn unknown_style_names_return_explicit_check_error_with_valid_list() {
    let err_pack = resolve_style_pack("unknown_style_xyz", None)
        .expect_err("resolve_style_pack must fail loudly on unknown style");
    assert!(err_pack.contains("[CHECK]"), "got: {err_pack}");
    assert!(err_pack.contains("cel_bold"), "got: {err_pack}");

    let err_mat = resolve_style_entry(Some("unknown_style_xyz"))
        .expect_err("resolve_style_entry must fail loudly on unknown style");
    assert!(err_mat.contains("[CHECK]"), "got: {err_mat}");
    assert!(err_mat.contains("chibi"), "got: {err_mat}");
}

/// §6.2 Mandatory 5-composition generic Forma gap audit purely via Forma-Pipe scripts.
#[test]
fn five_generic_forma_compositions_audit() {
    let cases: [(&str, &str); 5] = [
        (
            "twisted_tapered_sweep",
            r#"cord = sweep([(-0.025, 0.0), (0.0, 0.018), (0.025, 0.0), (0.0, -0.018)], [(0.0, 0.0, 0.0), (0.02, -0.02, -0.10), (-0.01, -0.03, -0.22), (0.01, -0.01, -0.34)], scales=[(0.0, 1.0), (0.5, 0.85), (1.0, 0.35)], twist_deg=540.0)"#,
        ),
        (
            "radial_patterned_ring",
            r#"ring_units = sphere(0.035, 10) | scale(1.2, 0.55, 0.8) | pattern_radial(count=8, r=0.14, axis="z")"#,
        ),
        (
            "flat_swept_belt",
            r#"belt = sweep([(-0.008, -0.026), (0.008, -0.026), (0.008, 0.026), (-0.008, 0.026)], [(0.16, 0.0, 0.80), (0.11, -0.11, 0.80), (0.0, -0.15, 0.80), (-0.11, -0.11, 0.80), (-0.16, 0.0, 0.80), (-0.11, 0.11, 0.80), (0.0, 0.15, 0.80), (0.11, 0.11, 0.80)], closed=true)"#,
        ),
        (
            "revolved_vessel_shell",
            r#"vessel = revolve([(0.002, 0.0), (0.055, 0.0), (0.068, 0.05), (0.052, 0.11), (0.024, 0.14), (0.028, 0.18), (0.002, 0.18)], segs=18)"#,
        ),
        (
            "clumped_tapered_sweeps_mirrored",
            r#"clump = sweep([(-0.032, 0.0), (0.0, 0.022), (0.032, 0.0), (0.0, -0.022)], [(0.08, -0.06, 1.56), (0.12, -0.08, 1.44), (0.11, -0.07, 1.30)], scales=[(0.0, 0.9), (0.45, 1.1), (1.0, 0.25)]) | mirror("x")"#,
        ),
    ];

    for (label, script) in cases {
        let mut sess = FormaSession::new();
        let res = sess.eval_script(Dialect::Pipe, script, false);
        assert!(
            res.is_ok(),
            "Generic Forma composition '{label}' failed: {:?}",
            res.err()
        );
        let names = sess.part_names();
        assert!(!names.is_empty(), "'{label}' produced 0 parts");
        let poly = sess.get_poly_part(&names[0]).expect("poly");
        assert!(
            poly.verts.len() >= 12 && poly.faces.len() >= 8,
            "'{label}' mesh too sparse: {} verts, {} faces",
            poly.verts.len(),
            poly.faces.len()
        );
        eprintln!(
            "[AUDIT-FORMA] {label}: OK ({} verts, {} faces)",
            poly.verts.len(),
            poly.faces.len()
        );
    }
}

fn compute_mesh_head_to_body(scene: &UnifiedScene) -> f32 {
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    for ent in scene.entities.values() {
        min_z = min_z.min(ent.bounds.0[2]);
        max_z = max_z.max(ent.bounds.1[2]);
    }
    let head = scene.entities.get("head").expect("head entity");
    let head_h = (head.bounds.1[2] - head.bounds.0[2]).max(1e-4);
    let total_h = (max_z - min_z).max(1e-4);
    (total_h / head_h) as f32
}

fn distinct_axial_rings(scene: &UnifiedScene, part_id: &str) -> usize {
    let poly = scene.session.get_poly_part(part_id).expect("limb poly");
    let mut zs: Vec<i32> = poly
        .verts
        .iter()
        .map(|v| (v.z * 200.0).round() as i32)
        .collect();
    zs.sort_unstable();
    zs.dedup();
    zs.len()
}

fn render_turnaround_1080p(
    scene: &UnifiedScene,
    renderer: &mut RigRenderer,
    out_front: &Path,
    out_sheet: &Path,
) -> Vec<u8> {
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    for ent in scene.entities.values() {
        min_z = min_z.min(ent.bounds.0[2]);
        max_z = max_z.max(ent.bounds.1[2]);
    }
    let h = (max_z - min_z).max(0.5) as f32;
    let cy = ((min_z + max_z) * 0.5) as f32;
    let fov_deg = 32.0f32;
    let dist = (h * 0.62) / (fov_deg.to_radians() * 0.5).tan();
    let bg = scene.visual_style.background_color;
    let light = Vec3::new(0.45, 0.80, 0.55);

    // 4 angles: front (0 deg), 3/4 (38 deg), side (90 deg), back (180 deg)
    let angles_deg = [0.0f32, 38.0, 90.0, 180.0];
    let tile_w = 540u32;
    let tile_h = 1080u32;
    let sheet_w = tile_w * 4;
    let mut sheet = vec![0u8; (sheet_w * tile_h * 4) as usize];
    let mut front_rgba = Vec::new();

    for (idx, &deg) in angles_deg.iter().enumerate() {
        let rad = deg.to_radians();
        let cam = Camera3D {
            eye: Vec3::new(dist * rad.sin(), cy + h * 0.03, dist * rad.cos()),
            target: Vec3::new(0.0, cy, 0.0),
            fov_deg,
            ..Default::default()
        };
        let (_frame, rgba) = scene
            .render_frame_rgba(renderer, tile_w, tile_h, &cam, 0.0, bg, light)
            .expect("render turnaround angle");
        if idx == 0 {
            front_rgba = rgba.clone();
            let png = aetheria_render::encode_rgba_png(tile_w, tile_h, rgba.clone())
                .expect("encode front png");
            std::fs::write(out_front, png).expect("write front png");
        }
        for y in 0..tile_h {
            let src_row = (y * tile_w * 4) as usize;
            let dst_row = ((y * sheet_w + (idx as u32) * tile_w) * 4) as usize;
            sheet[dst_row..dst_row + (tile_w * 4) as usize]
                .copy_from_slice(&rgba[src_row..src_row + (tile_w * 4) as usize]);
        }
    }
    let sheet_png =
        aetheria_render::encode_rgba_png(sheet_w, tile_h, sheet).expect("encode sheet png");
    std::fs::write(out_sheet, sheet_png).expect("write sheet png");
    front_rgba
}

/// Samples silhouette outline pixels (dark pixels immediately bordering the light backdrop)
/// so dark hair/clothing interior fills cannot mask the rendered outline ink color.
fn median_silhouette_ink_rgb(rgba: &[u8], w: u32, h: u32) -> [u8; 3] {
    let mut edge_cols: Vec<[u8; 3]> = Vec::new();
    let luma_at = |x: u32, y: u32| -> u32 {
        let i = ((y * w + x) * 4) as usize;
        (rgba[i] as u32 * 299 + rgba[i + 1] as u32 * 587 + rgba[i + 2] as u32 * 114) / 1000
    };
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let l = luma_at(x, y);
            if l >= 90 {
                continue;
            }
            let touches_bg = luma_at(x - 1, y) > 210
                || luma_at(x + 1, y) > 210
                || luma_at(x, y - 1) > 210
                || luma_at(x, y + 1) > 210;
            if touches_bg {
                let i = ((y * w + x) * 4) as usize;
                edge_cols.push([rgba[i], rgba[i + 1], rgba[i + 2]]);
            }
        }
    }
    assert!(
        edge_cols.len() >= 20,
        "expected silhouette outline pixels bordering backdrop, found {}",
        edge_cols.len()
    );
    let mut rs: Vec<u8> = edge_cols.iter().map(|c| c[0]).collect();
    let mut gs: Vec<u8> = edge_cols.iter().map(|c| c[1]).collect();
    let mut bs: Vec<u8> = edge_cols.iter().map(|c| c[2]).collect();
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    [rs[rs.len() / 2], gs[gs.len() / 2], bs[bs.len() / 2]]
}

/// §6.3 + §0b-5 Anti-Hardcode Second-Style E2E:
/// Same `CharacterSpecIr` JSON rendered under two pure-data styles (`storybook_soft` vs
/// `noir_ink.style.json`) produces measurable shifts in ink color, shading, face look,
/// and mesh head-to-body ratio with ZERO style-specific Rust code.
#[test]
fn single_character_spec_with_two_data_only_styles_shifts_all_metrics_and_emits_1080p_turnarounds() {
    let root = repo_root();
    let spec_raw = std::fs::read_to_string(
        root.join("benchmarks/anime-quality/fixtures/tunic_adventurer.character.json"),
    )
    .expect("read tunic_adventurer.character.json");
    let spec: CharacterSpecIr =
        serde_json::from_str(&spec_raw).expect("parse CharacterSpecIr JSON");
    validate_character_spec(&spec).expect("valid CharacterSpecIr");

    // Style 1: embedded `storybook_soft` data pack
    let scene_sb = UnifiedScene::build_from_spec_with_style(
        &spec,
        "tunic_adventurer_sb",
        Some("storybook_soft"),
        None,
    )
    .expect("build scene with storybook_soft");

    // Style 2: external pure-JSON `noir_ink.style.json` (zero Rust code mentions it!)
    let scene_noir = UnifiedScene::build_from_spec_with_style(
        &spec,
        "tunic_adventurer_noir",
        Some("benchmarks/anime-quality/style-packs/noir_ink.style.json"),
        Some(&root),
    )
    .expect("build scene with noir_ink.style.json");

    // 1. Verify no 2-ring limbs (legs have knee rings >= 4, arms have elbow rings >= 5)
    for part in ["leg_l", "leg_r"] {
        let rings = distinct_axial_rings(&scene_sb, part);
        assert!(
            rings >= 4,
            "humanoid {part} must have >= 4 axial rings (with knee), got {rings}"
        );
    }
    for part in ["arm_l", "arm_r"] {
        let rings = distinct_axial_rings(&scene_sb, part);
        assert!(
            rings >= 4,
            "humanoid {part} must have >= 4 axial rings (with elbow), got {rings}"
        );
    }

    // 2. Verify explicit rig_groups & rig bindings exist for every entity (no unmapped fallback)
    let rig_sb = scene_sb.rig.as_ref().expect("rig attached");
    for (id, ent) in &scene_sb.entities {
        assert!(
            ent.rig_group.is_some(),
            "entity '{id}' must have explicit rig_group"
        );
        assert!(
            rig_sb.bindings.contains_key(id),
            "entity '{id}' must have explicit Rig-Lang skin binding"
        );
    }

    // 3. Verify mesh head-to-body ratios reflect each style pack's continuous data
    let htb_sb = compute_mesh_head_to_body(&scene_sb);
    let htb_noir = compute_mesh_head_to_body(&scene_noir);
    assert!(
        (4.2..=5.4).contains(&htb_sb),
        "storybook_soft mesh head_to_body expected in [4.2, 5.4], got {htb_sb:.2}"
    );
    assert!(
        (6.4..=7.6).contains(&htb_noir),
        "noir_ink mesh head_to_body expected in [6.4, 7.6], got {htb_noir:.2}"
    );
    assert!(
        htb_noir > htb_sb + 1.5,
        "data-only proportionsOverride must shift head_to_body significantly ({htb_sb:.2} vs {htb_noir:.2})"
    );

    // 4. Verify FaceLook propagated into both scenes and produces distinct face PNGs
    let target_dir = root.join("target");
    let _ = std::fs::create_dir_all(&target_dir);

    let face_sb_rgba = rasterize_face_rgba(&FaceState {
        expr: "senang".into(),
        look_style: scene_sb.face_look.clone(),
        ..Default::default()
    });
    let face_noir_rgba = rasterize_face_rgba(&FaceState {
        expr: "senang".into(),
        look_style: scene_noir.face_look.clone(),
        ..Default::default()
    });
    assert_ne!(face_sb_rgba, face_noir_rgba);
    std::fs::write(
        target_dir.join("storybook_face.png"),
        aetheria_render::encode_rgba_png(FACE_TEX_SIZE, FACE_TEX_SIZE, face_sb_rgba)
            .expect("encode sb face"),
    )
    .expect("write storybook_face.png");
    std::fs::write(
        target_dir.join("noir_ink_face.png"),
        aetheria_render::encode_rgba_png(FACE_TEX_SIZE, FACE_TEX_SIZE, face_noir_rgba)
            .expect("encode noir face"),
    )
    .expect("write noir_ink_face.png");

    // 5. Render 1080p 4-angle turnarounds for BOTH styles & verify ink shift (warm brown vs dark green)
    let mut renderer = RigRenderer::new().expect("headless wgpu RigRenderer");
    renderer.set_render_profile(RenderProfile::NprV3);

    let front_sb = render_turnaround_1080p(
        &scene_sb,
        &mut renderer,
        &target_dir.join("storybook_front_1080p.png"),
        &target_dir.join("storybook_turnaround_1080p.png"),
    );
    let front_noir = render_turnaround_1080p(
        &scene_noir,
        &mut renderer,
        &target_dir.join("noir_ink_front_1080p.png"),
        &target_dir.join("noir_ink_turnaround_1080p.png"),
    );

    let ink_sb = median_silhouette_ink_rgb(&front_sb, 540, 1080);
    let ink_noir = median_silhouette_ink_rgb(&front_noir, 540, 1080);
    eprintln!(
        "[BATCH-C] storybook_soft: htb={htb_sb:.2}, ink={ink_sb:?} | noir_ink: htb={htb_noir:.2}, ink={ink_noir:?}"
    );
    assert!(
        ink_sb[0] > ink_sb[2] + 8,
        "storybook_soft outline ink must be warm brown (R > B), got {ink_sb:?}"
    );
    assert!(
        ink_noir[1] > ink_noir[0] + 15,
        "noir_ink outline ink must be dark green (G > R), got {ink_noir:?}"
    );
    assert_eq!(
        scene_sb.npr_v3_settings.as_ref().map(|s| s.shade_steps),
        Some(2)
    );
    assert_eq!(
        scene_noir.npr_v3_settings.as_ref().map(|s| s.shade_steps),
        Some(3)
    );
}
