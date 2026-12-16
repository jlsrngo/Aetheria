//! Deep Cross-Kernel End-to-End Integration Tests via `UnifiedScene`.
//!
//! Exercises the complete causal engine pipeline without dummy geometry or mock renderers:
//!   ConstructionIr -> ConstructionPlanner -> FormaSession (PolyMesh + LSCM UV unwrap)
//!   -> UnifiedScene -> RigSystem (DQS/rigid binding) -> SimulationWorld (Motion + KinematicChain)
//!   -> MaterialSystem (3D PBR/toon texture baking) -> RigRenderer (real GPU wgpu render) & GLB export.

use scene_core::unified_scene::UnifiedScene;
use scene_core::universal_construction::{
    BooleanOpKind, ComponentNode, ConstructionIr, GeometryIntent, ImageReferenceHints,
    MaterialSpec, PrimitiveKind, SemanticConstraint, SpatialRelation,
};
use render_gpu::camera::Camera3D;
use render_gpu::renderer::RigRenderer;
use glam::{Quat, Vec3};
use motion::{KinematicChain, KinematicJoint};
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

fn comp(
    id: &str,
    role: &str,
    parent: Option<&str>,
    geometry: GeometryIntent,
    placement: SpatialRelation,
    material: Option<&str>,
    rig_group: Option<&str>,
) -> ComponentNode {
    ComponentNode {
        id: id.into(),
        role: role.into(),
        parent: parent.map(str::to_string),
        geometry,
        modifiers: vec![],
        placement,
        material: material.map(str::to_string),
        rig_group: rig_group.map(str::to_string),
    }
}

fn max_vertex_delta(a: &render_gpu::mesh::MeshData, b: &render_gpu::mesh::MeshData) -> f32 {
    assert_eq!(a.vertices.len(), b.vertices.len());
    a.vertices
        .iter()
        .zip(b.vertices.iter())
        .map(|(va, vb)| {
            let dx = va.pos[0] - vb.pos[0];
            let dy = va.pos[1] - vb.pos[1];
            let dz = va.pos[2] - vb.pos[2];
            (dx * dx + dy * dy + dz * dz).sqrt()
        })
        .fold(0.0f32, f32::max)
}

fn count_non_bg_and_diff(rgba_a: &[u8], rgba_b: &[u8], bg: [u8; 3]) -> (usize, usize) {
    assert_eq!(rgba_a.len(), rgba_b.len());
    let mut non_bg = 0usize;
    let mut diff = 0usize;
    for (pa, pb) in rgba_a.chunks_exact(4).zip(rgba_b.chunks_exact(4)) {
        if (pa[0] as i32 - bg[0] as i32).abs()
            + (pa[1] as i32 - bg[1] as i32).abs()
            + (pa[2] as i32 - bg[2] as i32).abs()
            > 12
        {
            non_bg += 1;
        }
        if (pa[0] as i32 - pb[0] as i32).abs()
            + (pa[1] as i32 - pb[1] as i32).abs()
            + (pa[2] as i32 - pb[2] as i32).abs()
            > 8
        {
            diff += 1;
        }
    }
    (non_bg, diff)
}

#[test]
fn unified_character_pipeline_construction_forma_rig_motion_material_render() {
    let mut materials = BTreeMap::new();
    materials.insert("skin".into(), mat(0.95, 0.80, 0.72, 0.02, 0.55));
    materials.insert("tunic".into(), mat(0.24, 0.42, 0.78, 0.05, 0.70));
    materials.insert("cloak".into(), mat(0.75, 0.18, 0.24, 0.04, 0.75));
    materials.insert("crest_gold".into(), mat(0.92, 0.74, 0.22, 0.85, 0.28));

    let ir = ConstructionIr {
        object_id: "unified_character".into(),
        description: "Articulated character with head, torso, arms, legs, cloak, and crest".into(),
        unit: "m".into(),
        overall_bounds: Some([1.1, 0.6, 1.8]),
        reference_hints: Some(ImageReferenceHints {
            bilateral_symmetry: true,
            ..Default::default()
        }),
        materials,
        components: vec![
            comp(
                "leg_l",
                "leg",
                None,
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.09, 0.09, 0.72],
                    segments: Some(12),
                },
                SpatialRelation::Absolute {
                    position: [-0.14, 0.0, 0.36],
                },
                Some("tunic"),
                Some("leg_l"),
            ),
            comp(
                "leg_r",
                "leg",
                Some("leg_l"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.1, 0.1, 0.1],
                    segments: None,
                },
                SpatialRelation::SymmetricPair {
                    mirror_of: "leg_l".into(),
                    axis: "x".into(),
                },
                Some("tunic"),
                Some("leg_r"),
            ),
            comp(
                "torso",
                "body",
                Some("leg_l"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.20, 0.20, 0.56],
                    segments: Some(16),
                },
                SpatialRelation::FlushWith {
                    target: "leg_l".into(),
                    axis: "z".into(),
                    side: "max".into(),
                    gap: -0.02,
                    offset: [0.14, 0.0, 0.0],
                },
                Some("tunic"),
                Some("torso"),
            ),
            comp(
                "head",
                "head",
                Some("torso"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Sphere,
                    dims: [0.15, 0.15, 0.17],
                    segments: Some(16),
                },
                SpatialRelation::OnTopOf {
                    target: "torso".into(),
                    gap: 0.01,
                    xy_offset: [0.0, 0.0],
                },
                Some("skin"),
                Some("head"),
            ),
            comp(
                "crest",
                "accessory",
                Some("head"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cone { top_ratio: 0.2 },
                    dims: [0.06, 0.06, 0.14],
                    segments: Some(10),
                },
                SpatialRelation::OnTopOf {
                    target: "head".into(),
                    gap: -0.02,
                    xy_offset: [0.0, 0.0],
                },
                Some("crest_gold"),
                Some("head"),
            ),
            comp(
                "arm_l",
                "arm",
                Some("torso"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.065, 0.065, 0.50],
                    segments: Some(12),
                },
                SpatialRelation::FlushWith {
                    target: "torso".into(),
                    axis: "x".into(),
                    side: "min".into(),
                    gap: 0.0,
                    offset: [0.0, 0.0, 0.02],
                },
                Some("skin"),
                Some("arm_l"),
            ),
            comp(
                "arm_r",
                "arm",
                Some("arm_l"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.1, 0.1, 0.1],
                    segments: None,
                },
                SpatialRelation::SymmetricPair {
                    mirror_of: "arm_l".into(),
                    axis: "x".into(),
                },
                Some("skin"),
                Some("arm_r"),
            ),
            comp(
                "cloak",
                "clothing",
                Some("torso"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.44, 0.05, 0.62],
                    segments: None,
                },
                SpatialRelation::FlushWith {
                    target: "torso".into(),
                    axis: "y".into(),
                    side: "max".into(),
                    gap: 0.01,
                    offset: [0.0, 0.0, -0.06],
                },
                Some("cloak"),
                Some("cloak"),
            ),
        ],
        constraints: vec![
            SemanticConstraint::Grounded {
                part: "leg_l".into(),
                max_z_offset: 0.01,
            },
            SemanticConstraint::Symmetry {
                left: "leg_l".into(),
                right: "leg_r".into(),
                axis: "x".into(),
                tolerance: 0.01,
            },
            SemanticConstraint::Symmetry {
                left: "arm_l".into(),
                right: "arm_r".into(),
                axis: "x".into(),
                tolerance: 0.01,
            },
            SemanticConstraint::Contact {
                a: "torso".into(),
                b: "head".into(),
                max_gap: 0.02,
            },
        ],
    };

    let mut scene = UnifiedScene::from_construction_ir(&ir).expect("Construction -> Forma scene");
    let build = scene
        .construction_result
        .as_ref()
        .expect("construction result stored");
    assert_eq!(build.build_order.len(), 8);
    assert!(build.all_parts_passed, "all parts valid Forma geometry");
    assert!(
        build.all_constraints_passed,
        "constraints failed: {:?}",
        build.constraint_results
    );
    assert_eq!(build.rig_groups.get("crest").map(String::as_str), Some("head"));
    assert_eq!(scene.entities.len(), 8);

    let rig_script = r#"
        bone("root", parent=none, head=(0, 0, 0.0), tail=(0, 0, 0.68))
        bone("spine", parent="root", head=(0, 0, 0.68), tail=(0, 0, 1.24))
        bone("head", parent="spine", head=(0, 0, 1.24), tail=(0, 0, 1.65))
        bone("arm_l", parent="spine", head=(-0.26, 0, 1.18), tail=(-0.26, 0, 0.72))
        bone("arm_r", parent="spine", head=(0.26, 0, 1.18), tail=(0.26, 0, 0.72))
        bone("leg_l", parent="root", head=(-0.14, 0, 0.68), tail=(-0.14, 0, 0.0))
        bone("leg_r", parent="root", head=(0.14, 0, 0.68), tail=(0.14, 0, 0.0))
        bone("cloak", parent="spine", head=(0, 0.22, 1.20), tail=(0, 0.24, 0.58))

        bind_auto("torso", bones=["root", "spine"], falloff=2.2)
        bind_rigid("head", bone="head")
        bind_rigid("crest", bone="head")
        bind_auto("arm_l", bones=["arm_l"], falloff=2.5)
        bind_auto("arm_r", bones=["arm_r"], falloff=2.5)
        bind_auto("leg_l", bones=["leg_l"], falloff=2.5)
        bind_auto("leg_r", bones=["leg_r"], falloff=2.5)
        bind_auto("cloak", bones=["cloak", "spine"], falloff=2.2)
    "#;
    let rig_obs = scene.set_rig_script(rig_script).expect("Rig-Lang binding");
    assert_eq!(rig_obs.bone_count, 8);
    assert_eq!(rig_obs.binding_count, 8);

    let motion_json = serde_json::json!({
        "schema": "aetheria.universal-motion/v1",
        "schemaVersion": 1,
        "fps": 24,
        "duration": 1.0,
        "objects": [
            { "id": "arm_l", "domain": "object", "kind": "prop" },
            { "id": "cloak", "domain": "object", "kind": "cloth" }
        ],
        "timeline": [
            {
                "id": "swing_arm_l",
                "targetId": "arm_l",
                "domain": "object",
                "t": [0.0, 1.0],
                "action": { "name": "rotate", "params": { "vec": [70.0, 0.0, 0.0] } }
            },
            {
                "id": "billow_cloak",
                "targetId": "cloak",
                "domain": "object",
                "t": [0.0, 1.0],
                "action": { "name": "rotate", "params": { "vec": [-25.0, 0.0, 0.0] } }
            }
        ]
    });
    let frames = scene
        .set_motion_doc(&motion_json.to_string(), 1.0)
        .expect("Motion bake");
    assert!(frames >= 24);

    let material_doc = serde_json::json!({
        "version": 1,
        "materials": {
            "cloak_mat": { "preset": "draped_weave", "params": { "base_color": [0.52, 0.03, 0.05] } },
            "gold_mat": { "preset": "anisotropic_alloy", "params": { "base_color": [0.85, 0.52, 0.04] } },
            "body_mat": { "preset": "matte_subsurface", "params": { "base_color": [0.88, 0.62, 0.50] } }
        },
        "bindings": [
            { "select": { "part": "cloak" }, "material": "cloak_mat" },
            { "select": { "part": "crest" }, "material": "gold_mat" },
            { "select": { "group": "head" }, "material": "body_mat" },
            { "select": { "part": "torso" }, "material": "body_mat" }
        ]
    });
    scene
        .set_material_doc(&material_doc.to_string())
        .expect("Material doc parse");
    let baked_count = scene.bake_materials().expect("Material Core baking");
    assert!(baked_count >= 4, "expected >=4 baked parts, got {baked_count}");

    let frame_t0 = scene.evaluate_at(0.0).expect("evaluate t=0.0");
    let frame_t1 = scene.evaluate_at(0.5).expect("evaluate t=0.5");
    assert!(frame_t1.motion_applied_bones.contains(&"arm_l".to_string()));
    assert!(frame_t1.motion_applied_bones.contains(&"cloak".to_string()));

    let arm0 = &frame_t0.parts["arm_l"].mesh_data;
    let arm1 = &frame_t1.parts["arm_l"].mesh_data;
    let delta_arm = max_vertex_delta(arm0, arm1);
    assert!(
        delta_arm > 0.05,
        "Motion must deform arm_l via Rig DQS skinning, delta={delta_arm}"
    );

    // Verify UV + Tangent preservation on baked skinned part (`cloak`).
    let cloak1 = &frame_t1.parts["cloak"].mesh_data;
    let has_non_zero_uv = cloak1
        .vertices
        .iter()
        .any(|v| v.uv[0].abs() > 1e-4 || v.uv[1].abs() > 1e-4);
    let has_unit_tangent = cloak1.vertices.iter().all(|v| {
        let len2 = v.tangent[0] * v.tangent[0]
            + v.tangent[1] * v.tangent[1]
            + v.tangent[2] * v.tangent[2];
        (len2 - 1.0).abs() < 0.05 && v.tangent[3].abs() > 0.5
    });
    assert!(has_non_zero_uv, "skinned cloak lost LSCM UVs");
    assert!(has_unit_tangent, "skinned cloak lost orthogonal tangents");

    // Verify exported GLB carries skin, UV, tangent, and material definitions.
    let glb = scene.export_glb_bytes().expect("GLB export");
    assert_eq!(&glb[0..4], b"glTF");
    let glb_text = String::from_utf8_lossy(&glb);
    assert!(glb_text.contains("\"skins\""));
    assert!(glb_text.contains("TEXCOORD_0"));
    assert!(glb_text.contains("TANGENT"));
    assert!(glb_text.contains("\"materials\""));

    // Verify real GPU rendering produces non-blank frames that respond visibly to Motion.
    let mut renderer = RigRenderer::new().expect("headless wgpu RigRenderer");
    let cam = Camera3D {
        eye: Vec3::new(0.95, 1.05, 2.35),
        target: Vec3::new(0.0, 0.85, 0.0),
        ..Camera3D::default()
    };
    let bg = [0.06, 0.08, 0.12, 1.0];
    let light = Vec3::new(0.45, 0.8, 0.55).normalize();
    let (_, rgba_t0) = scene
        .render_frame_rgba(&mut renderer, 128, 128, &cam, 0.0, bg, light)
        .expect("GPU render t=0");
    let (_, rgba_t1) = scene
        .render_frame_rgba(&mut renderer, 128, 128, &cam, 0.5, bg, light)
        .expect("GPU render t=0.5");

    let (non_bg, diff) = count_non_bg_and_diff(&rgba_t0, &rgba_t1, [15, 20, 31]);
    assert!(non_bg > 250, "character GPU render appears blank (non_bg={non_bg})");
    assert!(
        diff > 40,
        "GPU rendered pixels did not change between t=0 and t=0.5 (diff={diff})"
    );
}

#[test]
fn unified_mechanical_pipeline_construction_forma_motion_material_render() {
    let mut materials = BTreeMap::new();
    materials.insert("chassis".into(), mat(0.26, 0.30, 0.36, 0.72, 0.38));
    materials.insert("boom_yellow".into(), mat(0.92, 0.68, 0.12, 0.35, 0.34));
    materials.insert("chrome".into(), mat(0.84, 0.86, 0.90, 0.95, 0.18));

    let ir = ConstructionIr {
        object_id: "mechanical_turret_crane".into(),
        description: "Multi-component industrial crane with boolean turret housing, boom arm, and piston".into(),
        unit: "m".into(),
        overall_bounds: Some([1.4, 0.8, 1.4]),
        reference_hints: None,
        materials,
        components: vec![
            comp(
                "base_pedestal",
                "base",
                None,
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.34, 0.34, 0.24],
                    segments: Some(18),
                },
                SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.12],
                },
                Some("chassis"),
                Some("base_joint"),
            ),
            comp(
                "turret_housing",
                "turret",
                Some("base_pedestal"),
                GeometryIntent::BooleanCombine {
                    op: BooleanOpKind::Subtract,
                    base: Box::new(GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Box,
                        dims: [0.46, 0.42, 0.30],
                        segments: None,
                    }),
                    tool: Box::new(GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Cylinder,
                        dims: [0.11, 0.11, 0.40],
                        segments: Some(16),
                    }),
                    tool_offset: [0.0, 0.0, 0.0],
                },
                SpatialRelation::OnTopOf {
                    target: "base_pedestal".into(),
                    gap: 0.0,
                    xy_offset: [0.0, 0.0],
                },
                Some("boom_yellow"),
                Some("turret_yaw"),
            ),
            comp(
                "boom_arm",
                "boom",
                Some("turret_housing"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.76, 0.14, 0.14],
                    segments: None,
                },
                SpatialRelation::FlushWith {
                    target: "turret_housing".into(),
                    axis: "x".into(),
                    side: "max".into(),
                    gap: -0.04,
                    offset: [0.0, 0.0, 0.06],
                },
                Some("boom_yellow"),
                Some("boom_pitch"),
            ),
            comp(
                "piston_rod",
                "actuator",
                Some("boom_arm"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.05, 0.05, 0.34],
                    segments: Some(12),
                },
                SpatialRelation::RelativeTo {
                    target: "boom_arm".into(),
                    offset: [0.0, 0.0, -0.18],
                },
                Some("chrome"),
                Some("piston_joint"),
            ),
        ],
        constraints: vec![
            SemanticConstraint::Grounded {
                part: "base_pedestal".into(),
                max_z_offset: 0.01,
            },
            SemanticConstraint::Contact {
                a: "base_pedestal".into(),
                b: "turret_housing".into(),
                max_gap: 0.01,
            },
            SemanticConstraint::Contact {
                a: "turret_housing".into(),
                b: "boom_arm".into(),
                max_gap: 0.02,
            },
        ],
    };

    let mut scene = UnifiedScene::from_construction_ir(&ir).expect("Mechanical IR -> Forma");
    let build = scene.construction_result.as_ref().unwrap();
    assert_eq!(build.build_order.len(), 4);
    assert!(build.all_parts_passed);
    assert!(build.all_constraints_passed);

    let rig_script = r#"
        bone("base_joint", parent=none, head=(0, 0, 0.0), tail=(0, 0, 0.24))
        bone("turret_yaw", parent="base_joint", head=(0, 0, 0.24), tail=(0, 0, 0.54))
        bone("boom_pitch", parent="turret_yaw", head=(0.19, 0, 0.45), tail=(0.95, 0, 0.45))
        bone("piston_joint", parent="boom_pitch", head=(0.55, 0, 0.25), tail=(0.55, 0, 0.42))

        bind_rigid("base_pedestal", bone="base_joint")
        bind_rigid("turret_housing", bone="turret_yaw")
        bind_rigid("boom_arm", bone="boom_pitch")
        bind_rigid("piston_rod", bone="piston_joint")
    "#;
    let rig_obs = scene.set_rig_script(rig_script).expect("Mechanical Rig");
    assert_eq!(rig_obs.bone_count, 4);
    assert_eq!(rig_obs.binding_count, 4);

    let motion_json = serde_json::json!({
        "schema": "aetheria.universal-motion/v1",
        "schemaVersion": 1,
        "fps": 24,
        "duration": 1.0,
        "objects": [
            { "id": "turret_yaw", "domain": "object", "kind": "turret" }
        ],
        "timeline": [
            {
                "id": "yaw_sweep",
                "targetId": "turret_yaw",
                "domain": "object",
                "t": [0.0, 1.0],
                "action": { "name": "rotate", "params": { "vec": [0.0, 0.0, 60.0] } }
            }
        ]
    });
    scene
        .set_motion_doc(&motion_json.to_string(), 1.0)
        .expect("Mechanical Motion compile");

    // Also attach an articulated KinematicChain evaluated by `SimulationWorld::step_fixed` (`F7`).
    if let Some(ref mut world) = scene.motion {
        world.add_chain(
            "boom_ik",
            KinematicChain {
                root_pos: Vec3::ZERO,
                root_rot: Quat::IDENTITY,
                joints: vec![KinematicJoint {
                    name: "boom_pitch".into(),
                    length: 0.76,
                    local_rot: Quat::IDENTITY,
                    max_bend_rad: 1.5,
                }],
            },
        );
        world.set_chain_target("boom_ik", Vec3::new(0.60, 0.0, 0.45));
        world.bake(1.0);
    }

    let material_doc = serde_json::json!({
        "version": 1,
        "materials": {
            "industrial_alloy": { "preset": "anisotropic_alloy", "params": { "base_color": [0.85, 0.45, 0.02] } },
            "dark_steel": { "preset": "anisotropic_alloy", "params": { "base_color": [0.12, 0.14, 0.18] } }
        },
        "bindings": [
            { "select": { "part": "turret_housing" }, "material": "industrial_alloy" },
            { "select": { "part": "boom_arm" }, "material": "industrial_alloy" },
            { "select": { "part": "base_pedestal" }, "material": "dark_steel" },
            { "select": { "part": "piston_rod" }, "material": "dark_steel" }
        ]
    });
    scene
        .set_material_doc(&material_doc.to_string())
        .expect("Mechanical material doc");
    let baked = scene.bake_materials().expect("Mechanical material bake");
    assert_eq!(baked, 4);

    let frame_0 = scene.evaluate_at(0.0).expect("mech t=0");
    let frame_1 = scene.evaluate_at(0.5).expect("mech t=0.5");
    assert!(frame_1.motion_applied_bones.contains(&"turret_yaw".to_string()));
    assert!(frame_1.motion_applied_bones.contains(&"boom_pitch".to_string()));

    let delta_boom = max_vertex_delta(
        &frame_0.parts["boom_arm"].mesh_data,
        &frame_1.parts["boom_arm"].mesh_data,
    );
    assert!(
        delta_boom > 0.05,
        "Turret yaw + KinematicChain must move boom_arm, delta={delta_boom}"
    );

    let mut renderer = RigRenderer::new().expect("headless wgpu RigRenderer");
    let cam = Camera3D {
        eye: Vec3::new(1.35, 1.10, 1.85),
        target: Vec3::new(0.25, 0.40, 0.0),
        ..Camera3D::default()
    };
    let bg = [0.07, 0.09, 0.13, 1.0];
    let light = Vec3::new(0.5, 0.85, 0.45).normalize();
    let (_, rgba_0) = scene
        .render_frame_rgba(&mut renderer, 128, 128, &cam, 0.0, bg, light)
        .expect("mech GPU render t=0");
    let (_, rgba_1) = scene
        .render_frame_rgba(&mut renderer, 128, 128, &cam, 0.5, bg, light)
        .expect("mech GPU render t=0.5");

    let (non_bg, diff) = count_non_bg_and_diff(&rgba_0, &rgba_1, [18, 23, 33]);
    assert!(non_bg > 250, "mechanical GPU render appears blank (non_bg={non_bg})");
    assert!(
        diff > 40,
        "mechanical GPU pixels did not change across motion (diff={diff})"
    );
}

#[test]
fn fase5_modifier_strokefx_shapekey_brush_sequencer_compositor_wiring() {
    use geometry::modifiers::{ModifierEntry, ModifierKind};
    use geometry::stroke_fx::StrokePoint;
    use rigging::shapekeys::{PoseCorrectiveDriver, ShapeKeyBank, ShapeKeyDelta};
    use scene_core::compositor::CompositorStack;
    use scene_core::sequencer::{ShotCameraKey, ShotClip, ShotSequencer, ShotTransition};
    use scene_core::universal_construction::ModifierOp;
    use scene_core::video_export::{
        extract_audio_lipsync_rms, render_sequenced_frame_rgba, AudioTrackSpec,
    };

    let mut mats = BTreeMap::new();
    mats.insert("base".into(), mat(0.75, 0.72, 0.70, 0.05, 0.50));
    mats.insert("fx".into(), mat(0.95, 0.90, 0.40, 0.0, 0.25));

    let ir = ConstructionIr {
        object_id: "fase5_hero".into(),
        description: "Fase 5 wiring test".into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials: mats,
        components: vec![
            ComponentNode {
                id: "torso".into(),
                role: "body".into(),
                parent: None,
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.30, 0.22, 0.40],
                    segments: None,
                },
                modifiers: vec![ModifierOp::Stack {
                    modifiers: vec![ModifierEntry {
                        id: "subsurf_1".into(),
                        enabled: true,
                        kind: ModifierKind::Subsurf {
                            levels: 1,
                            crease_sharp: false,
                            creases: Vec::new(),
                            render_levels: None,
                            adaptive: false,
                            subdivision_type: Default::default(),
                            use_limit_surface: true,
                            use_creases: true,
                            boundary_smooth: Default::default(),
                            uv_smooth: Default::default(),
                            quality: 3,
                            vertex_creases: Vec::new(),
                            dicing_rate: 1.0,
                        },
                    }],
                }],
                placement: SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.2],
                },
                material: Some("base".into()),
                rig_group: Some("spine".into()),
            },
            ComponentNode {
                id: "slash_fx".into(),
                role: "fx".into(),
                parent: None,
                geometry: GeometryIntent::SlashArc {
                    origin: [0.0, 0.0, 0.3],
                    radius: 0.45,
                    start_deg: -35.0,
                    end_deg: 55.0,
                    max_width: 0.06,
                    segments: Some(12),
                    color: Some([1.0, 0.95, 0.5, 1.0]),
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.0],
                },
                material: Some("fx".into()),
                rig_group: None,
            },
            ComponentNode {
                id: "ribbon_fx".into(),
                role: "fx".into(),
                parent: None,
                geometry: GeometryIntent::AnimeStroke {
                    points: vec![
                        StrokePoint {
                            pos: [-0.3, 0.0, 0.5],
                            radius: 0.02,
                        },
                        StrokePoint {
                            pos: [0.0, 0.1, 0.7],
                            radius: 0.035,
                        },
                        StrokePoint {
                            pos: [0.3, 0.0, 0.5],
                            radius: 0.015,
                        },
                    ],
                    radial_sides: Some(5),
                    color: Some([0.4, 0.85, 1.0, 1.0]),
                    emissive: Some([0.2, 0.6, 0.9]),
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.0],
                },
                material: Some("fx".into()),
                rig_group: None,
            },
        ],
        constraints: vec![],
    };

    let mut scene = UnifiedScene::from_construction_ir(&ir).expect("build fase5 scene");
    // 1. ModifierStack non-destructive evaluation produces subdivided mesh vs raw box (6 faces)
    let raw_torso = scene.session.get_poly_part("torso").expect("raw torso");
    let eff_torso = scene.effective_poly_part("torso").expect("effective torso");
    assert!(
        eff_torso.faces.len() > raw_torso.faces.len(),
        "ModifierStack subsurf must increase effective face count ({} > {})",
        eff_torso.faces.len(),
        raw_torso.faces.len()
    );
    assert!(scene.entities.contains_key("slash_fx"));
    assert!(scene.entities.contains_key("ribbon_fx"));

    // 2. Rig + ShapeKeyBank (PoseCorrectiveDriver + RMS lip-sync)
    let rig_script = r#"
        bone("spine", parent=none, head=(0, 0, 0.0), tail=(0, 0, 0.4))
        bone("jaw", parent="spine", head=(0, 0, 0.35), tail=(0, 0.08, 0.35))
        bind_rigid("torso", bone="spine")
    "#;
    scene.set_rig_script(rig_script).expect("set rig");

    let mut sk = ShapeKeyBank::new();
    sk.insert_target(
        "jaw_open",
        vec![ShapeKeyDelta {
            vertex_index: 0,
            offset: [0.0, 0.0, -0.05],
        }],
    );
    sk.insert_target(
        "spine_puff",
        vec![ShapeKeyDelta {
            vertex_index: 1,
            offset: [0.04, 0.0, 0.0],
        }],
    );
    sk.pose_drivers.push(PoseCorrectiveDriver {
        shape_key: "spine_puff".into(),
        bone_name: "spine".into(),
        secondary_bone_name: None,
        start_angle_deg: 10.0,
        full_angle_deg: 60.0,
    });
    if let Some(ref mut rig) = scene.rig {
        rig.shape_keys.insert("torso".into(), sk);
    }
    scene.set_lipsync_rms_track(vec![(0.0, 0.0), (0.5, 0.9)], 0.25);
    scene.set_bone_keyframes(vec![scene_core::unified_scene::BoneKeyframe {
        time_s: 0.5,
        bone: "spine".into(),
        rotation_deg: [45.0, 0.0, 0.0],
        position_offset: None,
        ease: None,
    }]);

    let f0 = scene.evaluate_at(0.0).expect("eval t=0");
    let f1 = scene.evaluate_at(0.5).expect("eval t=0.5");
    let d_sk = max_vertex_delta(&f0.parts["torso"].mesh_data, &f1.parts["torso"].mesh_data);
    assert!(
        d_sk > 0.02,
        "ShapeKeyBank pose driver + RMS lip-sync must deform torso mesh, delta={d_sk}"
    );
    // Verify ShapeKeyBank applies to PolyMesh Z-up vertices pre-skinning (all face-corners sharing a vertex shift identically, no seams torn)
    let rest_poly = scene.effective_poly_part("torso").unwrap();
    let v1_zup = rest_poly.verts[1];
    let v1_yup = scene_core::bridges::forma_bridge::z_up_to_y_up(v1_zup);
    if let Some(ref mut rig) = scene.rig {
        if let Some(bank) = rig.shape_keys.get_mut("torso") {
            bank.pose_drivers.clear();
            bank.set_weight("spine_puff", 1.0);
        }
    }
    scene.bone_keyframes.clear();
    scene.lipsync_rms_track.clear();
    let f_sk_only = scene.evaluate_at(0.0).expect("eval rest + explicit shape key");
    let shifted_corners: Vec<[f32; 3]> = f_sk_only.parts["torso"]
        .mesh_data
        .vertices
        .iter()
        .filter(|v| (v.pos[1] - v1_yup[1]).abs() < 1e-4 && (v.pos[2] - v1_yup[2]).abs() < 1e-4)
        .map(|v| v.pos)
        .collect();
    assert!(
        shifted_corners.iter().any(|p| (p[0] - (v1_yup[0] + 0.04)).abs() < 1e-3),
        "ShapeKeyBank must shift PolyMesh Z-up vertex pre-skinning so face-corners stay welded"
    );

    // 3. Viewport brush tools (sculpt, weight_paint, texture_paint)
    let before_v0 = scene.session.get_poly_part("torso").unwrap().verts[0];
    scene
        .apply_viewport_brush(
            "torso",
            "sculpt",
            [before_v0.x as f32, before_v0.z as f32, -before_v0.y as f32],
            0.25,
            0.8,
            None,
            Some("inflate"),
            None,
        )
        .expect("sculpt brush");
    let after_v0 = scene.session.get_poly_part("torso").unwrap().verts[0];
    assert!(
        (after_v0 - before_v0).len() > 1e-4,
        "sculpt brush must displace vertices inside radius"
    );

    scene
        .apply_viewport_brush(
            "torso",
            "weight_paint",
            [after_v0.x as f32, after_v0.z as f32, -after_v0.y as f32],
            0.30,
            0.9,
            None,
            None,
            Some("jaw"),
        )
        .expect("weight paint brush");
    scene
        .apply_viewport_brush(
            "torso",
            "texture_paint",
            [after_v0.x as f32, after_v0.z as f32, -after_v0.y as f32],
            0.30,
            0.9,
            Some([0.9, 0.2, 0.1]),
            None,
            None,
        )
        .expect("texture paint brush");
    assert!(
        scene.baked_materials.contains_key("torso"),
        "texture_paint must populate baked_materials entry"
    );

    // 4. ShotSequencer + CompositorStack wired into render_sequenced_frame_rgba & render_frame_with_backend
    let mut renderer = RigRenderer::new().expect("headless wgpu RigRenderer");
    let seq = ShotSequencer {
        shots: vec![
            ShotClip {
                id: "wide".into(),
                duration_s: 0.6,
                camera_start: ShotCameraKey {
                    eye: [0.0, 0.4, 2.0],
                    target: [0.0, 0.2, 0.0],
                    fov_deg: 40.0,
                },
                camera_end: None,
                transition_out: ShotTransition::CrossDissolve { duration_s: 0.2 },
                scene_time_offset_s: 0.0,
                ..Default::default()
            },
            ShotClip {
                id: "close".into(),
                duration_s: 0.6,
                camera_start: ShotCameraKey {
                    eye: [0.6, 0.3, 1.2],
                    target: [0.0, 0.2, 0.0],
                    fov_deg: 35.0,
                },
                camera_end: None,
                transition_out: ShotTransition::Cut,
                scene_time_offset_s: 0.1,
                ..Default::default()
            },
        ],
    };
    let comp = CompositorStack::anime_film_default();
    let rgba_raw = render_sequenced_frame_rgba(
        &mut scene,
        Some(&mut renderer),
        &seq,
        None,
        96,
        96,
        scene_core::unified_scene::RenderBackend::AetheriaWgpu,
        0.55,
        [0.08, 0.10, 0.14, 1.0],
        Vec3::new(0.4, 0.8, 0.5).normalize(),
    )
    .expect("sequenced render without compositor");
    let rgba_comp = render_sequenced_frame_rgba(
        &mut scene,
        Some(&mut renderer),
        &seq,
        Some(&comp),
        96,
        96,
        scene_core::unified_scene::RenderBackend::AetheriaWgpu,
        0.55,
        [0.08, 0.10, 0.14, 1.0],
        Vec3::new(0.4, 0.8, 0.5).normalize(),
    )
    .expect("sequenced render with compositor");
    assert_eq!(rgba_raw.len(), 96 * 96 * 4);
    assert_ne!(
        rgba_raw, rgba_comp,
        "CompositorStack must alter sequenced output pixels"
    );

    // 5. Audio lip-sync RMS extractor (.levels.json)
    let tmp_dir = std::env::temp_dir().join(format!("aetheria_fase5_rms_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let wav_stub = tmp_dir.join("vo.wav");
    let levels_path = tmp_dir.join("vo.levels.json");
    std::fs::write(&wav_stub, b"").unwrap();
    std::fs::write(&levels_path, r#"{"fps":10,"levels":[0.0,0.4,0.85,0.2]}"#).unwrap();
    let rms = extract_audio_lipsync_rms(&[AudioTrackSpec {
        path: wav_stub,
        start_s: 0.5,
        volume: 1.0,
        ..Default::default()
    }]);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    assert_eq!(rms.len(), 4);
    assert!((rms[2].0 - 0.7).abs() < 1e-4);
    assert!((rms[2].1 - 0.85).abs() < 1e-4);
}

#[test]
fn headless_lookdev_particles_visemes_and_material_tracks_execute_end_to_end() {
    use render_gpu::camera::Camera3D;
    use render_gpu::renderer::RigRenderer;
    use render_gpu::schema::{GpuExtraLight, GpuLightKind, NprV3Settings};

    let mut scene = scene_core::demo_fixtures::build_canonical_humanoid_fixture("lookdev_e2e")
        .expect("canonical humanoid fixture");
    scene.set_viseme_track(vec![(0.0, "rest".into(), 0.0), (0.5, "A".into(), 0.9)]);
    scene.add_material_keyframe("torso", "metallic", 0.0, 0.1);
    scene.add_material_keyframe("torso", "metallic", 1.0, 0.9);

    let f0 = scene.evaluate_at(0.0).expect("eval 0");
    let f1 = scene.evaluate_at(1.0).expect("eval 1");
    assert!((f0.parts["torso"].metallic - 0.1).abs() < 1e-4);
    assert!((f1.parts["torso"].metallic - 0.9).abs() < 1e-4);

    let eid = motion::available_emitter_ids().into_iter().next().expect("emitter preset");
    let spec = motion::load_emitter_preset(&eid).expect("emitter spec").clone();
    scene.add_particle_emitter("fx_sparks", [0.0, 1.0, 0.2], spec, 1.0);

    let mut fx = NprV3Settings::default();
    fx.extra_lights = vec![GpuExtraLight {
        kind: GpuLightKind::Point,
        position: [-1.0, 1.2, 1.2],
        direction: [0.0, -1.0, 0.0],
        color: [1.0, 0.45, 0.15],
        intensity: 1.8,
        range: 6.0,
        spot_inner_cos: 0.92,
        spot_outer_cos: 0.78,
        ..Default::default()
    }];
    fx.ssao_strength = 0.6;
    fx.bloom_strength = 0.35;
    fx.agx_tonemap = true;
    scene.set_lookdev_settings(fx);

    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    let cam = Camera3D {
        eye: Vec3::new(0.0, 1.0, 2.8),
        target: Vec3::new(0.0, 0.9, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let (_, rgba) = scene
        .render_frame_rgba(
            &mut renderer,
            128,
            128,
            &cam,
            0.35,
            [0.08, 0.10, 0.14, 1.0],
            Vec3::new(0.4, 0.8, 0.5).normalize(),
        )
        .expect("render with lookdev + particles");
    assert_eq!(rgba.len(), 128 * 128 * 4);
}


