
pub mod evaluate;
pub mod grammar;
pub mod ir;
pub mod measure_doc;
pub mod packs;
pub mod parametric_maps;
pub mod planner;

pub use evaluate::ConstraintEvalResult;
pub use ir::{
    AnchorDef, BooleanOpKind, ComponentNode, ConditioningStage, ConstructionIr, DeformKind,
    GeometryIntent, ImageReferenceHints, LoftSectionSpec, MaterialSpec, ModifierOp, PackRef,
    PrimitiveKind, RoleBinding, SculptBrushKind, SemanticConstraint, SpatialRelation,
    ToleranceLevel,
};
pub use measure_doc::{
    apply_measure_doc_to_ir, compile_measure_doc, CompiledMeasureConstraints, MeasureDoc,
    PairRatioSample, PaletteSwatch, SliceWidthSample,
};
pub use packs::{
    expand_packs, resolve_constraint_pack, ConstraintPackCatalog, ConstraintPackSpec,
    EffectiveConstraint, ExpandedPackPlan,
};
pub use parametric_maps::{
    apply_morph_rules, build_parametric_ir_from_measure, derive_spec_from_measure,
    materialize_parametric_spec, ParametricBuilderMap, ParametricBuilderRegistry,
    ParametricMapCatalog, ParametricMaterialDefaults, ParametricRule,
};
pub use planner::{plan_and_build, plan_and_build_session, ConstructionBuildResult};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn rejects_cycle_in_component_dag() {
        let ir = ConstructionIr {
            object_id: "cyclic".into(),
            description: "invalid cycle".into(),
            components: vec![
                ComponentNode {
                    id: "a".into(),
                    role: "part".into(),
                    parent: Some("b".into()),
                    geometry: GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Box,
                        dims: [1.0, 1.0, 1.0],
                        segments: None,
                    },
                    modifiers: vec![],
                    placement: SpatialRelation::default(),
                    material: None,
                    rig_group: None,
                },
                ComponentNode {
                    id: "b".into(),
                    role: "part".into(),
                    parent: Some("a".into()),
                    geometry: GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Box,
                        dims: [1.0, 1.0, 1.0],
                        segments: None,
                    },
                    modifiers: vec![],
                    placement: SpatialRelation::default(),
                    material: None,
                    rig_group: None,
                },
            ],
            ..ConstructionIr::default()
        };
        let err = plan_and_build(&ir).err().expect("cycle should be rejected");
        assert!(err.contains("cycle"), "unexpected error: {err}");
    }

    #[test]
    fn builds_and_verifies_multi_component_assembly_with_contacts() {
        let mut mats = BTreeMap::new();
        mats.insert(
            "steel".into(),
            MaterialSpec {
                color: [0.65, 0.68, 0.72],
                metallic: 0.85,
                roughness: 0.25,
                alpha: 1.0,
                double_sided: false,
            },
        );
        let ir = ConstructionIr {
            object_id: "pedestal_assembly".into(),
            description: "Base plate with centered shaft and top cap".into(),
            materials: mats,
            components: vec![
                ComponentNode {
                    id: "base_plate".into(),
                    role: "base".into(),
                    parent: None,
                    geometry: GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Box,
                        dims: [0.8, 0.8, 0.12],
                        segments: None,
                    },
                    modifiers: vec![ModifierOp::Bevel {
                        edges: "all".into(),
                        width: 0.012,
                        segments: Some(2),
                    }],
                    placement: SpatialRelation::Absolute {
                        position: [0.0, 0.0, 0.06],
                    },
                    material: Some("steel".into()),
                    rig_group: None,
                },
                ComponentNode {
                    id: "shaft".into(),
                    role: "column".into(),
                    parent: Some("base_plate".into()),
                    geometry: GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Cylinder,
                        dims: [0.22, 0.22, 0.50],
                        segments: Some(24),
                    },
                    modifiers: vec![],
                    placement: SpatialRelation::OnTopOf {
                        target: "base_plate".into(),
                        gap: 0.0,
                        xy_offset: [0.0, 0.0],
                    },
                    material: Some("steel".into()),
                    rig_group: None,
                },
            ],
            constraints: vec![
                SemanticConstraint::Grounded {
                    part: "base_plate".into(),
                    max_z_offset: 0.01,
                },
                SemanticConstraint::Contact {
                    a: "base_plate".into(),
                    b: "shaft".into(),
                    max_gap: 0.005,
                },
            ],
            ..ConstructionIr::default()
        };

        let (res, session) = plan_and_build(&ir).expect("assembly build");
        assert!(res.overall_passed, "build failed: {res:#?}");
        assert_eq!(res.build_order, vec!["base_plate", "shaft"]);
        let glb = session.export_scene_glb_bytes().expect("glb export");
        assert_eq!(&glb[0..4], b"glTF");
    }
}
