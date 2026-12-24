use super::*;

#[test]
fn dag_image_family_nodes_end_to_end() {
    let dir = std::env::temp_dir().join(format!("aetheria-cmp22-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let png_path = dir.join("in.png");
    image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255])
        .unwrap()
        .save_with_format(&png_path, image::ImageFormat::Png)
        .unwrap();
    let exr_path = dir.join("in.exr");
    {
        let mut imgs = BTreeMap::new();
        imgs.insert("beauty".to_string(), gray(1, 1, &[1.0]));
        crate::compositor::file_output::write_file_outputs(
            "fixture",
            &[crate::compositor::file_output::FileSlot {
                name: "beauty".to_string(),
                format: crate::compositor::file_output::FileOutputFormat::Exr,
                path: String::new(),
            }],
            Some(exr_path.to_str().unwrap()),
            &imgs,
        )
        .unwrap();
    }
    let mut passes = BTreeMap::new();
    passes.insert("Combined".to_string(), gray(3, 2, &[0.5; 6]));
    let ctx = DagEvalContext {
        frame: 0,
        time_s: 0.0,
        passes,
        strip: Some(StripInfoData {
            channel: 3,
            start_frame: 10,
            end_frame: 40,
        }),
    };
    let dag = CompositorDag {
        nodes: vec![
            DagNode {
                id: "img".into(),
                kind: DagNodeKind::Image {
                    path: png_path.to_str().unwrap().to_string(),
                },
            },
            DagNode {
                id: "imgx".into(),
                kind: DagNodeKind::Image {
                    path: exr_path.to_str().unwrap().to_string(),
                },
            },
            DagNode {
                id: "info".into(),
                kind: DagNodeKind::ImageInfo,
            },
            DagNode {
                id: "coords".into(),
                kind: DagNodeKind::ImageCoordinates { width: 2, height: 2 },
            },
            DagNode {
                id: "bokeh".into(),
                kind: DagNodeKind::BokehImage {
                    size: 5,
                    blades: 4,
                    rotation_deg: 45.0,
                    ratio: 1.0,
                },
            },
            DagNode {
                id: "t".into(),
                kind: DagNodeKind::ValueInput { value: 0.5 },
            },
            DagNode {
                id: "curve".into(),
                kind: DagNodeKind::TimeCurve {
                    points: vec![[2.0, 10.0], [0.0, 0.0], [1.0, 10.0]],
                },
            },
            DagNode {
                id: "strip".into(),
                kind: DagNodeKind::StripInfo,
            },
        ],
        links: vec![
            link("img", "image", "info", "image"),
            link("t", "value", "curve", "time"),
        ],
    };
    let result = dag.evaluate_ctx(&ctx, DagEvalBackend::Cpu);
    let _ = std::fs::remove_dir_all(&dir);
    let all = result.unwrap();
    let get = |key: &str| all.get(key).cloned().expect(key);
    let img = get("img.image").as_image().unwrap().clone();
    assert_eq!(img.data, vec![1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]);
    let imgx = get("imgx.image").as_image().unwrap().clone();
    assert!(
        (imgx.data[0] - 1.0).abs() < 1e-6 && (imgx.data[3] - 1.0).abs() < 1e-6,
        "exr px: {:?}",
        imgx.data
    );
    assert_eq!(get("info.width"), DagValue::Float(2.0));
    assert_eq!(get("info.height"), DagValue::Float(1.0));
    let coords = get("coords.image").as_image().unwrap().clone();
    assert!((coords.data[12] - 0.75).abs() < 1e-6 && (coords.data[13] - 0.75).abs() < 1e-6);
    let bok = get("bokeh.image").as_image().unwrap().clone();
    assert_eq!(bok.data[(2 * 5 + 2) * 4], 1.0, "bokeh center white");
    assert_eq!(bok.data[0], 0.0, "bokeh corner black");
    assert_eq!(get("curve.value"), DagValue::Float(5.0));
    assert_eq!(get("strip.start_frame"), DagValue::Float(10.0));
    assert_eq!(get("strip.duration"), DagValue::Float(30.0));
    assert_eq!(get("strip.channel"), DagValue::Float(3.0));
}

#[test]
fn dag_image_missing_file_and_strip_context_are_checked() {
    let missing = CompositorDag {
        nodes: vec![DagNode {
            id: "img".into(),
            kind: DagNodeKind::Image {
                path: "/nonexistent-aetheria-cmp22.png".to_string(),
            },
        }],
        links: vec![],
    };
    let err = missing
        .evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
        .unwrap_err();
    assert!(err.contains("/nonexistent-aetheria-cmp22.png"), "missing err: {err}");

    let strip = CompositorDag {
        nodes: vec![DagNode {
            id: "strip".into(),
            kind: DagNodeKind::StripInfo,
        }],
        links: vec![],
    };
    let err = strip
        .evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
        .unwrap_err();
    assert!(err.contains("strip context"), "strip err: {err}");
}

#[test]
fn dag_blur_family_and_filter_nodes_analytic() {
    let s: f32 = (-3..=3).map(|d| (-(d as f32).powi(2) / 2.0).exp()).sum();
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "blur".into(),
                kind: DagNodeKind::Blur {
                    radius: 1,
                    blur_type: BlurType::FastGaussian,
                    sigma: 1.0,
                },
            },
        ],
        links: vec![link("src", "image", "blur", "image")],
    };
    let out = dag
        .evaluate_output("blur", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    let center = 1.0 / s;
    assert!(
        (out.data[8] - center).abs() < 1e-4,
        "gaussian center {} != {center}",
        out.data[8]
    );

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(3, 1, &[0.0, 0.5, 0.9]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "bil".into(),
                kind: DagNodeKind::BilateralBlur {
                    sigma_color: 0.1,
                    sigma_space: 1.0,
                },
            },
        ],
        links: vec![link("src", "image", "bil", "image")],
    };
    let out = dag
        .evaluate_output("bil", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!(out.data[4] > 0.49, "bilateral center preserved: {}", out.data[4]);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "dir".into(),
                kind: DagNodeKind::DirectionalBlur {
                    iterations: 3,
                    angle_deg: 0.0,
                    distance: 2.0,
                    mode: DirectionalMode::Linear,
                },
            },
        ],
        links: vec![link("src", "image", "dir", "image")],
    };
    let out = dag
        .evaluate_output("dir", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    let want = [0.0f32, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0, 0.0];
    for x in 0..5 {
        assert!((out.data[x * 4] - want[x]).abs() < 1e-5, "dir x={x}");
    }

    let mut step: Vec<f32> = Vec::new();
    for _row in 0..3 {
        step.extend_from_slice(&[0.0, 0.0, 1.0]);
    }
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(3, 3, &step));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "flt".into(),
                kind: DagNodeKind::Filter {
                    kind: FilterKind::Sobel,
                    factor: 1.0,
                },
            },
        ],
        links: vec![link("src", "image", "flt", "image")],
    };
    let out = dag
        .evaluate_output("flt", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[(1 * 3 + 1) * 4] - 4.0).abs() < 1e-6, "sobel center");

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(2, 1, &[0.25, 0.75]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "conv".into(),
                kind: DagNodeKind::Convolve {
                    kernel: vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
                    kernel_width: 3,
                    kernel_height: 3,
                },
            },
            DagNode {
                id: "pix".into(),
                kind: DagNodeKind::Pixelate { pixel_size: 2 },
            },
            DagNode {
                id: "post".into(),
                kind: DagNodeKind::Posterize { steps: 2 },
            },
        ],
        links: vec![
            link("src", "image", "conv", "image"),
            link("src", "image", "pix", "image"),
            link("src", "image", "post", "image"),
        ],
    };
    let all = dag.evaluate(&inputs).unwrap();
    let get = |k: &str| all.get(k).unwrap().as_image().unwrap().data.clone();
    assert_eq!(get("conv.image"), inputs[&AovChannel::Combined].data);
    assert_eq!(get("pix.image"), vec![0.5, 0.5, 0.5, 1.0, 0.5, 0.5, 0.5, 1.0]);
    assert_eq!(get("post.image"), vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0]);
}

#[test]
fn dag_glare_fog_mix_sun_and_streaks_analytic() {
    let glare_dag = |kind: GlareType, mix: f32, streaks: u32| CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "gl".into(),
                kind: DagNodeKind::Glare {
                    glare_type: kind,
                    threshold: 0.5,
                    mix,
                    size: 1,
                    streaks,
                    angle_deg: 0.0,
                    iterations: 1,
                    sun_x: 0.5,
                    sun_y: 0.5,
                },
            },
        ],
        links: vec![link("src", "image", "gl", "image")],
    };
    let mut inputs = BTreeMap::new();
    inputs.insert(
        AovChannel::Combined,
        gray(9, 1, &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]),
    );
    let fog = glare_dag(GlareType::FogGlow, -1.0, 1);
    let out = fog
        .evaluate_output("gl", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!(out.data[0] > 0.05, "fog glow reaches edge: {}", out.data[0]);
    assert!(
        (out.data[4 * 4] - out.data[0]).abs() < 1e-6,
        "uniform glow: center {} edge {}",
        out.data[4 * 4],
        out.data[0]
    );
    let orig = glare_dag(GlareType::FogGlow, 1.0, 1);
    let out = orig
        .evaluate_output("gl", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data[4 * 4], 1.0);
    assert_eq!(out.data[0], 0.0);
    let streak = glare_dag(GlareType::Streaks, -1.0, 1);
    let out = streak
        .evaluate_output("gl", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!(out.data[5 * 4] > 0.01, "streak neighbor: {}", out.data[5 * 4]);

    let mut inputs5 = BTreeMap::new();
    let mut impulse = vec![0.0f32; 25];
    impulse[12] = 1.0;
    inputs5.insert(AovChannel::Combined, gray(5, 5, &impulse));
    let sun = glare_dag(GlareType::SunBeams, -1.0, 1);
    let out = sun
        .evaluate_output("gl", "image", &inputs5)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[(2 * 5 + 2) * 4] - 1.0).abs() < 1e-6, "sun center saturated");
}

#[test]
fn dag_bokeh_defocus_vector_analytic() {
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]));
    inputs.insert(AovChannel::Specular, gray(3, 1, &[0.5, 0.5, 0.5]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            aov_node("kern", AovChannel::Specular),
            DagNode {
                id: "bb".into(),
                kind: DagNodeKind::BokehBlur,
            },
        ],
        links: vec![
            link("src", "image", "bb", "image"),
            link("kern", "image", "bb", "bokeh"),
        ],
    };
    let out = dag
        .evaluate_output("bb", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    for x in 1..4 {
        assert!((out.data[x * 4] - 1.0 / 3.0).abs() < 1e-6, "bokeh x={x}: {}", out.data[x * 4]);
    }
    assert_eq!(out.data[0], 0.0);

    let defocus_dag = |depth: f32| {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]));
        inputs.insert(AovChannel::Depth, gray(5, 1, &[depth; 5]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                aov_node("z", AovChannel::Depth),
                DagNode {
                    id: "df".into(),
                    kind: DagNodeKind::Defocus {
                        focus_z: 0.5,
                        max_blur: 8.0,
                        scale: 4.0,
                    },
                },
            ],
            links: vec![
                link("src", "image", "df", "image"),
                link("z", "image", "df", "z"),
            ],
        };
        dag.evaluate_output("df", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone()
    };
    let sharp = defocus_dag(0.5);
    assert_eq!(sharp.data[2 * 4], 1.0);
    assert_eq!(sharp.data[0], 0.0);
    let blurred = defocus_dag(0.0);
    assert!((blurred.data[2 * 4] - 0.2).abs() < 1e-6, "defocus center: {}", blurred.data[2 * 4]);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "vel".into(),
                kind: DagNodeKind::BlankImage {
                    width: 5,
                    height: 1,
                    color: [2.0, 0.0, 0.0, 1.0],
                },
            },
            DagNode {
                id: "vb".into(),
                kind: DagNodeKind::VectorBlur {
                    samples: 3,
                    scale: 1.0,
                },
            },
        ],
        links: vec![
            link("src", "image", "vb", "image"),
            link("vel", "image", "vb", "vector"),
        ],
    };
    let out = dag
        .evaluate_output("vb", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    let want = [0.0f32, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0, 0.0];
    for x in 0..5 {
        assert!((out.data[x * 4] - want[x]).abs() < 1e-5, "vector x={x}: {}", out.data[x * 4]);
    }
}

#[test]
fn dag_kuwahara_inpaint_despeckle_smaa_feather_analytic() {
    let mut step_data = Vec::new();
    for a in [1.0f32, 1.0, 0.0, 0.0, 0.0] {
        step_data.extend_from_slice(&[0.5, 0.5, 0.5, a]);
    }
    let mut inputs = BTreeMap::new();
    inputs.insert(
        AovChannel::Combined,
        FloatImage {
            width: 5,
            height: 1,
            data: step_data,
        },
    );
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "feather".into(),
                kind: DagNodeKind::DilateErode {
                    iterations: 1,
                    erode: false,
                    mode: DilateErodeMode::Feather,
                    distance: 2.0,
                },
            },
        ],
        links: vec![link("src", "image", "feather", "image")],
    };
    let out = dag
        .evaluate_output("feather", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[2 * 4 + 3] - 0.75).abs() < 1e-6, "feather x2 alpha: {}", out.data[2 * 4 + 3]);
    assert!((out.data[3 * 4 + 3] - 0.5).abs() < 1e-6, "feather x3 alpha: {}", out.data[3 * 4 + 3]);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(3, 1, &[1.0, 5.0, 0.0]));
    inputs.insert(AovChannel::Specular, gray(3, 1, &[0.0, 1.0, 0.0]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            aov_node("mask", AovChannel::Specular),
            DagNode {
                id: "inp".into(),
                kind: DagNodeKind::Inpaint,
            },
        ],
        links: vec![
            link("src", "image", "inp", "image"),
            link("mask", "image", "inp", "mask"),
        ],
    };
    let out = dag
        .evaluate_output("inp", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[4] - 0.5).abs() < 1e-6, "inpaint center: {}", out.data[4]);

    let mut inputs = BTreeMap::new();
    inputs.insert(
        AovChannel::Combined,
        gray(3, 3, &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]),
    );
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "des".into(),
                kind: DagNodeKind::Despeckle,
            },
        ],
        links: vec![link("src", "image", "des", "image")],
    };
    let out = dag
        .evaluate_output("des", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data[(1 * 3 + 1) * 4], 0.0, "despeckle removes impulse");

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(4, 1, &[0.0, 0.0, 1.0, 1.0]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "aa".into(),
                kind: DagNodeKind::AntiAliasing { threshold: 0.1 },
            },
        ],
        links: vec![link("src", "image", "aa", "image")],
    };
    let out = dag
        .evaluate_output("aa", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!(out.data[1 * 4] < 0.2, "smaa left of edge: {}", out.data[1 * 4]);
    assert!(out.data[2 * 4] > 0.8, "smaa right of edge: {}", out.data[2 * 4]);

    let mut inputs = BTreeMap::new();
    inputs.insert(
        AovChannel::Combined,
        gray(3, 3, &[0.0, 0.0, 9.0, 0.0, 1.0, 9.0, 9.0, 9.0, 9.0]),
    );
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "kuw".into(),
                kind: DagNodeKind::Kuwahara {
                    mode: KuwaharaMode::Classic,
                    radius: 1,
                },
            },
        ],
        links: vec![link("src", "image", "kuw", "image")],
    };
    let out = dag
        .evaluate_output("kuw", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[(1 * 3 + 1) * 4] - 0.25).abs() < 1e-6, "kuwahara center: {}", out.data[(1 * 3 + 1) * 4]);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(3, 1, &[0.0, 0.5, 0.9]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "den".into(),
                kind: DagNodeKind::Denoise {
                    sigma_color: 0.1,
                    sigma_space: 1.0,
                },
            },
        ],
        links: vec![link("src", "image", "den", "image")],
    };
    let out = dag
        .evaluate_output("den", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!(out.data[4] > 0.49, "denoise center preserved: {}", out.data[4]);
}

#[test]
fn dag_grade_family_analytic_4() {
    let cb_node = |id: &str,
                   mode: ColorBalanceMode,
                   lift: [f32; 3],
                   gamma: [f32; 3],
                   gain: [f32; 3],
                   offset: [f32; 3],
                   power: [f32; 3],
                   slope: [f32; 3]|
     -> DagNode {
        DagNode {
            id: id.to_string(),
            kind: DagNodeKind::ColorBalance {
                lift,
                gamma,
                gain,
                mode,
                offset,
                power,
                slope,
                factor: 1.0,
                input_temperature: 6500.0,
                input_tint: 10.0,
                output_temperature: 6500.0,
                output_tint: 10.0,
            },
        }
    };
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
        cb_node(
            "cb",
            ColorBalanceMode::LiftGammaGain,
            [0.2; 3],
            [1.0; 3],
            [1.0; 3],
            [0.0; 3],
            [1.0; 3],
            [1.0; 3],
        ),
        gray(1, 1, &[0.5]),
    );
    assert!((out.data[0] - 0.1).abs() < 1e-6, "blender lgg: {}", out.data[0]);
    let out = run1(
        cb_node(
            "cb",
            ColorBalanceMode::AscCdl,
            [0.0; 3],
            [1.0; 3],
            [1.0; 3],
            [0.1; 3],
            [1.0; 3],
            [2.0; 3],
        ),
        gray(1, 1, &[0.5]),
    );
    assert!((out.data[0] - 1.1).abs() < 1e-6, "asc cdl: {}", out.data[0]);
    let img = FloatImage {
        width: 1,
        height: 1,
        data: vec![0.2, 0.4, 0.6, 1.0],
    };
    let out = run1(
        cb_node(
            "cb",
            ColorBalanceMode::Whitepoint,
            [0.0; 3],
            [1.0; 3],
            [1.0; 3],
            [0.0; 3],
            [1.0; 3],
            [1.0; 3],
        ),
        img.clone(),
    );
    for ch in 0..3 {
        assert!((out.data[ch] - img.data[ch]).abs() < 1e-4, "whitepoint identity ch{ch}");
    }

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(1, 1, &[0.1]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "cc".into(),
                kind: DagNodeKind::ColorCorrection {
                    master: ColorCorrectionBand::default(),
                    highlights: ColorCorrectionBand::default(),
                    midtones: ColorCorrectionBand::default(),
                    shadows: ColorCorrectionBand {
                        offset: 0.2,
                        ..ColorCorrectionBand::default()
                    },
                    start_midtones: 0.2,
                    end_midtones: 0.7,
                    apply_red: true,
                    apply_green: true,
                    apply_blue: true,
                    mask: 1.0,
                },
            },
        ],
        links: vec![link("src", "image", "cc", "image")],
    };
    let out = dag
        .evaluate_output("cc", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[0] - 0.3).abs() < 1e-6, "cc shadows offset: {}", out.data[0]);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(1, 1, &[0.25]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "exp".into(),
                kind: DagNodeKind::Exposure { exposure: 1.0 },
            },
        ],
        links: vec![link("src", "image", "exp", "image")],
    };
    let out = dag
        .evaluate_output("exp", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[0] - 0.5).abs() < 1e-6, "exposure: {}", out.data[0]);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(3, 1, &[0.0, 0.5, 1.0]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "lev".into(),
                kind: DagNodeKind::Levels {
                    channel: LevelsChannel::Red,
                },
            },
        ],
        links: vec![link("src", "image", "lev", "image")],
    };
    let all = dag.evaluate(&inputs).unwrap();
    let getf = |k: &str| match all.get(k).unwrap() {
        DagValue::Float(v) => *v,
        other => panic!("{k} not float: {other:?}"),
    };
    assert!((getf("lev.mean") - 0.5).abs() < 1e-6);
    assert!((getf("lev.standard_deviation") - (1.0f32 / 6.0).sqrt()).abs() < 1e-6);
    assert_eq!(getf("lev.minimum"), 0.0);
    assert_eq!(getf("lev.maximum"), 1.0);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(2, 1, &[0.25, 0.75]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "nrm".into(),
                kind: DagNodeKind::Normalize,
            },
        ],
        links: vec![link("src", "image", "nrm", "image")],
    };
    let out = dag
        .evaluate_output("nrm", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data[0], 0.0);
    assert!((out.data[4] - 1.0).abs() < 1e-6);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(1, 1, &[0.18]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "tm".into(),
                kind: DagNodeKind::ToneMap {
                    tone_type: ToneMapType::RhSimple,
                    key: 0.18,
                    balance: 1.0,
                    gamma: 1.0,
                    intensity: 0.0,
                    contrast: 0.0,
                    light_adaptation: 0.0,
                    chromatic_adaptation: 0.0,
                },
            },
        ],
        links: vec![link("src", "image", "tm", "image")],
    };
    let out = dag
        .evaluate_output("tm", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[0] - 0.18 / 1.18).abs() < 1e-5, "rh simple: {}", out.data[0]);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(1, 1, &[0.5]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "tm".into(),
                kind: DagNodeKind::ToneMap {
                    tone_type: ToneMapType::Photoreceptor,
                    key: 0.18,
                    balance: 1.0,
                    gamma: 1.0,
                    intensity: 0.0,
                    contrast: 0.0,
                    light_adaptation: 0.0,
                    chromatic_adaptation: 0.0,
                },
            },
        ],
        links: vec![link("src", "image", "tm", "image")],
    };
    let out = dag
        .evaluate_output("tm", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[0] - 0.5).abs() < 1e-6, "photoreceptor: {}", out.data[0]);
}

#[test]
fn dag_hue_hsv_curves_analytic_4() {
    let solid = |rgb: [f32; 3]| FloatImage {
        width: 1,
        height: 1,
        data: vec![rgb[0], rgb[1], rgb[2], 1.0],
    };
    let run = |node: DagNode, img: FloatImage| -> FloatImage {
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
    let out = run(
        DagNode {
            id: "hc".into(),
            kind: DagNodeKind::HueCorrect {
                hue_curve: vec![[0.0, 0.75], [1.0, 0.75]],
                saturation_curve: vec![[0.0, 0.25], [1.0, 0.25]],
                value_curve: vec![[0.0, 0.5], [1.0, 0.5]],
                factor: 1.0,
            },
        },
        solid([1.0, 0.0, 0.0]),
    );
    assert!((out.data[0] - 0.75).abs() < 1e-5, "hc r: {}", out.data[0]);
    assert!((out.data[1] - 1.0).abs() < 1e-5, "hc g: {}", out.data[1]);
    assert!((out.data[2] - 0.5).abs() < 1e-5, "hc b: {}", out.data[2]);

    let out = run(
        DagNode {
            id: "hsv".into(),
            kind: DagNodeKind::Hsv {
                hue: 1.0 / 3.0,
                saturation: 0.5,
                value: 1.0,
                factor: 1.0,
            },
        },
        solid([1.0, 0.0, 0.0]),
    );
    assert!((out.data[0] - 0.5).abs() < 1e-5, "hsv r: {}", out.data[0]);
    assert!((out.data[1] - 1.0).abs() < 1e-5, "hsv g: {}", out.data[1]);
    assert!((out.data[2] - 0.5).abs() < 1e-5, "hsv b: {}", out.data[2]);

    let out = run(
        DagNode {
            id: "rc".into(),
            kind: DagNodeKind::RgbCurves {
                master: vec![],
                red: vec![[0.0, 0.0], [0.5, 0.75], [1.0, 1.0]],
                green: vec![],
                blue: vec![],
                black_level: 0.0,
                white_level: 1.0,
            },
        },
        solid([0.5, 0.5, 0.5]),
    );
    assert!((out.data[0] - 0.75).abs() < 1e-6, "rc r: {}", out.data[0]);
    assert!((out.data[1] - 0.5).abs() < 1e-6, "rc g identity: {}", out.data[1]);
}

#[test]
fn dag_alpha_convert_combine_ocio_analytic_4() {
    let solid = |px: [f32; 4]| FloatImage {
        width: 1,
        height: 1,
        data: px.to_vec(),
    };
    let run2 = |node: DagNode, bg: FloatImage, fg: FloatImage, fg_ch: AovChannel| -> FloatImage {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, bg);
        inputs.insert(fg_ch, fg);
        let id = node.id.clone();
        let src_id = if matches!(node.kind, DagNodeKind::AlphaOver { .. }) {
            "bg"
        } else {
            "src"
        };
        let dag = CompositorDag {
            nodes: vec![aov_node("src", AovChannel::Combined), aov_node("bg", AovChannel::Combined), aov_node("fg", fg_ch), node],
            links: vec![
                link(src_id, "image", &id, "background"),
                link("fg", "image", &id, "foreground"),
            ],
        };
        dag.evaluate_output(&id, "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone()
    };
    let out = run2(
        DagNode {
            id: "ao".into(),
            kind: DagNodeKind::AlphaOver {
                mode: AlphaOverMode::Premultiplied,
                factor: 1.0,
            },
        },
        solid([0.0, 0.0, 1.0, 1.0]),
        solid([0.5, 0.0, 0.0, 0.5]),
        AovChannel::Specular,
    );
    assert!((out.data[0] - 0.5).abs() < 1e-6, "ao r: {}", out.data[0]);
    assert!((out.data[2] - 0.5).abs() < 1e-6, "ao b: {}", out.data[2]);
    assert!((out.data[3] - 1.0).abs() < 1e-6, "ao a: {}", out.data[3]);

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
            id: "ac".into(),
            kind: DagNodeKind::AlphaConvert { premultiply: true },
        },
        solid([1.0, 0.0, 0.0, 0.5]),
    );
    assert!((out.data[0] - 0.5).abs() < 1e-6 && out.data[3] == 0.5);
    let out = run1(
        DagNode {
            id: "inv".into(),
            kind: DagNodeKind::Invert,
        },
        solid([0.25, 0.5, 0.75, 1.0]),
    );
    assert_eq!(out.data, vec![0.75, 0.5, 0.25, 0.0]);
    let out = run1(
        DagNode {
            id: "bw".into(),
            kind: DagNodeKind::RgbToBw,
        },
        solid([1.0, 0.0, 0.0, 1.0]),
    );
    assert!((out.data[0] - 0.2126).abs() < 1e-6, "bw: {}", out.data[0]);
    assert_eq!(out.data[3], 1.0);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, solid([0.2, 0.2, 0.2, 1.0]));
    inputs.insert(AovChannel::Specular, solid([0.75, 0.0, 0.0, 1.0]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            aov_node("alpha", AovChannel::Specular),
            DagNode {
                id: "sa".into(),
                kind: DagNodeKind::SetAlpha,
            },
        ],
        links: vec![
            link("src", "image", "sa", "image"),
            link("alpha", "image", "sa", "alpha"),
        ],
    };
    let out = dag
        .evaluate_output("sa", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[3] - 0.75).abs() < 1e-6, "set alpha: {}", out.data[3]);

    let dag = CompositorDag {
        nodes: vec![
            DagNode {
                id: "comb".into(),
                kind: DagNodeKind::CombineColor {
                    mode: CombineMode::Hsva,
                    values: [0.0, 1.0, 1.0, 1.0],
                },
            },
            DagNode {
                id: "sep".into(),
                kind: DagNodeKind::SeparateColor {
                    mode: CombineMode::Hsva,
                },
            },
        ],
        links: vec![link("comb", "color", "sep", "color")],
    };
    let inputs = BTreeMap::new();
    let all = dag.evaluate(&inputs).unwrap();
    assert_eq!(all.get("comb.color").unwrap(), &DagValue::Color([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(all.get("sep.h").unwrap(), &DagValue::Float(0.0));
    assert_eq!(all.get("sep.s").unwrap(), &DagValue::Float(1.0));
    assert_eq!(all.get("sep.v").unwrap(), &DagValue::Float(1.0));

    let out = run1(
        DagNode {
            id: "ccs".into(),
            kind: DagNodeKind::ConvertColorSpace {
                from: "linear".to_string(),
                to: "srgb_texture".to_string(),
                config_yaml: String::new(),
            },
        },
        solid([0.5, 0.5, 0.5, 1.0]),
    );
    let want = 0.5f64.powf(1.0 / 2.2) as f32;
    assert!((out.data[0] - want).abs() < 1e-5, "ccs {} != {want}", out.data[0]);

    let out = run1(
        DagNode {
            id: "ctd".into(),
            kind: DagNodeKind::ConvertToDisplay {
                view: "Raw".to_string(),
                display: "sRGB".to_string(),
            },
        },
        solid([0.25, 0.5, 0.75, 1.0]),
    );
    assert_eq!(out.data, vec![0.25, 0.5, 0.75, 1.0]);

    let dag = CompositorDag {
        nodes: vec![
            DagNode {
                id: "x".into(),
                kind: DagNodeKind::ValueInput { value: 0.1 },
            },
            DagNode {
                id: "y".into(),
                kind: DagNodeKind::ValueInput { value: 0.2 },
            },
            DagNode {
                id: "z".into(),
                kind: DagNodeKind::ValueInput { value: 0.3 },
            },
            DagNode {
                id: "nrm".into(),
                kind: DagNodeKind::Normal,
            },
        ],
        links: vec![
            link("x", "value", "nrm", "x"),
            link("y", "value", "nrm", "y"),
            link("z", "value", "nrm", "z"),
        ],
    };
    let inputs = BTreeMap::new();
    let all = dag.evaluate(&inputs).unwrap();
    assert_eq!(
        all.get("nrm.color").unwrap(),
        &DagValue::Color([0.1, 0.2, 0.3, 1.0])
    );
}

#[test]
fn dag_masks_and_sdf_analytic_5() {
    let mask_node = |kind: DagNodeKind| DagNode {
        id: "m".into(),
        kind,
    };
    let _ = mask_node(DagNodeKind::DoubleEdgeMask);
    let dag = CompositorDag {
        nodes: vec![DagNode {
            id: "box".into(),
            kind: DagNodeKind::BoxMask {
                width: 0.4,
                height: 0.4,
                x: 0.5,
                y: 0.5,
                rotation_deg: 0.0,
                image_width: 5,
                image_height: 5,
            },
        }],
        links: vec![],
    };
    let inputs = BTreeMap::new();
    let out = dag
        .evaluate_output("box", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data[(2 * 5 + 2) * 4], 1.0, "box center inside");
    assert_eq!(out.data[(1 * 5 + 2) * 4], 1.0, "box edge-mid inside");
    assert_eq!(out.data[0], 0.0, "box corner outside");

    let dag = CompositorDag {
        nodes: vec![DagNode {
            id: "ell".into(),
            kind: DagNodeKind::EllipseMask {
                width: 0.4,
                height: 0.4,
                x: 0.5,
                y: 0.5,
                rotation_deg: 0.0,
                image_width: 5,
                image_height: 5,
            },
        }],
        links: vec![],
    };
    let out = dag
        .evaluate_output("ell", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data[(2 * 5 + 2) * 4], 1.0, "ellipse center inside");
    assert_eq!(out.data[(1 * 5 + 2) * 4], 1.0, "ellipse edge-mid inside");
    assert_eq!(out.data[0], 0.0, "ellipse corner outside");

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(3, 1, &[1.0, 1.0, 1.0]));
    inputs.insert(AovChannel::Specular, gray(3, 1, &[0.0, 1.0, 0.0]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("outer", AovChannel::Combined),
            aov_node("inner", AovChannel::Specular),
            DagNode {
                id: "de".into(),
                kind: DagNodeKind::DoubleEdgeMask,
            },
        ],
        links: vec![
            link("inner", "image", "de", "inner_mask"),
            link("outer", "image", "de", "outer_mask"),
        ],
    };
    let out = dag
        .evaluate_output("de", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data[0], 1.0);
    assert_eq!(out.data[4], 0.0);
    assert_eq!(out.data[8], 1.0);

    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(5, 1, &[1.0, 1.0, 0.0, 0.0, 0.0]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "sdf".into(),
                kind: DagNodeKind::MaskToSdf,
            },
        ],
        links: vec![link("src", "image", "sdf", "mask")],
    };
    let out = dag
        .evaluate_output("sdf", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[1 * 4] - 1.0).abs() < 1e-6, "sdf fg +1: {}", out.data[1 * 4]);
    assert!((out.data[2 * 4] + 1.0).abs() < 1e-6, "sdf bg -1: {}", out.data[2 * 4]);
}

