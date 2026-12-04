//! Universal Scene Description integration (Part 10/19):
//! evaluates `PropSpec.generator` into `DrawItem`s with deterministic FNV-1a mesh keys.

use crate::parametric::cache::get_or_generate_mesh;
use crate::parametric::generator::{GeneratorRegistry, ParametricGeneratorSpec};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::schema::{derive_cel_shadow, parse_hex_rgba, PropSpec};
use glam::{Mat4, Quat, Vec3};

pub fn hash_generator_spec(spec: &ParametricGeneratorSpec) -> u64 {
    let bytes = serde_json::to_vec(spec).unwrap_or_default();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^ 0x5041_5241_4d45_5452_u64
}

pub fn emit_parametric_prop_draw_items(
    prop: &PropSpec,
    gen: &ParametricGeneratorSpec,
    base: Vec3,
    rot: Quat,
    scale: f32,
    outline_color: [f32; 4],
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) -> Result<(), String> {
    let mesh_key = hash_generator_spec(gen);
    if !renderer.has_mesh(mesh_key) {
        let reg = GeneratorRegistry::new();
        let (_k, mesh, _hit) = get_or_generate_mesh(gen, &reg)?;
        renderer.upload_mesh(mesh_key, &mesh);
    }
    let col = prop
        .color
        .as_deref()
        .map(|c| parse_hex_rgba(c, [0.76, 0.78, 0.82, 1.0]))
        .unwrap_or([0.76, 0.78, 0.82, 1.0]);
    let model = Mat4::from_scale_rotation_translation(Vec3::splat(scale.max(0.05)), rot, base);
    out.push(DrawItem {
        mesh_key,
        model,
        base_color: col,
        shadow_color: derive_cel_shadow(col),
        outline_color,
        outline_width: 0.004,
        rim_strength: 0.16,
        fog_strength: 0.18,
        kind: DrawKind::Toon,
        ..Default::default()
    });
    Ok(())
}
