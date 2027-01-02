
struct OutlineUniform {
    dims: vec4<f32>,
    params: vec4<f32>,
    ink_color: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: OutlineUniform;
@group(0) @binding(1) var shaded_tex: texture_2d<f32>;
@group(0) @binding(2) var normal_tex: texture_2d<f32>;
@group(0) @binding(3) var albedo_tex: texture_2d<f32>;
@group(0) @binding(4) var object_id_tex: texture_2d<u32>;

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

fn linear_to_srgb_f(c_in: f32) -> f32 {
    let c = clamp(c_in, 0.0, 1.0);
    if (c <= 0.0031308) {
        return 12.92 * c;
    }
    return clamp(1.055 * pow(c, 1.0 / 2.4) - 0.055, 0.0, 1.0);
}

fn cbrt_signed(x: f32) -> f32 {
    return sign(x) * pow(max(abs(x), 0.0), 1.0 / 3.0);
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

fn oklab_to_linear_rgb(lab: vec3<f32>) -> vec3<f32> {
    let l_ = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
    let m_ = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
    let s_ = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    return vec3<f32>(
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
    );
}

fn oklab_darken_srgb(rgb: vec3<f32>, darken: f32) -> vec3<f32> {
    let lab = srgb_to_oklab(rgb);
    let lp = clamp(lab.x * (1.0 - darken), 0.0, 1.0);
    let lin = oklab_to_linear_rgb(vec3<f32>(lp, lab.y * 0.85, lab.z * 0.85));
    return vec3<f32>(linear_to_srgb_f(lin.r), linear_to_srgb_f(lin.g), linear_to_srgb_f(lin.b));
}

fn resolve_edge_color(base_rgb: vec3<f32>, darken: f32) -> vec3<f32> {
    if (u.ink_color.w > 0.5) {
        return u.ink_color.rgb;
    }
    return oklab_darken_srgb(base_rgb, darken);
}

fn oklab_dist_sq_srgb(a: vec3<f32>, b: vec3<f32>) -> f32 {
    let d = srgb_to_oklab(a) - srgb_to_oklab(b);
    return dot(d, d);
}

fn clamp_coord(c: vec2<i32>) -> vec2<i32> {
    let max_c = vec2<i32>(i32(u.dims.x) - 1, i32(u.dims.y) - 1);
    return clamp(c, vec2<i32>(0, 0), max_c);
}

fn pair_edge_weight(
    ci: vec2<i32>,
    cj: vec2<i32>,
    id_i: u32,
    nz_i: vec4<f32>,
    alb_i: vec4<f32>,
    step_dir: vec2<f32>,
) -> f32 {
    let ccj = clamp_coord(cj);
    let id_j = textureLoad(object_id_tex, ccj, 0).r;
    if (id_j == 0u) {
        return 0.0;
    }
    let nz_j = textureLoad(normal_tex, ccj, 0);
    let alb_j = textureLoad(albedo_tex, ccj, 0);
    let soft_contour = u.ink_color.w <= 0.5 && u.params.z > 0.80;

    let i_is_far = nz_i.w >= nz_j.w;
    let d_near = min(nz_i.w, nz_j.w);
    let d_far = max(nz_i.w, nz_j.w);
    let scene_rad = max(u.dims.w, 0.1);
    let n_far = select(nz_j.xyz, nz_i.xyz, i_is_far);
    let step_fn = select(-step_dir, step_dir, i_is_far);

    let ps = ((2.0 * tan(u.dims.z * 0.5) * max(d_far * scene_rad, 1e-4)) / max(u.dims.y, 1.0)) / scene_rad;
    let slope_num = n_far.x * step_fn.x - n_far.y * step_fn.y;
    let z_pred = d_far + (slope_num / max(n_far.z, 0.05)) * ps;
    let overlap_pad = select(0.05, 0.018, soft_contour);
    let overlap = d_near < (z_pred - (overlap_pad / scene_rad + 1.5 * ps));

    if (overlap) {
        return select(0.0, 1.0, i_is_far);
    }

    if (id_i != id_j) {
        let color_d2 = oklab_dist_sq_srgb(alb_i.rgb, alb_j.rgb);
        if (soft_contour && color_d2 < 0.045) {
            return 0.0;
        }
        let draw_side = i_is_far || (abs(nz_i.w - nz_j.w) < 1e-4 && id_i < id_j);
        if (!draw_side) {
            return 0.0;
        }
        if (color_d2 < 0.028) {
            return 0.34;
        }
        return 0.78;
    }

    let ni = normalize(nz_i.xyz);
    let nj = normalize(nz_j.xyz);
    let ndot = dot(ni, nj);
    if (ndot < u.params.y && nz_i.z <= nz_j.z) {
        let t = clamp((u.params.y - ndot) / 0.28, 0.0, 1.0);
        return mix(0.28, 0.70, t);
    }

    if (!soft_contour && oklab_dist_sq_srgb(alb_i.rgb, alb_j.rgb) > u.params.z) {
        let li = dot(alb_i.rgb, vec3<f32>(0.299, 0.587, 0.114));
        let lj = dot(alb_j.rgb, vec3<f32>(0.299, 0.587, 0.114));
        if (li <= lj) {
            return 0.58;
        }
    }

    return 0.0;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let ci = vec2<i32>(in.pos.xy);
    let shaded = textureLoad(shaded_tex, clamp_coord(ci), 0);
    let id_i = textureLoad(object_id_tex, clamp_coord(ci), 0).r;
    let darken = u.params.x;
    let soft_contour = u.ink_color.w <= 0.5 && u.params.z > 0.80;

    if (id_i == 0u) {
        if (u.params.w <= 0.001) {
            return shaded;
        }
        let w_f = clamp(u.params.w, 1.0, 3.0);
        let r_max = i32(ceil(w_f));
        var hit = false;
        var hit_col = shaded.rgb;
        var best_d2 = 9999.0;
        let max_d2 = (w_f + 0.55) * (w_f + 0.55);
        for (var dy: i32 = -3; dy <= 3; dy = dy + 1) {
            for (var dx: i32 = -3; dx <= 3; dx = dx + 1) {
                if (abs(dx) <= r_max && abs(dy) <= r_max && (dx != 0 || dy != 0)) {
                    let d2 = f32(dx * dx + dy * dy);
                    if (d2 <= max_d2) {
                        let nb = clamp_coord(ci + vec2<i32>(dx, dy));
                        if (textureLoad(object_id_tex, nb, 0).r > 0u && d2 < best_d2) {
                            hit = true;
                            best_d2 = d2;
                            hit_col = textureLoad(shaded_tex, nb, 0).rgb;
                        }
                    }
                }
            }
        }
        if (hit) {
            let ec = resolve_edge_color(hit_col, darken);
            let dist = sqrt(best_d2);
            let aa_cov = clamp((w_f + 0.45 - dist) / 0.45, 0.0, 1.0);
            let cov = select(aa_cov, min(aa_cov, 0.72), soft_contour);
            if (cov > 0.001) {
                return vec4<f32>(mix(shaded.rgb, ec, cov), 1.0);
            }
        }
        return shaded;
    }

    if (u.params.w <= 0.001) {
        return shaded;
    }

    let nz_i = textureLoad(normal_tex, clamp_coord(ci), 0);
    let alb_i = textureLoad(albedo_tex, clamp_coord(ci), 0);

    var edge_w = pair_edge_weight(ci, ci + vec2<i32>(1, 0), id_i, nz_i, alb_i, vec2<f32>(1.0, 0.0));
    edge_w = max(edge_w, pair_edge_weight(ci, ci + vec2<i32>(0, 1), id_i, nz_i, alb_i, vec2<f32>(0.0, 1.0)));
    edge_w = max(edge_w, pair_edge_weight(ci, ci + vec2<i32>(-1, 0), id_i, nz_i, alb_i, vec2<f32>(-1.0, 0.0)));
    edge_w = max(edge_w, pair_edge_weight(ci, ci + vec2<i32>(0, -1), id_i, nz_i, alb_i, vec2<f32>(0.0, -1.0)));

    if (edge_w > 0.001) {
        let ec = resolve_edge_color(shaded.rgb, darken);
        let tinted_ec = mix(oklab_darken_srgb(shaded.rgb, clamp(darken * 0.65, 0.20, 0.75)), ec, clamp(edge_w, 0.0, 1.0));
        let alpha_w = select(edge_w, edge_w * 0.52, soft_contour);
        return vec4<f32>(mix(shaded.rgb, tinted_ec, alpha_w), shaded.a);
    }
    return shaded;
}
