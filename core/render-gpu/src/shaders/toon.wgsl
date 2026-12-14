// Pass 2: 2-band Ghibli cel shading + Fresnel rim light + optional curved 2D face texture + distance fog.

struct FrameUniform {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    fog_color: vec4<f32>,
    light_view_proj: mat4x4<f32>,
};

struct ObjectUniform {
    model: mat4x4<f32>,
    base_color: vec4<f32>,
    shadow_color: vec4<f32>,
    outline_color: vec4<f32>,
    // x = outline_width, y = rim_strength, z = use_texture (0/1/2/3), w = fog_strength
    params: vec4<f32>,
    // rgb = MToon rim tint, w = rim Fresnel power
    rim_color: vec4<f32>,
    // x = shade_shift, y = shade_toony, z = rim_lift, w = use_custom_mtoon (0/1)
    mtoon_params: vec4<f32>,
    // xy = UV scale, zw = UV offset (default [1, 1, 0, 0])
    uv_transform: vec4<f32>,
    // x = has_normal, y = normal_scale, z = ao_strength, w = has_orm
    material_flags: vec4<f32>,
    // rgb = emissive factor, w = has_emissive
    emissive_factor: vec4<f32>,
    // x = has_height, y = height_scale, z = alpha_cutoff, w = surface_mode
    extra_material: vec4<f32>,
    // x = roughness_factor, y = metallic_factor, z = alpha_blend_flag, w = has_scalar_pbr
    pbr_factors: vec4<f32>,
    // xyz = world-space head forward direction for 3D face SDF, w = 1.0 when active
    head_forward: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniform;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(1) @binding(0) var<uniform> obj: ObjectUniform;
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
    @location(2) uv: vec2<f32>,
    @location(3) world_tangent: vec4<f32>,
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
    out.clip_pos = frame.view_proj * wp;
    out.world_pos = wp.xyz;
    out.world_normal = wn;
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
    let nx00 = mix(n000, n100, u.x);
    let nx10 = mix(n010, n110, u.x);
    let nx01 = mix(n001, n101, u.x);
    let nx11 = mix(n011, n111, u.x);
    return mix(mix(nx00, nx10, u.y), mix(nx01, nx11, u.y), u.z);
}

fn apply_painterly_finish(col_in: vec3<f32>, world_pos: vec3<f32>, clip_xy: vec2<f32>, ndotl: f32, p_str: f32) -> vec3<f32> {
    // Subtle multi-scale gouache brush variation + warm paper grain
    let b1 = brush_noise_3d(world_pos * 14.0);
    let b2 = brush_noise_3d(world_pos * 34.0 + vec3<f32>(4.1, 7.3, 2.9));
    let brush = (b1 * 0.65 + b2 * 0.35) - 0.5;
    let grain = hash31(vec3<f32>(floor(clip_xy * 0.5), 1.0)) - 0.5;
    // Slight warm midtone lift near terminator + subtle pigment texture
    let term = exp(-pow((ndotl - 0.10) / 0.22, 2.0));
    var c = col_in * (1.0 + brush * 0.14 * p_str + grain * 0.045 * p_str);
    c = mix(c, c * vec3<f32>(1.04, 0.99, 0.93), term * 0.35 * p_str);
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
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

// Gentle anime filmic tone curve (preserves pastel skin & saturated cloth without harsh highlight clipping)
fn anime_filmic_tonemap(x: vec3<f32>) -> vec3<f32> {
    let e = x * 1.08;
    let a = 2.15;
    let b = 0.04;
    let c = 2.05;
    let d = 0.56;
    let f = 0.14;
    return clamp((e * (a * e + b)) / (e * (c * e + d) + f), vec3<f32>(0.0), vec3<f32>(1.0));
}

// 3x3 PCF directional shadow map lookup (NprV2 only; returns 0.0 in shadow, 1.0 in light)
fn sample_shadow_pcf(world_pos: vec3<f32>, n: vec3<f32>, l: vec3<f32>) -> f32 {
    let bias_pos = world_pos + n * 0.008 + l * 0.006;
    let lp = frame.light_view_proj * vec4<f32>(bias_pos, 1.0);
    let ndc = lp.xyz / max(lp.w, 1e-5);
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let depth = ndc.z;
    if (uv.x <= 0.01 || uv.x >= 0.99 || uv.y <= 0.01 || uv.y >= 0.99 || depth <= 0.0 || depth >= 1.0) {
        return 1.0;
    }
    let texel = 1.0 / 2048.0;
    var acc = 0.0;
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let off = vec2<f32>(f32(dx), f32(dy)) * texel * 1.35;
            acc = acc + textureSampleCompare(shadow_map, shadow_sampler, uv + off, depth - 0.0012);
        }
    }
    return acc / 9.0;
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let geom_n = normalize(in.world_normal);
    let is_v2 = frame.camera_pos.w > 1.5;
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    var uv_eff = in.uv;
    let h_sample = textureSample(height_tex, data_sampler, in.uv).r - 0.5;
    if (is_v2 && obj.extra_material.x > 0.5 && obj.extra_material.y > 0.0) {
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
    // glTF doubleSided: back faces of Toon / MToon solids light with the reversed shading normal.
    // (Single-sided pipelines cull back faces, so `front_facing` is always true there.)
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

    if (obj.params.z > 2.5) {
        // 2.5D Cut-Out Puppet layer: preserve hand-painted shading & ink outlines, apply layer tint/opacity
        let alpha = tex.a * obj.base_color.a;
        if (alpha < 0.04) {
            discard;
        }
        let srgb_tex = linear_to_srgb_vec3(tex.rgb);
        let lit = abs(dot(n, l));
        let soft_shade = mix(0.95, 1.02, smoothstep(0.0, 0.85, lit));
        return vec4<f32>(clamp(srgb_tex * obj.base_color.rgb * soft_shade, vec3<f32>(0.0), vec3<f32>(1.0)), alpha);
    }

    if (obj.params.z > 1.5) {
        // MToon anime textured cel-shading for .glb / .vrm characters (with alpha cutout / alpha blend)
        let alpha = tex.a * obj.base_color.a;
        if (is_alpha_blend && alpha < 0.004) {
            discard;
        }
        if (obj.extra_material.z >= 0.0 && alpha < obj.extra_material.z) {
            discard;
        }
        // face_tex is Rgba8UnormSrgb -> tex.rgb is already hardware-decoded linear RGB
        let tex_rgb = select(linear_to_srgb_vec3(tex.rgb), tex.rgb, is_v2);
        let base_rgb = select(obj.base_color.rgb, srgb_to_linear_vec3(obj.base_color.rgb), is_v2);
        let shadow_mul = select(obj.shadow_color.rgb, srgb_to_linear_vec3(obj.shadow_color.rgb), is_v2);
        let albedo = tex_rgb * base_rgb;
        let is_face_sdf = is_v2 && (((obj.mtoon_params.w > 1.5) && (obj.mtoon_params.w < 2.5)) || ((obj.extra_material.w > 0.5) && (obj.extra_material.w < 1.5)));
        let is_hair_angel = is_v2 && ((obj.mtoon_params.w > 2.5) || (obj.extra_material.w > 1.5));
        var ndotl = dot(n, l);
        if (is_face_sdf) {
            // Geometry-invariant 3D anime face SDF shadow curve (works identically on planar & LSCM UVs
            // without overwriting mtoon_params.xy shadeShift/shadeToony).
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
            let edge_n = brush_noise_3d(in.world_pos * 16.0) - 0.5;
            ndotl = ndotl + edge_n * 0.16 * p_str;
        }
        let use_mtoon = ((obj.mtoon_params.w > 0.5) && (obj.mtoon_params.w < 1.5)) || is_hair_angel || is_face_sdf;
        let shade_shift = select(0.0, clamp(obj.mtoon_params.x, -0.22, 0.35), use_mtoon);
        let shade_toony = select(0.90, obj.mtoon_params.y, use_mtoon);
        let half_w = mix(0.28, 0.050, clamp(shade_toony, 0.0, 1.0));
        let band_lo = select(0.02, clamp(0.07 - shade_shift - half_w, -1.0, 0.98), use_mtoon);
        let band_hi = select(0.12, max(band_lo + 0.005, 0.07 - shade_shift + half_w), use_mtoon);
        var band = smoothstep(band_lo, band_hi, ndotl);
        if (is_v2) {
            let shadow_vis = sample_shadow_pcf(in.world_pos, n, l);
            // Soft anime cast shadow (more delicate on face so bangs don't blot out eyes)
            let cast_floor = select(0.28, 0.62, is_face_sdf);
            band = band * mix(cast_floor, 1.0, shadow_vis);
        }
        if (has_orm) {
            band = band * mix(0.45, 1.0, orm_ao);
        }
        let shade_rgb = albedo * shadow_mul;
        var col = mix(shade_rgb, albedo, band);
        if (has_orm) {
            col = col * mix(0.32, 1.0, orm_ao);
        }

        if (is_v2) {
            // Genshin-style warm subsurface terminator band along light/shadow boundary
            let sss_term = exp(-pow((ndotl - 0.08) / 0.14, 2.0)) * (1.0 - abs(band * 2.0 - 1.0) * 0.45);
            let sss_w = select(0.32, 0.44, is_face_sdf);
            col = mix(col, min(col * vec3<f32>(1.08, 0.96, 0.91) + vec3<f32>(0.020, 0.005, 0.002), vec3<f32>(1.0)), sss_term * sss_w);

            // Surface-calibrated specular:
            // - Face SDF: strictly 0.0 specular (silky matte anime skin, zero plastic ball glare)
            // - Hair Angel-Ring: crisp horizontal halo highlight band on upper lit hair locks
            // - Cloth / general MToon / Metallic: modulated by ORM roughness & metallic
            if (is_hair_angel) {
                let h_vec = normalize(l + v);
                let ndoth = max(dot(n, h_vec), 0.0);
                let ring_y = exp(-pow((n.y - 0.36) / 0.16, 2.0));
                let angel_spec = smoothstep(0.88, 0.95, ndoth) * ring_y * smoothstep(0.10, 0.45, ndotl);
                col = clamp(col + (albedo * 0.55 + vec3<f32>(0.18, 0.19, 0.22)) * angel_spec * 0.42, vec3<f32>(0.0), vec3<f32>(1.0));
            } else if ((has_orm || has_scalar_pbr) && !is_face_sdf && (eff_metal > 0.15 || eff_rough < 0.45)) {
                let h_vec = normalize(l + v);
                let ndoth = max(dot(n, h_vec), 0.0);
                let spec_lo = mix(0.76, 0.94, 1.0 - eff_rough);
                let spec_mask = smoothstep(spec_lo, min(spec_lo + 0.05, 0.995), ndoth) * smoothstep(0.05, 0.40, ndotl);
                let spec_tint = mix(vec3<f32>(1.0, 0.97, 0.92), albedo, eff_metal * 0.80);
                let spec_gain = mix(0.12, 0.55, max(eff_metal, 1.0 - eff_rough));
                col = clamp(col + spec_tint * spec_mask * spec_gain, vec3<f32>(0.0), vec3<f32>(1.0));
            }
        }

        // Restrained crown highlight (0.0 on matte anime face, subtle on cloth/hair)
        let spec_band = smoothstep(0.78, 0.88, ndotl);
        let spec_w = select(0.42, select(0.05, 0.0, is_face_sdf), is_v2);
        col = mix(col, min(col * 1.06 + vec3<f32>(0.018, 0.015, 0.012), vec3<f32>(1.0)), spec_band * spec_w);

        // Anime Fresnel rim light along lit silhouette edge (respects MToon rimColor/lift/power)
        let ndotv = max(dot(n, v), 0.0);
        let rim_pow = select(3.0, max(obj.rim_color.w, 0.5), use_mtoon);
        let rim_lift = select(0.0, obj.mtoon_params.z, use_mtoon);
        let rim_rgb_raw = select(vec3<f32>(1.0, 0.96, 0.90), obj.rim_color.rgb, use_mtoon);
        let rim_rgb = select(rim_rgb_raw, srgb_to_linear_vec3(rim_rgb_raw), is_v2 && use_mtoon);
        let rim = pow(clamp(1.0 - ndotv + rim_lift, 0.0, 1.0), rim_pow) * smoothstep(-0.15, 0.45, ndotl) * obj.params.y;
        col = clamp(col + rim_rgb * rim * 0.40, vec3<f32>(0.0), vec3<f32>(1.0));
        if (p_str > 0.001) {
            // Subtle anime half-vector specular sheen (hair/crown highlight) + painterly finish
            let h_vec = normalize(l + v);
            let ndoth = max(dot(n, h_vec), 0.0);
            let anime_sheen = smoothstep(0.84, 0.94, ndoth) * smoothstep(0.0, 0.35, ndotl);
            col = clamp(col + vec3<f32>(1.0, 0.97, 0.92) * anime_sheen * 0.22 * p_str, vec3<f32>(0.0), vec3<f32>(1.0));
            col = apply_painterly_finish(col, in.world_pos, in.clip_pos.xy, ndotl, p_str);
        }

        if (obj.emissive_factor.w > 0.5) {
            let em_lin = select(linear_to_srgb_vec3(tex_emissive.rgb), tex_emissive.rgb, is_v2);
            col = col + em_lin * obj.emissive_factor.rgb;
        } else {
            col = col + select(linear_to_srgb_vec3(obj.emissive_factor.rgb), obj.emissive_factor.rgb, is_v2);
        }
        if (is_v2) {
            col = linear_to_srgb_vec3(anime_filmic_tonemap(col));
        }

        let dist = length(frame.camera_pos.xyz - in.world_pos);
        let fog_f = clamp((dist - 10.0) / 36.0, 0.0, 1.0) * obj.params.w;
        col = mix(col, frame.fog_color.rgb, fog_f);
        let out_alpha = select(1.0, alpha, is_alpha_blend);
        return vec4<f32>(col, out_alpha);
    }

    if (obj.params.z > 0.5) {
        // Curved 2D face patch: sample crisp tiny-skia RGBA texture; discard transparent pixels
        if (tex.a < 0.04) {
            discard;
        }
        let srgb_tex = linear_to_srgb_vec3(tex.rgb);
        // Very subtle light tint so 2D face integrates softly into the 3D head
        let face_shade = mix(0.92, 1.02, smoothstep(-0.35, 0.35, dot(n, l)));
        return vec4<f32>(clamp(srgb_tex * face_shade, vec3<f32>(0.0), vec3<f32>(1.0)), tex.a);
    }

    // 2-band Ghibli cel shading with soft transition terminator (plus optional painterly brush edge)
    if (is_alpha_blend && obj.base_color.a < 0.004) {
        discard;
    }
    // glTF MASK on untextured draws: honor alphaCutoff against the scalar base alpha.
    if (obj.extra_material.z >= 0.0 && obj.base_color.a < obj.extra_material.z) {
        discard;
    }
    var ndotl = dot(n, l);
    if (p_str > 0.001) {
        let edge_n = brush_noise_3d(in.world_pos * 16.0) - 0.5;
        ndotl = ndotl + edge_n * 0.16 * p_str;
    }
    var band = smoothstep(0.06, 0.14, ndotl);
    if (is_v2) {
        let shadow_vis = sample_shadow_pcf(in.world_pos, n, l);
        band = band * mix(0.28, 1.0, shadow_vis);
    }
    let b_col = select(obj.base_color.rgb, srgb_to_linear_vec3(obj.base_color.rgb), is_v2);
    let s_col = select(obj.shadow_color.rgb, srgb_to_linear_vec3(obj.shadow_color.rgb), is_v2);
    var col = mix(s_col, b_col, band);
    if (is_v2 && has_orm) {
        col = col * mix(0.32, 1.0, orm_ao);
    }

    if (is_v2) {
        // Genshin-style warm subsurface terminator + restrained matte specular highlight
        let sss_term = exp(-pow((ndotl - 0.10) / 0.15, 2.0));
        col = mix(col, min(col * vec3<f32>(1.07, 0.96, 0.91) + vec3<f32>(0.016, 0.005, 0.002), vec3<f32>(1.0)), sss_term * 0.34);
        let h_vec = normalize(l + v);
        let ndoth = max(dot(n, h_vec), 0.0);
        if (has_scalar_pbr && (eff_metal > 0.15 || eff_rough < 0.45)) {
            let spec_lo = mix(0.76, 0.94, 1.0 - eff_rough);
            let spec_mask = smoothstep(spec_lo, min(spec_lo + 0.05, 0.995), ndoth) * smoothstep(0.05, 0.40, ndotl);
            let spec_tint = mix(vec3<f32>(1.0, 0.97, 0.92), b_col, eff_metal * 0.80);
            let spec_gain = mix(0.12, 0.55, max(eff_metal, 1.0 - eff_rough));
            col = clamp(col + spec_tint * spec_mask * spec_gain, vec3<f32>(0.0), vec3<f32>(1.0));
        } else {
            let spec_ring = smoothstep(0.90, 0.96, ndoth) * smoothstep(0.10, 0.50, ndotl);
            col = clamp(col + vec3<f32>(1.0, 0.97, 0.92) * spec_ring * 0.09, vec3<f32>(0.0), vec3<f32>(1.0));
        }
    }

    // Subtle warm top-light highlight on upper-lit crown
    let spec_band = smoothstep(0.78, 0.88, ndotl);
    let spec_w = select(0.45, 0.12, is_v2);
    col = mix(col, min(col * 1.08 + vec3<f32>(0.025, 0.02, 0.015), vec3<f32>(1.0)), spec_band * spec_w);

    // Soft Fresnel rim light on lit silhouette edge
    let ndotv = max(dot(n, v), 0.0);
    let rim = pow(1.0 - ndotv, 3.0) * smoothstep(-0.1, 0.45, ndotl) * obj.params.y;
    col = clamp(col + vec3<f32>(0.98, 0.94, 0.86) * rim * 0.35, vec3<f32>(0.0), vec3<f32>(1.0));
    if (p_str > 0.001) {
        col = apply_painterly_finish(col, in.world_pos, in.clip_pos.xy, ndotl, p_str);
    }
    col = col + select(linear_to_srgb_vec3(obj.emissive_factor.rgb), obj.emissive_factor.rgb, is_v2);
    if (is_v2) {
        col = linear_to_srgb_vec3(anime_filmic_tonemap(col));
    }

    // Optional gentle atmospheric distance fog
    let dist = length(frame.camera_pos.xyz - in.world_pos);
    let fog_f = clamp((dist - 10.0) / 36.0, 0.0, 1.0) * obj.params.w;
    col = mix(col, frame.fog_color.rgb, fog_f);

    // OPAQUE / MASK surfaces must write full coverage; only BLEND carries scalar alpha.
    return vec4<f32>(col, select(1.0, obj.base_color.a, is_alpha_blend));
}
