// K-SIM21 GPU Volumetric Raymarch Shader over TextureDimension::D3 grids.

struct SimVolUniform {
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    cam_forward_rad: vec4<f32>,
    bounds_min_sigma: vec4<f32>,
    bounds_max_emit: vec4<f32>,
    albedo_aniso: vec4<f32>,
    sun_dir_steps: vec4<f32>,
    dims_flags: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: SimVolUniform;
@group(0) @binding(1) var field_tex: texture_3d<f32>;
@group(0) @binding(2) var color_tex: texture_3d<f32>;
@group(0) @binding(3) var vol_sampler: sampler;
@group(0) @binding(4) var normal_z_tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(pts[vid], 0.0, 1.0);
    return out;
}

fn eval_hg_phase(cos_theta: f32, g: f32) -> f32 {
    let gc = clamp(g, -0.9, 0.9);
    let g2 = gc * gc;
    let denom = max(1.0 + g2 - 2.0 * gc * cos_theta, 1e-4);
    return (1.0 - g2) / (12.566371 * denom * sqrt(denom));
}

fn blackbody_fire_emission(temp: f32) -> vec3<f32> {
    let t = max(temp - 0.35, 0.0);
    if (t <= 1e-4) {
        return vec3<f32>(0.0);
    }
    let intensity = t * t * 0.85;
    let heat = clamp(t / 3.2, 0.0, 1.0);
    return vec3<f32>(
        intensity,
        (0.18 + 0.72 * heat) * intensity,
        (0.02 + 0.45 * heat * heat) * intensity,
    );
}

fn sample_uvw(p: vec3<f32>, fdims: vec3<f32>) -> vec3<f32> {
    let ext = max(u.bounds_max_emit.xyz - u.bounds_min_sigma.xyz, vec3<f32>(1e-4));
    let rel = clamp((p - u.bounds_min_sigma.xyz) / ext, vec3<f32>(0.0), vec3<f32>(1.0));
    return (rel * max(fdims - vec3<f32>(1.0), vec3<f32>(1.0)) + vec3<f32>(0.5)) / max(fdims, vec3<f32>(1.0));
}

fn intersect_aabb(ro: vec3<f32>, rd: vec3<f32>, bmin: vec3<f32>, bmax: vec3<f32>) -> vec2<f32> {
    let safe_rd = vec3<f32>(
        select(rd.x, 1e-8, abs(rd.x) < 1e-8),
        select(rd.y, 1e-8, abs(rd.y) < 1e-8),
        select(rd.z, 1e-8, abs(rd.z) < 1e-8),
    );
    let inv = 1.0 / safe_rd;
    let t0 = (bmin - ro) * inv;
    let t1 = (bmax - ro) * inv;
    let tmin = max(max(min(t0.x, t1.x), min(t0.y, t1.y)), min(t0.z, t1.z));
    let tmax = min(min(max(t0.x, t1.x), max(t0.y, t1.y)), max(t0.z, t1.z));
    return vec2<f32>(max(tmin, 0.0), tmax);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let out_dims = max(u.dims_flags.xy, vec2<f32>(1.0));
    let cur_uv = in.pos.xy / out_dims;
    let far_h = u.inv_view_proj * vec4<f32>(cur_uv.x * 2.0 - 1.0, 1.0 - cur_uv.y * 2.0, 0.999, 1.0);
    let far_p = far_h.xyz / max(abs(far_h.w), 1e-4);
    let ray_dir = normalize(far_p - u.camera_pos.xyz);

    let s = max(i32(u.sun_dir_steps.w + 0.5), 1);
    let nz_dims = vec2<i32>(textureDimensions(normal_z_tex, 0));
    let pix = clamp(vec2<i32>(in.pos.xy) * s, vec2<i32>(0, 0), max(nz_dims - vec2<i32>(1, 1), vec2<i32>(0, 0)));
    let center_z = textureLoad(normal_z_tex, pix, 0).w;
    let cam_fwd = normalize(u.cam_forward_rad.xyz + vec3<f32>(0.0, 0.0, -1e-6));
    let cos_fwd = max(dot(ray_dir, cam_fwd), 0.1);
    let scene_rad = max(u.cam_forward_rad.w, 0.1);
    let max_dist = select(1e6, (center_z * scene_rad) / cos_fwd, center_z < 0.995);

    let hit = intersect_aabb(u.camera_pos.xyz, ray_dir, u.bounds_min_sigma.xyz, u.bounds_max_emit.xyz);
    let t_start = hit.x;
    let t_end = min(hit.y, max_dist);
    if (t_end <= t_start + 1e-5) {
        discard;
    }

    let steps = clamp(i32(u.dims_flags.w + 0.5), 8, 96);
    let dt = (t_end - t_start) / f32(steps);
    let fdims = vec3<f32>(textureDimensions(field_tex, 0));
    let sigma_scale = max(u.bounds_min_sigma.w, 0.0);
    let emit_scale = max(u.bounds_max_emit.w, 0.0);
    let sun_dir = normalize(u.sun_dir_steps.xyz + vec3<f32>(0.0, 1e-5, 0.0));
    let phase = eval_hg_phase(dot(ray_dir, sun_dir), u.albedo_aniso.w);
    let has_color = u.dims_flags.z > 0.5;
    let ext_len = length(u.bounds_max_emit.xyz - u.bounds_min_sigma.xyz);
    let shadow_dt = max(ext_len * 0.12, 0.02);

    var tr = 1.0;
    var rad = vec3<f32>(0.0);
    for (var i: i32 = 0; i < steps; i = i + 1) {
        let t = t_start + (f32(i) + 0.5) * dt;
        let p = u.camera_pos.xyz + ray_dir * t;
        let uvw = sample_uvw(p, fdims);
        let field = textureSampleLevel(field_tex, vol_sampler, uvw, 0.0);
        let dens = max(field.r, 0.0);
        let temp = max(field.g, 0.0);
        let sigma = dens * sigma_scale;
        if (sigma <= 1e-5 && temp <= 0.35) {
            continue;
        }
        var alb = u.albedo_aniso.xyz;
        if (has_color) {
            alb = textureSampleLevel(color_tex, vol_sampler, uvw, 0.0).rgb;
        }
        // Coarse 3-step self-shadow march toward sun_dir.
        var shadow_od = 0.0;
        for (var j: i32 = 1; j <= 3; j = j + 1) {
            let sp = p + sun_dir * (f32(j) * shadow_dt);
            if (all(sp >= u.bounds_min_sigma.xyz) && all(sp <= u.bounds_max_emit.xyz)) {
                let suvw = sample_uvw(sp, fdims);
                shadow_od = shadow_od + max(textureSampleLevel(field_tex, vol_sampler, suvw, 0.0).r, 0.0) * sigma_scale * shadow_dt;
            }
        }
        let sun_tr = exp(-shadow_od);
        let scatter = (vec3<f32>(0.25) + vec3<f32>(sun_tr * phase * 1.5)) * alb;
        let emit = blackbody_fire_emission(temp) * emit_scale;
        let step_tr = exp(-sigma * dt);
        let w = min((1.0 - step_tr) / max(sigma, 1e-3), dt);
        rad = rad + (emit + scatter * sigma) * w * tr;
        tr = tr * step_tr;
        if (tr < 0.01) {
            break;
        }
    }

    let alpha = clamp(1.0 - tr, 0.0, 1.0);
    if (alpha <= 1e-4 && max(rad.r, max(rad.g, rad.b)) <= 1e-4) {
        discard;
    }
    // Preserve warm fire hue when compositing high-temperature blackbody emitters into 8-bit targets.
    let peak = max(rad.r, max(rad.g, rad.b));
    var out_rad = max(rad, vec3<f32>(0.0));
    if (peak > 0.85) {
        let roll = 0.85 + 0.15 * ((peak - 0.85) / (1.0 + (peak - 0.85)));
        out_rad = out_rad * (roll / peak);
    }
    return vec4<f32>(out_rad, alpha);
}
