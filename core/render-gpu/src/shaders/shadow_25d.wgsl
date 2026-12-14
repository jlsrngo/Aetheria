// Pass 3: Soft radial contact shadow & 2.5D Ghibli alpha-blended parallax backdrop cards.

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
    // z > 0.5 => textured 2.5D backdrop card; z <= 0.5 => procedural soft radial contact shadow
    params: vec4<f32>,
    rim_color: vec4<f32>,
    mtoon_params: vec4<f32>,
    uv_transform: vec4<f32>,
    material_flags: vec4<f32>,
    emissive_factor: vec4<f32>,
    extra_material: vec4<f32>,
    pbr_factors: vec4<f32>,
    head_forward: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniform;
@group(1) @binding(0) var<uniform> obj: ObjectUniform;
@group(2) @binding(0) var card_tex: texture_2d<f32>;
@group(2) @binding(1) var card_sampler: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) smooth_normal: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) tangent: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let wp = obj.model * vec4<f32>(in.pos, 1.0);
    out.clip_pos = frame.view_proj * wp;
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (obj.params.z > 0.5) {
        let tex = textureSample(card_tex, card_sampler, in.uv);
        let alpha = tex.a * obj.base_color.a;
        if (alpha < 0.02) {
            discard;
        }
        let cl = clamp(tex.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        let srgb_tex = select(cl * 12.92, 1.055 * pow(cl, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055), cl > vec3<f32>(0.0031308));
        return vec4<f32>(srgb_tex * obj.base_color.rgb, alpha);
    }

    // Procedural soft radial contact shadow ellipse centered at UV (0.5, 0.5)
    let d = length((in.uv - vec2<f32>(0.5, 0.5)) * 2.0);
    let falloff = pow(clamp(1.0 - d, 0.0, 1.0), 1.85);
    let alpha = falloff * obj.base_color.a;
    if (alpha < 0.01) {
        discard;
    }
    return vec4<f32>(obj.base_color.rgb, alpha);
}
