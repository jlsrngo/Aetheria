//! motion-lang: Formal Motion Grammar (GBNF), Universal Motion JSON Parser,
//! Semantic DAG Validator, and Evaluator (exact architectural mirror of `forma-lang`).
//!
//! Pipeline:
//! `UniversalMotionDoc (JSON)` -> `validate_universal_motion_doc` -> `parse_universal_doc_to_ir`
//! -> `MotionIrProgram` -> `eval_universal_motion_doc` -> `crate::SimulationWorld`.

pub use crate::core::contract::{
    migrate_universal_motion_json, validate_universal_motion_doc,
    validate_universal_motion_doc_with_registry, UniversalMotionDoc,
};
pub use crate::core::motion_ir::{
    parse_universal_doc_to_ir, topo_sort_entities, MotionEntityIr, MotionIrProgram, MotionOpIr,
    MotionOpKind, SolverConfigIr, MOTION_GRAMMAR_SPEC,
};
pub use crate::core::world::{SimulationWorld, WorldSnapshot};

/// Formal GBNF grammar for Aetheria Motion operations (`grammar/aetheria_motion.gbnf`),
/// mirroring `forma_lang::SPEC_PIPE_GBNF`.
pub const SPEC_MOTION_GBNF: &str = include_str!("../../../../grammar/aetheria_motion.gbnf");

/// Evaluates a `UniversalMotionDoc` JSON document through the full Grammar -> Parser -> Motion IR
/// -> Semantic DAG Validation -> `SimulationWorld` pipeline.
pub fn eval_universal_motion_doc(doc: &UniversalMotionDoc) -> Result<SimulationWorld, String> {
    let ir = parse_universal_doc_to_ir(doc)?;
    Ok(SimulationWorld::from_ir_program(ir))
}

/// Evaluates raw Universal Motion JSON text (with automatic v0->v1 migration) into a `SimulationWorld`.
pub fn eval_motion_json(raw_json: &str) -> Result<SimulationWorld, String> {
    let raw_val: serde_json::Value =
        serde_json::from_str(raw_json).map_err(|e| format!("motion-lang JSON parse error: {e}"))?;
    let doc = migrate_universal_motion_json(raw_val)?;
    eval_universal_motion_doc(&doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_gbnf_contains_k_mot13_compositional_ops() {
        for op in [
            "\"action\"",
            "\"nla_strip\"",
            "\"nla_transition\"",
            "\"fcurve\"",
            "\"fmod\"",
            "\"stagger\"",
            "\"marker\"",
            "\"driver\"",
            "\"retime_range\"",
            "\"simplify\"",
            "\"camera_cut\"",
        ] {
            assert!(SPEC_MOTION_GBNF.contains(op), "grammar/aetheria_motion.gbnf missing op {op}");
        }
        assert!(MOTION_GRAMMAR_SPEC.contains("nla_strip"));
    }

    #[test]
    fn grammar_gbnf_contains_all_16_canonical_ops() {
        for op in [
            "\"move\"",
            "\"rotate\"",
            "\"scale\"",
            "\"follow_path\"",
            "\"look_at\"",
            "\"align\"",
            "\"orbit\"",
            "\"bounce\"",
            "\"spring\"",
            "\"oscillate\"",
            "\"deform\"",
            "\"attach\"",
            "\"detach\"",
            "\"blend\"",
            "\"retime\"",
            "\"constrain\"",
        ] {
            assert!(
                SPEC_MOTION_GBNF.contains(op),
                "grammar/aetheria_motion.gbnf missing canonical op {op}"
            );
        }
    }

    #[test]
    fn eval_motion_json_compiles_example_into_simulation_world() {
        let raw = include_str!("../../examples/complex_multidomain.json");
        let mut world = eval_motion_json(raw).expect("eval_motion_json ok");
        let frames = world.bake(1.0);
        assert!(frames >= 60);
        assert!(world.sample_cached(0.5).is_some());
    }
}
