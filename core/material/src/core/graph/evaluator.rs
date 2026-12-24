
use crate::ir::{
    validate_graph, AttrKind, CellMode, CoordSpace, MaterialGraph, NodeInput, NodeOp, NoiseKind,
    ParamValue, RepeatMode, SdfFrame, SdfShape, ToonOverride,
};
use crate::noise3d::{
    brick_2d, fbm_3d, gabor_2d, triplanar_sample_scalar, wave_3d, worley_3d,
};
use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::{PI, TAU};

#[derive(Debug, Clone)]
pub struct SurfaceSample {
    pub position_obj: [f32; 3],
    pub position_world: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 3],
    pub bitangent: [f32; 3],
    pub uv: [f32; 2],
    pub axis_height: f32,
    pub boundary_dist: f32,
    pub curvature: f32,
    pub ao: f32,
    pub edge_wear: f32,
    pub thickness: f32,
    pub bent_normal: [f32; 3],
    pub mat_id: u32,
    pub tags: BTreeSet<String>,
    pub incoming: [f32; 3],
    pub camera_pos: [f32; 3],
    pub backfacing: bool,
    pub vertex_color: [f32; 4],
    pub bbox_min: [f32; 3],
    pub bbox_max: [f32; 3],
    pub barycentric: [f32; 3],
}

impl Default for SurfaceSample {
    fn default() -> Self {
        Self {
            position_obj: [0.0, 0.0, 0.0],
            position_world: [0.0, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0],
            bitangent: [0.0, 1.0, 0.0],
            uv: [0.5, 0.5],
            axis_height: 0.5,
            boundary_dist: 1.0,
            curvature: 0.0,
            ao: 1.0,
            edge_wear: 0.0,
            thickness: 1.0,
            bent_normal: [0.0, 0.0, 1.0],
            mat_id: 0,
            tags: BTreeSet::new(),
            incoming: [0.0, 0.0, 1.0],
            camera_pos: [0.0, 0.0, 5.0],
            backfacing: false,
            vertex_color: [1.0, 1.0, 1.0, 1.0],
            bbox_min: [0.0, 0.0, 0.0],
            bbox_max: [1.0, 1.0, 1.0],
            barycentric: [1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvalResult {
    pub base_color: [f32; 3],
    pub roughness: f32,
    pub metallic: f32,
    pub height: f32,
    pub ao: f32,
    pub emissive: [f32; 3],
    pub opacity: f32,
    pub normal: Option<[f32; 3]>,
    pub ior: f32,
    pub subsurface_weight: f32,
    pub transmission_weight: f32,
    pub coat_weight: f32,
    pub coat_roughness: f32,
    pub coat_ior: f32,
    pub sheen_weight: f32,
    pub sheen_roughness: f32,
    pub sheen_tint: [f32; 3],
    pub subsurface_radius: [f32; 3],
    pub subsurface_scale: f32,
    pub specular_ior_level: f32,
    pub anisotropic: f32,
    pub tangent: Option<[f32; 3]>,
    pub diffuse_roughness: f32,
    pub subsurface_ior: f32,
    pub subsurface_anisotropy: f32,
    pub specular_tint: [f32; 3],
    pub anisotropic_rotation: f32,
    pub coat_tint: [f32; 3],
    pub coat_normal: Option<[f32; 3]>,
    pub transmission_roughness: f32,
    pub transmission_dispersion: f32,
    pub transmission_dispersion_scale: f32,
    pub transmission_dispersion_abbe_number: f32,
    pub thin_film_thickness: f32,
    pub thin_film_ior: f32,
    pub thin_walled: bool,
    pub weight: f32,
}

#[derive(Debug, Clone)]
enum CompiledInput {
    Scalar(f32),
    Vec3([f32; 3]),
    Slot(usize),
}

impl CompiledInput {
    #[inline]
    fn eval(&self, regs: &[ParamValue]) -> ParamValue {
        match self {
            CompiledInput::Scalar(v) => ParamValue::Scalar(*v),
            CompiledInput::Vec3(c) => ParamValue::Vec3(*c),
            CompiledInput::Slot(idx) => regs[*idx],
        }
    }
}

#[derive(Debug, Clone)]
enum CompiledOp {
    Const(ParamValue),
    Attr {
        attr: AttrKind,
        tag: Option<String>,
    },
    Noise {
        kind: NoiseKind,
        scale: f32,
        octaves: u32,
        seed: u32,
        space: CoordSpace,
        coord: Option<CompiledInput>,
    },
    Warp {
        coord: Option<CompiledInput>,
        offset: CompiledInput,
        strength: f32,
        space: CoordSpace,
    },
    Gradient {
        input: CompiledInput,
        stops: Vec<(f32, [f32; 3])>,
        interp: crate::core::graph::ir::RampInterp,
    },
    Stretch {
        coord: Option<CompiledInput>,
        axis: [f32; 3],
        factor: f32,
        space: CoordSpace,
    },
    Stripes {
        coord: Option<CompiledInput>,
        axis: [f32; 3],
        freq: f32,
        duty: f32,
        softness: f32,
        space: CoordSpace,
    },
    Weave {
        coord: Option<CompiledInput>,
        freq_u: f32,
        freq_v: f32,
        ratio: f32,
        depth: f32,
        space: CoordSpace,
    },
    Cells {
        coord: Option<CompiledInput>,
        scale: f32,
        jitter: f32,
        seed: u32,
        mode: CellMode,
        smoothness: f32,
        space: CoordSpace,
    },
    Sdf {
        shape: SdfShape,
        frame: SdfFrame,
        feather: f32,
        fill: CompiledInput,
        background: Option<CompiledInput>,
    },
    Repeat {
        coord: Option<CompiledInput>,
        mode: RepeatMode,
        period: f32,
        count: Option<u32>,
        space: CoordSpace,
    },
    Add {
        a: CompiledInput,
        b: CompiledInput,
    },
    Mul {
        a: CompiledInput,
        b: CompiledInput,
    },
    Mix {
        a: CompiledInput,
        b: CompiledInput,
        t: CompiledInput,
    },
    Remap {
        input: CompiledInput,
        in_min: f32,
        in_max: f32,
        out_min: f32,
        out_max: f32,
    },
    Clamp {
        input: CompiledInput,
        min: f32,
        max: f32,
    },
    Smoothstep {
        input: CompiledInput,
        edge0: f32,
        edge1: f32,
    },
    Pow {
        input: CompiledInput,
        exp: f32,
    },
    Invert {
        input: CompiledInput,
    },
    Threshold {
        input: CompiledInput,
        cutoff: f32,
        softness: f32,
    },
    Over {
        bottom: CompiledInput,
        top: CompiledInput,
        alpha: CompiledInput,
    },
    Multiply {
        a: CompiledInput,
        b: CompiledInput,
        factor: f32,
    },
    Screen {
        a: CompiledInput,
        b: CompiledInput,
        factor: f32,
    },
    Overlay {
        a: CompiledInput,
        b: CompiledInput,
        factor: f32,
    },
    HeightBlend {
        a: CompiledInput,
        b: CompiledInput,
        height_a: CompiledInput,
        height_b: CompiledInput,
        contrast: f32,
    },
    Blend {
        mode: crate::blend::BlendMode,
        a: CompiledInput,
        b: CompiledInput,
        factor: f32,
    },
    Levels {
        input: CompiledInput,
        in_low: f32,
        in_high: f32,
        gamma: f32,
        out_low: f32,
        out_high: f32,
    },
    WearMask {
        kind: crate::generators::GeneratorKind,
        level: f32,
        softness: f32,
        noise_amount: f32,
        noise_scale: f32,
        seed: u32,
        invert: bool,
    },
    Math {
        op: crate::core::graph::ir::MathOp,
        a: CompiledInput,
        b: Option<CompiledInput>,
        c: Option<CompiledInput>,
        clamp: bool,
    },
    VectorMath {
        op: crate::core::graph::ir::VectorMathOp,
        a: CompiledInput,
        b: Option<CompiledInput>,
        c: Option<CompiledInput>,
        scale: f32,
    },
    VectorRotate {
        vector: CompiledInput,
        rotation: Option<CompiledInput>,
        angle: Option<CompiledInput>,
        mode: crate::core::graph::ir::VectorRotateMode,
    },
    SeparateXyz {
        input: CompiledInput,
        component: u8,
    },
    CombineXyz {
        x: CompiledInput,
        y: CompiledInput,
        z: CompiledInput,
    },
    SeparateColor {
        input: CompiledInput,
        component: u8,
        mode: crate::core::graph::ir::ColorMode,
    },
    CombineColor {
        a: CompiledInput,
        b: CompiledInput,
        c: CompiledInput,
        mode: crate::core::graph::ir::ColorMode,
    },
    HsvAdjust {
        input: CompiledInput,
        hue: CompiledInput,
        saturation: CompiledInput,
        value: CompiledInput,
        fac: Option<CompiledInput>,
    },
    BrightContrast {
        input: CompiledInput,
        bright: CompiledInput,
        contrast: CompiledInput,
    },
    Gamma {
        input: CompiledInput,
        gamma: CompiledInput,
    },
    RgbToBw {
        input: CompiledInput,
    },
    MapRange {
        input: CompiledInput,
        from_min: f32,
        from_max: f32,
        to_min: f32,
        to_max: f32,
        interp: crate::core::graph::ir::MapRangeInterp,
        clamp: bool,
    },
    Blackbody {
        temperature: CompiledInput,
    },
    Wavelength {
        wavelength: CompiledInput,
    },
    MixRotation {
        a: CompiledInput,
        b: CompiledInput,
        t: CompiledInput,
    },
    Fresnel {
        normal: Option<CompiledInput>,
        ior: CompiledInput,
    },
    LayerWeight {
        blend: CompiledInput,
        normal: Option<CompiledInput>,
        output: crate::core::graph::ir::LayerWeightOutput,
    },
    GeometryInfo {
        output: crate::core::graph::ir::GeometryOutput,
    },
    LightPathInfo {
        output: crate::core::graph::ir::LightPathOutput,
    },
    ObjectInfo {
        output: crate::core::graph::ir::ObjectInfoOutput,
    },
    CameraData {
        output: crate::core::graph::ir::CameraOutput,
    },
    TextureCoordinate {
        output: crate::core::graph::ir::TexCoordOutput,
    },
    TangentRadial {
        axis: crate::core::graph::ir::TangentAxis,
        uv_map_tangent: bool,
    },
    Attribute {
        attr: AttrKind,
    },
    AmbientOcclusion,
    Wireframe {
        size_in_pixels: f32,
    },
    HairInfo {
        output: crate::core::graph::ir::HairInfoOutput,
    },
    ParticleInfo {
        output: crate::core::graph::ir::ParticleInfoOutput,
    },
    PointInfo {
        output: crate::core::graph::ir::PointInfoOutput,
    },
    UvAlongStroke {
        use_tips: bool,
    },
    Squeeze {
        value: CompiledInput,
        width: Option<CompiledInput>,
        center: Option<CompiledInput>,
    },
    RadialTiling {
        coord: Option<CompiledInput>,
        sides: f32,
        roundness: f32,
        normalize: bool,
        space: CoordSpace,
    },
    GradientTexture {
        coord: Option<CompiledInput>,
        kind: crate::core::graph::ir::GradientTextureKind,
        space: CoordSpace,
    },
    WhiteNoise {
        coord: Option<CompiledInput>,
        seed: u32,
        space: CoordSpace,
    },
    MagicTexture {
        coord: Option<CompiledInput>,
        scale: f32,
        distortion: f32,
        depth: u32,
        space: CoordSpace,
    },
    Noise4d {
        perlin: bool,
        scale: f32,
        octaves: u32,
        seed: u32,
        w: CompiledInput,
        coord: Option<CompiledInput>,
        space: CoordSpace,
    },
    ImageTexture {
        image: crate::core::graph::ir::ImageTextureData,
        coord: Option<CompiledInput>,
        space: CoordSpace,
    },
    EnvironmentTexture {
        image: crate::core::graph::ir::ImageTextureData,
        coord: Option<CompiledInput>,
        projection: crate::core::graph::ir::EnvProjection,
        space: CoordSpace,
    },
    FloatCurve {
        input: CompiledInput,
        points: Vec<[f32; 2]>,
    },
    RgbCurves {
        input: CompiledInput,
        curves: [Vec<[f32; 2]>; 3],
    },
    VectorCurves {
        input: CompiledInput,
        curves: [Vec<[f32; 2]>; 3],
    },
    Bump {
        height: CompiledInput,
        strength: CompiledInput,
        distance: CompiledInput,
        normal: Option<CompiledInput>,
    },
    NormalMap {
        color: CompiledInput,
        strength: CompiledInput,
        normal: Option<CompiledInput>,
        space: crate::core::graph::ir::NormalMapSpace,
    },
    Bevel {
        radius: CompiledInput,
        normal: Option<CompiledInput>,
    },
    VectorTransform {
        vector: CompiledInput,
        kind: crate::core::graph::ir::VectorTransformKind,
        convert_from: crate::core::graph::ir::TransformSpace,
        convert_to: crate::core::graph::ir::TransformSpace,
    },
    Displacement {
        height: CompiledInput,
        mid_level: CompiledInput,
        scale: CompiledInput,
    },
    VectorDisplacement {
        height: CompiledInput,
        dir: Option<CompiledInput>,
        mid_level: CompiledInput,
        scale: CompiledInput,
    },
    BsdfColor {
        color: CompiledInput,
        emission: Option<CompiledInput>,
        emission_strength: Option<CompiledInput>,
        toon: Option<(CompiledInput, CompiledInput)>,
    },
    Passthrough(CompiledInput),
    MixShader {
        fac: CompiledInput,
        a: CompiledInput,
        b: CompiledInput,
    },
    AddShader {
        a: CompiledInput,
        b: CompiledInput,
    },
    VolumeInfo {
        output: crate::core::graph::ir::VolumeInfoOutput,
        color: Option<CompiledInput>,
        density: Option<CompiledInput>,
    },
    Raycast {
        output: crate::core::graph::ir::RaycastOutput,
    },
    LightInfo {
        output: crate::core::graph::ir::LightInfoOutput,
    },
    NormalDot {
        a: CompiledInput,
        b: CompiledInput,
    },
    SkyTexture {
        model: crate::core::graph::ir::SkyModel,
        sun_elevation: f32,
        sun_rotation: f32,
        turbidity: f32,
        coord: Option<CompiledInput>,
    },
    LightFalloff {
        kind: crate::core::graph::ir::LightFalloffKind,
        strength: CompiledInput,
        distance: CompiledInput,
    },
    IesLight {
        profile: Vec<f32>,
        direction: Option<CompiledInput>,
    },
    Background {
        color: CompiledInput,
        strength: CompiledInput,
    },
    Mapping {
        vector: Option<CompiledInput>,
        location: Option<CompiledInput>,
        rotation: Option<CompiledInput>,
        scale: Option<CompiledInput>,
        vector_type: crate::core::graph::ir::MappingType,
        space: CoordSpace,
    },
    UvMap,
    ColorAttribute,
    BrickTexture {
        coord: Option<CompiledInput>,
        color1: CompiledInput,
        color2: CompiledInput,
        mortar: CompiledInput,
        scale: f32,
        mortar_size: f32,
        mortar_smooth: f32,
        bias: f32,
        brick_width: f32,
        row_height: f32,
        offset: f32,
        offset_frequency: u32,
        squash: f32,
        squash_frequency: u32,
        output: crate::core::graph::ir::TextureColorOrFac,
        space: CoordSpace,
        seed: u32,
    },
    CheckerTexture {
        coord: Option<CompiledInput>,
        color1: CompiledInput,
        color2: CompiledInput,
        scale: f32,
        output: crate::core::graph::ir::TextureColorOrFac,
        space: CoordSpace,
    },
    WaveTexture {
        coord: Option<CompiledInput>,
        wave_type: crate::core::graph::ir::WaveType,
        direction: crate::core::graph::ir::WaveDirection,
        wave_profile: crate::core::graph::ir::WaveProfile,
        scale: f32,
        distortion: f32,
        detail: f32,
        detail_scale: f32,
        detail_roughness: f32,
        phase_offset: f32,
        space: CoordSpace,
        seed: u32,
    },
    GaborTexture {
        coord: Option<CompiledInput>,
        gabor_type: crate::core::graph::ir::GaborType,
        scale: f32,
        frequency: f32,
        anisotropy: f32,
        orientation: [f32; 3],
        space: CoordSpace,
        seed: u32,
    },
}

#[derive(Debug, Clone, Default)]
struct PrincipledSocketBindings {
    metallic: Option<CompiledInput>,
    roughness: Option<CompiledInput>,
    ior: Option<CompiledInput>,
    alpha: Option<CompiledInput>,
    normal: Option<CompiledInput>,
    subsurface_weight: Option<CompiledInput>,
    transmission_weight: Option<CompiledInput>,
    coat_weight: Option<CompiledInput>,
    coat_roughness: Option<CompiledInput>,
    coat_ior: Option<CompiledInput>,
    sheen_weight: Option<CompiledInput>,
    sheen_roughness: Option<CompiledInput>,
    sheen_tint: Option<CompiledInput>,
    subsurface_radius: Option<CompiledInput>,
    subsurface_scale: Option<CompiledInput>,
    specular_ior_level: Option<CompiledInput>,
    anisotropic: Option<CompiledInput>,
    tangent: Option<CompiledInput>,
    diffuse_roughness: Option<CompiledInput>,
    subsurface_ior: Option<CompiledInput>,
    subsurface_anisotropy: Option<CompiledInput>,
    specular_tint: Option<CompiledInput>,
    anisotropic_rotation: Option<CompiledInput>,
    coat_tint: Option<CompiledInput>,
    coat_normal: Option<CompiledInput>,
    transmission_roughness: Option<CompiledInput>,
    transmission_dispersion: Option<CompiledInput>,
    transmission_dispersion_scale: Option<CompiledInput>,
    transmission_dispersion_abbe_number: Option<CompiledInput>,
    thin_film_thickness: Option<CompiledInput>,
    thin_film_ior: Option<CompiledInput>,
    thin_walled: Option<CompiledInput>,
    weight: Option<CompiledInput>,
}

#[derive(Debug, Clone)]
pub struct CompiledGraph {
    ops: Vec<CompiledOp>,
    height_op_indices: Vec<usize>,
    out_base_color: CompiledInput,
    out_roughness: CompiledInput,
    out_metallic: CompiledInput,
    out_height: CompiledInput,
    out_ao: CompiledInput,
    out_emissive: Option<CompiledInput>,
    out_opacity: Option<CompiledInput>,
    out_normal: Option<CompiledInput>,
    out_ior: Option<CompiledInput>,
    out_subsurface_weight: Option<CompiledInput>,
    out_transmission_weight: Option<CompiledInput>,
    out_coat_weight: Option<CompiledInput>,
    out_coat_roughness: Option<CompiledInput>,
    out_coat_ior: Option<CompiledInput>,
    out_sheen_weight: Option<CompiledInput>,
    out_sheen_roughness: Option<CompiledInput>,
    out_sheen_tint: Option<CompiledInput>,
    out_subsurface_radius: Option<CompiledInput>,
    out_subsurface_scale: Option<CompiledInput>,
    out_specular_ior_level: Option<CompiledInput>,
    out_anisotropic: Option<CompiledInput>,
    out_tangent: Option<CompiledInput>,
    out_diffuse_roughness: Option<CompiledInput>,
    out_subsurface_ior: Option<CompiledInput>,
    out_subsurface_anisotropy: Option<CompiledInput>,
    out_specular_tint: Option<CompiledInput>,
    out_anisotropic_rotation: Option<CompiledInput>,
    out_coat_tint: Option<CompiledInput>,
    out_coat_normal: Option<CompiledInput>,
    out_transmission_roughness: Option<CompiledInput>,
    out_transmission_dispersion: Option<CompiledInput>,
    out_transmission_dispersion_scale: Option<CompiledInput>,
    out_transmission_dispersion_abbe_number: Option<CompiledInput>,
    out_thin_film_thickness: Option<CompiledInput>,
    out_thin_film_ior: Option<CompiledInput>,
    out_thin_walled: Option<CompiledInput>,
    out_weight: Option<CompiledInput>,
    pub toon: Option<ToonOverride>,
    pub bake_lighting_into_albedo: bool,
    aovs: std::collections::BTreeMap<String, CompiledInput>,
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-8 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [1.0, 0.0, 0.0]
    }
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let span = edge1 - edge0;
    if span.abs() < 1e-8 {
        return if x >= edge0 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn resolve_coord(
    coord: &Option<CompiledInput>,
    space: CoordSpace,
    sample: &SurfaceSample,
    regs: &[ParamValue],
) -> [f32; 3] {
    if let Some(c) = coord {
        return c.eval(regs).as_vec3();
    }
    match space {
        CoordSpace::Object3d => sample.position_obj,
        CoordSpace::World3d => sample.position_world,
        CoordSpace::Uv => [sample.uv[0], sample.uv[1], 0.0],
        CoordSpace::Triplanar => {
            let n = sample.normal;
            let ax = n[0].abs();
            let ay = n[1].abs();
            let az = n[2].abs();
            let p = sample.position_obj;
            if ax >= ay && ax >= az {
                [p[1], p[2], p[0]]
            } else if ay >= az {
                [p[0], p[2], p[1]]
            } else {
                p
            }
        }
    }
}

fn dist_point_to_seg_2d(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let bax = bx - ax;
    let bay = by - ay;
    let d2 = (bax * bax + bay * bay).max(1e-10);
    let t = (((px - ax) * bax + (py - ay) * bay) / d2).clamp(0.0, 1.0);
    (px - (ax + bax * t)).hypot(py - (ay + bay * t))
}

fn dist_to_polygon_2d(px: f32, py: f32, pts: &[[f32; 2]]) -> f32 {
    let mut inside = false;
    let mut min_d = f32::INFINITY;
    let n = pts.len();
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        min_d = min_d.min(dist_point_to_seg_2d(px, py, a[0], a[1], b[0], b[1]));
        let cond = (a[1] > py) != (b[1] > py);
        if cond {
            let x_int = a[0] + (py - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if px < x_int {
                inside = !inside;
            }
        }
    }
    if inside {
        -min_d
    } else {
        min_d
    }
}

fn dist_to_bezier_2d(px: f32, py: f32, p0: [f32; 2], p1: [f32; 2], p2: [f32; 2]) -> f32 {
    let mut min_d = f32::INFINITY;
    let steps = 12usize;
    let eval_b = |t: f32| -> [f32; 2] {
        let u = 1.0 - t;
        [
            u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0],
            u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1],
        ]
    };
    let mut prev = p0;
    for i in 1..=steps {
        let curr = eval_b(i as f32 / steps as f32);
        min_d = min_d.min(dist_point_to_seg_2d(
            px, py, prev[0], prev[1], curr[0], curr[1],
        ));
        prev = curr;
    }
    min_d
}

fn eval_sdf_distance(shape: &SdfShape, x: f32, y: f32) -> f32 {
    match shape {
        SdfShape::Circle { center, radius } => (x - center[0]).hypot(y - center[1]) - *radius,
        SdfShape::Segment { a, b, radius } => {
            dist_point_to_seg_2d(x, y, a[0], a[1], b[0], b[1]) - *radius
        }
        SdfShape::Box {
            center,
            half_extents,
            round,
        } => {
            let dx = (x - center[0]).abs() - half_extents[0] + *round;
            let dy = (y - center[1]).abs() - half_extents[1] + *round;
            dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - *round
        }
        SdfShape::Polygon { points } => dist_to_polygon_2d(x, y, points),
        SdfShape::Bezier { p0, p1, p2, width } => dist_to_bezier_2d(x, y, *p0, *p1, *p2) - *width,
    }
}

#[path = "evaluator_ops.rs"]
mod evaluator_ops;
use self::evaluator_ops::eval_op;

#[path = "evaluator_compile.rs"]
mod evaluator_compile;
