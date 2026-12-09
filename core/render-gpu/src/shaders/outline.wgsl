// Pass 1: Inverted-hull toon ink outline with welded smooth normals and clip-space thickness clamp.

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
    // x = outline_width (world meters), y = rim_strength, z = use_texture (0/1), w = fog_strength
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

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) smooth_normal: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) tangent: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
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

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let world_pos = (obj.model * vec4<f32>(in.pos, 1.0)).xyz;
    let n_mat = normal_matrix_3x3(obj.model);
    let world_n = normalize(n_mat * in.smooth_normal);

    // Distance-aware world extrusion clamped so close-ups never bloat and wide shots stay crisp.
    // Respect fine artist-authored VRM MToon outlines (< 2.5 mm) while preserving legacy 2 mm floor.
    let cam_dist = length(frame.camera_pos.xyz - world_pos);
    let min_w = select(0.002, 0.0003, obj.params.x < 0.0025);
    var width = clamp(obj.params.x * clamp(cam_dist / 3.5, 0.55, 1.85), min_w, 0.032);
    // Optional Blender-Lite variable-width sketchy ink (thicker on shadow side, thinner on lit side)
    let p_str = frame.light_dir.w;
    if (p_str > 0.001) {
        let l = normalize(frame.light_dir.xyz);
        let ndotl = dot(world_n, l);
        let light_scale = mix(1.38, 0.58, smoothstep(-0.4, 0.6, ndotl));
        let pressure = 1.0 + 0.16 * sin(dot(world_pos, vec3<f32>(37.0, 53.0, 29.0)));
        width = width * mix(1.0, light_scale * pressure, p_str);
    }
    let extruded = world_pos + world_n * width;
    out.clip_pos = frame.view_proj * vec4<f32>(extruded, 1.0);
    return out;
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    let is_v2 = frame.camera_pos.w > 1.5;
    if (is_v2) {
        // Genshin-style colored thin ink outline: harmonize dark outline with material base_color
        // so silhouettes look crisp and painterly instead of heavy cartoon black.
        let tinted = obj.base_color.rgb * vec3<f32>(0.32, 0.28, 0.36);
        let col = mix(obj.outline_color.rgb, tinted, 0.68);
        return vec4<f32>(clamp(col, vec3<f32>(0.04), vec3<f32>(0.65)), 1.0);
    }
    return vec4<f32>(obj.outline_color.rgb, 1.0);
}
