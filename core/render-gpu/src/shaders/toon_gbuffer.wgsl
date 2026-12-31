
struct GbLightUniform {
    pos_kind: vec4<f32>,
    dir_range: vec4<f32>,
    color_intensity: vec4<f32>,
    spot_params: vec4<f32>,
    area_params: vec4<f32>,
    area_up: vec4<f32>,
};

struct GbFrameUniform {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    fog_color: vec4<f32>,
    light_view_proj: mat4x4<f32>,
    scene_params: vec4<f32>,
    light_meta: vec4<f32>,
    ibl_params: vec4<f32>,
    csm_meta: vec4<f32>,
    clip_plane: vec4<f32>,
    probe_meta: vec4<f32>,
    probe_sh: array<vec4<f32>, 9>,
    extra_lights: array<GbLightUniform, 8>,
    csm_view_projs: array<mat4x4<f32>, 3>,
    extra_light_shadow_vps: array<mat4x4<f32>, 5>,
    probe_vol_meta: vec4<f32>,
    probe_points: array<vec4<f32>, 4>,
    probe_coeffs: array<vec4<f32>, 36>,
};

struct GbObjectUniform {
    model: mat4x4<f32>,
    base_color: vec4<f32>,
    shadow_color: vec4<f32>,
    outline_color: vec4<f32>,
    params: vec4<f32>,
    rim_color: vec4<f32>,
    mtoon_params: vec4<f32>,
    uv_transform: vec4<f32>,
    material_flags: vec4<f32>,
    emissive_factor: vec4<f32>,
    extra_material: vec4<f32>,
    pbr_factors: vec4<f32>,
    head_forward: vec4<f32>,
    id_info: vec4<u32>,
};

@group(0) @binding(0) var<uniform> frame: GbFrameUniform;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(0) @binding(3) var shadow_array: texture_depth_2d_array;
@group(1) @binding(0) var<uniform> obj: GbObjectUniform;
@group(2) @binding(0) var face_tex: texture_2d<f32>;
@group(2) @binding(1) var face_sampler: sampler;
@group(2) @binding(2) var normal_tex: texture_2d<f32>;
@group(2) @binding(3) var orm_tex: texture_2d<f32>;
@group(2) @binding(4) var emissive_tex: texture_2d<f32>;
@group(2) @binding(5) var data_sampler: sampler;
@group(2) @binding(6) var height_tex: texture_2d<f32>;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) smooth_normal: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) tangent: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) view_pos: vec3<f32>,
    @location(3) view_normal: vec3<f32>,
    @location(4) uv: vec2<f32>,
    @location(5) world_tangent: vec4<f32>,
};

struct GBufferOut {
    @location(0) shaded: vec4<f32>,
    @location(1) normal_z: vec4<f32>,
    @location(2) albedo: vec4<f32>,
    @location(3) object_id: u32,
};

fn normal_matrix_3x3(m: mat4x4<f32>) -> mat3x3<f32> {
    let c0 = m[0].xyz;
    let c1 = m[1].xyz;
    let c2 = m[2].xyz;
    let r0 = cross(c1, c2);
    let r1 = cross(c2, c0);
    let r2 = cross(c0, c1);
    let det = dot(c0, r0);
    if (abs(det) < 1e-8) {
        return mat3x3<f32>(c0, c1, c2);
    }
    let s = select(1.0, -1.0, det < 0.0);
    return mat3x3<f32>(r0 * s, r1 * s, r2 * s);
}

fn fallback_tangent_from_normal(n: vec3<f32>) -> vec3<f32> {
    let ref_axis = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.y) < 0.9);
    let t = cross(ref_axis, n);
    let l = length(t);
    return select(vec3<f32>(0.0, 0.0, 1.0), t / max(l, 1e-6), l > 1e-6);
}

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let wp = obj.model * vec4<f32>(in.pos, 1.0);
    let lin_mat = mat3x3<f32>(
        obj.model[0].xyz,
        obj.model[1].xyz,
        obj.model[2].xyz
    );
    let n_mat = normal_matrix_3x3(obj.model);
    let wn = normalize(n_mat * in.normal);
    let vp = frame.view * wp;
    let v_mat = mat3x3<f32>(
        frame.view[0].xyz,
        frame.view[1].xyz,
        frame.view[2].xyz
    );
    out.clip_pos = frame.view_proj * wp;
    out.world_pos = wp.xyz;
    out.world_normal = wn;
    out.view_pos = vp.xyz;
    out.view_normal = normalize(v_mat * wn);
    out.uv = in.uv * obj.uv_transform.xy + obj.uv_transform.zw;
    let wt_raw = lin_mat * in.tangent.xyz;
    let wt = wt_raw - wn * dot(wn, wt_raw);
    let wt_len = length(wt);
    out.world_tangent = vec4<f32>(
        select(fallback_tangent_from_normal(wn), wt / max(wt_len, 1e-6), wt_len > 1e-6),
        in.tangent.w
    );
    return out;
}

fn srgb_to_linear_vec3(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let low = clamped / 12.92;
    let high = pow((clamped + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(low, high, clamped > vec3<f32>(0.04045));
}

fn linear_to_srgb_vec3(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let low = clamped * 12.92;
    let high = 1.055 * pow(clamped, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(low, high, clamped > vec3<f32>(0.0031308));
}

fn anime_filmic_tonemap(x: vec3<f32>) -> vec3<f32> {
    let e = x * 1.08;
    let a = 2.15;
    let b = 0.04;
    let c = 2.05;
    let d = 0.56;
    let f = 0.14;
    return clamp((e * (a * e + b)) / (e * (c * e + d) + f), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn hash31(p: vec3<f32>) -> f32 {
    let q = fract(p * 0.1031);
    let d = dot(q, q.yzx + vec3<f32>(33.33));
    return fract((q.x + q.y) * q.z + d);
}

fn brush_noise_3d(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (vec3<f32>(3.0) - 2.0 * f);
    let n000 = hash31(i + vec3<f32>(0.0, 0.0, 0.0));
    let n100 = hash31(i + vec3<f32>(1.0, 0.0, 0.0));
    let n010 = hash31(i + vec3<f32>(0.0, 1.0, 0.0));
    let n110 = hash31(i + vec3<f32>(1.0, 1.0, 0.0));
    let n001 = hash31(i + vec3<f32>(0.0, 0.0, 1.0));
    let n101 = hash31(i + vec3<f32>(1.0, 0.0, 1.0));
    let n011 = hash31(i + vec3<f32>(0.0, 1.0, 1.0));
    let n111 = hash31(i + vec3<f32>(1.0, 1.0, 1.0));
    return mix(
        mix(mix(n000, n100, u.x), mix(n010, n110, u.x), u.y),
        mix(mix(n001, n101, u.x), mix(n011, n111, u.x), u.y),
        u.z
    );
}

fn apply_painterly_finish(col_in: vec3<f32>, world_pos: vec3<f32>, clip_xy: vec2<f32>, ndotl: f32, p_str: f32) -> vec3<f32> {
    let b1 = brush_noise_3d(world_pos * 14.0);
    let b2 = brush_noise_3d(world_pos * 34.0 + vec3<f32>(4.1, 7.3, 2.9));
    let brush = (b1 * 0.65 + b2 * 0.35) - 0.5;
    let grain = hash31(vec3<f32>(floor(clip_xy * 0.5), 1.0)) - 0.5;
    let term = exp(-pow((ndotl - 0.10) / 0.22, 2.0));
    var c = col_in * (1.0 + brush * 0.14 * p_str + grain * 0.045 * p_str);
    c = mix(c, c * vec3<f32>(1.04, 0.99, 0.93), term * 0.35 * p_str);
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn sample_shadow_pcf(world_pos: vec3<f32>, view_z: f32, n: vec3<f32>, l: vec3<f32>) -> f32 {
    if (frame.csm_meta.x > 0.5) {
        let lin_z = max(-view_z, 0.0);
        var casc: i32 = 2;
        if (lin_z <= frame.csm_meta.y) {
            casc = 0;
        } else if (lin_z <= frame.csm_meta.z) {
            casc = 1;
        }
        let bias_scale = select(0.014, 0.008, casc == 0);
        let bias_pos = world_pos + n * bias_scale + l * (bias_scale * 0.75);
        let lp = frame.csm_view_projs[u32(casc)] * vec4<f32>(bias_pos, 1.0);
        let ndc = lp.xyz / max(lp.w, 1e-5);
        let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        let depth = ndc.z;
        let texel = 1.0 / 1024.0;
        let pcss = clamp(frame.light_meta.y, 0.0, 4.0);
        let radius = 1.25 + pcss * 2.5;
        var acc = 0.0;
        for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
            for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
                let off = vec2<f32>(f32(dx), f32(dy)) * texel * radius;
                acc = acc + textureSampleCompareLevel(shadow_array, shadow_sampler, uv + off, casc, depth - 0.0016);
            }
        }
        if (uv.x <= 0.01 || uv.x >= 0.99 || uv.y <= 0.01 || uv.y >= 0.99 || depth <= 0.0 || depth >= 1.0) {
            return 1.0;
        }
        return acc / 9.0;
    }

    let bias_pos = world_pos + n * 0.008 + l * 0.006;
    let lp = frame.light_view_proj * vec4<f32>(bias_pos, 1.0);
    let ndc = lp.xyz / max(lp.w, 1e-5);
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let depth = ndc.z;
    let texel = 1.0 / 2048.0;
    let pcss = clamp(frame.light_meta.y, 0.0, 4.0);
    let radius = 1.35 + pcss * 3.5;
    let angle = select(0.0, hash31(floor(world_pos * 120.0)) * 6.2831853, pcss > 0.001);
    let ca = cos(angle);
    let sa = sin(angle);
    var acc = 0.0;
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let base_off = vec2<f32>(f32(dx), f32(dy)) * texel * radius;
            let off = vec2<f32>(base_off.x * ca - base_off.y * sa, base_off.x * sa + base_off.y * ca);
            acc = acc + textureSampleCompareLevel(shadow_map, shadow_sampler, uv + off, depth - 0.0012);
        }
    }
    if (uv.x <= 0.01 || uv.x >= 0.99 || uv.y <= 0.01 || uv.y >= 0.99 || depth <= 0.0 || depth >= 1.0) {
        return 1.0;
    }
    return acc / 9.0;
}

fn sample_extra_light_shadow(world_pos: vec3<f32>, n: vec3<f32>, slot_f: f32) -> f32 {
    if (slot_f < -0.5) {
        return 1.0;
    }
    let slot = min(u32(slot_f + 0.5), 4u);
    let bias_pos = world_pos + n * 0.015;
    let lp = frame.extra_light_shadow_vps[slot] * vec4<f32>(bias_pos, 1.0);
    if (lp.w <= 1e-4) {
        return 1.0;
    }
    let ndc = lp.xyz / lp.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let depth = ndc.z;
    let layer = i32(3u + slot);
    let texel = 1.0 / 1024.0;
    var acc = 0.0;
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let off = vec2<f32>(f32(dx), f32(dy)) * texel * 1.25;
            acc = acc + textureSampleCompareLevel(shadow_array, shadow_sampler, uv + off, layer, depth - 0.0025);
        }
    }
    if (uv.x <= 0.01 || uv.x >= 0.99 || uv.y <= 0.01 || uv.y >= 0.99 || depth <= 0.0 || depth >= 1.0) {
        return 1.0;
    }
    return acc / 9.0;
}

fn eval_sh9_irradiance(world_pos: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let x = n.x;
    let y = n.y;
    let z = n.z;
    var basis = array<f32, 9>(
        0.2820948 * 1.0,
        (0.4886025 * y) * (2.0 / 3.0),
        (0.4886025 * z) * (2.0 / 3.0),
        (0.4886025 * x) * (2.0 / 3.0),
        (1.0925484 * x * y) * 0.25,
        (1.0925484 * y * z) * 0.25,
        (0.3153916 * (3.0 * z * z - 1.0)) * 0.25,
        (1.0925484 * x * z) * 0.25,
        (0.5462742 * (x * x - y * y)) * 0.25,
    );
    var blended = array<vec4<f32>, 9>();
    var vol_weight_sum = 0.0;
    var vol_intensity = 0.0;
    let probe_count = u32(clamp(frame.probe_vol_meta.x + 0.5, 0.0, 4.0));
    if (probe_count > 0u) {
        var nearest_w = -1.0;
        for (var p: u32 = 0u; p < probe_count; p = p + 1u) {
            let ctr = frame.probe_points[p].xyz;
            let radius = max(frame.probe_coeffs[p * 9u].w, 0.0);
            let dist = length(world_pos - ctr);
            var w = 1.0;
            if (radius > 1e-4) {
                w = smoothstep(radius, radius * 0.35, dist);
            }
            if (w > nearest_w) {
                nearest_w = w;
            }
            let wi = w * max(frame.probe_points[p].w, 0.0);
            vol_weight_sum = vol_weight_sum + wi;
            vol_intensity = vol_intensity + wi;
            for (var k: u32 = 0u; k < 9u; k = k + 1u) {
                blended[k] = blended[k] + frame.probe_coeffs[p * 9u + k] * wi;
            }
        }
        if (vol_weight_sum > 1e-5) {
            for (var k: u32 = 0u; k < 9u; k = k + 1u) {
                blended[k] = blended[k] / vol_weight_sum;
            }
        } else {
            var best = 0u;
            var best_d = 1e30;
            for (var p: u32 = 0u; p < probe_count; p = p + 1u) {
                let d = length(world_pos - frame.probe_points[p].xyz);
                if (d < best_d) {
                    best_d = d;
                    best = p;
                }
            }
            for (var k: u32 = 0u; k < 9u; k = k + 1u) {
                blended[k] = frame.probe_coeffs[best * 9u + k];
            }
            vol_intensity = max(frame.probe_points[best].w, 0.0);
            vol_weight_sum = 1.0;
        }
        var vacc = vec3<f32>(0.0);
        for (var k: u32 = 0u; k < 9u; k = k + 1u) {
            vacc = vacc + blended[k].rgb * basis[k];
        }
        return max(vacc, vec3<f32>(0.0)) * vol_intensity * max(frame.probe_meta.y, 0.0);
    }
    var acc = vec3<f32>(0.0);
    for (var k: u32 = 0u; k < 9u; k = k + 1u) {
        acc = acc + frame.probe_sh[k].rgb * basis[k];
    }
    return max(acc, vec3<f32>(0.0)) * max(frame.probe_meta.y, 0.0);
}

fn solid_angle_tri(a: vec3<f32>, b: vec3<f32>, c: vec3<f32>) -> f32 {
    let num = abs(dot(a, cross(b, c)));
    let den = length(a) * length(b) * length(c)
        + dot(a, b) * length(c) + dot(b, c) * length(a) + dot(c, a) * length(b);
    return 2.0 * atan2(num, den);
}

fn eval_extra_lights_and_ibl(
    world_pos: vec3<f32>,
    n: vec3<f32>,
    v: vec3<f32>,
    albedo_lin: vec3<f32>,
    eff_rough: f32,
    is_flat_band: bool,
) -> vec3<f32> {
    var accum = vec3<f32>(0.0);
    let count = min(u32(max(frame.light_meta.x, 0.0) + 0.5), 8u);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let lgt = frame.extra_lights[i];
        if (lgt.pos_kind.w < 0.5 || lgt.color_intensity.w <= 0.0) {
            continue;
        }
        let to_l = lgt.pos_kind.xyz - world_pos;
        let dist = length(to_l);
        let range = max(lgt.dir_range.w, 0.05);
        if (dist >= range) {
            continue;
        }
        let ldir = to_l / max(dist, 1e-4);
        let ratio = clamp(dist / range, 0.0, 1.0);
        let win = pow(max(1.0 - ratio * ratio, 0.0), 2.0);
        var att = (win / (1.0 + dist * dist * 0.25)) * lgt.color_intensity.w;
        if (lgt.pos_kind.w > 1.5 && lgt.pos_kind.w < 2.5) {
            let sdir = normalize(lgt.dir_range.xyz);
            let cos_theta = dot(-ldir, sdir);
            att = att * smoothstep(lgt.spot_params.y, max(lgt.spot_params.x, lgt.spot_params.y + 1e-3), cos_theta);
        }
        if (lgt.pos_kind.w > 2.5) {
            let emit_dir = normalize(lgt.dir_range.xyz + vec3<f32>(1e-6));
            let facing = clamp(dot(emit_dir, -ldir), 0.0, 1.0);
            var omega = 0.0;
            if (facing > 0.0) {
                if (lgt.pos_kind.w > 3.5) {
                    let rr = max(lgt.area_params.x, 0.01) / max(dist, 1e-3);
                    omega = 3.14159265 * rr * rr * facing / (1.0 + rr * rr);
                } else {
                    var up_hint = lgt.area_up.xyz;
                    if (length(up_hint) < 1e-4) { up_hint = vec3<f32>(0.0, 1.0, 0.0); }
                    var right = cross(emit_dir, up_hint);
                    if (length(right) < 1e-4) { right = cross(emit_dir, vec3<f32>(0.0, 0.0, 1.0)); }
                    right = normalize(right);
                    let upv = normalize(cross(right, emit_dir));
                    let hw = max(lgt.area_params.x, 0.01) * 0.5;
                    let hh = max(lgt.area_params.y, 0.01) * 0.5;
                    let ctr = lgt.pos_kind.xyz - world_pos;
                    let v0 = ctr - right * hw - upv * hh;
                    let v1 = ctr + right * hw - upv * hh;
                    let v2 = ctr + right * hw + upv * hh;
                    let v3 = ctr - right * hw + upv * hh;
                    omega = solid_angle_tri(v0, v1, v2) + solid_angle_tri(v0, v2, v3);
                }
            }
            att = att * (omega / 3.14159265) * 2.0;
        }
        let ndotl_l = dot(n, ldir);
        let diff = select(smoothstep(0.02, 0.28, ndotl_l), 1.0, is_flat_band);
        let h_l = normalize(ldir + v);
        let spec_pow = mix(6.0, 48.0, 1.0 - clamp(eff_rough, 0.04, 1.0));
        var spec = select(pow(max(dot(n, h_l), 0.0), spec_pow) * 0.25 * (1.0 - eff_rough), 0.0, is_flat_band);
        if (lgt.pos_kind.w > 2.5) {
            spec = 0.0;
        }
        let s_vis = sample_extra_light_shadow(world_pos, n, lgt.spot_params.z);
        var contrib = (albedo_lin * diff + vec3<f32>(spec)) * lgt.color_intensity.rgb * att * s_vis;
        let clamp_lim = frame.light_meta.z;
        if (clamp_lim > 0.0) {
            let mean = (abs(contrib.x) + abs(contrib.y) + abs(contrib.z)) / 3.0;
            if (mean > clamp_lim) {
                contrib = contrib * (clamp_lim / mean);
            }
        }
        accum = accum + contrib;
    }
    if (frame.ibl_params.w > 0.001) {
        let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
        let sky_col = srgb_to_linear_vec3(frame.ibl_params.rgb);
        let ground_col = sky_col * 0.28;
        accum = accum + mix(ground_col, sky_col, hemi) * albedo_lin * frame.ibl_params.w * 0.35;
    }
    if (frame.probe_meta.x > 0.5) {
        accum = accum + eval_sh9_irradiance(world_pos, n) * albedo_lin;
    }
    return accum;
}

fn shade_gbuffer_inner(in: VsOut, front_facing: bool) -> GBufferOut {
    if (frame.probe_meta.z > 0.5 && (dot(in.world_pos, frame.clip_plane.xyz) + frame.clip_plane.w) < -frame.probe_meta.w) {
        discard;
    }
    var out: GBufferOut;
    let geom_n = normalize(in.world_normal);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    var uv_eff = in.uv;
    let h_sample = textureSample(height_tex, data_sampler, in.uv).r - 0.5;
    if (obj.extra_material.x > 0.5 && obj.extra_material.y > 0.0) {
        let t_p = in.world_tangent.xyz - geom_n * dot(geom_n, in.world_tangent.xyz);
        if (length(t_p) > 1e-4) {
            let t_u = normalize(t_p);
            let b_u = cross(geom_n, t_u) * in.world_tangent.w;
            let h_scale = clamp(obj.extra_material.y, 0.0, 0.08);
            let max_off = min(h_scale, 0.04);
            let parallax = vec2<f32>(dot(v, t_u), dot(v, b_u)) * (h_sample * h_scale);
            uv_eff = in.uv + clamp(parallax, vec2<f32>(-max_off), vec2<f32>(max_off));
        }
    }
    let tex = textureSample(face_tex, face_sampler, uv_eff);
    let tex_normal_s = textureSample(normal_tex, data_sampler, uv_eff);
    let tex_orm = textureSample(orm_tex, data_sampler, uv_eff);
    let tex_emissive = textureSample(emissive_tex, face_sampler, uv_eff);

    var n = geom_n;
    if (obj.material_flags.x > 0.5) {
        let tn = tex_normal_s.xyz * 2.0 - vec3<f32>(1.0);
        let n_scale = obj.material_flags.y;
        let ts_n = normalize(vec3<f32>(tn.x * n_scale, tn.y * n_scale, max(tn.z, 1e-4)));
        let t_raw = in.world_tangent.xyz - geom_n * dot(geom_n, in.world_tangent.xyz);
        if (length(t_raw) > 1e-4) {
            let T = normalize(t_raw);
            let B = cross(geom_n, T) * in.world_tangent.w;
            n = normalize(T * ts_n.x + B * ts_n.y + geom_n * ts_n.z);
        }
    }
    let flip_backface = !front_facing && (obj.params.z < 0.5 || (obj.params.z > 1.5 && obj.params.z < 2.5));
    if (flip_backface) {
        n = -n;
    }
    let has_orm = obj.material_flags.w > 0.5;
    let orm_ao = mix(1.0, tex_orm.r, obj.material_flags.z);
    let orm_rough = clamp(tex_orm.g, 0.04, 1.0);
    let orm_metal = clamp(tex_orm.b, 0.0, 1.0);
    let is_alpha_blend = obj.pbr_factors.z > 0.5;
    let has_scalar_pbr = !has_orm && obj.pbr_factors.w > 0.5;
    let eff_rough = select(orm_rough, clamp(obj.pbr_factors.x, 0.04, 1.0), has_scalar_pbr);
    let eff_metal = select(orm_metal, clamp(obj.pbr_factors.y, 0.0, 1.0), has_scalar_pbr);

    let l = normalize(frame.light_dir.xyz);
    let p_str = frame.light_dir.w;
    let scene_rad = max(frame.scene_params.x, 0.1);
    let norm_z = clamp(-in.view_pos.z / scene_rad, 0.0, 1.0);
    let v_mat = mat3x3<f32>(frame.view[0].xyz, frame.view[1].xyz, frame.view[2].xyz);
    let vn = normalize(v_mat * n);

    let shadow_vis = sample_shadow_pcf(in.world_pos, in.view_pos.z, n, l);
    let use_tex_kind = obj.params.z;

    if (use_tex_kind > 2.5) {
        let alpha = tex.a * obj.base_color.a;
        if (alpha < 0.04) {
            discard;
        }
        let srgb_tex = linear_to_srgb_vec3(tex.rgb);
        let lit = abs(dot(n, l));
        let soft_shade = mix(0.95, 1.02, smoothstep(0.0, 0.85, lit));
        let flat_col = clamp(srgb_tex * obj.base_color.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        out.shaded = vec4<f32>(clamp(flat_col * soft_shade, vec3<f32>(0.0), vec3<f32>(1.0)), alpha);
        out.albedo = vec4<f32>(flat_col, alpha);
        out.normal_z = vec4<f32>(vn, norm_z);
        out.object_id = obj.id_info.x;
        return out;
    }

    if (use_tex_kind > 1.5) {
        let alpha = tex.a * obj.base_color.a;
        if (is_alpha_blend && alpha < 0.004) {
            discard;
        }
        if (obj.extra_material.z >= 0.0 && alpha < obj.extra_material.z) {
            discard;
        }
        let albedo_lin = tex.rgb * srgb_to_linear_vec3(obj.base_color.rgb);
        let flat_albedo_srgb = linear_to_srgb_vec3(clamp(albedo_lin, vec3<f32>(0.0), vec3<f32>(1.0)));
        let shadow_mul = srgb_to_linear_vec3(obj.shadow_color.rgb);
        let is_face_sdf = ((obj.mtoon_params.w > 1.5) && (obj.mtoon_params.w < 2.5)) || ((obj.extra_material.w > 0.5) && (obj.extra_material.w < 1.5));
        let is_hair_angel = (obj.mtoon_params.w > 2.5) || (obj.extra_material.w > 1.5);
        var ndotl = dot(n, l);
        if (is_face_sdf) {
            let hf_src = select(vec2<f32>(0.0, 1.0), obj.head_forward.xz, obj.head_forward.w > 0.5);
            let f_len = max(length(hf_src), 0.001);
            let head_fwd = vec3<f32>(hf_src.x / f_len, 0.0, hf_src.y / f_len);
            let head_right = vec3<f32>(-head_fwd.z, 0.0, head_fwd.x);
            let lx = dot(l, head_right);
            let lz = dot(l, head_fwd);
            let face_dir_x = clamp(dot(geom_n, head_right), -1.0, 1.0);
            let front_mask = smoothstep(0.25, 0.85, dot(geom_n, head_fwd));
            let nose_env = exp(-pow(face_dir_x / 0.18, 2.0)) * exp(-pow((geom_n.y + 0.06) / 0.24, 2.0)) * front_mask;
            let forehead_lift = smoothstep(0.15, 0.65, geom_n.y) * (1.0 - abs(face_dir_x) * 0.65) * 0.14;
            let face_sdf_ndotl = clamp(
                lz * 0.78 + face_dir_x * lx * 0.68 + (0.38 - abs(face_dir_x) * 0.26) - nose_env * 0.12 + forehead_lift,
                -1.0,
                1.0
            );
            ndotl = mix(ndotl, face_sdf_ndotl, 0.90);
        }
        if (p_str > 0.001) {
            ndotl = ndotl + (brush_noise_3d(in.world_pos * 16.0) - 0.5) * 0.16 * p_str;
        }
        let use_mtoon = ((obj.mtoon_params.w > 0.5) && (obj.mtoon_params.w < 1.5)) || is_hair_angel || is_face_sdf;
        let shade_shift = select(0.0, clamp(obj.mtoon_params.x, -0.22, 0.35), use_mtoon);
        let shade_toony = select(0.90, obj.mtoon_params.y, use_mtoon);
        let half_w = mix(0.28, 0.050, clamp(shade_toony, 0.0, 1.0));
        let band_lo = clamp(0.07 - shade_shift - half_w, -1.0, 0.98);
        let band_hi = max(band_lo + 0.005, 0.07 - shade_shift + half_w);
        let smooth_band = smoothstep(band_lo, band_hi, ndotl);
        let is_smooth_pbr = frame.scene_params.w < 0.25;
        let is_flat_band = (frame.scene_params.w >= 0.75) && (frame.scene_params.w < 1.5);
        var band_curve = smooth_band;
        if (is_smooth_pbr) {
            let key_lambert = max(ndotl, 0.0);
            let wrap_d = clamp((ndotl + 0.14) / 1.14, 0.0, 1.0);
            band_curve = mix(key_lambert, wrap_d * wrap_d, 0.25);
        } else if (is_flat_band) {
            band_curve = 1.0;
        } else if (frame.scene_params.w >= 1.5) {
            let steps = clamp(frame.scene_params.w, 2.0, 8.0);
            let stepped = floor(clamp((ndotl + 1.0) * 0.5, 0.0, 0.9999) * steps) / (steps - 1.0);
            band_curve = mix(stepped, smooth_band, 0.35);
        }
        let cast_floor = select(0.28, 0.62, is_face_sdf);
        var band = select(band_curve * mix(cast_floor, 1.0, shadow_vis), 1.0, is_flat_band);
        if (has_orm && !is_flat_band) {
            band = band * mix(0.45, 1.0, orm_ao);
        }
        var col = mix(albedo_lin * shadow_mul, albedo_lin, band);
        if (has_orm && !is_flat_band) {
            col = col * mix(0.32, 1.0, orm_ao);
        }
        if (!is_flat_band) {
            let sss_term = exp(-pow((ndotl - 0.08) / 0.14, 2.0)) * (1.0 - abs(band * 2.0 - 1.0) * 0.45);
            let sss_w = select(0.32, 0.44, is_face_sdf);
            col = mix(col, min(col * vec3<f32>(1.08, 0.96, 0.91) + vec3<f32>(0.020, 0.005, 0.002), vec3<f32>(1.0)), sss_term * sss_w);
        }
        if (is_hair_angel) {
            let h_vec = normalize(l + v);
            let ndoth = max(dot(n, h_vec), 0.0);
            let ring_y = exp(-pow((n.y - 0.36) / 0.16, 2.0));
            let angel_spec = smoothstep(0.88, 0.95, ndoth) * ring_y * smoothstep(0.10, 0.45, ndotl);
            col = clamp(col + (albedo_lin * 0.55 + vec3<f32>(0.18, 0.19, 0.22)) * angel_spec * 0.42, vec3<f32>(0.0), vec3<f32>(1.0));
        } else if ((has_orm || has_scalar_pbr) && !is_face_sdf && (eff_metal > 0.15 || eff_rough < 0.45)) {
            let h_vec = normalize(l + v);
            let ndoth = max(dot(n, h_vec), 0.0);
            let spec_lo = mix(0.76, 0.94, 1.0 - eff_rough);
            let spec_mask = smoothstep(spec_lo, min(spec_lo + 0.05, 0.995), ndoth) * smoothstep(0.05, 0.40, ndotl);
            let spec_tint = mix(vec3<f32>(1.0, 0.97, 0.92), albedo_lin, eff_metal * 0.80);
            let spec_gain = mix(0.12, 0.55, max(eff_metal, 1.0 - eff_rough));
            col = clamp(col + spec_tint * spec_mask * spec_gain, vec3<f32>(0.0), vec3<f32>(1.0));
        }
        let spec_band = smoothstep(0.76, 0.86, ndotl);
        let spec_w = select(0.06, 0.0, is_face_sdf);
        col = mix(col, min(col * 1.08 + vec3<f32>(0.02, 0.018, 0.015), vec3<f32>(1.0)), spec_band * spec_w);
        let ndotv = max(dot(n, v), 0.0);
        let rim_pow = select(3.0, max(obj.rim_color.w, 0.5), use_mtoon);
        let rim_lift = select(0.0, obj.mtoon_params.z, use_mtoon);
        let rim_rgb_raw = select(vec3<f32>(1.0, 0.96, 0.90), obj.rim_color.rgb, use_mtoon);
        let rim_rgb = select(rim_rgb_raw, srgb_to_linear_vec3(rim_rgb_raw), use_mtoon);
        let rim = pow(clamp(1.0 - ndotv + rim_lift, 0.0, 1.0), rim_pow) * smoothstep(-0.15, 0.45, ndotl) * obj.params.y;
        col = clamp(col + rim_rgb * rim * 0.40, vec3<f32>(0.0), vec3<f32>(1.0));
        if (p_str > 0.001) {
            let h_vec = normalize(l + v);
            let ndoth = max(dot(n, h_vec), 0.0);
            let anime_sheen = smoothstep(0.84, 0.94, ndoth) * smoothstep(0.0, 0.35, ndotl);
            col = clamp(col + vec3<f32>(1.0, 0.97, 0.92) * anime_sheen * 0.22 * p_str, vec3<f32>(0.0), vec3<f32>(1.0));
            col = apply_painterly_finish(col, in.world_pos, in.clip_pos.xy, ndotl, p_str);
        }
        if (frame.light_meta.x > 0.5 || frame.ibl_params.w > 0.001 || frame.probe_meta.x > 0.5) {
            col = clamp(col + eval_extra_lights_and_ibl(in.world_pos, n, v, albedo_lin, eff_rough, is_flat_band), vec3<f32>(0.0), vec3<f32>(2.0));
        }
        if (obj.emissive_factor.w > 0.5) {
            col = col + tex_emissive.rgb * obj.emissive_factor.rgb;
        } else {
            col = col + obj.emissive_factor.rgb;
        }
        if (is_smooth_pbr) {
            let lin_base = tex.rgb * clamp(obj.base_color.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
            if (obj.pbr_factors.w > 2.5) {
                let key_dir = normalize(vec3<f32>(-0.34, 0.54, 0.77));
                let fill_dir = normalize(vec3<f32>(0.68, 0.22, 0.69));
                let rim_dir = normalize(vec3<f32>(0.18, 0.52, -0.83));
                let raw_key = dot(n, key_dir);
                let wrap_key = clamp(raw_key * 0.52 + 0.52, 0.0, 1.0);
                let soft_key = smoothstep(0.04, 0.92, wrap_key) * mix(0.72, 1.0, shadow_vis);
                let fill_d = clamp(dot(n, fill_dir) * 0.45 + 0.55, 0.0, 1.0);
                let rim_d = max(dot(n, rim_dir), 0.0);
                let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
                let shadow_tint = mix(vec3<f32>(0.88, 0.71, 0.64), vec3<f32>(0.96, 0.89, 0.83), hemi);
                let lit_tint = vec3<f32>(1.04, 1.01, 0.97);
                let shade_col = mix(shadow_tint * 0.58, lit_tint * 1.04, soft_key);
                let bounce = vec3<f32>(0.13, 0.105, 0.09) * fill_d + vec3<f32>(0.06, 0.052, 0.046) * hemi;
                var sty_col = lin_base * (shade_col + bounce);
                let sss_band = exp(-pow((raw_key - 0.02) / 0.30, 2.0));
                sty_col = sty_col + lin_base * vec3<f32>(0.09, 0.040, 0.020) * sss_band;
                if (has_orm) {
                    sty_col = sty_col * mix(0.62, 1.0, orm_ao);
                }
                let h_key = normalize(key_dir + v);
                let ndoth_k = max(dot(n, h_key), 0.0);
                let spec_exp = mix(10.0, 48.0, 1.0 - eff_rough);
                let spec_k = pow(ndoth_k, spec_exp) * soft_key * mix(0.012, 0.14, 1.0 - eff_rough);
                sty_col = sty_col + vec3<f32>(1.0, 0.97, 0.90) * spec_k;
                let ndotv_s = max(dot(n, v), 0.0);
                let fres_rim = pow(1.0 - ndotv_s, 3.0) * (0.28 + 0.72 * rim_d) * 0.12;
                sty_col = sty_col + vec3<f32>(1.0, 0.95, 0.86) * fres_rim;
                let mapped = sty_col / (sty_col + vec3<f32>(1.15));
                col = linear_to_srgb_vec3(clamp(mix(sty_col, mapped * 1.92, 0.30), vec3<f32>(0.0), vec3<f32>(1.0)));
            } else {
                let key_dir = normalize(vec3<f32>(-0.58, 0.48, 0.66));
                let fill_dir = normalize(vec3<f32>(0.76, 0.18, 0.62));
                let rim_dir = normalize(vec3<f32>(0.28, 0.56, -0.78));
                let card_mask = obj.extra_material.z >= 0.0;
                let card_shadow = select(shadow_vis, max(shadow_vis, 0.88), card_mask);
                let raw_key = dot(n, key_dir);
                let key_wrap = select(max(raw_key, 0.0), clamp(raw_key * 0.5 + 0.5, 0.40, 1.0), card_mask);
                let key_d = key_wrap * mix(0.45, 1.0, card_shadow);
                let fill_d = max(dot(n, fill_dir), 0.0);
                let rim_d = max(dot(n, rim_dir), 0.0);
                let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
                let ambient_c = mix(vec3<f32>(0.13, 0.12, 0.12), vec3<f32>(0.24, 0.24, 0.25), hemi);
                let irradiance = ambient_c
                    + vec3<f32>(0.96, 0.91, 0.84) * key_d * 0.95
                    + vec3<f32>(0.76, 0.82, 0.92) * fill_d * 0.22
                    + vec3<f32>(0.96, 0.94, 0.90) * rim_d * 0.26;
                var pbr_col = lin_base * irradiance;
                if (has_orm) {
                    pbr_col = pbr_col * mix(0.45, 1.0, orm_ao);
                }
                let h_key = normalize(key_dir + v);
                let ndoth_k = max(dot(n, h_key), 0.0);
                let spec_exp = mix(10.0, 64.0, 1.0 - eff_rough);
                let spec_k = pow(ndoth_k, spec_exp) * key_d * mix(0.06, 0.18, 1.0 - eff_rough);
                pbr_col = pbr_col + vec3<f32>(1.0, 0.97, 0.92) * spec_k;
                let ndotv_p = max(dot(n, v), 0.0);
                let fres_rim = pow(1.0 - ndotv_p, 3.2) * (0.25 + 0.75 * rim_d) * 0.14;
                pbr_col = pbr_col + vec3<f32>(0.95, 0.93, 0.90) * fres_rim;
                let mapped = pbr_col / (pbr_col + vec3<f32>(1.0));
                col = linear_to_srgb_vec3(clamp(mix(pbr_col, mapped * 1.65, 0.35), vec3<f32>(0.0), vec3<f32>(1.0)));
            }
        } else {
            col = linear_to_srgb_vec3(anime_filmic_tonemap(col));
        }
        let dist = length(frame.camera_pos.xyz - in.world_pos);
        let fog_f = clamp((dist - 10.0) / 36.0, 0.0, 1.0) * obj.params.w;
        col = mix(col, frame.fog_color.rgb, fog_f);

        out.shaded = vec4<f32>(col, select(1.0, alpha, is_alpha_blend));
        out.albedo = vec4<f32>(flat_albedo_srgb, select(1.0, alpha, is_alpha_blend));
        out.normal_z = vec4<f32>(vn, norm_z);
        out.object_id = obj.id_info.x;
        return out;
    }

    if (use_tex_kind > 0.5) {
        let alpha = tex.a * obj.base_color.a;
        if (alpha < 0.04) {
            discard;
        }
        let srgb_tex = linear_to_srgb_vec3(tex.rgb);
        let face_shade = mix(0.92, 1.02, smoothstep(-0.35, 0.35, dot(n, l)));
        out.shaded = vec4<f32>(clamp(srgb_tex * face_shade, vec3<f32>(0.0), vec3<f32>(1.0)), alpha);
        out.albedo = vec4<f32>(clamp(srgb_tex, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
        out.normal_z = vec4<f32>(vn, norm_z);
        out.object_id = obj.id_info.x;
        return out;
    }

    if (is_alpha_blend && obj.base_color.a < 0.004) {
        discard;
    }
    if (obj.extra_material.z >= 0.0 && obj.base_color.a < obj.extra_material.z) {
        discard;
    }
    var ndotl = dot(n, l);
    if (p_str > 0.001) {
        ndotl = ndotl + (brush_noise_3d(in.world_pos * 16.0) - 0.5) * 0.16 * p_str;
    }
    let is_smooth_pbr = frame.scene_params.w < 0.25;
    let is_flat_band = (frame.scene_params.w >= 0.75) && (frame.scene_params.w < 1.5);
    var band_curve = smoothstep(0.06, 0.14, ndotl);
    if (is_smooth_pbr) {
        let key_lambert = max(ndotl, 0.0);
        let wrap_d = clamp((ndotl + 0.14) / 1.14, 0.0, 1.0);
        band_curve = mix(key_lambert, wrap_d * wrap_d, 0.25);
    } else if (is_flat_band) {
        band_curve = 1.0;
    } else if (frame.scene_params.w >= 2.5) {
        let steps = clamp(frame.scene_params.w, 2.0, 8.0);
        band_curve = floor(clamp((ndotl + 1.0) * 0.5, 0.0, 0.9999) * steps) / (steps - 1.0);
    }
    let band = select(band_curve * mix(0.28, 1.0, shadow_vis), 1.0, is_flat_band);
    let b_col = srgb_to_linear_vec3(obj.base_color.rgb);
    let s_col = srgb_to_linear_vec3(obj.shadow_color.rgb);
    var col = mix(s_col, b_col, band);
    if (has_orm && !is_flat_band) {
        col = col * mix(0.32, 1.0, orm_ao);
    }
    if (!is_flat_band) {
        if (has_scalar_pbr && (eff_metal > 0.15 || eff_rough < 0.45)) {
            let h_vec = normalize(l + v);
            let ndoth = max(dot(n, h_vec), 0.0);
            let spec_lo = mix(0.76, 0.94, 1.0 - eff_rough);
            let spec_mask = smoothstep(spec_lo, min(spec_lo + 0.05, 0.995), ndoth) * smoothstep(0.05, 0.40, ndotl);
            let spec_tint = mix(vec3<f32>(1.0, 0.97, 0.92), b_col, eff_metal * 0.80);
            let spec_gain = mix(0.12, 0.55, max(eff_metal, 1.0 - eff_rough));
            col = clamp(col + spec_tint * spec_mask * spec_gain, vec3<f32>(0.0), vec3<f32>(1.0));
        } else {
            let matte_atten = 1.0 - smoothstep(0.55, 0.90, eff_rough);
            let spec_band = smoothstep(0.76, 0.84, ndotl) * matte_atten;
            col = mix(col, min(col * 1.12 + vec3<f32>(0.04, 0.035, 0.025), vec3<f32>(1.0)), spec_band * 0.45);
        }
    }
    let ndotv = max(dot(n, v), 0.0);
    let rim = pow(1.0 - ndotv, 3.0) * smoothstep(-0.1, 0.45, ndotl) * obj.params.y;
    col = clamp(col + vec3<f32>(0.98, 0.94, 0.86) * rim * 0.35, vec3<f32>(0.0), vec3<f32>(1.0));
    if (frame.light_meta.x > 0.5 || frame.ibl_params.w > 0.001 || frame.probe_meta.x > 0.5) {
        col = clamp(col + eval_extra_lights_and_ibl(in.world_pos, n, v, b_col, eff_rough, is_flat_band), vec3<f32>(0.0), vec3<f32>(2.0));
    }
    col = col + obj.emissive_factor.rgb;
    if (is_smooth_pbr) {
        let lin_base = clamp(obj.base_color.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        if (obj.pbr_factors.w > 2.5) {
            let key_dir = normalize(vec3<f32>(-0.34, 0.54, 0.77));
            let fill_dir = normalize(vec3<f32>(0.68, 0.22, 0.69));
            let rim_dir = normalize(vec3<f32>(0.18, 0.52, -0.83));
            let raw_key = dot(n, key_dir);
            let wrap_key = clamp(raw_key * 0.52 + 0.52, 0.0, 1.0);
            let soft_key = smoothstep(0.04, 0.92, wrap_key) * mix(0.72, 1.0, shadow_vis);
            let fill_d = clamp(dot(n, fill_dir) * 0.45 + 0.55, 0.0, 1.0);
            let rim_d = max(dot(n, rim_dir), 0.0);
            let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
            let shadow_tint = mix(vec3<f32>(0.88, 0.71, 0.64), vec3<f32>(0.96, 0.89, 0.83), hemi);
            let lit_tint = vec3<f32>(1.04, 1.01, 0.97);
            let shade_col = mix(shadow_tint * 0.58, lit_tint * 1.04, soft_key);
            let bounce = vec3<f32>(0.13, 0.105, 0.09) * fill_d + vec3<f32>(0.06, 0.052, 0.046) * hemi;
            var sty_col = lin_base * (shade_col + bounce);
            let sss_band = exp(-pow((raw_key - 0.02) / 0.30, 2.0));
            sty_col = sty_col + lin_base * vec3<f32>(0.09, 0.040, 0.020) * sss_band;
            if (has_orm) {
                sty_col = sty_col * mix(0.62, 1.0, orm_ao);
            }
            let h_key = normalize(key_dir + v);
            let ndoth_k = max(dot(n, h_key), 0.0);
            let spec_exp = mix(10.0, 48.0, 1.0 - eff_rough);
            let spec_k = pow(ndoth_k, spec_exp) * soft_key * mix(0.012, 0.14, 1.0 - eff_rough);
            sty_col = sty_col + vec3<f32>(1.0, 0.97, 0.90) * spec_k;
            let ndotv_s = max(dot(n, v), 0.0);
            let fres_rim = pow(1.0 - ndotv_s, 3.0) * (0.28 + 0.72 * rim_d) * 0.12;
            sty_col = sty_col + vec3<f32>(1.0, 0.95, 0.86) * fres_rim;
            let mapped = sty_col / (sty_col + vec3<f32>(1.15));
            col = linear_to_srgb_vec3(clamp(mix(sty_col, mapped * 1.92, 0.30), vec3<f32>(0.0), vec3<f32>(1.0)));
        } else if (obj.pbr_factors.w > 1.5) {
            let v_n = normalize(vn);
            let k_dir = normalize(vec3<f32>(0.06, 0.62, 0.78));
            let f_dir = normalize(vec3<f32>(-0.78, -0.18, 0.60));
            let k_raw = dot(v_n, k_dir);
            let k_wrap = pow(clamp((k_raw + 0.04) / 1.04, 0.0, 1.0), 1.98);
            let k_diff = k_wrap * mix(0.38, 1.0, shadow_vis);
            let f_diff = pow(max(dot(v_n, f_dir), 0.0), 1.5) * 0.065;
            let hemi_v = clamp(v_n.y * 0.5 + 0.5, 0.0, 1.0);
            let amb_v = mix(vec3<f32>(0.018, 0.019, 0.022), vec3<f32>(0.058, 0.060, 0.065), hemi_v);
            var clay_col = lin_base * (amb_v + vec3<f32>(0.99, 1.00, 1.02) * k_diff * 1.38 + vec3<f32>(0.82, 0.86, 0.92) * f_diff);
            let kh = normalize(k_dir + vec3<f32>(0.0, 0.0, 1.0));
            let ndoth_m = max(dot(v_n, kh), 0.0);
            let spec_broad = pow(ndoth_m, 18.0) * 0.16 * k_diff;
            let spec_tight = pow(ndoth_m, 68.0) * 0.27 * k_diff;
            clay_col = clay_col + vec3<f32>(0.96, 0.98, 1.0) * (spec_broad + spec_tight);
            let nz = clamp(v_n.z, 0.0, 1.0);
            let rim_m = pow(1.0 - nz, 3.2) * smoothstep(-0.25, 0.65, v_n.y + 0.25) * 0.16;
            clay_col = clay_col + vec3<f32>(0.78, 0.82, 0.88) * rim_m;
            let dvn_x = dpdx(v_n);
            let dvn_y = dpdy(v_n);
            let curv = dvn_x.x - dvn_y.y;
            let graze_aa = smoothstep(0.14, 0.48, nz);
            let valley = smoothstep(0.0, 0.32, -curv) * 0.74 * graze_aa;
            let ridge = smoothstep(0.0, 0.30, curv) * 0.18 * graze_aa;
            clay_col = clay_col * (1.0 - valley) + vec3<f32>(ridge * 0.12);
            let mapped = clay_col / (clay_col + vec3<f32>(0.82));
            col = linear_to_srgb_vec3(clamp(mix(clay_col, mapped * 1.46, 0.48), vec3<f32>(0.0), vec3<f32>(1.0)));
        } else {
            let key_dir = normalize(vec3<f32>(-0.58, 0.48, 0.66));
            let fill_dir = normalize(vec3<f32>(0.76, 0.18, 0.62));
            let rim_dir = normalize(vec3<f32>(0.28, 0.56, -0.78));
            let key_d = max(dot(n, key_dir), 0.0) * mix(0.45, 1.0, shadow_vis);
            let fill_d = max(dot(n, fill_dir), 0.0);
            let rim_d = max(dot(n, rim_dir), 0.0);
            let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
            let ambient_c = mix(vec3<f32>(0.13, 0.12, 0.12), vec3<f32>(0.24, 0.24, 0.25), hemi);
            let irradiance = ambient_c
                + vec3<f32>(0.96, 0.91, 0.84) * key_d * 0.95
                + vec3<f32>(0.76, 0.82, 0.92) * fill_d * 0.22
                + vec3<f32>(0.96, 0.94, 0.90) * rim_d * 0.26;
            var pbr_col = lin_base * irradiance;
            if (has_orm) {
                pbr_col = pbr_col * mix(0.45, 1.0, orm_ao);
            }
            let h_key = normalize(key_dir + v);
            let ndoth_k = max(dot(n, h_key), 0.0);
            let spec_exp = mix(10.0, 64.0, 1.0 - eff_rough);
            let spec_k = pow(ndoth_k, spec_exp) * key_d * mix(0.06, 0.18, 1.0 - eff_rough);
            pbr_col = pbr_col + vec3<f32>(1.0, 0.97, 0.92) * spec_k;
            let ndotv_p = max(dot(n, v), 0.0);
            let fres_rim = pow(1.0 - ndotv_p, 3.2) * (0.25 + 0.75 * rim_d) * 0.14;
            pbr_col = pbr_col + vec3<f32>(0.95, 0.93, 0.90) * fres_rim;
            let dnd_len = length(dpdx(n)) + length(dpdy(n));
            let cavity = 1.0 - clamp(dnd_len * 0.65, 0.0, 0.42);
            let cavity_tint = mix(vec3<f32>(0.76, 0.64, 0.54), vec3<f32>(1.0), cavity);
            pbr_col = pbr_col * cavity_tint;
            let mapped = pbr_col / (pbr_col + vec3<f32>(1.0));
            col = linear_to_srgb_vec3(clamp(mix(pbr_col, mapped * 1.65, 0.35), vec3<f32>(0.0), vec3<f32>(1.0)));
        }
    } else {
        col = linear_to_srgb_vec3(anime_filmic_tonemap(col));
    }

    let dist = length(frame.camera_pos.xyz - in.world_pos);
    let fog_f = clamp((dist - 10.0) / 36.0, 0.0, 1.0) * obj.params.w;
    col = mix(col, frame.fog_color.rgb, fog_f);

    let solid_alpha = select(1.0, obj.base_color.a, is_alpha_blend);
    out.shaded = vec4<f32>(col, solid_alpha);
    out.albedo = vec4<f32>(clamp(obj.base_color.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), solid_alpha);
    out.normal_z = vec4<f32>(vn, norm_z);
    out.object_id = obj.id_info.x;
    return out;
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) front_facing: bool) -> GBufferOut {
    return shade_gbuffer_inner(in, front_facing);
}

@fragment
fn fs_planar_refl(in: VsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    return shade_gbuffer_inner(in, front_facing).shaded;
}
