// Pilar 2 Pass 3: Perceptual OKLab Medoid SSAA Downsample Resolve (`S x S -> 1`, `S = 2`),
// plus GPU Post-FX & Blender-parity EEVEE passes:
// - M33: Multi-Horizon GTAO + Raymarched SSR + Horizon-Aware SSGI
// - M34: Planar Reflection Mirror Compositing
// - M35: Shadowed Height-Exponential Volumetric Scattering & Extinction

struct ResolveUniform {
    // x = ssaa_w, y = ssaa_h, z = ssaa_scale (2), w = unused
    dims: vec4<f32>,
    // x = ssao_strength, y = bloom_strength, z = dof_strength, w = dof_focus_z
    post_params: vec4<f32>,
    // x = dof_aperture, y = agx_flag (>0.5), z = ssgi_strength, w = motion_blur_strength
    post_extra: vec4<f32>,
    // x = scene_rad, y = has_prev_vp (>0.5), z = ssr_strength, w = planar_refl_strength
    fx_meta: vec4<f32>,
    // xyz = planar normal, w = -dot(planar_origin, planar_normal)
    planar_plane: vec4<f32>,
    // x = plane_tol_m, y = vol_density, z = vol_scattering, w = vol_anisotropy
    planar_opts: vec4<f32>,
    // x = vol_height_falloff, y = vol_height_base, z = vol_max_dist, w = unused
    vol_ext: vec4<f32>,
    // rgb = vol_albedo, w = unused
    vol_albedo: vec4<f32>,
    // rgb = vol_emission, w = unused
    vol_emission: vec4<f32>,
    // xyz = sun light_dir (normalized toward light), w = unused
    vol_sun_dir: vec4<f32>,
    // xyz = camera world eye position
    camera_pos: vec4<f32>,
    // xyz = camera forward unit vector
    cam_forward: vec4<f32>,
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    inv_view: mat4x4<f32>,
    // K-REN18 physical DoF: x = physical flag, y = focal_px, z = blades, w = rotation
    dof_extra: vec4<f32>,
    // K-REN15 froxel march: x = start_distance_m, y = steps, z = exponential flag, w = unused
    froxel_extra: vec4<f32>,
    // K-REN16 separable SSS: x = strength, y = radius_px, z/w = unused
    sss_extra: vec4<f32>,
    // K-REN13: x = fast-GI rings, yzw = unused
    ssgi_extra: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: ResolveUniform;
@group(0) @binding(1) var ssaa_tex: texture_2d<f32>;
@group(0) @binding(2) var normal_z_tex: texture_2d<f32>;
@group(0) @binding(3) var planar_refl_tex: texture_2d<f32>;
@group(0) @binding(4) var shadow_map: texture_depth_2d;
@group(0) @binding(5) var shadow_sampler: sampler_comparison;
@group(0) @binding(6) var history_tex: texture_2d<f32>;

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

fn schlick_fresnel(cos_theta: f32, f0: f32) -> f32 {
    return clamp(f0 + (1.0 - f0) * pow(1.0 - clamp(cos_theta, 0.0, 1.0), 5.0), 0.0, 1.0);
}

fn eval_hg_phase(cos_theta: f32, g_in: f32) -> f32 {
    let g = clamp(g_in, -0.9, 0.9);
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 1e-4);
    return (1.0 - g2) / (12.5663706 * denom * sqrt(denom));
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
    let ssr_str = max(u.fx_meta.z, 0.0);
    let planar_str = max(u.fx_meta.w, 0.0);
    let vol_dens = max(u.planar_opts.y, 0.0);
    if (ssao_str <= 1e-4 && bloom_str <= 1e-4 && dof_str <= 1e-4 && !agx_on && ssgi_str <= 1e-4 && mb_str <= 1e-4 && ssr_str <= 1e-4 && planar_str <= 1e-4 && vol_dens <= 1e-4 && u.vol_ext.w <= 1e-4 && u.sss_extra.x <= 1e-4) {
        return base_col;
    }

    var rgb = base_col.rgb;
    let center_nz = textureLoad(normal_z_tex, clamp(base_c, vec2<i32>(0, 0), max_c), 0);
    let center_z = center_nz.w;
    let out_dims = max(u.dims.xy / f32(s), vec2<f32>(1.0));
    let cur_uv = vec2<f32>(in.pos.xy) / out_dims;
    let scene_rad = max(u.fx_meta.x, 0.1);

    // Reconstruct exact world ray & world surface point from linear view depth (`norm_z * scene_rad`)
    let far_h = u.inv_view_proj * vec4<f32>(cur_uv.x * 2.0 - 1.0, 1.0 - cur_uv.y * 2.0, 0.999, 1.0);
    let far_p = far_h.xyz / max(abs(far_h.w), 1e-4);
    let ray_dir = normalize(far_p - u.camera_pos.xyz);
    let cam_fwd = normalize(u.cam_forward.xyz + vec3<f32>(0.0, 0.0, -1e-6));
    let cos_fwd = max(dot(ray_dir, cam_fwd), 0.1);
    let world_dist = select(u.vol_ext.z, (center_z * scene_rad) / cos_fwd, center_z < 0.995);
    let world_p = u.camera_pos.xyz + ray_dir * world_dist;
    let view_n = normalize(center_nz.xyz + vec3<f32>(1e-5));
    let world_n = normalize((u.inv_view * vec4<f32>(view_n, 0.0)).xyz + vec3<f32>(1e-5));

    var dirs = array<vec2<i32>, 8>(
        vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
        vec2<i32>(1, 1), vec2<i32>(-1, 1), vec2<i32>(1, -1), vec2<i32>(-1, -1)
    );

    // 1. Depth of Field: legacy normalized-Z CoC, or K-REN18 physical CoC
    //    (thin-lens vergence: coc_px = aperture_r * |1/focus - 1/dist| * focal_px)
    //    with two-ring gather, polygonal blade shaping and anamorphic ratio.
    if (dof_str > 1e-4 && center_z < 0.999) {
        let physical = u.dof_extra.x > 0.5;
        var coc: f32;
        if (physical) {
            let focus_m = max(u.post_params.w, 1e-3);
            let aperture_r = u.post_extra.x;
            let focal_px = max(u.dof_extra.y, 1.0);
            let vergence = abs(1.0 / focus_m - 1.0 / max(world_dist, 1e-3));
            coc = clamp(aperture_r * vergence * focal_px * dof_str, 0.0, 12.0);
        } else {
            let focus_z = clamp(u.post_params.w, 0.01, 0.99);
            let aperture = clamp(u.post_extra.x, 0.002, 0.25);
            coc = clamp(abs(center_z - focus_z) * aperture * 40.0 * dof_str, 0.0, 6.0);
        }
        if (coc > 0.2) {
            var acc = rgb;
            var wsum = 1.0;
            let rings = select(1, 2, physical);
            for (var ring = 0; ring < rings; ring = ring + 1) {
                let ring_scale = select(1.0, select(0.5, 1.0, ring == 0), ring > 0);
                let rad = i32(round(coc * ring_scale)) * s;
                if (rad <= 0) {
                    continue;
                }
                for (var k = 0u; k < 8u; k = k + 1u) {
                    var tap_scale = 1.0;
                    if (physical && u.dof_extra.z >= 3.0) {
                        let sector = 6.2831853 / u.dof_extra.z;
                        let ang = atan2(f32(dirs[k].y), f32(dirs[k].x)) - u.dof_extra.w;
                        let m = ang - sector * floor(ang / sector);
                        let local = abs(m - sector * 0.5);
                        tap_scale = clamp(cos(sector * 0.5) / max(cos(local), 1e-3), 0.5, 1.3);
                    }
                    let off = vec2<i32>(
                        i32(round(f32(dirs[k].x) * f32(rad) * tap_scale * select(1.0, u.dims.w, physical))),
                        i32(round(f32(dirs[k].y) * f32(rad) * tap_scale)),
                    );
                    let sc = clamp(base_c + off, vec2<i32>(0, 0), max_c);
                    let nz_q = textureLoad(normal_z_tex, sc, 0);
                    let z_diff = abs(nz_q.w - center_z);
                    let w = select(1.0, 0.15, (nz_q.w < center_z - 0.03) && (z_diff > 0.04));
                    acc = acc + textureLoad(ssaa_tex, sc, 0).rgb * w;
                    wsum = wsum + w;
                }
            }
            rgb = acc / max(wsum, 1e-5);
        }
    }

    // 2. Multi-Horizon GTAO Ambient Occlusion (M33)
    if (ssao_str > 1e-4 && center_z < 0.995) {
        var occ = 0.0;
        for (var k = 0u; k < 8u; k = k + 1u) {
            var horizon_h = 0.0;
            for (var ring = 1; ring <= 2; ring = ring + 1) {
                let sc = clamp(base_c + dirs[k] * (ring * 4 * s), vec2<i32>(0, 0), max_c);
                let nz_q = textureLoad(normal_z_tex, sc, 0);
                let dz = center_z - nz_q.w;
                if (nz_q.w < 0.995 && dz > 0.0015 && dz < 0.075) {
                    let qn = normalize(nz_q.xyz + vec3<f32>(1e-5));
                    let n_align = max(dot(view_n, qn), 0.0);
                    let h_sample = (1.0 - n_align * 0.6) * smoothstep(0.075, 0.0015, dz);
                    horizon_h = max(horizon_h, h_sample);
                }
            }
            occ = occ + horizon_h;
        }
        let ao = clamp(1.0 - (occ / 8.0) * ssao_str * 1.45, 0.22, 1.0);
        rgb = rgb * ao;
    }

    // 2b. Horizon-Aware SSGI Indirect Bounce (M33) + K-REN13 Fast-GI rings
    if (ssgi_str > 1e-4 && center_z < 0.995) {
        let gi_rings = clamp(i32(u.ssgi_extra.x + 0.5), 1, 4);
        var gi = vec3<f32>(0.0);
        var w_gi = 0.0;
        for (var k = 0u; k < 8u; k = k + 1u) {
            for (var ring = 1; ring <= gi_rings; ring = ring + 1) {
                let sc = clamp(base_c + dirs[k] * (ring * 6 * s), vec2<i32>(0, 0), max_c);
                let nz_q = textureLoad(normal_z_tex, sc, 0);
                if (nz_q.w < 0.995) {
                    let c_q = textureLoad(ssaa_tex, sc, 0).rgb;
                    let qn = normalize(nz_q.xyz + vec3<f32>(1e-5));
                    let w_depth = smoothstep(0.22, 0.0, abs(center_z - nz_q.w));
                    let w_face = 1.0 - max(dot(view_n, qn), 0.0) * 0.55;
                    let w = w_depth * w_face / f32(ring);
                    gi = gi + c_q * w;
                    w_gi = w_gi + w;
                }
            }
        }
        if (w_gi > 1e-5) {
            rgb = clamp(rgb + (gi / f32(8 * gi_rings)) * ssgi_str * 0.48, vec3<f32>(0.0), vec3<f32>(1.5));
        }
    }

    // 2b2. K-REN16 separable screen-space SSS: edge-stopping (depth + normal)
    // blur of the shaded colour, radius growing with view depth.
    let sss_str = u.sss_extra.x;
    if (sss_str > 1e-4 && center_z < 0.995) {
        let radius_px = clamp(u.sss_extra.y * (0.35 + center_z * 1.3), 0.0, 14.0);
        if (radius_px > 0.25) {
            var acc = rgb;
            var wsum = 1.0;
            for (var ring = 1; ring <= 2; ring = ring + 1) {
                let rad = i32(round(radius_px * f32(ring) * 0.5)) * s;
                if (rad <= 0) {
                    continue;
                }
                for (var k = 0u; k < 8u; k = k + 1u) {
                    let sc = clamp(base_c + dirs[k] * rad, vec2<i32>(0, 0), max_c);
                    let nz_q = textureLoad(normal_z_tex, sc, 0);
                    let qn = normalize(nz_q.xyz + vec3<f32>(1e-5));
                    let w_depth = exp(-abs(nz_q.w - center_z) * 10.0);
                    let w_face = pow(max(dot(view_n, qn), 0.0), 2.0);
                    let w = w_depth * w_face / f32(ring);
                    acc = acc + textureLoad(ssaa_tex, sc, 0).rgb * w;
                    wsum = wsum + w;
                }
            }
            rgb = mix(rgb, acc / max(wsum, 1e-5), clamp(sss_str, 0.0, 1.0));
        }
    }

    // 2c. Coarse-to-Fine World-Ray Screen-Space Reflections with Binary Refinement (SSR, REN-05)
    if (ssr_str > 1e-4 && center_z < 0.995) {
        let refl_dir = normalize(reflect(ray_dir, world_n));
        let max_dist_m = select(4.5, u.sss_extra.w, u.sss_extra.w > 0.0);
        let thickness = select(0.28 / scene_rad, u.sss_extra.z, u.sss_extra.z > 0.0);
        var hit_col = vec3<f32>(0.0);
        var hit_w = 0.0;
        var prev_dist = 0.04;
        for (var step_i = 1; step_i <= 24; step_i = step_i + 1) {
            let frac = f32(step_i) / 24.0;
            let cur_dist = frac * frac * max_dist_m + 0.04;
            let march_p = world_p + refl_dir * cur_dist;
            let clip_q = u.view_proj * vec4<f32>(march_p, 1.0);
            if (clip_q.w <= 1e-4) {
                break;
            }
            let ndc_q = clip_q.xy / clip_q.w;
            let uv_q = vec2<f32>(ndc_q.x * 0.5 + 0.5, 0.5 - ndc_q.y * 0.5);
            if (uv_q.x < 0.02 || uv_q.x > 0.98 || uv_q.y < 0.02 || uv_q.y > 0.98) {
                break;
            }
            let sc_q = clamp(vec2<i32>(uv_q * u.dims.xy), vec2<i32>(0, 0), max_c);
            let nz_q = textureLoad(normal_z_tex, sc_q, 0);
            let ray_z = clamp(dot(march_p - u.camera_pos.xyz, cam_fwd) / scene_rad, 0.0, 1.0);
            if (nz_q.w < 0.995 && ray_z >= nz_q.w && (ray_z - nz_q.w) < thickness) {
                var lo = prev_dist;
                var hi = cur_dist;
                var best_uv = uv_q;
                var best_sc = sc_q;
                for (var bi = 0; bi < 5; bi = bi + 1) {
                    let mid = 0.5 * (lo + hi);
                    let mp = world_p + refl_dir * mid;
                    let cq = u.view_proj * vec4<f32>(mp, 1.0);
                    if (cq.w > 1e-4) {
                        let nq = cq.xy / cq.w;
                        let uq = vec2<f32>(nq.x * 0.5 + 0.5, 0.5 - nq.y * 0.5);
                        if (uq.x >= 0.0 && uq.x <= 1.0 && uq.y >= 0.0 && uq.y <= 1.0) {
                            let sq = clamp(vec2<i32>(uq * u.dims.xy), vec2<i32>(0, 0), max_c);
                            let nzb = textureLoad(normal_z_tex, sq, 0);
                            let rz = clamp(dot(mp - u.camera_pos.xyz, cam_fwd) / scene_rad, 0.0, 1.0);
                            if (nzb.w < 0.995 && rz >= nzb.w) {
                                hi = mid;
                                best_uv = uq;
                                best_sc = sq;
                            } else {
                                lo = mid;
                            }
                        } else {
                            hi = mid;
                        }
                    } else {
                        hi = mid;
                    }
                }
                hit_col = textureLoad(ssaa_tex, best_sc, 0).rgb;
                let edge_fade = smoothstep(0.0, 0.12, min(min(best_uv.x, 1.0 - best_uv.x), min(best_uv.y, 1.0 - best_uv.y)));
                let fresnel = schlick_fresnel(max(dot(-ray_dir, world_n), 0.0), 0.08);
                hit_w = clamp(fresnel * edge_fade * ssr_str, 0.0, 0.92);
                break;
            }
            prev_dist = cur_dist;
        }
        rgb = mix(rgb, hit_col, hit_w);
    }

    // 2d. Planar Mirror Reflection Composite (M34)
    if (planar_str > 1e-4 && center_z < 0.995) {
        let pn = normalize(u.planar_plane.xyz + vec3<f32>(0.0, 1e-6, 0.0));
        let p_dist = abs(dot(world_p, pn) + u.planar_plane.w);
        let n_align = dot(world_n, pn);
        let tol = max(u.planar_opts.x, 0.01);
        if (p_dist <= tol && n_align > 0.72) {
            let p_dims = vec2<i32>(textureDimensions(planar_refl_tex, 0));
            let pc = clamp(vec2<i32>(in.pos.xy), vec2<i32>(0, 0), p_dims - vec2<i32>(1, 1));
            let refl_px = textureLoad(planar_refl_tex, pc, 0);
            let mask_plane = smoothstep(tol, 0.0, p_dist) * smoothstep(0.72, 0.92, n_align);
            let fresnel = schlick_fresnel(max(dot(-ray_dir, pn), 0.0), 0.18);
            let blend_w = clamp(mask_plane * fresnel * planar_str * refl_px.a, 0.0, 0.92);
            rgb = mix(rgb, refl_px.rgb, blend_w);
        }
    }

    // 2e. Reprojection Camera Motion Blur along per-pixel velocity vector
    if (mb_str > 1e-4 && u.fx_meta.y > 0.5 && center_z < 0.995) {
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

    // 3b. Shadowed Height-Exponential GPU Volumetrics (M35) + K-REN15
    // froxel-style march: configurable steps, exponential step distribution
    // (denser near the camera) and custom range start.
    if (vol_dens > 1e-4) {
        let march_start = max(u.froxel_extra.x, 0.0);
        let max_march = min(world_dist, max(u.vol_ext.z, 0.5));
        let seg_len = max(max_march - march_start, 0.0);
        let steps = clamp(i32(u.froxel_extra.y + 0.5), 1, 64);
        let exp_steps = u.froxel_extra.z > 0.5;
        let sun_dir = normalize(u.vol_sun_dir.xyz + vec3<f32>(0.0, 1e-5, 0.0));
        let phase = eval_hg_phase(dot(-ray_dir, sun_dir), u.planar_opts.w);
        var tr = 1.0;
        var in_scatter = vec3<f32>(0.0);
        let jitter = fract(sin(dot(in.pos.xy, vec2<f32>(12.9898, 78.233))) * 43758.5453);
        for (var st = 0; st < 64; st = st + 1) {
            if (st >= steps) {
                break;
            }
            let u01 = (f32(st) + 0.25 + 0.5 * jitter) / f32(steps);
            var t_off = seg_len * u01;
            var dt_local = seg_len / f32(steps);
            if (exp_steps) {
                let k = 3.0;
                let ek = exp(k);
                t_off = seg_len * ((exp(k * u01) - 1.0) / max(ek - 1.0, 1e-4));
                dt_local = seg_len * (k * exp(k * u01) / max(ek - 1.0, 1e-4)) / f32(steps);
            }
            let t = march_start + t_off;
            let sp = u.camera_pos.xyz + ray_dir * t;
            let dy = max(sp.y - u.vol_ext.y, 0.0);
            let local_d = vol_dens * exp(-max(u.vol_ext.x, 0.0) * dy);
            if (local_d > 1e-5) {
                let lp = u.light_view_proj * vec4<f32>(sp, 1.0);
                let l_ndc = lp.xyz / max(lp.w, 1e-4);
                let l_uv = vec2<f32>(l_ndc.x * 0.5 + 0.5, 0.5 - l_ndc.y * 0.5);
                var vis = 1.0;
                if (l_uv.x > 0.01 && l_uv.x < 0.99 && l_uv.y > 0.01 && l_uv.y < 0.99 && l_ndc.z > 0.0 && l_ndc.z < 1.0) {
                    vis = textureSampleCompareLevel(shadow_map, shadow_sampler, l_uv, l_ndc.z - 0.002);
                }
                let step_tr = exp(-local_d * dt_local);
                let scatter_src = u.vol_albedo.rgb * u.planar_opts.z * (0.28 + 1.4 * vis * phase) + u.vol_emission.rgb;
                let step_integ = scatter_src * ((1.0 - step_tr) / max(local_d, 1e-4)) * local_d;
                in_scatter = in_scatter + step_integ * tr;
                tr = tr * step_tr;
                if (tr < 0.02) {
                    break;
                }
            }
        }
        rgb = clamp(rgb * tr + in_scatter, vec3<f32>(0.0), vec3<f32>(1.5));
    }

    // 4. Optional Blender AgX filmic curve
    if (agx_on) {
        rgb = agx_tonemap(rgb);
    }

    // 4b. K-REN17 TAA: blend reprojected history (display-referred) with a
    // soft neighbourhood clamp against the current pixel to suppress ghosting.
    let taa_w = u.vol_ext.w;
    if (taa_w > 0.001 && u.fx_meta.y > 0.5 && center_z < 0.995) {
        let prev_clip = u.prev_view_proj * vec4<f32>(world_p, 1.0);
        if (prev_clip.w > 1e-4) {
            let pn = prev_clip.xy / prev_clip.w;
            let puv = vec2<f32>(pn.x * 0.5 + 0.5, 0.5 - pn.y * 0.5);
            if (puv.x >= 0.0 && puv.x <= 1.0 && puv.y >= 0.0 && puv.y <= 1.0) {
                let hp = clamp(vec2<i32>(puv * out_dims), vec2<i32>(0, 0), vec2<i32>(out_dims) - vec2<i32>(1, 1));
                let hist = textureLoad(history_tex, hp, 0).rgb;
                let clamped_hist = clamp(hist, rgb - vec3<f32>(0.35), rgb + vec3<f32>(0.35));
                rgb = mix(rgb, clamped_hist, clamp(taa_w, 0.0, 0.98));
            }
        }
    }

    return vec4<f32>(rgb, base_col.a);
}
