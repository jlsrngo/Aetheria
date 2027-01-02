use scene_core::construction::{
    plan_and_build, ComponentNode, ConstraintPackCatalog, ConstructionIr, GeometryIntent, PackRef,
    PrimitiveKind, RoleBinding, SemanticConstraint, SpatialRelation, ToleranceLevel,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const FORBIDDEN_WORDS: &[&str] = &[
    "skeleton",
    "human",
    "humanoid",
    "femur",
    "humerus",
    "clavicle",
    "sternum",
    "quadruped",
    "table",
    "chair",
    "biped",
    "skull",
    "rib",
    "head",
    "bust",
    "jaw",
    "nose",
    "cheek",
    "brow",
    "mouth",
    "lip",
    "chin",
    "ear",
    "torso",
    "arm",
    "leg",
    "wing",
    "tail",
];

const EXPLICIT_EXEMPTIONS: &[&str] = &[
    "../geometry/src/core/model/primitives/head_form.rs",
    "assets/constraint_packs.json",
    "assets/parametric_maps.json",
];

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_rs_files(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

fn is_explicitly_exempt(path: &Path) -> bool {
    let norm = path.to_string_lossy().replace('\\', "/");
    EXPLICIT_EXEMPTIONS.iter().any(|ex| norm == *ex)
}

fn extract_string_literals(src: &str) -> Vec<(usize, String)> {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut out = Vec::new();

    while i < n {
        if bytes[i] == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if bytes[i] == b'"' {
            let start_line = line;
            i += 1;
            let mut buf = String::new();
            while i < n {
                if bytes[i] == b'\\' && i + 1 < n {
                    if bytes[i + 1] == b'\n' {
                        line += 1;
                    }
                    buf.push(bytes[i + 1] as char);
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' {
                    line += 1;
                }
                buf.push(bytes[i] as char);
                i += 1;
            }
            out.push((start_line, buf));
            continue;
        }
        i += 1;
    }
    out
}

fn find_forbidden_words_in_source(path_label: &str, src: &str) -> Vec<String> {
    let mut violations = Vec::new();
    for (line_no, lit) in extract_string_literals(src) {
        let low = lit.to_ascii_lowercase();
        for token in low.split(|c: char| !c.is_ascii_alphanumeric()) {
            if token.is_empty() {
                continue;
            }
            if FORBIDDEN_WORDS.contains(&token) {
                violations.push(format!(
                    "{path_label}:{line_no}: forbidden category/anatomy token '{token}' in literal \"{lit}\""
                ));
            }
        }
    }
    violations
}

fn has_nonzero_fractional_float_literal(args: &str) -> Option<String> {
    let bytes = args.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    while i < n {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < n && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                i += 1;
            }
            if i < n && bytes[i] == b'.' && i + 1 < n && bytes[i + 1].is_ascii_digit() {
                i += 1;
                let frac_start = i;
                while i < n && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                    i += 1;
                }
                let frac = &args[frac_start..i];
                if frac.bytes().any(|b| matches!(b, b'1'..=b'9')) {
                    return Some(args[start..i].to_string());
                }
            }
            continue;
        }
        i += 1;
    }
    None
}

fn find_fractional_clamp_literals(path_label: &str, src: &str) -> Vec<String> {
    let mut violations = Vec::new();
    let needle = ".clamp(";
    let mut search_from = 0usize;
    while let Some(rel) = src[search_from..].find(needle) {
        let abs = search_from + rel;
        let line_no = src[..abs].bytes().filter(|&b| b == b'\n').count() + 1;
        let args_start = abs + needle.len();
        let mut depth = 1usize;
        let mut end = args_start;
        for (off, ch) in src[args_start..].char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = args_start + off;
                        break;
                    }
                }
                _ => {}
            }
        }
        let args = &src[args_start..end];
        if let Some(lit) = has_nonzero_fractional_float_literal(args) {
            violations.push(format!(
                "{path_label}:{line_no}: forbidden fractional float literal '{lit}' inside .clamp({args})"
            ));
        }
        search_from = args_start;
    }
    violations
}

fn scan_rust_source_for_violations(
    path_label: &str,
    src: &str,
    forbid_mesh_loops: bool,
) -> Vec<String> {
    let mut out = find_forbidden_words_in_source(path_label, src);
    out.extend(find_fractional_clamp_literals(path_label, src));
    if forbid_mesh_loops {
        for (idx, line) in src.lines().enumerate() {
            if line.contains(".verts") && !line.contains("invariants.verts") {
                out.push(format!(
                    "{path_label}:{}: forbidden raw mesh .verts loop inside construction/",
                    idx + 1
                ));
            }
        }
    }
    out
}

#[test]
fn construction_and_measure_rust_sources_contain_zero_category_literals_or_mesh_loops() {
    let construction_dir = Path::new("src/construction");
    let measure_dir = Path::new("../geometry/src/core/model/measure");
    let perception_dir = Path::new("../llm-runtime/src/tool/perception");

    let mut files = Vec::new();
    collect_rs_files(construction_dir, &mut files);
    collect_rs_files(measure_dir, &mut files);
    collect_rs_files(perception_dir, &mut files);
    files.sort();
    assert!(
        files.len() >= 14,
        "expected >=14 Rust files across construction/, measure/, and perception/, found {}",
        files.len()
    );

    for ex in EXPLICIT_EXEMPTIONS {
        assert!(
            Path::new(ex).is_file(),
            "explicit exemption {ex} must exist"
        );
    }

    let mut all_violations = Vec::new();
    for path in &files {
        if is_explicitly_exempt(path) {
            continue;
        }
        let src = fs::read_to_string(path).expect("read source file");
        let label = path.to_string_lossy();
        let forbid_loops = path.starts_with(construction_dir);
        all_violations.extend(scan_rust_source_for_violations(&label, &src, forbid_loops));
    }

    assert!(
        all_violations.is_empty(),
        "architecture guard violations ({}):\n{}",
        all_violations.len(),
        all_violations.join("\n")
    );
}

#[test]
fn guard_negative_test_rejects_forbidden_word_and_fractional_clamp() {
    let synthetic_bad_source = r#"
        fn bad_mapper(v: f64) -> (&'static str, f64) {
            let key = "jaw";
            let mapped = (v * 0.70).clamp(0.4, 1.05);
            (key, mapped)
        }
    "#;
    let violations = scan_rust_source_for_violations("synthetic_bad.rs", synthetic_bad_source, true);
    assert!(
        violations.iter().any(|v| v.contains("forbidden category/anatomy token 'jaw'")),
        "expected guard to catch forbidden token 'jaw', got: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("forbidden fractional float literal") && v.contains(".clamp(0.4, 1.05)")),
        "expected guard to catch fractional clamp literal, got: {violations:?}"
    );
}

#[test]
fn pack_tolerance_lock_rejects_loosening_and_warns_on_wide_overall_bounds() {
    let catalog = ConstraintPackCatalog::load_embedded();
    assert!(catalog.packs.len() >= 4, "expected embedded JSON packs");

    let mut role_map = BTreeMap::new();
    role_map.insert("top".into(), RoleBinding::Single("board".into()));
    role_map.insert("leg_fl".into(), RoleBinding::Single("l1".into()));
    role_map.insert("leg_fr".into(), RoleBinding::Single("l2".into()));
    role_map.insert("leg_bl".into(), RoleBinding::Single("l3".into()));
    role_map.insert("leg_br".into(), RoleBinding::Single("l4".into()));
    role_map.insert(
        "legs".into(),
        RoleBinding::Group(vec!["l1".into(), "l2".into(), "l3".into(), "l4".into()]),
    );

    let leg = |id: &str, x: f64, y: f64, h: f64| ComponentNode {
        id: id.into(),
        role: "support".into(),
        parent: None,
        geometry: GeometryIntent::Primitive {
            primitive: PrimitiveKind::Box,
            dims: [0.06, 0.06, h],
            segments: None,
        },
        modifiers: vec![],
        placement: SpatialRelation::Absolute {
            position: [x, y, h * 0.5],
        },
        material: None,
        rig_group: None,
    };

    let ir = ConstructionIr {
        object_id: "lock_test".into(),
        overall_bounds: Some([1.2, 0.8, 0.8]),
        packs: vec![PackRef {
            name: catalog.packs[0].id.clone(),
            role_map,
            scale_role: None,
            tolerance_level: Some(ToleranceLevel::Normal),
        }],
        components: vec![
            leg("l1", -0.5, -0.3, 0.72),
            leg("l2", 0.5, -0.3, 0.72),
            leg("l3", -0.5, 0.3, 0.72),
            leg("l4", 0.5, 0.3, 0.72),
            ComponentNode {
                id: "board".into(),
                role: "surface".into(),
                parent: None,
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [1.2, 0.8, 0.05],
                    segments: None,
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.745],
                },
                material: None,
                rig_group: None,
            },
        ],
        constraints: vec![SemanticConstraint::Grounded {
            part: "l1".into(),
            max_z_offset: 0.50,
        }],
        ..ConstructionIr::default()
    };

    let (res, _) = plan_and_build(&ir).expect("build with pack tolerance lock");
    assert!(
        res.warnings
            .iter()
            .any(|w| w.contains("[CHECK]") && w.contains("tolerance lock")),
        "expected [CHECK] tolerance lock warning, got: {:?}",
        res.warnings
    );
    assert!(
        res.warnings
            .iter()
            .any(|w| w.contains("[CHECK]") && w.contains("overallBounds")),
        "expected [CHECK] wide default overallBounds warning, got: {:?}",
        res.warnings
    );
    let grounded_l1 = res
        .constraint_results
        .iter()
        .find(|r| r.id.contains("grounded:l1"))
        .expect("grounded:l1 result");
    assert!(
        (grounded_l1.target_max - 0.015).abs() <= 1e-6,
        "pack strict bound must be enforced, got {}",
        grounded_l1.target_max
    );
}
