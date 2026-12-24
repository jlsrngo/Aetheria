use super::*;

pub(super) fn eval_node_tail(
    node: &DagNode,
    ctx: &DagEvalContext,
    values: &BTreeMap<String, DagValue>,
    incoming: &HashMap<(String, String), &DagLink>,
    backend: DagEvalBackend,
) -> Result<Option<Vec<(String, DagValue)>>, String> {
    let resolve = |values: &BTreeMap<String, DagValue>, node_id: &str, socket: &str| -> Result<DagValue, String> {
        let link = incoming
            .get(&(node_id.to_string(), socket.to_string()))
            .ok_or_else(|| format!("[CHECK] Compositor DAG node '{node_id}' input '{socket}' is not linked"))?;
        let key = format!("{}.{}", link.from_node, link.from_socket);
        values.get(&key).cloned().ok_or_else(|| format!("[CHECK] Compositor DAG link '{key}' has no evaluated value"))
    };
    let resolve_image = |values: &BTreeMap<String, DagValue>, node_id: &str, socket: &str| -> Result<FloatImage, String> {
        match resolve(values, node_id, socket)? {
            DagValue::Image(img) => Ok(img),
            other => Err(format!("[CHECK] Compositor DAG node '{node_id}' input '{socket}' expected image, got {}", other.socket_type().name())),
        }
    };
    let resolve_factor = |values: &BTreeMap<String, DagValue>, node_id: &str, default: f32| -> Result<f32, String> {
        if incoming.contains_key(&(node_id.to_string(), "factor".to_string())) {
            match resolve(values, node_id, "factor")? {
                DagValue::Float(v) => Ok(v),
                other => Err(format!("[CHECK] Compositor DAG node '{node_id}' input 'factor' expected float, got {}", other.socket_type().name())),
            }
        } else {
            Ok(default)
        }
    };
    let out = match &node.kind {
                DagNodeKind::Levels { channel } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' levels not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let (mean, std_dev, min, max) = levels_stats(&img, *channel);
                    vec![
                        ("mean".to_string(), DagValue::Float(mean)),
                        (
                            "standard_deviation".to_string(),
                            DagValue::Float(std_dev),
                        ),
                        ("minimum".to_string(), DagValue::Float(min)),
                        ("maximum".to_string(), DagValue::Float(max)),
                    ]
                }
                DagNodeKind::Normalize => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' normalize not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = normalize_image(&img);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ToneMap {
                    tone_type,
                    key,
                    balance,
                    gamma,
                    intensity,
                    contrast,
                    light_adaptation,
                    chromatic_adaptation,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' tone map not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = match tone_type {
                        ToneMapType::RhSimple => tone_map_simple(&img, *key, *balance, *gamma)?,
                        ToneMapType::Photoreceptor => tone_map_photoreceptor(
                            &img,
                            *intensity,
                            *contrast,
                            *light_adaptation,
                            *chromatic_adaptation,
                        )?,
                    };
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::HueCorrect {
                    hue_curve,
                    saturation_curve,
                    value_curve,
                    factor,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' hue correct not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let out = hue_correct_image(
                        &img,
                        hue_curve,
                        saturation_curve,
                        value_curve,
                        f,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Hsv {
                    hue,
                    saturation,
                    value,
                    factor,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' hsv not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let out = hsv_adjust_image(&img, *hue, *saturation, *value, f)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::RgbCurves {
                    master,
                    red,
                    green,
                    blue,
                    black_level,
                    white_level,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' rgb curves not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = rgb_curves_image(
                        &img,
                        master,
                        red,
                        green,
                        blue,
                        *black_level,
                        *white_level,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::AlphaConvert { premultiply } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' alpha convert not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = alpha_convert_image(&img, *premultiply);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::AlphaOver { mode, factor } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' alpha over not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let bg = resolve_image(&values, &node.id, "background")?;
                    let fg = resolve_image(&values, &node.id, "foreground")?;
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let out = alpha_over_image(&bg, &fg, *mode, f)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::SetAlpha => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' set alpha not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let alpha = resolve_image(&values, &node.id, "alpha")?;
                    let out = set_alpha_image(&img, &alpha)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Invert => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' invert not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = invert_image(&img);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::RgbToBw => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' rgb-to-bw not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = rgb_to_bw_image(&img);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::CombineColor { mode, values: defaults } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' combine color not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let mut vals = *defaults;
                    for (i, name) in mode.socket_names().iter().enumerate() {
                        if incoming.contains_key(&(node.id.clone(), (*name).to_string())) {
                            match resolve(&values, &node.id, name)? {
                                DagValue::Float(v) => vals[i] = v,
                                other => {
                                    return Err(format!(
                                        "[CHECK] Compositor DAG node '{}' input '{name}' expected float, got {}",
                                        node.id,
                                        other.socket_type().name()
                                    ))
                                }
                            }
                        }
                    }
                    let color = combine_color_value(*mode, vals)?;
                    vec![("color".to_string(), DagValue::Color(color))]
                }
                DagNodeKind::SeparateColor { mode } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' separate color not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let color = match resolve(&values, &node.id, "color")? {
                        DagValue::Color(c) => c,
                        other => {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' input 'color' expected color, got {}",
                                node.id,
                                other.socket_type().name()
                            ))
                        }
                    };
                    let comps = separate_color_value(*mode, color)?;
                    vec![
                        ("r".to_string(), DagValue::Float(comps[0])),
                        ("g".to_string(), DagValue::Float(comps[1])),
                        ("b".to_string(), DagValue::Float(comps[2])),
                        ("a".to_string(), DagValue::Float(comps[3])),
                    ]
                    .into_iter()
                    .zip(mode.socket_names().iter())
                    .map(|((_, v), name)| (name.to_string(), v))
                    .collect()
                }
                DagNodeKind::ConvertColorSpace {
                    from,
                    to,
                    config_yaml,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' convert color space not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let config = if config_yaml.trim().is_empty() {
                        render_cpu::cpu::post::ocio::OcioConfig::default_config()
                    } else {
                        render_cpu::cpu::post::ocio::parse_ocio_config(config_yaml)
                            .map_err(|e| format!("[CHECK] Compositor DAG node '{}' OCIO config parse failed: {e}", node.id))?
                    };
                    let mut out = img.data.clone();
                    for px in out.chunks_exact_mut(4) {
                        let converted = config
                            .convert([px[0] as f64, px[1] as f64, px[2] as f64], from, to)
                            .map_err(|e| format!("[CHECK] Compositor DAG node '{}' OCIO convert failed: {e}", node.id))?;
                        px[0] = converted[0] as f32;
                        px[1] = converted[1] as f32;
                        px[2] = converted[2] as f32;
                    }
                    vec![(
                        "image".to_string(),
                        DagValue::Image(FloatImage {
                            width: img.width,
                            height: img.height,
                            data: out,
                        }),
                    )]
                }
                DagNodeKind::ConvertToDisplay { view, display } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' convert to display not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let settings = render_cpu::cpu::post::ocio::OcioSettings {
                        display: display.clone(),
                        view: render_cpu::cpu::post::ocio::ViewTransform::from_name(view)
                            .map_err(|e| format!("[CHECK] Compositor DAG node '{}' display view failed: {e}", node.id))?,
                        ..Default::default()
                    };
                    let mut out = img.data.clone();
                    for px in out.chunks_exact_mut(4) {
                        let converted = render_cpu::cpu::post::ocio::apply_display_transform(
                            [px[0] as f64, px[1] as f64, px[2] as f64],
                            &settings,
                        )
                        .map_err(|e| format!("[CHECK] Compositor DAG node '{}' display transform failed: {e}", node.id))?;
                        px[0] = converted[0] as f32;
                        px[1] = converted[1] as f32;
                        px[2] = converted[2] as f32;
                    }
                    vec![(
                        "image".to_string(),
                        DagValue::Image(FloatImage {
                            width: img.width,
                            height: img.height,
                            data: out,
                        }),
                    )]
                }
                DagNodeKind::Normal => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' normal not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let mut xyz = [0.0f32; 3];
                    for (i, name) in ["x", "y", "z"].iter().enumerate() {
                        match resolve(&values, &node.id, name)? {
                            DagValue::Float(v) => xyz[i] = v,
                            other => {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input '{name}' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                ))
                            }
                        }
                    }
                    ensure_finite(&node.id, "normal", &xyz)?;
                    vec![(
                        "color".to_string(),
                        DagValue::Color([xyz[0], xyz[1], xyz[2], 1.0]),
                    )]
                }
                DagNodeKind::BoxMask {
                    width,
                    height,
                    x,
                    y,
                    rotation_deg,
                    image_width,
                    image_height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' box mask not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let out = geometric_mask(
                        &node.id,
                        false,
                        *width,
                        *height,
                        *x,
                        *y,
                        *rotation_deg,
                        *image_width,
                        *image_height,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::EllipseMask {
                    width,
                    height,
                    x,
                    y,
                    rotation_deg,
                    image_width,
                    image_height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' ellipse mask not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let out = geometric_mask(
                        &node.id,
                        true,
                        *width,
                        *height,
                        *x,
                        *y,
                        *rotation_deg,
                        *image_width,
                        *image_height,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::DoubleEdgeMask => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' double edge mask not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let inner = resolve_image(&values, &node.id, "inner_mask")?;
                    let outer = resolve_image(&values, &node.id, "outer_mask")?;
                    if inner.width != outer.width || inner.height != outer.height {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' double edge mask dimensions differ ({}x{} vs {}x{})",
                            node.id, inner.width, inner.height, outer.width, outer.height
                        ));
                    }
                    let mut data = vec![0.0f32; inner.data.len()];
                    for i in (0..data.len()).step_by(4) {
                        let v = (outer.data[i] - inner.data[i]).clamp(0.0, 1.0);
                        data[i] = v;
                        data[i + 1] = v;
                        data[i + 2] = v;
                        data[i + 3] = 1.0;
                    }
                    vec![(
                        "image".to_string(),
                        DagValue::Image(FloatImage {
                            width: inner.width,
                            height: inner.height,
                            data,
                        }),
                    )]
                }
                DagNodeKind::MaskToSdf => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' mask to sdf not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let mask = resolve_image(&values, &node.id, "mask")?;
                    let out = super::super::algos::mask_to_sdf_image(&mask);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Keying {
                    key_color,
                    clip_black,
                    clip_white,
                    despill_strength,
                    dilate,
                    feather_radius,
                    preblur_radius,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' keying not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let garbage = if incoming.contains_key(&(node.id.clone(), "garbage".to_string())) {
                        Some(resolve_image(&values, &node.id, "garbage")?)
                    } else {
                        None
                    };
                    let core = if incoming.contains_key(&(node.id.clone(), "core".to_string())) {
                        Some(resolve_image(&values, &node.id, "core")?)
                    } else {
                        None
                    };
                    let out = keying_image(
                        &img,
                        *key_color,
                        *clip_black,
                        *clip_white,
                        *despill_strength,
                        *dilate,
                        *feather_radius,
                        *preblur_radius,
                        garbage.as_ref(),
                        core.as_ref(),
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::KeyingScreen { key_color } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' keying screen not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = keying_screen_image(&img, *key_color)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ChromaKey {
                    key_color,
                    threshold,
                    smoothness,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' chroma key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = chroma_key_image(&img, *key_color, *threshold, *smoothness)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ColorKey {
                    key_color,
                    threshold,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' color key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = color_key_image(&img, *key_color, *threshold)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ChannelKey {
                    channel,
                    low,
                    high,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' channel key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = channel_key_image(&img, *channel, *low, *high)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::DifferenceKey { low, high } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' difference key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let a = resolve_image(&values, &node.id, "image_a")?;
                    let b = resolve_image(&values, &node.id, "image_b")?;
                    let out = difference_key_image(&a, &b, *low, *high)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::DistanceKey {
                    key_color,
                    low,
                    high,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' distance key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = distance_key_image(&img, *key_color, *low, *high)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::LuminanceKey { low, high } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' luminance key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = luminance_key_image(&img, *low, *high)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ColorSpill {
                    key_color,
                    balance,
                    strength,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' color spill not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = color_spill_image(&img, *key_color, *balance, *strength)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Cryptomatte {
                    names,
                    ids,
                    tolerance,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' cryptomatte not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let mut all_ids: Vec<f32> = ids.clone();
                    for name in names {
                        all_ids.push(cryptomatte_name_to_float(name));
                    }
                    let out = cryptomatte_matte(&img, &all_ids, *tolerance)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::IdMask { index } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' id mask not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = id_mask_image(&img, *index);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Transform {
                    translate_x,
                    translate_y,
                    angle_deg,
                    scale_x,
                    scale_y,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' transform not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = transform_image(
                        &img,
                        *translate_x,
                        *translate_y,
                        *angle_deg,
                        *scale_x,
                        *scale_y,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Translate { x, y } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' translate not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = transform_image(&img, *x, *y, 0.0, 1.0, 1.0)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Rotate { angle_deg } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' rotate not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = transform_image(&img, 0.0, 0.0, *angle_deg, 1.0, 1.0)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Scale { scale_x, scale_y } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' scale not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = transform_image(&img, 0.0, 0.0, 0.0, *scale_x, *scale_y)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Flip { axis } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' flip not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = flip_image(&img, *axis);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Crop {
                    x,
                    y,
                    width,
                    height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' crop not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' crop dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = crop_image(&img, *x, *y, *width, *height);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::CornerPin {
                    top_left,
                    top_right,
                    bottom_right,
                    bottom_left,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' corner pin not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let src = [
                        [0.0, 0.0],
                        [img.width as f32 - 1.0, 0.0],
                        [img.width as f32 - 1.0, img.height as f32 - 1.0],
                        [0.0, img.height as f32 - 1.0],
                    ];
                    let dst = [*top_left, *top_right, *bottom_right, *bottom_left];
                    let out = homography_warp(&img, src, dst)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Displace { scale_x, scale_y } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' displace not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let disp = resolve_image(&values, &node.id, "displacement")?;
                    let out = displace_image(&img, &disp, *scale_x, *scale_y)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::LensDistortion {
                    distortion,
                    dispersion,
                    fit,
                    jitter,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' lens distortion not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let center_offset = if *jitter != 0.0 {
                        if !jitter.is_finite() {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' lens jitter must be finite",
                                node.id
                            ));
                        }
                        let h = (ctx.frame as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                        let fx = ((h >> 40) & 0xffffff) as f32 / 0xffffff as f32;
                        let fy = ((h >> 16) & 0xffffff) as f32 / 0xffffff as f32;
                        [(fx - 0.5) * 2.0 * *jitter, (fy - 0.5) * 2.0 * *jitter]
                    } else {
                        [0.0, 0.0]
                    };
                    let out =
                        lens_distortion_image(&img, *distortion, *dispersion, *fit, center_offset)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::MapUv => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' map uv not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let uv = resolve_image(&values, &node.id, "uv")?;
                    let out = map_uv_image(&img, &uv);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::MovieDistortion {
                    distortion,
                    dispersion,
                    fit,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' movie distortion not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = lens_distortion_image(&img, *distortion, *dispersion, *fit, [0.0, 0.0])?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::PlaneTrackDeform {
                    track_corners,
                    width,
                    height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' plane track deform not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let dst = [
                        [0.0, 0.0],
                        [*width as f32 - 1.0, 0.0],
                        [*width as f32 - 1.0, *height as f32 - 1.0],
                        [0.0, *height as f32 - 1.0],
                    ];
                    let out = homography_warp_to(&img, *track_corners, dst, *width, *height)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Stabilize2D {
                    translation_x,
                    translation_y,
                    rotation_deg,
                    scale,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' stabilize 2d not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = transform_image(
                        &img,
                        *translation_x,
                        *translation_y,
                        *rotation_deg,
                        *scale,
                        *scale,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::TrackPosition { points } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' track position not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    if points.is_empty() {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' track position needs at least one keyframe",
                            node.id
                        ));
                    }
                    for p in points {
                        ensure_finite(&node.id, "track point", p)?;
                    }
                    let mut sorted: Vec<[f32; 3]> = points.clone();
                    sorted.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
                    let frame = ctx.frame as f32;
                    let pos = if frame <= sorted[0][0] {
                        [sorted[0][1], sorted[0][2], 0.0]
                    } else if frame >= sorted.last().unwrap()[0] {
                        let last = sorted.last().unwrap();
                        [last[1], last[2], 0.0]
                    } else {
                        let mut p = [0.0f32; 3];
                        for w in sorted.windows(2) {
                            if frame >= w[0][0] && frame <= w[1][0] {
                                let span = w[1][0] - w[0][0];
                                let f = if span > 0.0 { (frame - w[0][0]) / span } else { 0.0 };
                                p = [
                                    w[0][1] + (w[1][1] - w[0][1]) * f,
                                    w[0][2] + (w[1][2] - w[0][2]) * f,
                                    0.0,
                                ];
                                break;
                            }
                        }
                        p
                    };
                    vec![("position".to_string(), DagValue::Vector(pos))]
                }
                DagNodeKind::BlendMix { mode, factor } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' blend mix not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let a = resolve_image(&values, &node.id, "image_a")?;
                    let b = resolve_image(&values, &node.id, "image_b")?;
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let out = blend_mix_image(&a, &b, *mode, f)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Math {
                    op,
                    value_a,
                    value_b,
                    value_c,
                    clamp,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' math not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let resolve_f = |socket: &str, default: f32| -> Result<f32, String> {
                        if incoming.contains_key(&(node.id.clone(), socket.to_string())) {
                            match resolve(&values, &node.id, socket)? {
                                DagValue::Float(v) => Ok(v),
                                other => Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input '{socket}' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                )),
                            }
                        } else {
                            Ok(default)
                        }
                    };
                    let a = resolve_f("value_a", *value_a)?;
                    let b = resolve_f("value_b", *value_b)?;
                    let c = resolve_f("value_c", *value_c)?;
                    let v = eval_math(*op, a, b, c, *clamp);
                    vec![("value".to_string(), DagValue::Float(v))]
                }
                DagNodeKind::VectorMath {
                    op,
                    vector_a,
                    vector_b,
                    scale,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' vector math not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let resolve_v = |socket: &str, default: [f32; 3]| -> Result<[f32; 3], String> {
                        if incoming.contains_key(&(node.id.clone(), socket.to_string())) {
                            match resolve(&values, &node.id, socket)? {
                                DagValue::Vector(v) => Ok(v),
                                other => Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input '{socket}' expected vector, got {}",
                                    node.id,
                                    other.socket_type().name()
                                )),
                            }
                        } else {
                            Ok(default)
                        }
                    };
                    let va = resolve_v("vector_a", *vector_a)?;
                    let vb = resolve_v("vector_b", *vector_b)?;
                    let s = if incoming.contains_key(&(node.id.clone(), "scale".to_string())) {
                        match resolve(&values, &node.id, "scale")? {
                            DagValue::Float(v) => v,
                            other => {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input 'scale' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                ))
                            }
                        }
                    } else {
                        *scale
                    };
                    match eval_vector_math(*op, va, vb, s) {
                        VectorMathResult::Vector(v) => {
                            ensure_finite(&node.id, "vector math", &v)?;
                            vec![("vector".to_string(), DagValue::Vector(v))]
                        }
                        VectorMathResult::Float(v) => {
                            vec![("value".to_string(), DagValue::Float(v))]
                        }
                    }
                }
                DagNodeKind::MapRange {
                    value,
                    from_min,
                    from_max,
                    to_min,
                    to_max,
                    interpolation,
                    clamp,
                    stepped_step,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' map range not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let v = if incoming.contains_key(&(node.id.clone(), "value".to_string())) {
                        match resolve(&values, &node.id, "value")? {
                            DagValue::Float(v) => v,
                            other => {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input 'value' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                ))
                            }
                        }
                    } else {
                        *value
                    };
                    let result = map_range(
                        v,
                        *from_min,
                        *from_max,
                        *to_min,
                        *to_max,
                        *interpolation,
                        *clamp,
                        *stepped_step,
                    )?;
                    vec![("result".to_string(), DagValue::Float(result))]
                }
                DagNodeKind::Clamp {
                    clamp_type,
                    value,
                    min,
                    max,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' clamp not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let resolve_f = |socket: &str, default: f32| -> Result<f32, String> {
                        if incoming.contains_key(&(node.id.clone(), socket.to_string())) {
                            match resolve(&values, &node.id, socket)? {
                                DagValue::Float(v) => Ok(v),
                                other => Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input '{socket}' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                )),
                            }
                        } else {
                            Ok(default)
                        }
                    };
                    let v = resolve_f("value", *value)?;
                    let lo = resolve_f("min", *min)?;
                    let hi = resolve_f("max", *max)?;
                    let result = clamp_value(v, lo, hi, *clamp_type)?;
                    vec![("result".to_string(), DagValue::Float(result))]
                }
                DagNodeKind::ColorRamp {
                    stops,
                    interpolation,
                    factor,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' color ramp not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let color = eval_color_ramp(stops, *interpolation, f)?;
                    vec![("color".to_string(), DagValue::Color(color))]
                }
                DagNodeKind::FloatCurve { points, value } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' float curve not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let v = if incoming.contains_key(&(node.id.clone(), "value".to_string())) {
                        match resolve(&values, &node.id, "value")? {
                            DagValue::Float(v) => v,
                            other => {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input 'value' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                ))
                            }
                        }
                    } else {
                        *value
                    };
                    let result = super::super::algos::eval_curve(points, v)?;
                    vec![("result".to_string(), DagValue::Float(result))]
                }
                DagNodeKind::NoiseTexture {
                    width,
                    height,
                    scale,
                    detail,
                    roughness,
                    distortion,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' noise texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = noise_texture_image(
                        *width, *height, *scale, *detail, *roughness, *distortion, *seed,
                    );
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::VoronoiTexture {
                    width,
                    height,
                    scale,
                    feature,
                    smoothness,
                    randomness,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' voronoi texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = voronoi_texture_image(
                        *width, *height, *scale, *feature, *smoothness, *randomness, *seed,
                    );
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::WaveTexture {
                    width,
                    height,
                    wave_type,
                    bands_direction,
                    profile,
                    scale,
                    distortion,
                    detail,
                    detail_scale,
                    phase_offset,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' wave texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = wave_texture_image(
                        *width,
                        *height,
                        *wave_type,
                        *bands_direction,
                        *profile,
                        *scale,
                        *distortion,
                        *detail,
                        *detail_scale,
                        *phase_offset,
                        *seed,
                    );
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::GaborTexture {
                    width,
                    height,
                    scale,
                    angle_deg,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' gabor texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = gabor_texture_image(*width, *height, *scale, *angle_deg, *seed);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::BrickTexture {
                    width,
                    height,
                    color1,
                    color2,
                    mortar_color,
                    offset,
                    offset_frequency,
                    squash,
                    squash_frequency,
                    brick_width,
                    row_height,
                    mortar_size,
                    bias,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' brick texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = brick_texture_image(
                        *width,
                        *height,
                        *color1,
                        *color2,
                        *mortar_color,
                        *offset,
                        *offset_frequency,
                        *squash,
                        *squash_frequency,
                        *brick_width,
                        *row_height,
                        *mortar_size,
                        *bias,
                        *seed,
                    );
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::CheckerTexture {
                    width,
                    height,
                    color1,
                    color2,
                    cell_size,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' checker texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = checker_texture_image(*width, *height, *color1, *color2, *cell_size);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::GradientTexture {
                    gradient_type,
                    width,
                    height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' gradient texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = gradient_texture_image(*width, *height, *gradient_type);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::MagicTexture {
                    width,
                    height,
                    scale,
                    distortion,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' magic texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = magic_texture_image(*width, *height, *scale, *distortion, *seed);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::WhiteNoise { width, height, seed } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' white noise not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = white_noise_image(*width, *height, *seed);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Mask {
                    datablock,
                    width,
                    height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' mask not implemented on GPU backend (K-CMP8 CPU)",
                            node.id
                        ));
                    }
                    let out = rasterize_mask(datablock, ctx.frame as f64, *width, *height)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::FileOutput { slots, exr_path } => {
                    let mut resolved: BTreeMap<String, FloatImage> = BTreeMap::new();
                    for slot in slots {
                        resolved.insert(
                            slot.name.clone(),
                            resolve_image(&values, &node.id, &slot.name)?,
                        );
                    }
                    write_file_outputs(&node.id, slots, exr_path.as_deref(), &resolved)?;
                    Vec::new()
                }
        _ => return Ok(None),
    };
    Ok(Some(out))
}
