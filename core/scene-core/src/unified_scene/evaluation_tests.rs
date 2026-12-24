use super::*;
use render_gpu::mesh::Vertex;

#[test]
fn parbone_transform_moves_vertices_with_bone_delta() {
    let mut md = MeshData {
        vertices: vec![Vertex {
            pos: [1.0, 0.0, 0.0],
            normal: [1.0, 0.0, 0.0],
            smooth_normal: [1.0, 0.0, 0.0],
            uv: [0.0, 0.0],
            tangent: [0.0, 0.0, 0.0, 1.0],
        }],
        indices: Vec::new(),
    };
    let pose = BoneWorldPose {
        world_head: Vec3::ZERO,
        world_tail: Vec3::Y,
        world_rot: glam::Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2),
        skin_mat: Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2),
    };
    apply_parbone_transform(&mut md, &pose);
    let p = Vec3::from_array(md.vertices[0].pos);
    assert!((p - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6, "pos {p:?}");
    let n = Vec3::from_array(md.vertices[0].normal);
    assert!((n - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6, "normal {n:?}");
}

#[test]
fn gp_subframe_f64_interpolates_layer_props_and_motion_blur_rig_poses() {
    use crate::grease_pencil::{
        GpInfluence, GpLayer, GpLayerProps, GpModifier, GpModifierEntry,
        GpMotionBlurSettings, GpPoint, GpStroke, GreasePencilDatablock, GP_DEFAULT_FPS,
    };

    let mut scene = UnifiedScene::from_forma_script(
        "gp_mb_subframe",
        Some("a = box(0.2, 0.2, 0.2)"),
    )
    .expect("scene");
    let mut rig = RigSystem::new();
    rig.skeleton
        .add_bone(rigging::RigBone::new("root", None, Vec3::ZERO, Vec3::Z))
        .unwrap();
    scene.rig = Some(rig);
    scene.set_bone_keyframes(vec![
        BoneKeyframe {
            bone: "root".to_string(),
            time_s: 0.0,
            rotation_deg: [0.0; 3],
            position_offset: Some([0.0, 0.0, 0.0]),
            ease: Some("linear".to_string()),
        },
        BoneKeyframe {
            bone: "root".to_string(),
            time_s: 2.0 / GP_DEFAULT_FPS,
            rotation_deg: [0.0; 3],
            position_offset: Some([4.0, 0.0, 0.0]),
            ease: Some("linear".to_string()),
        },
    ]);

    let mut bone_names = Vec::new();
    let p0 = GpPoint::new(0.0, 0.0, 0.0)
        .with_bone_weights(&mut bone_names, &[("root".to_string(), 1.0)]);
    let p1 = GpPoint::new(0.0, 1.0, 0.0)
        .with_bone_weights(&mut bone_names, &[("root".to_string(), 1.0)]);
    let mut ink = GpLayer::new("ink");
    ink.pass_index = 3;
    ink.add_stroke(0, GpStroke::new(vec![p0, p1]));
    ink.set_layer_props(
        0,
        GpLayerProps {
            translation: [0.0, 0.0, 0.0],
            rotation_deg: 0.0,
            scale: [1.0, 1.0, 1.0],
            opacity: 1.0,
        },
    );
    ink.add_stroke(2, GpStroke::new(vec![p0, p1]));
    ink.set_layer_props(
        2,
        GpLayerProps {
            translation: [2.0, 0.0, 0.0],
            rotation_deg: 90.0,
            scale: [3.0, 3.0, 3.0],
            opacity: 0.2,
        },
    );

    let mut db = GreasePencilDatablock::new("hero");
    db.bone_names = bone_names;
    db.modifier_stack.modifiers.push(GpModifierEntry {
        modifier: GpModifier::Armature {
            invert_vertex_group: false,
            use_bone_envelopes: false,
            preserve_volume: false,
        },
        influence: GpInfluence {
            layer_pass: Some(3),
            ..Default::default()
        },
    });
    db.add_layer(ink);
    scene.register_grease_pencil(db);

    let half = scene
        .evaluate_at(0.5 / GP_DEFAULT_FPS)
        .expect("fractional frame");
    assert_eq!(half.gp_strokes.len(), 1);
    let ev = &half.gp_strokes[0];
    assert!((ev.props.translation[0] - 0.5).abs() < 1e-4, "tr {:?}", ev.props.translation);
    assert!((ev.props.rotation_deg - 22.5).abs() < 1e-4, "rot {}", ev.props.rotation_deg);
    assert!((ev.props.scale[0] - 1.5).abs() < 1e-4, "scale {:?}", ev.props.scale);
    assert!((ev.props.opacity - 0.8).abs() < 1e-4, "opacity {}", ev.props.opacity);
    assert!(
        (ev.stroke.points[0].co[0] - 1.0).abs() < 1e-4,
        "inline Armature modifier at t=0.5/24 must deform x=1.0, got {:?}",
        ev.stroke.points[0].co
    );

    if let Some(d) = scene.grease_pencil_datablocks.get_mut("hero") {
        d.motion_blur = GpMotionBlurSettings {
            enabled: true,
            shutter_frames: 2.0,
            steps: 3,
        };
    }
    scene.depsgraph.mark_pose_dirty();
    scene.datablocks.invalidate_frames();
    let mb = scene
        .evaluate_at(1.0 / GP_DEFAULT_FPS)
        .expect("motion blur frame");
    assert_eq!(mb.gp_strokes.len(), 3);
    let mut xs: Vec<f32> = mb.gp_strokes.iter().map(|s| s.stroke.points[0].co[0]).collect();
    xs.sort_by(|a, b| a.total_cmp(b));
    assert!(
        (xs[0] - 0.0).abs() < 1e-4 && (xs[1] - 2.0).abs() < 1e-4 && (xs[2] - 4.0).abs() < 1e-4,
        "sub-frame rig poses must vary across shutter steps: {xs:?}"
    );
}

#[test]
fn gp_onion_skin_respects_per_layer_toggle_subframe_poses_and_keyframe_filter_all_modes() {
    use crate::grease_pencil::{
        GpKeyframeType, GpLayer, GpOnionMode, GpOnionSettings, GpPoint, GpStroke,
        GreasePencilDatablock, GP_DEFAULT_FPS,
    };

    let mut scene = UnifiedScene::from_forma_script(
        "gp_onion_m6",
        Some("a = box(0.2, 0.2, 0.2)"),
    )
    .expect("scene");
    let mut rig = RigSystem::new();
    rig.skeleton
        .add_bone(rigging::RigBone::new("root", None, Vec3::ZERO, Vec3::Z))
        .unwrap();
    scene.rig = Some(rig);
    scene.set_bone_keyframes(vec![
        BoneKeyframe {
            bone: "root".to_string(),
            time_s: 0.0,
            rotation_deg: [0.0; 3],
            position_offset: Some([0.0, 0.0, 0.0]),
            ease: Some("linear".to_string()),
        },
        BoneKeyframe {
            bone: "root".to_string(),
            time_s: 4.0 / GP_DEFAULT_FPS,
            rotation_deg: [0.0; 3],
            position_offset: Some([4.0, 0.0, 0.0]),
            ease: Some("linear".to_string()),
        },
    ]);

    let mut bone_names = Vec::new();
    let p0 = GpPoint::new(0.0, 0.0, 0.0)
        .with_bone_weights(&mut bone_names, &[("root".to_string(), 1.0)]);
    let p1 = GpPoint::new(0.0, 1.0, 0.0)
        .with_bone_weights(&mut bone_names, &[("root".to_string(), 1.0)]);

    let mut ink = GpLayer::new("ink");
    ink.use_onion_skinning = true;
    ink.add_stroke(0, GpStroke::new(vec![p0, p1]));
    ink.add_stroke(2, GpStroke::new(vec![p0, p1]));
    ink.add_stroke(4, GpStroke::new(vec![p0, p1]));
    ink.set_frames_type(&[2], GpKeyframeType::Extreme);

    let mut sketch = GpLayer::new("sketch");
    sketch.use_onion_skinning = false;
    sketch.add_stroke(0, GpStroke::new(vec![p0, p1]));
    sketch.add_stroke(2, GpStroke::new(vec![p0, p1]));
    sketch.add_stroke(4, GpStroke::new(vec![p0, p1]));
    sketch.set_frames_type(&[0, 2, 4], GpKeyframeType::Extreme);

    let mut db = GreasePencilDatablock::new("hero");
    db.armature_entity = Some("hero_obj".to_string());
    db.bone_names = bone_names;
    db.onion = GpOnionSettings {
        enabled: true,
        mode: GpOnionMode::Absolute,
        num_before: 2,
        num_after: 0,
        frame_step: 2,
        keyframe_type_filter: Some(GpKeyframeType::Extreme),
        selected_frames: vec![0, 2],
        ..Default::default()
    };
    db.add_layer(ink);
    db.add_layer(sketch);
    scene.register_grease_pencil(db);

    for mode in [GpOnionMode::Absolute, GpOnionMode::Relative, GpOnionMode::Selected] {
        scene.grease_pencil_datablocks.get_mut("hero").unwrap().onion.mode = mode;
        let ghosts = scene.evaluate_onion_skin_at_frame(4, &BTreeMap::new());
        assert_eq!(
            ghosts.len(),
            1,
            "mode {mode:?}: only layer 0 frame 2 (Extreme, use_onion_skinning=true) must emit"
        );
        assert_eq!(ghosts[0].layer_index, 0);
        assert!((ghosts[0].onion_fade.unwrap() - 0.5).abs() < 1e-6);
        assert!(
            (ghosts[0].stroke.points[0].co[0] - 2.0).abs() < 1e-4,
            "mode {mode:?}: ghost frame 2 must sample bone pose at t=2/24 (x=2.0), got {:?}",
            ghosts[0].stroke.points[0].co
        );
    }
}

#[test]
fn gp_parameters_applies_db_layer_material_and_modifier_paths() {
    use crate::grease_pencil::{
        GpInfluence, GpLayer, GpModifier, GpModifierEntry, GpPoint, GpStroke,
        GreasePencilDatablock,
    };

    let mut scene = UnifiedScene::from_forma_script(
        "gp_params_m6",
        Some("a = box(0.2, 0.2, 0.2)"),
    )
    .expect("scene");
    let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
    p0.radius = 0.1;
    let mut p1 = GpPoint::new(1.0, 0.0, 0.0);
    p1.radius = 0.1;
    let mut stroke = GpStroke::new(vec![p0, p1]);
    stroke.cyclic = true;
    let mut ink = GpLayer::new("ink");
    ink.add_stroke(0, stroke);
    let mut db = GreasePencilDatablock::new("hero");
    db.modifier_stack.modifiers.push(GpModifierEntry {
        modifier: GpModifier::Thickness {
            factor: 1.0,
            use_weight_factor: false,
        },
        influence: GpInfluence::default(),
    });
    db.add_layer(ink);
    scene.register_grease_pencil(db);

    let k = |v: f32| vec![motion::ScalarKeyframe::new(0.0, v)];
    scene.set_gp_parameter("gp:hero/opacity", k(0.9));
    scene.set_gp_parameter("gp:hero/ink/opacity", k(0.4));
    scene.set_gp_parameter("gp:hero/ink/offset_x", k(1.5));
    scene.set_gp_parameter("gp:hero/ink/offset_y", k(-0.5));
    scene.set_gp_parameter("gp:hero/ink/offset_z", k(0.25));
    scene.set_gp_parameter("gp:hero/layer/ink/rotation_deg", k(45.0));
    scene.set_gp_parameter("gp:hero/ink/scale_x", k(2.0));
    scene.set_gp_parameter("gp:hero/ink/scale_y", k(3.0));
    scene.set_gp_parameter("gp:hero/ink/scale_z", k(4.0));
    scene.set_gp_parameter("gp:hero/material/pencil/color_r", k(0.2));
    scene.set_gp_parameter("gp:hero/material/pencil/color_g", k(0.3));
    scene.set_gp_parameter("gp:hero/material/pencil/color_b", k(0.4));
    scene.set_gp_parameter("gp:hero/material/pencil/color_a", k(0.5));
    scene.set_gp_parameter("gp:hero/material/pencil/fill_color_r", k(0.6));
    scene.set_gp_parameter("gp:hero/material/pencil/fill_color_g", k(0.7));
    scene.set_gp_parameter("gp:hero/material/pencil/fill_color_b", k(0.8));
    scene.set_gp_parameter("gp:hero/material/pencil/fill_color_a", k(0.9));
    scene.set_gp_parameter("gp:hero/material/pencil/fill_opacity", k(0.25));
    scene.set_gp_parameter("gp:hero/modifier/0/factor", k(2.5));

    let frame = scene.evaluate_at(0.0).expect("evaluated");
    assert_eq!(frame.gp_strokes.len(), 1);
    let ev = &frame.gp_strokes[0];
    assert!((ev.props.opacity - 0.4).abs() < 1e-5, "layer opacity wins: {}", ev.props.opacity);
    assert!((ev.props.translation[0] - 1.5).abs() < 1e-5);
    assert!((ev.props.translation[1] + 0.5).abs() < 1e-5);
    assert!((ev.props.translation[2] - 0.25).abs() < 1e-5);
    assert!((ev.props.rotation_deg - 45.0).abs() < 1e-5);
    assert!((ev.props.scale[0] - 2.0).abs() < 1e-5);
    assert!((ev.props.scale[1] - 3.0).abs() < 1e-5);
    assert!((ev.props.scale[2] - 4.0).abs() < 1e-5);
    assert!((ev.stroke.points[0].color[0] - 0.2).abs() < 1e-5);
    assert!((ev.stroke.points[0].color[1] - 0.3).abs() < 1e-5);
    assert!((ev.stroke.points[0].color[2] - 0.4).abs() < 1e-5);
    assert!((ev.stroke.points[0].color[3] - 0.5).abs() < 1e-5);
    assert!((ev.stroke.fill_color[0] - 0.6).abs() < 1e-5);
    assert!((ev.stroke.fill_color[1] - 0.7).abs() < 1e-5);
    assert!((ev.stroke.fill_color[2] - 0.8).abs() < 1e-5);
    assert!((ev.stroke.fill_color[3] - 0.9).abs() < 1e-5);
    assert!((ev.stroke.fill_opacity - 0.25).abs() < 1e-5);
    assert!(
        (ev.stroke.points[0].radius - 0.25).abs() < 1e-5,
        "modifier/0/factor=2.5 must scale radius 0.1 -> 0.25, got {}",
        ev.stroke.points[0].radius
    );
}

#[test]
fn batch_c_volume_grids_modifier_fcurves_and_cloth_passive_mesh_collision() {
    use crate::unified_scene::types::{RigidBodyKind, RigidShapeKind};

    let mut scene = UnifiedScene::from_forma_script(
        "batch_c_scene",
        Some(
            "floor_mesh = box(2.0, 2.0, 0.2)\n\
             drape = box(0.6, 0.6, 0.04)",
        ),
    )
    .expect("scene builds");
    {
        let mut p = scene.effective_poly_part("drape").expect("drape").as_ref().clone();
        for v in &mut p.verts {
            v.z += 0.12;
        }
        scene.update_part_geometry("drape", p).expect("lift drape");
    }

    scene
        .set_entity_modifier_stack(
            "drape",
            geometry::modifiers::ModifierStack {
                modifiers: vec![geometry::modifiers::ModifierEntry {
                    id: "disp".into(),
                    enabled: true,
                    kind: geometry::modifiers::ModifierKind::Displace {
                        strength: 0.0,
                        mid_level: 0.0,
                        direction: "normal".into(),
                    },
                }],
            },
        )
        .expect("modifier stack set");
    scene.set_modifier_fcurve(
        "drape",
        0,
        "strength",
        vec![
            motion::ScalarKeyframe::new(0.0, 0.0),
            motion::ScalarKeyframe::new(1.0, 0.25),
        ],
        motion::FcurveSpec::default(),
    );
    let f0 = scene.evaluate_at(0.0).expect("t=0");
    let f1 = scene.evaluate_at(1.0).expect("t=1");
    let max_y_0 = f0.parts["drape"]
        .mesh_data
        .vertices
        .iter()
        .map(|v| v.pos[1])
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y_1 = f1.parts["drape"]
        .mesh_data
        .vertices
        .iter()
        .map(|v| v.pos[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_y_1 > max_y_0 + 0.05,
        "animated modifier strength must displace mesh height: t0={max_y_0}, t1={max_y_1}"
    );

    scene
        .attach_volume_sim(
            "flame",
            motion::VolumeSimConfig {
                dims: [8, 8, 8],
                bounds_min: [-0.4, 0.0, -0.4],
                bounds_max: [0.4, 0.8, 0.4],
                ..Default::default()
            },
        )
        .expect("attach volume");
    scene
        .step_volume_sim(
            "flame",
            0.05,
            &[motion::VolumeEmitter {
                center: [0.0, 0.35, 0.0],
                radius: 0.35,
                density_rate: 8.0,
                temperature_target: 1.0,
                fuel_rate: 2.0,
                velocity: [0.0, 1.0, 0.0],
                color: [1.0, 0.5, 0.2],
            }],
        )
        .expect("step volume");
    let cam = render_gpu::camera::Camera3D {
        eye: glam::Vec3::new(0.0, 0.4, 2.2),
        target: glam::Vec3::new(0.0, 0.35, 0.0),
        up: glam::Vec3::Y,
        fov_deg: 42.0,
        ..Default::default()
    };
    let (_, vol_img, _) = scene
        .render_frame_with_backend_raw_ex(
            RenderBackend::JolteonCpu {
                path_traced: true,
                spp: 2,
            },
            None,
            32,
            32,
            &cam,
            0.0,
            [0.0, 0.0, 0.0, 1.0],
            glam::Vec3::new(1.0, 2.0, 1.0),
            &Default::default(),
        )
        .expect("JolteonCpu with volume grid renders");
    assert!(vol_img.chunks_exact(4).any(|px| px[0] > 5 || px[1] > 5 || px[2] > 5));

    scene
        .attach_rigid_body_entity(
            "floor_mesh",
            RigidBodyKind::Passive,
            RigidShapeKind::Box,
            0.0,
            0.5,
            0.0,
        )
        .expect("passive floor rigid body");
    scene
        .attach_cloth_entity("drape", "root", 0.2)
        .expect("cloth attached");
    let mut disp = 0.0f32;
    for step_i in 1..=30 {
        disp = scene
            .step_cloth(step_i as f32 / 60.0, 2, 1.0 / 120.0)
            .expect("step cloth");
    }
    assert!(disp.is_finite());
    let min_cloth_z = scene.active_cloths["drape"]
        .positions
        .iter()
        .map(|p| p[2])
        .fold(f32::INFINITY, f32::min);
    assert!(
        min_cloth_z > 0.08,
        "cloth must rest above passive floor_mesh top (+0.10m Z) after 0.5s fall: min_cloth_z={min_cloth_z}"
    );

    let mut gpu_scene = UnifiedScene::from_forma_script("gpu_vol_scene", None).expect("empty scene");
    gpu_scene.render_profile = Some(render_gpu::RenderProfile::NprV3);
    gpu_scene
        .attach_volume_sim(
            "gpu_flame",
            motion::VolumeSimConfig {
                dims: [10, 12, 10],
                bounds_min: [-0.6, 0.0, -0.6],
                bounds_max: [0.6, 1.2, 0.6],
                ..Default::default()
            },
        )
        .expect("attach gpu_flame");
    gpu_scene
        .step_volume_sim(
            "gpu_flame",
            0.05,
            &[motion::VolumeEmitter {
                center: [0.0, 0.45, 0.0],
                radius: 0.4,
                density_rate: 12.0,
                temperature_target: 3.5,
                fuel_rate: 4.0,
                velocity: [0.0, 0.8, 0.0],
                color: [0.95, 0.45, 0.15],
            }],
        )
        .expect("step gpu_flame");
    let mut renderer = render_gpu::RigRenderer::new().expect("headless renderer");
    let gpu_cam = render_gpu::camera::Camera3D {
        eye: glam::Vec3::new(0.0, 0.55, 2.4),
        target: glam::Vec3::new(0.0, 0.5, 0.0),
        up: glam::Vec3::Y,
        fov_deg: 42.0,
        ..Default::default()
    };
    let (_, gpu_rgba) = gpu_scene
        .render_frame_rgba(
            &mut renderer,
            64,
            64,
            &gpu_cam,
            0.0,
            [0.02, 0.02, 0.04, 1.0],
            glam::Vec3::new(0.4, 0.8, 0.6),
        )
        .expect("GPU volume render through UnifiedScene must succeed");
    let center_px = (32 * 64 + 32) * 4;
    assert!(
        gpu_rgba[center_px] > gpu_rgba[0] + 40 && gpu_rgba[center_px] > gpu_rgba[center_px + 2],
        "UnifiedScene GPU Texture3D volume center pixel must show warm plume over bg: center={:?}, corner={:?}",
        &gpu_rgba[center_px..center_px + 4],
        &gpu_rgba[0..4]
    );
}
