//! K-MAT9 runtime WGSL compiler (partial): lowers a validated
//! `MaterialGraph` to a WGSL function `eval_graph` returning all outputs.
//! Supported: Const/Param/Attr(scalars+vectors), Add/Mul/Mix/Over,
//! Math + VectorMath subsets, Remap/Clamp/Smoothstep/Pow/Invert/Threshold/
//! Levels, Multiply/Screen/Overlay/Blend (separable modes),
//! MapRange, BrightContrast/Gamma/RgbToBw/HsvAdjust, Separate/Combine,
//! Fresnel/LayerWeight, closure color nodes (Principled/OpenPbr/Diffuse/
//! Glossy/Glass/Refraction/Toon/Translucent/Transparent/Sheen/Emission/
//! Holdout/Specular/Hair/PrincipledHair/RayPortal/MixShader/AddShader —
//! emitted with bake-evaluator color semantics; full runtime shading stays
//! in render-gpu's PBR/NPR pipelines), ShaderToRgb passthrough,
//! Gradient (ColorRamp), Bump/NormalMap (TBN), Displacement scalars,
//! SkyTexture (Preetham), LightFalloff, Background, NormalDot.
//! Unsupported ops (Noise/Cells/Warp/patterns/Sdf/WearMask/ImageTexture/
//! Raycast/LightInfo/IesLight/WhiteNoise/Magic/Noise4d/VectorCurves/Bevel/
//! Nishita+HosekWilkie sky models/tangent/geometry-info context nodes) return
//! a `[CHECK]` error naming the node — those remain on the CPU bake path or
//! unimplemented (documented partial).
//!
//! Scalar<->Vec3 coercion mirrors the CPU evaluator: vec3->scalar uses the
//! Rec.709 luma weights of `ParamValue::as_scalar`.

use super::ir::*;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Scalar,
    Vec3,
}

fn sanitize(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_alphanumeric() || c == '_' {
            if i == 0 && c.is_ascii_digit() {
                out.push('_');
            }
            out.push(c);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    out
}

fn f32_lit(v: f32) -> String {
    if !v.is_finite() {
        return "0.0".into();
    }
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{s}.0")
    }
}

struct Emitter {
    lines: Vec<String>,
    kinds: HashMap<String, Kind>,
    node_vars: HashMap<String, String>,
    params: BTreeMap<String, Kind>,
}

impl Emitter {
    fn expr(&self, inp: &NodeInput) -> (String, Kind) {
        match inp {
            NodeInput::Scalar(v) => (f32_lit(*v), Kind::Scalar),
            NodeInput::Vec3(c) => (
                format!("vec3<f32>({}, {}, {})", f32_lit(c[0]), f32_lit(c[1]), f32_lit(c[2])),
                Kind::Vec3,
            ),
            NodeInput::Node(id) => {
                let var = self.node_vars.get(id).expect("lowered node").clone();
                let kind = self.kinds.get(id).copied().unwrap_or(Kind::Scalar);
                (var, kind)
            }
        }
    }

    fn as_scalar(&self, inp: &NodeInput) -> String {
        let (e, k) = self.expr(inp);
        match k {
            Kind::Scalar => e,
            Kind::Vec3 => format!("lum3({e})"),
        }
    }

    fn as_vec3(&self, inp: &NodeInput) -> String {
        let (e, k) = self.expr(inp);
        match k {
            Kind::Vec3 => e,
            Kind::Scalar => format!("vec3<f32>({e})"),
        }
    }

    fn emit(&mut self, var: &str, kind: Kind, expr: String) {
        self.lines.push(format!("  let {var}: {} = {expr};", if kind == Kind::Scalar { "f32" } else { "vec3<f32>" }));
        self.kinds.insert(var.to_string(), kind);
    }
}

const HELPERS: &str = r#"
fn lum3(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }
fn safe_div(a: f32, b: f32) -> f32 { if (b == 0.0) { return 0.0; } return a / b; }
fn wrap_value(x: f32, mn: f32, mx: f32) -> f32 {
  let range = mn - mx;
  if (range == 0.0) { return mn; }
  return x - range * floor((x - mx) / range);
}
fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
  if (k == 0.0) { return min(a, b); }
  let h = max(k - abs(a - b), 0.0) / k;
  return min(a, b) - h * h * h * k * (1.0 / 6.0);
}
fn fresnel_dielectric(cosi: f32, eta_in: f32) -> f32 {
  let c = abs(cosi);
  let g = eta_in * eta_in - 1.0 + c * c;
  if (g > 0.0) {
    let sg = sqrt(g);
    let a = (sg - c) / (sg + c);
    let b = (c * (sg + c) - 1.0) / (c * (sg - c) + 1.0);
    return 0.5 * a * a * (1.0 + b * b);
  }
  return 1.0;
}
fn color_burn(a: f32, b: f32) -> f32 {
  if (a >= 1.0) { return 1.0; }
  if (b <= 0.0) { return 0.0; }
  return 1.0 - min((1.0 - a) / b, 1.0);
}
fn color_dodge(a: f32, b: f32) -> f32 {
  if (a <= 0.0) { return 0.0; }
  if (b >= 1.0) { return 1.0; }
  return min(a / (1.0 - b), 1.0);
}
fn soft_light(a0: f32, b0: f32) -> f32 {
  let a = clamp(a0, 0.0, 1.0);
  let b = clamp(b0, 0.0, 1.0);
  if (b <= 0.5) { return a - (1.0 - 2.0 * b) * a * (1.0 - a); }
  var d = sqrt(a);
  if (a <= 0.25) { d = ((16.0 * a - 12.0) * a + 4.0) * a; }
  return a + (2.0 * b - 1.0) * (d - a);
}
fn overlay1(a: f32, b: f32) -> f32 {
  if (a < 0.5) { return 2.0 * a * b; }
  return 1.0 - 2.0 * (1.0 - a) * (1.0 - b);
}
fn overlay3(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
  return vec3<f32>(overlay1(a.x, b.x), overlay1(a.y, b.y), overlay1(a.z, b.z));
}
fn blend1(mode: u32, a: f32, b: f32) -> f32 {
  switch (mode) {
    case 0u: { return b; }
    case 1u: { return a; }
    case 2u: { return a * b; }
    case 3u: { return a / max(b, 1e-6); }
    case 4u: { return b / max(a, 1e-6); }
    case 5u: { return min(a, b); }
    case 6u: { return max(a, b); }
    case 7u: { return a + b; }
    case 8u: { return a - b; }
    case 9u: { return b - a; }
    case 10u: { return abs(a - b); }
    case 11u: { return a + b - 2.0 * a * b; }
    case 12u: { return a + 2.0 * b - 1.0; }
    case 13u: { return overlay1(a, b); }
    case 14u: { return 1.0 - (1.0 - a) * (1.0 - b); }
    case 15u: { return a + b - 1.0; }
    case 16u: { return color_burn(a, b); }
    case 17u: { return color_dodge(a, b); }
    case 18u: { return soft_light(a, b); }
    case 19u: { return overlay1(b, a); }
    case 20u: {
      if (b < 0.5) { return color_burn(a, 2.0 * b); }
      return color_dodge(a, 2.0 * (b - 0.5));
    }
    case 21u: {
      if (b < 0.5) { return min(a, 2.0 * b); }
      return max(a, 2.0 * b - 1.0);
    }
    default: { return b; }
  }
}
"#;

fn blend_mode_id(mode: crate::core::blend::BlendMode) -> Option<u32> {
    use crate::core::blend::BlendMode as B;
    Some(match mode {
        B::Normal | B::Passthrough | B::Replace => 0,
        B::Disable => 1,
        B::Multiply => 2,
        B::Divide => 3,
        B::InverseDivide => 4,
        B::Darken => 5,
        B::Lighten => 6,
        B::LinearDodge => 7,
        B::Subtract => 8,
        B::InverseSubtract => 9,
        B::Difference => 10,
        B::Exclusion => 11,
        B::SignedAddition | B::LinearLight => 12,
        B::Overlay => 13,
        B::Screen => 14,
        B::LinearBurn => 15,
        B::ColorBurn => 16,
        B::ColorDodge => 17,
        B::SoftLight => 18,
        B::HardLight => 19,
        B::VividLight => 20,
        B::PinLight => 21,
        _ => return None,
    })
}

fn non_separable_blend_id(mode: crate::core::blend::BlendMode) -> Option<u32> {
    use crate::core::blend::BlendMode as B;
    Some(match mode {
        B::Hue => 0,
        B::Saturation => 1,
        B::Color => 2,
        B::Value => 3,
        _ => return None,
    })
}

fn math_expr(op: MathOp, a: &str, b: &str, c: &str) -> String {
    match op {
        MathOp::Add => format!("({a} + {b})"),
        MathOp::Subtract => format!("({a} - {b})"),
        MathOp::Multiply => format!("({a} * {b})"),
        MathOp::Divide => format!("safe_div({a}, {b})"),
        MathOp::Sine => format!("sin({a})"),
        MathOp::Cosine => format!("cos({a})"),
        MathOp::Tangent => format!("tan({a})"),
        MathOp::Arcsine => format!("asin(clamp({a}, -1.0, 1.0))"),
        MathOp::Arccosine => format!("acos(clamp({a}, -1.0, 1.0))"),
        MathOp::Arctangent => format!("atan({a})"),
        MathOp::Power => format!("pow_flag({a}, {b})"),
        MathOp::Logarithm => format!("safe_div(log({a}), log({b}))"),
        MathOp::Minimum => format!("min({a}, {b})"),
        MathOp::Maximum => format!("max({a}, {b})"),
        MathOp::Round => format!("round({a})"),
        MathOp::LessThan => format!("select(0.0, 1.0, {a} < {b})"),
        MathOp::GreaterThan => format!("select(0.0, 1.0, {a} > {b})"),
        MathOp::Modulo => format!("select(0.0, {a} - {b} * trunc({a} / {b}), {b} != 0.0)"),
        MathOp::Absolute => format!("abs({a})"),
        MathOp::Arctan2 => format!("atan2({a}, {b})"),
        MathOp::Floor => format!("floor({a})"),
        MathOp::Ceil => format!("ceil({a})"),
        MathOp::Fraction => format!("({a} - floor({a}))"),
        MathOp::Sqrt => format!("sqrt(max({a}, 0.0))"),
        MathOp::InvSqrt => format!("safe_div(1.0, sqrt(max({a}, 0.0)))"),
        MathOp::Sign => format!("sign({a})"),
        MathOp::Exponent => format!("exp({a})"),
        MathOp::Radians => format!("({a} * 0.01745329252)"),
        MathOp::Degrees => format!("({a} * 57.295779513)"),
        MathOp::Sinh => format!("sinh({a})"),
        MathOp::Cosh => format!("cosh({a})"),
        MathOp::Tanh => format!("tanh({a})"),
        MathOp::Trunc => format!("trunc({a})"),
        MathOp::Snap => format!("(floor(safe_div({a}, {b})) * {b})"),
        MathOp::Wrap => format!("wrap_value({a}, {b}, {c})"),
        MathOp::Compare => format!("select(select(0.0, 1.0, {a} > {b}), 1.0, abs({a} - {b}) <= abs({c}))"),
        MathOp::MultiplyAdd => format!("({a} * {b} + {c})"),
        MathOp::Pingpong => format!("select(0.0, abs(fract_1d(0.0, ({a} - {b}) / (2.0 * {b})) * 2.0 * {b} - {b}), {b} != 0.0)"),
        MathOp::SmoothMin => format!("smooth_min({a}, {b}, {c})"),
        MathOp::SmoothMax => format!("(-smooth_min(-{a}, -{b}, -{c}))"),
        MathOp::FlooredModulo => format!("select(0.0, {a} - floor({a} / {b}) * {b}, {b} != 0.0)"),
    }
}

fn vec_math_expr(op: VectorMathOp, a: &str, b: &str, c: &str, scale: f32, a_kind: Kind, b_kind: Kind) -> Option<(String, Kind)> {
    let s = f32_lit(scale);
    let out = match op {
        VectorMathOp::Add => (format!("({a} + {b})"), Kind::Vec3),
        VectorMathOp::Subtract => (format!("({a} - {b})"), Kind::Vec3),
        VectorMathOp::Multiply => (format!("({a} * {b})"), Kind::Vec3),
        VectorMathOp::Divide => (format!("vec3<f32>(safe_div({a}.x, {b}.x), safe_div({a}.y, {b}.y), safe_div({a}.z, {b}.z))"), Kind::Vec3),
        VectorMathOp::CrossProduct => (format!("cross({a}, {b})"), Kind::Vec3),
        VectorMathOp::DotProduct => (format!("dot({a}, {b})"), Kind::Scalar),
        VectorMathOp::Length => (format!("length({a})"), Kind::Scalar),
        VectorMathOp::Distance => (format!("distance({a}, {b})"), Kind::Scalar),
        VectorMathOp::Scale => (format!("({a} * {s})"), Kind::Vec3),
        VectorMathOp::Normalize => (format!("(normalize_or_zero({a}) * {s})"), Kind::Vec3),
        VectorMathOp::Project => (format!("vm_project({a}, {b}, {s})"), Kind::Vec3),
        VectorMathOp::Reflect => (format!("vm_reflect({a}, {b}, {s})"), Kind::Vec3),
        VectorMathOp::Refract => (format!("vm_refract({a}, {b}, {s})"), Kind::Vec3),
        VectorMathOp::Faceforward => (format!("select(-{a}, {a}, dot({c}, {b}) >= 0.0)"), Kind::Vec3),
        VectorMathOp::MultiplyAdd => (format!("({a} * {b} + {c})"), Kind::Vec3),
        VectorMathOp::Minimum => (format!("min({a}, {b})"), Kind::Vec3),
        VectorMathOp::Maximum => (format!("max({a}, {b})"), Kind::Vec3),
        VectorMathOp::Absolute => (format!("abs({a})"), Kind::Vec3),
        VectorMathOp::Floor => (format!("floor({a})"), Kind::Vec3),
        VectorMathOp::Ceil => (format!("ceil({a})"), Kind::Vec3),
        VectorMathOp::Fraction => (format!("({a} - floor({a}))"), Kind::Vec3),
        VectorMathOp::Sine => (format!("sin({a})"), Kind::Vec3),
        VectorMathOp::Cosine => (format!("cos({a})"), Kind::Vec3),
        VectorMathOp::Tangent => (format!("tan({a})"), Kind::Vec3),
        VectorMathOp::Round => (format!("round({a})"), Kind::Vec3),
        VectorMathOp::Sign => (format!("sign({a})"), Kind::Vec3),
        VectorMathOp::Power => (format!("vec3<f32>(pow_flag({a}.x, {b}.x), pow_flag({a}.y, {b}.y), pow_flag({a}.z, {b}.z))"), Kind::Vec3),
        VectorMathOp::Snap => (format!("vec3<f32>(floor(safe_div({a}.x, {b}.x)) * {b}.x, floor(safe_div({a}.y, {b}.y)) * {b}.y, floor(safe_div({a}.z, {b}.z)) * {b}.z)"), Kind::Vec3),
        VectorMathOp::Modulo => (format!("vec3<f32>(select(0.0, {a}.x - {b}.x * trunc({a}.x / {b}.x), {b}.x != 0.0), select(0.0, {a}.y - {b}.y * trunc({a}.y / {b}.y), {b}.y != 0.0), select(0.0, {a}.z - {b}.z * trunc({a}.z / {b}.z), {b}.z != 0.0))"), Kind::Vec3),
        VectorMathOp::Wrap => (format!("vec3<f32>(wrap_value({a}.x, {b}.x, {c}.x), wrap_value({a}.y, {b}.y, {c}.y), wrap_value({a}.z, {b}.z, {c}.z))"), Kind::Vec3),
    };
    let _ = (a_kind, b_kind);
    Some(out)
}

const EXTRA_HELPERS: &str = r#"
fn checker_fac(p: vec3<f32>, sc: f32) -> f32 {
  let c = floor((p + vec3<f32>(1e-6)) * sc);
  let parity = i32(c.x) + i32(c.y) + i32(c.z);
  return f32(parity & 1);
}
fn brick_mortar_fac(
  p: vec3<f32>,
  sc: f32,
  bw: f32,
  rh: f32,
  off: f32,
  off_freq: i32,
  sq: f32,
  sq_freq: i32,
  m_size: f32,
  m_smooth: f32,
  bias: f32,
  seed: f32
) -> vec2<f32> {
  let s_sc = max(sc, 1e-5);
  let s_bw = max(bw, 1e-4);
  let s_rh = max(rh, 1e-4);
  let su = p.x * s_sc;
  let sv = p.y * s_sc;
  let row_f = floor(sv / s_rh);
  let row = i32(row_f);
  let ofreq = max(off_freq, 1);
  let sfreq = max(sq_freq, 1);
  let row_mod = ((row % ofreq) + ofreq) % ofreq;
  let sq_mod = ((row % sfreq) + sfreq) % sfreq;
  let stagger = select(0.0, s_bw * off, row_mod == 0);
  let eff_bw = select(s_bw, s_bw * max(sq, 0.05), sq_mod == 0);
  let bu = su + stagger;
  let col_f = floor(bu / eff_bw);
  let col = i32(col_f);
  let fx = bu - col_f * eff_bw;
  let fy = sv - row_f * s_rh;
  let md = min(min(fx, eff_bw - fx), min(fy, s_rh - fy));
  let m_half = clamp(m_size, 0.0, 0.5) * 0.5;
  let sm = max(m_smooth, 0.0);
  var mf = 0.0;
  if (m_half > 0.0) {
    if (sm <= 1e-6) {
      mf = select(0.0, 1.0, md < m_half);
    } else {
      let t = clamp((m_half + sm - md) / sm, 0.0, 1.0);
      mf = t * t * (3.0 - 2.0 * t);
    }
  }
  let rnd = clamp(fract(sin(dot(vec2<f32>(f32(col), f32(row)), vec2<f32>(12.9898, 78.233)) + seed * 19.19) * 43758.5453) + bias, 0.0, 1.0);
  return vec2<f32>(mf, rnd);
}
fn pow_flag(a: f32, b: f32) -> f32 {
  let r = pow(max(a, 0.0), b);
  if (r == r) { return r; }
  return 0.0;
}
fn fract_1d(_unused: f32, x: f32) -> f32 { return x - floor(x); }
fn normalize_or_zero(v: vec3<f32>) -> vec3<f32> {
  let l = length(v);
  if (l <= 1e-12) { return vec3<f32>(0.0); }
  return v / l;
}
fn wave_hash3(p: vec3<f32>, seed: f32) -> f32 {
  return fract(sin(dot(floor(p), vec3<f32>(12.9898, 78.233, 37.719)) + seed * 19.19) * 43758.5453);
}
fn wave_vnoise3(p: vec3<f32>, seed: f32) -> f32 {
  let i = floor(p);
  let f = fract(p);
  let u = f * f * (3.0 - 2.0 * f);
  let n000 = wave_hash3(i + vec3<f32>(0.0, 0.0, 0.0), seed);
  let n100 = wave_hash3(i + vec3<f32>(1.0, 0.0, 0.0), seed);
  let n010 = wave_hash3(i + vec3<f32>(0.0, 1.0, 0.0), seed);
  let n110 = wave_hash3(i + vec3<f32>(1.0, 1.0, 0.0), seed);
  let n001 = wave_hash3(i + vec3<f32>(0.0, 0.0, 1.0), seed);
  let n101 = wave_hash3(i + vec3<f32>(1.0, 0.0, 1.0), seed);
  let n011 = wave_hash3(i + vec3<f32>(0.0, 1.0, 1.0), seed);
  let n111 = wave_hash3(i + vec3<f32>(1.0, 1.0, 1.0), seed);
  let nx00 = mix(n000, n100, u.x);
  let nx10 = mix(n010, n110, u.x);
  let nx01 = mix(n001, n101, u.x);
  let nx11 = mix(n011, n111, u.x);
  return mix(mix(nx00, nx10, u.y), mix(nx01, nx11, u.y), u.z);
}
fn blender_rotl(x: u32, k: u32) -> u32 {
  return (x << k) | (x >> (32u - k));
}
fn blender_hash_u3(kx: i32, ky: i32, kz: i32) -> u32 {
  let init = 0xdeadbeefu + 25u;
  var a = init + bitcast<u32>(kx);
  var b = init + bitcast<u32>(ky);
  var c = init + bitcast<u32>(kz);
  c = (c ^ b) - blender_rotl(b, 14u);
  a = (a ^ c) - blender_rotl(c, 11u);
  b = (b ^ a) - blender_rotl(a, 25u);
  c = (c ^ b) - blender_rotl(b, 16u);
  a = (a ^ c) - blender_rotl(c, 4u);
  b = (b ^ a) - blender_rotl(a, 14u);
  c = (c ^ b) - blender_rotl(b, 24u);
  return c;
}
fn blender_grad3(hash: u32, x: f32, y: f32, z: f32) -> f32 {
  let h = hash & 15u;
  let u = select(y, x, h < 8u);
  let vt = select(z, x, h == 12u || h == 14u);
  let v = select(vt, y, h < 4u);
  return select(u, -u, (h & 1u) != 0u) + select(v, -v, (h & 2u) != 0u);
}
fn blender_fade(t: f32) -> f32 {
  return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}
fn blender_snoise_3d(p: vec3<f32>) -> f32 {
  let ip = floor(p);
  let f = p - ip;
  let ix = i32(ip.x);
  let iy = i32(ip.y);
  let iz = i32(ip.z);
  let u = blender_fade(f.x);
  let v = blender_fade(f.y);
  let w = blender_fade(f.z);
  let n000 = blender_grad3(blender_hash_u3(ix, iy, iz), f.x, f.y, f.z);
  let n100 = blender_grad3(blender_hash_u3(ix + 1, iy, iz), f.x - 1.0, f.y, f.z);
  let n010 = blender_grad3(blender_hash_u3(ix, iy + 1, iz), f.x, f.y - 1.0, f.z);
  let n110 = blender_grad3(blender_hash_u3(ix + 1, iy + 1, iz), f.x - 1.0, f.y - 1.0, f.z);
  let n001 = blender_grad3(blender_hash_u3(ix, iy, iz + 1), f.x, f.y, f.z - 1.0);
  let n101 = blender_grad3(blender_hash_u3(ix + 1, iy, iz + 1), f.x - 1.0, f.y, f.z - 1.0);
  let n011 = blender_grad3(blender_hash_u3(ix, iy + 1, iz + 1), f.x, f.y - 1.0, f.z - 1.0);
  let n111 = blender_grad3(blender_hash_u3(ix + 1, iy + 1, iz + 1), f.x - 1.0, f.y - 1.0, f.z - 1.0);
  let nx00 = mix(n000, n100, u);
  let nx10 = mix(n010, n110, u);
  let nx01 = mix(n001, n101, u);
  let nx11 = mix(n011, n111, u);
  return 0.5 * (0.9820 * mix(mix(nx00, nx10, v), mix(nx01, nx11, v), w)) + 0.5;
}
fn blender_noise_fbm_3d(p: vec3<f32>, octaves: u32) -> f32 {
  var sum = 0.0;
  var norm = 0.0;
  var amp = 1.0;
  var freq = 1.0;
  let oct = clamp(octaves, 1u, 8u);
  for (var i = 0u; i < 8u; i = i + 1u) {
    if (i >= oct) { break; }
    sum += blender_snoise_3d(p * freq) * amp;
    norm += amp;
    amp *= 0.5;
    freq *= 2.0;
  }
  return sum / max(norm, 1e-6);
}
fn wave_tex_fac(c: vec3<f32>, wtype: i32, wdir: i32, wprof: i32, sc: f32, dist: f32, det: f32, ds: f32, dr: f32, phase: f32, seed: f32) -> f32 {
  let p = c * sc;
  var n = 0.0;
  if (wtype == 0) {
    if (wdir == 0) { n = p.x * 20.0; }
    else if (wdir == 1) { n = p.y * 20.0; }
    else if (wdir == 2) { n = p.z * 20.0; }
    else { n = (p.x + p.y + p.z) * 10.0; }
  } else {
    if (wdir == 0) { n = length(p.yz) * 20.0; }
    else if (wdir == 1) { n = length(p.xz) * 20.0; }
    else if (wdir == 2) { n = length(p.xy) * 20.0; }
    else { n = length(p) * 20.0; }
  }
  n += phase;
  if (abs(dist) > 1e-6) {
    let oct = clamp(i32(floor(max(det, 0.0))) + 1, 1, 8);
    var amp = 1.0;
    var freq = max(ds, 1e-4);
    var sum = 0.0;
    var norm = 0.0;
    let rough = max(clamp(dr, 0.0, 1.0), 0.05);
    for (var i = 0; i < 8; i = i + 1) {
      if (i >= oct) { break; }
      let nv = wave_vnoise3(p * freq, seed + f32(i));
      sum += (nv * 2.0 - 1.0) * amp;
      norm += amp;
      amp *= rough;
      freq *= 2.0;
    }
    n += dist * (sum / max(norm, 1e-6));
  }
  if (wprof == 0) {
    return clamp(0.5 + 0.5 * sin(n - 1.5707963), 0.0, 1.0);
  } else if (wprof == 1) {
    let t = n / 6.2831853;
    return clamp(t - floor(t), 0.0, 1.0);
  } else {
    let t = n / 6.2831853 - floor(n / 6.2831853);
    return clamp(1.0 - abs(2.0 * t - 1.0), 0.0, 1.0);
  }
}
fn gabor_tex_fac(u: f32, v: f32, angle: f32, bw: f32, seed: f32) -> f32 {
  let ca = cos(angle);
  let sa = sin(angle);
  let rx = u * ca - v * sa;
  let ry = u * sa + v * ca;
  let cell = floor(vec2<f32>(rx, ry));
  var acc = 0.0;
  for (var dy = -1; dy <= 1; dy = dy + 1) {
    for (var dx = -1; dx <= 1; dx = dx + 1) {
      let cc = cell + vec2<f32>(f32(dx), f32(dy));
      let jx = fract(sin(dot(cc, vec2<f32>(12.9898, 78.233)) + seed * 7.13) * 43758.5453);
      let jy = fract(sin(dot(cc, vec2<f32>(39.3468, 11.135)) + seed * 13.7) * 24634.6345);
      let kp = cc + vec2<f32>(jx, jy);
      let d = vec2<f32>(rx, ry) - kp;
      let env = exp(-dot(d, d) * bw);
      acc += env * cos(6.2831853 * d.x + jy * 6.2831853);
    }
  }
  return clamp(0.5 + 0.35 * acc, 0.0, 1.0);
}
fn vm_project(a: vec3<f32>, b: vec3<f32>, s: f32) -> vec3<f32> {
  let ls = dot(b, b);
  if (ls == 0.0) { return vec3<f32>(0.0); }
  return b * (dot(a, b) / ls * s);
}
fn vm_reflect(a: vec3<f32>, b: vec3<f32>, s: f32) -> vec3<f32> {
  return a * s - b * (2.0 * dot(b, a) * s);
}
fn vm_refract(a: vec3<f32>, b: vec3<f32>, eta: f32) -> vec3<f32> {
  let cosi = dot(b, a);
  let k = 1.0 - eta * eta * (1.0 - cosi * cosi);
  if (k < 0.0) { return vec3<f32>(0.0); }
  return eta * a - b * (eta * cosi + sqrt(k));
}
fn euler_xyz_rotate(p: vec3<f32>, r: vec3<f32>) -> vec3<f32> {
  let sx = sin(r.x); let cx = cos(r.x);
  let sy = sin(r.y); let cy = cos(r.y);
  let sz = sin(r.z); let cz = cos(r.z);
  let y1 = cx * p.y - sx * p.z;
  let z1 = sx * p.y + cx * p.z;
  let x2 = cy * p.x + sy * z1;
  let z2 = -sy * p.x + cy * z1;
  return vec3<f32>(cz * x2 - sz * y1, sz * x2 + cz * y1, z2);
}
fn inv_euler_xyz_rotate(p: vec3<f32>, r: vec3<f32>) -> vec3<f32> {
  let sx = sin(-r.x); let cx = cos(-r.x);
  let sy = sin(-r.y); let cy = cos(-r.y);
  let sz = sin(-r.z); let cz = cos(-r.z);
  let x1 = cz * p.x - sz * p.y;
  let y1 = sz * p.x + cz * p.y;
  let x2 = cy * x1 + sy * p.z;
  let z2 = -sy * x1 + cy * p.z;
  return vec3<f32>(x2, cx * y1 - sx * z2, sx * y1 + cx * z2);
}
fn quat_norm(q: vec4<f32>) -> vec4<f32> {
  let l = length(q);
  if (l <= 1e-12) { return vec4<f32>(1.0, 0.0, 0.0, 0.0); }
  return q / l;
}
fn quat_from_euler(r: vec3<f32>) -> vec4<f32> {
  let hx = r.x * 0.5; let hy = r.y * 0.5; let hz = r.z * 0.5;
  let sx = sin(hx); let cx = cos(hx);
  let sy = sin(hy); let cy = cos(hy);
  let sz = sin(hz); let cz = cos(hz);
  return quat_norm(vec4<f32>(
    cx * cy * cz + sx * sy * sz,
    sx * cy * cz - cx * sy * sz,
    cx * sy * cz + sx * cy * sz,
    cx * cy * sz - sx * sy * cz
  ));
}
fn quat_rotate_vec(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
  let u = q.yzw;
  let s = q.x;
  return 2.0 * dot(u, v) * u + (s * s - dot(u, u)) * v + 2.0 * s * cross(u, v);
}
fn quat_to_euler(q: vec4<f32>) -> vec3<f32> {
  let w = q.x; let x = q.y; let y = q.z; let z = q.w;
  let sinr = 2.0 * (w * x + y * z);
  let cosr = 1.0 - 2.0 * (x * x + y * y);
  let rx = atan2(sinr, cosr);
  let sinp = clamp(2.0 * (w * y - z * x), -1.0, 1.0);
  let ry = asin(sinp);
  let siny = 2.0 * (w * z + x * y);
  let cosy = 1.0 - 2.0 * (y * y + z * z);
  return vec3<f32>(rx, ry, atan2(siny, cosy));
}
fn vector_rotate_op(v: vec3<f32>, rot: vec3<f32>, ang: f32, mode: i32) -> vec3<f32> {
  var q = vec4<f32>(1.0, 0.0, 0.0, 0.0);
  if (mode == 0) {
    q = quat_from_euler(rot);
  } else if (mode == 1) {
    let ax = normalize_or_zero(rot);
    let ax_s = select(vec3<f32>(1.0, 0.0, 0.0), ax, length(rot) > 1e-12);
    let h = ang * 0.5;
    q = quat_norm(vec4<f32>(cos(h), ax_s * sin(h)));
  } else {
    q = quat_norm(vec4<f32>(ang, rot));
  }
  return quat_rotate_vec(q, v);
}
fn mix_rotation_op(a_euler: vec3<f32>, b_euler: vec3<f32>, t_in: f32) -> vec3<f32> {
  let qa = quat_from_euler(a_euler);
  var qb = quat_from_euler(b_euler);
  let t = clamp(t_in, 0.0, 1.0);
  var d = dot(qa, qb);
  if (d < 0.0) { qb = -qb; d = -d; }
  var q = qa;
  if (d > 0.999999) {
    q = quat_norm(mix(qa, qb, t));
  } else {
    let th = acos(clamp(d, -1.0, 1.0));
    let st = sin(th);
    q = quat_norm(qa * (sin((1.0 - t) * th) / st) + qb * (sin(t * th) / st));
  }
  return quat_to_euler(q);
}
"#;

/// Single GPU texture binding emitted at `@group(1) @binding(N)` by [`compile_graph_wgsl_with_textures`].
#[derive(Debug, Clone)]
pub struct WgslTextureBinding {
    pub binding: u32,
    pub width: u32,
    pub height: u32,
    /// Row-major linear RGBA f32 pixels (HDR values > 1.0 preserved).
    pub rgba_f32: Vec<[f32; 4]>,
    pub is_env: bool,
}

/// Compiled WGSL shader together with its `@group(1)` texture bindings (`MAT-02`/`MAT-03`).
#[derive(Debug, Clone)]
pub struct CompiledWgslMaterial {
    pub wgsl: String,
    pub textures: Vec<WgslTextureBinding>,
}

/// Compiles a MaterialGraph to WGSL (see module docs for support matrix).
pub fn compile_graph_wgsl(graph: &MaterialGraph) -> Result<String, String> {
    Ok(compile_graph_wgsl_with_textures(graph)?.wgsl)
}

/// Compiles a MaterialGraph to WGSL plus its `@group(1)` `ImageTexture`/`EnvironmentTexture` bindings.
pub fn compile_graph_wgsl_with_textures(graph: &MaterialGraph) -> Result<CompiledWgslMaterial, String> {
    let expanded = graph.expand_groups()?;
    let order = validate_graph(&expanded, "wgsl")?;
    let mut em = Emitter {
        lines: Vec::new(),
        kinds: HashMap::new(),
        node_vars: HashMap::new(),
        params: BTreeMap::new(),
    };
    let mut node_lines: HashMap<String, String> = HashMap::new();
    let mut bump_helpers: Vec<String> = Vec::new();
    let mut bump_prelude: Vec<String> = Vec::new();
    let mut textures: Vec<WgslTextureBinding> = Vec::new();
    let mut tex_decls = String::new();
    // Params struct fields (declaration order = BTreeMap for determinism).
    let mut param_decls = String::new();
    for (name, val) in &expanded.params {
        let kind = match val {
            ParamValue::Scalar(_) => Kind::Scalar,
            ParamValue::Vec3(_) => Kind::Vec3,
        };
        em.params.insert(name.clone(), kind);
        let ty = if kind == Kind::Scalar { "f32" } else { "vec3<f32>" };
        param_decls.push_str(&format!("  p_{}: {},\n", sanitize(name), ty));
    }
    if param_decls.is_empty() {
        param_decls.push_str("  _dummy: f32,\n");
    }
    let unsupported = |nid: &str, op: &str| -> String {
        format!("[CHECK] wgsl: node '{nid}' op '{op}' is not supported by the WGSL compiler (CPU bake path only)")
    };
    for (idx, nid) in order.iter().enumerate() {
        let op = &expanded.nodes[nid];
        let var = format!("n{}_{}", idx, sanitize(nid));
        em.node_vars.insert(nid.clone(), var.clone());
        let (expr, kind): (String, Kind) = match op {
            NodeOp::Const { value } => match value {
                ParamValue::Scalar(v) => (f32_lit(*v), Kind::Scalar),
                ParamValue::Vec3(c) => (
                    format!("vec3<f32>({}, {}, {})", f32_lit(c[0]), f32_lit(c[1]), f32_lit(c[2])),
                    Kind::Vec3,
                ),
            },
            NodeOp::Param { name } => {
                let kind = em.params.get(name).copied().unwrap_or(Kind::Scalar);
                (format!("params.p_{}", sanitize(name)), kind)
            }
            NodeOp::Attr { attr, .. } => match attr {
                AttrKind::Position => ("position_obj".into(), Kind::Vec3),
                AttrKind::Normal | AttrKind::WorldNormal => ("normal".into(), Kind::Vec3),
                AttrKind::BentNormal => ("bent_normal".into(), Kind::Vec3),
                AttrKind::Uv => ("vec3<f32>(uv, 0.0)".into(), Kind::Vec3),
                AttrKind::Ao => ("ao".into(), Kind::Scalar),
                AttrKind::Curvature => ("curvature".into(), Kind::Scalar),
                AttrKind::Thickness => ("thickness".into(), Kind::Scalar),
                AttrKind::AxisHeight => ("axis_height".into(), Kind::Scalar),
                AttrKind::BoundaryDist => ("boundary_dist".into(), Kind::Scalar),
                AttrKind::EdgeWear => ("0.0".into(), Kind::Scalar),
                AttrKind::MatId => ("mat_id".into(), Kind::Scalar),
                AttrKind::TagMask => ("0.0".into(), Kind::Scalar),
            },
            NodeOp::Add { a, b } => {
                let (ea, ka) = em.expr(a);
                let (eb, kb) = em.expr(b);
                if ka == Kind::Vec3 || kb == Kind::Vec3 {
                    (
                        format!("({} + {})", em.as_vec3(a), em.as_vec3(b)),
                        Kind::Vec3,
                    )
                } else {
                    (format!("({ea} + {eb})"), Kind::Scalar)
                }
            }
            NodeOp::Mul { a, b } => {
                let (ka, kb) = (em.expr(a).1, em.expr(b).1);
                if ka == Kind::Vec3 || kb == Kind::Vec3 {
                    (
                        format!("({} * {})", em.as_vec3(a), em.as_vec3(b)),
                        Kind::Vec3,
                    )
                } else {
                    let ea = em.as_scalar(a);
                    let eb = em.as_scalar(b);
                    (format!("({ea} * {eb})"), Kind::Scalar)
                }
            }
            NodeOp::Mix { a, b, t } => {
                let (ka, kb) = (em.expr(a).1, em.expr(b).1);
                let tt = em.as_scalar(t);
                if ka == Kind::Vec3 || kb == Kind::Vec3 {
                    (
                        format!("mix({}, {}, {})", em.as_vec3(a), em.as_vec3(b), tt),
                        Kind::Vec3,
                    )
                } else {
                    let ea = em.as_scalar(a);
                    let eb = em.as_scalar(b);
                    (format!("mix({ea}, {eb}, {tt})"), Kind::Scalar)
                }
            }
            NodeOp::Over { bottom, top, alpha } => (
                format!(
                    "mix({}, {}, clamp({}, 0.0, 1.0))",
                    em.as_vec3(bottom),
                    em.as_vec3(top),
                    em.as_scalar(alpha)
                ),
                Kind::Vec3,
            ),
            NodeOp::Math { op: mop, a, b, c, clamp } => {
                let ea = em.as_scalar(a);
                let eb = b.as_ref().map(|i| em.as_scalar(i)).unwrap_or_else(|| "0.0".into());
                let ec = c.as_ref().map(|i| em.as_scalar(i)).unwrap_or_else(|| "0.0".into());
                let mut e = math_expr(*mop, &ea, &eb, &ec);
                if *clamp {
                    e = format!("clamp({e}, 0.0, 1.0)");
                }
                (e, Kind::Scalar)
            }
            NodeOp::VectorMath { op: vop, a, b, c, scale } => {
                let ea = em.as_vec3(a);
                let eb = b.as_ref().map(|i| em.as_vec3(i)).unwrap_or_else(|| "vec3<f32>(0.0)".into());
                let ec = c.as_ref().map(|i| em.as_vec3(i)).unwrap_or_else(|| "vec3<f32>(0.0)".into());
                vec_math_expr(*vop, &ea, &eb, &ec, *scale, Kind::Vec3, Kind::Vec3)
                    .ok_or_else(|| unsupported(nid, "vector_math"))?
            }
            NodeOp::Remap { input, in_min, in_max, out_min, out_max } => (
                format!(
                    "({} + ({} - {}) * clamp(({} - {}) / ({} - {}), 0.0, 1.0))",
                    f32_lit(*out_min),
                    f32_lit(*out_max),
                    f32_lit(*out_min),
                    em.as_scalar(input),
                    f32_lit(*in_min),
                    f32_lit(*in_max),
                    f32_lit(*in_min)
                ),
                Kind::Scalar,
            ),
            NodeOp::Clamp { input, min, max } => {
                let (_, k) = em.expr(input);
                match k {
                    Kind::Scalar => (
                        format!("clamp({}, {}, {})", em.as_scalar(input), f32_lit(*min), f32_lit(*max)),
                        Kind::Scalar,
                    ),
                    Kind::Vec3 => (
                        format!("clamp({}, vec3<f32>({}), vec3<f32>({}))", em.as_vec3(input), f32_lit(*min), f32_lit(*max)),
                        Kind::Vec3,
                    ),
                }
            }
            NodeOp::Smoothstep { input, edge0, edge1 } => (
                format!("smoothstep({}, {}, {})", f32_lit(*edge0), f32_lit(*edge1), em.as_scalar(input)),
                Kind::Scalar,
            ),
            NodeOp::Pow { input, exp } => (
                format!("pow(max({}, 0.0), {})", em.as_scalar(input), f32_lit(*exp)),
                Kind::Scalar,
            ),
            NodeOp::Invert { input } => {
                let (_, k) = em.expr(input);
                match k {
                    Kind::Scalar => (format!("(1.0 - {})", em.as_scalar(input)), Kind::Scalar),
                    Kind::Vec3 => (format!("(vec3<f32>(1.0) - {})", em.as_vec3(input)), Kind::Vec3),
                }
            }
            NodeOp::Threshold { input, cutoff, softness } => {
                let v = em.as_scalar(input);
                if *softness <= 1e-6 {
                    (
                        format!("select(0.0, 1.0, {v} >= {})", f32_lit(*cutoff)),
                        Kind::Scalar,
                    )
                } else {
                    (
                        format!(
                            "smoothstep({}, {}, {})",
                            f32_lit(cutoff - softness * 0.5),
                            f32_lit(cutoff + softness * 0.5),
                            v
                        ),
                        Kind::Scalar,
                    )
                }
            }
            NodeOp::Multiply { a, b, factor } => (
                format!(
                    "mix({}, {} * {}, clamp({}, 0.0, 1.0))",
                    em.as_vec3(a),
                    em.as_vec3(a),
                    em.as_vec3(b),
                    f32_lit(*factor)
                ),
                Kind::Vec3,
            ),
            NodeOp::Screen { a, b, factor } => (
                format!(
                    "mix({}, vec3<f32>(1.0) - (vec3<f32>(1.0) - {}) * (vec3<f32>(1.0) - {}), clamp({}, 0.0, 1.0))",
                    em.as_vec3(a),
                    em.as_vec3(a),
                    em.as_vec3(b),
                    f32_lit(*factor)
                ),
                Kind::Vec3,
            ),
            NodeOp::Overlay { a, b, factor } => (
                format!(
                    "mix({}, overlay3({}, {}), clamp({}, 0.0, 1.0))",
                    em.as_vec3(a),
                    em.as_vec3(a),
                    em.as_vec3(b),
                    f32_lit(*factor)
                ),
                Kind::Vec3,
            ),
            NodeOp::Blend { mode, a, b, factor } => {
                let va = em.as_vec3(a);
                let vb = em.as_vec3(b);
                let vf = f32_lit(*factor);
                if let Some(id) = blend_mode_id(*mode) {
                    (
                        format!(
                            "mix({va}, vec3<f32>(blend1({id}u, {va}.x, {vb}.x), blend1({id}u, {va}.y, {vb}.y), blend1({id}u, {va}.z, {vb}.z)), clamp({vf}, 0.0, 1.0))",
                        ),
                        Kind::Vec3,
                    )
                } else if let Some(ns_id) = non_separable_blend_id(*mode) {
                    (
                        format!(
                            "mix({va}, blend_non_sep({ns_id}u, {va}, {vb}), clamp({vf}, 0.0, 1.0))",
                        ),
                        Kind::Vec3,
                    )
                } else {
                    return Err(unsupported(nid, "blend (unsupported mode)"));
                }
            }
            NodeOp::Levels { input, in_low, in_high, gamma, out_low, out_high } => (
                format!(
                    "clamp({} + ({} - {}) * pow(clamp(({} - {}) / max({} - {}, 1e-5), 0.0, 1.0), max({}, 0.05)), 0.0, 1.0)",
                    f32_lit(*out_low),
                    f32_lit(*out_high),
                    f32_lit(*out_low),
                    em.as_scalar(input),
                    f32_lit(*in_low),
                    f32_lit(*in_high),
                    f32_lit(*in_low),
                    f32_lit(*gamma)
                ),
                Kind::Scalar,
            ),
            NodeOp::MapRange { input, from_min, from_max, to_min, to_max, interp, clamp } => {
                let v = em.as_scalar(input);
                let mut texpr = format!("safe_div({v} - {}, {} - {})", f32_lit(*from_min), f32_lit(*from_max), f32_lit(*from_min));
                if *clamp {
                    texpr = format!("clamp({texpr}, 0.0, 1.0)");
                }
                let fexpr = match interp {
                    MapRangeInterp::Linear => texpr.clone(),
                    MapRangeInterp::Stepped => format!("floor({texpr})"),
                    MapRangeInterp::Smoothstep => format!("smoothstep(0.0, 1.0, clamp({texpr}, 0.0, 1.0))"),
                    MapRangeInterp::Smootherstep => {
                        format!("smootherstep(clamp({texpr}, 0.0, 1.0))")
                    }
                };
                (
                    format!("({} + {} * ({} - {}))", f32_lit(*to_min), fexpr, f32_lit(*to_max), f32_lit(*to_min)),
                    Kind::Scalar,
                )
            }
            NodeOp::BrightContrast { input, bright, contrast } => {
                let c = em.as_vec3(input);
                let br = em.as_scalar(bright);
                let ct = em.as_scalar(contrast);
                (
                    format!("max({c} * (1.0 + {ct}) + ({br} - {ct} * 0.5), vec3<f32>(0.0))"),
                    Kind::Vec3,
                )
            }
            NodeOp::Gamma { input, gamma } => (
                format!("pow(max({}, vec3<f32>(0.0)), {})", em.as_vec3(input), em.as_scalar(gamma)),
                Kind::Vec3,
            ),
            NodeOp::RgbToBw { input } => (format!("lum3({})", em.as_vec3(input)), Kind::Scalar),
            NodeOp::SeparateXyz { input, component } => {
                let v = em.as_vec3(input);
                let ch = ["x", "y", "z"][(*component).min(2) as usize];
                (format!("{v}.{ch}"), Kind::Scalar)
            }
            NodeOp::CombineXyz { x, y, z } => (
                format!("vec3<f32>({}, {}, {})", em.as_scalar(x), em.as_scalar(y), em.as_scalar(z)),
                Kind::Vec3,
            ),
            NodeOp::Fresnel { normal, ior } => {
                let n = normal.as_ref().map(|i| em.as_vec3(i)).unwrap_or_else(|| "normal".into());
                let eta = em.as_scalar(ior);
                (
                    format!("fresnel_dielectric(dot(normalize(incoming), normalize({n})), max({eta}, 1e-5))"),
                    Kind::Scalar,
                )
            }
            NodeOp::LayerWeight { blend, normal, output } => {
                let n = normal.as_ref().map(|i| em.as_vec3(i)).unwrap_or_else(|| "normal".into());
                let b = em.as_scalar(blend);
                match output {
                    LayerWeightOutput::Facing => (
                        format!("(1.0 - layer_facing(dot(normalize(incoming), normalize({n})), {b}))"),
                        Kind::Scalar,
                    ),
                    LayerWeightOutput::Fresnel => (
                        format!("fresnel_dielectric(dot(normalize(incoming), normalize({n})), 1.0 / max(1.0 - {b}, 1e-5))"),
                        Kind::Scalar,
                    ),
                }
            }
            NodeOp::Principled { base_color, emission, emission_strength, .. }
            | NodeOp::OpenPbr { base_color, emission, emission_strength, .. } => {
                let c = em.as_vec3(base_color);
                match emission {
                    Some(e) => {
                        let s = emission_strength
                            .as_ref()
                            .map(|i| em.as_scalar(i))
                            .unwrap_or_else(|| "1.0".into());
                        (format!("({c} + {} * {s})", em.as_vec3(e)), Kind::Vec3)
                    }
                    None => (c, Kind::Vec3),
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
            | NodeOp::EeveeSpecular { base_color: color, .. }
            | NodeOp::Hair { color, .. }
            | NodeOp::PrincipledHair { color, .. }
            | NodeOp::VolumePrincipled { color, .. }
            | NodeOp::VolumeAbsorption { color, .. }
            | NodeOp::VolumeScatter { color, .. }
            | NodeOp::VolumeCoefficients { absorption: color, .. } => (em.as_vec3(color), Kind::Vec3),
            NodeOp::Toon { color, size, smooth, .. } => {
                let c = em.as_vec3(color);
                let sz = em.as_scalar(size);
                let sm = em.as_scalar(smooth);
                (
                    format!("({c} * select(0.0, smoothstep({sz} - {sm}, {sz} + {sm}, dot(normalize(normal), normalize(incoming))), {sm} > 1e-6) + {c} * select(0.0, 1.0, dot(normalize(normal), normalize(incoming)) > {sz} && {sm} <= 1e-6))"),
                    Kind::Vec3,
                )
            }
            NodeOp::Emission { color, strength } => {
                let c = em.as_vec3(color);
                let s = strength.as_ref().map(|i| em.as_scalar(i)).unwrap_or_else(|| "1.0".into());
                (format!("({c} * {s})"), Kind::Vec3)
            }
            NodeOp::Holdout | NodeOp::RayPortal => ("vec3<f32>(0.0)".into(), Kind::Vec3),
            NodeOp::MixShader { fac, a, b } => (
                format!(
                    "mix({}, {}, clamp({}, 0.0, 1.0))",
                    em.as_vec3(a),
                    em.as_vec3(b),
                    em.as_scalar(fac)
                ),
                Kind::Vec3,
            ),
            NodeOp::AddShader { a, b } => (
                format!("({} + {})", em.as_vec3(a), em.as_vec3(b)),
                Kind::Vec3,
            ),
            NodeOp::ShaderToRgb { input } => (em.as_vec3(input), Kind::Vec3),
            NodeOp::OutputAov { input, .. } => em.expr(input),
            NodeOp::OutputLight { surface, volume } => surface
                .as_ref()
                .or(volume.as_ref())
                .map(|i| em.expr(i))
                .unwrap_or_else(|| ("vec3<f32>(1.0)".into(), Kind::Vec3)),
            NodeOp::OutputLineStyle { color, .. } => em.expr(color),
            NodeOp::LightAccumulation => ("ao".into(), Kind::Scalar),
            NodeOp::LightEvaluation => ("vec3<f32>(1.0)".into(), Kind::Vec3),
            NodeOp::ShadowRaycast { .. } => ("ao".into(), Kind::Scalar),
            NodeOp::Gradient { input, stops, interp } => {
                let t = format!("clamp({}, 0.0, 1.0)", em.as_scalar(input));
                let mut sorted: Vec<&GradientStop> = stops.iter().collect();
                sorted.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                if sorted.is_empty() {
                    return Err("[CHECK] wgsl: gradient with no stops".into());
                }
                let stop_col = |s: &GradientStop| match &s.color {
                    ParamValue::Scalar(v) => format!("vec3<f32>({})", f32_lit(*v)),
                    ParamValue::Vec3(c) => {
                        format!("vec3<f32>({}, {}, {})", f32_lit(c[0]), f32_lit(c[1]), f32_lit(c[2]))
                    }
                };
                let mut e = stop_col(sorted[0]);
                for (wi, w) in sorted.windows(2).enumerate() {
                    let (p0, p1) = (f32_lit(w[0].pos), f32_lit(w[1].pos));
                    let f = format!("clamp(({t} - {p0}) / max({p1} - {p0}, 1e-6), 0.0, 1.0)");
                    let seg_expr = match interp {
                        RampInterp::Linear => format!("mix({}, {}, {f})", stop_col(w[0]), stop_col(w[1])),
                        RampInterp::Constant => stop_col(w[0]),
                        RampInterp::Ease => format!("mix({}, {}, ({f} * {f} * (3.0 - 2.0 * {f})))", stop_col(w[0]), stop_col(w[1])),
                        RampInterp::Cardinal | RampInterp::BSpline => {
                            let c_prev = stop_col(sorted[wi.saturating_sub(1)]);
                            let c0 = stop_col(w[0]);
                            let c1 = stop_col(w[1]);
                            let c_next = stop_col(sorted[(wi + 2).min(sorted.len() - 1)]);
                            if *interp == RampInterp::Cardinal {
                                format!("catmull_rom_vec3({c_prev}, {c0}, {c1}, {c_next}, {f})")
                            } else {
                                format!("bspline_vec3({c_prev}, {c0}, {c1}, {c_next}, {f})")
                            }
                        }
                    };
                    e = format!("select({e}, {seg_expr}, {t} > {p0})");
                }
                (format!("select({e}, {}, {t} > {})", stop_col(sorted[sorted.len() - 1]), f32_lit(sorted[sorted.len() - 1].pos)), Kind::Vec3)
            }
            NodeOp::FloatCurve { input, points } => {
                (curve_expr(&em, input, points, nid)?, Kind::Scalar)
            }
            NodeOp::RgbCurves { input, curves } => {
                let c = em.as_vec3(input);
                let parts: Result<Vec<String>, String> = curves
                    .iter()
                    .enumerate()
                    .map(|(ch, pts)| curve_expr_values(&format!("{c}.{}", ["x", "y", "z"][ch]), pts, nid))
                    .collect();
                { let parts = parts?; (format!("vec3<f32>({}, {}, {})", parts[0], parts[1], parts[2]), Kind::Vec3) }
            }
            NodeOp::VectorCurves { input, curves } => {
                let c = em.as_vec3(input);
                let parts: Result<Vec<String>, String> = curves
                    .iter()
                    .enumerate()
                    .map(|(ch, pts)| curve_expr_values(&format!("{c}.{}", ["x", "y", "z"][ch]), pts, nid))
                    .collect();
                { let parts = parts?; (format!("vec3<f32>({}, {}, {})", parts[0], parts[1], parts[2]), Kind::Vec3) }
            }
            NodeOp::Background { color, strength } => {
                let c = em.as_vec3(color);
                let s = em.as_scalar(strength);
                (format!("({c} * {s})"), Kind::Vec3)
            }
            NodeOp::GradientTexture { coord, kind, space } => {
                let v = coord
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| match space {
                        CoordSpace::Uv => "vec3<f32>(uv, 0.0)".into(),
                        _ => "position_obj".into(),
                    });
                let e = match kind {
                    GradientTextureKind::Linear => format!("clamp({v}.x, 0.0, 1.0)"),
                    GradientTextureKind::Quadratic => format!("clamp(max({v}.x, 0.0) * max({v}.x, 0.0), 0.0, 1.0)"),
                    GradientTextureKind::Easing => format!("smoothstep(0.0, 1.0, clamp({v}.x, 0.0, 1.0))"),
                    GradientTextureKind::Diagonal => format!("clamp(({v}.x + {v}.y) * 0.5, 0.0, 1.0)"),
                    GradientTextureKind::Radial => format!("(atan2({v}.y, {v}.x) / 6.2831853 + 0.5)"),
                    GradientTextureKind::QuadraticSphere => format!("(max(0.999999 - length({v}), 0.0) * max(0.999999 - length({v}), 0.0))"),
                    GradientTextureKind::Spherical => format!("max(0.999999 - length({v}), 0.0)"),
                };
                (e, Kind::Scalar)
            }
            NodeOp::TextureCoordinate { output } => match output {
                TexCoordOutput::Uv => ("vec3<f32>(uv, 0.0)".into(), Kind::Vec3),
                TexCoordOutput::Generated => (
                    "clamp((position_obj - bbox_min) / max(bbox_size, vec3<f32>(1e-6)), vec3<f32>(0.0), vec3<f32>(1.0))".into(),
                    Kind::Vec3,
                ),
                TexCoordOutput::Normal => ("normal".into(), Kind::Vec3),
                TexCoordOutput::Reflection => ("reflect(-normalize_or_zero(incoming), normalize_or_zero(normal))".into(), Kind::Vec3),
                _ => ("position_obj".into(), Kind::Vec3),
            },
            NodeOp::AmbientOcclusion => ("ao".into(), Kind::Scalar),
            NodeOp::ObjectInfo { output } => match output {
                ObjectInfoOutput::Index => ("mat_id".into(), Kind::Scalar),
                ObjectInfoOutput::Alpha => ("1.0".into(), Kind::Scalar),
                _ => ("vec3<f32>(0.0)".into(), Kind::Vec3),
            },
            NodeOp::LightFalloff { kind, strength, distance } => {
                let s = em.as_scalar(strength);
                let d = em.as_scalar(distance);
                let e = match kind {
                    LightFalloffKind::Constant => s,
                    LightFalloffKind::Linear => format!("safe_div({s}, max({d}, 1e-4))"),
                    LightFalloffKind::Quadratic => format!("safe_div({s}, max({d} * {d}, 1e-8))"),
                };
                (e, Kind::Scalar)
            }
            NodeOp::SkyTexture { model, sun_elevation, sun_rotation, turbidity, coord } => {
                let fn_name = match model {
                    SkyModel::Preetham => "preetham_sky",
                    SkyModel::Nishita => "nishita_sky",
                    _ => return Err(unsupported(nid, "sky_texture (only preetham and nishita models are supported in WGSL)")),
                };
                let dir = coord
                    .as_ref()
                    .map(|i| format!("normalize_or_zero({})", em.as_vec3(i)))
                    .unwrap_or_else(|| "normalize_or_zero(incoming)".into());
                let sun = super::shader_math::sky_sun_direction(*sun_elevation, *sun_rotation);
                let sun_lit = format!("vec3<f32>({}, {}, {})", f32_lit(sun[0]), f32_lit(sun[1]), f32_lit(sun[2]));
                (
                    format!("{fn_name}({dir}, {sun_lit}, {})", f32_lit(*turbidity)),
                    Kind::Vec3,
                )
            }
            NodeOp::HsvAdjust { input, hue, saturation, value, fac } => {
                let c = em.as_vec3(input);
                let f = fac.as_ref().map(|i| em.as_scalar(i)).unwrap_or_else(|| "1.0".into());
                (
                    format!(
                        "mix({c}, hsv_adjust({c}, {}, {}, {}), clamp({f}, 0.0, 1.0))",
                        em.as_scalar(hue),
                        em.as_scalar(saturation),
                        em.as_scalar(value)
                    ),
                    Kind::Vec3,
                )
            }
            NodeOp::SeparateColor { input, component, mode } => {
                let c = em.as_vec3(input);
                let ch = ["x", "y", "z"][(*component).min(2) as usize];
                let e = match mode {
                    ColorMode::Rgb => format!("{c}.{ch}"),
                    ColorMode::Hsv => format!("rgb_to_hsv({c}).{ch}"),
                    ColorMode::Hsl => format!("rgb_to_hsl({c}).{ch}"),
                };
                (e, Kind::Scalar)
            }
            NodeOp::CombineColor { a, b, c, mode } => {
                let (ea, eb, ec) = (em.as_scalar(a), em.as_scalar(b), em.as_scalar(c));
                let e = match mode {
                    ColorMode::Rgb => format!("vec3<f32>({ea}, {eb}, {ec})"),
                    ColorMode::Hsv => format!("hsv_to_rgb(vec3<f32>({ea}, {eb}, {ec}))"),
                    ColorMode::Hsl => format!("hsl_to_rgb(vec3<f32>({ea}, {eb}, {ec}))"),
                };
                (e, Kind::Vec3)
            }
            NodeOp::NormalDot { a, b } => (
                format!("dot(normalize_or_zero({}), normalize_or_zero({}))", em.as_vec3(a), em.as_vec3(b)),
                Kind::Scalar,
            ),
            NodeOp::NormalMap { color, strength, normal, space } => {
                let enc = em.as_vec3(color);
                let s = em.as_scalar(strength);
                let n = normal.as_ref().map(|i| em.as_vec3(i)).unwrap_or_else(|| "normal".into());
                let e = match space {
                    NormalMapSpace::Tangent => format!(
                        "normalize_or_zero(tangent * ((2.0 * {enc}.x - 1.0) * {s}) + bitangent * ((2.0 * {enc}.y - 1.0) * {s}) + {n} * (2.0 * {enc}.z - 1.0))"
                    ),
                    NormalMapSpace::Object | NormalMapSpace::World => format!(
                        "normalize_or_zero(vec3<f32>((2.0 * {enc}.x - 1.0) * {s}, (2.0 * {enc}.y - 1.0) * {s}, 2.0 * {enc}.z - 1.0))"
                    ),
                };
                (e, Kind::Vec3)
            }
            NodeOp::Bevel { .. } => {
                return Err(unsupported(nid, "bevel (CPU bake edge-wear proxy only; unsupported in WGSL)"));
            }
            NodeOp::VectorTransform { vector, kind, convert_from: _, convert_to: _ } => {
                let v = em.as_vec3(vector);
                let e = if matches!(kind, VectorTransformKind::Normal) {
                    format!("normalize_or_zero({v})")
                } else {
                    v
                };
                (e, Kind::Vec3)
            }
            NodeOp::Displacement { height, mid_level, scale } => (
                format!(
                    "(({} - {}) * {})",
                    em.as_scalar(height),
                    em.as_scalar(mid_level),
                    em.as_scalar(scale)
                ),
                Kind::Scalar,
            ),
            NodeOp::VectorDisplacement { height, dir, mid_level, scale } => {
                let d = dir.as_ref().map(|i| em.as_vec3(i)).unwrap_or_else(|| "normal".into());
                (
                    format!(
                        "(normalize_or_zero({d}) * (({} - {}) * {}))",
                        em.as_scalar(height),
                        em.as_scalar(mid_level),
                        em.as_scalar(scale)
                    ),
                    Kind::Vec3,
                )
            }
            NodeOp::MixRotation { a, b, t } => (
                format!(
                    "mix_rotation_op({}, {}, {})",
                    em.as_vec3(a),
                    em.as_vec3(b),
                    em.as_scalar(t)
                ),
                Kind::Vec3,
            ),
            NodeOp::Mapping { vector, location, rotation, scale, vector_type, space } => {
                let v = vector
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| match space {
                        CoordSpace::Uv => "vec3<f32>(uv, 0.0)".into(),
                        _ => "position_obj".into(),
                    });
                let loc = location
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| "vec3<f32>(0.0)".into());
                let rot = rotation
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| "vec3<f32>(0.0)".into());
                let sc = scale
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| "vec3<f32>(1.0)".into());
                let e = match vector_type {
                    MappingType::Point => format!("(euler_xyz_rotate(({v} * {sc}), {rot}) + {loc})"),
                    MappingType::Vector => format!("euler_xyz_rotate(({v} * {sc}), {rot})"),
                    MappingType::Normal => {
                        format!("normalize_or_zero(euler_xyz_rotate(vec3<f32>(safe_div({v}.x, {sc}.x), safe_div({v}.y, {sc}.y), safe_div({v}.z, {sc}.z)), {rot}))")
                    }
                    MappingType::Texture => {
                        format!("vec3<f32>(safe_div(inv_euler_xyz_rotate({v} - {loc}, {rot}).x, {sc}.x), safe_div(inv_euler_xyz_rotate({v} - {loc}, {rot}).y, {sc}.y), safe_div(inv_euler_xyz_rotate({v} - {loc}, {rot}).z, {sc}.z))")
                    }
                };
                (e, Kind::Vec3)
            }
            NodeOp::UvMap { .. } => ("vec3<f32>(uv, 0.0)".into(), Kind::Vec3),
            NodeOp::ColorAttribute { .. } => ("vec3<f32>(1.0)".into(), Kind::Vec3),
            NodeOp::CheckerTexture { coord, color1, color2, scale, output, space } => {
                let c = coord
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| match space {
                        CoordSpace::Uv => "vec3<f32>(uv, 0.0)".into(),
                        _ => "position_obj".into(),
                    });
                let fac = format!("checker_fac({c}, {})", f32_lit(*scale));
                match output {
                    TextureColorOrFac::Fac => (fac, Kind::Scalar),
                    TextureColorOrFac::Color => (
                        format!("mix({}, {}, {fac})", em.as_vec3(color1), em.as_vec3(color2)),
                        Kind::Vec3,
                    ),
                }
            }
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
            } => {
                let c = coord
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| match space {
                        CoordSpace::Uv => "vec3<f32>(uv, 0.0)".into(),
                        _ => "position_obj".into(),
                    });
                let mf = format!(
                    "brick_mortar_fac({c}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {})",
                    f32_lit(*scale),
                    f32_lit(*brick_width),
                    f32_lit(*row_height),
                    f32_lit(*offset),
                    (*offset_frequency).max(1),
                    f32_lit(*squash),
                    (*squash_frequency).max(1),
                    f32_lit(*mortar_size),
                    f32_lit(*mortar_smooth),
                    f32_lit(*bias),
                    f32_lit(*seed as f32),
                );
                match output {
                    TextureColorOrFac::Fac => (format!("{mf}.x"), Kind::Scalar),
                    TextureColorOrFac::Color => (
                        format!(
                            "mix(mix({}, {}, {mf}.y), {}, {mf}.x)",
                            em.as_vec3(color1),
                            em.as_vec3(color2),
                            em.as_vec3(mortar)
                        ),
                        Kind::Vec3,
                    ),
                }
            }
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
            } => {
                let c = coord
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| match space {
                        CoordSpace::Uv => "vec3<f32>(uv, 0.0)".into(),
                        _ => "position_obj".into(),
                    });
                let wt = match wave_type {
                    WaveType::Bands => 0,
                    WaveType::Rings => 1,
                };
                let wd = match direction {
                    WaveDirection::X => 0,
                    WaveDirection::Y => 1,
                    WaveDirection::Z => 2,
                    WaveDirection::Diagonal | WaveDirection::Spherical => 3,
                };
                let wp = match wave_profile {
                    WaveProfile::Sin => 0,
                    WaveProfile::Saw => 1,
                    WaveProfile::Tri => 2,
                };
                (
                    format!(
                        "wave_tex_fac({c}, {wt}, {wd}, {wp}, {}, {}, {}, {}, {}, {}, {})",
                        f32_lit(*scale),
                        f32_lit(*distortion),
                        f32_lit(*detail),
                        f32_lit(*detail_scale),
                        f32_lit(*detail_roughness),
                        f32_lit(*phase_offset),
                        f32_lit(*seed as f32),
                    ),
                    Kind::Scalar,
                )
            }
            NodeOp::GaborTexture {
                coord,
                gabor_type,
                scale,
                frequency,
                anisotropy,
                orientation,
                space,
                seed,
            } => {
                let c = coord
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| match space {
                        CoordSpace::Uv => "vec3<f32>(uv, 0.0)".into(),
                        _ => "position_obj".into(),
                    });
                let freq = frequency.max(0.1);
                let bw = (1.0 + anisotropy.clamp(0.0, 1.0) * 2.0) * 0.65;
                let angle = orientation[1].atan2(orientation[0]);
                let p = format!("({c} * {})", f32_lit(*scale));
                match gabor_type {
                    GaborType::Dim2 => (
                        format!(
                            "gabor_tex_fac(({p}).x * {}, ({p}).y * {}, {}, {}, {})",
                            f32_lit(freq),
                            f32_lit(freq),
                            f32_lit(angle),
                            f32_lit(bw),
                            f32_lit(*seed as f32),
                        ),
                        Kind::Scalar,
                    ),
                    GaborType::Dim3 => {
                        let d_len = (orientation[0] * orientation[0]
                            + orientation[1] * orientation[1]
                            + orientation[2] * orientation[2])
                            .sqrt();
                        let dir = if d_len > 1e-8 {
                            [orientation[0] / d_len, orientation[1] / d_len, orientation[2] / d_len]
                        } else {
                            [1.0, 0.0, 0.0]
                        };
                        let px = [dir[1] - dir[2], dir[2] - dir[0], dir[0] - dir[1]];
                        let p_len = (px[0] * px[0] + px[1] * px[1] + px[2] * px[2]).sqrt();
                        let perp = if p_len > 1e-8 {
                            [px[0] / p_len, px[1] / p_len, px[2] / p_len]
                        } else {
                            [0.0, 1.0, 0.0]
                        };
                        (
                            format!(
                                "gabor_tex_fac(dot({p}, vec3<f32>({}, {}, {})) * {}, dot({p}, vec3<f32>({}, {}, {})) * {}, 0.0, {}, {})",
                                f32_lit(dir[0]),
                                f32_lit(dir[1]),
                                f32_lit(dir[2]),
                                f32_lit(freq),
                                f32_lit(perp[0]),
                                f32_lit(perp[1]),
                                f32_lit(perp[2]),
                                f32_lit(freq),
                                f32_lit(bw),
                                f32_lit(*seed as f32),
                            ),
                            Kind::Scalar,
                        )
                    }
                }
            }
            NodeOp::VectorRotate { vector, rotation, angle, mode } => {
                let v = em.as_vec3(vector);
                let r = rotation
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| "vec3<f32>(0.0)".into());
                let a = angle
                    .as_ref()
                    .map(|i| em.as_scalar(i))
                    .unwrap_or_else(|| "0.0".into());
                let m = match mode {
                    VectorRotateMode::EulerXyz => 0,
                    VectorRotateMode::AxisAngle => 1,
                    VectorRotateMode::Quaternion => 2,
                };
                (format!("vector_rotate_op({v}, {r}, {a}, {m})"), Kind::Vec3)
            }
            NodeOp::WhiteNoise { coord, seed, space } => {
                let c = coord
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| match space {
                        CoordSpace::Uv => "vec3<f32>(uv, 0.0)".into(),
                        _ => "position_obj".into(),
                    });
                (format!("wave_hash3({c}, {})", f32_lit(*seed as f32)), Kind::Scalar)
            }
            NodeOp::Cells { coord, scale, jitter, seed, mode, smoothness, space } => {
                let c = coord
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| match space {
                        CoordSpace::Uv => "vec3<f32>(uv, 0.0)".into(),
                        _ => "position_obj".into(),
                    });
                let cm = match mode {
                    CellMode::F1 => 0u32,
                    CellMode::F2MinusF1 | CellMode::DistanceToEdge => 3u32,
                    CellMode::SmoothF1 => 2u32,
                    CellMode::CellId | CellMode::NSphereRadius => 0u32,
                };
                (
                    format!(
                        "voronoi_cells_eval({c}, {}, {}, {}, {cm}u, {})",
                        f32_lit(*scale),
                        f32_lit(*jitter),
                        f32_lit(*seed as f32),
                        f32_lit(*smoothness),
                    ),
                    Kind::Scalar,
                )
            }
            NodeOp::ParticleInfo { output } => match output {
                ParticleInfoOutput::Index => ("mat_id".into(), Kind::Scalar),
                ParticleInfoOutput::Random => ("wave_hash3(position_obj, mat_id + 131.0)".into(), Kind::Scalar),
                ParticleInfoOutput::Age | ParticleInfoOutput::Lifetime => ("0.0".into(), Kind::Scalar),
                ParticleInfoOutput::Size => ("1.0".into(), Kind::Scalar),
                ParticleInfoOutput::Location => ("position_obj".into(), Kind::Vec3),
                ParticleInfoOutput::Velocity | ParticleInfoOutput::AngularVelocity => ("vec3<f32>(0.0)".into(), Kind::Vec3),
            },
            NodeOp::PointInfo { output } => match output {
                PointInfoOutput::Position => ("position_obj".into(), Kind::Vec3),
                PointInfoOutput::Radius => ("0.05".into(), Kind::Scalar),
                PointInfoOutput::Random => ("wave_hash3(position_obj, 157.0)".into(), Kind::Scalar),
            },
            NodeOp::UvAlongStroke { use_tips } => {
                let v = if *use_tips { "clamp(boundary_dist, 0.0, 1.0)" } else { "uv.y" };
                (format!("vec3<f32>(uv.x, {v}, 0.0)"), Kind::Vec3)
            }
            NodeOp::Squeeze { value, width, center } => {
                let v = em.as_scalar(value);
                let w = width.as_ref().map(|i| em.as_scalar(i)).unwrap_or_else(|| "1.0".into());
                let c = center.as_ref().map(|i| em.as_scalar(i)).unwrap_or_else(|| "0.0".into());
                (format!("(1.0 / (1.0 + exp(-clamp(({v} - {c}) * {w}, -40.0, 40.0))))"), Kind::Scalar)
            }
            NodeOp::RadialTiling { coord, sides, roundness, normalize, space } => {
                let c = coord
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| match space {
                        CoordSpace::Uv => "vec3<f32>(uv, 0.0)".into(),
                        _ => "position_obj".into(),
                    });
                (
                    format!(
                        "radial_tiling_eval({c}, {}, {}, {}u)",
                        f32_lit(*sides),
                        f32_lit(*roundness),
                        if *normalize { 1u32 } else { 0u32 },
                    ),
                    Kind::Vec3,
                )
            }
            NodeOp::MagicTexture { coord, scale, distortion, depth, space } => {
                let c = coord
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| match space {
                        CoordSpace::Uv => "vec3<f32>(uv, 0.0)".into(),
                        _ => "position_obj".into(),
                    });
                (
                    format!(
                        "magic_tex_rgb({c}, {}, {}, {}u)",
                        f32_lit(*scale),
                        f32_lit(*distortion),
                        (*depth).min(7),
                    ),
                    Kind::Vec3,
                )
            }
            NodeOp::Bump { height, strength, distance, normal } => {
                let base_n = normal
                    .as_ref()
                    .map(|i| format!("normalize_or_zero({})", em.as_vec3(i)))
                    .unwrap_or_else(|| "normalize_or_zero(normal)".into());
                let s_expr = em.as_scalar(strength);
                let d_expr = em.as_scalar(distance);
                if let Some(hid) = height.referenced_node() {
                    // Collect transitive dependencies of `hid` in topological order.
                    let mut needed: std::collections::HashSet<String> = std::collections::HashSet::new();
                    let mut stack = vec![hid.to_string()];
                    while let Some(cur) = stack.pop() {
                        if needed.insert(cur.clone()) {
                            if let Some(node) = expanded.nodes.get(&cur) {
                                let mut inps = Vec::new();
                                node.collect_inputs(&mut inps);
                                for inp in inps {
                                    if let Some(dep) = inp.referenced_node() {
                                        stack.push(dep.to_string());
                                    }
                                }
                            }
                        }
                    }
                    let h_var = format!("bump_h_{var}");
                    let mut helper = format!(
                        "fn {h_var}(params: GraphParams, position_obj: vec3<f32>, normal: vec3<f32>, tangent: vec3<f32>, bitangent: vec3<f32>, bent_normal: vec3<f32>, incoming: vec3<f32>, uv: vec2<f32>, ao: f32, curvature: f32, thickness: f32, axis_height: f32, boundary_dist: f32, mat_id: f32, bbox_min: vec3<f32>, bbox_size: vec3<f32>) -> f32 {{\n"
                    );
                    for dep_id in &order {
                        if needed.contains(dep_id) {
                            if let Some(l) = node_lines.get(dep_id) {
                                helper.push_str(l);
                                helper.push('\n');
                            }
                        }
                    }
                    helper.push_str(&format!("  return {};\n}}\n", em.as_scalar(height)));
                    bump_helpers.push(helper);
                    bump_prelude.push(format!(
                        "  let b_eps_{var} = max(abs({d_expr}) * 0.01, 0.0001);\n  let b_h0_{var} = {};\n  let b_ht_{var} = {h_var}(params, position_obj + tangent * b_eps_{var}, normal, tangent, bitangent, bent_normal, incoming, uv + vec2<f32>(b_eps_{var}, 0.0), ao, curvature, thickness, axis_height, boundary_dist, mat_id, bbox_min, bbox_size);\n  let b_hb_{var} = {h_var}(params, position_obj + bitangent * b_eps_{var}, normal, tangent, bitangent, bent_normal, incoming, uv + vec2<f32>(0.0, b_eps_{var}), ao, curvature, thickness, axis_height, boundary_dist, mat_id, bbox_min, bbox_size);\n  let b_g_{var} = ((b_ht_{var} - b_h0_{var}) / b_eps_{var}) * tangent + ((b_hb_{var} - b_h0_{var}) / b_eps_{var}) * bitangent;",
                        em.as_scalar(height)
                    ));
                    (
                        format!("normalize_or_zero({base_n} - ({s_expr}) * ({d_expr}) * b_g_{var})"),
                        Kind::Vec3,
                    )
                } else {
                    (base_n, Kind::Vec3)
                }
            }
            NodeOp::ImageTexture { image, coord, .. } => {
                let mut img = image.clone();
                if img.pixels.is_empty() && img.source_path.is_some() {
                    let _ = img.load_from_source_path(None);
                }
                let (tw, th, rgba_f32) = if img.width > 0 && img.height > 0 && !img.pixels.is_empty() {
                    let n = (img.width as usize) * (img.height as usize);
                    let mut out_px = Vec::with_capacity(n);
                    for i in 0..n {
                        let rgb = img.pixels.get(i).copied().unwrap_or([0.0, 0.0, 0.0]);
                        let a = img.alpha.get(i).copied().unwrap_or(1.0);
                        out_px.push([rgb[0], rgb[1], rgb[2], a]);
                    }
                    (img.width, img.height, out_px)
                } else {
                    (1, 1, vec![[0.0, 0.0, 0.0, 1.0]])
                };
                let binding = textures.len() as u32;
                tex_decls.push_str(&format!("@group(1) @binding({binding}) var tex_{binding}: texture_2d<f32>;\n"));
                textures.push(WgslTextureBinding {
                    binding,
                    width: tw,
                    height: th,
                    rgba_f32,
                    is_env: false,
                });
                let uv_expr = coord
                    .as_ref()
                    .map(|i| format!("{}.xy", em.as_vec3(i)))
                    .unwrap_or_else(|| "uv".into());
                let ext_mode = match img.extension {
                    crate::ir::ImageExtension::Repeat => 0u32,
                    crate::ir::ImageExtension::Extend => 1u32,
                    crate::ir::ImageExtension::Clip => 2u32,
                    crate::ir::ImageExtension::Mirror => 3u32,
                };
                (
                    format!("tex_sample_2d(tex_{binding}, {uv_expr}, {ext_mode}u)"),
                    Kind::Vec3,
                )
            }
            NodeOp::EnvironmentTexture { image, coord, projection, .. } => {
                let mut img = image.clone();
                if img.pixels.is_empty() && img.source_path.is_some() {
                    let _ = img.load_from_source_path(None);
                }
                let (tw, th, rgba_f32) = if img.width > 0 && img.height > 0 && !img.pixels.is_empty() {
                    let n = (img.width as usize) * (img.height as usize);
                    let mut out_px = Vec::with_capacity(n);
                    for i in 0..n {
                        let rgb = img.pixels.get(i).copied().unwrap_or([0.0, 0.0, 0.0]);
                        let a = img.alpha.get(i).copied().unwrap_or(1.0);
                        out_px.push([rgb[0], rgb[1], rgb[2], a]);
                    }
                    (img.width, img.height, out_px)
                } else {
                    (1, 1, vec![[0.0, 0.0, 0.0, 1.0]])
                };
                let binding = textures.len() as u32;
                tex_decls.push_str(&format!("@group(1) @binding({binding}) var tex_{binding}: texture_2d<f32>;\n"));
                textures.push(WgslTextureBinding {
                    binding,
                    width: tw,
                    height: th,
                    rgba_f32,
                    is_env: true,
                });
                let dir_expr = coord
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| "normalize_or_zero(incoming)".into());
                let proj_mode = match projection {
                    crate::ir::EnvProjection::Equirectangular => 0u32,
                    crate::ir::EnvProjection::MirrorBall => 1u32,
                };
                (
                    format!("tex_sample_env(tex_{binding}, {dir_expr}, {proj_mode}u)"),
                    Kind::Vec3,
                )
            }
            NodeOp::Noise { scale, octaves, coord, .. } => {
                let p = coord
                    .as_ref()
                    .map(|i| em.as_vec3(i))
                    .unwrap_or_else(|| "pos".into());
                let s = scale.max(1e-4);
                let oct = (*octaves).clamp(1, 8);
                (
                    format!("blender_noise_fbm_3d({p} * {s:.6}, {oct}u)"),
                    Kind::Scalar,
                )
            }
            other => {
                let op_name = format!("{other:?}");
                let op_name = op_name.split('(').next().unwrap_or("op").to_ascii_lowercase();
                return Err(unsupported(nid, &op_name));
            }
        };
        em.kinds.insert(nid.clone(), kind);
        let pre_len = em.lines.len();
        for p in bump_prelude.drain(..) {
            em.lines.push(p);
        }
        em.emit(&var, kind, expr);
        node_lines.insert(nid.clone(), em.lines[pre_len..].join("\n"));
    }

    let out_expr = |em: &Emitter, inp: &NodeInput, vec_out: bool| -> String {
        if vec_out {
            em.as_vec3(inp)
        } else {
            em.as_scalar(inp)
        }
    };
    let mut wgsl = String::new();
    wgsl.push_str("// Generated by Aetheria MaterialGraph WGSL compiler (K-MAT9 partial).\n");
    wgsl.push_str(HELPERS);
    wgsl.push_str(EXTRA_HELPERS);
    wgsl.push_str(SKY_HELPERS);
    wgsl.push_str(HSV_HELPERS);
    if !textures.is_empty() {
        wgsl.push_str(TEX_HELPERS);
        wgsl.push_str(&tex_decls);
    }
    wgsl.push_str("fn layer_facing(cosi: f32, blend_in: f32) -> f32 {\n  var f = abs(cosi);\n  if (blend_in != 0.5) {\n    var b = clamp(blend_in, 0.0, 0.99999);\n    if (b < 0.5) { b = 2.0 * b; } else { b = 0.5 / (1.0 - b); }\n    f = pow(f, b);\n  }\n  return f;\n}\nfn smootherstep(x_in: f32) -> f32 {\n  let t = clamp(x_in, 0.0, 1.0);\n  return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);\n}\n");
    wgsl.push_str("struct GraphParams {\n");
    wgsl.push_str(&param_decls);
    wgsl.push_str("}\nstruct GraphOut {\n  base_color: vec3<f32>,\n  roughness: f32,\n  metallic: f32,\n  height: f32,\n  ao: f32,\n  emissive: vec3<f32>,\n  opacity: f32,\n  normal: vec3<f32>,\n  ior: f32,\n  subsurface_weight: f32,\n  transmission_weight: f32,\n  coat_weight: f32,\n  coat_roughness: f32,\n  sheen_weight: f32,\n  specular_ior_level: f32,\n  anisotropic: f32,\n  thin_film_thickness: f32,\n  thin_film_ior: f32,\n}\n");
    for bh in &bump_helpers {
        wgsl.push_str(bh);
    }
    wgsl.push_str("fn eval_graph(params: GraphParams, position_obj: vec3<f32>, normal: vec3<f32>, tangent: vec3<f32>, bitangent: vec3<f32>, bent_normal: vec3<f32>, incoming: vec3<f32>, uv: vec2<f32>, ao: f32, curvature: f32, thickness: f32, axis_height: f32, boundary_dist: f32, mat_id: f32, bbox_min: vec3<f32>, bbox_size: vec3<f32>) -> GraphOut {\n");
    for line in &em.lines {
        wgsl.push_str(line);
        wgsl.push('\n');
    }
    let o = &expanded.outputs;
    let pr_node = o.base_color.referenced_node().and_then(|id| expanded.nodes.get(id));
    let pr_sockets = pr_node.and_then(|n| match n {
        NodeOp::Principled { metallic, roughness, alpha, normal, .. } => {
            Some((metallic.as_ref(), roughness.as_ref(), alpha.as_ref(), normal.as_ref()))
        }
        NodeOp::OpenPbr { metallic, roughness, .. } => {
            Some((metallic.as_ref(), roughness.as_ref(), None, None))
        }
        _ => None,
    });
    let pr_lobe = |pick: fn(&NodeOp) -> Option<&NodeInput>, default_lit: &str| -> String {
        pr_node
            .and_then(pick)
            .map(|i| em.as_scalar(i))
            .unwrap_or_else(|| default_lit.into())
    };
    let resolve_wgsl_scalar = |out_inp: &NodeInput, pr_sock: Option<&NodeInput>| -> String {
        if let Some(ref_id) = out_inp.referenced_node() {
            if o.base_color.referenced_node() == Some(ref_id) {
                if let Some(s) = pr_sock {
                    return em.as_scalar(s);
                }
            }
            return out_expr(&em, out_inp, false);
        }
        if let Some(s) = pr_sock {
            if matches!(out_inp, NodeInput::Scalar(_)) {
                return em.as_scalar(s);
            }
        }
        out_expr(&em, out_inp, false)
    };
    let wgsl_opacity = match &o.opacity {
        Some(op) if op.referenced_node() == o.base_color.referenced_node() => {
            pr_sockets.and_then(|s| s.2).map(|i| em.as_scalar(i)).unwrap_or_else(|| em.as_scalar(op))
        }
        Some(op) => em.as_scalar(op),
        None => pr_sockets.and_then(|s| s.2).map(|i| em.as_scalar(i)).unwrap_or_else(|| "1.0".into()),
    };
    let wgsl_normal = o
        .normal
        .as_ref()
        .or_else(|| pr_sockets.and_then(|s| s.3))
        .map(|i| format!("normalize_or_zero({})", em.as_vec3(i)))
        .unwrap_or_else(|| "normal".into());
    wgsl.push_str(&format!(
        "  return GraphOut(vec3<f32>({bc}), {rg}, {mt}, {ht}, {ao}, vec3<f32>({em}), {op}, {nr}, {ior}, {sss}, {tr}, {cw}, {cr}, {sw}, {sp}, {an}, {tft}, {tfi});\n}}\n",
        bc = out_expr(&em, &o.base_color, true),
        rg = resolve_wgsl_scalar(&o.roughness, pr_sockets.and_then(|s| s.1)),
        mt = resolve_wgsl_scalar(&o.metallic, pr_sockets.and_then(|s| s.0)),
        ht = out_expr(&em, &o.height, false),
        ao = out_expr(&em, &o.ao, false),
        em = o.emissive.as_ref().map(|i| em.as_vec3(i)).unwrap_or_else(|| "vec3<f32>(0.0)".into()),
        op = wgsl_opacity,
        nr = wgsl_normal,
        ior = pr_lobe(|n| match n { NodeOp::Principled { ior, .. } | NodeOp::OpenPbr { ior, .. } => ior.as_ref(), _ => None }, "1.5"),
        sss = pr_lobe(|n| match n { NodeOp::Principled { subsurface_weight, .. } => subsurface_weight.as_ref(), _ => None }, "0.0"),
        tr = pr_lobe(|n| match n { NodeOp::Principled { transmission_weight, .. } | NodeOp::OpenPbr { transmission: transmission_weight, .. } => transmission_weight.as_ref(), _ => None }, "0.0"),
        cw = pr_lobe(|n| match n { NodeOp::Principled { coat_weight, .. } | NodeOp::OpenPbr { coat_weight, .. } => coat_weight.as_ref(), _ => None }, "0.0"),
        cr = pr_lobe(|n| match n { NodeOp::Principled { coat_roughness, .. } | NodeOp::OpenPbr { coat_roughness, .. } => coat_roughness.as_ref(), _ => None }, "0.03"),
        sw = pr_lobe(|n| match n { NodeOp::Principled { sheen_weight, .. } | NodeOp::OpenPbr { sheen_weight, .. } => sheen_weight.as_ref(), _ => None }, "0.0"),
        sp = pr_lobe(|n| match n { NodeOp::Principled { specular_ior_level, .. } => specular_ior_level.as_ref(), _ => None }, "0.5"),
        an = pr_lobe(|n| match n { NodeOp::Principled { anisotropic, .. } => anisotropic.as_ref(), _ => None }, "0.0"),
        tft = pr_lobe(|n| match n { NodeOp::Principled { thin_film_thickness, .. } => thin_film_thickness.as_ref(), _ => None }, "0.0"),
        tfi = pr_lobe(|n| match n { NodeOp::Principled { thin_film_ior, .. } => thin_film_ior.as_ref(), _ => None }, "1.33"),
    ));
    Ok(CompiledWgslMaterial { wgsl, textures })
}

fn curve_expr(em: &Emitter, input: &NodeInput, points: &[[f32; 2]], nid: &str) -> Result<String, String> {
    let v = em.as_scalar(input);
    curve_expr_values(&v, points, nid)
}

fn curve_expr_values(x_expr: &str, points: &[[f32; 2]], nid: &str) -> Result<String, String> {
    if points.len() < 2 {
        return Err(format!("[CHECK] wgsl: curve node '{nid}' needs >= 2 points"));
    }
    // Piecewise-linear WGSL selection (Catmull-Rom tangents are CPU-bake only).
    let mut e = f32_lit(points[points.len() - 1][1]);
    for w in points.windows(2).rev() {
        let (x0, y0) = (f32_lit(w[0][0]), f32_lit(w[0][1]));
        let (x1, y1) = (f32_lit(w[1][0]), f32_lit(w[1][1]));
        let t = format!("clamp(({x_expr} - {x0}) / max({x1} - {x0}, 1e-6), 0.0, 1.0)");
        e = format!("select({e}, mix({y0}, {y1}, {t}), {x_expr} > {x0})");
    }
    Ok(format!("select({}, {e}, {x_expr} > {})", f32_lit(points[0][1]), f32_lit(points[0][0])))
}

const HSV_HELPERS: &str = r#"
fn rgb_to_hsv(c: vec3<f32>) -> vec3<f32> {
  let mx = max(c.x, max(c.y, c.z));
  let mn = min(c.x, min(c.y, c.z));
  let d = mx - mn;
  var h = 0.0;
  if (d > 1e-12) {
    if (mx == c.x) { h = (c.y - c.z) / d; if (h < 0.0) { h += 6.0; } }
    else if (mx == c.y) { h = (c.z - c.x) / d + 2.0; }
    else { h = (c.x - c.y) / d + 4.0; }
    h /= 6.0;
  }
  let s = select(0.0, d / mx, mx > 1e-12);
  return vec3<f32>(h, s, mx);
}
fn hsv_to_rgb(hsv: vec3<f32>) -> vec3<f32> {
  let h = (hsv.x - floor(hsv.x)) * 6.0;
  let c = hsv.z * clamp(hsv.y, 0.0, 1.0);
  let x = c * (1.0 - abs(((h % 2.0) - 1.0)));
  let m = hsv.z - c;
  var rgb = vec3<f32>(0.0);
  if (h < 1.0) { rgb = vec3<f32>(c, x, 0.0); }
  else if (h < 2.0) { rgb = vec3<f32>(x, c, 0.0); }
  else if (h < 3.0) { rgb = vec3<f32>(0.0, c, x); }
  else if (h < 4.0) { rgb = vec3<f32>(0.0, x, c); }
  else if (h < 5.0) { rgb = vec3<f32>(x, 0.0, c); }
  else { rgb = vec3<f32>(c, 0.0, x); }
  return rgb + vec3<f32>(m);
}
fn rgb_to_hsl(c: vec3<f32>) -> vec3<f32> {
  let mx = max(c.x, max(c.y, c.z));
  let mn = min(c.x, min(c.y, c.z));
  let d = mx - mn;
  let l = (mx + mn) * 0.5;
  var s = 0.0;
  if (d > 1e-12) { s = clamp(d / max(1.0 - abs(2.0 * l - 1.0), 1e-12), 0.0, 1.0); }
  return vec3<f32>(rgb_to_hsv(c).x, s, l);
}
fn hsl_to_rgb(hsl: vec3<f32>) -> vec3<f32> {
  let l = hsl.z;
  let c = (1.0 - abs(2.0 * l - 1.0)) * clamp(hsl.y, 0.0, 1.0);
  let h6 = (hsl.x - floor(hsl.x)) * 6.0;
  let x = c * (1.0 - abs(((h6 % 2.0) - 1.0)));
  let m = l - c * 0.5;
  var rgb = vec3<f32>(0.0);
  if (h6 < 1.0) { rgb = vec3<f32>(c, x, 0.0); }
  else if (h6 < 2.0) { rgb = vec3<f32>(x, c, 0.0); }
  else if (h6 < 3.0) { rgb = vec3<f32>(0.0, c, x); }
  else if (h6 < 4.0) { rgb = vec3<f32>(0.0, x, c); }
  else if (h6 < 5.0) { rgb = vec3<f32>(x, 0.0, c); }
  else { rgb = vec3<f32>(c, 0.0, x); }
  return rgb + vec3<f32>(m);
}
fn blend_non_sep(mode: u32, a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
  let ha = rgb_to_hsv(max(a, vec3<f32>(0.0)));
  let hb = rgb_to_hsv(max(b, vec3<f32>(0.0)));
  if (mode == 0u) { return hsv_to_rgb(vec3<f32>(hb.x, ha.y, ha.z)); }
  if (mode == 1u) { return hsv_to_rgb(vec3<f32>(ha.x, hb.y, ha.z)); }
  if (mode == 2u) { return hsv_to_rgb(vec3<f32>(hb.x, hb.y, ha.z)); }
  return hsv_to_rgb(vec3<f32>(ha.x, ha.y, hb.z));
}
fn catmull_rom_vec3(p0: vec3<f32>, p1: vec3<f32>, p2: vec3<f32>, p3: vec3<f32>, t: f32) -> vec3<f32> {
  let t2 = t * t;
  let t3 = t2 * t;
  return clamp(0.5 * ((2.0 * p1) + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3), vec3<f32>(0.0), vec3<f32>(1.0));
}
fn bspline_vec3(p0: vec3<f32>, p1: vec3<f32>, p2: vec3<f32>, p3: vec3<f32>, t: f32) -> vec3<f32> {
  let it = 1.0 - t;
  let b0 = (it * it * it) / 6.0;
  let b1 = (3.0 * t * t * t - 6.0 * t * t + 4.0) / 6.0;
  let b2 = (-3.0 * t * t * t + 3.0 * t * t + 3.0 * t + 1.0) / 6.0;
  let b3 = (t * t * t) / 6.0;
  return clamp(p0 * b0 + p1 * b1 + p2 * b2 + p3 * b3, vec3<f32>(0.0), vec3<f32>(1.0));
}
fn magic_tex_rgb(c: vec3<f32>, sc: f32, dist: f32, depth: u32) -> vec3<f32> {
  let p = c * sc;
  var x = sin((p.x + p.y + p.z) * 5.0);
  var y = cos((-p.x + p.y - p.z) * 5.0);
  var z = -cos((-p.x - p.y + p.z) * 5.0);
  if (depth > 0u) {
    let d = dist * 0.1;
    for (var i = 0u; i < depth; i = i + 1u) {
      let nx = cos(y * 5.0 + z * 5.0);
      let ny = sin(x * 5.0 - z * 5.0);
      let nz = cos(x * 5.0 + y * 5.0);
      x = mix(x, nx, d);
      y = mix(y, ny, d);
      z = mix(z, nz, d);
    }
  }
  return clamp(vec3<f32>(x, y, z) * 0.5 + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0));
}
fn voronoi_hash33(p: vec3<f32>, seed: f32) -> vec3<f32> {
  return vec3<f32>(
    wave_hash3(p, seed + 1.0),
    wave_hash3(p, seed + 17.0),
    wave_hash3(p, seed + 53.0)
  );
}
fn voronoi_cells_eval(c: vec3<f32>, sc: f32, jit: f32, seed: f32, mode: u32, sm: f32) -> f32 {
  let p = c * sc;
  let ip = floor(p);
  let fp = p - ip;
  var f1 = 8.0;
  var f2 = 8.0;
  var sf1 = 0.0;
  let h = clamp(sm * 0.5, 0.0, 0.5);
  for (var dz = -1; dz <= 1; dz = dz + 1) {
    for (var dy = -1; dy <= 1; dy = dy + 1) {
      for (var dx = -1; dx <= 1; dx = dx + 1) {
        let off = vec3<f32>(f32(dx), f32(dy), f32(dz));
        let rnd = voronoi_hash33(ip + off, seed);
        let pt = off + mix(vec3<f32>(0.5), rnd, clamp(jit, 0.0, 1.0)) - fp;
        let d = length(pt);
        if (d < f1) {
          f2 = f1;
          f1 = d;
        } else if (d < f2) {
          f2 = d;
        }
        if (mode == 2u && h > 1e-5) {
          let t = clamp(0.5 + 0.5 * (sf1 - d) / h, 0.0, 1.0);
          sf1 = mix(sf1, d, t) - h * t * (1.0 - t);
        }
      }
    }
  }
  if (mode == 1u) { return clamp(f2, 0.0, 1.0); }
  if (mode == 2u && h > 1e-5) { return clamp(sf1, 0.0, 1.0); }
  if (mode == 3u) { return clamp(f2 - f1, 0.0, 1.0); }
  return clamp(f1, 0.0, 1.0);
}
fn radial_tiling_eval(c: vec3<f32>, sides_in: f32, roundness: f32, norm_flag: u32) -> vec3<f32> {
  let n = max(round(sides_in), 1.0);
  let r = length(c.xy);
  let theta = atan2(c.y, c.x);
  let sector = 6.2831853 / n;
  let sh = sector * 0.5;
  let la_raw = (theta + sh) - floor((theta + sh) / sector) * sector - sh;
  let poly_r = cos(sh) / max(cos(la_raw), 1e-5);
  let eff_r = r / (1.0 + (poly_r - 1.0) * (1.0 - clamp(roundness, 0.0, 1.0)));
  let seg_id = floor((theta + 3.14159265) / sector);
  var u = la_raw;
  if (norm_flag != 0u) {
    u = clamp((la_raw / sh) * 0.5 + 0.5, 0.0, 1.0);
  }
  return vec3<f32>(u, eff_r, seg_id / n);
}
fn hsv_adjust(c: vec3<f32>, hue: f32, saturation: f32, value: f32) -> vec3<f32> {
  var hsv = rgb_to_hsv(c);
  hsv.x = hsv.x + (hue - 0.5);
  hsv.y = clamp(hsv.y * saturation, 0.0, 1.0);
  hsv.z = hsv.z * value;
  return hsv_to_rgb(hsv);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kmot_mat9_wgsl_codegen_supported_and_unsupported() {
        let json = r#"{
          "version": 1,
          "params": { "tint": [0.8, 0.2, 0.1], "glow": 0.5 },
          "nodes": {
            "p_tint": { "op": "param", "name": "tint" },
            "p_glow": { "op": "param", "name": "glow" },
            "pr": { "op": "principled", "base_color": "p_tint", "roughness": 0.4 },
            "s2r": { "op": "shader_to_rgb", "input": "pr" },
            "bc": { "op": "bright_contrast", "input": "s2r", "bright": 0.05, "contrast": 0.2 },
            "fr": { "op": "fresnel", "ior": 1.5 },
            "c": { "op": "const", "value": 0.5 }
          },
          "outputs": { "base_color": "bc", "roughness": "fr", "metallic": "c", "height": "p_glow", "ao": "c" }
        }"#;
        let graph: MaterialGraph = serde_json::from_str(json).expect("parse");
        let wgsl = compile_graph_wgsl(&graph).expect("wgsl compile");
        assert!(wgsl.contains("struct GraphParams"), "params struct missing");
        assert!(wgsl.contains("p_tint: vec3<f32>"), "vec3 param field missing:\n{wgsl}");
        assert!(wgsl.contains("p_glow: f32"), "scalar param field missing");
        assert!(wgsl.contains("fn eval_graph"), "entry function missing");
        assert!(wgsl.contains("fresnel_dielectric"), "fresnel helper missing");
        assert!(wgsl.contains("return GraphOut("), "return missing");

        // Noise nodes stay on the CPU path -> [CHECK] naming the node.
        let bad = r#"{
          "version": 1, "params": {},
          "nodes": {
            "n": { "op": "noise", "kind": "perlin", "scale": 4.0 },
            "c": { "op": "const", "value": 0.5 }
          },
          "outputs": { "base_color": "n", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }
        }"#;
        let g2: MaterialGraph = serde_json::from_str(bad).expect("parse noise");
        let noise_wgsl = compile_graph_wgsl(&g2).expect("noise must compile in WGSL");
        assert!(noise_wgsl.contains("blender_noise_fbm_3d("), "expected blender_noise_fbm_3d: {noise_wgsl}");
    }

    #[test]
    fn bevel_and_vector_transform_eval_and_wgsl_compile() {
        // Bevel is a documented CPU bake proxy (bent_normal/edge_wear) and must fail explicitly
        // with `[CHECK]` in WGSL instead of silently dropping the bevel effect.
        let bevel_json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "c": { "op": "const", "value": 0.5 },
            "bev": { "op": "bevel", "radius": 1.0, "samples": 4 }
          },
          "outputs": { "base_color": "bev", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }
        }"#;
        let g_bev: MaterialGraph = serde_json::from_str(bevel_json).expect("parse bevel");
        let wgsl_err = compile_graph_wgsl(&g_bev).unwrap_err();
        assert!(
            wgsl_err.contains("[CHECK]") && wgsl_err.contains("'bev'"),
            "GPU WGSL must explicitly reject shader bevel node: {wgsl_err}"
        );

        let compiled = crate::core::graph::evaluator::CompiledGraph::compile(&g_bev, "test_bev").unwrap();
        let sample = crate::core::graph::evaluator::SurfaceSample {
            position_obj: [0.0, 0.0, 0.0],
            position_world: [0.5, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            bent_normal: [1.0, 0.0, 0.0],
            edge_wear: 0.5,
            ..Default::default()
        };
        let out = compiled.evaluate(&sample);
        assert!(out.base_color[0] > 0.3 && out.base_color[2] > 0.3, "CPU bevel proxy nrm={:?}", out.base_color);

        // VectorTransform compiles cleanly in WGSL and evaluates Object->World on CPU.
        let vt_json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "c": { "op": "const", "value": 0.5 },
            "vt": {
              "op": "vector_transform",
              "vector": [0.2, 0.3, 0.4],
              "kind": "point",
              "convert_from": "object",
              "convert_to": "world"
            }
          },
          "outputs": { "base_color": "vt", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }
        }"#;
        let g_vt: MaterialGraph = serde_json::from_str(vt_json).expect("parse vt");
        let wgsl = compile_graph_wgsl(&g_vt).unwrap();
        assert!(wgsl.contains("eval_graph"));
        let compiled_vt = crate::core::graph::evaluator::CompiledGraph::compile(&g_vt, "test_vt").unwrap();
        let out_vt = compiled_vt.evaluate(&sample);
        assert!((out_vt.base_color[0] - 0.7).abs() < 1e-5, "vt={:?}", out_vt.base_color);

        // Unsupported SkyTexture models (nishita / hosek_wilkie) must return explicit [CHECK] errors.
        for model in ["nishita", "hosek_wilkie"] {
            let sky_json = format!(
                r#"{{
                  "version": 1,
                  "params": {{}},
                  "context": "world",
                  "nodes": {{
                    "sky": {{ "op": "sky_texture", "model": "{model}", "sun_elevation": 0.5, "sun_rotation": 0.0, "turbidity": 2.2 }},
                    "c": {{ "op": "const", "value": 0.5 }}
                  }},
                  "outputs": {{ "base_color": "sky", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }}
                }}"#
            );
            let g_sky: MaterialGraph = serde_json::from_str(&sky_json).expect("parse sky");
            if model == "nishita" {
                let gpu_wgsl = compile_graph_wgsl(&g_sky).expect("WGSL must compile nishita");
                assert!(gpu_wgsl.contains("nishita_sky("), "WGSL must emit nishita_sky: {gpu_wgsl}");
            } else {
                let cpu_err = crate::core::graph::evaluator::CompiledGraph::compile(&g_sky, "test_sky").unwrap_err();
                assert!(cpu_err.contains("[CHECK]") && cpu_err.contains("sky_texture"), "CPU must reject {model}: {cpu_err}");
                let gpu_err = compile_graph_wgsl(&g_sky).unwrap_err();
                assert!(gpu_err.contains("[CHECK]"), "WGSL must reject {model}: {gpu_err}");
            }
        }
    }

    #[test]
    fn mat01_mat08_principled_sockets_mapping_and_normal_output_compile_and_eval() {
        let json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "uv": { "op": "uv_map", "uv_map": "UVMap" },
            "map": {
              "op": "mapping",
              "vector": "uv",
              "location": [0.1, 0.2, 0.0],
              "rotation": [0.0, 0.0, 0.0],
              "scale": [2.0, 2.0, 1.0],
              "vector_type": "point"
            },
            "nm": { "op": "normal_map", "color": [0.75, 0.5, 0.9], "strength": 1.0, "space": "tangent" },
            "pr": {
              "op": "principled",
              "base_color": [0.2, 0.4, 0.8],
              "metallic": 0.9,
              "roughness": 0.15,
              "ior": 1.65,
              "alpha": 0.7,
              "normal": "nm",
              "subsurface_weight": 0.35,
              "transmission_weight": 0.25,
              "coat_weight": 0.8,
              "coat_roughness": 0.05,
              "sheen_weight": 0.4
            }
          },
          "outputs": {
            "base_color": "pr",
            "roughness": 0.5,
            "metallic": 0.0,
            "height": 0.0,
            "ao": 1.0,
            "aovs": { "mapped": "map" }
          }
        }"#;
        let g: MaterialGraph = serde_json::from_str(json).expect("parse MAT-01/MAT-08 graph");
        let wgsl = compile_graph_wgsl(&g).expect("wgsl compile");
        assert!(wgsl.contains("euler_xyz_rotate"), "mapping rotation missing");
        assert!(wgsl.contains("normal: vec3<f32>"), "GraphOut.normal missing");

        let compiled = crate::core::graph::evaluator::CompiledGraph::compile(&g, "mat01").unwrap();
        let (ev, aovs) = compiled.evaluate_with_aovs(&crate::core::graph::evaluator::SurfaceSample::default());
        assert!((ev.metallic - 0.9).abs() < 1e-5, "metallic not propagated: {}", ev.metallic);
        assert!((ev.roughness - 0.15).abs() < 1e-5, "roughness not propagated: {}", ev.roughness);
        assert!((ev.opacity - 0.7).abs() < 1e-5, "alpha not propagated: {}", ev.opacity);
        assert!((ev.ior - 1.65).abs() < 1e-5);
        assert!((ev.subsurface_weight - 0.35).abs() < 1e-5);
        assert!((ev.transmission_weight - 0.25).abs() < 1e-5);
        assert!((ev.coat_weight - 0.8).abs() < 1e-5);
        assert!((ev.coat_roughness - 0.05).abs() < 1e-5);
        assert!((ev.sheen_weight - 0.4).abs() < 1e-5);
        let nrm = ev.normal.expect("normal propagated from Principled");
        assert!(nrm[0] > 0.2 && nrm[2] > 0.5, "unexpected normal={nrm:?}");
        let mapped = aovs.get("mapped").expect("mapped AOV").as_vec3();
        assert!((mapped[0] - 1.1).abs() < 1e-5 && (mapped[1] - 1.2).abs() < 1e-5, "mapped={mapped:?}");
    }

    #[test]
    fn mat01_mat03_all_principled_sockets_and_wave_gabor_wgsl() {
        let json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "w": { "op": "wave_texture", "scale": 4.0, "distortion": 1.2 },
            "g": { "op": "gabor_texture", "scale": 3.0, "frequency": 2.0 },
            "pr": {
              "op": "principled",
              "base_color": [0.7, 0.4, 0.2],
              "roughness": "w",
              "metallic": "g",
              "tangent": [0.0, 1.0, 0.0],
              "subsurface_radius": [0.8, 0.3, 0.2],
              "subsurface_scale": 0.12,
              "specular_ior_level": 0.65,
              "anisotropic": 0.45,
              "coat_ior": 1.75,
              "sheen_roughness": 0.28,
              "sheen_tint": [0.9, 0.6, 0.4]
            },
            "c": { "op": "const", "value": 0.5 }
          },
          "outputs": { "base_color": "pr", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }
        }"#;
        let graph: MaterialGraph = serde_json::from_str(json).expect("parse MAT-01/MAT-03 graph");
        let wgsl = compile_graph_wgsl(&graph).expect("WaveTexture + GaborTexture must compile to WGSL");
        assert!(wgsl.contains("wave_tex_fac") && wgsl.contains("gabor_tex_fac"));
        let compiled = crate::core::graph::evaluator::CompiledGraph::compile(&graph, "mat01_03").unwrap();
        let ev = compiled.evaluate(&crate::core::graph::evaluator::SurfaceSample::default());
        assert!((ev.coat_ior - 1.75).abs() < 1e-5);
        assert!((ev.sheen_roughness - 0.28).abs() < 1e-5);
        assert!((ev.sheen_tint[0] - 0.9).abs() < 1e-5);
        assert!((ev.subsurface_scale - 0.12).abs() < 1e-5);
        assert!((ev.subsurface_radius[0] - 0.8).abs() < 1e-5);
        assert!((ev.specular_ior_level - 0.65).abs() < 1e-5);
        assert!((ev.anisotropic - 0.45).abs() < 1e-5);
        assert_eq!(ev.tangent, Some([0.0, 1.0, 0.0]));
    }

    #[test]
    fn mat02_mat03_vector_rotate_mix_rotation_and_brick_wgsl() {
        let json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "vr": { "op": "vector_rotate", "vector": [1.0, 0.0, 0.0], "rotation": [0.0, 0.0, 1.0], "angle": 1.57, "mode": "axis_angle" },
            "mr": { "op": "mix_rotation", "a": [0.0, 0.0, 0.0], "b": [0.0, 0.0, 1.57], "t": 0.5 },
            "brk": {
              "op": "brick_texture",
              "coord": "vr",
              "color1": "mr",
              "color2": [0.2, 0.4, 0.6],
              "mortar": [0.05, 0.05, 0.05],
              "scale": 3.0,
              "mortar_size": 0.04,
              "mortar_smooth": 0.02,
              "bias": 0.1,
              "brick_width": 0.5,
              "row_height": 0.25,
              "offset": 0.5,
              "offset_frequency": 3,
              "squash": 1.5,
              "squash_frequency": 4,
              "output": "color",
              "seed": 11
            },
            "c": { "op": "const", "value": 0.5 }
          },
          "outputs": { "base_color": "brk", "roughness": "c", "metallic": "c", "height": "c", "ao": "c" }
        }"#;
        let graph: MaterialGraph = serde_json::from_str(json).expect("parse MAT-02/MAT-03 graph");
        let wgsl = compile_graph_wgsl(&graph).expect("VectorRotate + MixRotation + Brick WGSL must compile");
        assert!(wgsl.contains("vector_rotate_op"));
        assert!(wgsl.contains("mix_rotation_op"));
        assert!(wgsl.contains("brick_mortar_fac("));
    }

    #[test]
    fn mat02_mat08_non_separable_blend_cubic_ramp_white_noise_magic_wgsl() {
        let json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "wn": { "op": "white_noise", "seed": 7 },
            "mg": { "op": "magic_texture", "scale": 2.0, "distortion": 1.5, "depth": 3 },
            "bl": { "op": "blend", "mode": "hue", "a": "mg", "b": [0.2, 0.8, 0.3], "factor": 0.6 },
            "gr": {
              "op": "gradient",
              "input": "wn",
              "interp": "cardinal",
              "stops": [
                { "pos": 0.0, "color": [0.1, 0.1, 0.2] },
                { "pos": 0.5, "color": [0.5, 0.4, 0.3] },
                { "pos": 1.0, "color": [0.9, 0.8, 0.7] }
              ]
            },
            "es": { "op": "eevee_specular", "base_color": "bl", "roughness": 0.25 },
            "ss": { "op": "subsurface_scattering", "color": "gr", "scale": 0.1 },
            "mx": { "op": "mix_shader", "fac": 0.5, "a": "es", "b": "ss" },
            "c": { "op": "const", "value": 0.5 }
          },
          "outputs": { "base_color": "mx", "roughness": "c", "metallic": "c", "height": "wn", "ao": "c" }
        }"#;
        let graph: MaterialGraph = serde_json::from_str(json).expect("parse MAT-02/MAT-08 graph");
        let wgsl = compile_graph_wgsl(&graph).expect("WGSL must compile non-separable blend + cardinal + white_noise + magic + eevee_specular + sss");
        assert!(wgsl.contains("blend_non_sep"));
        assert!(wgsl.contains("catmull_rom_vec3"));
        assert!(wgsl.contains("wave_hash3"));
        assert!(wgsl.contains("magic_tex_rgb"));
    }

    #[test]
    fn mat01_mat02_mat08_wgsl_graph_out_cells_particle_point_info() {
        let json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "cel": { "op": "cells", "scale": 4.0, "jitter": 0.9, "mode": "f1" },
            "pa": { "op": "particle_info", "output": "random" },
            "pt": { "op": "point_info", "output": "radius" },
            "pr": {
              "op": "principled",
              "base_color": [0.8, 0.5, 0.3],
              "ior": 1.48,
              "coat_weight": 0.7,
              "thin_film_thickness": 320.0,
              "thin_film_ior": 1.42,
              "transmission_dispersion_scale": 0.35,
              "transmission_dispersion_abbe_number": 45.0
            },
            "c": { "op": "const", "value": 0.5 }
          },
          "outputs": { "base_color": "pr", "roughness": "cel", "metallic": "pa", "height": "pt", "ao": "c" }
        }"#;
        let graph: MaterialGraph = serde_json::from_str(json).expect("parse MAT-01/02/08 graph");
        let wgsl = compile_graph_wgsl(&graph).expect("WGSL must compile Cells + ParticleInfo + PointInfo + expanded GraphOut");
        assert!(wgsl.contains("voronoi_cells_eval"));
        assert!(wgsl.contains("thin_film_thickness: f32"));
        assert!(wgsl.contains("coat_weight: f32"));
        let cg = crate::core::graph::evaluator::CompiledGraph::compile(&graph, "mat01_08_exp").unwrap();
        let ev = cg.evaluate(&crate::core::graph::evaluator::SurfaceSample::default());
        assert!((ev.transmission_dispersion_scale - 0.35).abs() < 1e-5);
        assert!((ev.transmission_dispersion_abbe_number - 45.0).abs() < 1e-5);
    }

    #[test]
    fn mat06_mat08_radial_tiling_squeeze_metallic_uv_stroke_and_mips() {
        let json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "rt": { "op": "radial_tiling", "sides": 6.0, "roundness": 0.25, "normalize": true },
            "sq": { "op": "squeeze", "value": "rt", "width": 2.0, "center": 0.5 },
            "uvs": { "op": "uv_along_stroke", "use_tips": true },
            "met": { "op": "bsdf_metallic", "base_color": "uvs", "roughness": "sq" },
            "c": { "op": "const", "value": 0.5 }
          },
          "outputs": { "base_color": "met", "roughness": "sq", "metallic": "c", "height": "sq", "ao": "c" }
        }"#;
        let graph: MaterialGraph = serde_json::from_str(json).expect("parse MAT-08 graph");
        let wgsl = compile_graph_wgsl(&graph).expect("WGSL must compile RadialTiling + Squeeze + UvAlongStroke + BsdfMetallic");
        assert!(wgsl.contains("radial_tiling_eval"));
        let cg = crate::core::graph::evaluator::CompiledGraph::compile(&graph, "mat08_extra").unwrap();
        let ev = cg.evaluate(&crate::core::graph::evaluator::SurfaceSample::default());
        assert!(ev.roughness.is_finite() && ev.base_color.iter().all(|c| c.is_finite()));

        let img = ImageTextureData {
            width: 4,
            height: 4,
            pixels: vec![[0.5, 0.25, 0.125]; 16],
            ..Default::default()
        };
        let mips = img.generate_mip_pyramid();
        assert_eq!(mips.len(), 3);
        assert_eq!((mips[0].0, mips[1].0, mips[2].0), (4, 2, 1));
    }

    #[test]
    fn mat06_mat08_hdr_rgbe_loader_and_remaining_5_nodes() {
        let tmp = std::env::temp_dir().join("aetheria_mat06_hdr_test.hdr");
        let mut hdr_bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
        hdr_bytes.extend_from_slice(&[128, 64, 32, 129]); // raw 2-pixel scanline (w < 8)
        hdr_bytes.extend_from_slice(&[64, 128, 32, 129]);
        std::fs::write(&tmp, &hdr_bytes).expect("write temp HDR");
        let mut img = ImageTextureData {
            source_path: Some(tmp.to_string_lossy().into_owned()),
            ..Default::default()
        };
        img.load_from_source_path(None).expect("load Radiance HDR");
        let _ = std::fs::remove_file(&tmp);
        assert_eq!((img.width, img.height), (2, 1));
        assert!((img.pixels[0][0] - 1.0).abs() < 0.05);

        let json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "la": { "op": "light_accumulation" },
            "le": { "op": "light_evaluation" },
            "sr": { "op": "shadow_raycast", "only_shadow": true },
            "ol": { "op": "output_light", "surface": "le" },
            "ls": { "op": "output_line_style", "color": "ol", "alpha": "sr" },
            "c": { "op": "const", "value": 0.5 }
          },
          "outputs": { "base_color": "ls", "roughness": "la", "metallic": "c", "height": "sr", "ao": "c" }
        }"#;
        let graph: MaterialGraph = serde_json::from_str(json).expect("parse 5 nodes");
        let wgsl = compile_graph_wgsl(&graph).expect("WGSL must compile remaining 5 nodes");
        assert!(wgsl.contains("eval_graph"));
        let cg = crate::core::graph::evaluator::CompiledGraph::compile(&graph, "mat08_5").unwrap();
        let ev = cg.evaluate(&crate::core::graph::evaluator::SurfaceSample::default());
        assert!(ev.base_color.iter().all(|c| c.is_finite()));
    }

    #[test]
    fn mat02_mat07_wgsl_bump_and_generated_bbox() {
        let json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "gen": { "op": "texture_coordinate", "output": "generated" },
            "wave": { "op": "wave_texture", "coord": "gen", "scale": 4.0, "distortion": 0.0, "detail": 0.0 },
            "bmp": { "op": "bump", "height": "wave", "strength": 0.5, "distance": 0.1 }
          },
          "outputs": { "base_color": "gen", "roughness": 0.4, "metallic": 0.0, "height": "wave", "ao": 1.0, "normal": "bmp" }
        }"#;
        let graph: MaterialGraph = serde_json::from_str(json).expect("parse bump+generated");
        let wgsl = compile_graph_wgsl(&graph).expect("WGSL must compile Bump + TexCoord::Generated");
        assert!(wgsl.contains("bump_h_"), "bump helper missing");
        assert!(wgsl.contains("bbox_min") && wgsl.contains("bbox_size"), "generated bbox normalization missing");
    }

    #[test]
    fn mat02_mat03_wgsl_image_and_env_texture_bindings() {
        use crate::ir::{
            CoordSpace, EnvProjection, ImageTextureData, MaterialGraph, NodeInput, NodeOp,
            OutputSlots, MATERIAL_IR_VERSION,
        };
        use std::collections::BTreeMap;
        let img = ImageTextureData {
            width: 2,
            height: 2,
            pixels: vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 1.0, 0.0]],
            ..Default::default()
        };
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "tex".to_string(),
            NodeOp::ImageTexture {
                image: img.clone(),
                coord: None,
                space: CoordSpace::default(),
            },
        );
        nodes.insert(
            "env".to_string(),
            NodeOp::EnvironmentTexture {
                image: img,
                coord: None,
                projection: EnvProjection::Equirectangular,
                space: CoordSpace::Object3d,
            },
        );
        let graph = MaterialGraph {
            version: MATERIAL_IR_VERSION,
            params: BTreeMap::new(),
            nodes,
            outputs: OutputSlots {
                base_color: NodeInput::Node("tex".to_string()),
                roughness: NodeInput::Scalar(0.5),
                metallic: NodeInput::Scalar(0.0),
                height: NodeInput::Scalar(0.5),
                ao: NodeInput::Scalar(1.0),
                emissive: Some(NodeInput::Node("env".to_string())),
                opacity: None,
                normal: None,
                aovs: BTreeMap::new(),
            },
            toon: None,
            bake_lighting_into_albedo: false,
            context: crate::ir::ShaderContext::Object,
            groups: BTreeMap::new(),
        };
        let compiled = compile_graph_wgsl_with_textures(&graph).expect("WGSL texture compile");
        assert_eq!(compiled.textures.len(), 2);
        assert!(compiled.wgsl.contains("@group(1) @binding(0) var tex_0: texture_2d<f32>;"));
        assert!(compiled.wgsl.contains("@group(1) @binding(1) var tex_1: texture_2d<f32>;"));
        assert!(compiled.wgsl.contains("tex_sample_2d(") && compiled.wgsl.contains("tex_sample_env("));
    }
}

const TEX_HELPERS: &str = r#"
fn tex_wrap_coord(u: f32, ext_mode: u32) -> f32 {
  if (ext_mode == 1u) { return clamp(u, 0.0, 1.0); }
  if (ext_mode == 2u) { return u; }
  if (ext_mode == 3u) {
    let m = u - 2.0 * floor(u * 0.5);
    return select(2.0 - m, m, m <= 1.0);
  }
  return u - floor(u);
}
fn tex_sample_2d(t: texture_2d<f32>, uv_in: vec2<f32>, ext_mode: u32) -> vec3<f32> {
  if (ext_mode == 2u && (uv_in.x < 0.0 || uv_in.x > 1.0 || uv_in.y < 0.0 || uv_in.y > 1.0)) {
    return vec3<f32>(0.0);
  }
  let dims = vec2<i32>(textureDimensions(t, 0));
  let u = tex_wrap_coord(uv_in.x, ext_mode);
  let v = tex_wrap_coord(uv_in.y, ext_mode);
  let fx = select(
    clamp(u, 0.0, 1.0) * f32(max(dims.x, 1)) - 0.5,
    u * f32(max(dims.x, 1)) - 0.5,
    ext_mode == 0u
  );
  let fy = select(
    clamp(v, 0.0, 1.0) * f32(max(dims.y, 1)) - 0.5,
    v * f32(max(dims.y, 1)) - 0.5,
    ext_mode == 0u
  );
  let ix0 = i32(floor(fx));
  let iy0 = i32(floor(fy));
  let tx = fx - floor(fx);
  let ty = fy - floor(fy);
  let dx = max(dims.x, 1);
  let dy = max(dims.y, 1);
  let x0 = select(clamp(ix0, 0, dx - 1), ((ix0 % dx) + dx) % dx, ext_mode == 0u);
  let y0 = select(clamp(iy0, 0, dy - 1), ((iy0 % dy) + dy) % dy, ext_mode == 0u);
  let x1 = select(clamp(ix0 + 1, 0, dx - 1), (((ix0 + 1) % dx) + dx) % dx, ext_mode == 0u);
  let y1 = select(clamp(iy0 + 1, 0, dy - 1), (((iy0 + 1) % dy) + dy) % dy, ext_mode == 0u);
  let c00 = textureLoad(t, vec2<i32>(x0, y0), 0).rgb;
  let c10 = textureLoad(t, vec2<i32>(x1, y0), 0).rgb;
  let c01 = textureLoad(t, vec2<i32>(x0, y1), 0).rgb;
  let c11 = textureLoad(t, vec2<i32>(x1, y1), 0).rgb;
  return mix(mix(c00, c10, tx), mix(c01, c11, tx), ty);
}
fn tex_sample_env(t: texture_2d<f32>, dir_in: vec3<f32>, proj_mode: u32) -> vec3<f32> {
  let d = normalize_or_zero(dir_in);
  var uv_e = vec2<f32>(0.5, 0.5);
  if (proj_mode == 1u) {
    let md = vec3<f32>(d.x, d.y - 1.0, d.z);
    let len = length(md);
    if (len > 1e-12) {
      let inv_r = 0.5 * (2.0 * acos(clamp(-md.y / len, -1.0, 1.0))) / 3.14159265;
      let r2 = length(vec2<f32>(md.x, md.z));
      let scale = select(0.0, inv_r / r2, r2 > 1e-12);
      uv_e = vec2<f32>(0.5 + md.x * scale, 0.5 + md.z * scale);
    }
  } else {
    let u = -atan2(d.y, d.x) / 6.2831853 + 0.5;
    let v = atan2(d.z, length(vec2<f32>(d.x, d.y))) / 3.14159265 + 0.5;
    uv_e = vec2<f32>(u, v);
  }
  return tex_sample_2d(t, uv_e, 0u);
}
"#;

const SKY_HELPERS: &str = r#"
fn sky_perez_wgsl(lam: array<f32, 5>, theta: f32, gamma: f32) -> f32 {
  let ct = cos(theta);
  let cg = cos(gamma);
  return (1.0 + lam[0] * exp(lam[1] / ct)) * (1.0 + lam[2] * exp(lam[3] * gamma) + lam[4] * cg * cg);
}
fn preetham_sky(dir: vec3<f32>, sun_dir: vec3<f32>, turbidity: f32) -> vec3<f32> {
  let t = max(turbidity, 0.1);
  let theta = acos(clamp(sun_dir.z, -1.0, 1.0));
  let theta2 = theta * theta;
  let theta3 = theta2 * theta;
  let t2 = t * t;
  let chi = (4.0 / 9.0 - t / 120.0) * (3.14159265 - 2.0 * theta);
  var radiance = vec3<f32>(
    ((4.0453 * t - 4.9710) * tan(chi) - 0.2155 * t + 2.4192) * 0.06,
    (0.00166 * theta3 - 0.00375 * theta2 + 0.00209 * theta) * t2
      + (-0.02903 * theta3 + 0.06377 * theta2 - 0.03202 * theta + 0.00394) * t
      + (0.11693 * theta3 - 0.21196 * theta2 + 0.06052 * theta + 0.25886),
    (0.00275 * theta3 - 0.00610 * theta2 + 0.00317 * theta) * t2
      + (-0.04214 * theta3 + 0.08970 * theta2 - 0.04153 * theta + 0.00516) * t
      + (0.15346 * theta3 - 0.26756 * theta2 + 0.06670 * theta + 0.26688));
  let cy = array<f32, 5>(0.1787 * t - 1.4630, -0.3554 * t + 0.4275, -0.0227 * t + 5.3251, 0.1206 * t - 2.5771, -0.0670 * t + 0.3703);
  let cx = array<f32, 5>(-0.0193 * t - 0.2592, -0.0665 * t + 0.0008, -0.0004 * t + 0.2125, -0.0641 * t - 0.8989, -0.0033 * t + 0.0452);
  let cy2 = array<f32, 5>(-0.0167 * t - 0.2608, -0.0950 * t + 0.0092, -0.0079 * t + 0.2102, -0.0441 * t - 1.6537, -0.0109 * t + 0.0529);
  radiance.x /= sky_perez_wgsl(cy, theta, 0.0);
  radiance.y /= sky_perez_wgsl(cx, theta, 0.0);
  radiance.z /= sky_perez_wgsl(cy2, theta, 0.0);
  let vt = acos(clamp(dir.z, -1.0, 1.0));
  let gamma = acos(clamp(dot(dir, sun_dir), -1.0, 1.0));
  let big_y = radiance.x * sky_perez_wgsl(cy, vt, gamma);
  let x = radiance.y * sky_perez_wgsl(cx, vt, gamma);
  let y = radiance.z * sky_perez_wgsl(cy2, vt, gamma);
  var xyz = vec3<f32>(0.0);
  if (abs(y) > 1e-12) { xyz = vec3<f32>(big_y * x / y, big_y, big_y * (1.0 - x - y) / y); }
  let m0 = vec3<f32>(3.2404542, -1.5371385, -0.4985314);
  let m1 = vec3<f32>(-0.9692660, 1.8760108, 0.0415560);
  let m2 = vec3<f32>(0.0556434, -0.2040259, 1.0572252);
  return max(vec3<f32>(dot(m0, xyz), dot(m1, xyz), dot(m2, xyz)), vec3<f32>(0.0));
}
fn nishita_sky(dir: vec3<f32>, sun_dir: vec3<f32>, turbidity: f32) -> vec3<f32> {
  let rd = normalize_or_zero(dir);
  let sd = normalize_or_zero(sun_dir);
  let earth_r = 6360e3;
  let atmo_r = 6420e3;
  let ro = vec3<f32>(0.0, 0.0, earth_r + 1.0);
  let b = dot(ro, rd);
  let c = dot(ro, ro) - atmo_r * atmo_r;
  let disc = b * b - c;
  if (disc <= 0.0) { return vec3<f32>(0.0); }
  let t_max = -b + sqrt(disc);
  if (t_max <= 0.0) { return vec3<f32>(0.0); }
  let steps = 8;
  let dt = t_max / f32(steps);
  let h_r = 8000.0;
  let h_m = 1200.0;
  let beta_r = vec3<f32>(5.8e-6, 13.5e-6, 33.1e-6);
  let beta_m = 21e-6 * max(turbidity, 0.1) * 0.5;
  let beta_o = vec3<f32>(0.650e-6, 1.881e-6, 0.085e-6);
  let mu = dot(rd, sd);
  let phase_r = (3.0 / (16.0 * 3.14159265)) * (1.0 + mu * mu);
  let g = 0.76;
  let g2 = g * g;
  let denom = max(pow(max(1.0 + g2 - 2.0 * g * mu, 1e-4), 1.5), 1e-4);
  let phase_m = (3.0 / (8.0 * 3.14159265)) * ((1.0 - g2) * (1.0 + mu * mu)) / ((2.0 + g2) * denom);
  var opt_r = 0.0;
  var opt_m = 0.0;
  var opt_o = 0.0;
  var sum_r = vec3<f32>(0.0);
  var sum_m = vec3<f32>(0.0);
  for (var i = 0; i < 8; i = i + 1) {
    let p = ro + rd * ((f32(i) + 0.5) * dt);
    let h = max(length(p) - earth_r, 0.0);
    let hr = exp(-h / h_r) * dt;
    let hm = exp(-h / h_m) * dt;
    let ho = max(0.0, 1.0 - abs(h - 25000.0) / 15000.0) * dt;
    opt_r += hr;
    opt_m += hm;
    opt_o += ho;
    let sb = dot(p, sd);
    let sc = dot(p, p) - atmo_r * atmo_r;
    let sdisc = sb * sb - sc;
    let st_max = select(0.0, max(-sb + sqrt(max(sdisc, 0.0)), 0.0), sdisc > 0.0);
    let sdt = st_max * 0.25;
    var sopt_r = 0.0;
    var sopt_m = 0.0;
    var sopt_o = 0.0;
    for (var j = 0; j < 4; j = j + 1) {
      let sp = p + sd * ((f32(j) + 0.5) * sdt);
      let sh = max(length(sp) - earth_r, 0.0);
      sopt_r += exp(-sh / h_r) * sdt;
      sopt_m += exp(-sh / h_m) * sdt;
      sopt_o += max(0.0, 1.0 - abs(sh - 25000.0) / 15000.0) * sdt;
    }
    let tau = beta_r * (opt_r + sopt_r) + vec3<f32>(beta_m * 1.1 * (opt_m + sopt_m)) + beta_o * (opt_o + sopt_o);
    let atten = exp(-tau);
    sum_r += hr * atten;
    sum_m += hm * atten;
  }
  return max((sum_r * beta_r * phase_r + sum_m * beta_m * phase_m) * 20.0, vec3<f32>(0.0));
}
"#;
