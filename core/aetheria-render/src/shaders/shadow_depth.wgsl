// Pass 0 (NprV2 only): Directional 2048x2048 shadow-map depth pass.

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
@group(2) @binding(0) var face_tex: texture_2d<f32>;
@group(2) @binding(1) var face_sampler: sampler;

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
    out.clip_pos = frame.light_view_proj * wp;
    out.uv = in.uv * obj.uv_transform.xy + obj.uv_transform.zw;
    return out;
}

@fragment
fn fs_main(in: VsOut) {
    let tex = textureSample(face_tex, face_sampler, in.uv);
    // glTF MASK alpha-cutout shadow discard (both textured MToon and untextured Toon)
    if (obj.extra_material.z >= 0.0) {
        let alpha = select(obj.base_color.a, tex.a * obj.base_color.a, obj.params.z > 1.5);
        if (alpha < obj.extra_material.z) {
            discard;
        }
    }
}
