use super::*;

#[test]
fn dag_keying_suite_analytic_5() {
    let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, img);
        let id = node.id.clone();
        let dag = CompositorDag {
            nodes: vec![aov_node("src", AovChannel::Combined), node],
            links: vec![link("src", "image", &id, "image")],
        };
        dag.evaluate_output(&id, "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone()
    };
    let px2 = |r: f32, g: f32, b: f32, r2: f32, g2: f32, b2: f32| -> FloatImage {
        FloatImage {
            width: 2,
            height: 1,
            data: vec![r, g, b, 1.0, r2, g2, b2, 1.0],
        }
    };
    let out = run1(
        DagNode {
            id: "ck".into(),
            kind: DagNodeKind::ChromaKey {
                key_color: [0.0, 1.0, 0.0],
                threshold: 0.4,
                smoothness: 0.1,
            },
        },
        px2(0.0, 1.0, 0.0, 1.0, 0.0, 0.0),
    );
    assert_eq!(out.data[3], 0.0, "chroma key pixel transparent");
    assert_eq!(out.data[7], 1.0, "chroma red opaque");
    assert_eq!(out.data[4], 1.0, "chroma red premul preserved");

    let out = run1(
        DagNode {
            id: "key".into(),
            kind: DagNodeKind::Keying {
                key_color: [0.0, 1.0, 0.0],
                clip_black: 0.05,
                clip_white: 0.5,
                despill_strength: 1.0,
                dilate: 0,
                feather_radius: 0,
                preblur_radius: 0,
            },
        },
        px2(0.1, 0.9, 0.1, 1.0, 0.0, 0.0),
    );
    assert!(out.data[3] < 0.1, "keying near-key alpha: {}", out.data[3]);
    assert_eq!(out.data[7], 1.0, "keying far alpha");

    let out = run1(
        DagNode {
            id: "chk".into(),
            kind: DagNodeKind::ChannelKey {
                channel: KeyChannel::Red,
                low: 0.25,
                high: 0.75,
            },
        },
        gray(3, 1, &[0.0, 0.5, 1.0]),
    );
    assert_eq!(out.data[3], 0.0);
    assert!((out.data[7] - 0.5).abs() < 1e-6, "channel mid alpha: {}", out.data[7]);
    assert_eq!(out.data[11], 1.0);

    let out = run1(
        DagNode {
            id: "lk".into(),
            kind: DagNodeKind::LuminanceKey {
                low: 0.25,
                high: 0.75,
            },
        },
        gray(3, 1, &[0.0, 0.5, 1.0]),
    );
    assert!((out.data[7] - 0.5).abs() < 1e-6, "luma mid alpha: {}", out.data[7]);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(2, 1, &[0.25, 0.75]));
    inputs.insert(AovChannel::Specular, gray(2, 1, &[0.25, 0.0]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("a", AovChannel::Combined),
            aov_node("b", AovChannel::Specular),
            DagNode {
                id: "dk".into(),
                kind: DagNodeKind::DifferenceKey {
                    low: 0.05,
                    high: 0.5,
                },
            },
        ],
        links: vec![
            link("a", "image", "dk", "image_a"),
            link("b", "image", "dk", "image_b"),
        ],
    };
    let out = dag
        .evaluate_output("dk", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data[3], 0.0, "identical pixels keyed out");
    assert_eq!(out.data[7], 1.0, "different pixels keyed in");

    let out = run1(
        DagNode {
            id: "sp".into(),
            kind: DagNodeKind::ColorSpill {
                key_color: [0.0, 1.0, 0.0],
                balance: 0.0,
                strength: 1.0,
            },
        },
        FloatImage {
            width: 1,
            height: 1,
            data: vec![0.2, 0.9, 0.2, 1.0],
        },
    );
    assert!((out.data[1] - 0.2).abs() < 1e-6, "despilled g: {}", out.data[1]);

    let out = run1(
        DagNode {
            id: "dist".into(),
            kind: DagNodeKind::DistanceKey {
                key_color: [1.0, 0.0, 0.0],
                low: 0.0,
                high: 1.0,
            },
        },
        px2(1.0, 0.0, 0.0, 0.0, 0.0, 1.0),
    );
    assert_eq!(out.data[3], 0.0);
    let t = (2.0f32 / 3.0).sqrt();
    let want_a = t * t * (3.0 - 2.0 * t);
    assert!((out.data[7] - want_a).abs() < 1e-6, "distance alpha: {}", out.data[7]);

    let out = run1(
        DagNode {
            id: "ks".into(),
            kind: DagNodeKind::KeyingScreen {
                key_color: [0.0, 1.0, 0.0],
            },
        },
        px2(0.0, 1.0, 0.0, 1.0, 0.0, 0.0),
    );
    assert_eq!(out.data[0], 0.0);
    assert_eq!(out.data[4], 1.0);
}

#[test]
fn dag_cryptomatte_idmask_analytic_5() {
    use crate::compositor::algos::murmur3_x64_128;
    assert_eq!(murmur3_x64_128(b"", 0), (0, 0));
    let hero = cryptomatte_name_to_float("Hero");
    assert_eq!(hero, cryptomatte_name_to_float("Hero"), "deterministic");
    assert_ne!(hero, cryptomatte_name_to_float("Sidekick"), "names differ");
    assert!(hero.is_finite());

    let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, img);
        let id = node.id.clone();
        let dag = CompositorDag {
            nodes: vec![aov_node("src", AovChannel::Combined), node],
            links: vec![link("src", "image", &id, "image")],
        };
        dag.evaluate_output(&id, "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone()
    };
    let out = run1(
        DagNode {
            id: "cm".into(),
            kind: DagNodeKind::Cryptomatte {
                names: vec![],
                ids: vec![0.5],
                tolerance: 0.0,
            },
        },
        gray(2, 1, &[0.5, 0.25]),
    );
    assert_eq!(out.data[0], 1.0);
    assert_eq!(out.data[4], 0.0);

    let img = FloatImage {
        width: 2,
        height: 1,
        data: vec![hero, 0.0, 0.0, 1.0, 0.25, 0.0, 0.0, 1.0],
    };
    let out = run1(
        DagNode {
            id: "cm".into(),
            kind: DagNodeKind::Cryptomatte {
                names: vec!["Hero".to_string()],
                ids: vec![],
                tolerance: 0.0,
            },
        },
        img,
    );
    assert_eq!(out.data[0], 1.0);
    assert_eq!(out.data[4], 0.0);

    let out = run1(
        DagNode {
            id: "cm".into(),
            kind: DagNodeKind::Cryptomatte {
                names: vec![],
                ids: vec![],
                tolerance: 0.0,
            },
        },
        gray(1, 1, &[0.5]),
    );
    assert_eq!(out.data[0], 0.0);

    let out = run1(
        DagNode {
            id: "idm".into(),
            kind: DagNodeKind::IdMask { index: 2 },
        },
        gray(3, 1, &[1.0, 2.0, 3.0]),
    );
    assert_eq!(out.data[0], 0.0);
    assert_eq!(out.data[4], 1.0);
    assert_eq!(out.data[8], 0.0);
}

#[test]
fn dag_transform_family_analytic_6() {
    let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, img);
        let id = node.id.clone();
        let dag = CompositorDag {
            nodes: vec![aov_node("src", AovChannel::Combined), node],
            links: vec![link("src", "image", &id, "image")],
        };
        dag.evaluate_output(&id, "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone()
    };
    let out = run1(
        DagNode {
            id: "tr".into(),
            kind: DagNodeKind::Translate { x: 1.0, y: 0.0 },
        },
        gray(3, 1, &[1.0, 0.0, 0.0]),
    );
    assert_eq!(out.data, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
    let out = run1(
        DagNode {
            id: "fl".into(),
            kind: DagNodeKind::Flip {
                axis: FlipAxis::X,
            },
        },
        gray(3, 1, &[1.0, 0.0, 0.0]),
    );
    assert_eq!(out.data[8], 1.0, "flip x impulse at right");
    assert_eq!(out.data[0], 0.0);
    let out = run1(
        DagNode {
            id: "rot".into(),
            kind: DagNodeKind::Rotate { angle_deg: 180.0 },
        },
        gray(3, 1, &[1.0, 0.0, 0.0]),
    );
    assert!((out.data[8] - 1.0).abs() < 1e-5, "rot180 impulse right: {}", out.data[8]);
    assert!(out.data[0].abs() < 1e-5, "rot180 left empty");
    let out = run1(
        DagNode {
            id: "scl".into(),
            kind: DagNodeKind::Scale {
                scale_x: 2.0,
                scale_y: 1.0,
            },
        },
        gray(4, 1, &[0.0, 1.0, 0.0, 0.0]),
    );
    assert!((out.data[2 * 4] - 0.25).abs() < 1e-6, "scale2 x2: {}", out.data[2 * 4]);
    let out = run1(
        DagNode {
            id: "crp".into(),
            kind: DagNodeKind::Crop {
                x: 1,
                y: 0,
                width: 2,
                height: 1,
            },
        },
        gray(3, 1, &[9.0, 8.0, 7.0]),
    );
    assert_eq!((out.width, out.height), (2, 1));
    assert_eq!(out.data[0], 8.0);
    assert_eq!(out.data[4], 7.0);
    let out = run1(
        DagNode {
            id: "tf".into(),
            kind: DagNodeKind::Transform {
                translate_x: 0.0,
                translate_y: 0.0,
                angle_deg: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
            },
        },
        gray(2, 1, &[0.3, 0.7]),
    );
    assert_eq!(out.data, gray(2, 1, &[0.3, 0.7]).data);
}

#[test]
fn dag_corner_displace_lens_mapuv_analytic_6() {
    let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, img);
        let id = node.id.clone();
        let dag = CompositorDag {
            nodes: vec![aov_node("src", AovChannel::Combined), node],
            links: vec![link("src", "image", &id, "image")],
        };
        dag.evaluate_output(&id, "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone()
    };
    let img = gray(3, 3, &[0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0]);
    let out = run1(
        DagNode {
            id: "cp".into(),
            kind: DagNodeKind::CornerPin {
                top_left: [0.0, 0.0],
                top_right: [2.0, 0.0],
                bottom_right: [2.0, 2.0],
                bottom_left: [0.0, 2.0],
            },
        },
        img.clone(),
    );
    assert_eq!(out.data, img.data);
    let mut impulse = vec![0.0f32; 9];
    impulse[4] = 1.0;
    let out = run1(
        DagNode {
            id: "cp".into(),
            kind: DagNodeKind::CornerPin {
                top_left: [1.0, 0.0],
                top_right: [3.0, 0.0],
                bottom_right: [3.0, 2.0],
                bottom_left: [1.0, 2.0],
            },
        },
        gray(3, 3, &impulse),
    );
    assert!((out.data[(1 * 3 + 2) * 4] - 1.0).abs() < 1e-5, "pinned impulse right: {}", out.data[(1 * 3 + 2) * 4]);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(3, 1, &[0.0, 1.0, 0.0]));
    inputs.insert(
        AovChannel::Specular,
        FloatImage {
            width: 3,
            height: 1,
            data: vec![1.0, 0.5, 0.0, 1.0, 1.0, 0.5, 0.0, 1.0, 1.0, 0.5, 0.0, 1.0],
        },
    );
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            aov_node("disp", AovChannel::Specular),
            DagNode {
                id: "dis".into(),
                kind: DagNodeKind::Displace {
                    scale_x: 1.0,
                    scale_y: 1.0,
                },
            },
        ],
        links: vec![
            link("src", "image", "dis", "image"),
            link("disp", "image", "dis", "displacement"),
        ],
    };
    let out = dag
        .evaluate_output("dis", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data[0], 1.0, "displace pulls impulse left in dst");
    assert_eq!(out.data[4], 0.0);

    let ramp = gray(5, 1, &[0.0, 0.25, 0.5, 0.75, 1.0]);
    let out = run1(
        DagNode {
            id: "lens".into(),
            kind: DagNodeKind::LensDistortion {
                distortion: 0.0,
                dispersion: 0.0,
                fit: false,
                jitter: 0.0,
            },
        },
        ramp.clone(),
    );
    assert_eq!(out.data, ramp.data);
    let out = run1(
        DagNode {
            id: "lens".into(),
            kind: DagNodeKind::LensDistortion {
                distortion: 0.5,
                dispersion: 0.0,
                fit: false,
                jitter: 0.0,
            },
        },
        ramp,
    );
    assert!(out.data[0] > 0.05 && out.data[0] < 0.15, "barrel corner: {}", out.data[0]);
    assert_eq!(out.data[2 * 4], 0.5, "lens center unchanged");

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(2, 1, &[0.0, 1.0]));
    inputs.insert(
        AovChannel::Specular,
        FloatImage {
            width: 2,
            height: 1,
            data: vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        },
    );
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            aov_node("uv", AovChannel::Specular),
            DagNode {
                id: "muv".into(),
                kind: DagNodeKind::MapUv,
            },
        ],
        links: vec![
            link("src", "image", "muv", "image"),
            link("uv", "image", "muv", "uv"),
        ],
    };
    let out = dag
        .evaluate_output("muv", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data[0], 1.0);
    assert_eq!(out.data[4], 0.0);
}

#[test]
fn dag_tracking_family_analytic_6() {
    let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, img);
        let id = node.id.clone();
        let dag = CompositorDag {
            nodes: vec![aov_node("src", AovChannel::Combined), node],
            links: vec![link("src", "image", &id, "image")],
        };
        dag.evaluate_output(&id, "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone()
    };
    let img = gray(3, 1, &[0.2, 0.5, 0.9]);
    let out = run1(
        DagNode {
            id: "md".into(),
            kind: DagNodeKind::MovieDistortion {
                distortion: 0.0,
                dispersion: 0.0,
                fit: false,
            },
        },
        img.clone(),
    );
    assert_eq!(out.data, img.data);

    let mut impulse = vec![0.0f32; 9];
    impulse[4] = 1.0;
    let out = run1(
        DagNode {
            id: "ptd".into(),
            kind: DagNodeKind::PlaneTrackDeform {
                track_corners: [[1.0, 0.0], [3.0, 0.0], [3.0, 2.0], [1.0, 2.0]],
                width: 3,
                height: 3,
            },
        },
        gray(3, 3, &impulse),
    );
    assert!((out.data[(1 * 3 + 0) * 4] - 1.0).abs() < 1e-5, "plane impulse: {}", out.data[(1 * 3) * 4]);

    let out = run1(
        DagNode {
            id: "stab".into(),
            kind: DagNodeKind::Stabilize2D {
                translation_x: 1.0,
                translation_y: 0.0,
                rotation_deg: 0.0,
                scale: 1.0,
            },
        },
        gray(3, 1, &[1.0, 0.0, 0.0]),
    );
    assert_eq!(out.data[4], 1.0, "stabilized impulse moved right");

    let dag = CompositorDag {
        nodes: vec![DagNode {
            id: "trk".into(),
            kind: DagNodeKind::TrackPosition {
                points: vec![[0.0, 0.0, 10.0], [10.0, 100.0, 10.0]],
            },
        }],
        links: vec![],
    };
    let ctx = DagEvalContext {
        frame: 5,
        time_s: 0.0,
        passes: BTreeMap::new(),
        strip: None,
    };
    let all = dag.evaluate_ctx(&ctx, DagEvalBackend::Cpu).unwrap();
    assert_eq!(all.get("trk.position").unwrap(), &DagValue::Vector([50.0, 10.0, 0.0]));
}

#[test]
fn dag_blendmix_analytic_7() {
    let solid = |px: [f32; 4]| FloatImage {
        width: 1,
        height: 1,
        data: px.to_vec(),
    };
    let run = |mode: BlendMode16, a: [f32; 4], b: [f32; 4]| -> [f32; 4] {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, solid(a));
        inputs.insert(AovChannel::Specular, solid(b));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("base", AovChannel::Combined),
                aov_node("blend", AovChannel::Specular),
                DagNode {
                    id: "bm".into(),
                    kind: DagNodeKind::BlendMix {
                        mode,
                        factor: 1.0,
                    },
                },
            ],
            links: vec![
                link("base", "image", "bm", "image_a"),
                link("blend", "image", "bm", "image_b"),
            ],
        };
        let out = dag
            .evaluate_output("bm", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        [out.data[0], out.data[1], out.data[2], out.data[3]]
    };
    let g = |v: f32| [v, v, v, 1.0];
    assert!((run(BlendMode16::Multiply, g(0.5), g(0.5))[0] - 0.25).abs() < 1e-6);
    assert!((run(BlendMode16::Screen, g(0.5), g(0.5))[0] - 0.75).abs() < 1e-6);
    assert!((run(BlendMode16::Overlay, g(0.25), g(0.75))[0] - 0.375).abs() < 1e-6);
    assert!((run(BlendMode16::HardLight, g(0.25), g(0.75))[0] - 0.8125).abs() < 1e-6);
    assert!((run(BlendMode16::Difference, g(0.75), g(0.25))[0] - 0.5).abs() < 1e-6);
    assert!((run(BlendMode16::ColorDodge, g(0.5), g(0.5))[0] - 1.0).abs() < 1e-6);
    assert!((run(BlendMode16::ColorBurn, g(0.5), g(0.5))[0]).abs() < 1e-6);
    assert!((run(BlendMode16::SoftLight, g(0.5), g(0.5))[0] - 0.5).abs() < 1e-6);
    let out = run(BlendMode16::Hue, g(0.5), [1.0, 0.0, 0.0, 1.0]);
    assert!((out[0] - 0.5).abs() < 1e-6 && (out[1] - 0.5).abs() < 1e-6, "hue gray: {out:?}");
    let out = run(BlendMode16::Luminosity, g(0.5), [1.0, 0.0, 0.0, 1.0]);
    assert!((out[0] - 1.0).abs() < 1e-6, "luminosity takes blend value: {out:?}");
}

#[test]
fn dag_math_vector_analytic_7() {
    let math = |op: MathOp, a: f32, b: f32, c: f32, clamp: bool| -> f32 {
        let dag = CompositorDag {
            nodes: vec![DagNode {
                id: "m".into(),
                kind: DagNodeKind::Math {
                    op,
                    value_a: a,
                    value_b: b,
                    value_c: c,
                    clamp,
                },
            }],
            links: vec![],
        };
        match dag
            .evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
            .unwrap()
            .get("m.value")
            .unwrap()
        {
            DagValue::Float(v) => *v,
            other => panic!("math not float: {other:?}"),
        }
    };
    assert_eq!(math(MathOp::Power, 2.0, 10.0, 0.0, false), 1024.0);
    assert_eq!(math(MathOp::Divide, 1.0, 0.0, 0.0, false), 0.0);
    assert_eq!(math(MathOp::Modulo, -5.0, 3.0, 0.0, false), 1.0);
    assert!((math(MathOp::PingPong, 1.25, 1.0, 0.0, false) - 0.75).abs() < 1e-6);
    assert_eq!(math(MathOp::SmoothMin, 1.0, 0.5, 2.0, false), 1.0);
    assert_eq!(math(MathOp::LessThan, 1.0, 2.0, 0.0, false), 1.0);
    assert!((math(MathOp::Sine, std::f32::consts::FRAC_PI_2, 0.0, 0.0, false) - 1.0).abs() < 1e-6);
    assert_eq!(math(MathOp::Exponent, 2.0, 0.0, 0.0, true), 1.0, "clamp caps at 1");
    assert_eq!(math(MathOp::MultiplyAdd, 2.0, 3.0, 4.0, false), 10.0);
    assert!((math(MathOp::ToDegrees, std::f32::consts::PI, 0.0, 0.0, false) - 180.0).abs() < 1e-4);

    let vmath = |op: VectorMathOp, a: [f32; 3], b: [f32; 3]| -> DagValue {
        let dag = CompositorDag {
            nodes: vec![DagNode {
                id: "vm".into(),
                kind: DagNodeKind::VectorMath {
                    op,
                    vector_a: a,
                    vector_b: b,
                    scale: 1.0,
                },
            }],
            links: vec![],
        };
        let all = dag
            .evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
            .unwrap();
        all.values().next().unwrap().clone()
    };
    assert_eq!(
        vmath(VectorMathOp::CrossProduct, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        DagValue::Vector([0.0, 0.0, 1.0])
    );
    assert_eq!(
        vmath(VectorMathOp::DotProduct, [1.0, 2.0, 3.0], [4.0, 5.0, 6.0]),
        DagValue::Float(32.0)
    );
    assert_eq!(
        vmath(VectorMathOp::Normalize, [3.0, 0.0, 0.0], [0.0; 3]),
        DagValue::Vector([1.0, 0.0, 0.0])
    );
    assert_eq!(
        vmath(VectorMathOp::Project, [2.0, 2.0, 0.0], [1.0, 0.0, 0.0]),
        DagValue::Vector([2.0, 0.0, 0.0])
    );
    assert_eq!(
        vmath(VectorMathOp::Length, [3.0, 4.0, 0.0], [0.0; 3]),
        DagValue::Float(5.0)
    );
}

#[test]
fn dag_maprange_clamp_ramp_curve_analytic_7() {
    let run = |node: DagNode| -> DagValue {
        let id = node.id.clone();
        let dag = CompositorDag {
            nodes: vec![node],
            links: vec![],
        };
        dag.evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
            .unwrap()
            .get(&id)
            .cloned()
            .unwrap_or_else(|| {
                dag.evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
                    .unwrap()
                    .values()
                    .next()
                    .unwrap()
                    .clone()
            })
    };
    let f = |node: DagNode| -> f32 {
        match run(node) {
            DagValue::Float(v) => v,
            other => panic!("expected float, got {other:?}"),
        }
    };
    assert_eq!(
        f(DagNode {
            id: "mr".into(),
            kind: DagNodeKind::MapRange {
                value: 0.5,
                from_min: 0.0,
                from_max: 1.0,
                to_min: 10.0,
                to_max: 20.0,
                interpolation: MapRangeInterp::Linear,
                clamp: true,
                stepped_step: 0.25,
            },
        }),
        15.0
    );
    assert_eq!(
        f(DagNode {
            id: "mr".into(),
            kind: DagNodeKind::MapRange {
                value: 0.3,
                from_min: 0.0,
                from_max: 1.0,
                to_min: 0.0,
                to_max: 100.0,
                interpolation: MapRangeInterp::Stepped,
                clamp: true,
                stepped_step: 0.25,
            },
        }),
        25.0
    );
    assert_eq!(
        f(DagNode {
            id: "mr".into(),
            kind: DagNodeKind::MapRange {
                value: 0.5,
                from_min: 0.0,
                from_max: 1.0,
                to_min: 10.0,
                to_max: 20.0,
                interpolation: MapRangeInterp::Smoothstep,
                clamp: true,
                stepped_step: 0.25,
            },
        }),
        15.0
    );
    assert_eq!(
        f(DagNode {
            id: "cl".into(),
            kind: DagNodeKind::Clamp {
                clamp_type: ClampType::MinMax,
                value: 2.0,
                min: 0.0,
                max: 1.0,
            },
        }),
        1.0
    );
    assert!((f(DagNode {
        id: "cl".into(),
        kind: DagNodeKind::Clamp {
            clamp_type: ClampType::Range,
            value: 1.25,
            min: 0.0,
            max: 1.0,
        },
    }) - 0.25)
        .abs()
        < 1e-6);
    let ramp = |interp: ColorRampInterp, factor: f32| -> [f32; 4] {
        match run(DagNode {
            id: "cr".into(),
            kind: DagNodeKind::ColorRamp {
                stops: vec![
                    ColorStop {
                        position: 0.0,
                        color: [1.0, 0.0, 0.0, 1.0],
                    },
                    ColorStop {
                        position: 1.0,
                        color: [0.0, 0.0, 1.0, 1.0],
                    },
                ],
                interpolation: interp,
                factor,
            },
        }) {
            DagValue::Color(c) => c,
            other => panic!("expected color, got {other:?}"),
        }
    };
    assert_eq!(ramp(ColorRampInterp::Linear, 0.5), [0.5, 0.0, 0.5, 1.0]);
    assert_eq!(ramp(ColorRampInterp::Constant, 0.25), [1.0, 0.0, 0.0, 1.0]);
    assert!((f(DagNode {
        id: "fc".into(),
        kind: DagNodeKind::FloatCurve {
            points: vec![[0.0, 0.0], [1.0, 10.0]],
            value: 0.5,
        },
    }) - 5.0)
        .abs()
        < 1e-6);
}

#[test]
fn dag_procedural_textures_analytic_7() {
    let run = |node: DagNode| -> FloatImage {
        let id = node.id.clone();
        let dag = CompositorDag {
            nodes: vec![node],
            links: vec![],
        };
        dag.evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
            .unwrap()
            .get(&format!("{id}.image"))
            .unwrap()
            .as_image()
            .unwrap()
            .clone()
    };
    let out = run(DagNode {
        id: "chk".into(),
        kind: DagNodeKind::CheckerTexture {
            width: 4,
            height: 4,
            color1: [1.0, 0.0, 0.0],
            color2: [0.0, 0.0, 1.0],
            cell_size: 2,
        },
    });
    assert_eq!(&out.data[0..3], &[1.0, 0.0, 0.0], "checker origin color1");
    assert_eq!(&out.data[8..11], &[0.0, 0.0, 1.0], "checker x=2 color2");
    assert_eq!(&out.data[((2 * 4 + 2) * 4)..((2 * 4 + 2) * 4 + 3)], &[1.0, 0.0, 0.0], "checker diag color1");

    let out = run(DagNode {
        id: "grd".into(),
        kind: DagNodeKind::GradientTexture {
            gradient_type: GradientType::Linear,
            width: 3,
            height: 1,
        },
    });
    assert_eq!(out.data[0], 0.0);
    assert!((out.data[4] - 0.5).abs() < 1e-6);
    assert!((out.data[8] - 1.0).abs() < 1e-6);

    let out = run(DagNode {
        id: "wav".into(),
        kind: DagNodeKind::WaveTexture {
            width: 4,
            height: 1,
            wave_type: WaveType::Bands,
            bands_direction: BandsDirection::X,
            profile: WaveProfile::Sine,
            scale: 1.0,
            distortion: 0.0,
            detail: 2,
            detail_scale: 0.5,
            phase_offset: 0.0,
            seed: 0,
        },
    });
    assert!((out.data[0] - 0.5).abs() < 1e-6, "wave phase0: {}", out.data[0]);
    assert!((out.data[4] - 1.0).abs() < 1e-6, "wave quarter: {}", out.data[4]);

    let out = run(DagNode {
        id: "brk".into(),
        kind: DagNodeKind::BrickTexture {
            width: 16,
            height: 16,
            color1: [0.8, 0.2, 0.1],
            color2: [0.1, 0.2, 0.8],
            mortar_color: [0.5, 0.5, 0.5],
            offset: 0.5,
            offset_frequency: 2,
            squash: 1.0,
            squash_frequency: 2,
            brick_width: 8,
            row_height: 8,
            mortar_size: 1,
            bias: 0.0,
            seed: 0,
        },
    });
    let center = (4 * 16 + 4) * 4;
    assert!((out.data[center] - 0.45).abs() < 1e-6, "brick center blend r: {}", out.data[center]);
    assert_eq!(&out.data[(4 * 16) * 4..(4 * 16) * 4 + 3], &[0.5, 0.5, 0.5], "mortar column");

    let wn = |seed: u32| {
        run(DagNode {
            id: "wn".into(),
            kind: DagNodeKind::WhiteNoise {
                width: 4,
                height: 4,
                seed,
            },
        })
    };
    let a = wn(7);
    let b = wn(7);
    assert_eq!(a.data, b.data, "white noise deterministic");
    assert!(a.data.iter().all(|v| (0.0..=1.0).contains(v)));
    let nz = |seed: u32| {
        run(DagNode {
            id: "nz".into(),
            kind: DagNodeKind::NoiseTexture {
                width: 4,
                height: 4,
                scale: 5.0,
                detail: 2,
                roughness: 0.5,
                distortion: 0.0,
                seed,
            },
        })
    };
    assert_eq!(nz(3).data, nz(3).data, "fbm deterministic");
    assert!(nz(3).data.iter().all(|v| (0.0..=1.0).contains(v)));

    let vor = run(DagNode {
        id: "vor".into(),
        kind: DagNodeKind::VoronoiTexture {
            width: 8,
            height: 8,
            scale: 5.0,
            feature: VoronoiFeature::F1,
            smoothness: 1.0,
            randomness: 1.0,
            seed: 0,
        },
    });
    assert!(vor.data.iter().all(|v| (0.0..=1.0).contains(v)));
    let gab = run(DagNode {
        id: "gab".into(),
        kind: DagNodeKind::GaborTexture {
            width: 8,
            height: 8,
            scale: 5.0,
            angle_deg: 0.0,
            seed: 0,
        },
    });
    assert!(gab.data.iter().all(|v| (0.0..=1.0).contains(v)));
    let mag = run(DagNode {
        id: "mag".into(),
        kind: DagNodeKind::MagicTexture {
            width: 8,
            height: 8,
            scale: 5.0,
            distortion: 0.0,
            seed: 0,
        },
    });
    assert!(mag.data.iter().all(|v| (0.0..=1.0).contains(v)));
}

#[test]
fn dag_mask_node_rasterizes_analytic_8() {
    use crate::compositor::mask::{
        MaskBlendMode, MaskDatablock, MaskLayer, MaskPoint, MaskSpline,
    };
    let pt = |x: f32, y: f32| MaskPoint {
        x,
        y,
        handle_left: [x, y],
        handle_right: [x, y],
        feather: 0.0,
    };
    let block = MaskDatablock {
        layers: vec![MaskLayer {
            name: "subject".into(),
            splines: vec![MaskSpline {
                points: vec![
                    pt(0.25, 0.25),
                    pt(0.75, 0.25),
                    pt(0.75, 0.75),
                    pt(0.25, 0.75),
                ],
                cyclic: true,
                use_fill: true,
            }],
            blend: MaskBlendMode::Replace,
            invert: false,
            alpha: 1.0,
            shape_keys: vec![],
        }],
    };
    let dag = CompositorDag {
        nodes: vec![DagNode {
            id: "mask".into(),
            kind: DagNodeKind::Mask {
                datablock: block,
                width: 5,
                height: 5,
            },
        }],
        links: vec![],
    };
    let out = dag
        .evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
        .unwrap()
        .get("mask.image")
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data[(2 * 5 + 2) * 4], 1.0, "mask center filled");
    assert_eq!(out.data[0], 0.0, "mask corner empty");
}
