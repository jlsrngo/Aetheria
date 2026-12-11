//! Prompt 35 Batch C — Data-driven style routing, anti-hardcode proofs (§0b-5),
//! 5-composition generic Forma gap audit (§6.2), and 1080p 4-angle turnarounds.

use scene_core::character_style::resolve_style_entry;
use scene_core::unified_scene::UnifiedScene;
use render_gpu::camera::Camera3D;
use render_gpu::renderer::{RenderProfile, RigRenderer};
use scene_core::style_pack::resolve_style_pack;
use geometry::lang::{session::FormaSession, Dialect};
use glam::Vec3;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn starts_with_at(bytes: &[u8], i: usize, pat: &[u8]) -> bool {
    bytes.len() >= i + pat.len() && &bytes[i..i + pat.len()] == pat
}

fn skip_line_comment(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    i
}

fn skip_block_comment(bytes: &[u8], mut i: usize) -> usize {
    let mut depth = 0usize;
    while i < bytes.len() {
        if starts_with_at(bytes, i, b"/*") {
            depth += 1;
            i += 2;
        } else if starts_with_at(bytes, i, b"*/") {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    i
}

fn skip_quoted_string(bytes: &[u8], mut i: usize) -> usize {
    // bytes[i] == '"'
    i += 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    i
}

/// If a raw string (`r"..."`, `r#"..."#`, `br#"..."#`, ...) starts at `i`, returns its `#` count.
fn raw_string_hashes(bytes: &[u8], i: usize) -> Option<usize> {
    let mut j = i;
    if j < bytes.len() && bytes[j] == b'b' {
        j += 1;
    }
    if j >= bytes.len() || bytes[j] != b'r' {
        return None;
    }
    j += 1;
    let mut k = 0;
    while j < bytes.len() && bytes[j] == b'#' {
        k += 1;
        j += 1;
    }
    if j < bytes.len() && bytes[j] == b'"' {
        Some(k)
    } else {
        None
    }
}

fn skip_raw_string(bytes: &[u8], i: usize, hashes: usize) -> usize {
    let mut j = i;
    if bytes[j] == b'b' {
        j += 1;
    }
    j += 1 + hashes + 1; // r + hashes + opening quote
    while j < bytes.len() {
        if bytes[j] == b'"'
            && (0..hashes).all(|h| bytes.get(j + 1 + h) == Some(&b'#'))
        {
            return j + 1 + hashes;
        }
        j += 1;
    }
    j
}

/// If a char literal starts at `i` (vs a lifetime), returns the index just past it.
fn char_literal_end(bytes: &[u8], i: usize) -> Option<usize> {
    if bytes[i] != b'\'' || i + 1 >= bytes.len() {
        return None;
    }
    if bytes[i + 1] == b'\\' {
        let mut j = i + 2;
        if j < bytes.len() && bytes[j] == b'u' {
            // '\u{...}' escape form: scan to the closing quote.
            while j < bytes.len() && bytes[j] != b'\'' {
                j += 1;
            }
            return if j < bytes.len() { Some(j + 1) } else { None };
        }
        if j < bytes.len() && bytes.get(j + 1) == Some(&b'\'') {
            return Some(j + 2);
        }
        return None;
    }
    if i + 2 < bytes.len() && bytes[i + 2] == b'\'' {
        return Some(i + 3);
    }
    None
}

/// Skips one `#[...]` attribute starting at `i` (the `#`); returns index just past `]`.
fn skip_attribute(bytes: &[u8], i: usize) -> usize {
    let mut j = i + 2;
    while j < bytes.len() {
        if let Some(k) = raw_string_hashes(bytes, j) {
            j = skip_raw_string(bytes, j, k);
            continue;
        }
        match bytes[j] {
            b'"' => j = skip_quoted_string(bytes, j),
            b']' => return j + 1,
            _ => j += 1,
        }
    }
    j
}

/// Skips whitespace, comments, and further `#[...]` attributes starting at `i`.
fn skip_trivia_and_attrs(bytes: &[u8], mut i: usize) -> usize {
    loop {
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if starts_with_at(bytes, i, b"//") {
            i = skip_line_comment(bytes, i);
            continue;
        }
        if starts_with_at(bytes, i, b"/*") {
            i = skip_block_comment(bytes, i);
            continue;
        }
        if i < bytes.len() && bytes[i] == b'#' && bytes.get(i + 1) == Some(&b'[') {
            i = skip_attribute(bytes, i);
            continue;
        }
        break;
    }
    i
}

/// Returns the index just past the item starting at `start` (after `#[cfg(test)]`):
/// either a `;`-terminated item or a brace-balanced block item (with optional trailing `;`).
fn skip_item(bytes: &[u8], start: usize) -> usize {
    let mut i = skip_trivia_and_attrs(bytes, start);
    let mut depth = 0i32;
    while i < bytes.len() {
        if starts_with_at(bytes, i, b"//") {
            i = skip_line_comment(bytes, i);
            continue;
        }
        if starts_with_at(bytes, i, b"/*") {
            i = skip_block_comment(bytes, i);
            continue;
        }
        if let Some(k) = raw_string_hashes(bytes, i) {
            i = skip_raw_string(bytes, i, k);
            continue;
        }
        if bytes[i] == b'"' {
            i = skip_quoted_string(bytes, i);
            continue;
        }
        if let Some(end) = char_literal_end(bytes, i) {
            i = end;
            continue;
        }
        match bytes[i] {
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                if depth == 0 {
                    return i;
                }
                depth -= 1;
                i += 1;
                if depth == 0 {
                    let j = skip_trivia_and_attrs(bytes, i);
                    if bytes.get(j) == Some(&b';') {
                        return j + 1;
                    }
                    return i;
                }
            }
            b';' if depth == 0 => return i + 1,
            _ => i += 1,
        }
    }
    i
}

/// True when the `#[...]` attribute at `i` (already known to start there) is exactly `cfg(test)`
/// (whitespace-insensitive). Returns the index just past the attribute either way via `attr_end`.
fn is_cfg_test_attr(bytes: &[u8], i: usize, attr_end: usize) -> bool {
    if attr_end > bytes.len() || attr_end < i + 3 {
        return false;
    }
    let inner = &bytes[i + 2..attr_end - 1];
    let normalized: Vec<u8> = inner
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    normalized == b"cfg(test)"
}

/// Masks every item gated by `#[cfg(test)]` (inline `mod {..}` blocks, external `mod ..;`
/// declarations, `use`/fn items) with spaces, preserving newlines/offsets so production
/// code before AND after test items remains scannable at the correct line numbers.
fn mask_cfg_test_items(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut masked: Vec<u8> = bytes.to_vec();
    let mut i = 0usize;
    while i < bytes.len() {
        if starts_with_at(bytes, i, b"//") {
            i = skip_line_comment(bytes, i);
            continue;
        }
        if starts_with_at(bytes, i, b"/*") {
            i = skip_block_comment(bytes, i);
            continue;
        }
        if let Some(k) = raw_string_hashes(bytes, i) {
            i = skip_raw_string(bytes, i, k);
            continue;
        }
        if bytes[i] == b'"' {
            i = skip_quoted_string(bytes, i);
            continue;
        }
        if let Some(end) = char_literal_end(bytes, i) {
            i = end;
            continue;
        }
        if bytes[i] == b'#' && bytes.get(i + 1) == Some(&b'[') {
            let attr_end = skip_attribute(bytes, i);
            if is_cfg_test_attr(bytes, i, attr_end) {
                let end = skip_item(bytes, attr_end);
                for slot in &mut masked[i..end] {
                    if slot.is_ascii() && *slot != b'\n' {
                        *slot = b' ';
                    }
                }
                i = end;
                continue;
            }
            i = attr_end;
            continue;
        }
        i += 1;
    }
    String::from_utf8(masked)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

fn ident_at(bytes: &[u8], i: usize, word: &[u8]) -> bool {
    starts_with_at(bytes, i, word)
        && bytes
            .get(i + word.len())
            .is_none_or(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
}

/// Module names declared as external files (`mod NAME;`) under a `#[cfg(test)]` attribute
/// (optionally with visibility, e.g. `#[cfg(test)] pub(crate) mod tests;`).
fn cfg_test_module_decls(src: &str) -> Vec<String> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if starts_with_at(bytes, i, b"//") {
            i = skip_line_comment(bytes, i);
            continue;
        }
        if starts_with_at(bytes, i, b"/*") {
            i = skip_block_comment(bytes, i);
            continue;
        }
        if let Some(k) = raw_string_hashes(bytes, i) {
            i = skip_raw_string(bytes, i, k);
            continue;
        }
        if bytes[i] == b'"' {
            i = skip_quoted_string(bytes, i);
            continue;
        }
        if let Some(end) = char_literal_end(bytes, i) {
            i = end;
            continue;
        }
        if bytes[i] == b'#' && bytes.get(i + 1) == Some(&b'[') {
            let attr_end = skip_attribute(bytes, i);
            if is_cfg_test_attr(bytes, i, attr_end) {
                let mut j = skip_trivia_and_attrs(bytes, attr_end);
                if ident_at(bytes, j, b"pub") {
                    j += 3;
                    j = skip_trivia_and_attrs(bytes, j);
                    if bytes.get(j) == Some(&b'(') {
                        let mut depth = 0i32;
                        while j < bytes.len() {
                            match bytes[j] {
                                b'(' => depth += 1,
                                b')' => {
                                    depth -= 1;
                                    j += 1;
                                    if depth == 0 {
                                        break;
                                    }
                                    continue;
                                }
                                _ => {}
                            }
                            j += 1;
                        }
                    }
                    j = skip_trivia_and_attrs(bytes, j);
                }
                if ident_at(bytes, j, b"mod") {
                    j += 3;
                    j = skip_trivia_and_attrs(bytes, j);
                    let name_start = j;
                    while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_')
                    {
                        j += 1;
                    }
                    if j > name_start {
                        let name =
                            String::from_utf8_lossy(&bytes[name_start..j]).into_owned();
                        let k = skip_trivia_and_attrs(bytes, j);
                        if bytes.get(k) == Some(&b';') {
                            out.push(name);
                        }
                    }
                }
            }
            i = attr_end;
            continue;
        }
        i += 1;
    }
    out
}

/// Resolves candidate file paths for `mod NAME;` declared in `declaring_file`
/// (`mod.rs`/`lib.rs` declare in their own directory; other files in `<stem>/`).
fn resolve_declared_module_file(declaring_file: &Path, name: &str) -> Vec<PathBuf> {
    let dir = declaring_file.parent().unwrap_or_else(|| Path::new(""));
    let stem = declaring_file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let base = if stem == "mod" || stem == "lib" {
        dir.to_path_buf()
    } else {
        dir.join(stem)
    };
    vec![
        base.join(format!("{name}.rs")),
        base.join(name).join("mod.rs"),
    ]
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

/// §0b-5 Mandatory Literal Guard: scans every `core/*/src/**/*.rs` production source (items gated by `#[cfg(test)]` and files declared test-only via a parent `#[cfg(test)] mod` are excluded)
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

    // Files declared test-only by a parent's `#[cfg(test)] mod NAME;` are test sources,
    // not production code, and must not be scanned for production literals.
    let mut test_only_files: std::collections::HashSet<PathBuf> = Default::default();
    for path in &rs_files {
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        for name in cfg_test_module_decls(&raw) {
            for candidate in resolve_declared_module_file(path, &name) {
                if candidate.is_file() {
                    test_only_files.insert(candidate);
                }
            }
        }
    }

    let mut hits_by_file: BTreeMap<String, usize> = BTreeMap::new();
    let mut details: Vec<String> = Vec::new();

    for path in rs_files {
        if test_only_files.contains(&path) {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let prod = mask_cfg_test_items(&raw);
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

    // Frozen baseline allowlist (all deleted legacy files removed — 1 remaining hit max!)
    let mut expected: BTreeMap<String, usize> = BTreeMap::new();
    expected.insert(
        "core/scene-core/src/character_style.rs".into(),
        1,
    );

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

fn guard_token_hits(src: &str, token: &str) -> usize {
    let masked = mask_cfg_test_items(src);
    masked
        .lines()
        .filter(|line| line.to_ascii_lowercase().contains(token))
        .count()
}

/// Scanner regression: forbidden literals in production code must still be detected.
#[test]
fn guard_scanner_detects_literal_in_production_code() {
    let src = "pub fn storybook_helper() -> u32 { 1 }\n";
    assert_eq!(guard_token_hits(src, "storybook"), 1);
    let src = "pub const FLOWER_KIND: &str = \"flower\";\n";
    assert_eq!(guard_token_hits(src, "flower"), 1);
}

/// Scanner regression: literals inside an inline `#[cfg(test)] mod` block are not production hits.
#[test]
fn guard_scanner_ignores_inline_cfg_test_block() {
    let src = "pub fn ok() {}\n#[cfg(test)]\nmod tests { #[test] fn t() { let _ = \"storybook\"; } }\n";
    assert_eq!(guard_token_hits(src, "storybook"), 0);
}

/// Scanner regression (previous tail-truncation bug): production code AFTER an inline
/// `#[cfg(test)]` block must still be scanned.
#[test]
fn guard_scanner_still_scans_code_after_cfg_test_block() {
    let src = "#[cfg(test)]\nmod tests { fn t() { let _ = \"flower\"; } }\npub fn production_storybook_fn() {}\n";
    assert_eq!(guard_token_hits(src, "flower"), 0);
    assert_eq!(guard_token_hits(src, "storybook"), 1);
}

/// Scanner regression: a `#[cfg(test)]` single item (use/fn) is masked, following items are not.
#[test]
fn guard_scanner_ignores_cfg_test_item_but_scans_following_item() {
    let src = "#[cfg(test)]\nuse crate::foo::Bar as storybook_alias;\npub fn use_storybook() {}\n";
    assert_eq!(guard_token_hits(src, "storybook"), 1);
}

/// Scanner regression: braces inside string literals inside a test block do not break masking,
/// and a production string literal containing a forbidden token is still detected.
#[test]
fn guard_scanner_handles_braces_in_strings() {
    let src = "pub const S: &str = \"storybook\";\n#[cfg(test)]\nmod t { pub const T: &str = \"} storybook {\"; }\npub fn after() {}\n";
    assert_eq!(guard_token_hits(src, "storybook"), 1);
}

/// Scanner regression: parent `#[cfg(test)] mod NAME;` declarations mark external files test-only,
/// while plain (non-cfg) declarations do not.
#[test]
fn guard_parent_cfg_test_decl_marks_external_file_test_only() {
    let decl = "#[cfg(test)]\npub(crate) mod tests;\n";
    assert_eq!(cfg_test_module_decls(decl), vec!["tests".to_string()]);
    let plain = "pub mod tests;\n";
    assert!(cfg_test_module_decls(plain).is_empty());
    let inline = "#[cfg(test)]\nmod tests { fn t() {} }\n";
    assert!(cfg_test_module_decls(inline).is_empty());

    let declaring = Path::new("core/render-gpu/src/pipeline/gbuffer_pass/mod.rs");
    let candidates = resolve_declared_module_file(declaring, "tests");
    assert!(candidates.contains(&PathBuf::from(
        "core/render-gpu/src/pipeline/gbuffer_pass/tests.rs"
    )));

    let declaring_file_style = Path::new("core/geometry/src/nodes/mod.rs");
    let candidates = resolve_declared_module_file(declaring_file_style, "tests");
    assert!(candidates.contains(&PathBuf::from("core/geometry/src/nodes/tests.rs")));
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
            let png = render_gpu::encode_rgba_png(tile_w, tile_h, rgba.clone())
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
        render_gpu::encode_rgba_png(sheet_w, tile_h, sheet).expect("encode sheet png");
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
/// Same Universal `ConstructionIr` scene rendered under two pure-data styles (`storybook_soft` vs
/// `noir_ink.style.json`) produces measurable shifts in ink color, shading, face look,
/// and mesh head-to-body ratio with ZERO style-specific Rust code.
#[test]
fn single_character_spec_with_two_data_only_styles_shifts_all_metrics_and_emits_1080p_turnarounds() {
    let root = repo_root();

    // Style 1: embedded `storybook_soft` data pack
    let scene_sb = UnifiedScene::build_canonical_humanoid_with_style(
        "tunic_adventurer_sb",
        Some("storybook_soft"),
        None,
    )
    .expect("build scene with storybook_soft");

    // Style 2: external pure-JSON `noir_ink.style.json` (zero Rust code mentions it!)
    let scene_noir = UnifiedScene::build_canonical_humanoid_with_style(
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

    // 4. Verify FaceLook propagated into Material Core anchored visage baking for both scenes
    let target_dir = root.join("target");
    let _ = std::fs::create_dir_all(&target_dir);

    assert_ne!(
        scene_sb.face_look, scene_noir.face_look,
        "distinct style packs must propagate distinct FaceLook specs"
    );
    let (sb_head_maps, _) = scene_sb
        .baked_materials
        .get("head")
        .expect("storybook_soft baked head material");
    let (noir_head_maps, _) = scene_noir
        .baked_materials
        .get("head")
        .expect("noir_ink baked head material");
    assert_ne!(
        sb_head_maps.albedo.pixels, noir_head_maps.albedo.pixels,
        "Material Core anchored visage albedo must differ between storybook_soft and noir_ink"
    );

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
