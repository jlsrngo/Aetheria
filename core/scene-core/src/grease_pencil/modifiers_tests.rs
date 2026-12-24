use super::*;

fn mk_entry(modifier: GpModifier) -> GpModifierEntry {
    GpModifierEntry {
        modifier,
        influence: GpInfluence::default(),
    }
}

#[test]
fn topology_blend_influence_resamples_and_lerps_attributes() {
    let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
    p0.pressure = 0.2;
    p0.radius = 0.1;
    p0.color = [1.0, 0.0, 0.0, 1.0];
    let mut p1 = GpPoint::new(4.0, 0.0, 0.0);
    p1.pressure = 0.2;
    p1.radius = 0.1;
    p1.color = [1.0, 0.0, 0.0, 1.0];
    let mut orig = GpStroke::new(vec![p0, p1]);
    orig.fill_opacity = 0.2;

    let mut m0 = GpPoint::new(0.0, 2.0, 0.0);
    m0.pressure = 0.8;
    m0.radius = 0.5;
    m0.color = [0.0, 0.0, 1.0, 1.0];
    let m1 = GpPoint::new(2.0, 2.0, 0.0);
    let mut m2 = GpPoint::new(4.0, 2.0, 0.0);
    m2.pressure = 0.8;
    m2.radius = 0.5;
    m2.color = [0.0, 0.0, 1.0, 1.0];
    let mut modified = GpStroke::new(vec![m0, m1, m2]);
    modified.fill_opacity = 0.8;

    let blended = gp_blend_stroke_pair_public(&orig, &modified, 0.5);
    assert_eq!(blended.points.len(), 3, "resampled to max(2, 3) points");
    assert!((blended.points[1].co[0] - 2.0).abs() < 1e-5);
    assert!((blended.points[1].co[1] - 1.0).abs() < 1e-5);
    assert!((blended.points[0].pressure - 0.5).abs() < 1e-5);
    assert!((blended.points[0].radius - 0.3).abs() < 1e-5);
    assert!((blended.points[0].color[0] - 0.5).abs() < 1e-5);
    assert!((blended.points[0].color[2] - 0.5).abs() < 1e-5);
    assert!((blended.fill_opacity - 0.5).abs() < 1e-5);
}

#[test]
fn influence_layer_pass_inverts_and_custom_falloff_curve() {
    let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
    p0.pressure = 1.0;
    let mut p1 = GpPoint::new(2.0, 0.0, 0.0);
    p1.pressure = 1.0;
    let stroke = GpStroke::new(vec![p0, p1]);

    let mut stack = GpModifierStack::default();
    stack.modifiers.push(GpModifierEntry {
        modifier: GpModifier::Thickness {
            factor: 0.0,
            use_weight_factor: false,
        },
        influence: GpInfluence {
            layer_pass: Some(2),
            invert_layer_pass: false,
            custom_falloff_curve: vec![[0.0, 0.0], [1.0, 1.0]],
            ..Default::default()
        },
    });
    let skipped = stack.apply_with_layer_pass(&stroke, 0, "ink", 1, &mut Vec::new());
    assert!((skipped[0].points[0].pressure - 1.0).abs() < 1e-6);
    assert!((skipped[0].points[1].pressure - 1.0).abs() < 1e-6);

    let applied = stack.apply_with_layer_pass(&stroke, 0, "ink", 2, &mut Vec::new());
    assert!((applied[0].points[0].pressure - 1.0).abs() < 1e-6, "u=0 curve=0 keeps orig");
    assert!((applied[0].points[1].pressure - 0.0).abs() < 1e-6, "u=1 curve=1 applies full");
}

#[test]
fn smooth_noise_step_and_uv_rotation() {
    let s = GpStroke::new(vec![
        GpPoint::new(0.1, 0.0, 0.0),
        GpPoint::new(0.12, 0.0, 0.0),
        GpPoint::new(1.5, 0.0, 0.0),
    ]);
    let mut stack = GpModifierStack::default();
    stack.modifiers.push(mk_entry(GpModifier::Noise {
        scale: 1.0,
        strength: 0.5,
        seed: 42.0,
        radius_strength: 0.0,
        opacity_strength: 0.0,
        step: 4,
        uv_rotation_strength: 0.75,
        blender_mode: false,
        seed_salt: 0,
    }));
    let f0 = stack.apply(&s, 0, "ink", &mut Vec::new());
    let f3 = stack.apply(&s, 3, "ink", &mut Vec::new());
    let f4 = stack.apply(&s, 4, "ink", &mut Vec::new());
    assert_eq!(f0[0].points[0].co, f3[0].points[0].co, "step=4 holds frames 0..3");
    assert_ne!(f0[0].points[0].co, f4[0].points[0].co, "step=4 changes at frame 4");
    assert!(f0[0].points.iter().any(|p| p.uv_rotation.abs() > 1e-6));
    let dy = (f0[0].points[0].co[1] - f0[0].points[1].co[1]).abs();
    assert!(dy > 1e-5 && dy < 0.05, "smooth noise gradient dy={dy}");
}

#[test]
fn simplify_sample_lerps_all_attributes() {
    let mut a = GpPoint::new(0.0, 0.0, 0.0);
    a.pressure = 0.2;
    a.radius = 0.1;
    a.uv_rotation = 0.0;
    a.u_scale = 1.0;
    a.aspect_ratio = 1.0;
    a.opacity = 0.2;
    a.vertex_group_weight = 0.0;
    let mut b = GpPoint::new(2.0, 0.0, 0.0);
    b.pressure = 0.8;
    b.radius = 0.5;
    b.uv_rotation = 1.0;
    b.u_scale = 3.0;
    b.aspect_ratio = 2.0;
    b.opacity = 1.0;
    b.vertex_group_weight = 1.0;
    let s = GpStroke::new(vec![a, b]);
    let res = gp_simplify_stroke_mode(&s, GpSimplifyModeDb::Sample { spacing: 1.0 }, 0.0);
    assert_eq!(res.points.len(), 3);
    let mid = &res.points[1];
    assert!((mid.pressure - 0.5).abs() < 1e-5);
    assert!((mid.radius - 0.3).abs() < 1e-5);
    assert!((mid.uv_rotation - 0.5).abs() < 1e-5);
    assert!((mid.u_scale - 2.0).abs() < 1e-5);
    assert!((mid.aspect_ratio - 1.5).abs() < 1e-5);
    assert!((mid.opacity - 0.6).abs() < 1e-5);
    assert!((mid.vertex_group_weight - 0.5).abs() < 1e-5);
}

#[test]
fn subdivide_levels_cyclic_and_catmull() {
    let mut sq = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(2.0, 0.0, 0.0),
        GpPoint::new(2.0, 2.0, 0.0),
        GpPoint::new(0.0, 2.0, 0.0),
    ]);
    sq.cyclic = true;
    let sub2 = gp_subdivide_stroke_v2(&sq, 0.0, 2, false);
    assert_eq!(sub2.points.len(), 4 * 4, "4 * 2^2 = 16 cyclic points");
    let smooth2 = gp_subdivide_stroke_v2(&sq, 0.0, 1, true);
    assert_eq!(smooth2.points.len(), 8);
    assert!(smooth2.points[0].co[0] > 0.0 && smooth2.points[0].co[1] > 0.0, "corners rounded inward");
}

#[test]
fn multiply_parallel_copies_mirror_array_build_dash_tint_color_outline_time() {
    let line = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(2.0, 0.0, 0.0),
    ]);
    let mut stack = GpModifierStack::default();

    let mult = gp_multiply_stroke_v2(&line, 1.0, 3, 0.5, 0.0, 0.5);
    assert_eq!(mult.len(), 3);
    assert!((mult[0].points[0].co[1].abs() - 0.5).abs() < 1e-5);
    assert!((mult[1].points[0].co[1]).abs() < 1e-5);
    assert!((mult[0].points[0].color[3] - 0.5).abs() < 1e-5);
    assert!((mult[1].points[0].color[3] - 1.0).abs() < 1e-5);

    let shifted = GpStroke::new(vec![
        GpPoint::new(1.0, 1.0, 0.0),
        GpPoint::new(2.0, 1.0, 0.0),
    ]);
    let mir = gp_mirror_stroke_v2(&shifted, 'x', true, [true, true, false]);
    assert_eq!(mir.len(), 4, "orig + x + y + xy");

    let arr = gp_array_stroke_v2(
        &line,
        3,
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        Some(2),
    );
    assert_eq!(arr.len(), 3);
    assert_eq!(arr[0].material_index, 0);
    assert_eq!(arr[1].material_index, 2);
    assert!((arr[1].points[0].co[0] - 2.0).abs() < 1e-5);

    stack.modifiers.push(mk_entry(GpModifier::Build {
        mode: GpBuildMode::Concurrent,
        start_frame: 10,
        end_frame: 20,
        fade: true,
        discrete_points: false,
    }));
    let trimmed0 = stack.apply(&line, 0, "ink", &mut Vec::new());
    assert_eq!(trimmed0[0].points.len(), 0);

    let mut seq_stack = GpModifierStack::default();
    seq_stack.modifiers.push(mk_entry(GpModifier::Build {
        mode: GpBuildMode::Sequential,
        start_frame: 0,
        end_frame: 10,
        fade: false,
        discrete_points: false,
    }));
    let s1 = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0), GpPoint::new(1.0, 0.0, 0.0)]);
    let s2 = GpStroke::new(vec![GpPoint::new(0.0, 1.0, 0.0), GpPoint::new(1.0, 1.0, 0.0)]);
    let built = seq_stack.apply_frame(&[s1, s2], 5, "ink", &mut Vec::new());
    assert_eq!(built[0].points.len(), 2, "first stroke completed at midpoint");
    assert_eq!(built[1].points.len(), 0, "second stroke has not started yet");

    let long = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0), GpPoint::new(10.0, 0.0, 0.0)]);
    let dashes = gp_dash_stroke_segments(&long, &[(2.0, 1.0), (1.0, 1.0)], false);
    assert!(dashes.len() >= 3);

    let mut filled = line.clone();
    filled.fill_color = [1.0, 1.0, 1.0, 1.0];
    let tinted = gp_tint_v2(
        &filled,
        [1.0, 1.0, 1.0, 1.0],
        &[(0.0, [1.0, 0.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 1.0, 1.0])],
        true,
    );
    assert!((tinted.points[0].color[0] - 1.0).abs() < 1e-5);
    assert!((tinted.points[1].color[2] - 1.0).abs() < 1e-5);
    assert!((tinted.fill_color[0] - 0.5).abs() < 1e-5);

    let mut red = line.clone();
    red.points[0].color = [1.0, 0.0, 0.0, 1.0];
    let green = gp_color_v2(&red, [1.0, 0.0, 0.0, 1.0], 1.0, 1.0 / 3.0);
    assert!(green.points[0].color[1] > 0.99 && green.points[0].color[0] < 0.01);

    let mut sq = GpStroke::new(vec![
        GpPoint::new(0.0, 0.0, 0.0),
        GpPoint::new(2.0, 0.0, 0.0),
        GpPoint::new(2.0, 0.0, 2.0),
        GpPoint::new(0.0, 0.0, 2.0),
    ]);
    sq.cyclic = true;
    let out_loops = gp_outline_stroke_v2(&sq, [0.0, -1.0, 0.0], 0.4, false, 1);
    assert_eq!(out_loops.len(), 2, "cyclic outline produces outer & inner loops");
    assert!(out_loops[0].cyclic && out_loops[1].cyclic);
    assert_eq!(out_loops[0].points.len(), 8);

    let mut tstack = GpModifierStack::default();
    tstack.modifiers.push(mk_entry(GpModifier::TimeOffset {
        frames: 0,
        mode: GpTimeModeDb::Chain,
        scale: 1.0,
        map: vec![],
        chain_segments: vec![[0, 4, 2], [5, 9, 3]],
    }));
    assert_eq!(tstack.mapped_frame(2), 4);
    assert_eq!(tstack.mapped_frame(7), 12);
    assert_eq!(tstack.mapped_frame(12), 17);

    let arm = GpModifier::Armature {
        invert_vertex_group: false,
        use_bone_envelopes: false,
        preserve_volume: true,
    };
    let la = GpModifier::LineArt {
        params: GpLineArtParams::default(),
    };
    let j_arm = serde_json::to_string(&arm).unwrap();
    let j_la = serde_json::to_string(&la).unwrap();
    assert_eq!(serde_json::from_str::<GpModifier>(&j_arm).unwrap(), arm);
    assert_eq!(serde_json::from_str::<GpModifier>(&j_la).unwrap(), la);
}
