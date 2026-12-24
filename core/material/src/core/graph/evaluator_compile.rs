use super::*;

impl CompiledGraph {
    pub fn compile(graph: &MaterialGraph, path: &str) -> Result<Self, String> {
        let expanded = graph.expand_groups()?;
        let graph = &expanded;
        let order = validate_graph(graph, path)?;
        let mut slot_map: BTreeMap<String, usize> = BTreeMap::new();
        for (idx, nid) in order.iter().enumerate() {
            slot_map.insert(nid.clone(), idx);
        }
        let lower_in = |inp: &NodeInput| -> CompiledInput {
            match inp {
                NodeInput::Scalar(v) => CompiledInput::Scalar(*v),
                NodeInput::Vec3(c) => CompiledInput::Vec3(*c),
                NodeInput::Node(id) => {
                    CompiledInput::Slot(*slot_map.get(id).expect("validated node"))
                }
            }
        };

        let mut ops = Vec::with_capacity(order.len());
        let mut principled_map: BTreeMap<String, PrincipledSocketBindings> = BTreeMap::new();
        for nid in &order {
            let op = &graph.nodes[nid];
            let cop = match op {
                NodeOp::Const { value } => CompiledOp::Const(*value),
                NodeOp::Param { name } => {
                    CompiledOp::Const(*graph.params.get(name).expect("validated param"))
                }
                NodeOp::Attr { attr, tag } => CompiledOp::Attr {
                    attr: *attr,
                    tag: tag.clone(),
                },
                NodeOp::Noise {
                    kind,
                    scale,
                    octaves,
                    seed,
                    space,
                    coord,
                } => CompiledOp::Noise {
                    kind: *kind,
                    scale: *scale,
                    octaves: *octaves,
                    seed: *seed,
                    space: *space,
                    coord: coord.as_ref().map(lower_in),
                },
                NodeOp::Warp {
                    coord,
                    offset,
                    strength,
                    space,
                } => CompiledOp::Warp {
                    coord: coord.as_ref().map(lower_in),
                    offset: lower_in(offset),
                    strength: *strength,
                    space: *space,
                },
                NodeOp::Gradient { input, stops, interp } => {
                    let mut s: Vec<(f32, [f32; 3])> =
                        stops.iter().map(|g| (g.pos, g.color.as_vec3())).collect();
                    s.sort_by(|a, b| a.0.total_cmp(&b.0));
                    CompiledOp::Gradient {
                        input: lower_in(input),
                        stops: s,
                        interp: *interp,
                    }
                }
                NodeOp::Stretch {
                    coord,
                    axis,
                    factor,
                    space,
                } => CompiledOp::Stretch {
                    coord: coord.as_ref().map(lower_in),
                    axis: *axis,
                    factor: *factor,
                    space: *space,
                },
                NodeOp::Stripes {
                    coord,
                    axis,
                    freq,
                    duty,
                    softness,
                    space,
                } => CompiledOp::Stripes {
                    coord: coord.as_ref().map(lower_in),
                    axis: *axis,
                    freq: *freq,
                    duty: *duty,
                    softness: *softness,
                    space: *space,
                },
                NodeOp::Weave {
                    coord,
                    freq_u,
                    freq_v,
                    ratio,
                    depth,
                    space,
                } => CompiledOp::Weave {
                    coord: coord.as_ref().map(lower_in),
                    freq_u: *freq_u,
                    freq_v: *freq_v,
                    ratio: *ratio,
                    depth: *depth,
                    space: *space,
                },
                NodeOp::Cells {
                    coord,
                    scale,
                    jitter,
                    seed,
                    mode,
                    smoothness,
                    space,
                } => CompiledOp::Cells {
                    coord: coord.as_ref().map(lower_in),
                    scale: *scale,
                    jitter: *jitter,
                    seed: *seed,
                    mode: *mode,
                    smoothness: *smoothness,
                    space: *space,
                },
                NodeOp::Sdf {
                    shape,
                    frame,
                    feather,
                    fill,
                    background,
                } => {
                    let resolved_frame = match frame {
                        SdfFrame::Uv { origin, scale } => SdfFrame::Uv {
                            origin: *origin,
                            scale: *scale,
                        },
                        SdfFrame::Anchored {
                            point,
                            up,
                            normal,
                            scale,
                            point_param,
                            up_param,
                            normal_param,
                            scale_param,
                        } => {
                            let rp = point_param
                                .as_ref()
                                .and_then(|n| graph.params.get(n))
                                .map(|v| v.as_vec3())
                                .unwrap_or(*point);
                            let ru = up_param
                                .as_ref()
                                .and_then(|n| graph.params.get(n))
                                .map(|v| v.as_vec3())
                                .unwrap_or(*up);
                            let rn = normal_param
                                .as_ref()
                                .and_then(|n| graph.params.get(n))
                                .map(|v| v.as_vec3())
                                .or(*normal);
                            let rs = scale_param
                                .as_ref()
                                .and_then(|n| graph.params.get(n))
                                .map(|v| {
                                    let c = v.as_vec3();
                                    [c[0].max(1e-4), c[1].max(1e-4)]
                                })
                                .unwrap_or(*scale);
                            SdfFrame::Anchored {
                                point: rp,
                                up: ru,
                                normal: rn,
                                scale: rs,
                                point_param: None,
                                up_param: None,
                                normal_param: None,
                                scale_param: None,
                            }
                        }
                    };
                    CompiledOp::Sdf {
                        shape: shape.clone(),
                        frame: resolved_frame,
                        feather: *feather,
                        fill: lower_in(fill),
                        background: background.as_ref().map(lower_in),
                    }
                }
                NodeOp::Repeat {
                    coord,
                    mode,
                    period,
                    count,
                    space,
                } => CompiledOp::Repeat {
                    coord: coord.as_ref().map(lower_in),
                    mode: *mode,
                    period: *period,
                    count: *count,
                    space: *space,
                },
                NodeOp::Add { a, b } => CompiledOp::Add {
                    a: lower_in(a),
                    b: lower_in(b),
                },
                NodeOp::Mul { a, b } => CompiledOp::Mul {
                    a: lower_in(a),
                    b: lower_in(b),
                },
                NodeOp::Mix { a, b, t } => CompiledOp::Mix {
                    a: lower_in(a),
                    b: lower_in(b),
                    t: lower_in(t),
                },
                NodeOp::Remap {
                    input,
                    in_min,
                    in_max,
                    out_min,
                    out_max,
                } => CompiledOp::Remap {
                    input: lower_in(input),
                    in_min: *in_min,
                    in_max: *in_max,
                    out_min: *out_min,
                    out_max: *out_max,
                },
                NodeOp::Clamp { input, min, max } => CompiledOp::Clamp {
                    input: lower_in(input),
                    min: *min,
                    max: *max,
                },
                NodeOp::Smoothstep {
                    input,
                    edge0,
                    edge1,
                } => CompiledOp::Smoothstep {
                    input: lower_in(input),
                    edge0: *edge0,
                    edge1: *edge1,
                },
                NodeOp::Pow { input, exp } => CompiledOp::Pow {
                    input: lower_in(input),
                    exp: *exp,
                },
                NodeOp::Invert { input } => CompiledOp::Invert {
                    input: lower_in(input),
                },
                NodeOp::Threshold {
                    input,
                    cutoff,
                    softness,
                } => CompiledOp::Threshold {
                    input: lower_in(input),
                    cutoff: *cutoff,
                    softness: *softness,
                },
                NodeOp::Over { bottom, top, alpha } => CompiledOp::Over {
                    bottom: lower_in(bottom),
                    top: lower_in(top),
                    alpha: lower_in(alpha),
                },
                NodeOp::Multiply { a, b, factor } => CompiledOp::Multiply {
                    a: lower_in(a),
                    b: lower_in(b),
                    factor: *factor,
                },
                NodeOp::Screen { a, b, factor } => CompiledOp::Screen {
                    a: lower_in(a),
                    b: lower_in(b),
                    factor: *factor,
                },
                NodeOp::Overlay { a, b, factor } => CompiledOp::Overlay {
                    a: lower_in(a),
                    b: lower_in(b),
                    factor: *factor,
                },
                NodeOp::HeightBlend {
                    a,
                    b,
                    height_a,
                    height_b,
                    contrast,
                } => CompiledOp::HeightBlend {
                    a: lower_in(a),
                    b: lower_in(b),
                    height_a: lower_in(height_a),
                    height_b: lower_in(height_b),
                    contrast: *contrast,
                },
                NodeOp::Blend { mode, a, b, factor } => CompiledOp::Blend {
                    mode: *mode,
                    a: lower_in(a),
                    b: lower_in(b),
                    factor: *factor,
                },
                NodeOp::Levels {
                    input,
                    in_low,
                    in_high,
                    gamma,
                    out_low,
                    out_high,
                } => CompiledOp::Levels {
                    input: lower_in(input),
                    in_low: *in_low,
                    in_high: *in_high,
                    gamma: *gamma,
                    out_low: *out_low,
                    out_high: *out_high,
                },
                NodeOp::WearMask {
                    kind,
                    level,
                    softness,
                    noise_amount,
                    noise_scale,
                    seed,
                    invert,
                } => CompiledOp::WearMask {
                    kind: *kind,
                    level: *level,
                    softness: *softness,
                    noise_amount: *noise_amount,
                    noise_scale: *noise_scale,
                    seed: *seed,
                    invert: *invert,
                },
                NodeOp::Math { op, a, b, c, clamp } => CompiledOp::Math {
                    op: *op,
                    a: lower_in(a),
                    b: b.as_ref().map(lower_in),
                    c: c.as_ref().map(lower_in),
                    clamp: *clamp,
                },
                NodeOp::VectorMath { op, a, b, c, scale } => CompiledOp::VectorMath {
                    op: *op,
                    a: lower_in(a),
                    b: b.as_ref().map(lower_in),
                    c: c.as_ref().map(lower_in),
                    scale: *scale,
                },
                NodeOp::VectorRotate { vector, rotation, angle, mode } => CompiledOp::VectorRotate {
                    vector: lower_in(vector),
                    rotation: rotation.as_ref().map(lower_in),
                    angle: angle.as_ref().map(lower_in),
                    mode: *mode,
                },
                NodeOp::SeparateXyz { input, component } => CompiledOp::SeparateXyz {
                    input: lower_in(input),
                    component: *component,
                },
                NodeOp::CombineXyz { x, y, z } => CompiledOp::CombineXyz {
                    x: lower_in(x),
                    y: lower_in(y),
                    z: lower_in(z),
                },
                NodeOp::SeparateColor { input, component, mode } => CompiledOp::SeparateColor {
                    input: lower_in(input),
                    component: *component,
                    mode: *mode,
                },
                NodeOp::CombineColor { a, b, c, mode } => CompiledOp::CombineColor {
                    a: lower_in(a),
                    b: lower_in(b),
                    c: lower_in(c),
                    mode: *mode,
                },
                NodeOp::HsvAdjust { input, hue, saturation, value, fac } => CompiledOp::HsvAdjust {
                    input: lower_in(input),
                    hue: lower_in(hue),
                    saturation: lower_in(saturation),
                    value: lower_in(value),
                    fac: fac.as_ref().map(lower_in),
                },
                NodeOp::BrightContrast { input, bright, contrast } => CompiledOp::BrightContrast {
                    input: lower_in(input),
                    bright: lower_in(bright),
                    contrast: lower_in(contrast),
                },
                NodeOp::Gamma { input, gamma } => CompiledOp::Gamma {
                    input: lower_in(input),
                    gamma: lower_in(gamma),
                },
                NodeOp::RgbToBw { input } => CompiledOp::RgbToBw { input: lower_in(input) },
                NodeOp::MapRange { input, from_min, from_max, to_min, to_max, interp, clamp } => {
                    CompiledOp::MapRange {
                        input: lower_in(input),
                        from_min: *from_min,
                        from_max: *from_max,
                        to_min: *to_min,
                        to_max: *to_max,
                        interp: *interp,
                        clamp: *clamp,
                    }
                }
                NodeOp::Blackbody { temperature } => CompiledOp::Blackbody {
                    temperature: lower_in(temperature),
                },
                NodeOp::Wavelength { wavelength } => CompiledOp::Wavelength {
                    wavelength: lower_in(wavelength),
                },
                NodeOp::Group { .. } => {
                    CompiledOp::Const(ParamValue::Scalar(0.0))
                }
                NodeOp::MixRotation { a, b, t } => CompiledOp::MixRotation {
                    a: lower_in(a),
                    b: lower_in(b),
                    t: lower_in(t),
                },
                NodeOp::Fresnel { normal, ior } => CompiledOp::Fresnel {
                    normal: normal.as_ref().map(lower_in),
                    ior: lower_in(ior),
                },
                NodeOp::LayerWeight { blend, normal, output } => CompiledOp::LayerWeight {
                    blend: lower_in(blend),
                    normal: normal.as_ref().map(lower_in),
                    output: *output,
                },
                NodeOp::GeometryInfo { output } => CompiledOp::GeometryInfo { output: *output },
                NodeOp::LightPathInfo { output } => CompiledOp::LightPathInfo { output: *output },
                NodeOp::ObjectInfo { output } => CompiledOp::ObjectInfo { output: *output },
                NodeOp::CameraData { output } => CompiledOp::CameraData { output: *output },
                NodeOp::TextureCoordinate { output } => CompiledOp::TextureCoordinate { output: *output },
                NodeOp::TangentRadial { axis, uv_map_tangent } => CompiledOp::TangentRadial {
                    axis: *axis,
                    uv_map_tangent: *uv_map_tangent,
                },
                NodeOp::Attribute { name } => CompiledOp::Attribute {
                    attr: crate::core::graph::ir::attr_kind_from_name(name).expect("validated attribute"),
                },
                NodeOp::AmbientOcclusion => CompiledOp::AmbientOcclusion,
                NodeOp::Wireframe { size_in_pixels } => CompiledOp::Wireframe {
                    size_in_pixels: *size_in_pixels,
                },
                NodeOp::HairInfo { output } => CompiledOp::HairInfo { output: *output },
                NodeOp::ParticleInfo { output } => CompiledOp::ParticleInfo { output: *output },
                NodeOp::PointInfo { output } => CompiledOp::PointInfo { output: *output },
                NodeOp::UvAlongStroke { use_tips } => CompiledOp::UvAlongStroke { use_tips: *use_tips },
                NodeOp::Squeeze { value, width, center } => CompiledOp::Squeeze {
                    value: lower_in(value),
                    width: width.as_ref().map(lower_in),
                    center: center.as_ref().map(lower_in),
                },
                NodeOp::RadialTiling { coord, sides, roundness, normalize, space } => CompiledOp::RadialTiling {
                    coord: coord.as_ref().map(lower_in),
                    sides: *sides,
                    roundness: *roundness,
                    normalize: *normalize,
                    space: *space,
                },
                NodeOp::GradientTexture { coord, kind, space } => CompiledOp::GradientTexture {
                    coord: coord.as_ref().map(lower_in),
                    kind: *kind,
                    space: *space,
                },
                NodeOp::WhiteNoise { coord, seed, space } => CompiledOp::WhiteNoise {
                    coord: coord.as_ref().map(lower_in),
                    seed: *seed,
                    space: *space,
                },
                NodeOp::MagicTexture { coord, scale, distortion, depth, space } => CompiledOp::MagicTexture {
                    coord: coord.as_ref().map(lower_in),
                    scale: *scale,
                    distortion: *distortion,
                    depth: *depth,
                    space: *space,
                },
                NodeOp::Noise4d { perlin, scale, octaves, seed, w, coord, space } => CompiledOp::Noise4d {
                    perlin: *perlin,
                    scale: *scale,
                    octaves: *octaves,
                    seed: *seed,
                    w: lower_in(w),
                    coord: coord.as_ref().map(lower_in),
                    space: *space,
                },
                NodeOp::ImageTexture { image, coord, space } => {
                    let mut img = image.clone();
                    if img.pixels.is_empty() && img.source_path.is_some() {
                        img.load_from_source_path(None)?;
                    }
                    CompiledOp::ImageTexture {
                        image: img,
                        coord: coord.as_ref().map(lower_in),
                        space: *space,
                    }
                }
                NodeOp::EnvironmentTexture { image, coord, projection, space } => {
                    let mut img = image.clone();
                    if img.pixels.is_empty() && img.source_path.is_some() {
                        img.load_from_source_path(None)?;
                    }
                    CompiledOp::EnvironmentTexture {
                        image: img,
                        coord: coord.as_ref().map(lower_in),
                        projection: *projection,
                        space: *space,
                    }
                }
                NodeOp::FloatCurve { input, points } => CompiledOp::FloatCurve {
                    input: lower_in(input),
                    points: points.clone(),
                },
                NodeOp::RgbCurves { input, curves } => CompiledOp::RgbCurves {
                    input: lower_in(input),
                    curves: curves.clone(),
                },
                NodeOp::VectorCurves { input, curves } => CompiledOp::VectorCurves {
                    input: lower_in(input),
                    curves: curves.clone(),
                },
                NodeOp::Bump { height, strength, distance, normal } => CompiledOp::Bump {
                    height: lower_in(height),
                    strength: lower_in(strength),
                    distance: lower_in(distance),
                    normal: normal.as_ref().map(lower_in),
                },
                NodeOp::NormalMap { color, strength, normal, space } => CompiledOp::NormalMap {
                    color: lower_in(color),
                    strength: lower_in(strength),
                    normal: normal.as_ref().map(lower_in),
                    space: *space,
                },
                NodeOp::Bevel { radius, normal, .. } => CompiledOp::Bevel {
                    radius: lower_in(radius),
                    normal: normal.as_ref().map(lower_in),
                },
                NodeOp::VectorTransform { vector, kind, convert_from, convert_to } => CompiledOp::VectorTransform {
                    vector: lower_in(vector),
                    kind: *kind,
                    convert_from: *convert_from,
                    convert_to: *convert_to,
                },
                NodeOp::Displacement { height, mid_level, scale } => CompiledOp::Displacement {
                    height: lower_in(height),
                    mid_level: lower_in(mid_level),
                    scale: lower_in(scale),
                },
                NodeOp::VectorDisplacement { height, dir, mid_level, scale } => CompiledOp::VectorDisplacement {
                    height: lower_in(height),
                    dir: dir.as_ref().map(lower_in),
                    mid_level: lower_in(mid_level),
                    scale: lower_in(scale),
                },
                NodeOp::Principled {
                    base_color,
                    metallic,
                    roughness,
                    ior,
                    alpha,
                    normal,
                    tangent,
                    diffuse_roughness,
                    subsurface_weight,
                    subsurface_radius,
                    subsurface_scale,
                    subsurface_ior,
                    subsurface_anisotropy,
                    specular_ior_level,
                    specular_tint,
                    anisotropic,
                    anisotropic_rotation,
                    transmission_weight,
                    transmission_roughness,
                    transmission_dispersion,
                    transmission_dispersion_scale,
                    transmission_dispersion_abbe_number,
                    coat_weight,
                    coat_roughness,
                    coat_ior,
                    coat_tint,
                    coat_normal,
                    sheen_weight,
                    sheen_roughness,
                    sheen_tint,
                    thin_film_thickness,
                    thin_film_ior,
                    thin_walled,
                    emission,
                    emission_strength,
                    weight,
                } => {
                    principled_map.insert(
                        nid.clone(),
                        PrincipledSocketBindings {
                            metallic: metallic.as_ref().map(lower_in),
                            roughness: roughness.as_ref().map(lower_in),
                            ior: ior.as_ref().map(lower_in),
                            alpha: alpha.as_ref().map(lower_in),
                            normal: normal.as_ref().map(lower_in),
                            subsurface_weight: subsurface_weight.as_ref().map(lower_in),
                            transmission_weight: transmission_weight.as_ref().map(lower_in),
                            coat_weight: coat_weight.as_ref().map(lower_in),
                            coat_roughness: coat_roughness.as_ref().map(lower_in),
                            coat_ior: coat_ior.as_ref().map(lower_in),
                            sheen_weight: sheen_weight.as_ref().map(lower_in),
                            sheen_roughness: sheen_roughness.as_ref().map(lower_in),
                            sheen_tint: sheen_tint.as_ref().map(lower_in),
                            subsurface_radius: subsurface_radius.as_ref().map(lower_in),
                            subsurface_scale: subsurface_scale.as_ref().map(lower_in),
                            specular_ior_level: specular_ior_level.as_ref().map(lower_in),
                            anisotropic: anisotropic.as_ref().map(lower_in),
                            tangent: tangent.as_ref().map(lower_in),
                            diffuse_roughness: diffuse_roughness.as_ref().map(lower_in),
                            subsurface_ior: subsurface_ior.as_ref().map(lower_in),
                            subsurface_anisotropy: subsurface_anisotropy.as_ref().map(lower_in),
                            specular_tint: specular_tint.as_ref().map(lower_in),
                            anisotropic_rotation: anisotropic_rotation.as_ref().map(lower_in),
                            coat_tint: coat_tint.as_ref().map(lower_in),
                            coat_normal: coat_normal.as_ref().map(lower_in),
                            transmission_roughness: transmission_roughness.as_ref().map(lower_in),
                            transmission_dispersion: transmission_dispersion.as_ref().map(lower_in),
                            transmission_dispersion_scale: transmission_dispersion_scale.as_ref().map(lower_in),
                            transmission_dispersion_abbe_number: transmission_dispersion_abbe_number.as_ref().map(lower_in),
                            thin_film_thickness: thin_film_thickness.as_ref().map(lower_in),
                            thin_film_ior: thin_film_ior.as_ref().map(lower_in),
                            thin_walled: thin_walled.as_ref().map(lower_in),
                            weight: weight.as_ref().map(lower_in),
                        },
                    );
                    CompiledOp::BsdfColor {
                        color: lower_in(base_color),
                        emission: emission.as_ref().map(lower_in),
                        emission_strength: emission_strength.as_ref().map(lower_in),
                        toon: None,
                    }
                }
                NodeOp::OpenPbr {
                    base_color,
                    metallic,
                    roughness,
                    ior,
                    transmission,
                    coat_weight,
                    coat_roughness,
                    sheen_weight,
                    emission,
                    emission_strength,
                } => {
                    principled_map.insert(
                        nid.clone(),
                        PrincipledSocketBindings {
                            metallic: metallic.as_ref().map(lower_in),
                            roughness: roughness.as_ref().map(lower_in),
                            ior: ior.as_ref().map(lower_in),
                            alpha: None,
                            normal: None,
                            subsurface_weight: None,
                            transmission_weight: transmission.as_ref().map(lower_in),
                            coat_weight: coat_weight.as_ref().map(lower_in),
                            coat_roughness: coat_roughness.as_ref().map(lower_in),
                            coat_ior: None,
                            sheen_weight: sheen_weight.as_ref().map(lower_in),
                            sheen_roughness: None,
                            sheen_tint: None,
                            subsurface_radius: None,
                            subsurface_scale: None,
                            specular_ior_level: None,
                            anisotropic: None,
                            tangent: None,
                            ..Default::default()
                        },
                    );
                    CompiledOp::BsdfColor {
                        color: lower_in(base_color),
                        emission: emission.as_ref().map(lower_in),
                        emission_strength: emission_strength.as_ref().map(lower_in),
                        toon: None,
                    }
                }
                NodeOp::Diffuse { color, .. }
                | NodeOp::Glossy { color, .. }
                | NodeOp::Glass { color, .. }
                | NodeOp::Refraction { color, .. }
                | NodeOp::Translucent { color }
                | NodeOp::Transparent { color }
                | NodeOp::Sheen { color, .. }
                | NodeOp::Specular { color, .. }
                | NodeOp::BsdfMetallic { base_color: color, .. }
                | NodeOp::SubsurfaceScattering { color, .. }
                | NodeOp::Hair { color, .. } => CompiledOp::BsdfColor {
                    color: lower_in(color),
                    emission: None,
                    emission_strength: None,
                    toon: None,
                },
                NodeOp::EeveeSpecular { base_color, emissive_color, .. } => CompiledOp::BsdfColor {
                    color: lower_in(base_color),
                    emission: emissive_color.as_ref().map(lower_in),
                    emission_strength: None,
                    toon: None,
                },
                | NodeOp::PrincipledHair { color, .. }
                | NodeOp::VolumePrincipled { color, .. }
                | NodeOp::VolumeAbsorption { color, .. }
                | NodeOp::VolumeScatter { color, .. } => CompiledOp::BsdfColor {
                    color: lower_in(color),
                    emission: None,
                    emission_strength: None,
                    toon: None,
                },
                NodeOp::VolumeCoefficients { absorption, .. } => CompiledOp::BsdfColor {
                    color: lower_in(absorption),
                    emission: None,
                    emission_strength: None,
                    toon: None,
                },
                NodeOp::Toon { color, size, smooth, .. } => CompiledOp::BsdfColor {
                    color: lower_in(color),
                    emission: None,
                    emission_strength: None,
                    toon: Some((lower_in(size), lower_in(smooth))),
                },
                NodeOp::Emission { color, strength } => CompiledOp::BsdfColor {
                    color: CompiledInput::Scalar(0.0),
                    emission: Some(lower_in(color)),
                    emission_strength: strength.as_ref().map(lower_in),
                    toon: None,
                },
                NodeOp::Holdout | NodeOp::RayPortal => CompiledOp::BsdfColor {
                    color: CompiledInput::Scalar(0.0),
                    emission: None,
                    emission_strength: None,
                    toon: None,
                },
                NodeOp::MixShader { fac, a, b } => CompiledOp::MixShader {
                    fac: lower_in(fac),
                    a: lower_in(a),
                    b: lower_in(b),
                },
                NodeOp::AddShader { a, b } => CompiledOp::AddShader {
                    a: lower_in(a),
                    b: lower_in(b),
                },
                NodeOp::VolumeInfo { output, color, density } => CompiledOp::VolumeInfo {
                    output: *output,
                    color: color.as_ref().map(lower_in),
                    density: density.as_ref().map(lower_in),
                },
                NodeOp::ShaderToRgb { input } => CompiledOp::Passthrough(lower_in(input)),
                NodeOp::OutputAov { input, .. } => CompiledOp::Passthrough(lower_in(input)),
                NodeOp::OutputLight { surface, volume } => surface
                    .as_ref()
                    .or(volume.as_ref())
                    .map(|i| CompiledOp::Passthrough(lower_in(i)))
                    .unwrap_or_else(|| CompiledOp::Const(ParamValue::Vec3([1.0, 1.0, 1.0]))),
                NodeOp::OutputLineStyle { color, .. } => CompiledOp::Passthrough(lower_in(color)),
                NodeOp::LightAccumulation => CompiledOp::AmbientOcclusion,
                NodeOp::LightEvaluation => CompiledOp::Const(ParamValue::Vec3([1.0, 1.0, 1.0])),
                NodeOp::ShadowRaycast { .. } => CompiledOp::AmbientOcclusion,
                NodeOp::Raycast { output } => CompiledOp::Raycast { output: *output },
                NodeOp::LightInfo { output } => CompiledOp::LightInfo { output: *output },
                NodeOp::NormalDot { a, b } => CompiledOp::NormalDot {
                    a: lower_in(a),
                    b: lower_in(b),
                },
                NodeOp::SkyTexture { model, sun_elevation, sun_rotation, turbidity, coord } => {
                    CompiledOp::SkyTexture {
                        model: *model,
                        sun_elevation: *sun_elevation,
                        sun_rotation: *sun_rotation,
                        turbidity: *turbidity,
                        coord: coord.as_ref().map(lower_in),
                    }
                }
                NodeOp::LightFalloff { kind, strength, distance } => CompiledOp::LightFalloff {
                    kind: *kind,
                    strength: lower_in(strength),
                    distance: lower_in(distance),
                },
                NodeOp::IesLight { profile, direction } => CompiledOp::IesLight {
                    profile: profile.clone(),
                    direction: direction.as_ref().map(lower_in),
                },
                NodeOp::Background { color, strength } => CompiledOp::Background {
                    color: lower_in(color),
                    strength: lower_in(strength),
                },
                NodeOp::Mapping { vector, location, rotation, scale, vector_type, space } => {
                    CompiledOp::Mapping {
                        vector: vector.as_ref().map(lower_in),
                        location: location.as_ref().map(lower_in),
                        rotation: rotation.as_ref().map(lower_in),
                        scale: scale.as_ref().map(lower_in),
                        vector_type: *vector_type,
                        space: *space,
                    }
                }
                NodeOp::UvMap { .. } => CompiledOp::UvMap,
                NodeOp::ColorAttribute { .. } => CompiledOp::ColorAttribute,
                NodeOp::BrickTexture {
                    coord,
                    color1,
                    color2,
                    mortar,
                    scale,
                    mortar_size,
                    mortar_smooth,
                    bias,
                    brick_width,
                    row_height,
                    offset,
                    offset_frequency,
                    squash,
                    squash_frequency,
                    output,
                    space,
                    seed,
                } => CompiledOp::BrickTexture {
                    coord: coord.as_ref().map(lower_in),
                    color1: lower_in(color1),
                    color2: lower_in(color2),
                    mortar: lower_in(mortar),
                    scale: *scale,
                    mortar_size: *mortar_size,
                    mortar_smooth: *mortar_smooth,
                    bias: *bias,
                    brick_width: *brick_width,
                    row_height: *row_height,
                    offset: *offset,
                    offset_frequency: *offset_frequency,
                    squash: *squash,
                    squash_frequency: *squash_frequency,
                    output: *output,
                    space: *space,
                    seed: *seed,
                },
                NodeOp::CheckerTexture {
                    coord,
                    color1,
                    color2,
                    scale,
                    output,
                    space,
                } => CompiledOp::CheckerTexture {
                    coord: coord.as_ref().map(lower_in),
                    color1: lower_in(color1),
                    color2: lower_in(color2),
                    scale: *scale,
                    output: *output,
                    space: *space,
                },
                NodeOp::WaveTexture {
                    coord,
                    wave_type,
                    direction,
                    wave_profile,
                    scale,
                    distortion,
                    detail,
                    detail_scale,
                    detail_roughness,
                    phase_offset,
                    space,
                    seed,
                } => CompiledOp::WaveTexture {
                    coord: coord.as_ref().map(lower_in),
                    wave_type: *wave_type,
                    direction: *direction,
                    wave_profile: *wave_profile,
                    scale: *scale,
                    distortion: *distortion,
                    detail: *detail,
                    detail_scale: *detail_scale,
                    detail_roughness: *detail_roughness,
                    phase_offset: *phase_offset,
                    space: *space,
                    seed: *seed,
                },
                NodeOp::GaborTexture {
                    coord,
                    gabor_type,
                    scale,
                    frequency,
                    anisotropy,
                    orientation,
                    space,
                    seed,
                } => CompiledOp::GaborTexture {
                    coord: coord.as_ref().map(lower_in),
                    gabor_type: *gabor_type,
                    scale: *scale,
                    frequency: *frequency,
                    anisotropy: *anisotropy,
                    orientation: *orientation,
                    space: *space,
                    seed: *seed,
                },
            };
            ops.push(cop);
        }

        let mut needed = vec![false; ops.len()];
        let mut stack = Vec::new();
        if let NodeInput::Node(ref h_root) = graph.outputs.height {
            if let Some(&idx) = slot_map.get(h_root) {
                stack.push(idx);
            }
        }
        let mut in_buf = Vec::new();
        while let Some(idx) = stack.pop() {
            if needed[idx] {
                continue;
            }
            needed[idx] = true;
            in_buf.clear();
            graph.nodes[&order[idx]].collect_inputs(&mut in_buf);
            for inp in &in_buf {
                if let Some(dep_id) = inp.referenced_node() {
                    if let Some(&dep_idx) = slot_map.get(dep_id) {
                        if !needed[dep_idx] {
                            stack.push(dep_idx);
                        }
                    }
                }
            }
        }
        let height_op_indices: Vec<usize> = (0..ops.len()).filter(|&i| needed[i]).collect();

        let mut aovs: std::collections::BTreeMap<String, CompiledInput> = graph
            .outputs
            .aovs
            .iter()
            .map(|(k, v)| (k.clone(), lower_in(v)))
            .collect();
        for nid in &order {
            if let NodeOp::OutputAov { input, name } = &graph.nodes[nid] {
                aovs.insert(name.clone(), lower_in(input));
            }
        }

        let root_pr = graph
            .outputs
            .base_color
            .referenced_node()
            .and_then(|id| principled_map.get(id));
        let resolve_pr_channel = |out_inp: &NodeInput, pr_sock: Option<&CompiledInput>| -> CompiledInput {
            if let Some(ref_id) = out_inp.referenced_node() {
                if graph.outputs.base_color.referenced_node() == Some(ref_id) {
                    if let Some(s) = pr_sock {
                        return s.clone();
                    }
                }
                return lower_in(out_inp);
            }
            if let Some(s) = pr_sock {
                if matches!(out_inp, NodeInput::Scalar(_)) {
                    return s.clone();
                }
            }
            lower_in(out_inp)
        };
        let out_roughness = resolve_pr_channel(
            &graph.outputs.roughness,
            root_pr.and_then(|p| p.roughness.as_ref()),
        );
        let out_metallic = resolve_pr_channel(
            &graph.outputs.metallic,
            root_pr.and_then(|p| p.metallic.as_ref()),
        );
        let out_opacity = match &graph.outputs.opacity {
            Some(op) if op.referenced_node() == graph.outputs.base_color.referenced_node() => {
                root_pr.and_then(|p| p.alpha.clone()).or_else(|| Some(lower_in(op)))
            }
            Some(op) => Some(lower_in(op)),
            None => root_pr.and_then(|p| p.alpha.clone()),
        };
        let out_normal = graph
            .outputs
            .normal
            .as_ref()
            .map(lower_in)
            .or_else(|| root_pr.and_then(|p| p.normal.clone()));

        Ok(Self {
            ops,
            height_op_indices,
            out_base_color: lower_in(&graph.outputs.base_color),
            out_roughness,
            out_metallic,
            out_height: lower_in(&graph.outputs.height),
            out_ao: lower_in(&graph.outputs.ao),
            out_emissive: graph.outputs.emissive.as_ref().map(lower_in),
            out_opacity,
            out_normal,
            out_ior: root_pr.and_then(|p| p.ior.clone()),
            out_subsurface_weight: root_pr.and_then(|p| p.subsurface_weight.clone()),
            out_transmission_weight: root_pr.and_then(|p| p.transmission_weight.clone()),
            out_coat_weight: root_pr.and_then(|p| p.coat_weight.clone()),
            out_coat_roughness: root_pr.and_then(|p| p.coat_roughness.clone()),
            out_coat_ior: root_pr.and_then(|p| p.coat_ior.clone()),
            out_sheen_weight: root_pr.and_then(|p| p.sheen_weight.clone()),
            out_sheen_roughness: root_pr.and_then(|p| p.sheen_roughness.clone()),
            out_sheen_tint: root_pr.and_then(|p| p.sheen_tint.clone()),
            out_subsurface_radius: root_pr.and_then(|p| p.subsurface_radius.clone()),
            out_subsurface_scale: root_pr.and_then(|p| p.subsurface_scale.clone()),
            out_specular_ior_level: root_pr.and_then(|p| p.specular_ior_level.clone()),
            out_anisotropic: root_pr.and_then(|p| p.anisotropic.clone()),
            out_tangent: root_pr.and_then(|p| p.tangent.clone()),
            out_diffuse_roughness: root_pr.and_then(|p| p.diffuse_roughness.clone()),
            out_subsurface_ior: root_pr.and_then(|p| p.subsurface_ior.clone()),
            out_subsurface_anisotropy: root_pr.and_then(|p| p.subsurface_anisotropy.clone()),
            out_specular_tint: root_pr.and_then(|p| p.specular_tint.clone()),
            out_anisotropic_rotation: root_pr.and_then(|p| p.anisotropic_rotation.clone()),
            out_coat_tint: root_pr.and_then(|p| p.coat_tint.clone()),
            out_coat_normal: root_pr.and_then(|p| p.coat_normal.clone()),
            out_transmission_roughness: root_pr.and_then(|p| p.transmission_roughness.clone()),
            out_transmission_dispersion: root_pr.and_then(|p| p.transmission_dispersion.clone()),
            out_transmission_dispersion_scale: root_pr.and_then(|p| p.transmission_dispersion_scale.clone()),
            out_transmission_dispersion_abbe_number: root_pr.and_then(|p| p.transmission_dispersion_abbe_number.clone()),
            out_thin_film_thickness: root_pr.and_then(|p| p.thin_film_thickness.clone()),
            out_thin_film_ior: root_pr.and_then(|p| p.thin_film_ior.clone()),
            out_thin_walled: root_pr.and_then(|p| p.thin_walled.clone()),
            out_weight: root_pr.and_then(|p| p.weight.clone()),
            toon: graph.toon,
            bake_lighting_into_albedo: graph.bake_lighting_into_albedo,
            aovs,
        })
    }

    pub fn evaluate(&self, sample: &SurfaceSample) -> EvalResult {
        let mut regs = Vec::with_capacity(self.ops.len());
        self.evaluate_into(sample, &mut regs)
    }

    pub fn evaluate_with_aovs(
        &self,
        sample: &SurfaceSample,
    ) -> (EvalResult, std::collections::BTreeMap<String, ParamValue>) {
        let mut regs = Vec::with_capacity(self.ops.len());
        let out = self.evaluate_into(sample, &mut regs);
        let aovs = self
            .aovs
            .iter()
            .map(|(k, inp)| (k.clone(), inp.eval(&regs)))
            .collect();
        (out, aovs)
    }

    pub fn evaluate_into(&self, sample: &SurfaceSample, regs: &mut Vec<ParamValue>) -> EvalResult {
        regs.clear();
        let tap = |slot: usize, s: &SurfaceSample| -> f32 {
            let mut scratch: Vec<ParamValue> = Vec::with_capacity(slot + 1);
            for op in &self.ops[..=(slot.min(self.ops.len().saturating_sub(1)))] {
                scratch.push(eval_op(op, s, &scratch, None));
            }
            scratch.get(slot).map(|v| v.as_scalar()).unwrap_or(0.0)
        };
        for op in &self.ops {
            regs.push(eval_op(op, sample, regs, Some(&tap)));
        }
        let mut base = self.out_base_color.eval(regs).as_vec3();
        let ao = self.out_ao.eval(regs).as_scalar().clamp(0.0, 1.0);
        if self.bake_lighting_into_albedo {
            let ao_mul = 0.55 + 0.45 * ao;
            base[0] *= ao_mul;
            base[1] *= ao_mul;
            base[2] *= ao_mul;
        }
        EvalResult {
            base_color: [
                base[0].clamp(0.0, 1.0),
                base[1].clamp(0.0, 1.0),
                base[2].clamp(0.0, 1.0),
            ],
            roughness: self.out_roughness.eval(regs).as_scalar().clamp(0.04, 1.0),
            metallic: self.out_metallic.eval(regs).as_scalar().clamp(0.0, 1.0),
            height: self.out_height.eval(regs).as_scalar().clamp(0.0, 1.0),
            ao,
            emissive: self
                .out_emissive
                .as_ref()
                .map(|e| {
                    let v = e.eval(regs).as_vec3();
                    [
                        v[0].clamp(0.0, 1.0),
                        v[1].clamp(0.0, 1.0),
                        v[2].clamp(0.0, 1.0),
                    ]
                })
                .unwrap_or([0.0, 0.0, 0.0]),
            opacity: self
                .out_opacity
                .as_ref()
                .map(|o| o.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(1.0),
            normal: self.out_normal.as_ref().map(|n| normalize3(n.eval(regs).as_vec3())),
            ior: self
                .out_ior
                .as_ref()
                .map(|i| i.eval(regs).as_scalar().clamp(1.0, 3.0))
                .unwrap_or(1.5),
            subsurface_weight: self
                .out_subsurface_weight
                .as_ref()
                .map(|s| s.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.0),
            transmission_weight: self
                .out_transmission_weight
                .as_ref()
                .map(|t| t.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.0),
            coat_weight: self
                .out_coat_weight
                .as_ref()
                .map(|c| c.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.0),
            coat_roughness: self
                .out_coat_roughness
                .as_ref()
                .map(|c| c.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.03),
            coat_ior: self
                .out_coat_ior
                .as_ref()
                .map(|c| c.eval(regs).as_scalar().clamp(1.0, 3.0))
                .unwrap_or(1.5),
            sheen_weight: self
                .out_sheen_weight
                .as_ref()
                .map(|s| s.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.0),
            sheen_roughness: self
                .out_sheen_roughness
                .as_ref()
                .map(|s| s.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.5),
            sheen_tint: self
                .out_sheen_tint
                .as_ref()
                .map(|s| {
                    let v = s.eval(regs).as_vec3();
                    [v[0].clamp(0.0, 1.0), v[1].clamp(0.0, 1.0), v[2].clamp(0.0, 1.0)]
                })
                .unwrap_or([1.0, 1.0, 1.0]),
            subsurface_radius: self
                .out_subsurface_radius
                .as_ref()
                .map(|s| {
                    let v = s.eval(regs).as_vec3();
                    [v[0].max(0.0), v[1].max(0.0), v[2].max(0.0)]
                })
                .unwrap_or([1.0, 0.2, 0.1]),
            subsurface_scale: self
                .out_subsurface_scale
                .as_ref()
                .map(|s| s.eval(regs).as_scalar().max(0.0))
                .unwrap_or(0.05),
            specular_ior_level: self
                .out_specular_ior_level
                .as_ref()
                .map(|s| s.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.5),
            anisotropic: self
                .out_anisotropic
                .as_ref()
                .map(|s| s.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.0),
            tangent: self
                .out_tangent
                .as_ref()
                .map(|t| normalize3(t.eval(regs).as_vec3())),
            diffuse_roughness: self
                .out_diffuse_roughness
                .as_ref()
                .map(|d| d.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.0),
            subsurface_ior: self
                .out_subsurface_ior
                .as_ref()
                .map(|s| s.eval(regs).as_scalar().clamp(1.0, 3.0))
                .unwrap_or(1.4),
            subsurface_anisotropy: self
                .out_subsurface_anisotropy
                .as_ref()
                .map(|s| s.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.0),
            specular_tint: self
                .out_specular_tint
                .as_ref()
                .map(|s| {
                    let v = s.eval(regs).as_vec3();
                    [v[0].clamp(0.0, 1.0), v[1].clamp(0.0, 1.0), v[2].clamp(0.0, 1.0)]
                })
                .unwrap_or([1.0, 1.0, 1.0]),
            anisotropic_rotation: self
                .out_anisotropic_rotation
                .as_ref()
                .map(|a| a.eval(regs).as_scalar().rem_euclid(1.0))
                .unwrap_or(0.0),
            coat_tint: self
                .out_coat_tint
                .as_ref()
                .map(|c| {
                    let v = c.eval(regs).as_vec3();
                    [v[0].clamp(0.0, 1.0), v[1].clamp(0.0, 1.0), v[2].clamp(0.0, 1.0)]
                })
                .unwrap_or([1.0, 1.0, 1.0]),
            coat_normal: self
                .out_coat_normal
                .as_ref()
                .map(|n| normalize3(n.eval(regs).as_vec3())),
            transmission_roughness: self
                .out_transmission_roughness
                .as_ref()
                .map(|t| t.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.0),
            transmission_dispersion: self
                .out_transmission_dispersion
                .as_ref()
                .or(self.out_transmission_dispersion_scale.as_ref())
                .map(|t| t.eval(regs).as_scalar().max(0.0))
                .unwrap_or(0.0),
            transmission_dispersion_scale: self
                .out_transmission_dispersion_scale
                .as_ref()
                .or(self.out_transmission_dispersion.as_ref())
                .map(|t| t.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(0.0),
            transmission_dispersion_abbe_number: self
                .out_transmission_dispersion_abbe_number
                .as_ref()
                .map(|t| t.eval(regs).as_scalar().max(1.0))
                .unwrap_or(20.0),
            thin_film_thickness: self
                .out_thin_film_thickness
                .as_ref()
                .map(|t| t.eval(regs).as_scalar().max(0.0))
                .unwrap_or(0.0),
            thin_film_ior: self
                .out_thin_film_ior
                .as_ref()
                .map(|t| t.eval(regs).as_scalar().clamp(1.0, 3.0))
                .unwrap_or(1.33),
            thin_walled: self
                .out_thin_walled
                .as_ref()
                .map(|t| t.eval(regs).as_scalar() >= 0.5)
                .unwrap_or(false),
            weight: self
                .out_weight
                .as_ref()
                .map(|w| w.eval(regs).as_scalar().clamp(0.0, 1.0))
                .unwrap_or(1.0),
        }
    }

    pub fn evaluate_height(&self, sample: &SurfaceSample) -> f32 {
        let mut regs = Vec::with_capacity(self.ops.len());
        self.evaluate_height_into(sample, &mut regs)
    }

    pub fn evaluate_height_into(&self, sample: &SurfaceSample, regs: &mut Vec<ParamValue>) -> f32 {
        regs.resize(self.ops.len(), ParamValue::Scalar(0.0));
        for &idx in &self.height_op_indices {
            regs[idx] = eval_op(&self.ops[idx], sample, regs, None);
        }
        self.out_height.eval(regs).as_scalar()
    }

    pub fn has_constant_height(&self) -> bool {
        self.height_op_indices
            .iter()
            .all(|&i| matches!(self.ops[i], CompiledOp::Const(_)))
    }
}
