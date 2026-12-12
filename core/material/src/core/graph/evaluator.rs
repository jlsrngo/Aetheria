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
    pub toon: Option<ToonOverride>,
    pub bake_lighting_into_albedo: bool,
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

fn eval_op(op: &CompiledOp, sample: &SurfaceSample, regs: &[ParamValue]) -> ParamValue {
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
            space,
        } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let (f1, f2_f1, cid) =
                worley_3d(c[0] * *scale, c[1] * *scale, c[2] * *scale, *jitter, *seed);
            let v = match mode {
                CellMode::F1 => (1.0 - f1).clamp(0.0, 1.0),
                CellMode::F2MinusF1 => 1.0 - (f2_f1 * 4.0).clamp(0.0, 1.0),
                CellMode::CellId => cid,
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
    }
}

impl CompiledGraph {
    pub fn compile(graph: &MaterialGraph, path: &str) -> Result<Self, String> {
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
                    space,
                } => CompiledOp::Cells {
                    coord: coord.as_ref().map(lower_in),
                    scale: *scale,
                    jitter: *jitter,
                    seed: *seed,
                    mode: *mode,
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
                NodeOp::MixRotation { a, b, t } => CompiledOp::MixRotation {
                    a: lower_in(a),
                    b: lower_in(b),
                    t: lower_in(t),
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

        Ok(Self {
            ops,
            height_op_indices,
            out_base_color: lower_in(&graph.outputs.base_color),
            out_roughness: lower_in(&graph.outputs.roughness),
            out_metallic: lower_in(&graph.outputs.metallic),
            out_height: lower_in(&graph.outputs.height),
            out_ao: lower_in(&graph.outputs.ao),
            out_emissive: graph.outputs.emissive.as_ref().map(lower_in),
            out_opacity: graph.outputs.opacity.as_ref().map(lower_in),
            toon: graph.toon,
            bake_lighting_into_albedo: graph.bake_lighting_into_albedo,
        })
    }

    pub fn evaluate(&self, sample: &SurfaceSample) -> EvalResult {
        let mut regs = Vec::with_capacity(self.ops.len());
        self.evaluate_into(sample, &mut regs)
    }

    pub fn evaluate_into(&self, sample: &SurfaceSample, regs: &mut Vec<ParamValue>) -> EvalResult {
        regs.clear();
        for op in &self.ops {
            regs.push(eval_op(op, sample, regs));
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
        }
    }

    pub fn evaluate_height(&self, sample: &SurfaceSample) -> f32 {
        let mut regs = Vec::with_capacity(self.ops.len());
        self.evaluate_height_into(sample, &mut regs)
    }

    pub fn evaluate_height_into(&self, sample: &SurfaceSample, regs: &mut Vec<ParamValue>) -> f32 {
        regs.resize(self.ops.len(), ParamValue::Scalar(0.0));
        for &idx in &self.height_op_indices {
            regs[idx] = eval_op(&self.ops[idx], sample, regs);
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
