use super::*;

#[test]
fn shortest_path_slerp_duplicate_keys_and_cross_fps_determinism() {
    let q0 = Quat::from_rotation_y(0.1);
    let q1 = -Quat::from_rotation_y(0.3);
    let mid = slerp_shortest_path(q0, q1, 0.5);
    assert!(mid.angle_between(Quat::from_rotation_y(0.2)) < 1e-4);
    assert_eq!(
        slerp_shortest_path(Quat::from_array([0.0; 4]), Quat::IDENTITY, 0.5),
        Quat::IDENTITY
    );

    let keys = normalize_keyframes(vec![
        ScalarKeyframe {
            t: 0.0,
            value: 0.0,
            ease: None,
            bezier: None,
            ..Default::default()
        },
        ScalarKeyframe {
            t: 1.0,
            value: 5.0,
            ease: None,
            bezier: None,
            ..Default::default()
        },
        ScalarKeyframe {
            t: 1.0,
            value: 10.0,
            ease: Some("in_out_cubic".into()),
            bezier: None,
            ..Default::default()
        },
    ])
    .unwrap();
    assert_eq!(keys.len(), 2);
    assert_eq!(interpolate_keyframes_scalar(&keys, 1.0, 0.0), 10.0);
    assert_eq!(sample_time_clamped(5.0, 0.0), 0.0);

    let v_a = interpolate_keyframes_scalar(&keys, 0.5, 0.0);
    let v_b = interpolate_keyframes_scalar(&keys, 12.0 / 24.0, 0.0);
    let v_c = interpolate_keyframes_scalar(&keys, 30.0 / 60.0, 0.0);
    assert_eq!(v_a, v_b);
    assert_eq!(v_b, v_c);
}

#[test]
fn all_penner_anime_curves_wrapped_angles_and_arc_spline_work() {
    for fam in [
        "quad", "cubic", "quart", "quint", "sine", "back", "circ", "bounce", "elastic",
    ] {
        for mode in ["in", "out", "in_out"] {
            let name = format!("{}_{}", mode, fam);
            assert!(is_supported_ease(&name));
            assert!(eval_ease(Some(&name), None, 0.0).abs() < 1e-3);
            assert!((eval_ease(Some(&name), None, 1.0) - 1.0).abs() < 1e-3);
        }
    }
    for preset in [
        "anime_snap",
        "anime_anticipation",
        "anime_overshoot",
        "anime_hold",
        "snappy_in_out",
        "step",
    ] {
        assert!(is_supported_ease(preset));
    }
    assert!(!is_supported_ease("unknown_curve_xyz"));
    assert_eq!(eval_ease(Some("anime_hold"), None, 0.5), 0.0);
    assert!(eval_ease(Some("anime_overshoot"), None, 0.65) > 1.02);

    let wrap_keys = vec![
        ScalarKeyframe {
            t: 0.0,
            value: 170.0,
            ease: Some("linear".into()),
            bezier: None,
            ..Default::default()
        },
        ScalarKeyframe {
            t: 1.0,
            value: -170.0,
            ease: Some("linear".into()),
            bezier: None,
            ..Default::default()
        },
    ];
    let mid_ang = interpolate_keyframes_wrapped_scalar(&wrap_keys, 0.5, 0.0, -180.0, 180.0);
    assert!(
        mid_ang.abs() > 179.0,
        "expected shortest wrap across +-180, got {mid_ang}"
    );

    assert!(normalize_keyframes(vec![ScalarKeyframe {
        t: f32::NAN,
        value: 1.0,
        ease: None,
        bezier: None,
        ..Default::default()
    }])
    .is_err());

    let s0 = Vec3::ZERO;
    let e0 = Vec3::new(2.0, 0.0, 0.0);
    let path_mid = sample_arc_length_path(s0, &[[1.0, 0.0, 1.0]], e0, 0.5);
    assert!(path_mid.total_length > 2.2);
    assert!(path_mid.pos.z > 0.5);

    let retime_knots = [(0.0, 0.0), (1.0, 0.5), (2.0, 2.0)];
    assert!((retime_monotonic_time(1.0, &retime_knots, 2.0).unwrap() - 0.5).abs() < 1e-5);
    assert!((retime_monotonic_time(1.5, &retime_knots, 2.0).unwrap() - 1.25).abs() < 1e-5);
    let reverse_err = retime_monotonic_time(0.5, &[(0.0, 1.0), (1.0, 0.5)], 1.0).unwrap_err();
    assert!(reverse_err.contains("[CHECK]"));
}

fn lin_keys(pairs: &[(f32, f32)]) -> Vec<ScalarKeyframe> {
    pairs
        .iter()
        .map(|&(t, value)| ScalarKeyframe {
            t,
            value,
            ease: Some("linear".into()),
            bezier: None,
            ..Default::default()
        })
        .collect()
}

#[test]
fn fcurve_extrapolation_modes_match_blender_semantics() {
    let keys = lin_keys(&[(0.0, 0.0), (1.0, 10.0)]);

    let legacy = FcurveSpec::default();
    for t in [-2.0, -0.5, 0.0, 0.25, 0.5, 1.0, 1.5, 3.0] {
        assert_eq!(
            interpolate_keyframes_scalar_ex(&keys, t, -99.0, &legacy),
            interpolate_keyframes_scalar(&keys, t, -99.0),
            "t={t}"
        );
    }

    let linear = FcurveSpec {
        extrapolate_before: ExtrapolationMode::Linear,
        extrapolate_after: ExtrapolationMode::Linear,
        modifiers: vec![],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, -0.5, 0.0, &linear) + 5.0).abs() < 1e-4);
    assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &linear) - 15.0).abs() < 1e-4);

    let cycle = FcurveSpec {
        extrapolate_before: ExtrapolationMode::Cycle,
        extrapolate_after: ExtrapolationMode::Cycle,
        modifiers: vec![],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &cycle) - 5.0).abs() < 1e-4);
    assert!((interpolate_keyframes_scalar_ex(&keys, -0.5, 0.0, &cycle) - 5.0).abs() < 1e-4);

    let cycle_off = FcurveSpec {
        extrapolate_before: ExtrapolationMode::CycleWithOffset,
        extrapolate_after: ExtrapolationMode::CycleWithOffset,
        modifiers: vec![],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &cycle_off) - 15.0).abs() < 1e-4);
    assert!((interpolate_keyframes_scalar_ex(&keys, 2.5, 0.0, &cycle_off) - 25.0).abs() < 1e-4);
    assert!((interpolate_keyframes_scalar_ex(&keys, -0.5, 0.0, &cycle_off) + 5.0).abs() < 1e-4);

    let bounce = FcurveSpec {
        extrapolate_before: ExtrapolationMode::Bounce,
        extrapolate_after: ExtrapolationMode::Bounce,
        modifiers: vec![],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 1.25, 0.0, &bounce) - 7.5).abs() < 1e-4);
    assert!((interpolate_keyframes_scalar_ex(&keys, 2.5, 0.0, &bounce) - 5.0).abs() < 1e-4);
    assert!((interpolate_keyframes_scalar_ex(&keys, -0.25, 0.0, &bounce) - 2.5).abs() < 1e-4);
}

#[test]
fn fcurve_modifiers_generator_cycles_noise_limits_stepped_smooth_envelope() {
    let keys = lin_keys(&[(0.0, 0.0), (1.0, 10.0)]);

    let gen = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Generator {
            coefficients: [0.0, 0.0, 1.0, 2.0],
            additive: false,
        })],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &gen) - 2.5).abs() < 1e-4);
    let gen_add = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Generator {
            coefficients: [0.0, 0.0, 1.0, 2.0],
            additive: true,
        })],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &gen_add) - 7.5).abs() < 1e-4);

    let fng = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::FnGenerator {
            kind: FnGeneratorKind::Sine,
            amplitude: 2.0,
            phase: std::f32::consts::FRAC_PI_2,
            frequency: 0.0,
            offset: 1.0,
            additive: false,
        })],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 123.0, 0.0, &fng) - 3.0).abs() < 1e-4);

    let cyc_abs = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Cycles {
            before: 0,
            after: 1,
            mode: CycleRepeatMode::Absolute,
            before_mode: None,
            after_mode: None,
        })],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &cyc_abs) - 5.0).abs() < 1e-4);
    assert!((interpolate_keyframes_scalar_ex(&keys, 2.5, 0.0, &cyc_abs) - 10.0).abs() < 1e-4);
    let cyc_off = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Cycles {
            before: -1,
            after: 1,
            mode: CycleRepeatMode::Offset,
            before_mode: None,
            after_mode: None,
        })],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &cyc_off) - 15.0).abs() < 1e-4);
    assert!((interpolate_keyframes_scalar_ex(&keys, 2.5, 0.0, &cyc_off) - 20.0).abs() < 1e-4);

    let noisy = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Noise {
            scale: 3.0,
            strength: 1.0,
            phase: 0.7,
            depth: 4,
            offset: 0.0,
            modification: NoiseBlendMode::Add,
            roughness: 0.5,
            lacunarity: 2.0,
        })],
        ..Default::default()
    };
    for t in [0.13, 0.37, 0.71, 0.99] {
        let a = interpolate_keyframes_scalar_ex(&keys, t, 0.0, &noisy);
        let b = interpolate_keyframes_scalar_ex(&keys, t, 0.0, &noisy);
        assert_eq!(a, b);
        let base = interpolate_keyframes_scalar(&keys, t, 0.0);
        assert!((a - base).abs() <= 1.0 + 1e-6, "t={t} a={a} base={base}");
    }

    let lim = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Limits { min: Some(0.0), max: Some(5.0), time_min: None, time_max: None })],
        ..Default::default()
    };
    assert_eq!(interpolate_keyframes_scalar_ex(&keys, 1.0, 0.0, &lim), 5.0);
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.25, 0.0, &lim) - 2.5).abs() < 1e-4);

    let stepped = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Stepped {
            step: 0.5,
            offset: 0.0,
            no_before: false,
            no_after: false,
        })],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.7, 0.0, &stepped) - 5.0).abs() < 1e-4);
    assert_eq!(interpolate_keyframes_scalar_ex(&keys, 0.49, 0.0, &stepped), 0.0);

    let env = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Envelope {
            points: vec![(0.0, 1.0), (1.0, 2.0)],
            influence: 1.0,
            midval: 0.0,
            ref_min: 0.0,
            ref_max: 1.0,
            points_minmax: vec![],
        })],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &env) - 7.5).abs() < 1e-4);

    let tri = lin_keys(&[(0.0, 0.0), (1.0, 10.0), (2.0, 0.0)]);
    let smooth = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Smooth { iterations: 1, factor: 1.0, sigma: 0.33, filter_width: 6.0, gaussian: false })],
        ..Default::default()
    };
    assert_eq!(interpolate_keyframes_scalar_ex(&tri, 1.0, 0.0, &smooth), 0.0);
}

#[test]
fn kmot3_correct_bezpart_clamps_handle_time_lengths() {
    let mut v2 = [5.0f32, 10.0];
    let mut v3 = [2.0f32, 2.0];
    correct_bezpart([0.0, 0.0], &mut v2, &mut v3, [2.0, 2.0]);
    assert!((v2[0] - 2.0).abs() < 1e-6 && (v2[1] - 4.0).abs() < 1e-5, "v2={v2:?}");
    let mut a = [0.5f32, 3.0];
    let mut b = [1.5f32, 3.0];
    correct_bezpart([0.0, 0.0], &mut a, &mut b, [2.0, 2.0]);
    assert_eq!(a, [0.5, 3.0]);
    assert_eq!(b, [1.5, 3.0]);
}

#[test]
fn kmot3_bezier_2d_handles_and_auto_clamped_extremum() {
    let mut k0 = ScalarKeyframe::new(0.0, 0.0);
    k0.interpolation = Some(InterpMode::Bezier);
    k0.handle_right = Some([1.0, 3.0]);
    let mut k1 = ScalarKeyframe::new(3.0, 3.0);
    k1.handle_left = Some([2.0, 3.0]);
    let keys = vec![k0, k1];
    let mid = interpolate_keyframes_scalar(&keys, 1.5, 0.0);
    assert!((mid - 2.625).abs() < 1e-3, "mid={mid}");

    let mut k0 = ScalarKeyframe::new(0.0, 0.0);
    k0.interpolation = Some(InterpMode::Bezier);
    k0.handle_right = Some([30.0, -20.0]);
    let mut k1 = ScalarKeyframe::new(3.0, 3.0);
    k1.handle_left = Some([-30.0, 25.0]);
    let keys = vec![k0, k1];
    for t in [0.0, 0.75, 1.5, 2.25, 3.0] {
        let v = interpolate_keyframes_scalar(&keys, t, 0.0);
        assert!(v.is_finite(), "t={t} v={v}");
    }
    assert_eq!(interpolate_keyframes_scalar(&keys, 0.0, 0.0), 0.0);
    assert_eq!(interpolate_keyframes_scalar(&keys, 3.0, 0.0), 3.0);

    let mk = |t: f32, v: f32| {
        let mut k = ScalarKeyframe::new(t, v);
        k.handle_type = HandleType::AutoClamped;
        k
    };
    let keys = vec![mk(0.0, 0.0), mk(1.0, 10.0), mk(2.0, 0.0)];
    let resolved = recompute_auto_handles(&keys, false);
    assert!((resolved[1].handle_left.unwrap()[1] - 10.0).abs() < 1e-6);
    assert!((resolved[1].handle_right.unwrap()[1] - 10.0).abs() < 1e-6);
}

#[test]
fn kmot3_interp_modes_back_elastic_constant_vector() {
    let mut k0 = ScalarKeyframe::new(0.0, 2.0);
    k0.interpolation = Some(InterpMode::Constant);
    let k1 = ScalarKeyframe::new(2.0, 8.0);
    assert_eq!(interpolate_keyframes_scalar(&[k0.clone(), k1.clone()], 1.99, 0.0), 2.0);

    let mut b0 = ScalarKeyframe::new(0.0, 0.0);
    b0.interpolation = Some(InterpMode::Back);
    b0.easing_dir = EasingDir::EaseIn;
    let dip_default = interpolate_keyframes_scalar(&[b0.clone(), ScalarKeyframe::new(1.0, 10.0)], 0.5, 0.0);
    assert!(dip_default < 0.0, "dip={dip_default}");
    b0.back_overshoot = 3.0;
    let dip3 = interpolate_keyframes_scalar(&[b0.clone(), ScalarKeyframe::new(1.0, 10.0)], 0.5, 0.0);
    assert!((dip3 - dip_default).abs() > 0.5, "dip3={dip3} dip={dip_default}");

    let mut e0 = ScalarKeyframe::new(0.0, 0.0);
    e0.interpolation = Some(InterpMode::Elastic);
    e0.easing_dir = EasingDir::EaseOut;
    e0.elastic_period = 0.45;
    e0.elastic_amplitude = 2.0;
    let keys = vec![e0, ScalarKeyframe::new(1.0, 10.0)];
    assert_eq!(interpolate_keyframes_scalar(&keys, 0.0, 0.0), 0.0);
    assert_eq!(interpolate_keyframes_scalar(&keys, 1.0, 0.0), 10.0);
    let legacy = eval_penner_ease(Some("out_elastic"), 0.37);
    let paramd = interpolate_keyframes_scalar(&keys, 0.37, 0.0) / 10.0;
    assert!((paramd - legacy).abs() > 0.02, "param={paramd} legacy={legacy}");

    let mut v0 = ScalarKeyframe::new(0.0, 0.0);
    v0.handle_type = HandleType::Vector;
    v0.handle_right = Some([0.1, -99.0]);
    let mut v1 = ScalarKeyframe::new(3.0, 9.0);
    v1.handle_type = HandleType::Vector;
    v1.handle_left = Some([2.9, 99.0]);
    let keys = vec![v0, v1];
    let v = interpolate_keyframes_scalar(&keys, 1.5, 0.0);
    assert!((v - 4.5).abs() < 1e-3, "vector mid={v}");

    let mut g = ScalarKeyframe::new(0.0, 0.0);
    assert_eq!(g.keyframe_type, KeyframeType::Keyframe);
    g.keyframe_type = KeyframeType::Breakdown;
    assert_eq!(g.keyframe_type, KeyframeType::Breakdown);
}

#[test]
fn kmot4_modifier_common_props_range_influence_and_stack_order() {
    let keys = lin_keys(&[(0.0, 0.0), (1.0, 10.0)]);
    let gen = FcurveModifier::Generator {
        coefficients: [0.0, 0.0, 1.0, 2.0],
        additive: false,
    };

    let half = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::with_influence(gen.clone(), 0.5)],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &half) - 3.75).abs() < 1e-4);

    let ranged = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::with_range(gen.clone(), 0.25, 0.75, 0.0, 0.0)],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.1, 0.0, &ranged) - 1.0).abs() < 1e-4);
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &ranged) - 2.5).abs() < 1e-4);

    let ramped = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::with_range(gen.clone(), 0.0, 1.0, 0.4, 0.0)],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.2, 0.0, &ramped) - 2.1).abs() < 1e-4);

    let mut disabled = FcurveModifierEntry::new(gen.clone());
    disabled.enabled = false;
    let off = FcurveSpec {
        modifiers: vec![disabled],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &off) - 5.0).abs() < 1e-4);

    let lim = FcurveModifier::Limits {
        min: Some(0.0),
        max: Some(2.0),
        time_min: None,
        time_max: None,
    };
    let gen_then_lim = FcurveSpec {
        modifiers: vec![
            FcurveModifierEntry::new(gen.clone()),
            FcurveModifierEntry::new(lim.clone()),
        ],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 1.0, 0.0, &gen_then_lim) - 2.0).abs() < 1e-4);
    let lim_then_gen = FcurveSpec {
        modifiers: vec![
            FcurveModifierEntry::new(lim),
            FcurveModifierEntry::new(gen),
        ],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 1.0, 0.0, &lim_then_gen) - 3.0).abs() < 1e-4);
}

#[test]
fn kmot4_fn_additive_noise_modes_envelope_blender_gaussian_and_samples() {
    let keys = lin_keys(&[(0.0, 0.0), (1.0, 10.0)]);

    let fng_add = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::FnGenerator {
            kind: FnGeneratorKind::Sine,
            amplitude: 2.0,
            phase: std::f32::consts::FRAC_PI_2,
            frequency: 0.0,
            offset: 1.0,
            additive: true,
        })],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &fng_add) - 8.0).abs() < 1e-4);

    let mk_noise = |mode: NoiseBlendMode| FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Noise {
            scale: 3.0,
            strength: 2.0,
            phase: 0.7,
            depth: 4,
            offset: 0.0,
            modification: mode,
            roughness: 0.5,
            lacunarity: 2.0,
        })],
        ..Default::default()
    };
    for t in [0.21, 0.5, 0.83] {
        let base = interpolate_keyframes_scalar(&keys, t, 0.0);
        let add = interpolate_keyframes_scalar_ex(&keys, t, 0.0, &mk_noise(NoiseBlendMode::Add));
        let sub = interpolate_keyframes_scalar_ex(&keys, t, 0.0, &mk_noise(NoiseBlendMode::Subtract));
        assert!(((add - base) + (sub - base)).abs() < 1e-5, "t={t} add={add} sub={sub} base={base}");
        let mul = interpolate_keyframes_scalar_ex(&keys, t, 0.0, &mk_noise(NoiseBlendMode::Multiply));
        assert!(mul.is_finite());
    }

    let env = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Envelope {
            points: vec![],
            influence: 1.0,
            midval: 0.0,
            ref_min: 0.0,
            ref_max: 10.0,
            points_minmax: vec![(0.0, 0.0, 2.0), (1.0, 2.0, 4.0)],
        })],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &env) - 2.0).abs() < 1e-4);

    let spike = lin_keys(&[(0.0, 0.0), (1.0, 10.0), (2.0, 0.0), (3.0, 0.0), (4.0, 0.0)]);
    let gauss = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Smooth {
            iterations: 0,
            factor: 0.0,
            sigma: 0.33,
            filter_width: 2.0,
            gaussian: true,
        })],
        ..Default::default()
    };
    let smoothed = interpolate_keyframes_scalar_ex(&spike, 1.0, 0.0, &gauss);
    assert!(smoothed > 2.0 && smoothed < 8.0, "gaussian smoothed spike={smoothed}");

    let sampled = FcurveSpec {
        samples: vec![[0.0, 0.0], [1.0, 4.0], [2.0, 4.0]],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &sampled) - 2.0).abs() < 1e-4);
    assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &sampled) - 4.0).abs() < 1e-4);

    let legacy_json = r#"{"extrapolateBefore":"constant","extrapolateAfter":"constant","modifiers":[{"type":"generator","coefficients":[0,0,1,2],"additive":false}]}"#;
    let spec: FcurveSpec = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(spec.modifiers.len(), 1);
    assert!(spec.modifiers[0].enabled);
    assert_eq!(spec.modifiers[0].influence, 1.0);
    assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &spec) - 2.5).abs() < 1e-4);
}

#[test]
fn mot04_mot05_fmodifiers_and_asymmetric_split_handles() {
    assert!((fn_generator_eval(FnGeneratorKind::Tan, 0.0) - 0.0).abs() < 1e-5);
    assert!((fn_generator_eval(FnGeneratorKind::Sqrt, 9.0) - 3.0).abs() < 1e-5);
    assert!((fn_generator_eval(FnGeneratorKind::Ln, std::f32::consts::E) - 1.0).abs() < 1e-5);
    assert!((fn_generator_eval(FnGeneratorKind::Sinc, 0.0) - 1.0).abs() < 1e-5);

    let keys = vec![
        ScalarKeyframe { t: 0.0, value: 0.0, ..Default::default() },
        ScalarKeyframe { t: 1.0, value: 10.0, ..Default::default() },
    ];
    let mirror = FcurveSpec {
        modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Cycles {
            before: 0,
            after: -1,
            mode: CycleRepeatMode::Absolute,
            before_mode: Some(CycleRepeatMode::Absolute),
            after_mode: Some(CycleRepeatMode::Mirror),
        })],
        ..Default::default()
    };
    assert!((interpolate_keyframes_scalar_ex(&keys, 1.25, 0.0, &mirror) - 7.5).abs() < 1e-4);

    let asym = vec![
        ScalarKeyframe {
            t: 0.0,
            value: 0.0,
            handle_left_type: Some(HandleType::Free),
            handle_right_type: Some(HandleType::Vector),
            ..Default::default()
        },
        ScalarKeyframe {
            t: 1.0,
            value: 4.0,
            handle_left_type: Some(HandleType::AutoClamped),
            handle_right_type: Some(HandleType::Free),
            ..Default::default()
        },
        ScalarKeyframe { t: 2.0, value: 2.0, ..Default::default() },
    ];
    let v = interpolate_keyframes_scalar_ex(&asym, 0.5, 0.0, &FcurveSpec::default());
    assert!(v.is_finite() && v > 0.0 && v < 4.0);
}
