use geometry::core::invariants::MeshInvariants;
use geometry::core::math::Vec3 as FVec3;
use geometry::core::primitives::make_sphere;
use geometry::core::PolyMesh;
use geometry::grease_pencil::GpInterpolateParams;
use geometry::nodes::{
    comb_hair_direction, distribute_hair_roots, hair_strands_to_tube_mesh,
    interpolate_hair_curves, smooth_hair, HairCurveSet, HairInterpolateParams, HairStrand,
};
use scene_core::bridges::hullyeah_bridge::hullyeah_quadrify_with_landmarks_forma;
use scene_core::grease_pencil::{
    GpCurveType, GpLayer, GpLayerProps, GpPoint, GpStroke, GreasePencilDatablock,
};
use scene_core::unified_scene::UnifiedScene;
use std::collections::BTreeSet;
use motion::ScalarKeyframe;

fn gvec(v: FVec3) -> glam::Vec3 {
    glam::Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

#[test]
fn hair_pipeline_head_groom_two_styles_simulate_and_render_mesh() {
    let scalp = make_sphere(0.15, 12, 8, 1);
    let roots = distribute_hair_roots(&scalp, 6, 42);
    assert!(!roots.is_empty(), "scalp must yield hair roots");

    let guide_strands: Vec<HairStrand> = roots
        .iter()
        .map(|r| {
            let dir = if r.normal.len_sq() > 1e-12 {
                r.normal.normalized()
            } else {
                FVec3::Z
            };
            let n = 5usize;
            let pts = (0..n)
                .map(|i| r.pos + dir * (0.24 * i as f64 / (n - 1) as f64))
                .collect();
            let radii = (0..n)
                .map(|i| 0.006 * (1.0 - 0.7 * i as f64 / (n - 1) as f64))
                .collect();
            HairStrand::new(pts, radii)
        })
        .collect();
    let guides = HairCurveSet::new(guide_strands);

    // Style 1: sleek +X combed & smoothed hair
    let mut style_sleek = interpolate_hair_curves(
        &guides,
        &HairInterpolateParams {
            children_per_guide: 2,
            curl_radius: 0.0,
            curl_turns_per_unit: 0.0,
            seed: 101,
            ..Default::default()
        },
    )
    .expect("sleek interpolate");
    comb_hair_direction(&mut style_sleek, FVec3::new(1.0, 0.0, -0.2), 0.14).expect("comb");
    smooth_hair(&mut style_sleek, 1, 0.3).expect("smooth");

    // Style 2: curly hair with spiral curl radius
    let style_curly = interpolate_hair_curves(
        &guides,
        &HairInterpolateParams {
            children_per_guide: 2,
            curl_radius: 0.025,
            curl_turns_per_unit: 3.0,
            seed: 202,
            ..Default::default()
        },
    )
    .expect("curly interpolate");

    let sleek_mesh = hair_strands_to_tube_mesh(&style_sleek, 4, 10).expect("sleek tube mesh");
    let curly_mesh = hair_strands_to_tube_mesh(&style_curly, 4, 11).expect("curly tube mesh");
    assert!(!sleek_mesh.faces.is_empty() && !curly_mesh.faces.is_empty());
    let avg_x = |m: &PolyMesh| m.verts.iter().map(|v| v.x).sum::<f64>() / m.verts.len() as f64;
    assert!(
        avg_x(&sleek_mesh) > avg_x(&curly_mesh) + 0.02,
        "combed style ({}) must shift +X relative to curly style ({})",
        avg_x(&sleek_mesh),
        avg_x(&curly_mesh)
    );

    // Hand off groomed strands to core/motion Verlet particle_hair & simulate gravity
    let mut motion_strands = Vec::with_capacity(style_sleek.strands.len());
    for s in &style_sleek.strands {
        let (root, pts, seg_len) = s.motion_points().expect("motion_points");
        let gpts: Vec<glam::Vec3> = pts.into_iter().map(gvec).collect();
        motion_strands.push(motion::HairStrand {
            root: gvec(root),
            prev: gpts.clone(),
            rest: gpts.clone(),
            points: gpts,
            seg_len: seg_len as f32,
            is_child: false,
            parent_index: None,
        });
    }
    let initial_tip_y_sum: f32 = motion_strands
        .iter()
        .map(|s| s.points.last().unwrap().y)
        .sum();
    let mut hair_sim = motion::HairSystem {
        strands: motion_strands,
    };
    for _ in 0..12 {
        motion::step_hair_system(
            &mut hair_sim,
            glam::Vec3::new(0.0, -9.81, 0.0),
            1.0 / 60.0,
            4,
            None,
        );
    }
    let sim_tip_y_sum: f32 = hair_sim
        .strands
        .iter()
        .map(|s| s.points.last().unwrap().y)
        .sum();
    assert!(
        sim_tip_y_sum < initial_tip_y_sum - 0.01,
        "gravity must droop simulated hair tips: initial={initial_tip_y_sum} sim={sim_tip_y_sum}"
    );

    // Reconstruct geometry strands & tube mesh from simulated output
    let sim_geom = HairCurveSet::new(
        hair_sim
            .strands
            .iter()
            .zip(style_sleek.strands.iter())
            .map(|(ms, orig)| {
                let pts = ms
                    .points
                    .iter()
                    .map(|p| FVec3::new(p.x as f64, p.y as f64, p.z as f64))
                    .collect();
                HairStrand::new(pts, orig.radii.clone())
            })
            .collect(),
    );
    let rendered_sim = hair_strands_to_tube_mesh(&sim_geom, 4, 12).expect("sim tube mesh");
    assert!(rendered_sim.verts.iter().all(|v| v.is_finite()));
    assert!(!rendered_sim.faces.is_empty());
}

#[test]
fn face_landmark_retopo_and_shapekey_expression_deform() {
    // Construct a 5x5 triangulated face patch (25 verts, 32 tris) in XY plane
    let mut patch = PolyMesh::new();
    for iy in 0..5 {
        for ix in 0..5 {
            patch.add_vert(FVec3::new(ix as f64 * 0.25, iy as f64 * 0.25, 0.0));
        }
    }
    for iy in 0..4 {
        for ix in 0..4 {
            let a = iy * 5 + ix;
            let b = a + 1;
            let c = a + 6;
            let d = a + 5;
            patch.add_face([a, b, c].as_slice(), 1, None);
            patch.add_face([a, c, d].as_slice(), 1, None);
        }
    }

    // Landmark curve along row iy = 2 (vertices 10 -> 11 -> 12 -> 13 -> 14)
    let landmark_curve: Vec<FVec3> = (0..5).map(|ix| FVec3::new(ix as f64 * 0.25, 0.5, 0.0)).collect();
    let (quad_face, report) =
        hullyeah_quadrify_with_landmarks_forma(&patch, &[landmark_curve], 45.0, false, 2)
            .expect("landmark quadrify");
    assert!(report.quads.len() >= 4, "expected quads from patch: {:?}", report.quads.len());
    assert_eq!(MeshInvariants::compute(&quad_face).non_manifold_edges, 0);

    // Every landmark chain edge (10-11, 11-12, 12-13, 13-14) must survive intact in output edges
    let mut out_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for f in &quad_face.faces {
        let m = f.verts.len();
        for i in 0..m {
            let (u, v) = (f.verts[i], f.verts[(i + 1) % m]);
            out_edges.insert(if u < v { (u, v) } else { (v, u) });
        }
    }
    for (u, v) in [(10usize, 11usize), (11, 12), (12, 13), (13, 14)] {
        assert!(
            out_edges.contains(&(u, v)),
            "landmark edge ({u}, {v}) was broken during retopo"
        );
    }

    // Apply expression ShapeKeyBank deform on retopo mesh vertices
    let mut bank = rigging::shapekeys::ShapeKeyBank::new();
    let smile_deltas: Vec<rigging::shapekeys::ShapeKeyDelta> = [10usize, 11, 12, 13, 14]
        .iter()
        .map(|&vi| rigging::shapekeys::ShapeKeyDelta {
            vertex_index: vi,
            offset: [0.0, 0.04, 0.02],
        })
        .collect();
    bank.insert_target("mouthSmileLeft", smile_deltas);
    assert!(bank.set_weight("mouthSmileLeft", 0.75));

    let mut pos: Vec<[f32; 3]> = quad_face
        .verts
        .iter()
        .map(|v| [v.x as f32, v.y as f32, v.z as f32])
        .collect();
    bank.apply_in_place(&mut pos);
    let mut morphed = quad_face.clone();
    for (v, p) in morphed.verts.iter_mut().zip(pos.iter()) {
        *v = FVec3::new(p[0] as f64, p[1] as f64, p[2] as f64);
    }
    assert!(morphed.verts.iter().all(|v| v.is_finite()));
    let dy = morphed.verts[12].y - quad_face.verts[12].y;
    let dz = morphed.verts[12].z - quad_face.verts[12].z;
    assert!((dy - 0.03).abs() < 1e-5 && (dz - 0.015).abs() < 1e-5, "dy={dy} dz={dz}");
}

#[test]
fn grease_pencil_layer_interpolates_between_keyframes() {
    let mut layer = GpLayer::new("ink");
    let make_stroke = |y: f32, pressure: f32, color: [f32; 4]| GpStroke {
        points: vec![
            GpPoint { co: [0.0, y, 0.0], pressure, vertex_group_weight: 0.0, color, ..Default::default() },
            GpPoint { co: [1.0, y, 0.0], pressure, vertex_group_weight: 0.0, color, ..Default::default() },
        ],
        material_index: 0,
        cyclic: false,
        ..Default::default()
    };
    layer.add_stroke(1, make_stroke(0.0, 0.2, [1.0, 0.0, 0.0, 1.0]));
    layer.add_stroke(11, make_stroke(2.0, 0.8, [0.0, 0.0, 1.0, 1.0]));

    let held = layer.strokes_at(6);
    assert_eq!(held.len(), 1);
    assert!((held[0].points[0].co[1] - 0.0).abs() < 1e-6);

    let interp = layer.strokes_at_interpolated(6, &GpInterpolateParams::default());
    assert_eq!(interp.len(), 1);
    let p0 = interp[0].points[0];
    assert!((p0.co[1] - 1.0).abs() < 1e-5, "midpoint y={}", p0.co[1]);
    assert!((p0.pressure - 0.5).abs() < 1e-5, "midpoint pressure={}", p0.pressure);
    assert!((p0.color[0] - 0.5).abs() < 1e-5 && (p0.color[2] - 0.5).abs() < 1e-5);
}

#[test]
fn unified_scene_sculpt_session_reuses_cache_across_dabs_and_extracts_face_sets() {
    use geometry::core::deform::SculptFalloff;
    use scene_core::unified_scene::{UnifiedScene, ViewportSculptOptions};

    let mut scene = UnifiedScene::from_forma_script(
        "sculpt_e2e",
        Some("body = sphere(0.5, 16, rings=10) | add(box(0.3, 0.3, 0.3, at=(1.5, 0, 0)))"),
    )
    .expect("sculpt_e2e scene");
    let before_v = scene.session.get_poly_part("body").unwrap().verts.clone();
    let opts = ViewportSculptOptions {
        falloff: SculptFalloff::Smoothstep,
        cavity_automask: 0.2,
        cavity_invert: false,
        dyntopo_max_edge: None,
        dir: [0.0, 0.0, 0.0],
    };
    scene
        .apply_viewport_brush_ex(
            "body",
            "sculpt",
            [0.5, 0.0, 0.0],
            0.35,
            0.8,
            None,
            Some("clay_strips"),
            None,
            opts,
        )
        .expect("dab 1");
    let rev1 = scene.entities["body"].mesh_revision;
    assert_eq!(scene.sculpt_sessions.get("body").map(|(r, _)| *r), Some(rev1));

    scene
        .apply_viewport_brush_ex(
            "body",
            "sculpt",
            [0.5, 0.05, 0.0],
            0.35,
            0.8,
            None,
            Some("clay_strips"),
            None,
            opts,
        )
        .expect("dab 2");
    let rev2 = scene.entities["body"].mesh_revision;
    assert!(rev2 > rev1);
    assert_eq!(scene.sculpt_sessions.get("body").map(|(r, _)| *r), Some(rev2));
    let after_v = scene.session.get_poly_part("body").unwrap().verts.clone();
    assert!(
        before_v
            .iter()
            .zip(after_v.iter())
            .any(|(a, b)| (*b - *a).len() > 1e-4),
        "cached sculpt dabs must displace geometry"
    );

    // Dyntopo dab must evict cached non-dyntopo session & refine local topology
    let prev_v_len = after_v.len();
    let dyntopo_opts = ViewportSculptOptions {
        dyntopo_max_edge: Some(0.15),
        ..Default::default()
    };
    scene
        .apply_viewport_brush_ex(
            "body",
            "sculpt",
            [0.0, 0.5, 0.0],
            0.3,
            0.5,
            None,
            Some("inflate"),
            None,
            dyntopo_opts,
        )
        .expect("dyntopo dab");
    assert!(
        scene.sculpt_sessions.get("body").is_none(),
        "dyntopo dab must invalidate persistent session cache"
    );
    assert!(scene.session.get_poly_part("body").unwrap().verts.len() >= prev_v_len);

    let extracted_faces = scene
        .extract_entity_face_set_as_part("body", "body_part0", &[0])
        .expect("extract face set 0 as entity");
    assert!(extracted_faces > 0);
    assert!(scene.entities.contains_key("body_part0"));
}

#[test]
fn grease_pencil_registers_and_evaluates_through_unified_scene() {
    // K-GP-A3: a registered datablock evaluates into
    // `EvaluatedSceneFrame::gp_strokes` at scene time
    // (GP frame = round(time_s * 24)).
    let mut scene = UnifiedScene::from_forma_script("gp_test", Some("a = box(2, 2, 2)"))
        .expect("scene from forma script");
    assert!(
        scene.evaluate_at(0.0).expect("empty frame").gp_strokes.is_empty(),
        "no GP strokes before registration"
    );

    let mut ink = GpLayer::new("ink");
    ink.add_stroke(
        1,
        GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0), GpPoint::new(2.0, 0.0, 0.0)]),
    );
    ink.add_stroke(
        11,
        GpStroke::new(vec![GpPoint::new(0.0, 2.0, 0.0), GpPoint::new(2.0, 2.0, 0.0)]),
    );
    // K-GP24: layer property keyframes (translation y, opacity).
    ink.set_layer_props(
        1,
        GpLayerProps {
            translation: [0.0, 0.0, 0.0],
            rotation_deg: 0.0,
            scale: [1.0, 1.0, 1.0],
            opacity: 1.0,
        },
    );
    ink.set_layer_props(
        11,
        GpLayerProps {
            translation: [0.0, 4.0, 0.0],
            rotation_deg: 180.0,
            scale: [2.0, 2.0, 2.0],
            opacity: 0.0,
        },
    );
    // K-GP24: layer material override wins over stroke material_index.
    ink.material = Some("ink2".to_string());

    let mut line = GpLayer::new("line");
    let mut bezier_p0 = GpPoint::new(0.0, 0.0, 0.0);
    bezier_p0.handle_right = Some([0.0, 2.0, 0.0]);
    let mut bezier_p1 = GpPoint::new(2.0, 0.0, 0.0);
    bezier_p1.handle_left = Some([2.0, 2.0, 0.0]);
    let mut bezier = GpStroke::new(vec![bezier_p0, bezier_p1]);
    bezier.curve_type = GpCurveType::Bezier;
    line.add_stroke(1, bezier);

    let mut sketch = GpLayer::new("sketch");
    sketch.hide = true;
    sketch.add_stroke(
        1,
        GpStroke::new(vec![GpPoint::new(5.0, 5.0, 0.0), GpPoint::new(6.0, 5.0, 0.0)]),
    );

    let mut datablock = GreasePencilDatablock::new("hero");
    datablock.add_layer(ink);
    datablock.add_layer(line);
    datablock.add_layer(sketch);
    assert_eq!(scene.register_grease_pencil(datablock), "hero");
    assert!(scene.grease_pencil_datablock("hero").is_some());

    // t = 0.25s -> GP frame 6: ink interpolates y=0 -> 2 at t=0.5.
    let frame = scene.evaluate_at(0.25).expect("evaluated frame");
    assert_eq!(frame.gp_strokes.len(), 2, "hidden layer contributes nothing");
    let ink_at = frame
        .gp_strokes
        .iter()
        .find(|g| g.datablock == "hero" && g.layer_index == 0)
        .expect("ink layer stroke");
    assert!(
        (ink_at.stroke.points[0].co[1] - 1.0).abs() < 1e-6,
        "frame 6 ink y = {}, want 1.0 (inbetween)",
        ink_at.stroke.points[0].co[1]
    );
    assert!(
        (ink_at.props.translation[1] - 2.0).abs() < 1e-6,
        "ink props translation y = {}, want 2.0 (t=0.5)",
        ink_at.props.translation[1]
    );
    assert!(
        (ink_at.props.opacity - 0.5).abs() < 1e-6,
        "ink props opacity = {}, want 0.5 (t=0.5)",
        ink_at.props.opacity
    );
    assert_eq!(
        ink_at.material.as_deref(),
        Some("ink2"),
        "ink layer material override wins"
    );
    let line_at = frame
        .gp_strokes
        .iter()
        .find(|g| g.layer_index == 1)
        .expect("bezier layer stroke");
    assert_eq!(line_at.stroke.points.len(), 5, "Bezier sampled at resolution 4");
    assert_eq!(
        line_at.material.as_deref(),
        Some("pencil"),
        "no layer material override -> datablock.materials[stroke.material_index]"
    );
    assert!(
        (line_at.stroke.points[2].co[0] - 1.0).abs() < 1e-6
            && (line_at.stroke.points[2].co[1] - 1.5).abs() < 1e-6,
        "bezier midpoint = {:?}, want (1, 1.5, 0)",
        line_at.stroke.points[2].co
    );

    assert!(scene.remove_grease_pencil("hero"));
    assert!(scene.grease_pencil_datablock("hero").is_none());
    assert!(
        scene
            .evaluate_at(0.25)
            .expect("frame after removal")
            .gp_strokes
            .is_empty(),
        "removed datablock no longer evaluates"
    );
}

#[test]
fn gp_parameter_overrides_resolve_per_frame() {
    // K-GP24 (A4c): a registered GP parameter (e.g. a modifier or
    // shader-FX parameter) is an F-Curve set resolved per frame.
    let mut scene =
        UnifiedScene::from_forma_script("gp_param_test", Some("a = box(2, 2, 2)"))
            .expect("scene from forma script");
    scene.set_gp_parameter(
        "build",
        vec![
            ScalarKeyframe::new(0.0, 1.0),
            ScalarKeyframe::new(10.0, 0.0),
        ],
    );
    // t = 5s -> halfway between keyframes -> 0.5.
    let frame = scene.evaluate_at(5.0).expect("evaluated frame");
    let value = frame
        .gp_parameters
        .get("build")
        .copied()
        .expect("gp parameter resolved");
    assert!(
        (value - 0.5).abs() < 1e-6,
        "gp parameter build at t=5 = {}, want 0.5",
        value
    );
}

#[test]
fn gp_layer_mask_evaluates_hidden_source_and_ref() {
    // K-GP6: a hidden layer referenced as a mask still evaluates
    // (flagged invisible) and the visible layer carries the mask ref.
    use scene_core::grease_pencil::GpLayerMask;
    let mut scene =
        UnifiedScene::from_forma_script("gp_mask_test", Some("a = box(2, 2, 2)"))
            .expect("scene from forma script");

    let mut ink = GpLayer::new("ink");
    ink.masks.push(GpLayerMask {
        layer_name: "pupil".to_string(),
        invert: true,
        hide: false,
    });
    ink.add_stroke(
        0,
        GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0), GpPoint::new(1.0, 0.0, 0.0)]),
    );
    let mut pupil = GpLayer::new("pupil");
    pupil.hide = true;
    pupil.add_stroke(
        0,
        GpStroke::new(vec![GpPoint::new(0.0, 1.0, 0.0), GpPoint::new(1.0, 1.0, 0.0)]),
    );
    let mut datablock = GreasePencilDatablock::new("hero");
    datablock.add_layer(ink);
    datablock.add_layer(pupil);
    scene.register_grease_pencil(datablock);

    let evaluated = scene.evaluate_grease_pencil_at_frame(0);
    assert_eq!(evaluated.len(), 2, "hidden mask source still evaluates");
    let ink_at = evaluated
        .iter()
        .find(|g| g.layer_index == 0)
        .expect("ink stroke");
    assert!(ink_at.layer_visible);
    assert_eq!(ink_at.mask_layer.as_deref(), Some("pupil"));
    assert!(ink_at.mask_invert);
    let pupil_at = evaluated
        .iter()
        .find(|g| g.layer_index == 1)
        .expect("pupil stroke");
    assert!(!pupil_at.layer_visible, "hidden layer is mask-source only");
    assert_eq!(pupil_at.mask_layer, None);
}

#[test]
fn gp_armature_evaluation_deforms_by_bone_poses() {
    // K-GP15: datablock bound to an armature entity deforms evaluated
    // strokes by scene bone poses; layer parenting follows its bone.
    use rigging::BoneWorldPose;
    use std::collections::BTreeMap as Map;
    let mut scene =
        UnifiedScene::from_forma_script("gp_arm_test", Some("a = box(2, 2, 2)"))
            .expect("scene from forma script");

    let mut ink = GpLayer::new("ink");
    let mut bone_names: Vec<String> = Vec::new();
    let p0 = GpPoint::new(0.0, 0.0, 0.0)
        .with_bone_weights(&mut bone_names, &[("root".to_string(), 1.0)]);
    ink.add_stroke(0, GpStroke::new(vec![p0, GpPoint::new(1.0, 0.0, 0.0)]));

    let mut follow = GpLayer::new("follow");
    follow.parent_bone = Some("root".to_string());
    follow.add_stroke(
        0,
        GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0), GpPoint::new(1.0, 0.0, 0.0)]),
    );

    let mut datablock = GreasePencilDatablock::new("hero");
    datablock.armature_entity = Some("hero_obj".to_string());
    datablock.bone_names = bone_names;
    datablock.add_layer(ink);
    datablock.add_layer(follow);
    scene.register_grease_pencil(datablock);

    let mut poses: Map<String, BoneWorldPose> = Map::new();
    poses.insert(
        "root".to_string(),
        BoneWorldPose {
            world_head: glam::Vec3::new(0.0, 0.0, 0.0),
            world_tail: glam::Vec3::new(1.0, 0.0, 0.0),
            world_rot: glam::Quat::IDENTITY,
            skin_mat: glam::Mat4::from_translation(glam::Vec3::new(2.0, 0.0, 0.0)),
        },
    );
    let evaluated = scene.evaluate_grease_pencil_at_frame_with_poses(0, &poses);
    assert_eq!(evaluated.len(), 2);
    let ink_at = evaluated.iter().find(|g| g.layer_index == 0).unwrap();
    assert!(
        (ink_at.stroke.points[0].co[0] - 2.0).abs() < 1e-6,
        "weighted point must ride bone +2x, got {:?}",
        ink_at.stroke.points[0].co
    );
    let follow_at = evaluated.iter().find(|g| g.layer_index == 1).unwrap();
    assert!(
        (follow_at.stroke.points[0].co[0] - 2.0).abs() < 1e-6,
        "parented layer must follow bone +2x, got {:?}",
        follow_at.stroke.points[0].co
    );
}

#[test]
fn rig2d_placement_paints_through_unified_scene_render() {
    // B4: a Rig2D skinned quad placed in front of the box paints red
    // at the frame centre through the standard mesh pipeline.
    use rigging::core::{
        DeformMode2D, Mesh2D, Rig2D, SkinnedMesh2D, Transform2D, Vec2 as RVec2,
    };
    use std::sync::Arc;
    let mut scene =
        UnifiedScene::from_forma_script("rig2d_test", Some("a = box(2, 2, 2)"))
            .expect("scene from forma script");

    let mut rig = Rig2D::new("quad");
    let root = rig.add_bone_world(
        "root",
        None,
        RVec2::new(0.0, 0.0),
        RVec2::new(1.0, 0.0),
        0,
        None,
    );
    let mesh = Arc::new(Mesh2D::from_parts(
        "quad",
        vec![
            RVec2::new(-0.5, -0.5),
            RVec2::new(0.5, -0.5),
            RVec2::new(0.5, 0.5),
            RVec2::new(-0.5, 0.5),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
        vec![],
    ));
    rig.skinned_meshes.push(SkinnedMesh2D {
        name: "quad".to_string(),
        mesh,
        rest_world: Transform2D::IDENTITY,
        joint_links: vec![root],
        inverse_bind_transforms: vec![Transform2D::IDENTITY],
        joints: vec![[0, 0, 0, 0]; 4],
        weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
        cor_centers: None,
        z_order: 0,
        deform_mode: DeformMode2D::Lbs,
    });
    let mut placement =
        scene_core::bridges::rig2d_bridge::Rig2dPlacement::new("hero2d", rig);
    placement.color = [1.0, 0.1, 0.1, 1.0];
    placement.transform.translation = [0.0, 0.0, 1.5];
    assert_eq!(scene.add_rig2d_placement(placement), "hero2d");

    let mut renderer = render_gpu::renderer::RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(render_gpu::renderer::RenderProfile::NprV3);
    let cam = render_gpu::Camera3D {
        eye: glam::Vec3::new(0.0, 0.1, 2.6),
        target: glam::Vec3::ZERO,
        up: glam::Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = glam::Vec3::new(0.3, 0.8, 0.4);
    let (_, with_rig) = scene
        .render_frame_rgba(&mut renderer, 128, 128, &cam, 0.0, bg, sun)
        .expect("rig2d render");

    assert!(scene.remove_rig2d_placement("hero2d"));
    let (_, without) = scene
        .render_frame_rgba(&mut renderer, 128, 128, &cam, 0.0, bg, sun)
        .expect("baseline render");

    let centre = (64 * 128 + 64) * 4;
    let red_gain = (with_rig[centre] as i32 - with_rig[centre + 2] as i32)
        - (without[centre] as i32 - without[centre + 2] as i32);
    assert!(
        red_gain > 20,
        "Rig2D quad must paint red at centre (gain={red_gain} with={:?} without={:?})",
        &with_rig[centre..centre + 4],
        &without[centre..centre + 4]
    );
}

#[test]
fn gp_onion_skin_evaluates_ghost_frames_with_fade() {
    // K-GP17: enabled datablock produces faded ghosts around the
    // current frame in Absolute mode; disabled datablocks none.
    use scene_core::grease_pencil::GpOnionSettings;
    let mut scene =
        UnifiedScene::from_forma_script("gp_onion_test", Some("a = box(2, 2, 2)"))
            .expect("scene from forma script");
    let mut ink = GpLayer::new("ink");
    ink.add_stroke(
        0,
        GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0), GpPoint::new(1.0, 0.0, 0.0)]),
    );
    ink.add_stroke(
        2,
        GpStroke::new(vec![GpPoint::new(0.0, 2.0, 0.0), GpPoint::new(1.0, 2.0, 0.0)]),
    );
    ink.add_stroke(
        4,
        GpStroke::new(vec![GpPoint::new(0.0, 4.0, 0.0), GpPoint::new(1.0, 4.0, 0.0)]),
    );
    let mut datablock = GreasePencilDatablock::new("hero");
    datablock.onion = GpOnionSettings {
        enabled: true,
        num_before: 2,
        num_after: 1,
        frame_step: 2,
        ..Default::default()
    };
    datablock.add_layer(ink);
    scene.register_grease_pencil(datablock);

    // Current frame 4: before ghosts at frames 2 (fade .5) and 0 (.25),
    // after ghost at frame 6 (hold of frame 4 strokes, fade .5).
    let ghosts = scene.evaluate_onion_skin_at_frame(4, &Default::default());
    assert_eq!(ghosts.len(), 3, "2 before + 1 after ghost strokes");
    let before2 = ghosts
        .iter()
        .find(|g| g.onion_before && (g.onion_fade.unwrap() - 0.5).abs() < 1e-6)
        .expect("nearest before ghost");
    assert!((before2.stroke.points[0].co[1] - 2.0).abs() < 1e-6, "frame2 y=2");
    let before0 = ghosts
        .iter()
        .find(|g| g.onion_before && (g.onion_fade.unwrap() - 0.25).abs() < 1e-6)
        .expect("far before ghost");
    assert!((before0.stroke.points[0].co[1] - 0.0).abs() < 1e-6, "frame0 y=0");
    let after = ghosts.iter().find(|g| !g.onion_before).expect("after ghost");
    assert!((after.onion_fade.unwrap() - 0.5).abs() < 1e-6);

    // Preview flag gates inclusion in evaluated frames.
    datablock_onion_disable(&mut scene);
    assert!(scene.evaluate_onion_skin_at_frame(4, &Default::default()).is_empty());
}

fn datablock_onion_disable(scene: &mut UnifiedScene) {
    if let Some(db) = scene.grease_pencil_datablocks.get_mut("hero") {
        db.onion.enabled = false;
    }
}

#[test]
fn gp_aov_and_motion_blur_evaluate() {
    // D8: GP-only AOV render contains premultiplied GP over transparent
    // black; motion blur shutter-samples evaluated strokes.
    use scene_core::grease_pencil::GpMotionBlurSettings;
    let mut scene =
        UnifiedScene::from_forma_script("gp_aov_test", Some("a = box(2, 2, 2)"))
            .expect("scene from forma script");
    let mut ink = GpLayer::new("ink");
    let mk = |y: f32| {
        let mut p0 = GpPoint::new(-0.45, -1.5, y);
        p0.radius = 0.045;
        p0.color = [0.1, 1.0, 0.2, 1.0];
        let mut p1 = GpPoint::new(0.45, -1.5, y);
        p1.radius = 0.045;
        p1.color = [0.1, 1.0, 0.2, 1.0];
        GpStroke::new(vec![p0, p1])
    };
    ink.add_stroke(0, mk(0.0));
    ink.add_stroke(2, mk(0.4));
    let mut datablock = GreasePencilDatablock::new("hero");
    datablock.add_layer(ink);
    scene.register_grease_pencil(datablock);

    let mut renderer = render_gpu::renderer::RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(render_gpu::renderer::RenderProfile::NprV3);
    let cam = render_gpu::Camera3D {
        eye: glam::Vec3::new(0.0, 0.1, 2.6),
        target: glam::Vec3::ZERO,
        up: glam::Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let sun = glam::Vec3::new(0.3, 0.8, 0.4);
    let (_, aov) = scene
        .render_gp_aov_rgba(&mut renderer, 128, 128, &cam, 0.0, sun)
        .expect("gp aov render");
    let centre = (64 * 128 + 64) * 4;
    assert_eq!(aov[centre + 3], 255, "GP AOV opaque at stroke centre: {aov:?}", aov = &aov[centre..centre+4]);
    assert!(aov[centre + 1] > 200, "GP AOV green at centre: {:?}", &aov[centre..centre + 4]);
    let corner = 0usize;
    assert_eq!(aov[corner + 3], 0, "GP AOV transparent at corner");

    // Motion blur: enable on the datablock; evaluated frame at t=1/24
    // (GP frame 1) shutter-samples frames 0 and 2 with alpha 0.5 each.
    if let Some(db) = scene.grease_pencil_datablocks.get_mut("hero") {
        db.motion_blur = GpMotionBlurSettings {
            enabled: true,
            shutter_frames: 2.0,
            steps: 2,
        };
    }
    let frame = scene.evaluate_at(1.0 / 24.0).expect("mb frame");
    assert!(
        frame.gp_strokes.len() >= 2,
        "shutter samples present: {}",
        frame.gp_strokes.len()
    );
    assert!(
        frame.gp_strokes.iter().all(|s| (s.alpha_scale - 0.5).abs() < 1e-6),
        "equal shutter weights"
    );
    let ys: Vec<f32> = frame
        .gp_strokes
        .iter()
        .map(|s| s.stroke.points[0].co[2])
        .collect();
    assert!(ys.iter().any(|y| y.abs() < 0.01) && ys.iter().any(|y| (*y - 0.4).abs() < 0.01), "both shutter positions: {ys:?}");
}

#[test]
fn gp_strokes_paint_through_unified_scene_render() {
    // K-GP1 bridge: evaluated datablock strokes upload to the GPU
    // renderer inside `UnifiedScene::render_frame_rgba` and paint.
    let mut scene =
        UnifiedScene::from_forma_script("gp_render_test", Some("a = box(2, 2, 2)"))
            .expect("scene from forma script");

    let mut renderer = render_gpu::renderer::RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(render_gpu::renderer::RenderProfile::NprV3);
    let cam = render_gpu::Camera3D {
        eye: glam::Vec3::new(0.0, 0.1, 2.6),
        target: glam::Vec3::ZERO,
        up: glam::Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = glam::Vec3::new(0.3, 0.8, 0.4);

    let (_, base) = scene
        .render_frame_rgba(&mut renderer, 128, 128, &cam, 0.0, bg, sun)
        .expect("baseline render");

    // Datablock Z-up (x, -1.5, 0) -> renderer Y-up (x, 0, 1.5): in front
    // of the box, crossing the centre horizontally.
    let mut ink = GpLayer::new("ink");
    let mk = |x: f32| {
        let mut p = GpPoint::new(x, -1.5, 0.0);
        p.radius = 0.045;
        p.color = [0.1, 1.0, 0.2, 1.0];
        p
    };
    ink.add_stroke(0, GpStroke::new(vec![mk(-0.45), mk(0.0), mk(0.45)]));
    let mut datablock = GreasePencilDatablock::new("hero");
    datablock.add_layer(ink);
    scene.register_grease_pencil(datablock);

    let (_, with_gp) = scene
        .render_frame_rgba(&mut renderer, 128, 128, &cam, 0.0, bg, sun)
        .expect("gp render");
    assert_ne!(with_gp, base, "GP bridge must alter the render");
    let centre = (64 * 128 + 64) * 4;
    let green_gain = (with_gp[centre + 1] as i32 - with_gp[centre] as i32)
        - (base[centre + 1] as i32 - base[centre] as i32);
    assert!(
        green_gain > 15,
        "GP stroke must green the centre pixel (gain={green_gain})"
    );

    // Deregistering clears the uploaded set on the next render.
    assert!(scene.remove_grease_pencil("hero"));
    let (_, restored) = scene
        .render_frame_rgba(&mut renderer, 128, 128, &cam, 0.0, bg, sun)
        .expect("restored render");
    assert_eq!(restored, base, "removing the datablock must restore the baseline");
}
