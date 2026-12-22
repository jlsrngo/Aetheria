//! Pure Blender shader math/color functions (kernel K-MAT14): Math node,
//! Vector Math node, Map Range, Bright/Contrast, HSV adjust, RGB->BW,
//! Blackbody (Kelvin) and Wavelength (nm) conversions.
//!
//! Formulas follow Blender @ `065ab41f…` (`node_shader_math.cc`,
//! `node_shader_vector_math.cc`, `gpu_shader_material_bright_contrast.glsl`
//! / `svm_brightness.h`, `imbuf/intern/colormanagement.cc` tables).
//! Safe-divide guards (x/0 -> 0) match Blender's Cycles/GPU behavior.

use super::ir::{ColorMode, MapRangeInterp, MathOp, ParamValue, VectorMathOp, VectorRotateMode};

fn safe_div(a: f32, b: f32) -> f32 {
    if b == 0.0 { 0.0 } else { a / b }
}

fn fract_floored(x: f32) -> f32 {
    x - x.floor()
}

/// Blender `wrapf` in the form used by the Math/VectorMath nodes:
/// `x - (min-max) * floor((x-max)/(min-max))`, range 0 -> min.
pub fn wrap_value(x: f32, min: f32, max: f32) -> f32 {
    let range = min - max;
    if range == 0.0 {
        return min;
    }
    x - range * ((x - max) / range).floor()
}

/// Blender smooth minimum (`make_smoothmin` in `node_shader_math.cc`).
fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    if k == 0.0 {
        return a.min(b);
    }
    let h = ((k - (a - b).abs()).max(0.0)) / k;
    a.min(b) - h * h * h * k * (1.0 / 6.0)
}

/// Evaluates the Blender Math node. `b`/`c` default to 0 when absent.
pub fn eval_math(op: MathOp, a: f32, b: f32, c: f32) -> f32 {
    let out = match op {
        MathOp::Add => a + b,
        MathOp::Subtract => a - b,
        MathOp::Multiply => a * b,
        MathOp::Divide => safe_div(a, b),
        MathOp::Sine => a.sin(),
        MathOp::Cosine => a.cos(),
        MathOp::Tangent => a.tan(),
        MathOp::Arcsine => a.asin(),
        MathOp::Arccosine => a.acos(),
        MathOp::Arctangent => a.atan(),
        MathOp::Power => a.powf(b),
        MathOp::Logarithm => safe_div(a.ln(), b.ln()),
        MathOp::Minimum => a.min(b),
        MathOp::Maximum => a.max(b),
        MathOp::Round => a.round(),
        MathOp::LessThan => if a < b { 1.0 } else { 0.0 },
        MathOp::GreaterThan => if a > b { 1.0 } else { 0.0 },
        MathOp::Modulo => {
            if b == 0.0 { 0.0 } else { a - b * (a / b).trunc() }
        }
        MathOp::Absolute => a.abs(),
        MathOp::Arctan2 => a.atan2(b),
        MathOp::Floor => a.floor(),
        MathOp::Ceil => a.ceil(),
        MathOp::Fraction => fract_floored(a),
        MathOp::Sqrt => a.sqrt(),
        MathOp::InvSqrt => safe_div(1.0, a.sqrt()),
        MathOp::Sign => {
            if a > 0.0 { 1.0 } else if a < 0.0 { -1.0 } else { 0.0 }
        }
        MathOp::Exponent => a.exp(),
        MathOp::Radians => a * (std::f32::consts::PI / 180.0),
        MathOp::Degrees => a * (180.0 / std::f32::consts::PI),
        MathOp::Sinh => a.sinh(),
        MathOp::Cosh => a.cosh(),
        MathOp::Tanh => a.tanh(),
        MathOp::Trunc => a.trunc(),
        MathOp::Snap => safe_div(a, b).floor() * b,
        MathOp::Wrap => wrap_value(a, b, c),
        MathOp::Compare => {
            if (a - b).abs() <= c.abs() {
                1.0
            } else if a > b {
                1.0
            } else {
                0.0
            }
        }
        MathOp::MultiplyAdd => a * b + c,
        MathOp::Pingpong => {
            if b == 0.0 {
                0.0
            } else {
                let f = fract_floored((a - b) / (2.0 * b));
                (f * 2.0 * b - b).abs()
            }
        }
        MathOp::SmoothMin => smooth_min(a, b, c),
        MathOp::SmoothMax => -smooth_min(-a, -b, -c),
        MathOp::FlooredModulo => {
            if b == 0.0 { 0.0 } else { a - (a / b).floor() * b }
        }
    };
    if out.is_finite() { out } else { 0.0 }
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn len3(a: [f32; 3]) -> f32 {
    dot3(a, a).sqrt()
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Evaluates the Blender Vector Math node. `scale` is the Scale socket
/// (multiplies Scale/Normalize/Project/Reflect results; IOR for Refract).
pub fn eval_vector_math(op: VectorMathOp, a: [f32; 3], b: [f32; 3], c: [f32; 3], scale: f32) -> ParamValue {
    let v = |x: [f32; 3]| ParamValue::Vec3(x.map(|v| if v.is_finite() { v } else { 0.0 }));
    let s = |x: f32| ParamValue::Scalar(if x.is_finite() { x } else { 0.0 });
    match op {
        VectorMathOp::Add => v([a[0] + b[0], a[1] + b[1], a[2] + b[2]]),
        VectorMathOp::Subtract => v([a[0] - b[0], a[1] - b[1], a[2] - b[2]]),
        VectorMathOp::Multiply => v([a[0] * b[0], a[1] * b[1], a[2] * b[2]]),
        VectorMathOp::Divide => v([safe_div(a[0], b[0]), safe_div(a[1], b[1]), safe_div(a[2], b[2])]),
        VectorMathOp::CrossProduct => v(cross3(a, b)),
        VectorMathOp::Project => {
            let ls = dot3(b, b);
            if ls == 0.0 {
                v([0.0; 3])
            } else {
                let f = dot3(a, b) / ls * scale;
                v([b[0] * f, b[1] * f, b[2] * f])
            }
        }
        VectorMathOp::Reflect => {
            let ls = dot3(b, b);
            if ls <= 1e-12 {
                v([a[0] * scale, a[1] * scale, a[2] * scale])
            } else {
                let d = 2.0 * dot3(b, a) / ls * scale;
                v([a[0] * scale - d * b[0], a[1] * scale - d * b[1], a[2] * scale - d * b[2]])
            }
        }
        VectorMathOp::DotProduct => s(dot3(a, b)),
        VectorMathOp::Distance => s(len3([b[0] - a[0], b[1] - a[1], b[2] - a[2]])),
        VectorMathOp::Length => s(len3(a)),
        VectorMathOp::Scale => v([a[0] * scale, a[1] * scale, a[2] * scale]),
        VectorMathOp::Normalize => {
            let l = len3(a);
            if l <= 1e-12 {
                v([0.0; 3])
            } else {
                let f = scale / l;
                v([a[0] * f, a[1] * f, a[2] * f])
            }
        }
        VectorMathOp::Snap => v([
            safe_div(a[0], b[0]).floor() * b[0],
            safe_div(a[1], b[1]).floor() * b[1],
            safe_div(a[2], b[2]).floor() * b[2],
        ]),
        VectorMathOp::Floor => v(a.map(|x| x.floor())),
        VectorMathOp::Ceil => v(a.map(|x| x.ceil())),
        VectorMathOp::Modulo => v([
            if b[0] == 0.0 { 0.0 } else { a[0] - b[0] * (a[0] / b[0]).trunc() },
            if b[1] == 0.0 { 0.0 } else { a[1] - b[1] * (a[1] / b[1]).trunc() },
            if b[2] == 0.0 { 0.0 } else { a[2] - b[2] * (a[2] / b[2]).trunc() },
        ]),
        VectorMathOp::Fraction => v(a.map(fract_floored)),
        VectorMathOp::Absolute => v(a.map(|x| x.abs())),
        VectorMathOp::Minimum => v([a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])]),
        VectorMathOp::Maximum => v([a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])]),
        VectorMathOp::Wrap => v([
            wrap_value(a[0], b[0], c[0]),
            wrap_value(a[1], b[1], c[1]),
            wrap_value(a[2], b[2], c[2]),
        ]),
        VectorMathOp::Sine => v(a.map(|x| x.sin())),
        VectorMathOp::Cosine => v(a.map(|x| x.cos())),
        VectorMathOp::Tangent => v(a.map(|x| x.tan())),
        VectorMathOp::Refract => {
            // GLSL refract(I=a, N=b, eta=scale) as in Blender's node.
            let eta = scale;
            let cos_i = dot3(b, a);
            let k = 1.0 - eta * eta * (1.0 - cos_i * cos_i);
            if k < 0.0 {
                v([0.0; 3])
            } else {
                let f = eta * cos_i + k.sqrt();
                v([eta * a[0] - f * b[0], eta * a[1] - f * b[1], eta * a[2] - f * b[2]])
            }
        }
        VectorMathOp::Faceforward => {
            if dot3(c, b) >= 0.0 {
                v([-a[0], -a[1], -a[2]])
            } else {
                v(a)
            }
        }
        VectorMathOp::MultiplyAdd => v([
            a[0] * b[0] + c[0],
            a[1] * b[1] + c[1],
            a[2] * b[2] + c[2],
        ]),
        VectorMathOp::Power => v([
            a[0].powf(b[0]),
            a[1].powf(b[1]),
            a[2].powf(b[2]),
        ]),
        VectorMathOp::Sign => v(a.map(|x| {
            if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }
        })),
        VectorMathOp::Round => v(a.map(|x| x.round())),
    }
}

/// Blender Map Range lane evaluation (Linear/Stepped/Smoothstep/Smootherstep).
pub fn eval_map_range(x: f32, from_min: f32, from_max: f32, to_min: f32, to_max: f32, interp: MapRangeInterp, clamp: bool) -> f32 {
    let mut t = safe_div(x - from_min, from_max - from_min);
    if clamp {
        t = t.clamp(0.0, 1.0);
    }
    let f = match interp {
        MapRangeInterp::Linear => t,
        MapRangeInterp::Stepped => t.floor(),
        MapRangeInterp::Smoothstep => {
            let t = t.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        }
        MapRangeInterp::Smootherstep => {
            let t = t.clamp(0.0, 1.0);
            t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
        }
    };
    let out = to_min + f * (to_max - to_min);
    if out.is_finite() { out } else { 0.0 }
}

/// Blender Map Range `STEPPED` interpolation:
/// `f = (steps > 0) ? floor(t * (steps + 1)) / steps : 0`.
pub fn eval_map_range_stepped(
    x: f32,
    from_min: f32,
    from_max: f32,
    to_min: f32,
    to_max: f32,
    steps: f32,
    clamp: bool,
) -> f32 {
    let mut t = safe_div(x - from_min, from_max - from_min);
    if clamp {
        t = t.clamp(0.0, 1.0);
    }
    let mut f = if steps > 0.0 {
        (t * (steps + 1.0)).floor() / steps
    } else {
        0.0
    };
    if clamp {
        f = f.clamp(0.0, 1.0);
    }
    let out = to_min + f * (to_max - to_min);
    if out.is_finite() { out } else { 0.0 }
}

/// Blender Brightness/Contrast (`brightness_contrast` GLSL / SVM):
/// `out = max((1+contrast)*c + bright - 0.5*contrast, 0)`.
pub fn eval_bright_contrast(color: [f32; 3], bright: f32, contrast: f32) -> [f32; 3] {
    let a = 1.0 + contrast;
    let b = bright - contrast * 0.5;
    color.map(|c| (a * c + b).max(0.0))
}

/// Blender Gamma node: `pow(max(color,0), gamma)` componentwise.
pub fn eval_gamma(color: [f32; 3], gamma: f32) -> [f32; 3] {
    color.map(|c| c.max(0.0).powf(gamma))
}

/// Blender RGB to BW weights (Rec.709 luma used by `rgb_to_bw`).
pub fn eval_rgb_to_bw(color: [f32; 3]) -> f32 {
    0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2]
}

pub fn rgb_to_hsv(c: [f32; 3]) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    let d = mx - mn;
    let h = if d <= 1e-12 {
        0.0
    } else if mx == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0) / 6.0
    } else if mx == c[1] {
        ((c[2] - c[0]) / d + 2.0) / 6.0
    } else {
        ((c[0] - c[1]) / d + 4.0) / 6.0
    };
    let s = if mx <= 1e-12 { 0.0 } else { d / mx };
    [h, s, mx]
}

pub fn hsv_to_rgb(hsv: [f32; 3]) -> [f32; 3] {
    let h = hsv[0].rem_euclid(1.0) * 6.0;
    let s = hsv[1].clamp(0.0, 1.0);
    let v = hsv[2];
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h.floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

pub fn rgb_to_hsl(c: [f32; 3]) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    let d = mx - mn;
    let l = (mx + mn) * 0.5;
    let h0 = rgb_to_hsv(c)[0];
    let s = if d <= 1e-12 {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-12)
    };
    [h0, s.clamp(0.0, 1.0), l]
}

pub fn hsl_to_rgb(hsl: [f32; 3]) -> [f32; 3] {
    let l = hsl[2];
    let c = (1.0 - (2.0 * l - 1.0).abs()) * hsl[1].clamp(0.0, 1.0);
    let x = c * (1.0 - (((hsl[0].rem_euclid(1.0) * 6.0) % 2.0) - 1.0).abs());
    let m = l - c * 0.5;
    let h = hsl[0].rem_euclid(1.0) * 6.0;
    let (r, g, b) = match h.floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

/// Separate Color component in RGB/HSV/HSL space.
pub fn separate_color_component(color: [f32; 3], component: u8, mode: ColorMode) -> f32 {
    let v = match mode {
        ColorMode::Rgb => color,
        ColorMode::Hsv => rgb_to_hsv(color),
        ColorMode::Hsl => rgb_to_hsl(color),
    };
    v[component.min(2) as usize]
}

/// Combine Color components in RGB/HSV/HSL space.
pub fn combine_color(a: f32, b: f32, c: f32, mode: ColorMode) -> [f32; 3] {
    match mode {
        ColorMode::Rgb => [a, b, c],
        ColorMode::Hsv => hsv_to_rgb([a, b, c]),
        ColorMode::Hsl => hsl_to_rgb([a, b, c]),
    }
}

/// Blender Hue/Saturation/Value node (`hsvadjust` GLSL):
/// hue shifts by `hue-0.5` (wraps), saturation/value scale, then mix by fac.
pub fn eval_hsv_adjust(color: [f32; 3], hue: f32, saturation: f32, value: f32, fac: f32) -> [f32; 3] {
    let mut hsv = rgb_to_hsv(color);
    hsv[0] = (hsv[0] + (hue - 0.5)).rem_euclid(1.0);
    hsv[1] = (hsv[1] * saturation).clamp(0.0, 1.0);
    hsv[2] *= value;
    let adjusted = hsv_to_rgb(hsv);
    let f = fac.clamp(0.0, 1.0);
    [
        color[0] + (adjusted[0] - color[0]) * f,
        color[1] + (adjusted[1] - color[1]) * f,
        color[2] + (adjusted[2] - color[2]) * f,
    ]
}

fn quat_from_euler_xyz(e: [f32; 3]) -> [f32; 4] {
    let (cx, sx) = ((e[0] * 0.5).cos(), (e[0] * 0.5).sin());
    let (cy, sy) = ((e[1] * 0.5).cos(), (e[1] * 0.5).sin());
    let (cz, sz) = ((e[2] * 0.5).cos(), (e[2] * 0.5).sin());
    [
        cx * cy * cz + sx * sy * sz,
        sx * cy * cz - cx * sy * sz,
        cx * sy * cz + sx * cy * sz,
        cx * cy * sz - sx * sy * cz,
    ]
}

fn quat_normalize(q: [f32; 4]) -> [f32; 4] {
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if l <= 1e-12 {
        [1.0, 0.0, 0.0, 0.0]
    } else {
        q.map(|v| v / l)
    }
}

fn quat_to_euler_xyz(q: [f32; 4]) -> [f32; 3] {
    let [w, x, y, z] = quat_normalize(q);
    let siny = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0);
    let ey = siny.asin();
    let (ex, ez) = if siny.abs() > 0.999_999 {
        (0.0, 2.0 * z.atan2(w))
    } else {
        (
            (2.0 * (w * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y)),
            (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z)),
        )
    };
    [ex, ey, ez]
}

fn quat_rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [w, x, y, z] = q;
    let u = [x, y, z];
    let uv = cross3(u, v);
    let uuv = cross3(u, uv);
    [
        v[0] + 2.0 * (uv[0] * w + uuv[0]),
        v[1] + 2.0 * (uv[1] * w + uuv[1]),
        v[2] + 2.0 * (uv[2] * w + uuv[2]),
    ]
}

/// Blender Vector Rotate node. Quaternion mode deviation: the 4th component
/// comes from `angle` (our ParamValue tops out at Vec3).
pub fn eval_vector_rotate(vector: [f32; 3], rotation: [f32; 3], angle: f32, mode: VectorRotateMode) -> [f32; 3] {
    let q = match mode {
        VectorRotateMode::EulerXyz => quat_from_euler_xyz(rotation),
        VectorRotateMode::AxisAngle => {
            let axis = {
                let l = len3(rotation);
                if l <= 1e-12 { [1.0, 0.0, 0.0] } else { rotation.map(|v| v / l) }
            };
            let half = angle * 0.5;
            let s = half.sin();
            [half.cos(), axis[0] * s, axis[1] * s, axis[2] * s]
        }
        VectorRotateMode::Quaternion => quat_normalize([angle, rotation[0], rotation[1], rotation[2]]),
    };
    quat_rotate(quat_normalize(q), vector)
}

/// Quaternion slerp between two Euler XYZ rotations (Blender Mix Rotation).
pub fn eval_mix_rotation(a_euler: [f32; 3], b_euler: [f32; 3], t: f32) -> [f32; 3] {
    let qa = quat_normalize(quat_from_euler_xyz(a_euler));
    let mut qb = quat_normalize(quat_from_euler_xyz(b_euler));
    let t = t.clamp(0.0, 1.0);
    let mut dot = qa[0] * qb[0] + qa[1] * qb[1] + qa[2] * qb[2] + qa[3] * qb[3];
    if dot < 0.0 {
        qb = qb.map(|v| -v);
        dot = -dot;
    }
    let q = if dot > 0.999_999 {
        quat_normalize(qa.iter().zip(qb.iter()).map(|(x, y)| x + (y - x) * t).collect::<Vec<_>>().try_into().unwrap())
    } else {
        let theta = dot.clamp(-1.0, 1.0).acos();
        let sin_t = theta.sin();
        let wa = ((1.0 - t) * theta).sin() / sin_t;
        let wb = (t * theta).sin() / sin_t;
        quat_normalize([
            qa[0] * wa + qb[0] * wb,
            qa[1] * wa + qb[1] * wb,
            qa[2] * wa + qb[2] * wb,
            qa[3] * wa + qb[3] * wb,
        ])
    };
    quat_to_euler_xyz(q)
}

// --- Blackbody (Blender `blackbody_table_*` approximation, 800..12000 K) ---
const BB_R: [[f32; 3]; 7] = [
    [1.61919106e03, -2.05010916e-03, 5.02995757],
    [2.48845471e03, -1.11330907e-03, 3.22621544],
    [3.34143193e03, -4.86551192e-04, 1.76486769],
    [4.09461742e03, -1.27446582e-04, 0.725731635],
    [4.67028036e03, 2.91258199e-05, 0.126703442],
    [4.59509185e03, 2.87495649e-05, 0.150345020],
    [3.78717450e03, 9.35907826e-06, 0.399075871],
];
const BB_G: [[f32; 3]; 7] = [
    [-4.88999748e02, 6.04330754e-04, -7.55807526e-02],
    [-7.55994277e02, 3.16730098e-04, 4.78306139e-01],
    [-1.02363977e03, 1.20223470e-04, 9.36662319e-01],
    [-1.26571316e03, 4.87340896e-06, 1.27054498],
    [-1.42529332e03, -4.01150431e-05, 1.43972784],
    [-1.17554822e03, -2.16378048e-05, 1.30408023],
    [-5.00799571e02, -4.59832026e-06, 1.09098763],
];
const BB_B: [[f32; 4]; 7] = [
    [5.96945309e-11, -4.85742887e-08, -9.70622247e-05, -4.07936148e-03],
    [2.40430366e-11, 5.55021075e-08, -1.98503712e-04, 2.89312858e-02],
    [-1.40949732e-11, 1.89878968e-07, -3.56632824e-04, 9.10767778e-02],
    [-3.61460868e-11, 2.84822009e-07, -4.93211319e-04, 1.56723440e-01],
    [-1.97075738e-11, 1.75359352e-07, -2.50542825e-04, -2.22783266e-02],
    [-1.61997957e-13, -1.64216008e-08, 3.86216271e-04, -7.38077418e-01],
    [6.72650283e-13, -2.73078809e-08, 4.24098264e-04, -7.52335691e-01],
];

/// Blender `IMB_colormanagement_blackbody_temperature_to_rgb`:
/// rec709 approximation table, then rec709->scene-linear (identity matrix
/// in the default OCIO config), clamped >= 0.
pub fn eval_blackbody(temperature: f32) -> [f32; 3] {
    let rec = if temperature >= 12000.0 {
        [0.82629548, 0.99450805, 1.56630771]
    } else if temperature < 800.0 {
        [5.41329449, -0.20319390, -0.08225352]
    } else {
        let i = if temperature >= 6365.0 {
            6
        } else if temperature >= 3315.0 {
            5
        } else if temperature >= 1902.0 {
            4
        } else if temperature >= 1449.0 {
            3
        } else if temperature >= 1167.0 {
            2
        } else if temperature >= 965.0 {
            1
        } else {
            0
        };
        let t_inv = 1.0 / temperature;
        let r = BB_R[i];
        let g = BB_G[i];
        let b = BB_B[i];
        [
            r[0] * t_inv + r[1] * temperature + r[2],
            g[0] * t_inv + g[1] * temperature + g[2],
            ((b[0] * temperature + b[1]) * temperature + b[2]) * temperature + b[3],
        ]
    };
    rec.map(|v| v.max(0.0))
}

// CIE 1931 color-matching functions, 380..780 nm every 5 nm (Blender table).
const CIE_MATCH: [[f32; 3]; 81] = [
    [0.0014, 0.0000, 0.0065], [0.0022, 0.0001, 0.0105], [0.0042, 0.0001, 0.0201],
    [0.0076, 0.0002, 0.0362], [0.0143, 0.0004, 0.0679], [0.0232, 0.0006, 0.1102],
    [0.0435, 0.0012, 0.2074], [0.0776, 0.0022, 0.3713], [0.1344, 0.0040, 0.6456],
    [0.2148, 0.0073, 1.0391], [0.2839, 0.0116, 1.3856], [0.3285, 0.0168, 1.6230],
    [0.3483, 0.0230, 1.7471], [0.3481, 0.0298, 1.7826], [0.3362, 0.0380, 1.7721],
    [0.3187, 0.0480, 1.7441], [0.2908, 0.0600, 1.6692], [0.2511, 0.0739, 1.5281],
    [0.1954, 0.0910, 1.2876], [0.1421, 0.1126, 1.0419], [0.0956, 0.1390, 0.8130],
    [0.0580, 0.1693, 0.6162], [0.0320, 0.2080, 0.4652], [0.0147, 0.2586, 0.3533],
    [0.0049, 0.3230, 0.2720], [0.0024, 0.4073, 0.2123], [0.0093, 0.5030, 0.1582],
    [0.0291, 0.6082, 0.1117], [0.0633, 0.7100, 0.0782], [0.1096, 0.7932, 0.0573],
    [0.1655, 0.8620, 0.0422], [0.2257, 0.9149, 0.0298], [0.2904, 0.9540, 0.0203],
    [0.3597, 0.9803, 0.0134], [0.4334, 0.9950, 0.0087], [0.5121, 1.0000, 0.0057],
    [0.5945, 0.9950, 0.0039], [0.6784, 0.9786, 0.0027], [0.7621, 0.9520, 0.0021],
    [0.8425, 0.9154, 0.0018], [0.9163, 0.8700, 0.0017], [0.9786, 0.8163, 0.0014],
    [1.0263, 0.7570, 0.0011], [1.0567, 0.6949, 0.0010], [1.0622, 0.6310, 0.0008],
    [1.0456, 0.5668, 0.0006], [1.0026, 0.5030, 0.0003], [0.9384, 0.4412, 0.0002],
    [0.8544, 0.3810, 0.0002], [0.7514, 0.3210, 0.0001], [0.6424, 0.2650, 0.0000],
    [0.5419, 0.2170, 0.0000], [0.4479, 0.1750, 0.0000], [0.3608, 0.1382, 0.0000],
    [0.2835, 0.1070, 0.0000], [0.2187, 0.0816, 0.0000], [0.1649, 0.0610, 0.0000],
    [0.1212, 0.0446, 0.0000], [0.0874, 0.0320, 0.0000], [0.0636, 0.0232, 0.0000],
    [0.0468, 0.0170, 0.0000], [0.0329, 0.0119, 0.0000], [0.0227, 0.0082, 0.0000],
    [0.0158, 0.0057, 0.0000], [0.0114, 0.0041, 0.0000], [0.0081, 0.0029, 0.0000],
    [0.0058, 0.0021, 0.0000], [0.0041, 0.0015, 0.0000], [0.0029, 0.0010, 0.0000],
    [0.0020, 0.0007, 0.0000], [0.0014, 0.0005, 0.0000], [0.0010, 0.0004, 0.0000],
    [0.0007, 0.0002, 0.0000], [0.0005, 0.0002, 0.0000], [0.0003, 0.0001, 0.0000],
    [0.0002, 0.0001, 0.0000], [0.0002, 0.0001, 0.0000], [0.0001, 0.0000, 0.0000],
    [0.0001, 0.0000, 0.0000], [0.0001, 0.0000, 0.0000], [0.0000, 0.0000, 0.0000],
];

/// Blender `IMB_colormanagement_wavelength_to_rgb`: CIE XYZ (linear interp
/// over the flat table, as upstream) -> scene-linear sRGB matrix, clamp >= 0.
pub fn eval_wavelength(lambda_nm: f32) -> [f32; 3] {
    let flat: [f32; 81 * 3] = std::array::from_fn(|i| CIE_MATCH[i / 3][i % 3]);
    let ii = (lambda_nm - 380.0) / 5.0;
    let i = ii.floor() as i32;
    let xyz = if i < 0 || i >= 80 {
        [0.0; 3]
    } else {
        let f = ii - i as f32;
        let base = (i as usize) * 3;
        [
            flat[base] + f * (flat[base + 3] - flat[base]),
            flat[base + 1] + f * (flat[base + 4] - flat[base + 1]),
            flat[base + 2] + f * (flat[base + 5] - flat[base + 2]),
        ]
    };
    // XYZ (D65) -> linear sRGB (standard OCIO default working matrix),
    // scaled by Cycles' spectral integral normalization factor (Blender 5.3.1).
    const CYCLES_WAVELENGTH_SCALE: f32 = 0.396814;
    let m = [
        [3.2404542, -1.5371385, -0.4985314],
        [-0.9692660, 1.8760108, 0.0415560],
        [0.0556434, -0.2040259, 1.0572252],
    ];
    [
        ((m[0][0] * xyz[0] + m[0][1] * xyz[1] + m[0][2] * xyz[2]) * CYCLES_WAVELENGTH_SCALE).max(0.0),
        ((m[1][0] * xyz[0] + m[1][1] * xyz[1] + m[1][2] * xyz[2]) * CYCLES_WAVELENGTH_SCALE).max(0.0),
        ((m[2][0] * xyz[0] + m[2][1] * xyz[1] + m[2][2] * xyz[2]) * CYCLES_WAVELENGTH_SCALE).max(0.0),
    ]
}

// --- K-MAT12 runtime inputs (Fresnel / Layer Weight / curves / textures) ---

/// Blender `fresnel_dielectric_cos(cosi, eta)` (Cycles/GPU share this).
pub fn fresnel_dielectric(cosi: f32, eta: f32) -> f32 {
    let c = cosi.abs();
    let g = eta * eta - 1.0 + c * c;
    if g > 0.0 {
        let sqrt_g = g.sqrt();
        let a = (sqrt_g - c) / (sqrt_g + c);
        let b = (c * (sqrt_g + c) - 1.0) / (c * (sqrt_g - c) + 1.0);
        0.5 * a * a * (1.0 + b * b)
    } else {
        1.0
    }
}

/// Blender Fresnel node: `eta = max(ior, 1e-5)`, flipped on backfaces.
pub fn eval_fresnel_node(cosi: f32, ior: f32, backfacing: bool) -> f32 {
    let mut eta = ior.max(1e-5);
    if backfacing {
        eta = 1.0 / eta;
    }
    fresnel_dielectric(cosi, eta)
}

/// Blender Layer Weight `Facing` output (Cycles `svm_node_layer_weight`).
pub fn eval_layer_weight_facing(cosi: f32, blend: f32) -> f32 {
    let mut f = cosi.abs();
    if blend != 0.5 {
        let b = blend.clamp(0.0, 1.0 - 1e-5);
        let b = if b < 0.5 { 2.0 * b } else { 0.5 / (1.0 - b) };
        f = f.powf(b);
    }
    1.0 - f
}

/// Blender Layer Weight `Fresnel` output: eta = max(1-blend, 1e-5),
/// front-facing uses 1/eta.
pub fn eval_layer_weight_fresnel(cosi: f32, blend: f32, backfacing: bool) -> f32 {
    let eta0 = (1.0 - blend).max(1e-5);
    let eta = if backfacing { eta0 } else { 1.0 / eta0 };
    fresnel_dielectric(cosi, eta)
}

/// Blender Gradient Texture Fac (`SHD_BLEND_*` CPU multi-function formulas).
pub fn eval_gradient_texture(kind: crate::core::graph::ir::GradientTextureKind, v: [f32; 3]) -> f32 {
    use crate::core::graph::ir::GradientTextureKind as K;
    match kind {
        K::Linear => v[0].clamp(0.0, 1.0),
        K::Quadratic => {
            let r = v[0].max(0.0);
            (r * r).clamp(0.0, 1.0)
        }
        K::Easing => {
            let r = v[0].clamp(0.0, 1.0);
            let t = r * r;
            3.0 * t - 2.0 * t * r
        }
        K::Diagonal => ((v[0] + v[1]) * 0.5).clamp(0.0, 1.0),
        K::Radial => v[1].atan2(v[0]) / (2.0 * std::f32::consts::PI) + 0.5,
        K::QuadraticSphere => {
            let r = (0.999999f32 - len3(v)).max(0.0);
            r * r
        }
        K::Spherical => (0.999999f32 - len3(v)).max(0.0),
    }
}

/// Blender Magic Texture (`node_shader_tex_magic.cc` turbulence nest).
pub fn eval_magic_texture(coord: [f32; 3], scale: f32, distortion: f32, depth: u32) -> [f32; 3] {
    let co = [coord[0] * scale, coord[1] * scale, coord[2] * scale];
    let mut x = ((co[0] + co[1] + co[2]) * 5.0).sin();
    let mut y = ((-co[0] + co[1] - co[2]) * 5.0).cos();
    let mut z = -((-co[0] - co[1] + co[2]) * 5.0).cos();
    if depth > 0 {
        x *= distortion;
        y *= distortion;
        z *= distortion;
        y = -(x - y + z).cos();
        y *= distortion;
        if depth > 1 {
            x = (x - y - z).cos();
            x *= distortion;
            if depth > 2 {
                z = (-x - y - z).sin();
                z *= distortion;
                if depth > 3 {
                    x = -(-x + y - z).cos();
                    x *= distortion;
                    if depth > 4 {
                        y = (-x + y + z).sin();
                        y *= distortion;
                        if depth > 5 {
                            y = -(-x + y + z).cos();
                            y *= distortion;
                            if depth > 6 {
                                y = (-x - y + z).cos();
                                y *= distortion;
                            }
                        }
                    }
                }
            }
        }
    }
    // Blender outputs Color = (x, y, z) remapped through abs; Fac is the
    // average. Our scalar-channel node returns the Fac average.
    let _ = (x, y, z);
    let f = ((x.abs() + y.abs() + z.abs()) / 3.0).clamp(0.0, 1.0);
    [f, f, f]
}

/// Blender White Noise: deterministic hash of the integer cell + seed.
pub fn eval_white_noise(coord: [f32; 3], seed: u32) -> f32 {
    crate::core::synthesis::noise3d::hash3_f32(
        coord[0].floor() as i32,
        coord[1].floor() as i32,
        coord[2].floor() as i32,
        seed,
    )
}

/// Catmull-Rom 1D curve evaluation through `[x, y]` control points
/// (Blender Float/RGB/Vector Curves node interpolation, endpoint-clamped).
pub fn eval_curve_1d(points: &[[f32; 2]], x: f32) -> f32 {
    if points.is_empty() {
        return x;
    }
    if points.len() == 1 {
        return points[0][1];
    }
    if x <= points[0][0] {
        return points[0][1];
    }
    let last = points[points.len() - 1];
    if x >= last[0] {
        return last[1];
    }
    let mut i = 0usize;
    while i + 1 < points.len() && x > points[i + 1][0] {
        i += 1;
    }
    let p0 = points[i.saturating_sub(1)];
    let p1 = points[i];
    let p2 = points[i + 1];
    let p3 = points[(i + 2).min(points.len() - 1)];
    // Non-uniform Catmull-Rom via per-segment t hermite with finite-difference tangents.
    let t = ((x - p1[0]) / (p2[0] - p1[0]).max(1e-12)).clamp(0.0, 1.0);
    let m1 = (p2[1] - p0[1]) / (p2[0] - p0[0]).max(1e-12);
    let m2 = (p3[1] - p1[1]) / (p3[0] - p1[0]).max(1e-12);
    let dx = p2[0] - p1[0];
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * p1[1]
        + (t3 - 2.0 * t2 + t) * dx * m1
        + (-2.0 * t3 + 3.0 * t2) * p2[1]
        + (t3 - t2) * dx * m2
}

/// Radial tangent (Blender Tangent node, Radial X/Y/Z): azimuthal direction
/// `normalize(cross(axis, position))`, falling back to `fallback` when the
/// position lies on the axis.
pub fn eval_radial_tangent(axis: crate::core::graph::ir::TangentAxis, position: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    use crate::core::graph::ir::TangentAxis as A;
    let axis_v = match axis {
        A::X => [1.0, 0.0, 0.0],
        A::Y => [0.0, 1.0, 0.0],
        A::Z => [0.0, 0.0, 1.0],
    };
    let t = cross3(axis_v, position);
    let l = len3(t);
    if l <= 1e-9 {
        fallback
    } else {
        t.map(|v| v / l)
    }
}

fn srgb_decode(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Local copies of Blender `map_to_tube`/`map_to_sphere` (`math_geom.cc`)
/// for Image Texture Tube/Sphere projections.
fn map_to_tube_uv(x: f32, y: f32, z: f32) -> [f32; 2] {
    let u = if x * x + y * y < 1e-12 {
        0.5
    } else {
        let a = x.atan2(-y) / (2.0 * std::f32::consts::PI);
        a - a.floor()
    };
    [u, (z + 1.0) * 0.5]
}

fn map_to_sphere_uv(x: f32, y: f32, z: f32) -> [f32; 2] {
    let len_xy = (x * x + y * y).sqrt();
    let epsilon = 0.25 / 65536.0;
    let u = if len_xy <= z.abs() * epsilon {
        0.5
    } else {
        let a = x.atan2(-y) / (2.0 * std::f32::consts::PI);
        a - a.floor()
    };
    [u, len_xy.atan2(-z) / std::f32::consts::PI]
}

/// Samples an embedded Image Texture (RGBA) at UV coordinate (K-MAT13, `MAT-06`).
/// Supports UDIM tiles (`1001 + u + v * 10`), explicit `colorspace`, alpha channel,
/// Closest/Linear/Cubic/Smart filtering, and Repeat/Extend/Clip/Mirror extensions.
pub fn sample_image_texture_rgba(
    data: &crate::core::graph::ir::ImageTextureData,
    uv: [f32; 2],
) -> Option<[f32; 4]> {
    use crate::core::graph::ir::{ImageExtension as E, ImageInterp, ImageProjection};
    let mut local_uv = uv;
    let mut tile_buf: Option<(u32, u32, &[[f32; 3]], &[f32])> = None;
    if !data.udim_tiles.is_empty() {
        let tu = uv[0].floor() as i32;
        let tv = uv[1].floor() as i32;
        if (0..10).contains(&tu) && tv >= 0 {
            let tile_id = (1001 + tu + tv * 10) as u32;
            if let Some(tile) = data.udim_tiles.get(&tile_id) {
                local_uv = [uv[0] - tu as f32, uv[1] - tv as f32];
                tile_buf = Some((tile.width, tile.height, &tile.pixels, &tile.alpha));
            }
        }
    }
    let (w_u, h_u, pixels, alphas) =
        tile_buf.unwrap_or((data.width, data.height, &data.pixels, &data.alpha));
    let w = w_u as i64;
    let h = h_u as i64;
    if w <= 0 || h <= 0 || pixels.len() < (w * h) as usize {
        return None;
    }
    if data.extension == E::Clip
        && (!(0.0..=1.0).contains(&local_uv[0]) || !(0.0..=1.0).contains(&local_uv[1]))
    {
        return Some([0.0, 0.0, 0.0, 0.0]);
    }
    let decode_srgb = match data.colorspace.as_deref() {
        Some(cs) if cs.eq_ignore_ascii_case("non-color")
            || cs.eq_ignore_ascii_case("non_color")
            || cs.eq_ignore_ascii_case("linear")
            || cs.eq_ignore_ascii_case("raw") =>
        {
            false
        }
        Some(cs) if cs.eq_ignore_ascii_case("srgb") => true,
        _ => data.srgb,
    };
    let map_idx = |i: i64, n: i64| -> usize {
        match data.extension {
            E::Repeat => i.rem_euclid(n) as usize,
            E::Extend | E::Clip => i.clamp(0, n - 1) as usize,
            E::Mirror => {
                let p = i.rem_euclid(2 * n);
                (if p < n { p } else { 2 * n - 1 - p }) as usize
            }
        }
    };
    let texel = |x: i64, y: i64| -> [f32; 4] {
        let xx = map_idx(x, w);
        let yy = map_idx(y, h);
        let idx = yy * w_u as usize + xx;
        let c = pixels[idx];
        let rgb = if decode_srgb { c.map(srgb_decode) } else { c };
        let a = alphas.get(idx).copied().unwrap_or(1.0);
        [rgb[0], rgb[1], rgb[2], a]
    };
    let _ = ImageProjection::Flat;
    let fx = local_uv[0] * w as f32 - 0.5;
    let fy = local_uv[1] * h as f32 - 0.5;
    match data.interpolation {
        ImageInterp::Closest => Some(texel(fx.round() as i64, fy.round() as i64)),
        ImageInterp::Cubic | ImageInterp::Linear | ImageInterp::Smart => {
            let x0 = fx.floor() as i64;
            let y0 = fy.floor() as i64;
            let tx = fx - x0 as f32;
            let ty = fy - y0 as f32;
            if data.interpolation == ImageInterp::Cubic {
                let catmull = |a: f32, b: f32, c: f32, d: f32, t: f32| -> f32 {
                    0.5 * ((2.0 * b) + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                        + (-a + 3.0 * b - 3.0 * c + d) * t * t * t)
                };
                let mut out = [0.0f32; 4];
                for ch in 0..4 {
                    let row = |yy: i64| {
                        catmull(
                            texel(x0 - 1, yy)[ch],
                            texel(x0, yy)[ch],
                            texel(x0 + 1, yy)[ch],
                            texel(x0 + 2, yy)[ch],
                            tx,
                        )
                    };
                    out[ch] = catmull(row(y0 - 1), row(y0), row(y0 + 1), row(y0 + 2), ty);
                }
                Some(out.map(|v| v.clamp(0.0, 1.0)))
            } else {
                let a = texel(x0, y0);
                let b = texel(x0 + 1, y0);
                let c = texel(x0, y0 + 1);
                let d = texel(x0 + 1, y0 + 1);
                Some([
                    (a[0] * (1.0 - tx) + b[0] * tx) * (1.0 - ty) + (c[0] * (1.0 - tx) + d[0] * tx) * ty,
                    (a[1] * (1.0 - tx) + b[1] * tx) * (1.0 - ty) + (c[1] * (1.0 - tx) + d[1] * tx) * ty,
                    (a[2] * (1.0 - tx) + b[2] * tx) * (1.0 - ty) + (c[2] * (1.0 - tx) + d[2] * tx) * ty,
                    (a[3] * (1.0 - tx) + b[3] * tx) * (1.0 - ty) + (c[3] * (1.0 - tx) + d[3] * tx) * ty,
                ])
            }
        }
    }
}

/// Samples an embedded Image Texture (RGB) at UV coordinate (K-MAT13).
pub fn sample_image_texture(
    data: &crate::core::graph::ir::ImageTextureData,
    uv: [f32; 2],
) -> Option<[f32; 3]> {
    sample_image_texture_rgba(data, uv).map(|c| [c[0], c[1], c[2]])
}

/// Maps a 3D coordinate to image UV for Sphere/Tube projections
/// (Blender `map_to_sphere` / `map_to_tube` formulas on the raw coordinate).
pub fn image_projection_uv(
    proj: crate::core::graph::ir::ImageProjection,
    coord: [f32; 3],
) -> [f32; 2] {
    use crate::core::graph::ir::ImageProjection as P;
    match proj {
        P::Flat | P::Box => [coord[0], coord[1]],
        P::Tube => map_to_tube_uv(coord[0], coord[1], coord[2]),
        P::Sphere => map_to_sphere_uv(coord[0], coord[1], coord[2]),
    }
}

/// Blender Bump node normal perturbation in the bake evaluator:
/// `N' = normalize(N - (T*gx + B*gy) * strength * distance)` where gx/gy are
/// finite-difference height gradients per world unit along T/B (taps offset
/// position AND uv — documented bake-context approximation).
pub fn bump_perturb(
    normal: [f32; 3],
    tangent: [f32; 3],
    bitangent: [f32; 3],
    grad_t: f32,
    grad_b: f32,
    strength: f32,
    distance: f32,
) -> [f32; 3] {
    let f = strength * distance;
    let mut n = [
        normal[0] - (tangent[0] * grad_t + bitangent[0] * grad_b) * f,
        normal[1] - (tangent[1] * grad_t + bitangent[1] * grad_b) * f,
        normal[2] - (tangent[2] * grad_t + bitangent[2] * grad_b) * f,
    ];
    let l = len3(n);
    if l > 1e-12 {
        n = n.map(|v| v / l);
    }
    n
}

/// Blender Normal Map node decode + transform (strength scales XY).
pub fn normal_map_transform(
    encoded: [f32; 3],
    strength: f32,
    tangent: [f32; 3],
    bitangent: [f32; 3],
    normal: [f32; 3],
    space: crate::core::graph::ir::NormalMapSpace,
) -> [f32; 3] {
    use crate::core::graph::ir::NormalMapSpace as S;
    let t = [
        (2.0 * encoded[0] - 1.0) * strength,
        (2.0 * encoded[1] - 1.0) * strength,
        2.0 * encoded[2] - 1.0,
    ];
    let out = match space {
        S::Tangent => [
            tangent[0] * t[0] + bitangent[0] * t[1] + normal[0] * t[2],
            tangent[1] * t[0] + bitangent[1] * t[1] + normal[1] * t[2],
            tangent[2] * t[0] + bitangent[2] * t[1] + normal[2] * t[2],
        ],
        S::Object | S::World => t,
    };
    let l = len3(out);
    if l > 1e-12 {
        out.map(|v| v / l)
    } else {
        normal
    }
}

/// XYZ (D65) -> linear sRGB (shared by Wavelength and Sky evaluations).
pub fn xyz_to_linear_srgb(xyz: [f32; 3]) -> [f32; 3] {
    let m = [
        [3.2404542, -1.5371385, -0.4985314],
        [-0.9692660, 1.8760108, 0.0415560],
        [0.0556434, -0.2040259, 1.0572252],
    ];
    [
        (m[0][0] * xyz[0] + m[0][1] * xyz[1] + m[0][2] * xyz[2]).max(0.0),
        (m[1][0] * xyz[0] + m[1][1] * xyz[1] + m[1][2] * xyz[2]).max(0.0),
        (m[2][0] * xyz[0] + m[2][1] * xyz[1] + m[2][2] * xyz[2]).max(0.0),
    ]
}

fn sky_perez(lam: [f32; 5], theta: f32, gamma: f32) -> f32 {
    let ct = theta.cos();
    let cg = gamma.cos();
    (1.0 + lam[0] * (lam[1] / ct).exp()) * (1.0 + lam[2] * (lam[3] * gamma).exp() + lam[4] * cg * cg)
}

/// Blender Preetham sky (`sky_precompute_old` + Perez function +
/// `node_tex_sky_preetham`): evaluates linear RGB radiance for a view
/// direction given the sun direction and turbidity.
pub fn eval_preetham_sky(dir: [f32; 3], sun_dir: [f32; 3], turbidity: f32) -> [f32; 3] {
    let t = turbidity.max(0.1);
    let theta = sun_dir[2].clamp(-1.0, 1.0).acos(); // sun zenith angle
    let theta2 = theta * theta;
    let theta3 = theta2 * theta;
    let t2 = t * t;
    let chi = (4.0 / 9.0 - t / 120.0) * (std::f32::consts::PI - 2.0 * theta);
    let mut radiance = [
        ((4.0453 * t - 4.9710) * chi.tan() - 0.2155 * t + 2.4192) * 0.06,
        (0.00166 * theta3 - 0.00375 * theta2 + 0.00209 * theta) * t2
            + (-0.02903 * theta3 + 0.06377 * theta2 - 0.03202 * theta + 0.00394) * t
            + (0.11693 * theta3 - 0.21196 * theta2 + 0.06052 * theta + 0.25886),
        (0.00275 * theta3 - 0.00610 * theta2 + 0.00317 * theta) * t2
            + (-0.04214 * theta3 + 0.08970 * theta2 - 0.04153 * theta + 0.00516) * t
            + (0.15346 * theta3 - 0.26756 * theta2 + 0.06670 * theta + 0.26688),
    ];
    let config_y = [
        0.1787 * t - 1.4630,
        -0.3554 * t + 0.4275,
        -0.0227 * t + 5.3251,
        0.1206 * t - 2.5771,
        -0.0670 * t + 0.3703,
    ];
    let config_x = [
        -0.0193 * t - 0.2592,
        -0.0665 * t + 0.0008,
        -0.0004 * t + 0.2125,
        -0.0641 * t - 0.8989,
        -0.0033 * t + 0.0452,
    ];
    let config_y2 = [
        -0.0167 * t - 0.2608,
        -0.0950 * t + 0.0092,
        -0.0079 * t + 0.2102,
        -0.0441 * t - 1.6537,
        -0.0109 * t + 0.0529,
    ];
    radiance[0] /= sky_perez(config_y, theta, 0.0);
    radiance[1] /= sky_perez(config_x, theta, 0.0);
    radiance[2] /= sky_perez(config_y2, theta, 0.0);

    let view_theta = dir[2].clamp(-1.0, 1.0).acos();
    let gamma = (dir[0] * sun_dir[0] + dir[1] * sun_dir[1] + dir[2] * sun_dir[2]).clamp(-1.0, 1.0).acos();
    let big_y = radiance[0] * sky_perez(config_y, view_theta, gamma);
    let x = radiance[1] * sky_perez(config_x, view_theta, gamma);
    let y = radiance[2] * sky_perez(config_y2, view_theta, gamma);
    let xyz = if y.abs() > 1e-12 {
        [big_y * x / y, big_y, big_y * (1.0 - x - y) / y]
    } else {
        [0.0, 0.0, 0.0]
    };
    xyz_to_linear_srgb(xyz)
}

/// Sun direction from Blender Sky Texture elevation/rotation:
/// elevation above horizon, rotation azimuth (0 = +Y, clockwise).
pub fn sky_sun_direction(elevation: f32, rotation: f32) -> [f32; 3] {
    let (ce, se) = (elevation.cos(), elevation.sin());
    let (cr, sr) = rotation.sin_cos();
    let v = [ce * sr, ce * cr, se];
    let l = len3(v);
    if l > 1e-12 { v.map(|x| x / l) } else { [0.0, 1.0, 0.0] }
}

/// Blender Light Falloff node curves (strength scaled by distance falloff).
pub fn eval_light_falloff(kind: crate::core::graph::ir::LightFalloffKind, strength: f32, distance: f32) -> f32 {
    use crate::core::graph::ir::LightFalloffKind as K;
    let d = distance.max(0.0);
    let out = match kind {
        K::Constant => strength,
        K::Linear => strength / d.max(1e-4),
        K::Quadratic => strength / (d * d).max(1e-8),
    };
    if out.is_finite() { out } else { 0.0 }
}

/// IES candela sampling: uniform-azimuth profile over 0..180 degrees
/// (Blender IES light distribution lookup, simplified azimuth model).
pub fn eval_ies(profile: &[f32], theta_rad: f32) -> f32 {
    if profile.is_empty() {
        return 0.0;
    }
    if profile.len() == 1 {
        return profile[0].max(0.0);
    }
    let deg = theta_rad.clamp(0.0, std::f32::consts::PI) * 180.0 / std::f32::consts::PI;
    let step = 180.0 / (profile.len() - 1) as f32;
    let pos = (deg / step).clamp(0.0, (profile.len() - 1) as f32);
    let i = pos.floor() as usize;
    let frac = pos - i as f32;
    let a = profile[i];
    let b = profile[(i + 1).min(profile.len() - 1)];
    (a + (b - a) * frac).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kmot_mat14_math_oracles() {
        // Blender node semantics (node_shader_math.cc MaterialX section).
        assert_eq!(eval_math(MathOp::Add, 2.0, 3.0, 0.0), 5.0);
        assert_eq!(eval_math(MathOp::Divide, 1.0, 0.0, 0.0), 0.0, "safe divide guard");
        assert_eq!(eval_math(MathOp::Logarithm, 8.0, 2.0, 0.0), 3.0, "log base b");
        assert_eq!(eval_math(MathOp::Snap, 3.7, 2.0, 0.0), 2.0, "snap floors");
        assert_eq!(eval_math(MathOp::Pingpong, 0.5, 1.0, 0.0), 0.5);
        assert_eq!(eval_math(MathOp::Pingpong, 1.0, 1.0, 0.0), 1.0);
        assert_eq!(eval_math(MathOp::Pingpong, 2.0, 1.0, 0.0), 0.0);
        assert_eq!(eval_math(MathOp::Pingpong, 3.0, 0.0, 0.0), 0.0);
        assert_eq!(eval_math(MathOp::Wrap, 12.0, 0.0, 10.0), 2.0);
        assert_eq!(eval_math(MathOp::Wrap, -3.0, 0.0, 10.0), 7.0);
        assert_eq!(eval_math(MathOp::FlooredModulo, -1.0, 2.0, 0.0), 1.0);
        assert_eq!(eval_math(MathOp::Modulo, -1.0, 2.0, 0.0), -1.0, "trunc modulo keeps sign");
        assert_eq!(eval_math(MathOp::SmoothMin, 0.0, 1.0, 0.0), 0.0, "k=0 is plain min");
        let smin = eval_math(MathOp::SmoothMin, 0.0, 0.1, 1.0);
        assert!(smin < 0.0 && smin > -0.2, "smooth min dips below min: {smin}");
        assert_eq!(eval_math(MathOp::Fraction, -0.25, 0.0, 0.0), 0.75);
        assert_eq!(eval_math(MathOp::Compare, 1.0, 1.05, 0.1), 1.0);
        assert_eq!(eval_math(MathOp::Compare, 0.0, 1.0, 0.1), 0.0);
        assert_eq!(eval_math(MathOp::Compare, 2.0, 1.0, 0.1), 1.0);
        assert_eq!(eval_math(MathOp::MultiplyAdd, 2.0, 3.0, 4.0), 10.0);
    }

    #[test]
    fn kmot_mat14_vector_math_oracles() {
        let v = |p: ParamValue| p.as_vec3();
        assert_eq!(
            v(eval_vector_math(VectorMathOp::CrossProduct, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3], 1.0)),
            [0.0, 0.0, 1.0]
        );
        assert_eq!(eval_vector_math(VectorMathOp::DotProduct, [1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [0.0; 3], 1.0).as_scalar(), 32.0);
        assert_eq!(eval_vector_math(VectorMathOp::Length, [3.0, 4.0, 0.0], [0.0; 3], [0.0; 3], 1.0).as_scalar(), 5.0);
        // Project (2,2,0) onto (1,0,0) scaled 1 -> (2,0,0).
        assert_eq!(v(eval_vector_math(VectorMathOp::Project, [2.0, 2.0, 0.0], [1.0, 0.0, 0.0], [0.0; 3], 1.0)), [2.0, 0.0, 0.0]);
        // Reflect (1,-1,0) about normal (0,1,0) -> (1,1,0).
        assert_eq!(v(eval_vector_math(VectorMathOp::Reflect, [1.0, -1.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3], 1.0)), [1.0, 1.0, 0.0]);
        // Normalize (0,3,0) scale 2 -> (0,2,0).
        assert_eq!(v(eval_vector_math(VectorMathOp::Normalize, [0.0, 3.0, 0.0], [0.0; 3], [0.0; 3], 2.0)), [0.0, 2.0, 0.0]);
        // Faceforward: dot(ref,normal) >= 0 flips the vector.
        assert_eq!(v(eval_vector_math(VectorMathOp::Faceforward, [1.0, 2.0, 3.0], [0.0, 1.0, 0.0], [0.0, 1.0, 0.0], 1.0)), [-1.0, -2.0, -3.0]);
        // Snap floors per component.
        assert_eq!(v(eval_vector_math(VectorMathOp::Snap, [3.7, -0.2, 5.9], [2.0, 1.0, 2.0], [0.0; 3], 1.0)), [2.0, -1.0, 4.0]);
    }

    #[test]
    fn kmot_mat14_color_oracles() {
        // Bright/contrast: neutral -> identity; contrast 1 doubles slope.
        assert_eq!(eval_bright_contrast([0.25, 0.5, 0.75], 0.0, 0.0), [0.25, 0.5, 0.75]);
        assert_eq!(eval_bright_contrast([0.5, 0.5, 0.5], 0.1, 1.0), [0.6, 0.6, 0.6]);
        // Gamma.
        assert_eq!(eval_gamma([0.25, 0.0, 1.0], 2.0), [0.0625, 0.0, 1.0]);
        // RGB->BW luma weights.
        assert!((eval_rgb_to_bw([1.0, 0.0, 0.0]) - 0.2126).abs() < 1e-7);
        // HSV adjust: hue+0.5 rotates red -> cyan; saturation 0 -> gray value.
        let cyan = eval_hsv_adjust([1.0, 0.0, 0.0], 1.0, 1.0, 1.0, 1.0);
        assert!(cyan[1] > 0.9 && cyan[2] > 0.9 && cyan[0] < 0.1, "red +0.5 hue must be cyan: {cyan:?}");
        let gray = eval_hsv_adjust([1.0, 0.0, 0.0], 0.5, 0.0, 1.0, 1.0);
        assert_eq!(gray, [1.0, 1.0, 1.0]);
        // MapRange stepped/smootherstep endpoints.
        assert_eq!(eval_map_range(0.75, 0.0, 1.0, 0.0, 1.0, MapRangeInterp::Stepped, true), 0.0);
        assert_eq!(eval_map_range(0.5, 0.0, 1.0, 0.0, 2.0, MapRangeInterp::Smootherstep, true), 1.0);
        // Blackbody: 6500K near-white, 2000K strongly red-dominant (Blender table).
        let daylight = eval_blackbody(6500.0);
        assert!(daylight.iter().all(|c| *c > 0.7 && *c < 1.6), "6500K must be near white: {daylight:?}");
        let warm = eval_blackbody(2000.0);
        assert!(warm[0] > warm[2] + 0.5, "2000K must be warm red: {warm:?}");
        let hot = eval_blackbody(12000.0);
        assert_eq!(hot, [0.82629548, 0.99450805, 1.56630771]);
        // Wavelength: 555nm is peak green; 450nm blue-dominant; outside -> black.
        let green = eval_wavelength(555.0);
        assert!(green[1] > green[0] && green[1] > green[2], "555nm must be green: {green:?}");
        let blue = eval_wavelength(450.0);
        assert!(blue[2] > blue[0], "450nm must be blue-dominant: {blue:?}");
        assert_eq!(eval_wavelength(300.0), [0.0, 0.0, 0.0]);
        // Vector rotate: +90deg about Z maps X -> Y.
        let r = eval_vector_rotate([1.0, 0.0, 0.0], [0.0, 0.0, std::f32::consts::FRAC_PI_2], 0.0, VectorRotateMode::EulerXyz);
        assert!(r[1] > 0.999 && r[0].abs() < 0.001, "Euler Z90 must map X->Y: {r:?}");
        // Mix rotation 0 -> 90deg about Z at t=0.5 bisects.
        let mid = eval_mix_rotation([0.0, 0.0, 0.0], [0.0, 0.0, std::f32::consts::FRAC_PI_2], 0.5);
        assert!((mid[2] - std::f32::consts::FRAC_PI_4).abs() < 1e-4, "slerp midpoint: {mid:?}");
    }

    #[test]
    fn kmot_mat12plus_fresnel_layerweight_gradient_curve_oracles() {
        use crate::core::graph::ir::{GradientTextureKind as GK, ImageExtension, ImageInterp, ImageTextureData};
        // Fresnel dielectric: normal incidence n=1.5 -> ((1.5-1)/(1.5+1))^2 = 0.04.
        let f0 = eval_fresnel_node(1.0, 1.5, false);
        assert!((f0 - 0.04).abs() < 1e-6, "F0 at normal incidence must be 0.04, got {f0}");
        // Grazing -> tends to 1.
        let grazing = eval_fresnel_node(0.0, 1.5, false);
        assert!(grazing > 0.99, "grazing fresnel must approach 1, got {grazing}");
        // LayerWeight facing: blend 0.5 is linear 1-|cos|.
        assert_eq!(eval_layer_weight_facing(0.25, 0.5), 0.75);
        assert_eq!(eval_layer_weight_facing(1.0, 0.5), 0.0);
        // LayerWeight fresnel at blend 0.5: eta_max(1-0.5)=0.5 -> front 1/0.5=2.
        let lwf = eval_layer_weight_fresnel(1.0, 0.5, false);
        let expect: f32 = ((2.0f32 - 1.0) / (2.0 + 1.0)).powi(2);
        assert!((lwf - expect).abs() < 1e-6, "layerweight fresnel eta=2 F0={expect}, got {lwf}");

        // Gradient texture kinds (Blender CPU multi-function formulas).
        assert_eq!(eval_gradient_texture(GK::Linear, [0.25, 9.0, 0.0]), 0.25);
        assert_eq!(eval_gradient_texture(GK::Quadratic, [0.5, 0.0, 0.0]), 0.25);
        let ease = eval_gradient_texture(GK::Easing, [0.5, 0.0, 0.0]);
        assert_eq!(ease, 0.5, "easing at 0.5 must be 0.5 (smoothstep midpoint)");
        assert_eq!(eval_gradient_texture(GK::Diagonal, [0.2, 0.4, 0.0]), 0.3);
        let radial = eval_gradient_texture(GK::Radial, [1.0, 0.0, 0.0]);
        assert_eq!(radial, 0.5);
        let spherical = eval_gradient_texture(GK::Spherical, [0.0, 0.0, 0.0]);
        assert!((spherical - 0.999999).abs() < 1e-6, "spherical at origin: {spherical}");

        // Curve: identity line stays identity; endpoints clamp.
        let line = [[0.0, 0.0], [0.5, 0.5], [1.0, 1.0]];
        assert!((eval_curve_1d(&line, 0.25) - 0.25).abs() < 1e-6);
        assert_eq!(eval_curve_1d(&line, -1.0), 0.0);
        assert_eq!(eval_curve_1d(&line, 2.0), 1.0);
        // S-curve points: midpoint stays 0.5 for symmetric control points.
        let s = [[0.0, 0.0], [0.25, 0.1], [0.75, 0.9], [1.0, 1.0]];
        assert!((eval_curve_1d(&s, 0.5) - 0.5).abs() < 1e-6, "symmetric curve midpoint");

        // Image texture: bilinear center of a 2x2 checker (linear, no sRGB).
        let img = ImageTextureData {
            width: 2,
            height: 2,
            pixels: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            projection: Default::default(),
            extension: ImageExtension::Repeat,
            interpolation: ImageInterp::Linear,
            srgb: false,
            blend: 0.0,
            ..Default::default()
        };
        let center = sample_image_texture(&img, [0.5, 0.5]).unwrap();
        assert!(center.iter().all(|c| (*c - 0.25).abs() < 1e-6), "bilinear center must average all texels: {center:?}");
        let corner = sample_image_texture(&img, [0.25, 0.25]).unwrap();
        assert_eq!(corner, [0.0, 0.0, 0.0]);
        // Repeat wraps.
        let wrapped = sample_image_texture(&img, [1.25, 0.25]).unwrap();
        assert_eq!(wrapped, corner);
        // Closest picks nearest texel.
        let mut img2 = img.clone();
        img2.interpolation = ImageInterp::Closest;
        assert_eq!(sample_image_texture(&img2, [0.9, 0.1]).unwrap(), [1.0, 0.0, 0.0]);
        // Clip returns black outside.
        let mut img3 = img.clone();
        img3.extension = ImageExtension::Clip;
        assert_eq!(sample_image_texture(&img3, [1.5, 0.5]).unwrap(), [0.0, 0.0, 0.0]);
        // sRGB decode: 0.5 sRGB -> ~0.2140 linear.
        let mut img4 = img.clone();
        img4.srgb = true;
        img4.pixels = vec![[0.5; 3]; 4];
        let dec = sample_image_texture(&img4, [0.5, 0.5]).unwrap();
        assert!((dec[0] - 0.21404114).abs() < 1e-5, "sRGB 0.5 decode: {dec:?}");

        // MAT-06: alpha channel + Non-Color colorspace + UDIM tile 1002.
        let mut img5 = img.clone();
        img5.srgb = true;
        img5.colorspace = Some("Non-Color".into());
        img5.pixels = vec![[0.5; 3]; 4];
        img5.alpha = vec![0.25, 0.25, 0.75, 0.75];
        img5.udim_tiles.insert(
            1002,
            crate::core::graph::ir::ImageUdimTile {
                width: 1,
                height: 1,
                pixels: vec![[0.8, 0.4, 0.2]],
                alpha: vec![0.6],
            },
        );
        let rgba_nc = sample_image_texture_rgba(&img5, [0.5, 0.5]).unwrap();
        assert!((rgba_nc[0] - 0.5).abs() < 1e-5 && (rgba_nc[3] - 0.5).abs() < 1e-5);
        let rgba_udim = sample_image_texture_rgba(&img5, [1.5, 0.5]).unwrap();
        assert!((rgba_udim[0] - 0.8).abs() < 1e-5 && (rgba_udim[3] - 0.6).abs() < 1e-5);
    }
}
