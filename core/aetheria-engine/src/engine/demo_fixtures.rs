//! Isolated Test, Benchmark & Opt-In Demo Fixtures for [`UnifiedScene`].
//!
//! Separated strictly from production construction paths (`POST /api/studio/unified/build` and
//! `rig_studio(unified_character)`). Production endpoints MUST validate and compile an explicit
//! [`ConstructionIr`] and MUST NEVER silently fall back to these fixtures.

use crate::engine::unified_scene::{
    CharacterActionKind, CharacterActionSequence, CharacterActionStep, UnifiedScene,
};
use crate::engine::universal_construction::{
    ComponentNode, ConditioningStage, ConstructionIr, GeometryIntent, LoftSectionSpec,
    MaterialSpec, ModifierOp, PrimitiveKind, SpatialRelation,
};
use aetheria_render::world_catalog::resolve_style_pack;
use std::collections::BTreeMap;

/// Default 4-second MVC action sequence (`Idle -> Walk -> Stop -> LookAt -> RaiseHand`)
/// used strictly for explicit demo/benchmark fixtures (`useDemoFixture: true`).
pub fn default_mvc_action_sequence(actor: &str) -> CharacterActionSequence {
    CharacterActionSequence {
        actor: actor.to_string(),
        duration: 4.0,
        sequence: vec![
            CharacterActionStep {
                action: CharacterActionKind::Idle,
                start: 0.0,
                end: 0.6,
                speed: None,
                direction: None,
                target_direction: None,
            },
            CharacterActionStep {
                action: CharacterActionKind::Walk,
                start: 0.6,
                end: 2.0,
                speed: Some(1.15),
                direction: Some([0.0, -1.0, 0.0]),
                target_direction: None,
            },
            CharacterActionStep {
                action: CharacterActionKind::Stop,
                start: 2.0,
                end: 2.5,
                speed: None,
                direction: None,
                target_direction: None,
            },
            CharacterActionStep {
                action: CharacterActionKind::LookAt,
                start: 2.5,
                end: 3.2,
                speed: None,
                direction: None,
                target_direction: Some([1.0, 0.0, 0.25]),
            },
            CharacterActionStep {
                action: CharacterActionKind::RaiseHand,
                start: 3.2,
                end: 4.0,
                speed: None,
                direction: None,
                target_direction: None,
            },
        ],
    }
}

/// Builds the 17-part articulated humanoid test/benchmark/demo fixture (`AT-01..AT-12`)
/// directly via the single Universal [`ConstructionIr`] -> [`UnifiedScene::from_universal_scene`] pipeline.
///
/// NOTE: Strictly for tests, benchmarks, and explicit `useDemoFixture: true` requests.
/// Never invoke as a silent production fallback when `ConstructionIr` is absent.
pub fn build_canonical_humanoid_fixture(object_id: &str) -> Result<UnifiedScene, String> {
    build_canonical_humanoid_fixture_with_style(object_id, None, None)
}

/// Same Universal 17-part [`ConstructionIr`] test/benchmark/demo fixture with an optional
/// data-driven [`StylePackSpec`].
pub fn build_canonical_humanoid_fixture_with_style(
    object_id: &str,
    style_ref: Option<&str>,
    project_root: Option<&std::path::Path>,
) -> Result<UnifiedScene, String> {
    let resolved_pack = if let Some(sr) = style_ref.map(str::trim).filter(|s| !s.is_empty()) {
        Some(resolve_style_pack(sr, project_root)?)
    } else {
        None
    };
    let total_h = 1.72f64;
    let head_ratio = resolved_pack
        .as_ref()
        .and_then(|p| p.proportions_override.as_ref())
        .and_then(|po| po.head_to_body)
        .map(|r| (r as f64).clamp(3.0, 9.0))
        .unwrap_or(6.8);
    let head_h = (total_h / head_ratio).clamp(0.16, 0.42);
    let body_h = (total_h - head_h).max(0.95);
    let z_hip = body_h * 0.54;
    let z_ankle = 0.08;
    let z_knee = z_ankle + (z_hip - z_ankle) * 0.50;
    let z_waist = z_hip + (body_h - z_hip) * 0.34;
    let z_chest = z_hip + (body_h - z_hip) * 0.66;
    let z_shoulder = z_hip + (body_h - z_hip) * 0.88;
    let z_head_bot = body_h + 0.01;
    let z_head_top = total_h;
    let head_rx = head_h * 0.43;
    let head_ry = head_h * 0.45;

    let ell = |z: f64, rx: f64, ry: f64, cx: f64, cy: f64| LoftSectionSpec::Ellipse {
        z,
        rx,
        ry,
        cx,
        cy,
    };
    let mk_mat = |color: [f64; 3], metallic: f64, roughness: f64, ds: bool| MaterialSpec {
        color,
        metallic,
        roughness,
        alpha: 1.0,
        double_sided: ds,
    };
    let mut materials = BTreeMap::new();
    materials.insert("skin".into(), mk_mat([0.92, 0.74, 0.62], 0.0, 0.68, false));
    materials.insert("eyes".into(), mk_mat([0.14, 0.38, 0.72], 0.05, 0.16, false));
    materials.insert("hair".into(), mk_mat([0.18, 0.14, 0.18], 0.05, 0.46, false));
    materials.insert("shirt".into(), mk_mat([0.24, 0.36, 0.52], 0.02, 0.76, false));
    materials.insert("pants".into(), mk_mat([0.16, 0.22, 0.36], 0.02, 0.78, false));
    materials.insert("shoes".into(), mk_mat([0.30, 0.20, 0.15], 0.04, 0.55, false));
    materials.insert("cloak".into(), mk_mat([0.52, 0.16, 0.20], 0.02, 0.80, true));

    let smooth_organic = || {
        vec![
            ModifierOp::SmoothNormals {
                angle_deg: 56.0,
                weighted: true,
            },
            ModifierOp::Condition {
                stage: ConditioningStage::Fair {
                    lambda: 0.0005,
                    crease_angle_deg: 45.0,
                    preserve_boundary: true,
                },
            },
        ]
    };
    let mk_comp = |id: &str,
                   role: &str,
                   parent: Option<&str>,
                   geometry: GeometryIntent,
                   modifiers: Vec<ModifierOp>,
                   position: [f64; 3],
                   mat: &str,
                   rig_group: &str| ComponentNode {
        id: id.into(),
        role: role.into(),
        parent: parent.map(ToString::to_string),
        geometry,
        modifiers,
        placement: SpatialRelation::Absolute { position },
        material: Some(mat.into()),
        rig_group: Some(rig_group.into()),
    };

    let leg_loft = |x: f64| GeometryIntent::Loft {
        sections: vec![
            ell(z_ankle, 0.042, 0.044, x, 0.0),
            ell(z_ankle + (z_knee - z_ankle) * 0.5, 0.052, 0.054, x, 0.0),
            ell(z_knee, 0.054, 0.056, x, 0.0),
            ell(z_knee + (z_hip - z_knee) * 0.5, 0.068, 0.070, x, 0.0),
            ell(z_hip + 0.02, 0.074, 0.074, x, 0.0),
        ],
        segments: Some(12),
        thickness: None,
        smooth: Some(true),
    };
    let arm_loft = |x: f64| {
        let z_wrist = z_waist - 0.06;
        let z_elbow = 0.5 * (z_shoulder + z_wrist);
        GeometryIntent::Loft {
            sections: vec![
                ell(z_wrist, 0.032, 0.032, x, 0.0),
                ell(z_wrist + (z_elbow - z_wrist) * 0.5, 0.038, 0.038, x, 0.0),
                ell(z_elbow, 0.042, 0.042, x, 0.0),
                ell(z_elbow + (z_shoulder - z_elbow) * 0.5, 0.046, 0.046, x, 0.0),
                ell(z_shoulder, 0.052, 0.050, x, 0.0),
            ],
            segments: Some(12),
            thickness: None,
            smooth: Some(true),
        }
    };

    let eye_z = z_head_bot + head_h * 0.46;
    let eye_x = head_rx * 0.35;
    let eye_y = -head_ry * 0.91;
    let eye_d = (head_rx * 0.16).clamp(0.016, 0.032);
    let z_wrist = z_waist - 0.06;

    let cloak_rows: Vec<Vec<[f64; 3]>> = (0..5)
        .map(|r| {
            let v = r as f64 / 4.0;
            let z = z_shoulder - v * (z_shoulder - z_knee) * 0.85;
            (0..5)
                .map(|c| {
                    let u = (c as f64 / 4.0) * 2.0 - 1.0;
                    [u * (0.18 + v * 0.08), 0.15 + v * 0.08, z]
                })
                .collect()
        })
        .collect();

    let ir = ConstructionIr {
        object_id: object_id.to_string(),
        description: "Universal 17-part articulated humanoid fixture".into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials,
        components: vec![
            mk_comp(
                "foot_l",
                "foot",
                None,
                GeometryIntent::Loft {
                    sections: vec![
                        ell(0.0, 0.048, 0.095, -0.10, -0.025),
                        ell(0.03, 0.048, 0.095, -0.10, -0.025),
                        ell(z_ankle + 0.01, 0.045, 0.050, -0.10, 0.0),
                    ],
                    segments: Some(12),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![],
                [0.0; 3],
                "shoes",
                "foot_l",
            ),
            mk_comp(
                "foot_r",
                "foot",
                None,
                GeometryIntent::Loft {
                    sections: vec![
                        ell(0.0, 0.048, 0.095, 0.10, -0.025),
                        ell(0.03, 0.048, 0.095, 0.10, -0.025),
                        ell(z_ankle + 0.01, 0.045, 0.050, 0.10, 0.0),
                    ],
                    segments: Some(12),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![],
                [0.0; 3],
                "shoes",
                "foot_r",
            ),
            mk_comp("leg_l", "leg", Some("foot_l"), leg_loft(-0.10), vec![], [0.0; 3], "pants", "thigh_l"),
            mk_comp("leg_r", "leg", Some("foot_r"), leg_loft(0.10), vec![], [0.0; 3], "pants", "thigh_r"),
            mk_comp(
                "pants",
                "clothing",
                Some("leg_l"),
                GeometryIntent::Loft {
                    sections: vec![
                        ell(z_hip - 0.05, 0.155, 0.115, 0.0, 0.0),
                        ell(z_hip + 0.03, 0.160, 0.118, 0.0, 0.0),
                        ell(z_waist, 0.135, 0.100, 0.0, 0.0),
                    ],
                    segments: Some(14),
                    thickness: None,
                    smooth: Some(true),
                },
                vec![],
                [0.0; 3],
                "pants",
                "pelvis",
            ),
            mk_comp(
                "torso",
                "torso",
                Some("pants"),
                GeometryIntent::Loft {
                    sections: vec![
                        ell(z_hip, 0.145, 0.105, 0.0, 0.0),
                        ell(z_waist, 0.125, 0.095, 0.0, 0.0),
                        ell(z_chest, 0.165, 0.115, 0.0, 0.0),
                        ell(z_shoulder, 0.175, 0.105, 0.0, 0.0),
                        ell(body_h, 0.065, 0.065, 0.0, 0.0),
                    ],
                    segments: Some(14),
                    thickness: None,
                    smooth: Some(true),
                },
                smooth_organic(),
                [0.0; 3],
                "skin",
                "spine",
            ),
            mk_comp(
                "shirt",
                "clothing",
                Some("torso"),
                GeometryIntent::Loft {
                    sections: vec![
                        ell(z_waist - 0.02, 0.140, 0.108, 0.0, 0.0),
                        ell(z_chest, 0.178, 0.126, 0.0, 0.0),
                        ell(z_shoulder, 0.184, 0.116, 0.0, 0.0),
                        ell(body_h - 0.02, 0.076, 0.074, 0.0, 0.0),
                    ],
                    segments: Some(14),
                    thickness: None,
                    smooth: Some(true),
                },
                smooth_organic(),
                [0.0; 3],
                "shirt",
                "chest",
            ),
            mk_comp("arm_l", "arm", Some("torso"), arm_loft(-0.235), vec![], [0.0; 3], "skin", "arm_l"),
            mk_comp("arm_r", "arm", Some("torso"), arm_loft(0.235), vec![], [0.0; 3], "skin", "arm_r"),
            mk_comp(
                "hand_l",
                "hand",
                Some("arm_l"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Sphere,
                    dims: [0.042, 0.036, 0.065],
                    segments: Some(10),
                },
                vec![],
                [-0.235, 0.0, z_wrist - 0.03],
                "skin",
                "arm_l",
            ),
            mk_comp(
                "hand_r",
                "hand",
                Some("arm_r"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Sphere,
                    dims: [0.042, 0.036, 0.065],
                    segments: Some(10),
                },
                vec![],
                [0.235, 0.0, z_wrist - 0.03],
                "skin",
                "arm_r",
            ),
            mk_comp(
                "neck",
                "neck",
                Some("torso"),
                GeometryIntent::TaperedCapsule {
                    r_bottom: head_rx * 0.34,
                    r_top: head_rx * 0.32,
                    length: (z_head_bot + head_h * 0.12 - (z_shoulder - 0.01)).max(0.06),
                    segments: Some(12),
                    hemi_rings: Some(3),
                },
                vec![],
                [0.0, 0.0, z_shoulder - 0.01],
                "skin",
                "neck",
            ),
            mk_comp(
                "head",
                "head",
                Some("neck"),
                GeometryIntent::Loft {
                    sections: vec![
                        ell(z_head_bot, head_rx * 0.32, head_ry * 0.32, 0.0, -head_ry * 0.08),
                        ell(z_head_bot + head_h * 0.22, head_rx * 0.84, head_ry * 0.86, 0.0, -head_ry * 0.04),
                        ell(z_head_bot + head_h * 0.50, head_rx * 0.98, head_ry * 0.98, 0.0, 0.0),
                        ell(z_head_bot + head_h * 0.80, head_rx * 0.84, head_ry * 0.86, 0.0, 0.0),
                        ell(z_head_top, head_rx * 0.24, head_ry * 0.24, 0.0, 0.0),
                    ],
                    segments: Some(16),
                    thickness: None,
                    smooth: Some(true),
                },
                smooth_organic(),
                [0.0; 3],
                "skin",
                "head",
            ),
            mk_comp(
                "eye_l",
                "eye",
                Some("head"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Sphere,
                    dims: [eye_d, eye_d * 0.9, eye_d],
                    segments: Some(10),
                },
                vec![],
                [-eye_x, eye_y, eye_z],
                "eyes",
                "head",
            ),
            mk_comp(
                "eye_r",
                "eye",
                Some("head"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Sphere,
                    dims: [eye_d, eye_d * 0.9, eye_d],
                    segments: Some(10),
                },
                vec![],
                [eye_x, eye_y, eye_z],
                "eyes",
                "head",
            ),
            mk_comp(
                "hair",
                "hair",
                Some("head"),
                GeometryIntent::Loft {
                    sections: vec![
                        ell(z_head_bot + head_h * 0.30, head_rx * 1.06, head_ry * 0.72, 0.0, head_ry * 0.42),
                        ell(z_head_bot + head_h * 0.65, head_rx * 1.08, head_ry * 0.96, 0.0, head_ry * 0.18),
                        ell(z_head_top + head_h * 0.06, head_rx * 0.58, head_ry * 0.60, 0.0, head_ry * 0.05),
                        ell(z_head_top + head_h * 0.10, head_rx * 0.20, head_ry * 0.20, 0.0, head_ry * 0.03),
                    ],
                    segments: Some(14),
                    thickness: None,
                    smooth: Some(true),
                },
                smooth_organic(),
                [0.0; 3],
                "hair",
                "head",
            ),
            mk_comp(
                "cloak",
                "cloth",
                Some("torso"),
                GeometryIntent::OpenSheet {
                    grid_rows: cloak_rows,
                    wrap_u: Some(false),
                    thickness: Some(0.012),
                },
                vec![],
                [0.0; 3],
                "cloak",
                "chest",
            ),
        ],
        constraints: vec![],
    };

    let rig_script = format!(
        r#"
        bone("root", head=(0, 0, 0), tail=(0, 0, {z_hip:.4}))
        bone("pelvis", parent="root", head=(0, 0, {z_hip:.4}), tail=(0, 0, {z_waist:.4}))
        bone("spine", parent="pelvis", head=(0, 0, {z_waist:.4}), tail=(0, 0, {z_chest:.4}))
        bone("chest", parent="spine", head=(0, 0, {z_chest:.4}), tail=(0, 0, {z_shoulder:.4}))
        bone("neck", parent="chest", head=(0, 0, {z_shoulder:.4}), tail=(0, 0, {z_head_bot:.4}))
        bone("head", parent="neck", head=(0, 0, {z_head_bot:.4}), tail=(0, 0, {z_head_top:.4}))
        bone("eye_l", parent="head", head=({eye_l_x:.4}, {eye_y:.4}, {eye_z:.4}), tail=({eye_l_x:.4}, {eye_tail_y:.4}, {eye_z:.4}))
        bone("eye_r", parent="head", head=({eye_x:.4}, {eye_y:.4}, {eye_z:.4}), tail=({eye_x:.4}, {eye_tail_y:.4}, {eye_z:.4}))
        bone("jaw", parent="head", head=(0, {jaw_head_y:.4}, {jaw_head_z:.4}), tail=(0, {jaw_tail_y:.4}, {jaw_tail_z:.4}))
        bone("shoulder_l", parent="chest", head=(0, 0, {z_shoulder:.4}), tail=(-0.21, 0, {z_shoulder:.4}))
        bone("arm_l", parent="shoulder_l", head=(-0.235, 0, {z_shoulder:.4}), tail=(-0.235, 0, {z_wrist:.4}))
        bone("shoulder_r", parent="chest", head=(0, 0, {z_shoulder:.4}), tail=(0.21, 0, {z_shoulder:.4}))
        bone("arm_r", parent="shoulder_r", head=(0.235, 0, {z_shoulder:.4}), tail=(0.235, 0, {z_wrist:.4}))
        bone("thigh_l", parent="pelvis", head=(-0.10, 0, {z_hip:.4}), tail=(-0.10, 0, {z_knee:.4}))
        bone("shin_l", parent="thigh_l", head=(-0.10, 0, {z_knee:.4}), tail=(-0.10, 0, {z_ankle:.4}))
        bone("foot_l", parent="shin_l", head=(-0.10, 0, {z_ankle:.4}), tail=(-0.10, -0.10, 0.02))
        bone("thigh_r", parent="pelvis", head=(0.10, 0, {z_hip:.4}), tail=(0.10, 0, {z_knee:.4}))
        bone("shin_r", parent="thigh_r", head=(0.10, 0, {z_knee:.4}), tail=(0.10, 0, {z_ankle:.4}))
        bone("foot_r", parent="shin_r", head=(0.10, 0, {z_ankle:.4}), tail=(0.10, -0.10, 0.02))
        bind_gvb("torso", bones=["pelvis", "spine", "chest"], res=14)
        bind_auto("shirt", bones=["pelvis", "spine", "chest"])
        bind_auto("pants", bones=["pelvis", "thigh_l", "thigh_r"])
        bind_auto("leg_l", bones=["thigh_l", "shin_l"])
        bind_auto("leg_r", bones=["thigh_r", "shin_r"])
        bind_rigid("foot_l", "foot_l")
        bind_rigid("foot_r", "foot_r")
        bind_auto("arm_l", bones=["shoulder_l", "arm_l"])
        bind_auto("arm_r", bones=["shoulder_r", "arm_r"])
        bind_rigid("hand_l", "arm_l")
        bind_rigid("hand_r", "arm_r")
        bind_rigid("neck", "neck")
        bind_rigid("head", "head")
        bind_rigid("eye_l", "eye_l")
        bind_rigid("eye_r", "eye_r")
        bind_rigid("hair", "head")
        bind_auto("cloak", bones=["chest", "spine"])
        "#,
        eye_l_x = -eye_x,
        eye_tail_y = eye_y - 0.04,
        jaw_head_y = -head_ry * 0.35,
        jaw_head_z = z_head_bot + head_h * 0.22,
        jaw_tail_y = -head_ry * 0.85,
        jaw_tail_z = z_head_bot + head_h * 0.18,
    );

    let mat_doc = r#"{
        "version": 1,
        "materials": {
            "m_face": { "preset": "anchored_visage_stylized", "params": { "base_color": [0.92, 0.74, 0.62] } },
            "m_skin": { "preset": "matte_subsurface", "params": { "base_color": [0.92, 0.74, 0.62] } },
            "m_eyes": { "preset": "veined_mineral", "params": { "base_color": [0.14, 0.38, 0.72] } },
            "m_hair": { "preset": "anisotropic_fiber", "params": { "base_color": [0.18, 0.14, 0.18] } },
            "m_shirt": { "preset": "woven_bordered", "params": { "base_color": [0.24, 0.36, 0.52] } },
            "m_pants": { "preset": "woven_plain", "params": { "base_color": [0.16, 0.22, 0.36] } },
            "m_shoes": { "preset": "pebbled_hide", "params": { "base_color": [0.30, 0.20, 0.15] } },
            "m_cloak": { "preset": "draped_weave", "params": { "base_color": [0.52, 0.16, 0.20] } }
        },
        "bindings": [
            { "select": { "part": "head" }, "material": "m_face" },
            { "select": { "part": "eye_l" }, "material": "m_eyes" },
            { "select": { "part": "eye_r" }, "material": "m_eyes" },
            { "select": { "part": "neck" }, "material": "m_skin" },
            { "select": { "part": "torso" }, "material": "m_skin" },
            { "select": { "part": "arm_l" }, "material": "m_skin" },
            { "select": { "part": "arm_r" }, "material": "m_skin" },
            { "select": { "part": "hand_l" }, "material": "m_skin" },
            { "select": { "part": "hand_r" }, "material": "m_skin" },
            { "select": { "part": "hair" }, "material": "m_hair" },
            { "select": { "part": "shirt" }, "material": "m_shirt" },
            { "select": { "part": "pants" }, "material": "m_pants" },
            { "select": { "part": "leg_l" }, "material": "m_pants" },
            { "select": { "part": "leg_r" }, "material": "m_pants" },
            { "select": { "part": "foot_l" }, "material": "m_shoes" },
            { "select": { "part": "foot_r" }, "material": "m_shoes" },
            { "select": { "part": "cloak" }, "material": "m_cloak" }
        ]
    }"#;

    UnifiedScene::from_universal_scene(
        &ir,
        Some(&rig_script),
        Some(mat_doc),
        resolved_pack.as_ref(),
        &[("cloak".to_string(), "chest".to_string())],
        true,
    )
}
