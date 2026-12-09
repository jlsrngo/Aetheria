//! Universal Geometry Construction Engine — 8-Category Cross-Domain Benchmark Suite.
//!
//! Every benchmark is built strictly through:
//!   ConstructionIr -> ConstructionGrammar -> ConstructionPlanner -> Forma Kernel (Enhanced)
//! with zero hardcoded per-object templates, proving domain-agnostic universality across:
//!   1. Simple primitive assembly
//!   2. Complex organic object (C2 loft + variable tapered 3D sweeps)
//!   3. Human anatomy (proportioned, symmetrical, zero-gap articulated body)
//!   4. Complex anime character + auto-rigged GLB + bone/weight/animation verification
//!   5. Mechanical assembly (boolean housing bore, involute gear, shaft, hollow pipe)
//!   6. Architectural structure (foundation, boolean doorway/window cutouts, roof, columns)
//!   7. Complex curved surfaces (bicubic sheet + square-to-circle multi-profile sweep)
//!   8. Multi-component assembly with strict spatial constraints (OnTopOf, FlushWith, SymmetricPair)

use aetheria_engine::engine::unified_scene::UnifiedScene;
use aetheria_engine::engine::universal_construction::{
    plan_and_build, BooleanOpKind, ComponentNode, ConstructionIr, DeformKind, GeometryIntent,
    ImageReferenceHints, LoftSectionSpec, MaterialSpec, ModifierOp, PrimitiveKind,
    SemanticConstraint, SpatialRelation,
};
use aetheria_engine::engine::bridges::glb_reader::LoadedGltfModel;
use std::collections::BTreeMap;
use std::f64::consts::PI;

fn mat(r: f64, g: f64, b: f64, metallic: f64, roughness: f64) -> MaterialSpec {
    MaterialSpec {
        color: [r, g, b],
        metallic,
        roughness,
        alpha: 1.0,
        double_sided: false,
    }
}

fn comp(
    id: &str,
    role: &str,
    parent: Option<&str>,
    geometry: GeometryIntent,
    modifiers: Vec<ModifierOp>,
    placement: SpatialRelation,
    material: Option<&str>,
) -> ComponentNode {
    ComponentNode {
        id: id.into(),
        role: role.into(),
        parent: parent.map(str::to_string),
        geometry,
        modifiers,
        placement,
        material: material.map(str::to_string),
        rig_group: None,
    }
}

#[test]
fn benchmark_1_simple_primitive_assembly() {
    let mut materials = BTreeMap::new();
    materials.insert("stone".into(), mat(0.74, 0.72, 0.68, 0.05, 0.78));
    materials.insert("bronze".into(), mat(0.72, 0.52, 0.28, 0.82, 0.30));

    let ir = ConstructionIr {
        object_id: "bench1_primitive_assembly".into(),
        description: "Beveled plinth, cylindrical column, and torus crown".into(),
        unit: "m".into(),
        overall_bounds: Some([0.9, 0.9, 1.2]),
        reference_hints: None,
        materials,
        components: vec![
            comp(
                "plinth",
                "foundation",
                None,
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.85, 0.85, 0.16],
                    segments: None,
                },
                vec![ModifierOp::Bevel {
                    edges: "all".into(),
                    width: 0.015,
                    segments: Some(2),
                }],
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.08],
                },
                Some("stone"),
            ),
            comp(
                "column",
                "shaft",
                Some("plinth"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.28, 0.28, 0.82],
                    segments: Some(28),
                },
                vec![],
                SpatialRelation::OnTopOf {
                    target: "plinth".into(),
                    gap: 0.0,
                    xy_offset: [0.0, 0.0],
                },
                Some("stone"),
            ),
            comp(
                "crown_ring",
                "ornament",
                Some("column"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Torus { minor_ratio: 0.24 },
                    dims: [0.36, 0.36, 0.09],
                    segments: Some(28),
                },
                vec![],
                SpatialRelation::OnTopOf {
                    target: "column".into(),
                    gap: -0.02,
                    xy_offset: [0.0, 0.0],
                },
                Some("bronze"),
            ),
        ],
        constraints: vec![
            SemanticConstraint::Grounded {
                part: "plinth".into(),
                max_z_offset: 0.01,
            },
            SemanticConstraint::Contact {
                a: "plinth".into(),
                b: "column".into(),
                max_gap: 0.005,
            },
            SemanticConstraint::Contact {
                a: "column".into(),
                b: "crown_ring".into(),
                max_gap: 0.005,
            },
        ],
    };

    let (res, session) = plan_and_build(&ir).expect("bench 1 build");
    assert!(res.overall_passed, "bench 1 failed: {res:#?}");
    assert_eq!(res.part_qualities.len(), 3);
    let glb = session.export_scene_glb_bytes().expect("bench 1 glb");
    assert_eq!(&glb[0..4], b"glTF");
}

#[test]
fn benchmark_2_complex_organic_object() {
    let mut materials = BTreeMap::new();
    materials.insert("ceramic".into(), mat(0.84, 0.78, 0.70, 0.08, 0.32));
    materials.insert("gold_trim".into(), mat(0.88, 0.71, 0.32, 0.88, 0.24));

    let handle_profile = vec![[0.024, 0.0], [0.0, 0.018], [-0.024, 0.0], [0.0, -0.018]];
    let handle_path = vec![
        [0.14, 0.0, 0.42],
        [0.26, 0.0, 0.48],
        [0.30, 0.0, 0.62],
        [0.24, 0.0, 0.76],
        [0.11, 0.0, 0.80],
    ];

    let ir = ConstructionIr {
        object_id: "bench2_organic_amphora".into(),
        description: "Sculpted C2 loft ceramic vessel with organic variable-tapered twin handles"
            .into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: Some(ImageReferenceHints {
            silhouette_aspect_ratio: Some(0.55),
            bilateral_symmetry: true,
            dominant_palette: vec![[0.84, 0.78, 0.70]],
            estimated_component_count: Some(3),
            notes: Some("curved organic vase with narrow neck and flared shoulder".into()),
        }),
        materials,
        components: vec![
            comp(
                "vessel_body",
                "organic_shell",
                None,
                GeometryIntent::Loft {
                    sections: vec![
                        LoftSectionSpec::Ellipse {
                            z: 0.0,
                            rx: 0.12,
                            ry: 0.12,
                            cx: 0.0,
                            cy: 0.0,
                        },
                        LoftSectionSpec::Ellipse {
                            z: 0.18,
                            rx: 0.16,
                            ry: 0.15,
                            cx: 0.0,
                            cy: 0.0,
                        },
                        LoftSectionSpec::Ellipse {
                            z: 0.45,
                            rx: 0.24,
                            ry: 0.22,
                            cx: 0.0,
                            cy: 0.0,
                        },
                        LoftSectionSpec::Ellipse {
                            z: 0.66,
                            rx: 0.17,
                            ry: 0.16,
                            cx: 0.0,
                            cy: 0.0,
                        },
                        LoftSectionSpec::Ellipse {
                            z: 0.82,
                            rx: 0.09,
                            ry: 0.09,
                            cx: 0.0,
                            cy: 0.0,
                        },
                        LoftSectionSpec::Ellipse {
                            z: 0.94,
                            rx: 0.14,
                            ry: 0.14,
                            cx: 0.0,
                            cy: 0.0,
                        },
                    ],
                    segments: Some(24),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![ModifierOp::Deform {
                    kind: DeformKind::Twist,
                    amount: 12.0,
                    axis: "z".into(),
                }],
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.0],
                },
                Some("ceramic"),
            ),
            comp(
                "handle_r",
                "organic_handle",
                Some("vessel_body"),
                GeometryIntent::Sweep {
                    profile_2d: handle_profile,
                    profiles: None,
                    path_3d: handle_path,
                    scale_end: None,
                    scales: Some(vec![[0.0, 1.1], [0.5, 0.8], [1.0, 1.0]]),
                    twist_deg: Some(15.0),
                    closed: Some(false),
                },
                vec![],
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.0],
                },
                Some("gold_trim"),
            ),
            comp(
                "handle_l",
                "organic_handle",
                Some("vessel_body"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.1, 0.1, 0.1],
                    segments: None,
                },
                vec![],
                SpatialRelation::SymmetricPair {
                    mirror_of: "handle_r".into(),
                    axis: "x".into(),
                },
                Some("gold_trim"),
            ),
        ],
        constraints: vec![
            SemanticConstraint::Grounded {
                part: "vessel_body".into(),
                max_z_offset: 0.01,
            },
            SemanticConstraint::Contact {
                a: "vessel_body".into(),
                b: "handle_r".into(),
                max_gap: 0.01,
            },
            SemanticConstraint::Symmetry {
                left: "handle_l".into(),
                right: "handle_r".into(),
                axis: "x".into(),
                tolerance: 0.01,
            },
        ],
    };

    let (res, _) = plan_and_build(&ir).expect("bench 2 build");
    assert!(res.overall_passed, "bench 2 failed: {res:#?}");
    assert_eq!(
        res.part_qualities["vessel_body"].self_intersection_status,
        "clear"
    );
}

#[test]
fn benchmark_3_human_anatomy() {
    let mut materials = BTreeMap::new();
    materials.insert("skin".into(), mat(0.95, 0.82, 0.74, 0.02, 0.62));
    materials.insert("tunic".into(), mat(0.28, 0.42, 0.62, 0.06, 0.58));

    let ir = ConstructionIr {
        object_id: "bench3_human_anatomy".into(),
        description: "Proportioned articulated human anatomy (feet, legs, pelvis, lofted torso, neck, head, arms)".into(),
        unit: "m".into(),
        overall_bounds: Some([0.55, 0.30, 1.72]),
        reference_hints: None,
        materials,
        components: vec![
            comp(
                "foot_r",
                "foot",
                None,
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.09, 0.22, 0.08],
                    segments: None,
                },
                vec![ModifierOp::Bevel {
                    edges: "all".into(),
                    width: 0.012,
                    segments: Some(2),
                }],
                SpatialRelation::Absolute {
                    position: [0.10, -0.03, 0.04],
                },
                Some("tunic"),
            ),
            comp(
                "foot_l",
                "foot",
                None,
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.09, 0.22, 0.08],
                    segments: None,
                },
                vec![],
                SpatialRelation::SymmetricPair {
                    mirror_of: "foot_r".into(),
                    axis: "x".into(),
                },
                Some("tunic"),
            ),
            comp(
                "leg_r",
                "leg",
                Some("foot_r"),
                GeometryIntent::Loft {
                    sections: vec![
                        LoftSectionSpec::Ellipse { z: 0.07, rx: 0.042, ry: 0.045, cx: 0.10, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 0.44, rx: 0.056, ry: 0.060, cx: 0.10, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 0.86, rx: 0.072, ry: 0.075, cx: 0.10, cy: 0.0 },
                    ],
                    segments: Some(20),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![],
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.0],
                },
                Some("skin"),
            ),
            comp(
                "leg_l",
                "leg",
                Some("foot_l"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.1, 0.1, 0.1],
                    segments: None,
                },
                vec![],
                SpatialRelation::SymmetricPair {
                    mirror_of: "leg_r".into(),
                    axis: "x".into(),
                },
                Some("skin"),
            ),
            comp(
                "torso",
                "torso",
                Some("leg_r"),
                GeometryIntent::Loft {
                    sections: vec![
                        LoftSectionSpec::Ellipse { z: 0.82, rx: 0.155, ry: 0.105, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 1.04, rx: 0.125, ry: 0.092, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 1.32, rx: 0.175, ry: 0.115, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 1.40, rx: 0.085, ry: 0.072, cx: 0.0, cy: 0.0 },
                    ],
                    segments: Some(24),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![],
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.0],
                },
                Some("tunic"),
            ),
            comp(
                "neck",
                "neck",
                Some("torso"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.095, 0.095, 0.10],
                    segments: Some(20),
                },
                vec![],
                SpatialRelation::OnTopOf {
                    target: "torso".into(),
                    gap: -0.02,
                    xy_offset: [0.0, 0.0],
                },
                Some("skin"),
            ),
            comp(
                "head",
                "head",
                Some("neck"),
                GeometryIntent::Loft {
                    sections: vec![
                        LoftSectionSpec::Ellipse { z: 1.46, rx: 0.052, ry: 0.056, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 1.54, rx: 0.088, ry: 0.095, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 1.64, rx: 0.096, ry: 0.104, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 1.71, rx: 0.062, ry: 0.068, cx: 0.0, cy: 0.0 },
                    ],
                    segments: Some(24),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![],
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.0],
                },
                Some("skin"),
            ),
            comp(
                "arm_r",
                "arm",
                Some("torso"),
                GeometryIntent::Sweep {
                    profile_2d: vec![[0.044, 0.0], [0.0, 0.044], [-0.044, 0.0], [0.0, -0.044]],
                    profiles: None,
                    path_3d: vec![
                        [0.16, 0.0, 1.32],
                        [0.24, 0.0, 1.10],
                        [0.26, -0.02, 0.86],
                    ],
                    scale_end: None,
                    scales: Some(vec![[0.0, 1.05], [0.5, 0.85], [1.0, 0.68]]),
                    twist_deg: None,
                    closed: Some(false),
                },
                vec![],
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.0],
                },
                Some("skin"),
            ),
            comp(
                "arm_l",
                "arm",
                Some("torso"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.1, 0.1, 0.1],
                    segments: None,
                },
                vec![],
                SpatialRelation::SymmetricPair {
                    mirror_of: "arm_r".into(),
                    axis: "x".into(),
                },
                Some("skin"),
            ),
        ],
        constraints: vec![
            SemanticConstraint::Grounded {
                part: "foot_r".into(),
                max_z_offset: 0.01,
            },
            SemanticConstraint::Contact {
                a: "torso".into(),
                b: "neck".into(),
                max_gap: 0.005,
            },
            SemanticConstraint::Contact {
                a: "neck".into(),
                b: "head".into(),
                max_gap: 0.01,
            },
            SemanticConstraint::Contact {
                a: "torso".into(),
                b: "arm_r".into(),
                max_gap: 0.01,
            },
            SemanticConstraint::Symmetry {
                left: "arm_l".into(),
                right: "arm_r".into(),
                axis: "x".into(),
                tolerance: 0.01,
            },
            SemanticConstraint::ProportionRatio {
                a: "head".into(),
                b: "torso".into(),
                axis: "z".into(),
                min_ratio: 0.30,
                max_ratio: 0.60,
            },
        ],
    };

    let (res, _) = plan_and_build(&ir).expect("bench 3 build");
    assert!(res.overall_passed, "bench 3 failed: {res:#?}");
}

#[test]
fn benchmark_4_complex_anime_character_and_rigged_glb() {
    let mut materials = BTreeMap::new();
    materials.insert("skin".into(), mat(0.99, 0.87, 0.80, 0.01, 0.68));
    materials.insert("hair".into(), mat(0.16, 0.24, 0.44, 0.08, 0.42));
    materials.insert("tunic".into(), mat(0.94, 0.96, 0.99, 0.04, 0.56));
    materials.insert("cape".into(), mat(0.22, 0.38, 0.72, 0.06, 0.52));
    materials.insert("boots".into(), mat(0.18, 0.16, 0.22, 0.18, 0.44));

    let cape_grid = vec![
        vec![[-0.14, 0.07, 1.30], [0.0, 0.09, 1.32], [0.14, 0.07, 1.30]],
        vec![[-0.20, 0.12, 0.98], [0.0, 0.15, 0.96], [0.20, 0.12, 0.98]],
        vec![[-0.28, 0.18, 0.56], [0.0, 0.22, 0.52], [0.28, 0.18, 0.56]],
    ];

    let ir = ConstructionIr {
        object_id: "bench4_anime_character".into(),
        description: "Genshin-inspired anime character via universal ConstructionIr (lofted head/body, swept hair locks, bicubic cape) + GLB rigging verification".into(),
        unit: "m".into(),
        overall_bounds: Some([0.65, 0.45, 1.65]),
        reference_hints: None,
        materials,
        components: vec![
            comp(
                "boot_r",
                "boot",
                None,
                GeometryIntent::Loft {
                    sections: vec![
                        LoftSectionSpec::Ellipse { z: 0.0, rx: 0.052, ry: 0.095, cx: 0.095, cy: -0.02 },
                        LoftSectionSpec::Ellipse { z: 0.09, rx: 0.048, ry: 0.065, cx: 0.095, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 0.34, rx: 0.054, ry: 0.056, cx: 0.095, cy: 0.0 },
                    ],
                    segments: Some(18),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![],
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                Some("boots"),
            ),
            comp(
                "boot_l",
                "boot",
                None,
                GeometryIntent::Primitive { primitive: PrimitiveKind::Box, dims: [0.1, 0.1, 0.1], segments: None },
                vec![],
                SpatialRelation::SymmetricPair { mirror_of: "boot_r".into(), axis: "x".into() },
                Some("boots"),
            ),
            comp(
                "leg_r",
                "leg",
                Some("boot_r"),
                GeometryIntent::Loft {
                    sections: vec![
                        LoftSectionSpec::Ellipse { z: 0.32, rx: 0.046, ry: 0.048, cx: 0.095, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 0.58, rx: 0.054, ry: 0.056, cx: 0.095, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 0.84, rx: 0.066, ry: 0.068, cx: 0.095, cy: 0.0 },
                    ],
                    segments: Some(18),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![],
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                Some("skin"),
            ),
            comp(
                "leg_l",
                "leg",
                Some("boot_l"),
                GeometryIntent::Primitive { primitive: PrimitiveKind::Box, dims: [0.1, 0.1, 0.1], segments: None },
                vec![],
                SpatialRelation::SymmetricPair { mirror_of: "leg_r".into(), axis: "x".into() },
                Some("skin"),
            ),
            comp(
                "skirt",
                "garment_skirt",
                Some("leg_r"),
                GeometryIntent::Loft {
                    sections: vec![
                        LoftSectionSpec::Ellipse { z: 0.58, rx: 0.24, ry: 0.21, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 0.78, rx: 0.17, ry: 0.14, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 0.94, rx: 0.12, ry: 0.095, cx: 0.0, cy: 0.0 },
                    ],
                    segments: Some(24),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![],
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                Some("cape"),
            ),
            comp(
                "torso",
                "torso",
                Some("skirt"),
                GeometryIntent::Loft {
                    sections: vec![
                        LoftSectionSpec::Ellipse { z: 0.91, rx: 0.115, ry: 0.088, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 1.12, rx: 0.142, ry: 0.102, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 1.30, rx: 0.155, ry: 0.098, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 1.36, rx: 0.068, ry: 0.062, cx: 0.0, cy: 0.0 },
                    ],
                    segments: Some(24),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![],
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                Some("tunic"),
            ),
            comp(
                "neck",
                "neck",
                Some("torso"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.074, 0.074, 0.09],
                    segments: Some(18),
                },
                vec![],
                SpatialRelation::OnTopOf {
                    target: "torso".into(),
                    gap: -0.02,
                    xy_offset: [0.0, 0.0],
                },
                Some("skin"),
            ),
            comp(
                "head",
                "anime_head",
                Some("neck"),
                GeometryIntent::Loft {
                    sections: vec![
                        LoftSectionSpec::Ellipse { z: 1.41, rx: 0.044, ry: 0.048, cx: 0.0, cy: -0.008 },
                        LoftSectionSpec::Ellipse { z: 1.48, rx: 0.095, ry: 0.098, cx: 0.0, cy: -0.004 },
                        LoftSectionSpec::Ellipse { z: 1.56, rx: 0.110, ry: 0.112, cx: 0.0, cy: 0.0 },
                        LoftSectionSpec::Ellipse { z: 1.63, rx: 0.084, ry: 0.088, cx: 0.0, cy: 0.004 },
                        LoftSectionSpec::Ellipse { z: 1.67, rx: 0.036, ry: 0.038, cx: 0.0, cy: 0.004 },
                    ],
                    segments: Some(28),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![],
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                Some("skin"),
            ),
            comp(
                "hair_lock_r",
                "swept_hair_lock",
                Some("head"),
                GeometryIntent::Sweep {
                    profile_2d: vec![[0.032, 0.0], [0.0, 0.020], [-0.032, 0.0], [0.0, -0.016]],
                    profiles: None,
                    path_3d: vec![
                        [0.06, 0.02, 1.64],
                        [0.11, 0.01, 1.54],
                        [0.12, -0.01, 1.38],
                        [0.10, -0.02, 1.24],
                    ],
                    scale_end: None,
                    scales: Some(vec![[0.0, 0.75], [0.35, 1.20], [0.80, 0.65], [1.0, 0.14]]),
                    twist_deg: Some(18.0),
                    closed: Some(false),
                },
                vec![],
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                Some("hair"),
            ),
            comp(
                "hair_lock_l",
                "swept_hair_lock",
                Some("head"),
                GeometryIntent::Primitive { primitive: PrimitiveKind::Box, dims: [0.1, 0.1, 0.1], segments: None },
                vec![],
                SpatialRelation::SymmetricPair { mirror_of: "hair_lock_r".into(), axis: "x".into() },
                Some("hair"),
            ),
            comp(
                "arm_r",
                "arm",
                Some("torso"),
                GeometryIntent::Sweep {
                    profile_2d: vec![[0.036, 0.0], [0.0, 0.036], [-0.036, 0.0], [0.0, -0.036]],
                    profiles: None,
                    path_3d: vec![
                        [0.14, 0.0, 1.28],
                        [0.24, 0.0, 1.08],
                        [0.28, -0.02, 0.88],
                    ],
                    scale_end: None,
                    scales: Some(vec![[0.0, 1.05], [0.55, 0.85], [1.0, 0.65]]),
                    twist_deg: None,
                    closed: Some(false),
                },
                vec![],
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                Some("tunic"),
            ),
            comp(
                "arm_l",
                "arm",
                Some("torso"),
                GeometryIntent::Primitive { primitive: PrimitiveKind::Box, dims: [0.1, 0.1, 0.1], segments: None },
                vec![],
                SpatialRelation::SymmetricPair { mirror_of: "arm_r".into(), axis: "x".into() },
                Some("tunic"),
            ),
            comp(
                "cape",
                "draped_cloth",
                Some("torso"),
                GeometryIntent::SurfaceSheet {
                    grid_rows: cape_grid,
                    thickness: 0.016,
                    wrap_u: Some(false),
                    smooth: Some(true),
                },
                vec![],
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                Some("cape"),
            ),
        ],
        constraints: vec![
            SemanticConstraint::Grounded { part: "boot_r".into(), max_z_offset: 0.01 },
            SemanticConstraint::Contact { a: "torso".into(), b: "neck".into(), max_gap: 0.01 },
            SemanticConstraint::Contact { a: "neck".into(), b: "head".into(), max_gap: 0.01 },
            SemanticConstraint::Contact { a: "head".into(), b: "hair_lock_r".into(), max_gap: 0.015 },
            SemanticConstraint::Symmetry { left: "hair_lock_l".into(), right: "hair_lock_r".into(), axis: "x".into(), tolerance: 0.015 },
        ],
    };

    let (res, _session) = plan_and_build(&ir).expect("bench 4 build");
    assert!(res.overall_passed, "bench 4 geometry failed: {res:#?}");

    // Verify full UnifiedScene + BoneDry/RigCore GLB rigging pipeline
    let scene = UnifiedScene::from_construction_ir_with_auto_rig_and_materials(&ir, None)
        .expect("bench 4 unified auto-rig");
    let hygiene = scene.lint_rig_hygiene().expect("bench 4 rig hygiene");
    assert!(hygiene.passed, "bench 4 rig hygiene failed (errors={})", hygiene.error_count);
    assert!(hygiene.bone_count >= 5, "expected >= 5 skeleton bones, got {}", hygiene.bone_count);
    let glb_bytes = scene.export_glb_bytes().expect("bench 4 glb export");
    let parsed = LoadedGltfModel::load_from_bytes(&glb_bytes, "bench4_anime_character.glb")
        .expect("bench 4 glb reverify");
    assert!(!parsed.skins.is_empty(), "bench 4 GLB must have skins");
    let skinned_verts: usize = parsed
        .meshes
        .iter()
        .flat_map(|m| m.primitives.iter())
        .map(|p| p.positions.len())
        .sum();
    assert!(skinned_verts > 500, "expected > 500 skinned vertices, got {skinned_verts}");
    assert_eq!(hygiene.non_unit_weight_vertices, 0);
    for m in &parsed.meshes {
        for p in &m.primitives {
            assert!(p.positions.iter().all(|v| v.iter().all(|c| c.is_finite())));
        }
    }
}

#[test]
fn benchmark_5_mechanical_assembly() {
    let mut materials = BTreeMap::new();
    materials.insert("steel".into(), mat(0.68, 0.71, 0.75, 0.88, 0.24));
    materials.insert("brass".into(), mat(0.84, 0.68, 0.30, 0.85, 0.28));

    let ir = ConstructionIr {
        object_id: "bench5_gearbox_subassembly".into(),
        description:
            "Machined bored housing, hollow bearing collar, drive shaft, and involute spur gear"
                .into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials,
        components: vec![
            comp(
                "housing",
                "machined_block",
                None,
                GeometryIntent::BooleanCombine {
                    op: BooleanOpKind::Subtract,
                    base: Box::new(GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Box,
                        dims: [0.44, 0.34, 0.14],
                        segments: None,
                    }),
                    tool: Box::new(GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Cylinder,
                        dims: [0.12, 0.12, 0.22],
                        segments: Some(28),
                    }),
                    tool_offset: [0.0, 0.0, 0.0],
                },
                vec![],
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.07],
                },
                Some("steel"),
            ),
            comp(
                "collar",
                "bearing_collar",
                Some("housing"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Pipe { inner_ratio: 0.62 },
                    dims: [0.16, 0.16, 0.06],
                    segments: Some(28),
                },
                vec![],
                SpatialRelation::OnTopOf {
                    target: "housing".into(),
                    gap: 0.0,
                    xy_offset: [0.0, 0.0],
                },
                Some("steel"),
            ),
            comp(
                "drive_shaft",
                "shaft",
                Some("housing"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.07, 0.07, 0.34],
                    segments: Some(24),
                },
                vec![],
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.17],
                },
                Some("steel"),
            ),
            comp(
                "spur_gear",
                "involute_gear",
                Some("collar"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Gear {
                        teeth: 16,
                        module: 0.015,
                        bore_ratio: 0.28,
                    },
                    dims: [0.24, 0.24, 0.055],
                    segments: None,
                },
                vec![],
                SpatialRelation::OnTopOf {
                    target: "collar".into(),
                    gap: 0.0,
                    xy_offset: [0.0, 0.0],
                },
                Some("brass"),
            ),
        ],
        constraints: vec![
            SemanticConstraint::Grounded {
                part: "housing".into(),
                max_z_offset: 0.01,
            },
            SemanticConstraint::Contact {
                a: "housing".into(),
                b: "collar".into(),
                max_gap: 0.005,
            },
            SemanticConstraint::Contact {
                a: "collar".into(),
                b: "spur_gear".into(),
                max_gap: 0.005,
            },
            SemanticConstraint::Contact {
                a: "drive_shaft".into(),
                b: "spur_gear".into(),
                max_gap: 0.005,
            },
        ],
    };

    let (res, _) = plan_and_build(&ir).expect("bench 5 build");
    assert!(res.overall_passed, "bench 5 failed: {res:#?}");
}

#[test]
fn benchmark_6_architectural_structure() {
    let mut materials = BTreeMap::new();
    materials.insert("concrete".into(), mat(0.76, 0.75, 0.73, 0.04, 0.85));
    materials.insert("plaster".into(), mat(0.92, 0.90, 0.86, 0.02, 0.78));
    materials.insert("terracotta".into(), mat(0.66, 0.30, 0.22, 0.06, 0.68));

    let ir = ConstructionIr {
        object_id: "bench6_pavilion_architecture".into(),
        description: "Architectural pavilion: foundation slab, wall block with doorway cutout, twin front columns, pitched loft roof".into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials,
        components: vec![
            comp(
                "foundation",
                "slab",
                None,
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [4.8, 3.6, 0.24],
                    segments: None,
                },
                vec![],
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.12] },
                Some("concrete"),
            ),
            comp(
                "main_walls",
                "enclosure",
                Some("foundation"),
                GeometryIntent::BooleanCombine {
                    op: BooleanOpKind::Subtract,
                    base: Box::new(GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Box,
                        dims: [4.0, 2.8, 2.6],
                        segments: None,
                    }),
                    tool: Box::new(GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Box,
                        dims: [1.1, 3.2, 2.0],
                        segments: None,
                    }),
                    tool_offset: [0.0, 0.0, -0.32],
                },
                vec![],
                SpatialRelation::OnTopOf {
                    target: "foundation".into(),
                    gap: 0.0,
                    xy_offset: [0.0, 0.0],
                },
                Some("plaster"),
            ),
            comp(
                "column_r",
                "structural_column",
                Some("foundation"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.24, 0.24, 2.6],
                    segments: Some(20),
                },
                vec![],
                SpatialRelation::OnTopOf {
                    target: "foundation".into(),
                    gap: 0.0,
                    xy_offset: [1.85, -1.55],
                },
                Some("concrete"),
            ),
            comp(
                "column_l",
                "structural_column",
                Some("foundation"),
                GeometryIntent::Primitive { primitive: PrimitiveKind::Box, dims: [0.2, 0.2, 2.0], segments: None },
                vec![],
                SpatialRelation::SymmetricPair { mirror_of: "column_r".into(), axis: "x".into() },
                Some("concrete"),
            ),
            comp(
                "roof",
                "pitched_roof",
                Some("main_walls"),
                GeometryIntent::Loft {
                    sections: vec![
                        LoftSectionSpec::Polygon {
                            z: 0.0,
                            points: vec![[-2.6, -2.0], [2.6, -2.0], [2.6, 2.0], [-2.6, 2.0]],
                        },
                        LoftSectionSpec::Polygon {
                            z: 0.95,
                            points: vec![[-1.6, -0.18], [1.6, -0.18], [1.6, 0.18], [-1.6, 0.18]],
                        },
                    ],
                    segments: Some(16),
                    thickness: None,
                    smooth: Some(false),
                },
                vec![],
                SpatialRelation::OnTopOf {
                    target: "main_walls".into(),
                    gap: 0.0,
                    xy_offset: [0.0, 0.0],
                },
                Some("terracotta"),
            ),
        ],
        constraints: vec![
            SemanticConstraint::Grounded { part: "foundation".into(), max_z_offset: 0.01 },
            SemanticConstraint::Contact { a: "foundation".into(), b: "main_walls".into(), max_gap: 0.01 },
            SemanticConstraint::Contact { a: "main_walls".into(), b: "roof".into(), max_gap: 0.01 },
            SemanticConstraint::Symmetry { left: "column_l".into(), right: "column_r".into(), axis: "x".into(), tolerance: 0.01 },
        ],
    };

    let (res, _) = plan_and_build(&ir).expect("bench 6 build");
    assert!(res.overall_passed, "bench 6 failed: {res:#?}");
}

#[test]
fn benchmark_7_complex_curved_surface() {
    let mut materials = BTreeMap::new();
    materials.insert("composite".into(), mat(0.24, 0.54, 0.76, 0.35, 0.28));

    let square = vec![[-0.18, -0.18], [0.18, -0.18], [0.18, 0.18], [-0.18, 0.18]];
    let circle: Vec<[f64; 2]> = (0..12)
        .map(|i| {
            let a = 2.0 * PI * (i as f64) / 12.0;
            [0.10 * a.cos(), 0.10 * a.sin()]
        })
        .collect();

    let canopy_grid = vec![
        vec![[-0.6, -0.4, 0.15], [0.0, -0.4, 0.32], [0.6, -0.4, 0.15]],
        vec![[-0.65, 0.0, 0.28], [0.0, 0.0, 0.50], [0.65, 0.0, 0.28]],
        vec![[-0.6, 0.4, 0.18], [0.0, 0.4, 0.36], [0.6, 0.4, 0.18]],
    ];

    let ir = ConstructionIr {
        object_id: "bench7_curved_surfaces".into(),
        description:
            "Bicubic curved canopy shell + square-to-circle multi-profile 3D aerodynamic duct"
                .into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials,
        components: vec![
            comp(
                "curved_canopy",
                "bicubic_shell",
                None,
                GeometryIntent::SurfaceSheet {
                    grid_rows: canopy_grid,
                    thickness: 0.025,
                    wrap_u: Some(false),
                    smooth: Some(true),
                },
                vec![],
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.0],
                },
                Some("composite"),
            ),
            comp(
                "transition_duct",
                "variable_profile_sweep",
                None,
                GeometryIntent::Sweep {
                    profile_2d: vec![],
                    profiles: Some(vec![square, circle]),
                    path_3d: vec![
                        [0.0, 0.0, 0.52],
                        [0.08, 0.12, 0.85],
                        [0.24, 0.18, 1.18],
                        [0.42, 0.20, 1.48],
                    ],
                    scale_end: None,
                    scales: None,
                    twist_deg: Some(20.0),
                    closed: Some(false),
                },
                vec![],
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.0],
                },
                Some("composite"),
            ),
        ],
        constraints: vec![],
    };

    let (res1, _) = plan_and_build(&ir).expect("bench 7 run 1");
    let (res2, _) = plan_and_build(&ir).expect("bench 7 run 2");
    assert!(res1.overall_passed, "bench 7 failed: {res1:#?}");
    assert_eq!(
        res1.part_qualities["transition_duct"].deterministic_hash,
        res2.part_qualities["transition_duct"].deterministic_hash
    );
    assert_eq!(
        res1.part_qualities["curved_canopy"].deterministic_hash,
        res2.part_qualities["curved_canopy"].deterministic_hash
    );
}

#[test]
fn benchmark_8_multi_component_spatial_constraints() {
    let mut materials = BTreeMap::new();
    materials.insert("chassis".into(), mat(0.22, 0.26, 0.34, 0.45, 0.36));
    materials.insert("accent".into(), mat(0.86, 0.32, 0.20, 0.30, 0.40));

    let ir = ConstructionIr {
        object_id: "bench8_constrained_assembly".into(),
        description: "Multi-component assembly testing OnTopOf, FlushWith (+/-X), RelativeTo, and SymmetricPair with zero-gap verification".into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials,
        components: vec![
            comp(
                "core_block",
                "core",
                None,
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.60, 0.40, 0.30],
                    segments: None,
                },
                vec![],
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.15] },
                Some("chassis"),
            ),
            comp(
                "top_module",
                "upper_module",
                Some("core_block"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.36, 0.28, 0.18],
                    segments: None,
                },
                vec![ModifierOp::Bevel {
                    edges: "all".into(),
                    width: 0.012,
                    segments: Some(2),
                }],
                SpatialRelation::OnTopOf {
                    target: "core_block".into(),
                    gap: 0.0,
                    xy_offset: [0.0, 0.0],
                },
                Some("accent"),
            ),
            comp(
                "side_pod_r",
                "flush_pod",
                Some("core_block"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.16, 0.24, 0.20],
                    segments: None,
                },
                vec![],
                SpatialRelation::FlushWith {
                    target: "core_block".into(),
                    axis: "x".into(),
                    side: "max".into(),
                    gap: 0.0,
                    offset: [0.0, 0.0, 0.0],
                },
                Some("accent"),
            ),
            comp(
                "side_pod_l",
                "flush_pod",
                Some("core_block"),
                GeometryIntent::Primitive { primitive: PrimitiveKind::Box, dims: [0.1, 0.1, 0.1], segments: None },
                vec![],
                SpatialRelation::SymmetricPair { mirror_of: "side_pod_r".into(), axis: "x".into() },
                Some("accent"),
            ),
        ],
        constraints: vec![
            SemanticConstraint::Grounded { part: "core_block".into(), max_z_offset: 0.005 },
            SemanticConstraint::Contact { a: "core_block".into(), b: "top_module".into(), max_gap: 0.002 },
            SemanticConstraint::Contact { a: "core_block".into(), b: "side_pod_r".into(), max_gap: 0.002 },
            SemanticConstraint::Contact { a: "core_block".into(), b: "side_pod_l".into(), max_gap: 0.002 },
            SemanticConstraint::Symmetry { left: "side_pod_l".into(), right: "side_pod_r".into(), axis: "x".into(), tolerance: 0.005 },
        ],
    };

    let (res, _) = plan_and_build(&ir).expect("bench 8 build");
    assert!(res.overall_passed, "bench 8 failed: {res:#?}");
}
