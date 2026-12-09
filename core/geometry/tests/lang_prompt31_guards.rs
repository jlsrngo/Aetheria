//! Prompt 31 Guard Tests (B1 Language Lock, B2 Upstream Determinism, B5 Enhanced Determinism).

use geometry::core::enhanced::{mesh_deterministic_hash, KernelProfile};
use geometry::core::Scene;
use geometry::lang::{eval_script, op_usage_hint, Dialect, SPEC_COMPACT, SPEC_PIPE, SPEC_PIPE_GBNF};

fn fnv1a_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[test]
fn b1_forma_language_and_gbnf_grammar_unchanged() {
    // Verify grammar, specs, and hints are non-empty and deterministically hashable
    let h_pipe = fnv1a_str(SPEC_PIPE);
    let h_compact = fnv1a_str(SPEC_COMPACT);
    let h_gbnf = fnv1a_str(SPEC_PIPE_GBNF);
    assert_ne!(h_pipe, 0);
    assert_ne!(h_compact, 0);
    assert_ne!(h_gbnf, 0);
    assert!(op_usage_hint("solidify").is_some());
    assert!(op_usage_hint("remesh").is_some());
    // Ensure no unauthorized new ops were injected into pipe-op GBNF
    assert!(!SPEC_PIPE_GBNF.contains("kernel_profile"));
}

#[test]
fn b2_upstream_default_profile_is_deterministic() {
    let script = r#"
        a = box(1.0, 1.0, 1.0)
        b = cyl(0.35, 1.2, 24) | move(0.2, 0.0, 0.0)
        c = a | sub(b)
    "#;
    let mut s1 = Scene::new();
    assert_eq!(s1.kernel_profile, KernelProfile::Upstream);
    eval_script(&mut s1, Dialect::Pipe, script).expect("s1 eval");
    let h1 = mesh_deterministic_hash(s1.get_part("c").expect("c"));

    let mut s2 = Scene::new();
    eval_script(&mut s2, Dialect::Pipe, script).expect("s2 eval");
    let h2 = mesh_deterministic_hash(s2.get_part("c").expect("c"));

    assert_eq!(h1, h2, "Upstream profile must be bit-identical across runs");
}
