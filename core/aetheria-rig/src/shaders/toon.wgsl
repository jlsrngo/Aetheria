// Pass 2: 2-band Ghibli cel shading + Fresnel rim light + optional curved 2D face texture + distance fog.

struct FrameUniform {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    fog_color: vec4<f32>,
};

struct ObjectUniform {
    model: mat4x4<f32>,
    base_color: vec4<f32>,
    shadow_color: vec4<f32>,
    outline_color: vec4<f32>,
    // x = outline_width, y = rim_strength, z = use_texture (0/1), w = fog_strength
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniform;
@group(1) @binding(0) var<uniform> obj: ObjectUniform;
@group(2) @binding(0) var face_tex: texture_2d<f32>;
@group(2) @binding(1) var face_sampler: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) smooth_normal: vec3<f32>,
    @location(3) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let wp = obj.model * vec4<f32>(in.pos, 1.0);
    let n_mat = mat3x3<f32>(
        obj.model[0].xyz,
        obj.model[1].xyz,
        obj.model[2].xyz
    );
    out.clip_pos = frame.view_proj * wp;
    out.world_pos = wp.xyz;
    out.world_normal = normalize(n_mat * in.normal);
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let l = normalize(frame.light_dir.xyz);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);

    if (obj.params.z > 2.5) {
        // 2.5D Cut-Out Puppet layer: preserve hand-painted shading & ink outlines, apply layer tint/opacity
        let tex = textureSample(face_tex, face_sampler, in.uv);
        let alpha = tex.a * obj.base_color.a;
        if (alpha < 0.04) {
            discard;
        }
        let lit = abs(dot(n, l));
        let soft_shade = mix(0.95, 1.02, smoothstep(0.0, 0.85, lit));
        return vec4<f32>(clamp(tex.rgb * obj.base_color.rgb * soft_shade, vec3<f32>(0.0), vec3<f32>(1.0)), alpha);
    }

    if (obj.params.z > 1.5) {
        // MToon anime textured cel-shading for .glb / .vrm characters (with alpha cutout)
        let tex = textureSample(face_tex, face_sampler, in.uv);
        let alpha = tex.a * obj.base_color.a;
        if (alpha < 0.45) {
            discard;
        }
        let albedo = tex.rgb * obj.base_color.rgb;
        let ndotl = dot(n, l);
        let band = smoothstep(0.02, 0.12, ndotl);
        let shade_rgb = albedo * obj.shadow_color.rgb;
        var col = mix(shade_rgb, albedo, band);

        // Soft anime crown highlight
        let spec_band = smoothstep(0.76, 0.86, ndotl);
        col = mix(col, min(col * 1.12 + vec3<f32>(0.04, 0.035, 0.03), vec3<f32>(1.0)), spec_band * 0.42);

        // Anime Fresnel rim light along lit silhouette edge
        let ndotv = max(dot(n, v), 0.0);
        let rim = pow(1.0 - ndotv, 3.0) * smoothstep(-0.15, 0.45, ndotl) * obj.params.y;
        col = clamp(col + vec3<f32>(1.0, 0.96, 0.90) * rim * 0.40, vec3<f32>(0.0), vec3<f32>(1.0));

        let dist = length(frame.camera_pos.xyz - in.world_pos);
        let fog_f = clamp((dist - 10.0) / 36.0, 0.0, 1.0) * obj.params.w;
        col = mix(col, frame.fog_color.rgb, fog_f);
        return vec4<f32>(col, 1.0);
    }

    if (obj.params.z > 0.5) {
        // Curved 2D face patch: sample crisp tiny-skia RGBA texture; discard transparent pixels
        let tex = textureSample(face_tex, face_sampler, in.uv);
        if (tex.a < 0.04) {
            discard;
        }
        // Very subtle light tint so 2D face integrates softly into the 3D head
        let face_shade = mix(0.92, 1.02, smoothstep(-0.35, 0.35, dot(n, l)));
        return vec4<f32>(clamp(tex.rgb * face_shade, vec3<f32>(0.0), vec3<f32>(1.0)), tex.a);
    }

    // 2-band Ghibli cel shading with soft transition terminator
    let ndotl = dot(n, l);
    let band = smoothstep(0.06, 0.14, ndotl);
    var col = mix(obj.shadow_color.rgb, obj.base_color.rgb, band);

    // Subtle warm top-light highlight on upper-lit crown
    let spec_band = smoothstep(0.76, 0.84, ndotl);
    col = mix(col, min(col * 1.12 + vec3<f32>(0.04, 0.035, 0.025), vec3<f32>(1.0)), spec_band * 0.45);

    // Soft Fresnel rim light on lit silhouette edge
    let ndotv = max(dot(n, v), 0.0);
    let rim = pow(1.0 - ndotv, 3.0) * smoothstep(-0.1, 0.45, ndotl) * obj.params.y;
    col = clamp(col + vec3<f32>(0.98, 0.94, 0.86) * rim * 0.35, vec3<f32>(0.0), vec3<f32>(1.0));

    // Optional gentle atmospheric distance fog
    let dist = length(frame.camera_pos.xyz - in.world_pos);
    let fog_f = clamp((dist - 10.0) / 36.0, 0.0, 1.0) * obj.params.w;
    col = mix(col, frame.fog_color.rgb, fog_f);

    return vec4<f32>(col, obj.base_color.a);
}
