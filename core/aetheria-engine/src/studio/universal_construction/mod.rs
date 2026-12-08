//! Universal Geometry Construction Engine powered by Forma (`universal_construction`).
//!
//! Target architecture pipeline:
//!   Object Understanding -> Construction IR (`ir.rs`)
//!   -> Construction Grammar (`grammar.rs`) -> Construction Planner (`planner.rs`)
//!   -> Forma Geometry Kernel (`KernelProfile::Enhanced`)
//!   -> Quality Evaluation (`GeometryQualityReport`) -> GLB / Rendering / Rigging.

pub mod character_spec;
pub mod grammar;
pub mod ir;
pub mod planner;

use axum::{http::StatusCode, response::IntoResponse, Json};
use base64::prelude::*;
use serde::{Deserialize, Serialize};

pub use character_spec::{
    compile_character_spec, interpret_prompt_to_character_spec, validate_character_spec,
    AdaptiveRigSpec, AnatomySpec, AppearanceSpec, AttachmentShape, CharacterIdentitySpec,
    CharacterPaletteSpec, CharacterSpecIr, CompiledCharacterSpec, EquipmentAttachmentSpec,
    GarmentProfileSpec, HairVolumeSpec, HeadAnatomySpec, LimbAnatomySpec, SpeciesTopology,
    TorsoAnatomySpec, VisualStyleSpec, CHARACTER_SPEC_VERSION,
};

pub use ir::{
    BooleanOpKind, ComponentNode, ConstructionIr, DeformKind, GeometryIntent, ImageReferenceHints,
    LoftSectionSpec, MaterialSpec, ModifierOp, PrimitiveKind, SemanticConstraint, SpatialRelation,
};
pub use planner::{plan_and_build, plan_and_build_session, ConstraintEvalResult, ConstructionBuildResult};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalBuildHttpRequest {
    pub ir: ConstructionIr,
    #[serde(default)]
    pub export_glb: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalBuildHttpResponse {
    pub build: ConstructionBuildResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glb_base64: Option<String>,
    pub glb_bytes: usize,
}

/// `POST /api/studio/construction/build` — compiles & evaluates any universal `ConstructionIr`.
pub async fn handle_universal_construction_build(
    Json(req): Json<UniversalBuildHttpRequest>,
) -> impl IntoResponse {
    match plan_and_build(&req.ir) {
        Ok((build, session)) => {
            if req.export_glb {
                match session.export_scene_glb_bytes() {
                    Ok(bytes) => {
                        let glb_bytes = bytes.len();
                        let glb_base64 = Some(BASE64_STANDARD.encode(&bytes));
                        (
                            StatusCode::OK,
                            Json(serde_json::json!(UniversalBuildHttpResponse {
                                build,
                                glb_base64,
                                glb_bytes,
                            })),
                        )
                    }
                    Err(err) => (
                        StatusCode::UNPROCESSABLE_ENTITY,
                        Json(serde_json::json!({ "error": err })),
                    ),
                }
            } else {
                (
                    StatusCode::OK,
                    Json(serde_json::json!(UniversalBuildHttpResponse {
                        build,
                        glb_base64: None,
                        glb_bytes: 0,
                    })),
                )
            }
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": err })),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn rejects_cycle_in_component_dag() {
        let ir = ConstructionIr {
            object_id: "cyclic".into(),
            description: "invalid cycle".into(),
            unit: "m".into(),
            overall_bounds: None,
            reference_hints: None,
            materials: BTreeMap::new(),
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
            constraints: vec![],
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
            unit: "m".into(),
            overall_bounds: None,
            reference_hints: None,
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
        };

        let (res, session) = plan_and_build(&ir).expect("assembly build");
        assert!(res.overall_passed, "build failed: {res:#?}");
        assert_eq!(res.build_order, vec!["base_plate", "shaft"]);
        let glb = session.export_scene_glb_bytes().expect("glb export");
        assert_eq!(&glb[0..4], b"glTF");
    }
}
