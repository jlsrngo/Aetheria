// Pass 1: Inverted-hull toon ink outline with welded smooth normals and clip-space thickness clamp.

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
    // x = outline_width (world meters), y = rim_strength, z = use_texture (0/1), w = fog_strength
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniform;
@group(1) @binding(0) var<uniform> obj: ObjectUniform;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) smooth_normal: vec3<f32>,
    @location(3) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let world_pos = (obj.model * vec4<f32>(in.pos, 1.0)).xyz;
    let n_mat = mat3x3<f32>(
        obj.model[0].xyz,
        obj.model[1].xyz,
        obj.model[2].xyz
    );
    let world_n = normalize(n_mat * in.smooth_normal);

    // Distance-aware world extrusion clamped so close-ups never bloat and wide shots stay crisp
    let cam_dist = length(frame.camera_pos.xyz - world_pos);
    let width = clamp(obj.params.x * clamp(cam_dist / 3.5, 0.55, 1.85), 0.002, 0.032);
    let extruded = world_pos + world_n * width;
    out.clip_pos = frame.view_proj * vec4<f32>(extruded, 1.0);
    return out;
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(obj.outline_color.rgb, 1.0);
}
