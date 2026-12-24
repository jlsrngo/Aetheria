use super::*;

#[test]
fn meta_nesting_opacity_and_retiming_flatten_correctly() {
    let mut stack = StripStack::new();
    let mut inner = Strip::new("shot1", "Shot 1", StripKind::Scene, 1, 0, 47);
    inner.speed = 2.0;
    let mut meta = Strip::meta("seq", "Main Sequence", 2, 10, 57, vec![inner]);
    meta.opacity = 0.5;
    stack.add_strip(meta).unwrap();
    stack
        .add_strip(Strip::new("vo", "Voiceover", StripKind::Sound, 3, 10, 57))
        .unwrap();
    stack
        .add_strip(Strip::new("title", "Title", StripKind::Image, 4, 20, 29))
        .unwrap();

    let at20 = stack.strips_at(20);
    assert_eq!(at20.len(), 3);
    assert_eq!(at20[0].id, "shot1");
    assert_eq!(at20[0].source_frame, 40);
    assert!((at20[0].opacity - 0.5).abs() < 1e-6, "meta opacity multiplies through");
    assert_eq!(at20[1].id, "vo");
    assert_eq!(at20[1].kind, StripKind::Sound);
    assert_eq!(at20[2].id, "title");

    assert!(stack.strips_at(9).is_empty());
    assert_eq!(stack.frame_range(), Some((10, 57)));
}

#[test]
fn validation_rejects_bad_ranges_and_duplicate_ids() {
    let mut stack = StripStack::new();
    assert!(stack
        .add_strip(Strip::new("bad", "Bad", StripKind::Image, 1, 10, 5))
        .is_err());
    stack
        .add_strip(Strip::new("a", "A", StripKind::Image, 1, 0, 10))
        .unwrap();
    assert!(stack
        .add_strip(Strip::new("a", "Dup", StripKind::Image, 1, 0, 10))
        .is_err());

    let meta = Strip::meta(
        "m",
        "M",
        1,
        0,
        10,
        vec![Strip::new("a", "Nested dup", StripKind::Scene, 1, 0, 5)],
    );
    assert!(stack.add_strip(meta).is_err());
}

#[test]
fn muted_strips_and_muted_meta_hide_children() {
    let mut stack = StripStack::new();
    let mut muted = Strip::new("m", "Muted", StripKind::Movie, 1, 0, 100);
    muted.mute = true;
    stack.add_strip(muted).unwrap();
    let mut meta = Strip::meta(
        "g",
        "Group",
        2,
        0,
        100,
        vec![Strip::new("kid", "Kid", StripKind::Scene, 2, 0, 100)],
    );
    meta.mute = true;
    stack.add_strip(meta).unwrap();
    assert!(stack.strips_at(50).is_empty());
}

#[test]
fn compositor_effect_strip_modifier_and_stripinfo_evaluate() {
    use crate::compositor::dag::{CompositorDag, DagNode, DagNodeKind};
    use crate::compositor::{AovChannel, DagEvalBackend, DagEvalContext, FloatImage};
    use std::collections::BTreeMap;

    fn bright_dag() -> CompositorDag {
        CompositorDag {
            nodes: vec![
                DagNode {
                    id: "src".into(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::Combined,
                    },
                },
                DagNode {
                    id: "grade".into(),
                    kind: DagNodeKind::BrightContrast {
                        brightness: 0.25,
                        contrast: 1.0,
                    },
                },
                DagNode {
                    id: "view".into(),
                    kind: DagNodeKind::Viewer,
                },
            ],
            links: vec![
                crate::compositor::DagLink {
                    from_node: "src".into(),
                    from_socket: "image".into(),
                    to_node: "grade".into(),
                    to_socket: "image".into(),
                },
                crate::compositor::DagLink {
                    from_node: "grade".into(),
                    from_socket: "image".into(),
                    to_node: "view".into(),
                    to_socket: "image".into(),
                },
            ],
        }
    }
    fn solid(v: f32) -> FloatImage {
        FloatImage {
            width: 2,
            height: 1,
            data: vec![v, v, v, 1.0, v, v, v, 1.0],
        }
    }
    let mut sources = BTreeMap::new();
    sources.insert("base".to_string(), solid(0.5));

    let mut stack = StripStack::new();
    stack
        .add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10))
        .unwrap();
    let mut effect = Strip::new("fx", "Grade FX", StripKind::Compositor, 2, 0, 10);
    effect.compositor_dag = Some(bright_dag());
    stack.add_strip(effect).unwrap();
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert!((out.data[0] - 0.75).abs() < 1e-6, "effect grade px: {}", out.data[0]);

    let mut stack = StripStack::new();
    let mut modulated = Strip::new("base", "Base", StripKind::Image, 1, 0, 10);
    modulated.strip_modifiers = vec![StripModifier::Compositor { dag: bright_dag() }];
    stack.add_strip(modulated).unwrap();
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert!((out.data[0] - 0.75).abs() < 1e-6, "modifier grade px: {}", out.data[0]);

    let mut passthrough = bright_dag();
    passthrough.nodes.push(DagNode {
        id: "info".into(),
        kind: DagNodeKind::StripInfo,
    });
    let mut stack = StripStack::new();
    let mut modulated = Strip::new("base", "Base", StripKind::Image, 1, 0, 10);
    modulated.strip_modifiers = vec![StripModifier::Compositor { dag: passthrough.clone() }];
    stack.add_strip(modulated).unwrap();
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert!((out.data[0] - 0.75).abs() < 1e-6, "stripinfo ctx passthrough: {}", out.data[0]);
    let standalone = passthrough.evaluate_ctx(
        &DagEvalContext {
            frame: 0,
            time_s: 0.0,
            passes: BTreeMap::from([("Combined".to_string(), solid(0.5))]),
            strip: None,
        },
        DagEvalBackend::Cpu,
    );
    assert!(
        standalone.unwrap_err().contains("strip context"),
        "standalone StripInfo must require context"
    );
}

#[test]
fn all_strip_kinds_and_blends_roundtrip() {
    let kinds = [
        StripKind::Image,
        StripKind::Meta,
        StripKind::Scene,
        StripKind::Movie,
        StripKind::Sound,
        StripKind::SoundHd,
        StripKind::ImageSequence,
        StripKind::MovieClip,
        StripKind::Mask,
        StripKind::Text,
        StripKind::Color,
        StripKind::AdjustmentLayer,
        StripKind::MultiCamSelector,
        StripKind::Cross,
        StripKind::GammaCross,
        StripKind::Wipe,
        StripKind::AlphaOver,
        StripKind::AlphaUnder,
        StripKind::Add,
        StripKind::Subtract,
        StripKind::Multiply,
        StripKind::GaussianBlur,
        StripKind::Glow,
        StripKind::SpeedControl,
        StripKind::ColorMix,
        StripKind::Compositor,
    ];
    assert_eq!(kinds.len(), 26, "26 Blender strip types (Transition legacy excluded)");
    let mut stack = StripStack::new();
    for (i, kind) in kinds.iter().enumerate() {
        stack
            .add_strip(Strip::new(
                format!("s{i}"),
                format!("Strip {i}"),
                *kind,
                i as i32 + 1,
                0,
                10,
            ))
            .unwrap();
    }
    let json = serde_json::to_string(&stack).unwrap();
    let back: StripStack = serde_json::from_str(&json).unwrap();
    assert_eq!(stack, back);

    let blends = [
        StripBlend::Replace,
        StripBlend::Cross,
        StripBlend::AlphaOver,
        StripBlend::AlphaUnder,
        StripBlend::GammaCross,
        StripBlend::Add,
        StripBlend::Subtract,
        StripBlend::Multiply,
        StripBlend::Screen,
        StripBlend::Overlay,
        StripBlend::SoftLight,
        StripBlend::HardLight,
        StripBlend::Darken,
        StripBlend::Lighten,
        StripBlend::ColorDodge,
        StripBlend::ColorBurn,
        StripBlend::LinearBurn,
        StripBlend::LinearLight,
        StripBlend::VividLight,
        StripBlend::PinLight,
        StripBlend::Difference,
        StripBlend::Exclusion,
        StripBlend::Hue,
        StripBlend::Saturation,
        StripBlend::Color,
        StripBlend::Value,
    ];
    assert_eq!(blends.len(), 26);
    let names: std::collections::HashSet<String> = blends
        .iter()
        .map(|b| serde_json::to_string(b).unwrap())
        .collect();
    assert_eq!(names.len(), 26, "blend serde names unique: {names:?}");
}

#[test]
fn all_blend_modes_evaluate_analytic() {
    use crate::compositor::{DagEvalBackend, FloatImage};
    use std::collections::BTreeMap;
    let solid = |px: [f32; 4]| FloatImage {
        width: 1,
        height: 1,
        data: px.to_vec(),
    };
    let run = |mode: StripBlend, bg: [f32; 4], fg: [f32; 4]| -> [f32; 4] {
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("bg", "BG", StripKind::Image, 1, 0, 10)).unwrap();
        let mut top = Strip::new("fg", "FG", StripKind::Image, 2, 0, 10);
        top.blend = mode;
        stack.add_strip(top).unwrap();
        let mut sources = BTreeMap::new();
        sources.insert("bg".to_string(), solid(bg));
        sources.insert("fg".to_string(), solid(fg));
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        [out.data[0], out.data[1], out.data[2], out.data[3]]
    };
    let g = |v: f32| [v, v, v, 1.0];
    assert!((run(StripBlend::Multiply, g(0.5), g(0.5))[0] - 0.25).abs() < 1e-6);
    assert!((run(StripBlend::Screen, g(0.5), g(0.5))[0] - 0.75).abs() < 1e-6);
    assert!((run(StripBlend::LinearBurn, g(0.75), g(0.75))[0] - 0.5).abs() < 1e-6);
    assert!((run(StripBlend::Difference, g(0.75), g(0.25))[0] - 0.5).abs() < 1e-6);
    let replaced = run(StripBlend::Replace, g(0.9), [0.2, 0.4, 0.6, 0.8]);
    for ch in 0..4 {
        assert!(
            (replaced[ch] - [0.2, 0.4, 0.6, 0.8][ch]).abs() < 1e-6,
            "replace ch{ch}: {}",
            replaced[ch]
        );
    }
    assert_eq!(run(StripBlend::AlphaUnder, [0.0, 0.0, 1.0, 1.0], [0.5, 0.0, 0.0, 0.5])[2], 1.0);
    let out = run(StripBlend::Hue, g(0.5), [1.0, 0.0, 0.0, 1.0]);
    assert!((out[0] - 0.5).abs() < 1e-6 && (out[1] - 0.5).abs() < 1e-6);
    for mode in [
        StripBlend::Replace,
        StripBlend::AlphaUnder,
        StripBlend::GammaCross,
        StripBlend::Overlay,
        StripBlend::SoftLight,
        StripBlend::HardLight,
        StripBlend::Darken,
        StripBlend::Lighten,
        StripBlend::ColorDodge,
        StripBlend::ColorBurn,
        StripBlend::LinearBurn,
        StripBlend::LinearLight,
        StripBlend::VividLight,
        StripBlend::PinLight,
        StripBlend::Exclusion,
        StripBlend::Saturation,
        StripBlend::Color,
        StripBlend::Value,
    ] {
        let out = run(mode, g(0.4), g(0.6));
        assert!(out.iter().all(|v| v.is_finite()), "mode {mode:?} finite: {out:?}");
    }
}

#[test]
fn per_kind_evaluation_and_srt_export() {
    use crate::compositor::dag::{CompositorDag, DagNode, DagNodeKind};
    use crate::compositor::{AovChannel, DagEvalBackend, FloatImage};
    use std::collections::BTreeMap;
    let solid = |w: u32, h: u32, px: [f32; 4]| FloatImage {
        width: w,
        height: h,
        data: px.repeat((w * h) as usize),
    };
    let gray = |w: u32, vals: &[f32]| -> FloatImage {
        let mut data = Vec::new();
        for &v in vals {
            data.extend_from_slice(&[v, v, v, 1.0]);
        }
        FloatImage {
            width: w,
            height: 1,
            data,
        }
    };
    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10)).unwrap();
    let mut color = Strip::new("col", "Color", StripKind::Color, 2, 0, 10);
    color.color = [1.0, 0.0, 0.0];
    stack.add_strip(color).unwrap();
    let mut sources = BTreeMap::new();
    sources.insert("base".to_string(), solid(2, 1, [0.2, 0.2, 0.2, 1.0]));
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert_eq!(&out.data[0..3], &[1.0, 0.0, 0.0], "color strip red");

    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10)).unwrap();
    let mut blur = Strip::new("blur", "Blur", StripKind::GaussianBlur, 2, 0, 10);
    blur.effect_radius = 1;
    stack.add_strip(blur).unwrap();
    let mut sources = BTreeMap::new();
    sources.insert("base".to_string(), gray(3, &[0.0, 1.0, 0.0]));
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert!((out.data[4] - 1.0 / 3.0).abs() < 1e-6, "blurred center: {}", out.data[4]);

    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10)).unwrap();
    let mut wipe = Strip::new("wipe", "Wipe", StripKind::Wipe, 2, 0, 10);
    wipe.wipe_angle_deg = 0.0;
    wipe.wipe_blur = 0.0;
    stack.add_strip(wipe).unwrap();
    let mut sources = BTreeMap::new();
    sources.insert("base".to_string(), solid(4, 1, [0.0, 0.0, 0.0, 1.0]));
    sources.insert("wipe".to_string(), solid(4, 1, [1.0, 1.0, 1.0, 1.0]));
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert_eq!(out.data[0], 0.0, "wipe left keeps base");
    assert_eq!(out.data[3 * 4], 1.0, "wipe right shows source");

    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10)).unwrap();
    stack.add_strip(Strip::new("mask", "Mask", StripKind::Mask, 2, 0, 10)).unwrap();
    let mut sources = BTreeMap::new();
    sources.insert("base".to_string(), gray(2, &[0.5, 0.5]));
    sources.insert(
        "mask".to_string(),
        FloatImage {
            width: 2,
            height: 1,
            data: vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        },
    );
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert_eq!(out.data[0], 0.5, "mask keeps left");
    assert_eq!(out.data[4], 0.0, "mask cuts right");

    let mut stack = StripStack::new();
    let mut cam = Strip::new("cam", "Cam", StripKind::MultiCamSelector, 1, 0, 10);
    cam.camera_index = 1;
    stack.add_strip(cam).unwrap();
    let mut sources = BTreeMap::new();
    sources.insert("cam#1".to_string(), solid(1, 1, [1.0, 1.0, 1.0, 1.0]));
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert_eq!(out.data[0], 1.0, "multicam index 1 white");

    let bright = CompositorDag {
        nodes: vec![
            DagNode {
                id: "src".into(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::Combined,
                },
            },
            DagNode {
                id: "grade".into(),
                kind: DagNodeKind::BrightContrast {
                    brightness: 0.25,
                    contrast: 1.0,
                },
            },
            DagNode {
                id: "view".into(),
                kind: DagNodeKind::Viewer,
            },
        ],
        links: vec![
            crate::compositor::DagLink {
                from_node: "src".into(),
                from_socket: "image".into(),
                to_node: "grade".into(),
                to_socket: "image".into(),
            },
            crate::compositor::DagLink {
                from_node: "grade".into(),
                from_socket: "image".into(),
                to_node: "view".into(),
                to_socket: "image".into(),
            },
        ],
    };
    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10)).unwrap();
    let mut adj = Strip::new("adj", "Adjust", StripKind::AdjustmentLayer, 2, 0, 10);
    adj.strip_modifiers = vec![StripModifier::Compositor { dag: bright }];
    stack.add_strip(adj).unwrap();
    let mut sources = BTreeMap::new();
    sources.insert("base".to_string(), solid(2, 1, [0.5, 0.5, 0.5, 1.0]));
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert!((out.data[0] - 0.75).abs() < 1e-6, "adjustment grade: {}", out.data[0]);

    let mut stack = StripStack::new();
    let mut t1 = Strip::new("t1", "Hello", StripKind::Text, 1, 0, 48);
    t1.text = "Hello".to_string();
    let mut t2 = Strip::new("t2", "World", StripKind::Text, 1, 48, 72);
    t2.text = "World\nline2".to_string();
    stack.add_strip(t1).unwrap();
    stack.add_strip(t2).unwrap();
    let srt = stack.export_srt(24.0);
    assert_eq!(
        srt,
        "1\n00:00:00,000 --> 00:00:02,000\nHello\n\n2\n00:00:02,000 --> 00:00:03,000\nWorld\nline2\n\n"
    );
}

#[test]
fn video_strip_modifiers_evaluate() {
    use crate::compositor::{DagEvalBackend, FloatImage};
    use std::collections::BTreeMap;
    let solid = |px: [f32; 4]| FloatImage {
        width: 1,
        height: 1,
        data: px.to_vec(),
    };
    let run = |modifier: StripModifier, src: [f32; 4]| -> [f32; 4] {
        let mut stack = StripStack::new();
        let mut strip = Strip::new("s", "S", StripKind::Image, 1, 0, 10);
        strip.strip_modifiers = vec![modifier];
        stack.add_strip(strip).unwrap();
        let mut sources = BTreeMap::new();
        sources.insert("s".to_string(), solid(src));
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        [out.data[0], out.data[1], out.data[2], out.data[3]]
    };
    let out = run(
        StripModifier::BrightnessContrast {
            brightness: 0.25,
            contrast: 1.0,
        },
        [0.5, 0.5, 0.5, 1.0],
    );
    assert!((out[0] - 0.75).abs() < 1e-6, "bc modifier: {out:?}");
    let out = run(
        StripModifier::ColorBalance {
            lift: [0.2; 3],
            gamma: [1.0; 3],
            gain: [1.0; 3],
        },
        [0.5, 0.5, 0.5, 1.0],
    );
    assert!((out[0] - 0.1).abs() < 1e-6, "cb modifier: {out:?}");
    let out = run(
        StripModifier::Curves {
            points: vec![[0.0, 0.0], [0.5, 0.75], [1.0, 1.0]],
            channel: CurveChannel::Red,
        },
        [0.5, 0.5, 0.5, 1.0],
    );
    assert!((out[0] - 0.75).abs() < 1e-6 && (out[1] - 0.5).abs() < 1e-6, "curves: {out:?}");
    let out = run(
        StripModifier::WhiteBalance {
            temperature: 6500.0,
            tint: 0.0,
        },
        [0.25, 0.5, 0.75, 1.0],
    );
    assert!((out[0] - 0.25).abs() < 1e-5 && (out[2] - 0.75).abs() < 1e-5, "wb identity: {out:?}");
    let out = run(
        StripModifier::ToneMap {
            tone_type: crate::compositor::ToneMapType::RhSimple,
            key: 0.18,
            balance: 1.0,
            gamma: 1.0,
            intensity: 0.0,
            contrast: 0.0,
            light_adaptation: 0.0,
            chromatic_adaptation: 0.0,
        },
        [0.18, 0.18, 0.18, 1.0],
    );
    assert!((out[0] - 0.18 / 1.18).abs() < 1e-5, "tonemap modifier: {out:?}");
    use crate::compositor::mask::{MaskDatablock, MaskLayer, MaskPoint, MaskSpline};
    let pt = |x: f32, y: f32| MaskPoint {
        x,
        y,
        handle_left: [x, y],
        handle_right: [x, y],
        feather: 0.0,
    };
    let block = MaskDatablock {
        layers: vec![MaskLayer {
            name: "m".into(),
            splines: vec![MaskSpline {
                points: vec![pt(0.0, 0.0), pt(1.0, 0.0), pt(1.0, 1.0), pt(0.0, 1.0)],
                cyclic: true,
                use_fill: true,
            }],
            blend: crate::compositor::mask::MaskBlendMode::Replace,
            invert: false,
            alpha: 0.5,
            shape_keys: vec![],
        }],
    };
    let out = run(
        StripModifier::Mask {
            datablock: block,
            invert: false,
        },
        [0.8, 0.8, 0.8, 1.0],
    );
    assert!((out[3] - 0.5).abs() < 1e-5, "mask modifier alpha: {out:?}");
}

#[test]
fn split_semantics_and_channel_headers() {
    let mut stack = StripStack::new();
    let mut s = Strip::new("a", "A", StripKind::Image, 1, 0, 20);
    s.speed = 2.0;
    stack.add_strip(s).unwrap();
    let ids = stack.split_strip("a", 10, false).unwrap();
    assert_eq!(ids, vec!["a".to_string(), "a_r10".to_string()]);
    let at10 = stack.strips_at(10);
    assert_eq!(at10.len(), 1);
    assert_eq!(at10[0].id, "a_r10");
    assert_eq!(at10[0].source_frame, 20, "hard split continuity");
    assert_eq!(stack.strips_at(9)[0].source_frame, 18);
    assert!(stack.split_strip("a", 0, false).is_err());

    let mut stack = StripStack::new();
    let mut s = Strip::new("a", "A", StripKind::Image, 1, 0, 20);
    s.speed = 2.0;
    stack.add_strip(s).unwrap();
    stack.split_strip("a", 10, true).unwrap();
    assert_eq!(stack.strips_at(10)[0].source_frame, 10);

    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("b", "B", StripKind::Image, 1, 0, 30)).unwrap();
    stack.add_strip(Strip::new("c", "C", StripKind::Image, 2, 0, 30)).unwrap();
    let n = stack.box_blade(10, 20, Some((1, 1))).unwrap();
    assert_eq!(n, 2);
    assert!(stack.get_strip("b_r10").is_some());
    assert!(stack.get_strip("b_r10_r20").is_some());
    assert!(stack.get_strip("c_r10").is_none(), "channel filter excludes ch2");

    stack.rename_channel(2, "Foreground");
    assert_eq!(stack.channel(2).unwrap().name, "Foreground");
    stack.set_channel_muted(2, true);
    assert!(stack.strips_at(5).iter().all(|r| r.channel != 2));
    stack.set_channel_muted(2, false);
    stack.set_channel_locked(1, true);
    let err = stack.slip_strip("b", 3).unwrap_err();
    assert!(err.contains("locked"), "channel lock: {err}");
    stack.set_channel_locked(1, false);
    stack.set_strip_locked("b", true).unwrap();
    assert!(stack.slip_strip("b", 3).unwrap_err().contains("locked"));
    stack.set_strip_locked("b", false).unwrap();
    stack.slip_strip("b", 5).unwrap();
    assert_eq!(stack.get_strip("b").unwrap().source_offset, 5);
    stack.set_strip_color_tag("b", "red").unwrap();
    assert_eq!(stack.get_strip("b").unwrap().color_tag, "red");
}

#[test]
fn nle_editing_operations() {
    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("d", "D", StripKind::Image, 1, 0, 9)).unwrap();
    stack.add_strip(Strip::new("e", "E", StripKind::Image, 1, 20, 29)).unwrap();
    stack.ripple_trim_start("d", 5).unwrap();
    assert_eq!(stack.get_strip("d").unwrap().start_frame, 5);
    assert_eq!(stack.get_strip("e").unwrap().start_frame, 15);
    stack.ripple_delete("d").unwrap();
    assert_eq!(stack.get_strip("e").unwrap().start_frame, 10);
    assert_eq!(stack.get_strip("e").unwrap().end_frame, 19);
    stack.gap_insert(0, 1, 4).unwrap();
    assert_eq!(stack.get_strip("e").unwrap().start_frame, 14);
    assert!(stack.gap_remove(10, 5, Some(1)).unwrap_err().contains("overlaps"));
    stack.gap_remove(0, 4, Some(1)).unwrap();
    assert_eq!(stack.get_strip("e").unwrap().start_frame, 10);

    let mut stack = StripStack::new();
    let mut x = Strip::new("x", "X", StripKind::Image, 1, 0, 9);
    x.speed = 1.5;
    let mut y = Strip::new("y", "Y", StripKind::Image, 2, 20, 29);
    y.speed = 0.5;
    stack.add_strip(x).unwrap();
    stack.add_strip(y).unwrap();
    stack.swap_inputs("x", "y").unwrap();
    assert_eq!(stack.get_strip("x").unwrap().speed, 0.5);
    assert_eq!(stack.get_strip("y").unwrap().speed, 1.5);
    stack.swap_strips("x", "y").unwrap();
    assert_eq!(stack.get_strip("x").unwrap().channel, 2);
    assert_eq!(stack.get_strip("x").unwrap().start_frame, 20);
    stack.snap_strip("x", 25, true).unwrap();
    assert_eq!(stack.get_strip("x").unwrap().start_frame, 25);
    stack.connect_strips("x", "y").unwrap();
    assert_eq!(stack.get_strip("x").unwrap().linked_id.as_deref(), Some("y"));
    assert_eq!(stack.get_strip("y").unwrap().linked_id.as_deref(), Some("x"));
    stack.disconnect_strip("x").unwrap();
    assert!(stack.get_strip("y").unwrap().linked_id.is_none());

    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("m1", "M1", StripKind::Image, 1, 0, 9)).unwrap();
    stack.add_strip(Strip::new("m2", "M2", StripKind::Image, 1, 10, 19)).unwrap();
    stack
        .meta_make(&["m1".to_string(), "m2".to_string()], "meta", "Sequence", 3)
        .unwrap();
    let meta = stack.get_strip("meta").unwrap().clone();
    assert_eq!(meta.kind, StripKind::Meta);
    assert_eq!((meta.start_frame, meta.end_frame), (0, 19));
    assert_eq!(stack.strips_at(5).len(), 1);
    assert!(stack.meta_toggle("meta").unwrap());
    assert!(!stack.meta_toggle("meta").unwrap());
    stack.strips[0].opacity = 0.5;
    stack.meta_separate("meta").unwrap();
    assert!(stack.get_strip("meta").is_none());
    let m1 = stack.get_strip("m1").unwrap();
    assert_eq!((m1.start_frame, m1.end_frame), (0, 9));
    assert!((m1.opacity - 0.5).abs() < 1e-6, "opacity folded: {}", m1.opacity);
}

#[test]
fn strip_transform_evaluation() {
    use crate::compositor::{DagEvalBackend, FloatImage};
    use std::collections::BTreeMap;
    let run = |strip: Strip, sources: &BTreeMap<String, FloatImage>, frame: i32| {
        let mut stack = StripStack::new();
        stack.add_strip(strip.clone()).unwrap();
        stack.evaluate_frame(frame, sources, DagEvalBackend::Cpu)
    };
    let img = |id: &str, pixels: &[[f32; 4]]| {
        let mut m = BTreeMap::new();
        m.insert(
            id.to_string(),
            FloatImage {
                width: pixels.len() as u32,
                height: 1,
                data: pixels.iter().flatten().copied().collect(),
            },
        );
        m
    };
    let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
    s.transform_x = 1.0;
    let src = img("s", &[[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]]);
    let out = run(s, &src, 5).unwrap();
    assert!((out.data[0] - 0.0).abs() < 1e-6 && (out.data[4] - 1.0).abs() < 1e-5, "translate: {:?}", out.data);
    let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
    s.crop_left = 1;
    s.crop_right = 1;
    let src = img("s", &[[0.0, 0.0, 0.0, 1.0], [0.25, 0.0, 0.0, 1.0], [0.5, 0.0, 0.0, 1.0], [0.75, 0.0, 0.0, 1.0]]);
    let out = run(s, &src, 5).unwrap();
    assert_eq!((out.width, out.height), (2, 1));
    assert!((out.data[0] - 0.25).abs() < 1e-6 && (out.data[4] - 0.5).abs() < 1e-6, "crop: {:?}", out.data);
    let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
    s.crop_left = 10;
    assert!(run(s, &src, 5).unwrap_err().contains("crop"));
    let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
    s.mirror_x = true;
    let src = img("s", &[[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]]);
    let out = run(s, &src, 5).unwrap();
    assert!((out.data[2] - 1.0).abs() < 1e-6 && (out.data[4] - 1.0).abs() < 1e-6, "mirror: {:?}", out.data);
    let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
    s.transform_rotation_deg = 180.0;
    let out = run(s, &src, 5).unwrap();
    assert!((out.data[2] - 1.0).abs() < 1e-5 && (out.data[4] - 1.0).abs() < 1e-5, "rotate180: {:?}", out.data);

    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("bg", "BG", StripKind::Image, 1, 0, 9)).unwrap();
    let mut fg_strip = Strip::new("fg", "FG", StripKind::Image, 2, 0, 9);
    fg_strip.strip_filter = StripFilterType::Nearest;
    fg_strip.transform_fit = StripTransformFit::Fit;
    stack.add_strip(fg_strip.clone()).unwrap();
    let mut sources = img("bg", &[[0.0; 4], [0.0; 4], [0.0; 4], [0.0, 0.0, 0.0, 1.0]]);
    sources.insert(
        "fg".to_string(),
        FloatImage { width: 2, height: 1, data: vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0] },
    );
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert!((out.data[4] - 1.0).abs() < 1e-5 && (out.data[10] - 1.0).abs() < 1e-5, "fit: {:?}", out.data);
    assert!((out.data[0]).abs() < 1e-5 && (out.data[12]).abs() < 1e-5, "fit edges: {:?}", out.data);
    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("bg", "BG", StripKind::Image, 1, 0, 9)).unwrap();
    fg_strip.transform_fit = StripTransformFit::Fill;
    stack.add_strip(fg_strip).unwrap();
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert!((out.data[0] - 1.0).abs() < 1e-5 && (out.data[4] - 1.0).abs() < 1e-5
        && (out.data[10] - 1.0).abs() < 1e-5 && (out.data[14] - 1.0).abs() < 1e-5,
        "fill: {:?}", out.data);

    let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
    s.transform_rotation_deg = 30.0;
    s.strip_filter = StripFilterType::Cubic;
    let src = img("s", &[[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]]);
    let out = run(s, &src, 5).unwrap();
    assert!(out.data.iter().all(|v| v.is_finite()), "cubic finite");

    let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
    s.fade_out_frames = 5;
    let src = img("s", &[[0.5, 0.5, 0.5, 1.0]]);
    let out = run(s.clone(), &src, 9).unwrap();
    assert!((out.data[3] - 0.2).abs() < 1e-5, "fade-out last alpha: {}", out.data[3]);
    let out = run(s, &src, 5).unwrap();
    assert!((out.data[3] - 1.0).abs() < 1e-5, "fade-out done alpha: {}", out.data[3]);
    let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
    s.fade_in_frames = 5;
    let out = run(s, &src, 0).unwrap();
    assert!((out.data[3] - 0.2).abs() < 1e-5, "fade-in first alpha: {}", out.data[3]);
}

#[test]
fn retiming_keys_freeze_and_ramps() {
    let src_at = |stack: &StripStack, frame: i32| {
        stack
            .strips_at(frame)
            .into_iter()
            .find(|r| r.id == "s")
            .map(|r| r.source_frame)
    };
    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("s", "S", StripKind::Image, 1, 0, 99)).unwrap();
    stack.add_retiming_key("s", 0, 2.0, 0).unwrap();
    stack.add_retiming_key("s", 50, 0.5, 0).unwrap();
    assert_eq!(src_at(&stack, 10), Some(20));
    assert_eq!(src_at(&stack, 50), Some(100));
    assert_eq!(src_at(&stack, 60), Some(105));
    assert_eq!(stack.get_strip("s").unwrap().effective_speed_at(60.0), 0.5);
    stack.delete_retiming_key("s", 50).unwrap();
    assert_eq!(src_at(&stack, 60), Some(120));
    assert!(stack.delete_retiming_key("s", 50).unwrap_err().contains("no retiming key"));
    stack.reset_retiming("s").unwrap();
    assert_eq!(src_at(&stack, 60), Some(60), "legacy speed after reset");

    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("s", "S", StripKind::Image, 1, 0, 99)).unwrap();
    stack.freeze_frame("s", 20).unwrap();
    assert_eq!(src_at(&stack, 20), Some(20));
    assert_eq!(src_at(&stack, 21), Some(20), "frozen hold");
    assert_eq!(src_at(&stack, 22), Some(21));
    assert_eq!(stack.get_strip("s").unwrap().effective_speed_at(20.5), 0.0);

    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("s", "S", StripKind::Image, 1, 0, 99)).unwrap();
    stack.set_segment_speed("s", 20, 40, 3.0).unwrap();
    assert_eq!(src_at(&stack, 20), Some(20));
    assert_eq!(src_at(&stack, 40), Some(80));
    assert_eq!(src_at(&stack, 50), Some(90));

    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("s", "S", StripKind::Image, 1, 0, 99)).unwrap();
    stack.add_retiming_key("s", 10, 2.0, 10).unwrap();
    assert_eq!(src_at(&stack, 5), Some(6), "ramp integral 6.25 rounds to 6");
    assert_eq!(src_at(&stack, 10), Some(15), "ramp integral avg 1.5 x 10");
    assert_eq!(src_at(&stack, 15), Some(25));
    let s = stack.get_strip("s").unwrap();
    assert!((s.effective_speed_at(5.0) - 1.5).abs() < 1e-6, "ramp midpoint speed");

    assert!(stack.add_retiming_key("s", 30, -1.0, 0).unwrap_err().contains("speed factor"));
    assert!(stack.add_retiming_key("s", 500, 1.0, 0).unwrap_err().contains("outside"));
    let mut bad = Strip::new("bad", "Bad", StripKind::Image, 1, 0, 9);
    bad.retiming_keys.push(RetimingKey { frame: 50, speed_factor: 1.0, transition_frames: 0 });
    assert!(stack.add_strip(bad).unwrap_err().contains("retiming key"));
}

#[test]
fn pitch_correction_wiring() {
    let sr = 8000u32;
    let samples: Vec<f32> = (0..8000)
        .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin())
        .collect();
    let est = |v: &[f32]| -> f32 {
        let (a, b) = (v.len() / 4, v.len() * 3 / 4);
        let mut c = 0u32;
        for i in (a + 1)..b {
            if v[i - 1] <= 0.0 && v[i] > 0.0 {
                c += 1;
            }
        }
        c as f32 * sr as f32 / (b - a) as f32
    };
    let mut stack = StripStack::new();
    stack.add_strip(Strip::new("vo", "VO", StripKind::Sound, 1, 0, 99)).unwrap();
    stack.add_retiming_key("vo", 0, 0.5, 0).unwrap();
    let plain = stack.get_strip("vo").unwrap().retime_audio_samples(&samples, sr).unwrap();
    assert!((plain.len() as f32 - 16000.0).abs() <= 32.0, "plain len {}", plain.len());
    assert!((est(&plain) - 220.0).abs() < 15.0, "plain pitch {}", est(&plain));
    stack.set_pitch_correction("vo", true).unwrap();
    let corrected = stack.get_strip("vo").unwrap().retime_audio_samples(&samples, sr).unwrap();
    assert!((corrected.len() as f32 - 16000.0).abs() <= 32.0, "corrected len {}", corrected.len());
    assert!((est(&corrected) - 440.0).abs() < 25.0, "corrected pitch {}", est(&corrected));
}

#[test]
fn proxy_preview_evaluation() {
    use crate::compositor::{DagEvalBackend, FloatImage};
    use std::collections::BTreeMap;
    let src = FloatImage {
        width: 4,
        height: 1,
        data: vec![
            0.0, 0.0, 0.0, 1.0, 0.25, 0.0, 0.0, 1.0, 0.5, 0.0, 0.0, 1.0, 0.75, 0.0, 0.0, 1.0,
        ],
    };
    let mut sources = BTreeMap::new();
    sources.insert("s".to_string(), src.clone());
    let mut stack = StripStack::new();
    stack.proxy_scale = ProxyScale::P50;
    let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
    s.use_proxy = true;
    stack.add_strip(s).unwrap();
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert_eq!((out.width, out.height), (2, 1));
    assert!((out.data[0] - 0.125).abs() < 1e-6 && (out.data[4] - 0.625).abs() < 1e-6,
        "proxy pair means: {:?}", out.data);
    let mut stack = StripStack::new();
    stack.proxy_scale = ProxyScale::P50;
    stack.add_strip(Strip::new("s", "S", StripKind::Image, 1, 0, 9)).unwrap();
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert_eq!(out.width, 4);
    sources.insert(
        "bg".to_string(),
        FloatImage { width: 4, height: 1, data: vec![0.0, 0.0, 0.0, 1.0].repeat(4) },
    );
    let mut stack = StripStack::new();
    stack.proxy_scale = ProxyScale::P50;
    stack.add_strip(Strip::new("bg", "BG", StripKind::Image, 1, 0, 9)).unwrap();
    let mut s = Strip::new("s", "S", StripKind::Image, 2, 0, 9);
    s.use_proxy = true;
    stack.add_strip(s).unwrap();
    let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
    assert_eq!((out.width, out.height), (4, 1), "restored to canvas");
    assert!(out.data[0] > 0.05 && out.data[0] < 0.3, "restored px0: {}", out.data[0]);
}
