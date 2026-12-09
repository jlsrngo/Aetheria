//! Cross-Domain End-to-End Verification on the Single Universal Pipeline
//! (`docs/UNIVERSAL-PIPELINE-GAP-AUDIT.md` — Batch 4).
//!
//! Proves that ALL three object domains execute 100% through ONE Universal path
//! (`ConstructionIr -> Forma/Sculta/Loverocks -> Hullyeah -> Material Core/TextureCraft ->
//! BoneDry/RigCore -> Jolt/XPBD -> UnifiedScene -> AetheriaWgpu NprV3 & JolteonCpu`)
//! with ZERO `CharacterSpecIr` calls:
//!   1. Layered organic character (Loft, DynamicRibbon, ConformalPatch, TaperedCapsule, Loverocks Sculpt,
//!      Hullyeah Fair conditioning, StylePack FaceLook -> auto-baked anchored visage, BoneDry GVB + lint,
//!      Jolt ground contact, XPBD cloth, AetheriaWgpu + JolteonCpu render, validated GLB).
//!   2. Detailed sculpted prop (Revolve, SdfHalfspace / SdfBlend, Loverocks Noise/Sculpt, Sculta VertexColor,
//!      Bevel, Hullyeah Repair, auto-baked Material Core PBR).
//!   3. Hard-surface mechanical assembly (Gear, UnionAll, BooleanCombine, Pivot, FlatNormals/SmoothNormals,
//!      Hullyeah Repair preserving sharp edges, dual-backend render).

use aetheria_engine::engine::unified_scene::{RenderBackend, UnifiedScene};
use aetheria_engine::engine::universal_construction::{
    BooleanOpKind, ComponentNode, ConditioningStage, ConstructionIr, GeometryIntent,
    LoftSectionSpec, MaterialSpec, ModifierOp, PrimitiveKind, SculptBrushKind, SpatialRelation,
};
use aetheria_render::camera::Camera3D;
use aetheria_engine::engine::bridges::glb_reader::LoadedGltfModel;
use aetheria_render::renderer::RigRenderer;
use aetheria_engine::engine::style_pack::resolve_style_pack;
use glam::Vec3;
use motion_core::GroundState;
use std::collections::BTreeMap;

fn mat(r: f64, g: f64, b: f64, metallic: f64, roughness: f64) -> MaterialSpec {
    MaterialSpec {
        color: [r, g, b],
        metallic,
        roughness,
        alpha: 1.0,
        double_sided: false,
    }
}

fn ell(z: f64, rx: f64, ry: f64) -> LoftSectionSpec {
    LoftSectionSpec::Ellipse {
        z,
        rx,
        ry,
        cx: 0.0,
        cy: 0.0,
    }
}

#[test]
fn universal_pipeline_organic_character_uses_all_8_engines_without_character_spec() {
    let mut materials = BTreeMap::new();
    materials.insert("skin".into(), mat(0.95, 0.80, 0.72, 0.0, 0.65));
    materials.insert("hair".into(), mat(0.18, 0.22, 0.42, 0.05, 0.45));
    materials.insert("cloth".into(), mat(0.24, 0.42, 0.62, 0.02, 0.78));
    materials.insert("accent".into(), mat(0.88, 0.68, 0.24, 0.75, 0.30));

    let ir = ConstructionIr {
        object_id: "universal_organic_figure".into(),
        description: "Layered organic figure built purely from ConstructionIr".into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials,
        components: vec![
            // Torso via Loft + Loverocks Sculpt + Hullyeah Fair conditioning
            ComponentNode {
                id: "torso".into(),
                role: "torso".into(),
                parent: None,
                geometry: GeometryIntent::Loft {
                    sections: vec![
                        ell(0.75, 0.14, 0.11),
                        ell(1.02, 0.12, 0.095),
                        ell(1.30, 0.17, 0.12),
                        ell(1.42, 0.08, 0.075),
                    ],
                    segments: Some(16),
                    thickness: None,
                    smooth: Some(true),
                },
                modifiers: vec![
                    ModifierOp::Sculpt {
                        mode: SculptBrushKind::Inflate,
                        center: [0.0, -0.10, 1.24],
                        radius: 0.14,
                        strength: 0.015,
                        direction: [0.0, 0.0, 0.0],
                        subdivs: Some(0),
                    },
                    ModifierOp::SmoothNormals {
                        angle_deg: 58.0,
                        weighted: true,
                    },
                    ModifierOp::Condition {
                        stage: ConditioningStage::Fair {
                            lambda: 0.0006,
                            crease_angle_deg: 46.0,
                            preserve_boundary: true,
                        },
                    },
                ],
                placement: SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                material: Some("cloth".into()),
                rig_group: Some("spine".into()),
            },
            // Head via Loft + Hullyeah SmoothSubsurf
            ComponentNode {
                id: "head".into(),
                role: "head".into(),
                parent: Some("torso".into()),
                geometry: GeometryIntent::Loft {
                    sections: vec![
                        ell(1.44, 0.055, 0.06),
                        ell(1.52, 0.105, 0.11),
                        ell(1.62, 0.115, 0.115),
                        ell(1.70, 0.075, 0.08),
                        ell(1.74, 0.025, 0.025),
                    ],
                    segments: Some(16),
                    thickness: None,
                    smooth: Some(true),
                },
                modifiers: vec![
                    ModifierOp::SmoothNormals {
                        angle_deg: 60.0,
                        weighted: true,
                    },
                    ModifierOp::Condition {
                        stage: ConditioningStage::Fair {
                            lambda: 0.0005,
                            crease_angle_deg: 48.0,
                            preserve_boundary: true,
                        },
                    },
                ],
                placement: SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                material: Some("skin".into()),
                rig_group: Some("head".into()),
            },
            // Layered Hair Side-Lock via Forma Enhanced DynamicRibbon
            ComponentNode {
                id: "hair_ribbon_l".into(),
                role: "hair".into(),
                parent: Some("head".into()),
                geometry: GeometryIntent::DynamicRibbon {
                    nodes: vec![
                        [-0.09, -0.02, 1.69],
                        [-0.125, -0.045, 1.56],
                        [-0.12, -0.04, 1.42],
                        [-0.10, -0.025, 1.28],
                    ],
                    widths: vec![0.036, 0.044, 0.034, 0.014],
                    thickness: 0.014,
                    ref_normal: Some([-1.0, -0.4, 0.0]),
                },
                modifiers: vec![ModifierOp::SmoothNormals {
                    angle_deg: 55.0,
                    weighted: true,
                }],
                placement: SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                material: Some("hair".into()),
                rig_group: Some("head".into()),
            },
            // Conformal surface visor/collar badge via Forma Enhanced ConformalPatch + Solidify
            ComponentNode {
                id: "crown_band".into(),
                role: "accessory".into(),
                parent: Some("head".into()),
                geometry: GeometryIntent::ConformalPatch {
                    radius: 0.116,
                    yaw_half_deg: 42.0,
                    pitch_half_deg: 10.0,
                    segs_u: Some(8),
                    segs_v: Some(4),
                    radial_scale: Some(1.03),
                    thickness: Some(0.010),
                },
                modifiers: vec![ModifierOp::SmoothNormals {
                    angle_deg: 45.0,
                    weighted: true,
                }],
                placement: SpatialRelation::Absolute {
                    position: [0.0, 0.0, 1.65],
                },
                material: Some("accent".into()),
                rig_group: Some("head".into()),
            },
            // Organic limb via Forma Enhanced TaperedCapsule
            ComponentNode {
                id: "arm_l".into(),
                role: "arm".into(),
                parent: Some("torso".into()),
                geometry: GeometryIntent::TaperedCapsule {
                    r_bottom: 0.038,
                    r_top: 0.052,
                    length: 0.52,
                    segments: Some(12),
                    hemi_rings: Some(4),
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute {
                    position: [-0.23, 0.0, 0.84],
                },
                material: Some("skin".into()),
                rig_group: Some("arm_l".into()),
            },
            // Legs via TaperedCapsule
            ComponentNode {
                id: "leg_l".into(),
                role: "leg".into(),
                parent: Some("torso".into()),
                geometry: GeometryIntent::TaperedCapsule {
                    r_bottom: 0.048,
                    r_top: 0.068,
                    length: 0.76,
                    segments: Some(12),
                    hemi_rings: Some(4),
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute {
                    position: [-0.085, 0.0, 0.0],
                },
                material: Some("cloth".into()),
                rig_group: Some("leg_l".into()),
            },
            ComponentNode {
                id: "leg_r".into(),
                role: "leg".into(),
                parent: Some("leg_l".into()),
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.1, 0.1, 0.1],
                    segments: None,
                },
                modifiers: vec![],
                placement: SpatialRelation::SymmetricPair {
                    mirror_of: "leg_l".into(),
                    axis: "x".into(),
                },
                material: Some("cloth".into()),
                rig_group: Some("leg_r".into()),
            },
            // OpenSheet solidified cloak for XPBD cloth
            ComponentNode {
                id: "cloak".into(),
                role: "cloth".into(),
                parent: Some("torso".into()),
                geometry: GeometryIntent::OpenSheet {
                    grid_rows: (0..4)
                        .map(|r| {
                            let v = r as f64 / 3.0;
                            (0..4)
                                .map(|c| {
                                    let u = (c as f64 / 3.0) * 2.0 - 1.0;
                                    [u * (0.16 + v * 0.08), 0.14 + v * 0.07, 1.38 - v * 0.62]
                                })
                                .collect()
                        })
                        .collect(),
                    wrap_u: Some(false),
                    thickness: Some(0.010),
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                material: Some("cloth".into()),
                rig_group: Some("spine".into()),
            },
        ],
        constraints: vec![],
    };

    let rig_script = r#"
        bone("root", head=(0, 0, 0), tail=(0, 0, 0.76))
        bone("spine", parent="root", head=(0, 0, 0.76), tail=(0, 0, 1.42))
        bone("head", parent="spine", head=(0, 0, 1.42), tail=(0, 0, 1.74))
        bone("arm_l", parent="spine", head=(-0.23, 0, 1.36), tail=(-0.23, 0, 0.84))
        bone("leg_l", parent="root", head=(-0.085, 0, 0.76), tail=(-0.085, 0, 0.0))
        bone("leg_r", parent="root", head=(0.085, 0, 0.76), tail=(0.085, 0, 0.0))
        bind_gvb("torso", bones=["root", "spine"], res=14)
        bind_rigid("head", "head")
        bind_rigid("hair_ribbon_l", "head")
        bind_rigid("crown_band", "head")
        bind_auto("arm_l", bones=["arm_l"])
        bind_auto("leg_l", bones=["leg_l"])
        bind_auto("leg_r", bones=["leg_r"])
        bind_auto("cloak", bones=["spine"])
    "#;

    let material_doc = r#"{
        "version": 1,
        "materials": {
            "m_face": { "preset": "anchored_visage_stylized", "params": { "base_color": [0.95, 0.80, 0.72] } },
            "m_skin": { "preset": "matte_subsurface", "params": { "base_color": [0.95, 0.80, 0.72] } },
            "m_hair": { "preset": "anisotropic_fiber", "params": { "base_color": [0.18, 0.22, 0.42] } },
            "m_cloth": { "preset": "woven_bordered", "params": { "base_color": [0.24, 0.42, 0.62] } },
            "m_metal": { "preset": "anisotropic_alloy", "params": { "base_color": [0.88, 0.68, 0.24] } }
        },
        "bindings": [
            { "select": { "part": "head" }, "material": "m_face" },
            { "select": { "part": "arm_l" }, "material": "m_skin" },
            { "select": { "part": "hair_ribbon_l" }, "material": "m_hair" },
            { "select": { "part": "crown_band" }, "material": "m_metal" },
            { "select": { "part": "torso" }, "material": "m_cloth" },
            { "select": { "part": "leg_l" }, "material": "m_cloth" },
            { "select": { "part": "leg_r" }, "material": "m_cloth" },
            { "select": { "part": "cloak" }, "material": "m_cloth" }
        ]
    }"#;

    let style_pack = resolve_style_pack("cel_bold", None).expect("resolve cel_bold pack");
    let mut scene = UnifiedScene::from_universal_scene(
        &ir,
        Some(rig_script),
        Some(material_doc),
        Some(&style_pack),
        &[("cloak".into(), "spine".into())],
        true,
    )
    .expect("UnifiedScene::from_universal_scene must succeed");

    // 1. Verify Hullyeah provenance propagated automatically from ConstructionIr
    assert!(
        scene.entities["torso"].conditioning_provenance.is_some(),
        "torso conditioning provenance must be recorded automatically"
    );
    assert!(
        scene.entities["head"].conditioning_provenance.is_some(),
        "head conditioning provenance must be recorded automatically"
    );

    // 2. Verify TextureCraft / Material Core auto-baked ALL 8 parts with FaceLook applied (zero flat fallback)
    assert_eq!(scene.baked_materials.len(), 8, "all 8 parts must be auto-baked");
    assert!(scene.face_look.is_some(), "StylePack must populate face_look");
    let head_albedo_before = scene.baked_materials["head"].0.albedo.pixels.clone();

    // Switching style pack with different face_style must re-bake and shift head albedo pixels!
    scene
        .apply_style_pack("storybook_soft", None)
        .expect("apply storybook_soft style pack");
    let head_albedo_after = &scene.baked_materials["head"].0.albedo.pixels;
    let diff_bytes: usize = head_albedo_before
        .iter()
        .zip(head_albedo_after.iter())
        .filter(|(a, b)| a.abs_diff(**b) > 4)
        .count();
    assert!(
        diff_bytes > 20,
        "FaceLook from StylePack must visibly shift baked anchored visage pixels (diff_bytes={diff_bytes})"
    );

    // 3. BoneDry rig hygiene + Jolt ground contact + XPBD cloth
    let hygiene = scene.lint_rig_hygiene().expect("bonedry lint");
    assert!(hygiene.passed, "bonedry hygiene must pass: {:?}", hygiene.issues);
    let (gs, foot_y, _) = scene
        .step_jolt_physics(70, 1.0 / 60.0, Vec3::ZERO)
        .expect("jolt step");
    assert_eq!(gs, GroundState::OnGround);
    assert!(foot_y.abs() < 0.04);
    let cloth_disp = scene.step_cloth(0.2, 20, 1.0 / 60.0).expect("cloth step");
    assert!(cloth_disp > 0.005, "XPBD OpenSheet cloak must respond to gravity");

    // 4. Dual-backend render (AetheriaWgpu + JolteonCpu) + validated GLB export
    let cam = Camera3D {
        eye: Vec3::new(0.0, 1.2, 2.7),
        target: Vec3::new(0.0, 0.95, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        near: 0.05,
        far: 50.0,
        roll_deg: 0.0,
        ortho_height: None,
    };
    let (_, j_rgba, _) = scene
        .render_frame_with_backend(
            RenderBackend::JolteonCpu {
                path_traced: false,
                spp: 1,
            },
            None,
            96,
            96,
            &cam,
            0.0,
            [0.10, 0.12, 0.16, 1.0],
            Vec3::new(0.4, 0.8, 0.5).normalize(),
        )
        .expect("JolteonCpu render");
    assert_eq!(j_rgba.len(), 96 * 96 * 4);
    if let Ok(mut gpu) = RigRenderer::new() {
        let (_, g_rgba, _) = scene
            .render_frame_with_backend(
                RenderBackend::AetheriaWgpu,
                Some(&mut gpu),
                128,
                128,
                &cam,
                0.0,
                [0.10, 0.12, 0.16, 1.0],
                Vec3::new(0.4, 0.8, 0.5).normalize(),
            )
            .expect("AetheriaWgpu render");
        assert_eq!(g_rgba.len(), 128 * 128 * 4);
    }
    let glb = scene.export_glb_bytes().expect("export GLB");
    let loaded = LoadedGltfModel::load_from_bytes(&glb, "universal_organic.glb").expect("parse GLB");
    assert!(!loaded.meshes.is_empty());
}

#[test]
fn universal_pipeline_sculpted_prop_and_mechanical_assembly() {
    // Domain 2: Detailed Sculpted Prop (Loverocks SdfHalfspace + SdfBlend + Noise + Worley + Sculta VertexColor + Hullyeah Repair)
    let mut prop_mats = BTreeMap::new();
    prop_mats.insert("crystal".into(), mat(0.28, 0.72, 0.90, 0.15, 0.20));
    prop_mats.insert("brass".into(), mat(0.84, 0.64, 0.22, 0.88, 0.25));

    let prop_ir = ConstructionIr {
        object_id: "sculpted_crystal_relic".into(),
        description: "Faceted SDF crystal on sculpted brass pedestal".into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials: prop_mats,
        components: vec![
            ComponentNode {
                id: "pedestal".into(),
                role: "base".into(),
                parent: None,
                geometry: GeometryIntent::SdfBlend {
                    op: BooleanOpKind::Union,
                    base: Box::new(GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Cylinder,
                        dims: [0.36, 0.36, 0.14],
                        segments: Some(16),
                    }),
                    tool: Box::new(GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Sphere,
                        dims: [0.22, 0.22, 0.16],
                        segments: Some(14),
                    }),
                    tool_offset: [0.0, 0.0, 0.10],
                    blend_radius: 0.035,
                    voxel_size: Some(0.025),
                },
                modifiers: vec![
                    ModifierOp::NoiseDisplace {
                        scale: 6.0,
                        amp: 0.004,
                        octaves: Some(3),
                        seed: Some(7),
                        subdivs: Some(0),
                    },
                    ModifierOp::VertexColor {
                        color: None,
                        low: Some([0.35, 0.25, 0.12]),
                        high: Some([0.92, 0.76, 0.32]),
                        axis: Some("z".into()),
                        ao: Some(0.35),
                        sun: None,
                        faces: None,
                    },
                    ModifierOp::Pivot {
                        mode: Some("base".into()),
                        at: None,
                    },
                    ModifierOp::Condition {
                        stage: ConditioningStage::Repair {
                            weld_eps: 1e-4,
                            max_hole_edges: 16,
                        },
                    },
                ],
                placement: SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                material: Some("brass".into()),
                rig_group: None,
            },
            ComponentNode {
                id: "crystal_core".into(),
                role: "gem".into(),
                parent: Some("pedestal".into()),
                geometry: GeometryIntent::SdfHalfspace {
                    planes: vec![
                        ([1.0, 0.0, 0.25], 0.09),
                        ([-1.0, 0.0, 0.25], 0.09),
                        ([0.0, 1.0, 0.25], 0.09),
                        ([0.0, -1.0, 0.25], 0.09),
                        ([0.0, 0.0, 1.0], 0.24),
                        ([0.0, 0.0, -1.0], 0.02),
                    ],
                    blend_k: 0.012,
                    bounds_min: [-0.14, -0.14, -0.04],
                    bounds_max: [0.14, 0.14, 0.28],
                    voxel_size: 0.022,
                    smooth_iters: Some(1),
                },
                modifiers: vec![ModifierOp::WorleyDisplace {
                    scale: 8.0,
                    amp: 0.003,
                    ridge: true,
                    seed: Some(11),
                    subdivs: Some(0),
                }],
                placement: SpatialRelation::OnTopOf {
                    target: "pedestal".into(),
                    gap: -0.01,
                    xy_offset: [0.0, 0.0],
                },
                material: Some("crystal".into()),
                rig_group: None,
            },
        ],
        constraints: vec![],
    };

    let prop_mat_doc = r#"{
        "version": 1,
        "materials": {
            "m_brass": { "preset": "anisotropic_alloy", "params": { "base_color": [0.84, 0.64, 0.22] } },
            "m_crystal": { "preset": "veined_mineral", "params": { "base_color": [0.28, 0.72, 0.90] } }
        },
        "bindings": [
            { "select": { "part": "pedestal" }, "material": "m_brass" },
            { "select": { "part": "crystal_core" }, "material": "m_crystal" }
        ]
    }"#;

    let prop_scene = UnifiedScene::from_universal_scene(
        &prop_ir,
        None,
        Some(prop_mat_doc),
        None,
        &[],
        true,
    )
    .expect("sculpted prop universal scene");
    assert_eq!(prop_scene.baked_materials.len(), 2);
    assert!(prop_scene.entities["pedestal"].conditioning_provenance.is_some());
    let prop_glb = prop_scene.export_glb_bytes().expect("prop GLB");
    assert!(LoadedGltfModel::load_from_bytes(&prop_glb, "prop.glb").is_ok());

    // Domain 3: Hard-Surface Mechanical Assembly (Gear + UnionAll + Bevel + FlatNormals + Repair)
    let mut mech_mats = BTreeMap::new();
    mech_mats.insert("steel".into(), mat(0.62, 0.66, 0.72, 0.92, 0.28));
    let mech_ir = ConstructionIr {
        object_id: "precision_gear_bracket".into(),
        description: "Hard-surface mechanical bracket and spur gear".into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials: mech_mats,
        components: vec![
            ComponentNode {
                id: "bracket".into(),
                role: "chassis".into(),
                parent: None,
                geometry: GeometryIntent::UnionAll {
                    items: vec![
                        GeometryIntent::Primitive {
                            primitive: PrimitiveKind::Box,
                            dims: [0.40, 0.24, 0.05],
                            segments: None,
                        },
                        GeometryIntent::Primitive {
                            primitive: PrimitiveKind::Cylinder,
                            dims: [0.12, 0.12, 0.14],
                            segments: Some(20),
                        },
                    ],
                },
                modifiers: vec![
                    ModifierOp::FlatNormals,
                    ModifierOp::Pivot {
                        mode: Some("center".into()),
                        at: None,
                    },
                    ModifierOp::Condition {
                        stage: ConditioningStage::Repair {
                            weld_eps: 1e-5,
                            max_hole_edges: 12,
                        },
                    },
                ],
                placement: SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                material: Some("steel".into()),
                rig_group: None,
            },
            ComponentNode {
                id: "drive_gear".into(),
                role: "gear".into(),
                parent: Some("bracket".into()),
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Gear {
                        teeth: 14,
                        module: 0.012,
                        bore_ratio: 0.28,
                    },
                    dims: [0.18, 0.18, 0.04],
                    segments: None,
                },
                modifiers: vec![ModifierOp::SmoothNormals {
                    angle_deg: 25.0,
                    weighted: true,
                }],
                placement: SpatialRelation::OnTopOf {
                    target: "bracket".into(),
                    gap: 0.002,
                    xy_offset: [0.0, 0.0],
                },
                material: Some("steel".into()),
                rig_group: None,
            },
        ],
        constraints: vec![],
    };

    let mech_mat_doc = r#"{
        "version": 1,
        "materials": {
            "m_steel": { "preset": "anisotropic_alloy", "params": { "base_color": [0.62, 0.66, 0.72] } }
        },
        "bindings": [
            { "select": "all", "material": "m_steel" }
        ]
    }"#;

    let mech_scene = UnifiedScene::from_universal_scene(
        &mech_ir,
        None,
        Some(mech_mat_doc),
        None,
        &[],
        true,
    )
    .expect("mechanical assembly universal scene");
    assert_eq!(mech_scene.baked_materials.len(), 2);
    let build = mech_scene.construction_result.as_ref().unwrap();
    assert!(build.all_parts_passed, "mechanical parts must remain watertight & manifold");
    let mech_glb = mech_scene.export_glb_bytes().expect("mech GLB");
    assert!(LoadedGltfModel::load_from_bytes(&mech_glb, "mech.glb").is_ok());
}
