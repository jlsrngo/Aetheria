// Pilar 2 Pass 3: Perceptual OKLab Medoid SSAA Downsample Resolve (`S x S -> 1`, `S = 2`).
// Picks the actual crisp sample within each `2x2` SSAA block minimizing sum of OKLab distances,
// preventing grey MSAA halo blur around 1px anime ink outlines.

struct ResolveUniform {
    // x = ssaa_w, y = ssaa_h, z = ssaa_scale (2), w = unused
    dims: vec4<f32>,
    // x = ssao_strength, y = bloom_strength, z = dof_strength, w = dof_focus_z
    post_params: vec4<f32>,
    // x = dof_aperture, y = agx_flag (>0.5 enables AgX tonemap), z = ssgi_strength, w = motion_blur_strength
    post_extra: vec4<f32>,
    // x = scene_rad, y = has_prev_vp (>0.5), z,w = unused
    fx_meta: vec4<f32>,
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> u: ResolveUniform;
@group(0) @binding(1) var ssaa_tex: texture_2d<f32>;
@group(0) @binding(2) var normal_z_tex: texture_2d<f32>;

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

fn agx_tonemap(col: vec3<f32>) -> vec3<f32> {
    let inset = mat3x3<f32>(
        vec3<f32>(0.84247906, 0.04232824, 0.04237565),
        vec3<f32>(0.07843360, 0.87846864, 0.07843360),
        vec3<f32>(0.07922375, 0.07916613, 0.87914297)
    );
    let outset = mat3x3<f32>(
        vec3<f32>(1.19687900, -0.05289685, -0.05297164),
        vec3<f32>(-0.09802088, 1.15190313, -0.09804345),
        vec3<f32>(-0.09902974, -0.09896118, 1.15107367)
    );
    let c = max(inset * max(col, vec3<f32>(0.0)), vec3<f32>(1e-5));
    let log_c = clamp((log2(c) + vec3<f32>(12.47393)) / 16.5, vec3<f32>(0.0), vec3<f32>(1.0));
    let x2 = log_c * log_c;
    let x4 = x2 * x2;
    let s = 15.5 * x4 * x2 - 40.14 * x4 * log_c + 31.96 * x4 - 6.868 * x2 * log_c + 0.4298 * x2 + 0.1191 * log_c - 0.00232;
    return clamp(outset * s, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let s = i32(clamp(u.dims.z, 1.0, 2.0));
    let max_c = vec2<i32>(i32(u.dims.x) - 1, i32(u.dims.y) - 1);
    let base_c = vec2<i32>(in.pos.xy) * s;

    var base_col = textureLoad(ssaa_tex, clamp(base_c, vec2<i32>(0, 0), max_c), 0);
    if (s == 2) {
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
        base_col = cols[best_idx];
    }

    let ssao_str = max(u.post_params.x, 0.0);
    let bloom_str = max(u.post_params.y, 0.0);
    let dof_str = max(u.post_params.z, 0.0);
    let agx_on = u.post_extra.y > 0.5;
    let ssgi_str = max(u.post_extra.z, 0.0);
    let mb_str = max(u.post_extra.w, 0.0);
    if (ssao_str <= 1e-4 && bloom_str <= 1e-4 && dof_str <= 1e-4 && !agx_on && ssgi_str <= 1e-4 && mb_str <= 1e-4) {
        return base_col;
    }

    var rgb = base_col.rgb;
    let center_nz = textureLoad(normal_z_tex, clamp(base_c, vec2<i32>(0, 0), max_c), 0);
    let center_z = center_nz.w;

    var dirs = array<vec2<i32>, 8>(
        vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
        vec2<i32>(1, 1), vec2<i32>(-1, 1), vec2<i32>(1, -1), vec2<i32>(-1, -1)
    );

    // 1. Depth of Field (CoC blur gated on normalized view-Z difference)
    if (dof_str > 1e-4 && center_z < 0.999) {
        let focus_z = clamp(u.post_params.w, 0.01, 0.99);
        let aperture = clamp(u.post_extra.x, 0.002, 0.25);
        let coc = clamp(abs(center_z - focus_z) * aperture * 40.0 * dof_str, 0.0, 6.0);
        if (coc > 0.2) {
            let rad = i32(round(coc)) * s;
            var acc = rgb;
            var wsum = 1.0;
            for (var k = 0u; k < 8u; k = k + 1u) {
                let sc = clamp(base_c + dirs[k] * rad, vec2<i32>(0, 0), max_c);
                let nz_q = textureLoad(normal_z_tex, sc, 0);
                let z_diff = abs(nz_q.w - center_z);
                let w = select(1.0, 0.15, (nz_q.w < center_z - 0.03) && (z_diff > 0.04));
                acc = acc + textureLoad(ssaa_tex, sc, 0).rgb * w;
                wsum = wsum + w;
            }
            rgb = acc / max(wsum, 1e-5);
        }
    }

    // 2. Screen-Space Ambient Occlusion (horizon depth cavities in view-space Z)
    if (ssao_str > 1e-4 && center_z < 0.995) {
        var occ = 0.0;
        let step_px = 4 * s;
        for (var k = 0u; k < 8u; k = k + 1u) {
            let sc = clamp(base_c + dirs[k] * step_px, vec2<i32>(0, 0), max_c);
            let nz_q = textureLoad(normal_z_tex, sc, 0);
            let dz = center_z - nz_q.w;
            if (nz_q.w < 0.995 && dz > 0.002 && dz < 0.055) {
                let n_align = max(dot(normalize(center_nz.xyz + vec3<f32>(1e-5)), normalize(nz_q.xyz + vec3<f32>(1e-5))), 0.0);
                occ = occ + (1.0 - n_align * 0.65) * smoothstep(0.055, 0.002, dz);
            }
        }
        let ao = clamp(1.0 - (occ / 8.0) * ssao_str * 1.4, 0.25, 1.0);
        rgb = rgb * ao;
    }

    // 2b. Single-bounce Screen-Space Global Illumination (SSGI) indirect color bleed
    if (ssgi_str > 1e-4 && center_z < 0.995) {
        var gi = vec3<f32>(0.0);
        let cn = normalize(center_nz.xyz + vec3<f32>(1e-5));
        let gi_step = 7 * s;
        for (var k = 0u; k < 8u; k = k + 1u) {
            let sc = clamp(base_c + dirs[k] * gi_step, vec2<i32>(0, 0), max_c);
            let nz_q = textureLoad(normal_z_tex, sc, 0);
            if (nz_q.w < 0.995) {
                let c_q = textureLoad(ssaa_tex, sc, 0).rgb;
                let qn = normalize(nz_q.xyz + vec3<f32>(1e-5));
                let w_depth = smoothstep(0.18, 0.0, abs(center_z - nz_q.w));
                let w_face = 1.0 - max(dot(cn, qn), 0.0) * 0.55;
                gi = gi + c_q * w_depth * w_face;
            }
        }
        rgb = clamp(rgb + (gi / 8.0) * ssgi_str * 0.45, vec3<f32>(0.0), vec3<f32>(1.5));
    }

    // 2c. Reprojection Camera Motion Blur along per-pixel velocity vector
    if (mb_str > 1e-4 && u.fx_meta.y > 0.5 && center_z < 0.995) {
        let out_dims = max(u.dims.xy / f32(s), vec2<f32>(1.0));
        let cur_uv = vec2<f32>(in.pos.xy) / out_dims;
        let ndc_z = clamp(center_z * 0.98 + 0.01, 0.01, 0.99);
        let cur_ndc = vec4<f32>(cur_uv.x * 2.0 - 1.0, 1.0 - cur_uv.y * 2.0, ndc_z, 1.0);
        let world_h = u.inv_view_proj * cur_ndc;
        let world_p = world_h.xyz / max(abs(world_h.w), 1e-4);
        let prev_clip = u.prev_view_proj * vec4<f32>(world_p, 1.0);
        if (prev_clip.w > 1e-4) {
            let prev_ndc = prev_clip.xy / prev_clip.w;
            let prev_uv = vec2<f32>(prev_ndc.x * 0.5 + 0.5, 0.5 - prev_ndc.y * 0.5);
            let vel_px = clamp((cur_uv - prev_uv) * u.dims.xy * mb_str * 0.5, vec2<f32>(-18.0), vec2<f32>(18.0));
            if (length(vel_px) > 0.75) {
                var mb_acc = rgb;
                for (var t = 1; t <= 4; t = t + 1) {
                    let frac = f32(t) / 4.0 - 0.5;
                    let sc = clamp(base_c + vec2<i32>(vel_px * frac), vec2<i32>(0, 0), max_c);
                    mb_acc = mb_acc + textureLoad(ssaa_tex, sc, 0).rgb;
                }
                rgb = mb_acc / 5.0;
            }
        }
    }

    // 3. Soft GPU Bloom halo on bright highlights
    if (bloom_str > 1e-4) {
        var glow = vec3<f32>(0.0);
        let bstep = 5 * s;
        for (var k = 0u; k < 8u; k = k + 1u) {
            let sc = clamp(base_c + dirs[k] * bstep, vec2<i32>(0, 0), max_c);
            let c = textureLoad(ssaa_tex, sc, 0).rgb;
            let luma = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
            let bright = max(luma - 0.72, 0.0) / max(luma, 1e-4);
            glow = glow + c * bright;
        }
        rgb = clamp(rgb + (glow / 8.0) * bloom_str, vec3<f32>(0.0), vec3<f32>(1.0));
    }

    // 4. Optional Blender AgX filmic curve
    if (agx_on) {
        rgb = agx_tonemap(rgb);
    }

    return vec4<f32>(rgb, base_col.a);
}
