//! Deterministic compiled evaluator for `MaterialGraph` IR (`evaluator.rs`).
//!
//! Evaluates nodes against a full geometry-aware `SurfaceSample` context
//! (3D object/world position, normal, tangent frame, curvature, AO, geodesic boundary distance,
//! convex edge wear, and mesh tags) rather than an isolated 2D UV square.

use crate::ir::{
    validate_graph, AttrKind, CellMode, CoordSpace, MaterialGraph, NodeInput, NodeOp, NoiseKind,
    ParamValue, RepeatMode, SdfFrame, SdfShape, ToonOverride,
};
use crate::noise3d::{
    brick_2d, fbm_3d, gabor_2d, triplanar_sample_scalar, wave_3d, worley_3d,
};
use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::{PI, TAU};

/// Geometry-aware surface sample passed to [`CompiledGraph::evaluate`].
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
    /// K-MAT12 view direction from the surface point toward the camera.
    pub incoming: [f32; 3],
    /// K-MAT12 camera world position (for Camera Data ray length/depth).
    pub camera_pos: [f32; 3],
    /// K-MAT12 front/back facing flag (Geometry Backfacing, Fresnel eta sign).
    pub backfacing: bool,
    /// Linear vertex/color attribute color (`MAT-08`, default `[1.0; 4]`).
    pub vertex_color: [f32; 4],
    /// Object-space bounding box min/max for normalized `Generated` coordinates (`MAT-07`).
    pub bbox_min: [f32; 3],
    pub bbox_max: [f32; 3],
    /// Triangle barycentric coordinates for `Wireframe` node evaluation (`MAT-07`).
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

/// Linear-space physical surface output produced at a single surface sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvalResult {
    pub base_color: [f32; 3],
    pub roughness: f32,
    pub metallic: f32,
    pub height: f32,
    pub ao: f32,
    pub emissive: [f32; 3],
    pub opacity: f32,
    /// World/shading normal override (`MAT-08`), `None` when derived only from height derivatives.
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
    // K-MAT14 full Blender math/vector/color catalog.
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
    // K-MAT12/13/14 remainder.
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
    // K-MAT9/10/11/16/20 closures and world/light nodes (bake semantics:
    // closure color passthrough + emission; see shader_math docs).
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

/// Flattened, validated, cycle-free graph ready for fast repeated texel evaluation.
#[derive(Debug, Clone)]
pub struct CompiledGraph {
    ops: Vec<CompiledOp>,
    /// Indices into `ops` reachable backward from `out_height` (skips color-only nodes during normal taps).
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
    /// K-MAT20 custom AOVs by name (from OutputAov nodes + outputs.aovs).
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

fn eval_op(
    op: &CompiledOp,
    sample: &SurfaceSample,
    regs: &[ParamValue],
    tap: Option<&dyn Fn(usize, &SurfaceSample) -> f32>,
) -> ParamValue {
    match op {
        CompiledOp::Const(v) => *v,
        CompiledOp::Attr { attr, tag } => match attr {
            AttrKind::Position => ParamValue::Vec3(sample.position_obj),
            AttrKind::Normal => ParamValue::Vec3(sample.normal),
            AttrKind::Uv => ParamValue::Vec3([sample.uv[0], sample.uv[1], 0.0]),
            AttrKind::AxisHeight => ParamValue::Scalar(sample.axis_height),
            AttrKind::BoundaryDist => ParamValue::Scalar(sample.boundary_dist),
            AttrKind::Curvature => ParamValue::Scalar(sample.curvature),
            AttrKind::Ao => ParamValue::Scalar(sample.ao),
            AttrKind::EdgeWear => ParamValue::Scalar(sample.edge_wear),
            AttrKind::TagMask => {
                let hit = tag
                    .as_ref()
                    .map(|t| sample.tags.contains(t))
                    .unwrap_or(false);
                ParamValue::Scalar(if hit { 1.0 } else { 0.0 })
            }
            AttrKind::BentNormal => ParamValue::Vec3(sample.bent_normal),
            AttrKind::Thickness => ParamValue::Scalar(sample.thickness),
            AttrKind::WorldNormal => ParamValue::Vec3(sample.normal),
            AttrKind::MatId => ParamValue::Scalar(sample.mat_id as f32),
        },
        CompiledOp::Noise {
            kind,
            scale,
            octaves,
            seed,
            space,
            coord,
        } => {
            let eval_kind = |px: f32, py: f32, pz: f32| match kind {
                NoiseKind::Value => fbm_3d(0, px, py, pz, *octaves, *seed),
                NoiseKind::Perlin => fbm_3d(1, px, py, pz, *octaves, *seed),
                NoiseKind::Ridged => fbm_3d(2, px, py, pz, *octaves, *seed),
                NoiseKind::Multifractal => fbm_3d(3, px, py, pz, *octaves, *seed),
                NoiseKind::HeteroTerrain => fbm_3d(4, px, py, pz, *octaves, *seed),
                NoiseKind::Worley => worley_3d(px, py, pz, 1.0, *seed).0.clamp(0.0, 1.0),
                NoiseKind::Wave => wave_3d(px, py, pz, 2.5, *octaves, *seed),
                NoiseKind::Gabor => gabor_2d(px, py, 0.45, 1.2, *seed),
                NoiseKind::Brick => brick_2d(px, py, 0.08, *seed),
            };
            let val = if *space == CoordSpace::Triplanar && coord.is_none() {
                let p = sample.position_obj;
                triplanar_sample_scalar(
                    [p[0] * *scale, p[1] * *scale, p[2] * *scale],
                    sample.normal,
                    4.0,
                    eval_kind,
                )
            } else {
                let c = resolve_coord(coord, *space, sample, regs);
                eval_kind(c[0] * *scale, c[1] * *scale, c[2] * *scale)
            };
            ParamValue::Scalar(val)
        }
        CompiledOp::Warp {
            coord,
            offset,
            strength,
            space,
        } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let o = offset.eval(regs).as_vec3();
            ParamValue::Vec3([
                c[0] + (o[0] - 0.5) * *strength,
                c[1] + (o[1] - 0.5) * *strength,
                c[2] + (o[2] - 0.5) * *strength,
            ])
        }
        CompiledOp::Gradient { input, stops, interp } => {
            let t = input.eval(regs).as_scalar().clamp(0.0, 1.0);
            if t <= stops[0].0 {
                return ParamValue::Vec3(stops[0].1);
            }
            for (wi, w) in stops.windows(2).enumerate() {
                let (p0, c0) = w[0];
                let (p1, c1) = w[1];
                if t <= p1 {
                    let f = ((t - p0) / (p1 - p0).max(1e-6)).clamp(0.0, 1.0);
                    // K-MAT14 ColorRamp interpolation between stops.
                    let col = match interp {
                        crate::core::graph::ir::RampInterp::Linear => [
                            c0[0] + (c1[0] - c0[0]) * f,
                            c0[1] + (c1[1] - c0[1]) * f,
                            c0[2] + (c1[2] - c0[2]) * f,
                        ],
                        crate::core::graph::ir::RampInterp::Constant => c0,
                        crate::core::graph::ir::RampInterp::Ease => {
                            let e = f * f * (3.0 - 2.0 * f);
                            [
                                c0[0] + (c1[0] - c0[0]) * e,
                                c0[1] + (c1[1] - c0[1]) * e,
                                c0[2] + (c1[2] - c0[2]) * e,
                            ]
                        }
                        crate::core::graph::ir::RampInterp::Cardinal => {
                            // Catmull-Rom spline through stops (endpoint
                            // duplication), tension 0.5 — Blender "Cardinal".
                            let n = stops.len();
                            let pm = stops[wi.saturating_sub(1)];
                            let p2 = stops[(wi + 2).min(n - 1)];
                            let cardinal = |cm: [f32; 3], c0v: [f32; 3], c1v: [f32; 3], cp: [f32; 3]| {
                                let f2 = f * f;
                                let f3 = f2 * f;
                                [
                                    0.0,
                                    1.0,
                                    2.0,
                                ]
                                .iter()
                                .zip([0, 1, 2])
                                .map(|(_, k)| {
                                    0.5 * ((2.0 * c0v[k])
                                        + (-cm[k] + c1v[k]) * f
                                        + (2.0 * cm[k] - 5.0 * c0v[k] + 4.0 * c1v[k] - cp[k]) * f2
                                        + (-cm[k] + 3.0 * c0v[k] - 3.0 * c1v[k] + cp[k]) * f3)
                                })
                                .collect::<Vec<_>>()
                                .try_into()
                                .unwrap()
                            };
                            cardinal(pm.1, c0, c1, p2.1)
                        }
                        crate::core::graph::ir::RampInterp::BSpline => {
                            // Uniform B-spline segment (does not pass through
                            // interior stops) with duplicated endpoints.
                            let n = stops.len();
                            let pm = stops[wi.saturating_sub(1)].1;
                            let p2 = stops[(wi + 2).min(n - 1)].1;
                            let f2 = f * f;
                            let f3 = f2 * f;
                            let w0 = (1.0 - f).powi(3) / 6.0;
                            let w1 = (3.0 * f3 - 6.0 * f2 + 4.0) / 6.0;
                            let w2 = (-3.0 * f3 + 3.0 * f2 + 3.0 * f + 1.0) / 6.0;
                            let w3 = f3 / 6.0;
                            [
                                pm[0] * w0 + c0[0] * w1 + c1[0] * w2 + p2[0] * w3,
                                pm[1] * w0 + c0[1] * w1 + c1[1] * w2 + p2[1] * w3,
                                pm[2] * w0 + c0[2] * w1 + c1[2] * w2 + p2[2] * w3,
                            ]
                        }
                    };
                    return ParamValue::Vec3(col);
                }
            }
            ParamValue::Vec3(stops[stops.len() - 1].1)
        }
        CompiledOp::Stretch {
            coord,
            axis,
            factor,
            space,
        } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let a = normalize3(*axis);
            let proj = dot3(c, a);
            let delta = proj * (*factor - 1.0);
            ParamValue::Vec3([
                c[0] + a[0] * delta,
                c[1] + a[1] * delta,
                c[2] + a[2] * delta,
            ])
        }
        CompiledOp::Stripes {
            coord,
            axis,
            freq,
            duty,
            softness,
            space,
        } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let a = normalize3(*axis);
            let phase = (dot3(c, a) * *freq).rem_euclid(1.0);
            let s = (*softness).clamp(0.002, 0.45);
            let d = (*duty).clamp(0.02, 0.98);
            let on = smoothstep(0.0, s, phase) * (1.0 - smoothstep((d - s).max(0.0), d, phase));
            ParamValue::Scalar(on.clamp(0.0, 1.0))
        }
        CompiledOp::Weave {
            coord,
            freq_u,
            freq_v,
            ratio,
            depth,
            space,
        } => {
            let c = resolve_coord(coord, *space, sample, regs);
            // Project 3D position onto two orthogonal axes in world/object tangent space (seam-free)
            let p_u = c[0] + c[1] * std::f32::consts::FRAC_1_SQRT_2;
            let p_v = c[2] + c[1] * std::f32::consts::FRAC_1_SQRT_2 - c[0] * 0.25;
            let s_u = (p_u * *freq_u * TAU).sin();
            let s_v = (p_v * *freq_v * TAU).sin();
            let r = (*ratio).clamp(0.0, 1.0);
            let w = (s_u * r + s_v * (1.0 - r)) * 0.5 * (*depth) + 0.5;
            ParamValue::Scalar(w.clamp(0.0, 1.0))
        }
        CompiledOp::Cells {
            coord,
            scale,
            jitter,
            seed,
            mode,
            smoothness,
            space,
        } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let (x, y, z) = (c[0] * *scale, c[1] * *scale, c[2] * *scale);
            // Legacy modes keep their preset-tuned inverted semantics;
            // K-MAT13 modes return raw Blender distances/radii.
            let v = match mode {
                CellMode::F1 | CellMode::F2MinusF1 | CellMode::CellId => {
                    let (f1, f2_f1, cid) = worley_3d(x, y, z, *jitter, *seed);
                    match mode {
                        CellMode::F1 => (1.0 - f1).clamp(0.0, 1.0),
                        CellMode::F2MinusF1 => 1.0 - (f2_f1 * 4.0).clamp(0.0, 1.0),
                        _ => cid,
                    }
                }
                CellMode::SmoothF1 => crate::core::synthesis::noise3d::voronoi_smooth_f1_3d(
                    x,
                    y,
                    z,
                    *jitter,
                    (*smoothness * 0.5).clamp(0.0, 0.5),
                    *seed,
                ),
                CellMode::DistanceToEdge => crate::core::synthesis::noise3d::voronoi_distance_to_edge_3d(
                    x, y, z, *jitter, *seed,
                ),
                CellMode::NSphereRadius => crate::core::synthesis::noise3d::voronoi_n_sphere_radius_3d(
                    x, y, z, *jitter, *seed,
                ),
            };
            ParamValue::Scalar(v)
        }
        CompiledOp::Sdf {
            shape,
            frame,
            feather,
            fill,
            background,
        } => {
            let (x, y, side_mask) = match frame {
                SdfFrame::Uv { origin, scale } => (
                    (sample.uv[0] - origin[0]) / scale[0].max(1e-4),
                    (sample.uv[1] - origin[1]) / scale[1].max(1e-4),
                    1.0f32,
                ),
                SdfFrame::Anchored {
                    point,
                    up,
                    normal,
                    scale,
                    ..
                } => {
                    let up_n = normalize3(*up);
                    let fwd = normalize3(normal.unwrap_or([0.0, -1.0, 0.0]));
                    let right = normalize3(cross3(fwd, up_n));
                    let ortho_up = normalize3(cross3(right, fwd));
                    let rel = [
                        sample.position_obj[0] - point[0],
                        sample.position_obj[1] - point[1],
                        sample.position_obj[2] - point[2],
                    ];
                    let max_s = scale[0].max(scale[1]).max(1e-4);
                    let depth = dot3(rel, fwd) / max_s;
                    let sm = smoothstep(-1.15, -0.55, depth);
                    (
                        dot3(rel, right) / scale[0].max(1e-4),
                        -dot3(rel, ortho_up) / scale[1].max(1e-4),
                        sm,
                    )
                }
            };
            let dist = eval_sdf_distance(shape, x, y);
            let f = (*feather).max(1e-4);
            let mask = (1.0 - smoothstep(-f * 0.5, f * 0.5, dist)) * side_mask;
            let fg = fill.eval(regs).as_vec3();
            let bg = background
                .as_ref()
                .map(|b| b.eval(regs).as_vec3())
                .unwrap_or([0.0, 0.0, 0.0]);
            if background.is_some() {
                ParamValue::Vec3([
                    bg[0] + (fg[0] - bg[0]) * mask,
                    bg[1] + (fg[1] - bg[1]) * mask,
                    bg[2] + (fg[2] - bg[2]) * mask,
                ])
            } else {
                ParamValue::Scalar(mask * fill.eval(regs).as_scalar())
            }
        }
        CompiledOp::Repeat {
            coord,
            mode,
            period,
            count,
            space,
        } => {
            let p = (*period).max(1e-5);
            match mode {
                RepeatMode::AlongBoundary => {
                    // Tangential arc-length coordinate around Z/vertical symmetry axis combined with boundary_dist
                    let r = sample.position_obj[0]
                        .hypot(sample.position_obj[1])
                        .max(0.01);
                    let arc = (sample.position_obj[1].atan2(sample.position_obj[0]) + PI) * r;
                    let u = (arc / p).rem_euclid(1.0);
                    let v = (sample.boundary_dist / p).clamp(0.0, 1.0);
                    ParamValue::Vec3([u, v, 0.0])
                }
                RepeatMode::Radial => {
                    let c = resolve_coord(coord, *space, sample, regs);
                    let n = count.unwrap_or(6).max(1) as f32;
                    let ang = (c[1].atan2(c[0]) + PI) / TAU;
                    let u = (ang * n).rem_euclid(1.0);
                    let rad = (c[0].hypot(c[1]) / p).rem_euclid(1.0);
                    ParamValue::Vec3([u, rad, c[2]])
                }
                RepeatMode::Mirror => {
                    let c = resolve_coord(coord, *space, sample, regs);
                    let fold = |x: f32| {
                        let m = (x / p).rem_euclid(2.0);
                        if m > 1.0 {
                            2.0 - m
                        } else {
                            m
                        }
                    };
                    ParamValue::Vec3([fold(c[0]), fold(c[1]), fold(c[2])])
                }
                RepeatMode::Linear => {
                    let c = resolve_coord(coord, *space, sample, regs);
                    ParamValue::Vec3([
                        (c[0] / p).rem_euclid(1.0),
                        (c[1] / p).rem_euclid(1.0),
                        (c[2] / p).rem_euclid(1.0),
                    ])
                }
            }
        }
        CompiledOp::Add { a, b } => {
            let va = a.eval(regs);
            let vb = b.eval(regs);
            match (va, vb) {
                (ParamValue::Scalar(x), ParamValue::Scalar(y)) => ParamValue::Scalar(x + y),
                _ => {
                    let ca = va.as_vec3();
                    let cb = vb.as_vec3();
                    ParamValue::Vec3([ca[0] + cb[0], ca[1] + cb[1], ca[2] + cb[2]])
                }
            }
        }
        CompiledOp::Mul { a, b } => {
            let va = a.eval(regs);
            let vb = b.eval(regs);
            match (va, vb) {
                (ParamValue::Scalar(x), ParamValue::Scalar(y)) => ParamValue::Scalar(x * y),
                _ => {
                    let ca = va.as_vec3();
                    let cb = vb.as_vec3();
                    ParamValue::Vec3([ca[0] * cb[0], ca[1] * cb[1], ca[2] * cb[2]])
                }
            }
        }
        CompiledOp::Mix { a, b, t } => {
            let va = a.eval(regs);
            let vb = b.eval(regs);
            let ft = t.eval(regs).as_scalar().clamp(0.0, 1.0);
            match (va, vb) {
                (ParamValue::Scalar(x), ParamValue::Scalar(y)) => {
                    ParamValue::Scalar(x + (y - x) * ft)
                }
                _ => {
                    let ca = va.as_vec3();
                    let cb = vb.as_vec3();
                    ParamValue::Vec3([
                        ca[0] + (cb[0] - ca[0]) * ft,
                        ca[1] + (cb[1] - ca[1]) * ft,
                        ca[2] + (cb[2] - ca[2]) * ft,
                    ])
                }
            }
        }
        CompiledOp::Remap {
            input,
            in_min,
            in_max,
            out_min,
            out_max,
        } => {
            let v = input.eval(regs).as_scalar();
            let t = ((v - *in_min) / (*in_max - *in_min)).clamp(0.0, 1.0);
            ParamValue::Scalar(*out_min + (*out_max - *out_min) * t)
        }
        CompiledOp::Clamp { input, min, max } => match input.eval(regs) {
            ParamValue::Scalar(v) => ParamValue::Scalar(v.clamp(*min, *max)),
            ParamValue::Vec3(c) => ParamValue::Vec3([
                c[0].clamp(*min, *max),
                c[1].clamp(*min, *max),
                c[2].clamp(*min, *max),
            ]),
        },
        CompiledOp::Smoothstep {
            input,
            edge0,
            edge1,
        } => ParamValue::Scalar(smoothstep(*edge0, *edge1, input.eval(regs).as_scalar())),
        CompiledOp::Pow { input, exp } => {
            let v = input.eval(regs).as_scalar().max(0.0);
            ParamValue::Scalar(v.powf(*exp))
        }
        CompiledOp::Invert { input } => match input.eval(regs) {
            ParamValue::Scalar(v) => ParamValue::Scalar(1.0 - v),
            ParamValue::Vec3(c) => ParamValue::Vec3([1.0 - c[0], 1.0 - c[1], 1.0 - c[2]]),
        },
        CompiledOp::Threshold {
            input,
            cutoff,
            softness,
        } => {
            let v = input.eval(regs).as_scalar();
            if *softness <= 1e-6 {
                ParamValue::Scalar(if v >= *cutoff { 1.0 } else { 0.0 })
            } else {
                ParamValue::Scalar(smoothstep(
                    *cutoff - *softness * 0.5,
                    *cutoff + *softness * 0.5,
                    v,
                ))
            }
        }
        CompiledOp::Over { bottom, top, alpha } => {
            let b = bottom.eval(regs).as_vec3();
            let tp = top.eval(regs).as_vec3();
            let al = alpha.eval(regs).as_scalar().clamp(0.0, 1.0);
            ParamValue::Vec3([
                b[0] + (tp[0] - b[0]) * al,
                b[1] + (tp[1] - b[1]) * al,
                b[2] + (tp[2] - b[2]) * al,
            ])
        }
        CompiledOp::Multiply { a, b, factor } => {
            let ca = a.eval(regs).as_vec3();
            let cb = b.eval(regs).as_vec3();
            let f = (*factor).clamp(0.0, 1.0);
            ParamValue::Vec3([
                ca[0] * (1.0 - f) + (ca[0] * cb[0]) * f,
                ca[1] * (1.0 - f) + (ca[1] * cb[1]) * f,
                ca[2] * (1.0 - f) + (ca[2] * cb[2]) * f,
            ])
        }
        CompiledOp::Screen { a, b, factor } => {
            let ca = a.eval(regs).as_vec3();
            let cb = b.eval(regs).as_vec3();
            let f = (*factor).clamp(0.0, 1.0);
            let s0 = 1.0 - (1.0 - ca[0]) * (1.0 - cb[0]);
            let s1 = 1.0 - (1.0 - ca[1]) * (1.0 - cb[1]);
            let s2 = 1.0 - (1.0 - ca[2]) * (1.0 - cb[2]);
            ParamValue::Vec3([
                ca[0] + (s0 - ca[0]) * f,
                ca[1] + (s1 - ca[1]) * f,
                ca[2] + (s2 - ca[2]) * f,
            ])
        }
        CompiledOp::Overlay { a, b, factor } => {
            let ca = a.eval(regs).as_vec3();
            let cb = b.eval(regs).as_vec3();
            let f = (*factor).clamp(0.0, 1.0);
            let ov = |x: f32, y: f32| {
                if x < 0.5 {
                    2.0 * x * y
                } else {
                    1.0 - 2.0 * (1.0 - x) * (1.0 - y)
                }
            };
            ParamValue::Vec3([
                ca[0] + (ov(ca[0], cb[0]) - ca[0]) * f,
                ca[1] + (ov(ca[1], cb[1]) - ca[1]) * f,
                ca[2] + (ov(ca[2], cb[2]) - ca[2]) * f,
            ])
        }
        CompiledOp::HeightBlend {
            a,
            b,
            height_a,
            height_b,
            contrast,
        } => {
            let ca = a.eval(regs).as_vec3();
            let cb = b.eval(regs).as_vec3();
            let ha = height_a.eval(regs).as_scalar();
            let hb = height_b.eval(regs).as_scalar();
            let t = smoothstep(-contrast.max(1e-4), contrast.max(1e-4), hb - ha);
            ParamValue::Vec3([
                ca[0] + (cb[0] - ca[0]) * t,
                ca[1] + (cb[1] - ca[1]) * t,
                ca[2] + (cb[2] - ca[2]) * t,
            ])
        }
        CompiledOp::Blend { mode, a, b, factor } => {
            let ca = a.eval(regs).as_vec3();
            let cb = b.eval(regs).as_vec3();
            let blended = crate::blend::blend3(*mode, ca, cb);
            ParamValue::Vec3(crate::blend::mix3(ca, blended, factor.clamp(0.0, 1.0)))
        }
        CompiledOp::Levels {
            input,
            in_low,
            in_high,
            gamma,
            out_low,
            out_high,
        } => {
            let v = input.eval(regs).as_scalar();
            let denom = (*in_high - *in_low).max(1e-5);
            let t = ((v - *in_low) / denom).clamp(0.0, 1.0).powf(gamma.max(0.05));
            ParamValue::Scalar((*out_low + (*out_high - *out_low) * t).clamp(0.0, 1.0))
        }
        CompiledOp::WearMask {
            kind,
            level,
            softness,
            noise_amount,
            noise_scale,
            seed,
            invert,
        } => {
            let params = crate::generators::WearParams {
                level: *level,
                softness: *softness,
                noise_amount: *noise_amount,
                noise_scale: *noise_scale,
                seed: *seed,
                invert: *invert,
                ..Default::default()
            };
            let curv_01 = (sample.curvature * 0.5 + 0.5).clamp(0.0, 1.0);
            let inputs = crate::generators::WearInputs {
                curvature: curv_01,
                blurred_curvature: curv_01,
                ao: sample.ao,
                thickness: sample.thickness,
                position: sample.position_obj,
                world_normal: sample.normal,
                uv: sample.uv,
                uv_border_dist: sample.boundary_dist,
                drip_field: 0.0,
            };
            ParamValue::Scalar(crate::generators::evaluate_generator(*kind, &params, &inputs))
        }
        // K-MAT14 full Blender math/vector/color catalog.
        CompiledOp::Math { op, a, b, c, clamp } => {
            let av = a.eval(regs).as_scalar();
            let bv = b.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(0.0);
            let cv = c.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(0.0);
            let mut out = crate::core::graph::shader_math::eval_math(*op, av, bv, cv);
            if *clamp {
                out = out.clamp(0.0, 1.0);
            }
            ParamValue::Scalar(out)
        }
        CompiledOp::VectorMath { op, a, b, c, scale } => {
            let av = a.eval(regs).as_vec3();
            let bv = b.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0; 3]);
            let cv = c.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0; 3]);
            crate::core::graph::shader_math::eval_vector_math(*op, av, bv, cv, *scale)
        }
        CompiledOp::VectorRotate { vector, rotation, angle, mode } => {
            let v = vector.eval(regs).as_vec3();
            let r = rotation.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0; 3]);
            let ang = angle.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(0.0);
            ParamValue::Vec3(crate::core::graph::shader_math::eval_vector_rotate(v, r, ang, *mode))
        }
        CompiledOp::SeparateXyz { input, component } => {
            ParamValue::Scalar(input.eval(regs).as_vec3()[(*component).min(2) as usize])
        }
        CompiledOp::CombineXyz { x, y, z } => ParamValue::Vec3([
            x.eval(regs).as_scalar(),
            y.eval(regs).as_scalar(),
            z.eval(regs).as_scalar(),
        ]),
        CompiledOp::SeparateColor { input, component, mode } => ParamValue::Scalar(
            crate::core::graph::shader_math::separate_color_component(input.eval(regs).as_vec3(), *component, *mode),
        ),
        CompiledOp::CombineColor { a, b, c, mode } => ParamValue::Vec3(
            crate::core::graph::shader_math::combine_color(
                a.eval(regs).as_scalar(),
                b.eval(regs).as_scalar(),
                c.eval(regs).as_scalar(),
                *mode,
            ),
        ),
        CompiledOp::HsvAdjust { input, hue, saturation, value, fac } => {
            let f = fac.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(1.0);
            ParamValue::Vec3(crate::core::graph::shader_math::eval_hsv_adjust(
                input.eval(regs).as_vec3(),
                hue.eval(regs).as_scalar(),
                saturation.eval(regs).as_scalar(),
                value.eval(regs).as_scalar(),
                f,
            ))
        }
        CompiledOp::BrightContrast { input, bright, contrast } => ParamValue::Vec3(
            crate::core::graph::shader_math::eval_bright_contrast(
                input.eval(regs).as_vec3(),
                bright.eval(regs).as_scalar(),
                contrast.eval(regs).as_scalar(),
            ),
        ),
        CompiledOp::Gamma { input, gamma } => ParamValue::Vec3(crate::core::graph::shader_math::eval_gamma(
            input.eval(regs).as_vec3(),
            gamma.eval(regs).as_scalar(),
        )),
        CompiledOp::RgbToBw { input } => {
            ParamValue::Scalar(crate::core::graph::shader_math::eval_rgb_to_bw(input.eval(regs).as_vec3()))
        }
        CompiledOp::MapRange { input, from_min, from_max, to_min, to_max, interp, clamp } => {
            ParamValue::Scalar(crate::core::graph::shader_math::eval_map_range(
                input.eval(regs).as_scalar(),
                *from_min,
                *from_max,
                *to_min,
                *to_max,
                *interp,
                *clamp,
            ))
        }
        CompiledOp::Blackbody { temperature } => ParamValue::Vec3(crate::core::graph::shader_math::eval_blackbody(
            temperature.eval(regs).as_scalar(),
        )),
        CompiledOp::Wavelength { wavelength } => ParamValue::Vec3(crate::core::graph::shader_math::eval_wavelength(
            wavelength.eval(regs).as_scalar(),
        )),
        CompiledOp::MixRotation { a, b, t } => ParamValue::Vec3(crate::core::graph::shader_math::eval_mix_rotation(
            a.eval(regs).as_vec3(),
            b.eval(regs).as_vec3(),
            t.eval(regs).as_scalar(),
        )),
        // K-MAT12 runtime inputs.
        CompiledOp::Fresnel { normal, ior } => {
            let n = normal.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal);
            let cosi = dot3(normalize3(sample.incoming), normalize3(n));
            ParamValue::Scalar(crate::core::graph::shader_math::eval_fresnel_node(
                cosi,
                ior.eval(regs).as_scalar(),
                sample.backfacing,
            ))
        }
        CompiledOp::LayerWeight { blend, normal, output } => {
            let n = normal.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal);
            let cosi = dot3(normalize3(sample.incoming), normalize3(n));
            let b = blend.eval(regs).as_scalar();
            ParamValue::Scalar(match output {
                crate::core::graph::ir::LayerWeightOutput::Facing => {
                    crate::core::graph::shader_math::eval_layer_weight_facing(cosi, b)
                }
                crate::core::graph::ir::LayerWeightOutput::Fresnel => {
                    crate::core::graph::shader_math::eval_layer_weight_fresnel(cosi, b, sample.backfacing)
                }
            })
        }
        CompiledOp::GeometryInfo { output } => {
            use crate::core::graph::ir::GeometryOutput as G;
            match output {
                G::Position => ParamValue::Vec3(sample.position_world),
                G::Normal | G::TrueNormal => ParamValue::Vec3(sample.normal),
                G::Incoming => ParamValue::Vec3(sample.incoming),
                G::Parametric => ParamValue::Vec3([sample.uv[0], sample.uv[1], 0.0]),
                G::Backfacing => ParamValue::Scalar(if sample.backfacing { 1.0 } else { 0.0 }),
                G::Pointiness => ParamValue::Scalar((sample.curvature * 0.5 + 0.5).clamp(0.0, 1.0)),
            }
        }
        CompiledOp::LightPathInfo { output } => {
            use crate::core::graph::ir::LightPathOutput as L;
            // Bake context evaluates a single camera ray (documented).
            ParamValue::Scalar(match output {
                L::IsCameraRay => 1.0,
                L::RayLength | L::RayDepth => 0.0,
                _ => 0.0,
            })
        }
        CompiledOp::ObjectInfo { output } => {
            use crate::core::graph::ir::ObjectInfoOutput as O;
            match output {
                O::Location => ParamValue::Vec3(sample.position_world),
                O::Color => ParamValue::Vec3([1.0, 1.0, 1.0]),
                O::Alpha => ParamValue::Scalar(1.0),
                O::Index => ParamValue::Scalar(sample.mat_id as f32),
                O::Random => ParamValue::Scalar(crate::core::synthesis::noise3d::hash3_f32(
                    sample.mat_id as i32,
                    0,
                    0,
                    101,
                )),
            }
        }
        CompiledOp::CameraData { output } => {
            use crate::core::graph::ir::CameraOutput as C;
            match output {
                C::ViewVector => ParamValue::Vec3(normalize3(sample.incoming)),
                C::ViewZDepth => ParamValue::Scalar(dot3(
                    [
                        sample.camera_pos[0] - sample.position_world[0],
                        sample.camera_pos[1] - sample.position_world[1],
                        sample.camera_pos[2] - sample.position_world[2],
                    ],
                    normalize3(sample.incoming),
                )),
                C::ViewDistance => ParamValue::Scalar(
                    ((sample.camera_pos[0] - sample.position_world[0]).powi(2)
                        + (sample.camera_pos[1] - sample.position_world[1]).powi(2)
                        + (sample.camera_pos[2] - sample.position_world[2]).powi(2))
                    .sqrt(),
                ),
            }
        }
        CompiledOp::TextureCoordinate { output } => {
            use crate::core::graph::ir::TexCoordOutput as T;
            match output {
                T::Generated => {
                    let norm_axis = |k: usize| -> f32 {
                        let span = sample.bbox_max[k] - sample.bbox_min[k];
                        if span.abs() > 1e-6 {
                            (sample.position_obj[k] - sample.bbox_min[k]) / span
                        } else {
                            0.5
                        }
                    };
                    ParamValue::Vec3([norm_axis(0), norm_axis(1), norm_axis(2)])
                }
                T::Object => ParamValue::Vec3(sample.position_obj),
                T::Normal => ParamValue::Vec3(sample.normal),
                T::Uv | T::Window => ParamValue::Vec3([sample.uv[0], sample.uv[1], 0.0]),
                T::Camera => ParamValue::Vec3(sample.position_world),
                T::Reflection => {
                    let v = normalize3(sample.incoming);
                    let n = normalize3(sample.normal);
                    let d = dot3(n, v);
                    ParamValue::Vec3([
                        v[0] - 2.0 * d * n[0],
                        v[1] - 2.0 * d * n[1],
                        v[2] - 2.0 * d * n[2],
                    ])
                }
            }
        }
        CompiledOp::TangentRadial { axis, uv_map_tangent } => {
            if *uv_map_tangent {
                ParamValue::Vec3(normalize3(sample.tangent))
            } else {
                ParamValue::Vec3(crate::core::graph::shader_math::eval_radial_tangent(
                    *axis,
                    sample.position_obj,
                    sample.tangent,
                ))
            }
        }
        CompiledOp::Attribute { attr } => {
            // Delegates to the Attr evaluation by constructing a temp op is
            // overkill; replicate the scalar/vec3 mapping used by AttrKind.
            match attr {
                AttrKind::Position => ParamValue::Vec3(sample.position_obj),
                AttrKind::Normal => ParamValue::Vec3(sample.normal),
                AttrKind::Uv => ParamValue::Vec3([sample.uv[0], sample.uv[1], 0.0]),
                AttrKind::AxisHeight => ParamValue::Scalar(sample.axis_height),
                AttrKind::BoundaryDist => ParamValue::Scalar(sample.boundary_dist),
                AttrKind::Curvature => ParamValue::Scalar(sample.curvature),
                AttrKind::Ao => ParamValue::Scalar(sample.ao),
                AttrKind::EdgeWear => ParamValue::Scalar(sample.edge_wear),
                AttrKind::TagMask => ParamValue::Scalar(0.0),
                AttrKind::BentNormal => ParamValue::Vec3(sample.bent_normal),
                AttrKind::Thickness => ParamValue::Scalar(sample.thickness),
                AttrKind::WorldNormal => ParamValue::Vec3(sample.normal),
                AttrKind::MatId => ParamValue::Scalar(sample.mat_id as f32),
            }
        }
        CompiledOp::AmbientOcclusion => ParamValue::Scalar(sample.ao.clamp(0.0, 1.0)),
        CompiledOp::Wireframe { size_in_pixels } => {
            let bmin = sample.barycentric[0]
                .min(sample.barycentric[1])
                .min(sample.barycentric[2]);
            let thresh = (size_in_pixels.max(0.0) * 0.02).clamp(0.0, 0.45);
            ParamValue::Scalar(if bmin < thresh { 1.0 } else { 0.0 })
        }
        CompiledOp::HairInfo { output } => {
            use crate::core::graph::ir::HairInfoOutput as H;
            match output {
                H::IsStrand | H::Intercept | H::Length | H::Thickness => ParamValue::Scalar(0.0),
                H::TangentNormal => ParamValue::Vec3(sample.normal),
                H::Random => ParamValue::Scalar(crate::core::synthesis::noise3d::hash3_f32(
                    sample.position_obj[0].floor() as i32,
                    sample.position_obj[1].floor() as i32,
                    sample.position_obj[2].floor() as i32,
                    77,
                )),
            }
        }
        CompiledOp::ParticleInfo { output } => {
            use crate::core::graph::ir::ParticleInfoOutput as P;
            match output {
                P::Index => ParamValue::Scalar(sample.mat_id as f32),
                P::Random => ParamValue::Scalar(crate::core::synthesis::noise3d::hash3_f32(
                    sample.mat_id as i32,
                    sample.position_obj[0].floor() as i32,
                    sample.position_obj[1].floor() as i32,
                    131,
                )),
                P::Age | P::Lifetime => ParamValue::Scalar(0.0),
                P::Size => ParamValue::Scalar(1.0),
                P::Location => ParamValue::Vec3(sample.position_world),
                P::Velocity | P::AngularVelocity => ParamValue::Vec3([0.0, 0.0, 0.0]),
            }
        }
        CompiledOp::PointInfo { output } => {
            use crate::core::graph::ir::PointInfoOutput as P;
            match output {
                P::Position => ParamValue::Vec3(sample.position_world),
                P::Radius => ParamValue::Scalar(0.05),
                P::Random => ParamValue::Scalar(crate::core::synthesis::noise3d::hash3_f32(
                    sample.position_obj[0].floor() as i32,
                    sample.position_obj[1].floor() as i32,
                    sample.position_obj[2].floor() as i32,
                    157,
                )),
            }
        }
        CompiledOp::UvAlongStroke { use_tips } => {
            let v = if *use_tips {
                sample.boundary_dist.clamp(0.0, 1.0)
            } else {
                sample.uv[1]
            };
            ParamValue::Vec3([sample.uv[0], v, 0.0])
        }
        CompiledOp::Squeeze { value, width, center } => {
            let v = value.eval(regs).as_scalar();
            let w = width.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(1.0);
            let c = center.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(0.0);
            let e = (-(v - c) * w).clamp(-40.0, 40.0).exp();
            ParamValue::Scalar(1.0 / (1.0 + e))
        }
        CompiledOp::RadialTiling { coord, sides, roundness, normalize, space } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let n = sides.max(1.0).round();
            let r = (c[0] * c[0] + c[1] * c[1]).sqrt();
            let theta = c[1].atan2(c[0]);
            let sector = std::f32::consts::TAU / n;
            let local_a = ((theta + sector * 0.5).rem_euclid(sector)) - sector * 0.5;
            let poly_r = (sector * 0.5).cos() / local_a.cos().max(1e-5);
            let eff_r = r / (1.0 + (poly_r - 1.0) * (1.0 - roundness.clamp(0.0, 1.0)));
            let seg_id = ((theta + std::f32::consts::PI) / sector).floor();
            let u = if *normalize {
                (local_a / (sector * 0.5)) * 0.5 + 0.5
            } else {
                local_a
            };
            ParamValue::Vec3([u.clamp(0.0, 1.0), eff_r, seg_id / n])
        }
        // K-MAT13 textures.
        CompiledOp::GradientTexture { coord, kind, space } => {
            let c = resolve_coord(coord, *space, sample, regs);
            ParamValue::Scalar(crate::core::graph::shader_math::eval_gradient_texture(*kind, c))
        }
        CompiledOp::WhiteNoise { coord, seed, space } => {
            let c = resolve_coord(coord, *space, sample, regs);
            ParamValue::Scalar(crate::core::graph::shader_math::eval_white_noise(c, *seed))
        }
        CompiledOp::MagicTexture { coord, scale, distortion, depth, space } => {
            let c = resolve_coord(coord, *space, sample, regs);
            ParamValue::Vec3(crate::core::graph::shader_math::eval_magic_texture(c, *scale, *distortion, *depth))
        }
        CompiledOp::Noise4d { perlin, scale, octaves, seed, w, coord, space } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let wv = w.eval(regs).as_scalar();
            let oct = (*octaves).clamp(1, 8);
            let (mut amp, mut freq, mut sum, mut norm) = (0.5f32, *scale, 0.0f32, 0.0f32);
            for _ in 0..oct {
                let v = if *perlin {
                    crate::core::synthesis::noise3d::perlin_noise_4d(
                        c[0] * freq, c[1] * freq, c[2] * freq, wv * freq, *seed,
                    )
                } else {
                    crate::core::synthesis::noise3d::value_noise_4d(
                        c[0] * freq, c[1] * freq, c[2] * freq, wv * freq, *seed,
                    )
                };
                sum += (v - 0.5) * 2.0 * amp;
                norm += amp;
                amp *= 0.5;
                freq *= 2.0;
            }
            ParamValue::Scalar((0.5 + 0.5 * (sum / norm.max(1e-6))).clamp(0.0, 1.0))
        }
        CompiledOp::ImageTexture { image, coord, space } => {
            use crate::core::graph::ir::ImageProjection as P;
            let c = resolve_coord(coord, *space, sample, regs);
            if image.projection == P::Box && image.blend > 1e-4 {
                let n = sample.normal.map(|v| v.abs());
                let exp = 1.0 + 7.0 * (1.0 - image.blend.clamp(0.0, 1.0));
                let wx = n[0].powf(exp);
                let wy = n[1].powf(exp);
                let wz = n[2].powf(exp);
                let wsum = (wx + wy + wz).max(1e-6);
                let cx = crate::core::graph::shader_math::sample_image_texture(image, [c[1], c[2]]).unwrap_or([0.0; 3]);
                let cy = crate::core::graph::shader_math::sample_image_texture(image, [c[0], c[2]]).unwrap_or([0.0; 3]);
                let cz = crate::core::graph::shader_math::sample_image_texture(image, [c[0], c[1]]).unwrap_or([0.0; 3]);
                ParamValue::Vec3([
                    (cx[0] * wx + cy[0] * wy + cz[0] * wz) / wsum,
                    (cx[1] * wx + cy[1] * wy + cz[1] * wz) / wsum,
                    (cx[2] * wx + cy[2] * wy + cz[2] * wz) / wsum,
                ])
            } else {
                let mut uv = match image.projection {
                    P::Flat => [c[0], c[1]],
                    P::Box => {
                        let n = sample.normal.map(|v| v.abs());
                        if n[0] >= n[1] && n[0] >= n[2] {
                            [c[1], c[2]]
                        } else if n[1] >= n[2] {
                            [c[0], c[2]]
                        } else {
                            [c[0], c[1]]
                        }
                    }
                    P::Sphere | P::Tube => crate::core::graph::shader_math::image_projection_uv(image.projection, c),
                };
                if image.projection == P::Flat && *space == CoordSpace::Object3d {
                    uv = [c[0], c[1]];
                }
                match crate::core::graph::shader_math::sample_image_texture(image, uv) {
                    Some(col) => ParamValue::Vec3(col),
                    None => ParamValue::Vec3([0.0; 3]),
                }
            }
        }
        CompiledOp::EnvironmentTexture { image, coord, projection, space } => {
            use crate::core::graph::ir::EnvProjection as EP;
            let raw = match coord {
                Some(c) => c.eval(regs).as_vec3(),
                None => match space {
                    CoordSpace::Uv => [sample.uv[0], sample.uv[1], 0.0],
                    _ => sample.incoming,
                },
            };
            let dir = normalize3(raw);
            let uv = match projection {
                EP::Equirectangular => {
                    let u = -dir[1].atan2(dir[0]) / std::f32::consts::TAU + 0.5;
                    let v = dir[2].atan2((dir[0] * dir[0] + dir[1] * dir[1]).sqrt()) / std::f32::consts::PI + 0.5;
                    [u, v]
                }
                EP::MirrorBall => {
                    let mut d = dir;
                    d[1] -= 1.0;
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    if len <= 1e-12 {
                        [0.5, 0.5]
                    } else {
                        let inv_r = 0.5 * (2.0 * (-d[1] / len).clamp(-1.0, 1.0).acos()) / std::f32::consts::PI;
                        let r2 = (d[0] * d[0] + d[2] * d[2]).sqrt();
                        let scale = if r2 > 1e-12 { inv_r / r2 } else { 0.0 };
                        [0.5 + d[0] * scale, 0.5 + d[2] * scale]
                    }
                }
            };
            match crate::core::graph::shader_math::sample_image_texture(image, uv) {
                Some(col) => ParamValue::Vec3(col),
                None => ParamValue::Vec3([0.0; 3]),
            }
        }
        // K-MAT14 curves + perturbation.
        CompiledOp::FloatCurve { input, points } => ParamValue::Scalar(
            crate::core::graph::shader_math::eval_curve_1d(points, input.eval(regs).as_scalar()),
        ),
        CompiledOp::RgbCurves { input, curves } => {
            let c = input.eval(regs).as_vec3();
            ParamValue::Vec3([
                crate::core::graph::shader_math::eval_curve_1d(&curves[0], c[0]),
                crate::core::graph::shader_math::eval_curve_1d(&curves[1], c[1]),
                crate::core::graph::shader_math::eval_curve_1d(&curves[2], c[2]),
            ])
        }
        CompiledOp::VectorCurves { input, curves } => {
            let c = input.eval(regs).as_vec3();
            ParamValue::Vec3([
                crate::core::graph::shader_math::eval_curve_1d(&curves[0], c[0]),
                crate::core::graph::shader_math::eval_curve_1d(&curves[1], c[1]),
                crate::core::graph::shader_math::eval_curve_1d(&curves[2], c[2]),
            ])
        }
        CompiledOp::Bump { height, strength, distance, normal } => {
            let n_in = normalize3(
                normal.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal),
            );
            let strength_v = strength.eval(regs).as_scalar();
            let distance_v = distance.eval(regs).as_scalar();
            let slot = match height {
                CompiledInput::Slot(i) => Some(*i),
                _ => None,
            };
            let (gt, gb) = match (tap, slot) {
                (Some(tap_fn), Some(idx)) => {
                    let eps = (distance_v.abs() * 0.01).max(1e-4);
                    let shifted = |dt: [f32; 3], duv: [f32; 2]| {
                        let mut s2 = sample.clone();
                        s2.position_obj = [
                            s2.position_obj[0] + dt[0] * eps,
                            s2.position_obj[1] + dt[1] * eps,
                            s2.position_obj[2] + dt[2] * eps,
                        ];
                        s2.position_world = [
                            s2.position_world[0] + dt[0] * eps,
                            s2.position_world[1] + dt[1] * eps,
                            s2.position_world[2] + dt[2] * eps,
                        ];
                        s2.uv = [s2.uv[0] + duv[0] * eps, s2.uv[1] + duv[1] * eps];
                        s2
                    };
                    let h0 = tap_fn(idx, sample);
                    let ht = tap_fn(idx, &shifted(sample.tangent, [1.0, 0.0]));
                    let hb = tap_fn(idx, &shifted(sample.bitangent, [0.0, 1.0]));
                    ((ht - h0) / eps, (hb - h0) / eps)
                }
                _ => (height.eval(regs).as_scalar() * 0.0, 0.0),
            };
            ParamValue::Vec3(crate::core::graph::shader_math::bump_perturb(
                n_in,
                normalize3(sample.tangent),
                normalize3(sample.bitangent),
                gt,
                gb,
                strength_v,
                distance_v,
            ))
        }
        CompiledOp::NormalMap { color, strength, normal, space } => {
            let n_in = normal.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal);
            ParamValue::Vec3(crate::core::graph::shader_math::normal_map_transform(
                color.eval(regs).as_vec3(),
                strength.eval(regs).as_scalar(),
                normalize3(sample.tangent),
                normalize3(sample.bitangent),
                normalize3(n_in),
                *space,
            ))
        }
        // Bake-time geometric proxy (bent_normal weighted by edge_wear/curvature;
        // does not perform multi-ray `samples` BVH integration). GPU WGSL rejects this op.
        CompiledOp::Bevel { radius, normal } => {
            let n_in = normalize3(
                normal.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal),
            );
            let bent = normalize3(sample.bent_normal);
            let r = radius.eval(regs).as_scalar().max(0.0);
            let w = (r * sample.edge_wear.max(sample.curvature.abs())).clamp(0.0, 1.0);
            let blended = [
                n_in[0] + (bent[0] - n_in[0]) * w,
                n_in[1] + (bent[1] - n_in[1]) * w,
                n_in[2] + (bent[2] - n_in[2]) * w,
            ];
            let len_sq = blended[0] * blended[0] + blended[1] * blended[1] + blended[2] * blended[2];
            ParamValue::Vec3(if len_sq > 1e-12 { normalize3(blended) } else { n_in })
        }
        CompiledOp::VectorTransform { vector, kind, convert_from, convert_to } => {
            use crate::core::graph::ir::{TransformSpace as S, VectorTransformKind as K};
            let mut v = vector.eval(regs).as_vec3();
            if *convert_from != *convert_to {
                let offset = [
                    sample.position_world[0] - sample.position_obj[0],
                    sample.position_world[1] - sample.position_obj[1],
                    sample.position_world[2] - sample.position_obj[2],
                ];
                let cam_fwd = normalize3(sample.incoming);
                let up_hint = if cam_fwd[2].abs() > 0.99 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
                let cam_right = normalize3([
                    up_hint[1] * cam_fwd[2] - up_hint[2] * cam_fwd[1],
                    up_hint[2] * cam_fwd[0] - up_hint[0] * cam_fwd[2],
                    up_hint[0] * cam_fwd[1] - up_hint[1] * cam_fwd[0],
                ]);
                let cam_up = normalize3([
                    cam_fwd[1] * cam_right[2] - cam_fwd[2] * cam_right[1],
                    cam_fwd[2] * cam_right[0] - cam_fwd[0] * cam_right[2],
                    cam_fwd[0] * cam_right[1] - cam_fwd[1] * cam_right[0],
                ]);
                // Convert `convert_from` -> World
                let mut w = match convert_from {
                    S::World => v,
                    S::Object => {
                        if *kind == K::Point {
                            [v[0] + offset[0], v[1] + offset[1], v[2] + offset[2]]
                        } else {
                            v
                        }
                    }
                    S::Camera => {
                        let dir = [
                            cam_right[0] * v[0] + cam_up[0] * v[1] - cam_fwd[0] * v[2],
                            cam_right[1] * v[0] + cam_up[1] * v[1] - cam_fwd[1] * v[2],
                            cam_right[2] * v[0] + cam_up[2] * v[1] - cam_fwd[2] * v[2],
                        ];
                        if *kind == K::Point {
                            [
                                dir[0] + sample.camera_pos[0],
                                dir[1] + sample.camera_pos[1],
                                dir[2] + sample.camera_pos[2],
                            ]
                        } else {
                            dir
                        }
                    }
                };
                // Convert World -> `convert_to`
                v = match convert_to {
                    S::World => w,
                    S::Object => {
                        if *kind == K::Point {
                            [w[0] - offset[0], w[1] - offset[1], w[2] - offset[2]]
                        } else {
                            w
                        }
                    }
                    S::Camera => {
                        if *kind == K::Point {
                            w = [
                                w[0] - sample.camera_pos[0],
                                w[1] - sample.camera_pos[1],
                                w[2] - sample.camera_pos[2],
                            ];
                        }
                        [
                            w[0] * cam_right[0] + w[1] * cam_right[1] + w[2] * cam_right[2],
                            w[0] * cam_up[0] + w[1] * cam_up[1] + w[2] * cam_up[2],
                            -(w[0] * cam_fwd[0] + w[1] * cam_fwd[1] + w[2] * cam_fwd[2]),
                        ]
                    }
                };
            }
            if *kind == K::Normal {
                v = normalize3(v);
            }
            ParamValue::Vec3(v)
        }
        CompiledOp::Displacement { height, mid_level, scale } => ParamValue::Scalar(
            (height.eval(regs).as_scalar() - mid_level.eval(regs).as_scalar())
                * scale.eval(regs).as_scalar(),
        ),
        CompiledOp::VectorDisplacement { height, dir, mid_level, scale } => {
            let d = dir.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal);
            let dn = normalize3(d);
            let amt = (height.eval(regs).as_scalar() - mid_level.eval(regs).as_scalar())
                * scale.eval(regs).as_scalar();
            ParamValue::Vec3([dn[0] * amt, dn[1] * amt, dn[2] * amt])
        }
        // K-MAT9/10/11/16/20 closures (bake-evaluator semantics documented
        // at the NodeOp definitions; runtime shading is render-gpu/cpu).
        CompiledOp::BsdfColor { color, emission, emission_strength, toon } => {
            let mut c = color.eval(regs).as_vec3();
            if let Some((size_in, smooth_in)) = toon {
                let size = size_in.eval(regs).as_scalar();
                let smooth = smooth_in.eval(regs).as_scalar();
                let cosi = dot3(normalize3(sample.normal), normalize3(sample.incoming));
                let f = if smooth.abs() < 1e-6 {
                    if cosi > size { 1.0 } else { 0.0 }
                } else {
                    let t = ((cosi - (size - smooth)) / (2.0 * smooth)).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                };
                c = c.map(|v| v * f);
            }
            if let Some(em) = emission {
                let s = emission_strength
                    .as_ref()
                    .map(|i| i.eval(regs).as_scalar())
                    .unwrap_or(1.0);
                let e = em.eval(regs).as_vec3();
                c = [c[0] + e[0] * s, c[1] + e[1] * s, c[2] + e[2] * s];
            }
            ParamValue::Vec3(c)
        }
        CompiledOp::Passthrough(inp) => inp.eval(regs),
        CompiledOp::MixShader { fac, a, b } => {
            let f = fac.eval(regs).as_scalar().clamp(0.0, 1.0);
            let (va, vb) = (a.eval(regs).as_vec3(), b.eval(regs).as_vec3());
            ParamValue::Vec3([
                va[0] + (vb[0] - va[0]) * f,
                va[1] + (vb[1] - va[1]) * f,
                va[2] + (vb[2] - va[2]) * f,
            ])
        }
        CompiledOp::AddShader { a, b } => {
            let (va, vb) = (a.eval(regs).as_vec3(), b.eval(regs).as_vec3());
            ParamValue::Vec3([va[0] + vb[0], va[1] + vb[1], va[2] + vb[2]])
        }
        CompiledOp::VolumeInfo { output, color, density } => {
            use crate::core::graph::ir::VolumeInfoOutput as V;
            match output {
                V::Color => ParamValue::Vec3(
                    color.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0; 3]),
                ),
                V::Density => ParamValue::Scalar(
                    density.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(0.0),
                ),
                V::Flame | V::Temperature => ParamValue::Scalar(0.0),
            }
        }
        CompiledOp::Raycast { output } => {
            use crate::core::graph::ir::RaycastOutput as R;
            match output {
                R::HitPosition => ParamValue::Vec3([0.0; 3]),
                R::HitNormal => ParamValue::Vec3(sample.normal),
                _ => ParamValue::Scalar(0.0),
            }
        }
        CompiledOp::LightInfo { output } => {
            use crate::core::graph::ir::LightInfoOutput as L;
            match output {
                L::Position => ParamValue::Vec3(sample.position_world),
                L::Normal => ParamValue::Vec3(sample.normal),
                L::Roughness => ParamValue::Scalar(0.5),
                L::LightIndex => ParamValue::Scalar(0.0),
                L::Factor => ParamValue::Scalar(1.0),
                L::Mask => ParamValue::Scalar(1.0),
                L::Direction => ParamValue::Vec3(normalize3(sample.incoming)),
                L::Distance => ParamValue::Scalar(
                    ((sample.camera_pos[0] - sample.position_world[0]).powi(2)
                        + (sample.camera_pos[1] - sample.position_world[1]).powi(2)
                        + (sample.camera_pos[2] - sample.position_world[2]).powi(2))
                    .sqrt(),
                ),
            }
        }
        CompiledOp::NormalDot { a, b } => ParamValue::Scalar(dot3(
            normalize3(a.eval(regs).as_vec3()),
            normalize3(b.eval(regs).as_vec3()),
        )),
        CompiledOp::SkyTexture { model, sun_elevation, sun_rotation, turbidity, coord } => {
            debug_assert_eq!(*model, crate::core::graph::ir::SkyModel::Preetham);
            let dir = coord
                .as_ref()
                .map(|i| normalize3(i.eval(regs).as_vec3()))
                .unwrap_or_else(|| normalize3(sample.incoming));
            let sun = crate::core::graph::shader_math::sky_sun_direction(*sun_elevation, *sun_rotation);
            ParamValue::Vec3(crate::core::graph::shader_math::eval_preetham_sky(dir, sun, *turbidity))
        }
        CompiledOp::LightFalloff { kind, strength, distance } => ParamValue::Scalar(
            crate::core::graph::shader_math::eval_light_falloff(
                *kind,
                strength.eval(regs).as_scalar(),
                distance.eval(regs).as_scalar(),
            ),
        ),
        CompiledOp::IesLight { profile, direction } => {
            let dir = direction
                .as_ref()
                .map(|i| normalize3(i.eval(regs).as_vec3()))
                .unwrap_or_else(|| normalize3(sample.incoming));
            let cos_t = dot3(dir, normalize3(sample.normal)).clamp(-1.0, 1.0);
            ParamValue::Scalar(crate::core::graph::shader_math::eval_ies(profile, cos_t.acos()))
        }
        CompiledOp::Background { color, strength } => {
            let c = color.eval(regs).as_vec3();
            let s = strength.eval(regs).as_scalar();
            ParamValue::Vec3([c[0] * s, c[1] * s, c[2] * s])
        }
        CompiledOp::Mapping {
            vector,
            location,
            rotation,
            scale,
            vector_type,
            space,
        } => {
            use crate::core::graph::ir::MappingType;
            let v = resolve_coord(vector, *space, sample, regs);
            let sc = scale.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([1.0, 1.0, 1.0]);
            let rot = rotation.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0, 0.0, 0.0]);
            let loc = location.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0, 0.0, 0.0]);
            let euler_rotate = |p: [f32; 3], r: [f32; 3]| -> [f32; 3] {
                let (sx, cx) = r[0].sin_cos();
                let (sy, cy) = r[1].sin_cos();
                let (sz, cz) = r[2].sin_cos();
                let x1 = p[0];
                let y1 = cx * p[1] - sx * p[2];
                let z1 = sx * p[1] + cx * p[2];
                let x2 = cy * x1 + sy * z1;
                let y2 = y1;
                let z2 = -sy * x1 + cy * z1;
                [cz * x2 - sz * y2, sz * x2 + cz * y2, z2]
            };
            let inv_euler_rotate = |p: [f32; 3], r: [f32; 3]| -> [f32; 3] {
                let (sx, cx) = (-r[0]).sin_cos();
                let (sy, cy) = (-r[1]).sin_cos();
                let (sz, cz) = (-r[2]).sin_cos();
                let x1 = cz * p[0] - sz * p[1];
                let y1 = sz * p[0] + cz * p[1];
                let z1 = p[2];
                let x2 = cy * x1 + sy * z1;
                let y2 = y1;
                let z2 = -sy * x1 + cy * z1;
                [x2, cx * y2 - sx * z2, sx * y2 + cx * z2]
            };
            let out = match vector_type {
                MappingType::Point => {
                    let s = [v[0] * sc[0], v[1] * sc[1], v[2] * sc[2]];
                    let r = euler_rotate(s, rot);
                    [r[0] + loc[0], r[1] + loc[1], r[2] + loc[2]]
                }
                MappingType::Vector => {
                    let s = [v[0] * sc[0], v[1] * sc[1], v[2] * sc[2]];
                    euler_rotate(s, rot)
                }
                MappingType::Normal => {
                    let inv_s = [
                        if sc[0].abs() > 1e-8 { v[0] / sc[0] } else { 0.0 },
                        if sc[1].abs() > 1e-8 { v[1] / sc[1] } else { 0.0 },
                        if sc[2].abs() > 1e-8 { v[2] / sc[2] } else { 0.0 },
                    ];
                    normalize3(euler_rotate(inv_s, rot))
                }
                MappingType::Texture => {
                    let shifted = [v[0] - loc[0], v[1] - loc[1], v[2] - loc[2]];
                    let r = inv_euler_rotate(shifted, rot);
                    [
                        if sc[0].abs() > 1e-8 { r[0] / sc[0] } else { 0.0 },
                        if sc[1].abs() > 1e-8 { r[1] / sc[1] } else { 0.0 },
                        if sc[2].abs() > 1e-8 { r[2] / sc[2] } else { 0.0 },
                    ]
                }
            };
            ParamValue::Vec3(out)
        }
        CompiledOp::UvMap => ParamValue::Vec3([sample.uv[0], sample.uv[1], 0.0]),
        CompiledOp::ColorAttribute => ParamValue::Vec3([
            sample.vertex_color[0],
            sample.vertex_color[1],
            sample.vertex_color[2],
        ]),
        CompiledOp::BrickTexture {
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
        } => {
            use crate::core::graph::ir::TextureColorOrFac;
            let c = resolve_coord(coord, *space, sample, regs);
            let sc = scale.max(1e-5);
            let bw = brick_width.max(1e-4);
            let rh = row_height.max(1e-4);
            let su = c[0] * sc;
            let sv = c[1] * sc;
            let row = (sv / rh).floor() as i32;
            let off_freq = (*offset_frequency).max(1) as i32;
            let sq_freq = (*squash_frequency).max(1) as i32;
            let row_offset = if row.rem_euclid(off_freq) == 0 {
                bw * *offset
            } else {
                0.0
            };
            let eff_bw = if row.rem_euclid(sq_freq) == 0 {
                bw * squash.max(0.05)
            } else {
                bw
            };
            let bu = su + row_offset;
            let col = (bu / eff_bw).floor() as i32;
            let fx = bu - (col as f32) * eff_bw;
            let fy = sv - (row as f32) * rh;
            let min_d = fx.min(eff_bw - fx).min(fy).min(rh - fy);
            let m_half = (*mortar_size).clamp(0.0, 0.5) * 0.5;
            let sm = (*mortar_smooth).max(0.0);
            let mortar_fac = if m_half <= 0.0 {
                0.0
            } else if sm <= 1e-6 {
                if min_d < m_half { 1.0 } else { 0.0 }
            } else {
                let t = ((m_half + sm - min_d) / sm).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            if *output == TextureColorOrFac::Fac {
                ParamValue::Scalar(mortar_fac)
            } else {
                let rnd = (crate::core::synthesis::noise3d::hash3_f32(col, row, 0, *seed) + *bias)
                    .clamp(0.0, 1.0);
                let c1 = color1.eval(regs).as_vec3();
                let c2 = color2.eval(regs).as_vec3();
                let mc = mortar.eval(regs).as_vec3();
                let brick_col = [
                    c1[0] + (c2[0] - c1[0]) * rnd,
                    c1[1] + (c2[1] - c1[1]) * rnd,
                    c1[2] + (c2[2] - c1[2]) * rnd,
                ];
                ParamValue::Vec3([
                    brick_col[0] + (mc[0] - brick_col[0]) * mortar_fac,
                    brick_col[1] + (mc[1] - brick_col[1]) * mortar_fac,
                    brick_col[2] + (mc[2] - brick_col[2]) * mortar_fac,
                ])
            }
        }
        CompiledOp::CheckerTexture {
            coord,
            color1,
            color2,
            scale,
            output,
            space,
        } => {
            use crate::core::graph::ir::TextureColorOrFac;
            let c = resolve_coord(coord, *space, sample, regs);
            let eps = 1e-6f32;
            let ix = ((c[0] + eps) * *scale).floor() as i32;
            let iy = ((c[1] + eps) * *scale).floor() as i32;
            let iz = if *space == CoordSpace::Uv && coord.is_none() {
                0
            } else {
                ((c[2] + eps) * *scale).floor() as i32
            };
            let odd = ((ix + iy + iz) & 1) != 0;
            let fac = if odd { 1.0 } else { 0.0 };
            if *output == TextureColorOrFac::Fac {
                ParamValue::Scalar(fac)
            } else {
                ParamValue::Vec3(if odd {
                    color2.eval(regs).as_vec3()
                } else {
                    color1.eval(regs).as_vec3()
                })
            }
        }
        CompiledOp::WaveTexture {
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
        } => {
            use crate::core::graph::ir::{WaveDirection, WaveProfile, WaveType};
            let c = resolve_coord(coord, *space, sample, regs);
            let p = [c[0] * *scale, c[1] * *scale, c[2] * *scale];
            let mut n = match wave_type {
                WaveType::Bands => match direction {
                    WaveDirection::X => p[0] * 20.0,
                    WaveDirection::Y => p[1] * 20.0,
                    WaveDirection::Z => p[2] * 20.0,
                    WaveDirection::Diagonal | WaveDirection::Spherical => {
                        (p[0] + p[1] + p[2]) * 10.0
                    }
                },
                WaveType::Rings => match direction {
                    WaveDirection::X => (p[1] * p[1] + p[2] * p[2]).sqrt() * 20.0,
                    WaveDirection::Y => (p[0] * p[0] + p[2] * p[2]).sqrt() * 20.0,
                    WaveDirection::Z => (p[0] * p[0] + p[1] * p[1]).sqrt() * 20.0,
                    WaveDirection::Spherical | WaveDirection::Diagonal => {
                        (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt() * 20.0
                    }
                },
            };
            n += *phase_offset;
            if distortion.abs() > 1e-6 {
                let oct = (detail.max(0.0).floor() as u32 + 1).clamp(1, 8);
                let ds = detail_scale.max(1e-4);
                let dr = detail_roughness.clamp(0.0, 1.0);
                let (mut amp, mut freq, mut sum, mut norm) = (1.0f32, ds, 0.0f32, 0.0f32);
                for i in 0..oct {
                    let nv = fbm_3d(1, p[0] * freq, p[1] * freq, p[2] * freq, 1, seed.wrapping_add(i));
                    sum += (nv * 2.0 - 1.0) * amp;
                    norm += amp;
                    amp *= dr.max(0.05);
                    freq *= 2.0;
                }
                n += *distortion * (sum / norm.max(1e-6));
            }
            let val = match wave_profile {
                WaveProfile::Sin => 0.5 + 0.5 * (n - std::f32::consts::FRAC_PI_2).sin(),
                WaveProfile::Saw => {
                    let t = n / std::f32::consts::TAU;
                    t - t.floor()
                }
                WaveProfile::Tri => {
                    let t = (n / std::f32::consts::TAU) - (n / std::f32::consts::TAU).floor();
                    1.0 - (2.0 * t - 1.0).abs()
                }
            };
            ParamValue::Scalar(val.clamp(0.0, 1.0))
        }
        CompiledOp::GaborTexture {
            coord,
            gabor_type,
            scale,
            frequency,
            anisotropy,
            orientation,
            space,
            seed,
        } => {
            use crate::core::graph::ir::GaborType;
            let c = resolve_coord(coord, *space, sample, regs);
            let p = [c[0] * *scale, c[1] * *scale, c[2] * *scale];
            let dir = normalize3(*orientation);
            let bw = (1.0 + anisotropy.clamp(0.0, 1.0) * 2.0) * 0.65;
            let angle = orientation[1].atan2(orientation[0]);
            let v = match gabor_type {
                GaborType::Dim2 => gabor_2d(
                    p[0] * frequency.max(0.1),
                    p[1] * frequency.max(0.1),
                    angle,
                    bw,
                    *seed,
                ),
                GaborType::Dim3 => {
                    let proj_u = dot3(p, dir) * frequency.max(0.1);
                    let perp = normalize3([dir[1] - dir[2], dir[2] - dir[0], dir[0] - dir[1]]);
                    let proj_v = dot3(p, perp) * frequency.max(0.1);
                    gabor_2d(proj_u, proj_v, 0.0, bw, *seed)
                }
            };
            ParamValue::Scalar(v)
        }
    }
}

impl CompiledGraph {
    pub fn compile(graph: &MaterialGraph, path: &str) -> Result<Self, String> {
        // K-MAT15: inline node groups before validation/compilation.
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
                    // expand_groups runs before compilation; unreachable in practice.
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

        // Collect exact backward dependency slice for `outputs.height` so 4-tap normal baking skips color nodes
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

        // K-MAT20: collect AOV inputs (outputs.aovs entries + OutputAov nodes).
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

    /// K-MAT20: evaluates the frame outputs plus every custom AOV in one pass.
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
        // K-MAT14 Bump taps: re-evaluate the op prefix at offset samples.
        // Taps run with tap=None internally (no recursive bump), and
        // `evaluate_height_into` passes no tap at all (documented).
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

    /// Returns `true` when `outputs.height` depends only on constant ops, so tangent-plane
    /// height derivatives are identically zero across the mesh.
    pub fn has_constant_height(&self) -> bool {
        self.height_op_indices
            .iter()
            .all(|&i| matches!(self.ops[i], CompiledOp::Const(_)))
    }
}
