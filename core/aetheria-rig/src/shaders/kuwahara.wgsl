// Anisotropic Kuwahara painterly post-process filter (adapted from Blender
// `compositor_kuwahara_anisotropic.glsl`, GPL-2.0-or-later -> GPL-3.0-or-later).

struct KuwaharaUniform {
    texel_size: vec2<f32>,
    radius: f32,
    sharpness: f32,
};

@group(0) @binding(0) var<uniform> params: KuwaharaUniform;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var src_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    var out: VsOut;
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    out.uv = vec2<f32>(x, y);
    out.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    return out;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let ts = params.texel_size;
    let r = i32(clamp(params.radius, 1.0, 6.0));
    let q = max(params.sharpness, 2.0);

    // Local Sobel structure tensor for dominant brush orientation
    let tl = luma(textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-ts.x, -ts.y)).rgb);
    let tc = luma(textureSample(src_tex, src_sampler, in.uv + vec2<f32>(0.0, -ts.y)).rgb);
    let tr = luma(textureSample(src_tex, src_sampler, in.uv + vec2<f32>(ts.x, -ts.y)).rgb);
    let ml = luma(textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-ts.x, 0.0)).rgb);
    let mr = luma(textureSample(src_tex, src_sampler, in.uv + vec2<f32>(ts.x, 0.0)).rgb);
    let bl = luma(textureSample(src_tex, src_sampler, in.uv + vec2<f32>(-ts.x, ts.y)).rgb);
    let bc = luma(textureSample(src_tex, src_sampler, in.uv + vec2<f32>(0.0, ts.y)).rgb);
    let br = luma(textureSample(src_tex, src_sampler, in.uv + vec2<f32>(ts.x, ts.y)).rgb);

    let gx = (tr + 2.0 * mr + br) - (tl + 2.0 * ml + bl);
    let gy = (bl + 2.0 * bc + br) - (tl + 2.0 * tc + tr);
    let angle = 0.5 * atan2(2.0 * gx * gy, gx * gx - gy * gy);
    let ca = cos(angle);
    let sa = sin(angle);

    var m = array<vec3<f32>, 4>(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
    var s = array<vec3<f32>, 4>(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
    var w_cnt = array<f32, 4>(0.0, 0.0, 0.0, 0.0);

    for (var y: i32 = -r; y <= r; y = y + 1) {
        for (var x: i32 = -r; x <= r; x = x + 1) {
            let fx = f32(x);
            let fy = f32(y);
            let rx = fx * ca - fy * sa;
            let ry = fx * sa + fy * ca;
            let c = textureSample(src_tex, src_sampler, in.uv + vec2<f32>(rx, ry) * ts).rgb;
            let qi = select(0u, 1u, x >= 0) + select(0u, 2u, y >= 0);
            m[qi] = m[qi] + c;
            s[qi] = s[qi] + c * c;
            w_cnt[qi] = w_cnt[qi] + 1.0;
        }
    }

    var out_col = vec3<f32>(0.0);
    var w_sum = 0.0;
    for (var i: u32 = 0u; i < 4u; i = i + 1u) {
        let cnt = max(w_cnt[i], 1.0);
        let mean = m[i] / cnt;
        let variance = max(s[i] / cnt - mean * mean, vec3<f32>(0.0));
        let sigma2 = variance.r + variance.g + variance.b;
        let w = 1.0 / (1.0 + pow(sigma2 * 100.0, 0.5 * q));
        out_col = out_col + mean * w;
        w_sum = w_sum + w;
    }
    let center_a = textureSample(src_tex, src_sampler, in.uv).a;
    return vec4<f32>(out_col / max(w_sum, 1e-5), center_a);
}
