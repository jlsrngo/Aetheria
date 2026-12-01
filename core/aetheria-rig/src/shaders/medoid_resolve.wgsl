// Pilar 2 Pass 3: Perceptual OKLab Medoid SSAA Downsample Resolve (`S x S -> 1`, `S = 2`).
// Picks the actual crisp sample within each `2x2` SSAA block minimizing sum of OKLab distances,
// preventing grey MSAA halo blur around 1px anime ink outlines.

struct ResolveUniform {
    // x = ssaa_w, y = ssaa_h, z = ssaa_scale (2), w = unused
    dims: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: ResolveUniform;
@group(0) @binding(1) var ssaa_tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0)
    );
    var out: VsOut;
    out.pos = vec4<f32>(p[vid], 0.0, 1.0);
    return out;
}

fn srgb_to_linear_f(c: f32) -> f32 {
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

fn srgb_to_oklab(c: vec3<f32>) -> vec3<f32> {
    let r = max(srgb_to_linear_f(c.r), 0.0);
    let g = max(srgb_to_linear_f(c.g), 0.0);
    let b = max(srgb_to_linear_f(c.b), 0.0);
    let l = pow(max(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b, 0.0), 1.0 / 3.0);
    let m = pow(max(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b, 0.0), 1.0 / 3.0);
    let s = pow(max(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b, 0.0), 1.0 / 3.0);
    return vec3<f32>(
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s
    );
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let s = i32(clamp(u.dims.z, 1.0, 2.0));
    let max_c = vec2<i32>(i32(u.dims.x) - 1, i32(u.dims.y) - 1);
    let base_c = vec2<i32>(in.pos.xy) * s;

    if (s == 1) {
        return textureLoad(ssaa_tex, clamp(base_c, vec2<i32>(0, 0), max_c), 0);
    }

    var cols = array<vec4<f32>, 4>(
        textureLoad(ssaa_tex, clamp(base_c + vec2<i32>(0, 0), vec2<i32>(0, 0), max_c), 0),
        textureLoad(ssaa_tex, clamp(base_c + vec2<i32>(1, 0), vec2<i32>(0, 0), max_c), 0),
        textureLoad(ssaa_tex, clamp(base_c + vec2<i32>(0, 1), vec2<i32>(0, 0), max_c), 0),
        textureLoad(ssaa_tex, clamp(base_c + vec2<i32>(1, 1), vec2<i32>(0, 0), max_c), 0)
    );
    var labs = array<vec3<f32>, 4>(
        srgb_to_oklab(cols[0].rgb),
        srgb_to_oklab(cols[1].rgb),
        srgb_to_oklab(cols[2].rgb),
        srgb_to_oklab(cols[3].rgb)
    );

    var best_idx = 0u;
    var best_cost = 1e9;
    for (var i = 0u; i < 4u; i = i + 1u) {
        var acc = 0.0;
        for (var j = 0u; j < 4u; j = j + 1u) {
            acc = acc + length(labs[i] - labs[j]);
        }
        if (acc < best_cost) {
            best_cost = acc;
            best_idx = i;
        }
    }
    return cols[best_idx];
}
