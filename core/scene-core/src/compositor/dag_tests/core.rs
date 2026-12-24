use super::*;

#[test]
fn dag_branching_mix_evaluates_independently_of_insertion_order() {
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(2, 1, &[0.0, 1.0]));
    inputs.insert(AovChannel::Specular, gray(2, 1, &[1.0, 0.0]));

    let nodes = vec![
        DagNode {
            id: "combined".into(),
            kind: DagNodeKind::AovImageInput {
                channel: AovChannel::Combined,
            },
        },
        DagNode {
            id: "specular".into(),
            kind: DagNodeKind::AovImageInput {
                channel: AovChannel::Specular,
            },
        },
        DagNode {
            id: "blur".into(),
            kind: DagNodeKind::Blur {
                        radius: 1,
                        blur_type: BlurType::Box,
                        sigma: 1.0,
                    },
        },
        DagNode {
            id: "bright".into(),
            kind: DagNodeKind::BrightContrast {
                brightness: 0.25,
                contrast: 1.0,
            },
        },
        DagNode {
            id: "mix".into(),
            kind: DagNodeKind::Mix { factor: 0.5 },
        },
        DagNode {
            id: "viewer".into(),
            kind: DagNodeKind::Viewer,
        },
    ];
    let links = vec![
        link("combined", "image", "blur", "image"),
        link("specular", "image", "bright", "image"),
        link("blur", "image", "mix", "image_a"),
        link("bright", "image", "mix", "image_b"),
        link("mix", "image", "viewer", "image"),
    ];
    let dag = CompositorDag { nodes, links };
    let out = dag
        .evaluate_output("viewer", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[0] - 19.0 / 24.0).abs() < 1e-6, "px0 mix: {}", out.data[0]);
    assert!((out.data[4] - 11.0 / 24.0).abs() < 1e-6, "px1 mix: {}", out.data[4]);
    assert!((out.data[7] - 1.0).abs() < 1e-6, "alpha preserved");

    let mut shuffled = dag.clone();
    shuffled.nodes.reverse();
    shuffled.links.reverse();
    let out2 = shuffled
        .evaluate_output("viewer", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data, out2.data);
    assert_eq!(dag.topological_order().unwrap(), shuffled.topological_order().unwrap());
}

#[test]
fn dag_float_socket_drives_mix_factor() {
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(2, 1, &[0.0, 1.0]));
    inputs.insert(AovChannel::Specular, gray(2, 1, &[1.0, 0.0]));
    let dag = CompositorDag {
        nodes: vec![
            DagNode {
                id: "combined".into(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::Combined,
                },
            },
            DagNode {
                id: "specular".into(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::Specular,
                },
            },
            DagNode {
                id: "blur".into(),
                kind: DagNodeKind::Blur {
                        radius: 1,
                        blur_type: BlurType::Box,
                        sigma: 1.0,
                    },
            },
            DagNode {
                id: "bright".into(),
                kind: DagNodeKind::BrightContrast {
                    brightness: 0.25,
                    contrast: 1.0,
                },
            },
            DagNode {
                id: "factor".into(),
                kind: DagNodeKind::ValueInput { value: 0.25 },
            },
            DagNode {
                id: "mix".into(),
                kind: DagNodeKind::Mix { factor: 0.5 },
            },
        ],
        links: vec![
            link("combined", "image", "blur", "image"),
            link("specular", "image", "bright", "image"),
            link("blur", "image", "mix", "image_a"),
            link("bright", "image", "mix", "image_b"),
            link("factor", "value", "mix", "factor"),
        ],
    };
    let out = dag
        .evaluate_output("mix", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[0] - 0.5625).abs() < 1e-6, "px0: {}", out.data[0]);
    assert!((out.data[0] - 19.0 / 24.0).abs() > 0.1);
}

#[test]
fn dag_cycle_type_and_link_errors_are_checked() {
    let cyclic = CompositorDag {
        nodes: vec![
            DagNode {
                id: "a".into(),
                kind: DagNodeKind::Viewer,
            },
            DagNode {
                id: "b".into(),
                kind: DagNodeKind::Viewer,
            },
        ],
        links: vec![
            link("a", "image", "b", "image"),
            link("b", "image", "a", "image"),
        ],
    };
    let err = cyclic.validate().unwrap_err();
    assert!(err.contains("[CHECK]") && err.contains("cycle"), "cycle err: {err}");

    let mismatched = CompositorDag {
        nodes: vec![
            DagNode {
                id: "factor".into(),
                kind: DagNodeKind::ValueInput { value: 0.5 },
            },
            DagNode {
                id: "blur".into(),
                kind: DagNodeKind::Blur {
                        radius: 1,
                        blur_type: BlurType::Box,
                        sigma: 1.0,
                    },
            },
        ],
        links: vec![link("factor", "value", "blur", "image")],
    };
    let err = mismatched.validate().unwrap_err();
    assert!(err.contains("socket type mismatch"), "mismatch err: {err}");

    let unknown_node = CompositorDag {
        nodes: vec![DagNode {
            id: "blur".into(),
            kind: DagNodeKind::Blur {
                        radius: 1,
                        blur_type: BlurType::Box,
                        sigma: 1.0,
                    },
        }],
        links: vec![link("ghost", "image", "blur", "image")],
    };
    assert!(unknown_node.validate().unwrap_err().contains("unknown"));

    let unknown_socket = CompositorDag {
        nodes: vec![
            DagNode {
                id: "src".into(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::Combined,
                },
            },
            DagNode {
                id: "blur".into(),
                kind: DagNodeKind::Blur {
                        radius: 1,
                        blur_type: BlurType::Box,
                        sigma: 1.0,
                    },
            },
        ],
        links: vec![link("src", "nope", "blur", "image")],
    };
    assert!(unknown_socket
        .validate()
        .unwrap_err()
        .contains("no output socket"));

    let duplicate_driver = CompositorDag {
        nodes: vec![
            DagNode {
                id: "a".into(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::Combined,
                },
            },
            DagNode {
                id: "b".into(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::Depth,
                },
            },
            DagNode {
                id: "blur".into(),
                kind: DagNodeKind::Blur {
                        radius: 1,
                        blur_type: BlurType::Box,
                        sigma: 1.0,
                    },
            },
        ],
        links: vec![
            link("a", "image", "blur", "image"),
            link("b", "image", "blur", "image"),
        ],
    };
    assert!(duplicate_driver
        .validate()
        .unwrap_err()
        .contains("multiple links"));

    let duplicate_id = CompositorDag {
        nodes: vec![
            DagNode {
                id: "x".into(),
                kind: DagNodeKind::Viewer,
            },
            DagNode {
                id: "x".into(),
                kind: DagNodeKind::Viewer,
            },
        ],
        links: vec![],
    };
    assert!(duplicate_id.validate().unwrap_err().contains("duplicate"));
}

#[test]
fn dag_missing_inputs_are_checked_errors() {
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(1, 1, &[0.5]));
    let dag = CompositorDag {
        nodes: vec![
            DagNode {
                id: "combined".into(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::Combined,
                },
            },
            DagNode {
                id: "mix".into(),
                kind: DagNodeKind::Mix { factor: 0.5 },
            },
        ],
        links: vec![link("combined", "image", "mix", "image_a")],
    };
    let err = dag.evaluate(&inputs).unwrap_err();
    assert!(err.contains("[CHECK]") && err.contains("image_b"), "missing err: {err}");

    let dag = CompositorDag {
        nodes: vec![DagNode {
            id: "depth".into(),
            kind: DagNodeKind::AovImageInput {
                channel: AovChannel::Depth,
            },
        }],
        links: vec![],
    };
    let err = dag.evaluate(&inputs).unwrap_err();
    assert!(err.contains("missing AOV input"), "aov err: {err}");
}

#[test]
fn dag_serde_roundtrip_and_link_defaults() {
    let dag = CompositorDag {
        nodes: vec![
            DagNode {
                id: "factor".into(),
                kind: DagNodeKind::ValueInput { value: 0.25 },
            },
            DagNode {
                id: "mix".into(),
                kind: DagNodeKind::Mix { factor: 0.5 },
            },
        ],
        links: vec![link("factor", "value", "mix", "factor")],
    };
    let json = serde_json::to_string(&dag).unwrap();
    let back: CompositorDag = serde_json::from_str(&json).unwrap();
    assert_eq!(dag, back);

    let minimal = r#"{"nodes":[{"id":"v","kind":{"type":"value_input","value":0.25}}]}"#;
    let parsed: CompositorDag = serde_json::from_str(minimal).unwrap();
    assert_eq!(parsed.nodes.len(), 1);
    assert!(parsed.links.is_empty());
}

#[test]
fn dag_group_instance_matches_manual_chain() {
    let template = DagTemplate {
        inputs: vec![decl("image", SocketType::Image)],
        outputs: vec![decl("image", SocketType::Image)],
        dag: Box::new(CompositorDag {
            nodes: vec![
                DagNode {
                    id: "gin".into(),
                    kind: DagNodeKind::GroupInput {
                        name: "image".into(),
                        socket_type: SocketType::Image,
                    },
                },
                DagNode {
                    id: "blur".into(),
                    kind: DagNodeKind::Blur {
                        radius: 1,
                        blur_type: BlurType::Box,
                        sigma: 1.0,
                    },
                },
                DagNode {
                    id: "bright".into(),
                    kind: DagNodeKind::BrightContrast {
                        brightness: 0.25,
                        contrast: 1.0,
                    },
                },
                DagNode {
                    id: "gout".into(),
                    kind: DagNodeKind::GroupOutput {
                        name: "image".into(),
                        socket_type: SocketType::Image,
                    },
                },
            ],
            links: vec![
                link("gin", "value", "blur", "image"),
                link("blur", "image", "bright", "image"),
                link("bright", "image", "gout", "value"),
            ],
        }),
    };
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(2, 1, &[0.0, 1.0]));
    let grouped = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "grp".into(),
                kind: DagNodeKind::GroupInstance {
                    template: Box::new(template.clone()),
                },
            },
        ],
        links: vec![link("src", "image", "grp", "image")],
    };
    let out = grouped
        .evaluate_output("grp", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[0] - 7.0 / 12.0).abs() < 1e-6, "grouped px0: {}", out.data[0]);
    assert!((out.data[4] - 11.0 / 12.0).abs() < 1e-6, "grouped px1: {}", out.data[4]);

    let flat = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "blur".into(),
                kind: DagNodeKind::Blur {
                        radius: 1,
                        blur_type: BlurType::Box,
                        sigma: 1.0,
                    },
            },
            DagNode {
                id: "bright".into(),
                kind: DagNodeKind::BrightContrast {
                    brightness: 0.25,
                    contrast: 1.0,
                },
            },
        ],
        links: vec![
            link("src", "image", "blur", "image"),
            link("blur", "image", "bright", "image"),
        ],
    };
    let flat_out = flat
        .evaluate_output("bright", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data, flat_out.data);
}

#[test]
fn dag_repeat_zone_accumulates_carried_image() {
    let body = DagTemplate {
        inputs: vec![decl("image", SocketType::Image)],
        outputs: vec![decl("image", SocketType::Image)],
        dag: Box::new(CompositorDag {
            nodes: vec![
                DagNode {
                    id: "gin".into(),
                    kind: DagNodeKind::GroupInput {
                        name: "image".into(),
                        socket_type: SocketType::Image,
                    },
                },
                DagNode {
                    id: "step".into(),
                    kind: DagNodeKind::BrightContrast {
                        brightness: 0.1,
                        contrast: 1.0,
                    },
                },
                DagNode {
                    id: "gout".into(),
                    kind: DagNodeKind::GroupOutput {
                        name: "image".into(),
                        socket_type: SocketType::Image,
                    },
                },
            ],
            links: vec![
                link("gin", "value", "step", "image"),
                link("step", "image", "gout", "value"),
            ],
        }),
    };
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(1, 1, &[0.0]));
    for (iterations, expected) in [(1usize, 0.1f32), (3usize, 0.3f32)] {
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "rep".into(),
                    kind: DagNodeKind::RepeatZone {
                        iterations,
                        carried: vec!["image".to_string()],
                        body: Box::new(body.clone()),
                    },
                },
            ],
            links: vec![link("src", "image", "rep", "image")],
        };
        let out = dag
            .evaluate_output("rep", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!(
            (out.data[0] - expected).abs() < 1e-6,
            "iterations={iterations} px0 {} != {expected}",
            out.data[0]
        );
    }
}

#[test]
fn dag_bundle_carries_typed_values_to_mix() {
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(2, 1, &[0.0, 1.0]));
    inputs.insert(AovChannel::Specular, gray(2, 1, &[1.0, 0.0]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("combined", AovChannel::Combined),
            aov_node("specular", AovChannel::Specular),
            DagNode {
                id: "blur".into(),
                kind: DagNodeKind::Blur {
                        radius: 1,
                        blur_type: BlurType::Box,
                        sigma: 1.0,
                    },
            },
            DagNode {
                id: "bright".into(),
                kind: DagNodeKind::BrightContrast {
                    brightness: 0.25,
                    contrast: 1.0,
                },
            },
            DagNode {
                id: "factor".into(),
                kind: DagNodeKind::ValueInput { value: 0.25 },
            },
            DagNode {
                id: "bundle".into(),
                kind: DagNodeKind::BundleCreate {
                    fields: vec![decl("factor", SocketType::Float)],
                },
            },
            DagNode {
                id: "unbundle".into(),
                kind: DagNodeKind::Unbundle {
                    fields: vec![decl("factor", SocketType::Float)],
                },
            },
            DagNode {
                id: "mix".into(),
                kind: DagNodeKind::Mix { factor: 0.5 },
            },
        ],
        links: vec![
            link("combined", "image", "blur", "image"),
            link("specular", "image", "bright", "image"),
            link("factor", "value", "bundle", "factor"),
            link("bundle", "bundle", "unbundle", "bundle"),
            link("blur", "image", "mix", "image_a"),
            link("bright", "image", "mix", "image_b"),
            link("unbundle", "factor", "mix", "factor"),
        ],
    };
    let out = dag
        .evaluate_output("mix", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert!((out.data[0] - 0.5625).abs() < 1e-6, "bundled factor px0: {}", out.data[0]);
}

#[test]
fn dag_split_wipes_analytically() {
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(4, 1, &[1.0, 1.0, 1.0, 1.0]));
    inputs.insert(AovChannel::Specular, gray(4, 1, &[0.0, 0.0, 0.0, 0.0]));
    let vertical = CompositorDag {
        nodes: vec![
            aov_node("a", AovChannel::Combined),
            aov_node("b", AovChannel::Specular),
            DagNode {
                id: "split".into(),
                kind: DagNodeKind::Split {
                    axis: SplitAxis::Vertical,
                    factor: 0.5,
                },
            },
        ],
        links: vec![
            link("a", "image", "split", "image_a"),
            link("b", "image", "split", "image_b"),
        ],
    };
    let out = vertical
        .evaluate_output("split", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    let row: Vec<f32> = (0..4).map(|x| out.data[x * 4]).collect();
    assert_eq!(row, vec![1.0, 1.0, 0.0, 0.0], "vertical wipe row: {row:?}");

    let mut inputs_h = BTreeMap::new();
    inputs_h.insert(AovChannel::Combined, gray(1, 4, &[1.0, 1.0, 1.0, 1.0]));
    inputs_h.insert(AovChannel::Specular, gray(1, 4, &[0.0, 0.0, 0.0, 0.0]));
    let horizontal = CompositorDag {
        nodes: vec![
            aov_node("a", AovChannel::Combined),
            aov_node("b", AovChannel::Specular),
            DagNode {
                id: "split".into(),
                kind: DagNodeKind::Split {
                    axis: SplitAxis::Horizontal,
                    factor: 0.5,
                },
            },
        ],
        links: vec![
            link("a", "image", "split", "image_a"),
            link("b", "image", "split", "image_b"),
        ],
    };
    let out = horizontal
        .evaluate_output("split", "image", &inputs_h)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    let col: Vec<f32> = (0..4).map(|y| out.data[y * 4]).collect();
    assert_eq!(col, vec![1.0, 1.0, 0.0, 0.0], "horizontal wipe column: {col:?}");
}

#[test]
fn dag_group_repeat_and_split_errors_are_checked() {
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(1, 1, &[0.5]));

    let identity_body = DagTemplate {
        inputs: vec![decl("image", SocketType::Image)],
        outputs: vec![decl("image", SocketType::Image)],
        dag: Box::new(CompositorDag {
            nodes: vec![
                DagNode {
                    id: "gin".into(),
                    kind: DagNodeKind::GroupInput {
                        name: "image".into(),
                        socket_type: SocketType::Image,
                    },
                },
                DagNode {
                    id: "gout".into(),
                    kind: DagNodeKind::GroupOutput {
                        name: "image".into(),
                        socket_type: SocketType::Image,
                    },
                },
            ],
            links: vec![link("gin", "value", "gout", "value")],
        }),
    };
    let zero_iterations = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "rep".into(),
                kind: DagNodeKind::RepeatZone {
                    iterations: 0,
                    carried: vec!["image".to_string()],
                    body: Box::new(identity_body.clone()),
                },
            },
        ],
        links: vec![link("src", "image", "rep", "image")],
    };
    assert!(zero_iterations
        .validate()
        .unwrap_err()
        .contains("iterations must be >= 1"));

    let bad_carried = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "rep".into(),
                kind: DagNodeKind::RepeatZone {
                    iterations: 2,
                    carried: vec!["nope".to_string()],
                    body: Box::new(identity_body.clone()),
                },
            },
        ],
        links: vec![link("src", "image", "rep", "image")],
    };
    assert!(bad_carried.validate().unwrap_err().contains("carried socket"));

    let mut mismatched_template = identity_body.clone();
    mismatched_template.outputs = vec![decl("other", SocketType::Image)];
    let mismatched = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "grp".into(),
                kind: DagNodeKind::GroupInstance {
                    template: Box::new(mismatched_template),
                },
            },
        ],
        links: vec![link("src", "image", "grp", "image")],
    };
    assert!(mismatched
        .validate()
        .unwrap_err()
        .contains("interface mismatch"));

    let stray_boundary = CompositorDag {
        nodes: vec![DagNode {
            id: "gin".into(),
            kind: DagNodeKind::GroupInput {
                name: "image".into(),
                socket_type: SocketType::Image,
            },
        }],
        links: vec![],
    };
    assert!(stray_boundary
        .validate()
        .unwrap_err()
        .contains("outside a template"));

    let missing_field = CompositorDag {
        nodes: vec![
            DagNode {
                id: "factor".into(),
                kind: DagNodeKind::ValueInput { value: 0.25 },
            },
            DagNode {
                id: "bundle".into(),
                kind: DagNodeKind::BundleCreate {
                    fields: vec![decl("factor", SocketType::Float)],
                },
            },
            DagNode {
                id: "unbundle".into(),
                kind: DagNodeKind::Unbundle {
                    fields: vec![decl("missing", SocketType::Float)],
                },
            },
        ],
        links: vec![
            link("factor", "value", "bundle", "factor"),
            link("bundle", "bundle", "unbundle", "bundle"),
        ],
    };
    let err = missing_field.evaluate(&inputs).unwrap_err();
    assert!(err.contains("bundle has no field 'missing'"), "missing field err: {err}");

    let mut dim_inputs = BTreeMap::new();
    dim_inputs.insert(AovChannel::Combined, gray(2, 1, &[1.0, 1.0]));
    dim_inputs.insert(AovChannel::Specular, gray(1, 1, &[0.0]));
    let bad_split = CompositorDag {
        nodes: vec![
            aov_node("a", AovChannel::Combined),
            aov_node("b", AovChannel::Specular),
            DagNode {
                id: "split".into(),
                kind: DagNodeKind::Split {
                    axis: SplitAxis::Vertical,
                    factor: 0.5,
                },
            },
        ],
        links: vec![
            link("a", "image", "split", "image_a"),
            link("b", "image", "split", "image_b"),
        ],
    };
    assert!(bad_split
        .evaluate(&dim_inputs)
        .unwrap_err()
        .contains("split input dimensions differ"));
}

#[test]
fn dag_excessive_group_nesting_is_checked() {
    fn wrap(inner: DagTemplate) -> DagTemplate {
        DagTemplate {
            inputs: vec![decl("image", SocketType::Image)],
            outputs: vec![decl("image", SocketType::Image)],
            dag: Box::new(CompositorDag {
                nodes: vec![
                    DagNode {
                        id: "gin".into(),
                        kind: DagNodeKind::GroupInput {
                            name: "image".into(),
                            socket_type: SocketType::Image,
                        },
                    },
                    DagNode {
                        id: "inner".into(),
                        kind: DagNodeKind::GroupInstance {
                            template: Box::new(inner),
                        },
                    },
                    DagNode {
                        id: "gout".into(),
                        kind: DagNodeKind::GroupOutput {
                            name: "image".into(),
                            socket_type: SocketType::Image,
                        },
                    },
                ],
                links: vec![
                    link("gin", "value", "inner", "image"),
                    link("inner", "image", "gout", "value"),
                ],
            }),
        }
    }
    let mut template = DagTemplate {
        inputs: vec![decl("image", SocketType::Image)],
        outputs: vec![decl("image", SocketType::Image)],
        dag: Box::new(CompositorDag {
            nodes: vec![
                DagNode {
                    id: "gin".into(),
                    kind: DagNodeKind::GroupInput {
                        name: "image".into(),
                        socket_type: SocketType::Image,
                    },
                },
                DagNode {
                    id: "gout".into(),
                    kind: DagNodeKind::GroupOutput {
                        name: "image".into(),
                        socket_type: SocketType::Image,
                    },
                },
            ],
            links: vec![link("gin", "value", "gout", "value")],
        }),
    };
    for _ in 0..(MAX_NESTING_DEPTH + 2) {
        template = wrap(template);
    }
    let dag = CompositorDag {
        nodes: vec![
            DagNode {
                id: "src".into(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::Combined,
                },
            },
            DagNode {
                id: "grp".into(),
                kind: DagNodeKind::GroupInstance {
                    template: Box::new(template),
                },
            },
        ],
        links: vec![link("src", "image", "grp", "image")],
    };
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(1, 1, &[0.5]));
    let err = dag.evaluate(&inputs).unwrap_err();
    assert!(err.contains("nesting exceeds depth limit"), "depth err: {err}");
}

#[test]
fn dag_gpu_backend_matches_cpu_within_half_percent() {
    let mut inputs = BTreeMap::new();
    inputs.insert(
        AovChannel::Combined,
        gray(4, 2, &[0.0, 0.25, 0.5, 1.0, 0.75, 0.5, 0.25, 0.0]),
    );
    inputs.insert(
        AovChannel::Specular,
        gray(4, 2, &[1.0, 0.0, 0.5, 0.25, 0.0, 1.0, 0.75, 0.5]),
    );
    let dag = CompositorDag {
        nodes: vec![
            aov_node("combined", AovChannel::Combined),
            aov_node("specular", AovChannel::Specular),
            DagNode {
                id: "blur".into(),
                kind: DagNodeKind::Blur {
                        radius: 1,
                        blur_type: BlurType::Box,
                        sigma: 1.0,
                    },
            },
            DagNode {
                id: "grade".into(),
                kind: DagNodeKind::ColorBalance {
                    lift: [0.05, 0.0, -0.02],
                    gamma: [1.1, 1.0, 0.9],
                    gain: [1.05, 1.0, 0.95],
                    mode: ColorBalanceMode::LegacyLgg,
                    offset: [0.0; 3],
                    power: [1.0; 3],
                    slope: [1.0; 3],
                    factor: 1.0,
                    input_temperature: 6500.0,
                    input_tint: 10.0,
                    output_temperature: 6500.0,
                    output_tint: 10.0,
                },
            },
            DagNode {
                id: "mix".into(),
                kind: DagNodeKind::Mix { factor: 0.4 },
            },
        ],
        links: vec![
            link("combined", "image", "blur", "image"),
            link("specular", "image", "grade", "image"),
            link("blur", "image", "mix", "image_a"),
            link("grade", "image", "mix", "image_b"),
        ],
    };
    let cpu = dag
        .evaluate_output("mix", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    let gpu = match dag.evaluate_with_backend(&inputs, DagEvalBackend::Gpu) {
        Ok(all) => all
            .get("mix.image")
            .and_then(|v| v.as_image())
            .expect("gpu mix output")
            .clone(),
        Err(e) if e.contains("no compatible wgpu adapter") => {
            eprintln!("SKIP GPU-vs-CPU oracle: {e}");
            return;
        }
        Err(e) => panic!("GPU DAG evaluation failed: {e}"),
    };
    assert_eq!((gpu.width, gpu.height), (cpu.width, cpu.height));
    for (i, (g, c)) in gpu.data.iter().zip(cpu.data.iter()).enumerate() {
        let tol = 0.005 * c.abs().max(1.0);
        assert!(
            (g - c).abs() <= tol,
            "idx {i}: gpu {g} vs cpu {c} (tol {tol})"
        );
    }
}

#[test]
fn dag_apply_to_rgba8_via_unique_viewer() {
    let dag = CompositorDag {
        nodes: vec![
            aov_node("src", AovChannel::Combined),
            DagNode {
                id: "grade".into(),
                kind: DagNodeKind::ColorBalance {
                    lift: [0.0; 3],
                    gamma: [1.0; 3],
                    gain: [2.0, 1.0, 1.0],
                    mode: ColorBalanceMode::LegacyLgg,
                    offset: [0.0; 3],
                    power: [1.0; 3],
                    slope: [1.0; 3],
                    factor: 1.0,
                    input_temperature: 6500.0,
                    input_tint: 10.0,
                    output_temperature: 6500.0,
                    output_tint: 10.0,
                },
            },
            DagNode {
                id: "viewer".into(),
                kind: DagNodeKind::Viewer,
            },
        ],
        links: vec![
            link("src", "image", "grade", "image"),
            link("grade", "image", "viewer", "image"),
        ],
    };
    let mut rgba = vec![128u8, 64, 32, 255, 255, 255, 255, 255];
    dag.apply_to_rgba8(2, 1, &mut rgba, DagEvalBackend::Cpu)
        .expect("dag rgba8 apply ok");
    assert_eq!(rgba, vec![255, 64, 32, 255, 255, 255, 255, 255]);

    let mut short = vec![0u8; 4];
    let err = dag
        .apply_to_rgba8(2, 1, &mut short, DagEvalBackend::Cpu)
        .unwrap_err();
    assert!(err.contains("buffer len"), "len err: {err}");

    let no_viewer = CompositorDag {
        nodes: vec![aov_node("src", AovChannel::Combined)],
        links: vec![],
    };
    let mut buf = vec![0u8; 8];
    let err = no_viewer
        .apply_to_rgba8(2, 1, &mut buf, DagEvalBackend::Cpu)
        .unwrap_err();
    assert!(err.contains("exactly one Viewer"), "viewer err: {err}");
}

#[test]
fn dag_context_passes_blank_time_switch_and_relative() {
    let mut passes = BTreeMap::new();
    passes.insert("Depth".to_string(), gray(1, 1, &[0.25]));
    passes.insert("Combined".to_string(), gray(1, 1, &[0.75]));
    let ctx = DagEvalContext {
        frame: 42,
        time_s: 1.75,
        passes,
        strip: None,
    };
    let dag = CompositorDag {
        nodes: vec![
            DagNode {
                id: "rl".into(),
                kind: DagNodeKind::RenderLayers {
                    passes: vec!["Depth".into(), "Combined".into()],
                },
            },
            DagNode {
                id: "blank".into(),
                kind: DagNodeKind::BlankImage {
                    width: 2,
                    height: 1,
                    color: [0.1, 0.2, 0.3, 1.0],
                },
            },
            DagNode {
                id: "time".into(),
                kind: DagNodeKind::SceneTime,
            },
            DagNode {
                id: "one".into(),
                kind: DagNodeKind::ValueInput { value: 1.0 },
            },
            DagNode {
                id: "sw".into(),
                kind: DagNodeKind::Switch {
                    switch_default: false,
                },
            },
            DagNode {
                id: "zero".into(),
                kind: DagNodeKind::ValueInput { value: 0.0 },
            },
            DagNode {
                id: "swv".into(),
                kind: DagNodeKind::SwitchView,
            },
            DagNode {
                id: "vec".into(),
                kind: DagNodeKind::VectorInput {
                    vector: [0.5, 0.25, 7.0],
                },
            },
            DagNode {
                id: "rel".into(),
                kind: DagNodeKind::RelativeToPixel {
                    width: 200,
                    height: 100,
                },
            },
        ],
        links: vec![
            link("blank", "image", "sw", "image_a"),
            link("rl", "Combined", "sw", "image_b"),
            link("one", "value", "sw", "switch"),
            link("blank", "image", "swv", "left"),
            link("rl", "Depth", "swv", "right"),
            link("zero", "value", "swv", "view"),
            link("vec", "vector", "rel", "vector"),
        ],
    };
    let all = dag.evaluate_ctx(&ctx, DagEvalBackend::Cpu).unwrap();
    let get = |key: &str| all.get(key).cloned().expect(key);
    assert_eq!(
        get("rl.Depth").as_image().unwrap().data,
        gray(1, 1, &[0.25]).data
    );
    let blank = get("blank.image").as_image().unwrap().clone();
    assert_eq!(blank.width, 2);
    assert_eq!(&blank.data[0..4], &[0.1, 0.2, 0.3, 1.0]);
    assert_eq!(&blank.data[4..8], &[0.1, 0.2, 0.3, 1.0]);
    assert_eq!(get("time.frame"), DagValue::Float(42.0));
    assert_eq!(get("time.seconds"), DagValue::Float(1.75));
    assert_eq!(
        get("sw.image").as_image().unwrap().data,
        gray(1, 1, &[0.75]).data
    );
    assert_eq!(get("swv.image").as_image().unwrap().data, blank.data);
    assert_eq!(get("rel.vector"), DagValue::Vector([100.0, 25.0, 7.0]));
}

#[test]
fn dag_depth_combine_and_missing_pass_error() {
    let mut inputs = BTreeMap::new();
    inputs.insert(AovChannel::Combined, gray(2, 1, &[1.0, 1.0]));
    inputs.insert(AovChannel::Specular, gray(2, 1, &[0.0, 0.0]));
    inputs.insert(AovChannel::Depth, gray(2, 1, &[0.1, 0.9]));
    inputs.insert(AovChannel::Normal, gray(2, 1, &[0.9, 0.1]));
    let dag = CompositorDag {
        nodes: vec![
            aov_node("a", AovChannel::Combined),
            aov_node("b", AovChannel::Specular),
            aov_node("da", AovChannel::Depth),
            aov_node("db", AovChannel::Normal),
            DagNode {
                id: "dc".into(),
                kind: DagNodeKind::DepthCombine { blur_radius: 0 },
            },
        ],
        links: vec![
            link("a", "image", "dc", "image_a"),
            link("da", "image", "dc", "depth_a"),
            link("b", "image", "dc", "image_b"),
            link("db", "image", "dc", "depth_b"),
        ],
    };
    let out = dag
        .evaluate_output("dc", "image", &inputs)
        .unwrap()
        .as_image()
        .unwrap()
        .clone();
    assert_eq!(out.data[0], 1.0);
    assert_eq!(out.data[4], 0.0);

    let missing = CompositorDag {
        nodes: vec![DagNode {
            id: "rl".into(),
            kind: DagNodeKind::RenderLayers {
                passes: vec!["Nope".into()],
            },
        }],
        links: vec![],
    };
    let ctx = DagEvalContext::default();
    let err = missing.evaluate_ctx(&ctx, DagEvalBackend::Cpu).unwrap_err();
    assert!(err.contains("not present in evaluation context"), "missing err: {err}");
}

