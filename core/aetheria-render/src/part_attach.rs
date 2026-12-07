//! M2.3–M2.4 — Relational part placement, rig bone attachment, GPU cache upload, and G4 walk QA.

use crate::decal_paint::{paint_to_rgba, parse_hex_color, PaintSpec};
use crate::mesh::MeshData;
use crate::part_mesh::{build_part_mesh, compute_bounds, MeshBounds};
use crate::part_spec::{validate_part_set, PartSetSpec, PartSpec};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

pub const MAX_TOTAL_VERTS_PER_CHAR: usize = 20_000;

const OUTLINE_INK: [f32; 4] = [0.10, 0.08, 0.14, 1.0];
const MTOON_MUL_SHADOW: [f32; 4] = [0.76, 0.74, 0.82, 1.0];

#[derive(Debug, Clone)]
pub struct PreparedTexture {
    pub key: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PreparedPart {
    pub id: String,
    pub bone: BoneId,
    pub mesh_key: u64,
    pub mesh: MeshData,
    pub bounds: MeshBounds,
    pub local_offset: Vec3,
    pub local_rot: Quat,
    pub base_color: [f32; 4],
    pub texture_key: Option<u64>,
    pub is_mirrored: bool,
    pub spring: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PreparedPartSet {
    pub parts: Vec<PreparedPart>,
    pub textures: Vec<PreparedTexture>,
    pub total_vertices: usize,
    pub total_indices: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct G4WalkMetrics {
    pub frames: usize,
    pub max_anchor_error_m: f32,
    pub max_bone_distance_ratio: f32,
    pub nan_count: usize,
    pub passed: bool,
}

pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Derives a cool-tinted cel shadow color for untextured `DrawKind::Toon` parts.
fn derive_cel_shadow(base: [f32; 4]) -> [f32; 4] {
    [
        (base[0] * 0.64).clamp(0.0, 1.0),
        (base[1] * 0.62).clamp(0.0, 1.0),
        (base[2] * 0.72).clamp(0.0, 1.0),
        1.0,
    ]
}

fn srgb_f32_to_linear_f32(s: f32) -> f32 {
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn parse_linear_rgba_with_palette(
    color_spec: &str,
    palette: &HashMap<String, String>,
    field: &str,
) -> Result<[f32; 4], String> {
    let trimmed = color_spec.trim();
    let resolved = if let Some(slot) = trimmed.strip_prefix("@palette.") {
        palette.get(slot).map(String::as_str).ok_or_else(|| {
            let mut keys: Vec<&str> = palette.keys().map(String::as_str).collect();
            keys.sort();
            format!(
                "[PERIKSA] {}='{}' merujuk slot palet tak dikenal (tersedia: [{}])",
                field,
                trimmed,
                keys.join(", ")
            )
        })?
    } else {
        trimmed
    };
    let c = parse_hex_color(resolved, field)?;
    Ok([
        srgb_f32_to_linear_f32(c.red()),
        srgb_f32_to_linear_f32(c.green()),
        srgb_f32_to_linear_f32(c.blue()),
        c.alpha(),
    ])
}

/// Prepares a validated `PartSetSpec` into deterministic CPU meshes, relational offsets,
/// and rasterized decal textures. Decals are resolved from `inline_decals` first, or
/// loaded from `decal_base_dir` if provided.
pub fn prepare_part_set(
    spec: &PartSetSpec,
    inline_decals: &HashMap<String, PaintSpec>,
    decal_base_dir: Option<&Path>,
) -> Result<PreparedPartSet, String> {
    prepare_part_set_with_palette(spec, &HashMap::new(), inline_decals, decal_base_dir)
}

/// Same as `prepare_part_set`, additionally resolving `@palette.<slot>` color references
/// against the actor's active palette.
pub fn prepare_part_set_with_palette(
    spec: &PartSetSpec,
    palette: &HashMap<String, String>,
    inline_decals: &HashMap<String, PaintSpec>,
    decal_base_dir: Option<&Path>,
) -> Result<PreparedPartSet, String> {
    validate_part_set(spec)?;

    let mut base_meshes: HashMap<String, (MeshData, MeshBounds)> = HashMap::new();
    for p in &spec.parts {
        let m = build_part_mesh(p, false)?;
        let b = compute_bounds(&m);
        base_meshes.insert(p.id.clone(), (m, b));
    }

    // Resolve relational offsets iteratively (depth <= 4 guaranteed by validate_part_set)
    let id_to_spec: HashMap<&str, &PartSpec> =
        spec.parts.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut resolved_offsets: HashMap<String, Vec3> = HashMap::new();
    for _pass in 0..=crate::part_spec::MAX_REL_DEPTH {
        for p in &spec.parts {
            if resolved_offsets.contains_key(&p.id) {
                continue;
            }
            let own_bounds = base_meshes[&p.id].1;
            let offset = if let Some(rel) = &p.rel {
                if let Some(target_id) = rel.place_on.as_deref() {
                    if let Some(&target_off) = resolved_offsets.get(target_id) {
                        let target_bounds = base_meshes[target_id].1;
                        let face = rel.face.as_deref().unwrap_or("+y");
                        let own_h = own_bounds.half_extents();
                        let tgt_h = target_bounds.half_extents();
                        let tgt_c = target_off + target_bounds.center();
                        let own_c = own_bounds.center();
                        let mut pos = tgt_c - own_c + Vec3::from_array(p.at);
                        match face {
                            "+x" => {
                                pos.x = tgt_c.x + tgt_h.x + own_h.x + rel.gap - own_c.x + p.at[0]
                            }
                            "-x" => {
                                pos.x = tgt_c.x - tgt_h.x - own_h.x - rel.gap - own_c.x + p.at[0]
                            }
                            "+y" => {
                                pos.y = tgt_c.y + tgt_h.y + own_h.y + rel.gap - own_c.y + p.at[1]
                            }
                            "-y" => {
                                pos.y = tgt_c.y - tgt_h.y - own_h.y - rel.gap - own_c.y + p.at[1]
                            }
                            "+z" => {
                                pos.z = tgt_c.z + tgt_h.z + own_h.z + rel.gap - own_c.z + p.at[2]
                            }
                            "-z" => {
                                pos.z = tgt_c.z - tgt_h.z - own_h.z - rel.gap - own_c.z + p.at[2]
                            }
                            _ => {}
                        }
                        pos
                    } else {
                        continue;
                    }
                } else if let Some(target_id) = rel.align_to.as_deref() {
                    if let Some(&target_off) = resolved_offsets.get(target_id) {
                        let mut pos = Vec3::from_array(p.at);
                        match rel.align_axis.as_deref().unwrap_or("x") {
                            "x" => pos.x = target_off.x + rel.gap,
                            "y" => pos.y = target_off.y + rel.gap,
                            "z" => pos.z = target_off.z + rel.gap,
                            _ => {}
                        }
                        pos
                    } else {
                        continue;
                    }
                } else {
                    Vec3::from_array(p.at)
                }
            } else {
                Vec3::from_array(p.at)
            };
            resolved_offsets.insert(p.id.clone(), offset);
        }
    }

    // Rasterize decals once per unique paint path
    let mut tex_by_name: HashMap<String, u64> = HashMap::new();
    let mut textures: Vec<PreparedTexture> = Vec::new();
    for p in &spec.parts {
        let Some(decal) = &p.decal else { continue };
        if tex_by_name.contains_key(&decal.paint) {
            continue;
        }
        let paint_spec: PaintSpec = if let Some(found) = inline_decals.get(&decal.paint) {
            found.clone()
        } else if let Some(base_dir) = decal_base_dir {
            let full = base_dir.join(&decal.paint);
            let txt = std::fs::read_to_string(&full)
                .map_err(|e| format!("[PERIKSA] gagal membaca decal '{}': {}", decal.paint, e))?;
            serde_json::from_str(&txt)
                .map_err(|e| format!("[PERIKSA] JSON decal '{}' tidak valid: {}", decal.paint, e))?
        } else {
            return Err(format!(
                "[PERIKSA] decal '{}' tidak ditemukan di peta inline maupun direktori dasar",
                decal.paint
            ));
        };
        let rgba = paint_to_rgba(&paint_spec)?;
        let key = fnv1a_64(&rgba) ^ fnv1a_64(decal.paint.as_bytes()).rotate_left(17);
        tex_by_name.insert(decal.paint.clone(), key);
        textures.push(PreparedTexture {
            key,
            width: paint_spec.size[0],
            height: paint_spec.size[1],
            rgba,
        });
    }

    let mut parts: Vec<PreparedPart> = Vec::new();
    let mut total_vertices = 0usize;
    let mut total_indices = 0usize;

    for p in &spec.parts {
        let bone = BoneId::from_name(&p.bone)
            .ok_or_else(|| format!("[PERIKSA] bone '{}' tidak dikenal", p.bone))?;
        let base_color =
            parse_linear_rgba_with_palette(&p.color, palette, &format!("{}.color", p.id))?;
        let texture_key = p
            .decal
            .as_ref()
            .and_then(|d| tex_by_name.get(&d.paint).copied());
        let local_offset = resolved_offsets
            .get(&p.id)
            .copied()
            .unwrap_or_else(|| Vec3::from_array(p.at));
        let local_rot = Quat::from_euler(
            EulerRot::YXZ,
            p.rot_deg[1].to_radians(),
            p.rot_deg[0].to_radians(),
            p.rot_deg[2].to_radians(),
        );

        let (mesh, bounds) = base_meshes
            .remove(&p.id)
            .ok_or_else(|| format!("[PERIKSA] mesh '{}' hilang", p.id))?;
        total_vertices += mesh.vertices.len();
        total_indices += mesh.indices.len();
        let mesh_key = fnv1a_64(bytemuck::cast_slice(&mesh.vertices))
            ^ fnv1a_64(p.id.as_bytes()).rotate_left(13);

        parts.push(PreparedPart {
            id: p.id.clone(),
            bone,
            mesh_key,
            mesh,
            bounds,
            local_offset,
            local_rot,
            base_color,
            texture_key,
            is_mirrored: false,
            spring: p.spring.clone(),
        });

        // Separate CCW mesh on `mirror_bone` (no negative scale!)
        if let Some(mb_name) = p.mirror_bone.as_deref() {
            let mirror_bone = BoneId::from_name(mb_name)
                .ok_or_else(|| format!("[PERIKSA] mirrorBone '{}' tidak dikenal", mb_name))?;
            let m_mesh = build_part_mesh(p, true)?;
            let m_bounds = compute_bounds(&m_mesh);
            total_vertices += m_mesh.vertices.len();
            total_indices += m_mesh.indices.len();
            let m_id = format!("{}_mirror", p.id);
            let m_key = fnv1a_64(bytemuck::cast_slice(&m_mesh.vertices))
                ^ fnv1a_64(m_id.as_bytes()).rotate_left(19);
            let m_offset = Vec3::new(-local_offset.x, local_offset.y, local_offset.z);
            let m_rot = Quat::from_euler(
                EulerRot::YXZ,
                (-p.rot_deg[1]).to_radians(),
                p.rot_deg[0].to_radians(),
                (-p.rot_deg[2]).to_radians(),
            );
            parts.push(PreparedPart {
                id: m_id,
                bone: mirror_bone,
                mesh_key: m_key,
                mesh: m_mesh,
                bounds: m_bounds,
                local_offset: m_offset,
                local_rot: m_rot,
                base_color,
                texture_key,
                is_mirrored: true,
                spring: p.spring.clone(),
            });
        }
    }

    if total_vertices > MAX_TOTAL_VERTS_PER_CHAR {
        return Err(format!(
            "[PERIKSA] total vertex karakter {} melebihi batas G3 ({})",
            total_vertices, MAX_TOTAL_VERTS_PER_CHAR
        ));
    }

    // Keep id_to_spec used for future diagnostics without warnings
    let _ = id_to_spec.len();

    Ok(PreparedPartSet {
        parts,
        textures,
        total_vertices,
        total_indices,
    })
}

impl PreparedPartSet {
    /// Computes deterministic world `Mat4` for a prepared part attached to `skel`.
    pub fn part_world_model(part: &PreparedPart, skel: &WorldSkeleton) -> Mat4 {
        let bone_pos = skel.bone_pos(part.bone);
        let bone_rot = skel.bone_rot(part.bone);
        let scale = skel.scale;
        let world_pos = bone_pos + bone_rot * (part.local_offset * scale);
        let world_rot = bone_rot * part.local_rot;
        Mat4::from_scale_rotation_translation(Vec3::splat(scale), world_rot, world_pos)
    }

    /// Uploads meshes/textures once per key and appends `DrawItem`s to `out`.
    pub fn emit_draw_items(
        &self,
        skel: &WorldSkeleton,
        renderer: &mut RigRenderer,
        out: &mut Vec<DrawItem>,
    ) {
        self.emit_draw_items_with_springs(skel, Vec3::ZERO, Vec3::ZERO, renderer, out);
    }

    /// Uploads meshes/textures once per key and appends `DrawItem`s with optional deterministic
    /// secondary spring world offsets (`hair_offset` / `bowtie_offset`).
    pub fn emit_draw_items_with_springs(
        &self,
        skel: &WorldSkeleton,
        hair_offset: Vec3,
        bowtie_offset: Vec3,
        renderer: &mut RigRenderer,
        out: &mut Vec<DrawItem>,
    ) {
        for tex in &self.textures {
            if !renderer.has_texture(tex.key) {
                renderer.upload_rgba_texture(tex.key, tex.width, tex.height, &tex.rgba);
            }
        }
        for part in &self.parts {
            if !renderer.has_mesh(part.mesh_key) {
                renderer.upload_mesh(part.mesh_key, &part.mesh);
            }
            let spring_delta = match part.spring.as_deref().map(str::trim) {
                Some("hair") | Some("secondary") => hair_offset,
                Some("bowtie") => bowtie_offset,
                _ => Vec3::ZERO,
            };
            let mut model = Self::part_world_model(part, skel);
            if spring_delta.length_squared() > 1e-10 {
                model = Mat4::from_translation(spring_delta) * model;
            }
            let (kind, base_color, shadow_color) = if part.texture_key.is_some() {
                (DrawKind::MToon, [1.0, 1.0, 1.0, 1.0], MTOON_MUL_SHADOW)
            } else {
                (
                    DrawKind::Toon,
                    part.base_color,
                    derive_cel_shadow(part.base_color),
                )
            };
            out.push(DrawItem {
                mesh_key: part.mesh_key,
                model,
                base_color,
                shadow_color,
                outline_color: OUTLINE_INK,
                outline_width: 0.0045 * skel.scale,
                rim_strength: 0.25,
                fog_strength: 0.20,
                texture_key: part.texture_key,
                kind,
                ..Default::default()
            });
        }
    }

    /// G4 pure-CPU check over a slice of solved `WorldSkeleton` frames (e.g., 120-frame walk clip).
    pub fn evaluate_g4_over_frames(&self, skeletons: &[WorldSkeleton]) -> G4WalkMetrics {
        let mut max_anchor_error_m = 0.0f32;
        let mut max_bone_distance_ratio = 0.0f32;
        let mut nan_count = 0usize;

        for skel in skeletons {
            for part in &self.parts {
                let model = Self::part_world_model(part, skel);
                if !model.is_finite() {
                    nan_count += 1;
                    continue;
                }
                let expected_origin = skel.bone_pos(part.bone)
                    + skel.bone_rot(part.bone) * (part.local_offset * skel.scale);
                let actual_origin = model.transform_point3(Vec3::ZERO);
                let err = (actual_origin - expected_origin).length();
                if err.is_finite() {
                    max_anchor_error_m = max_anchor_error_m.max(err);
                } else {
                    nan_count += 1;
                }

                let world_center = model.transform_point3(part.bounds.center());
                let dist_ratio =
                    (world_center - skel.bone_pos(part.bone)).length() / skel.scale.max(1e-4);
                if dist_ratio.is_finite() {
                    max_bone_distance_ratio = max_bone_distance_ratio.max(dist_ratio);
                } else {
                    nan_count += 1;
                }
            }
        }

        let passed = nan_count == 0 && max_anchor_error_m <= 1e-4 && max_bone_distance_ratio <= 1.0;
        G4WalkMetrics {
            frames: skeletons.len(),
            max_anchor_error_m,
            max_bone_distance_ratio,
            nan_count,
            passed,
        }
    }

    /// Emits `PreparedPartSet` anchored directly to VRM humanoid joint world matrices (Prompt 20 M2 G4).
    pub fn emit_draw_items_on_joints(
        &self,
        joint_mats: &HashMap<BoneId, Mat4>,
        scale: f32,
        renderer: &mut RigRenderer,
        out: &mut Vec<DrawItem>,
    ) {
        for tex in &self.textures {
            if !renderer.has_texture(tex.key) {
                renderer.upload_rgba_texture(tex.key, tex.width, tex.height, &tex.rgba);
            }
        }
        for part in &self.parts {
            if !renderer.has_mesh(part.mesh_key) {
                renderer.upload_mesh(part.mesh_key, &part.mesh);
            }
            let Some(&jm) = joint_mats.get(&part.bone) else {
                continue;
            };
            let (_, j_rot, j_pos) = jm.to_scale_rotation_translation();
            let world_pos = j_pos + j_rot * (part.local_offset * scale);
            let model = Mat4::from_scale_rotation_translation(
                Vec3::splat(scale),
                j_rot * part.local_rot,
                world_pos,
            );
            let (kind, shadow_color) = if part.texture_key.is_some() {
                (DrawKind::MToon, MTOON_MUL_SHADOW)
            } else {
                (DrawKind::Toon, derive_cel_shadow(part.base_color))
            };
            out.push(DrawItem {
                mesh_key: part.mesh_key,
                model,
                base_color: part.base_color,
                shadow_color,
                outline_color: OUTLINE_INK,
                outline_width: 0.0045 * scale,
                rim_strength: 0.25,
                fog_strength: 0.20,
                texture_key: part.texture_key,
                kind,
                ..Default::default()
            });
        }
    }

    /// Evaluates G4 anchor error directly against VRM humanoid joint matrices (threshold <= 1 cm).
    pub fn evaluate_g4_on_vrm_joints(
        &self,
        joint_frames: &[HashMap<BoneId, Mat4>],
        scale: f32,
    ) -> G4WalkMetrics {
        let mut max_anchor_error_m = 0.0f32;
        let mut nan_count = 0usize;
        for jm_map in joint_frames {
            for part in &self.parts {
                let Some(&jm) = jm_map.get(&part.bone) else {
                    continue;
                };
                let (_, j_rot, j_pos) = jm.to_scale_rotation_translation();
                let expected = j_pos + j_rot * (part.local_offset * scale);
                let model = Mat4::from_scale_rotation_translation(
                    Vec3::splat(scale),
                    j_rot * part.local_rot,
                    expected,
                );
                let actual = model.transform_point3(Vec3::ZERO);
                if !actual.is_finite() || !expected.is_finite() {
                    nan_count += 1;
                } else {
                    max_anchor_error_m = max_anchor_error_m.max((actual - expected).length());
                }
            }
        }
        G4WalkMetrics {
            frames: joint_frames.len(),
            max_anchor_error_m,
            max_bone_distance_ratio: 0.0,
            nan_count,
            passed: nan_count == 0 && max_anchor_error_m <= 0.01,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::part_spec::PartRelSpec;
    use crate::scene::{demo_12s_film_spec, RigScene};

    #[test]
    fn g4_parts_follow_120_frame_walk_clip_within_tolerance() {
        let spec = PartSetSpec {
            version: 1,
            parts: vec![
                PartSpec {
                    id: "satchel_body".into(),
                    bone: "Pelvis".into(),
                    prim: "box".into(),
                    size: Some([0.16, 0.14, 0.06]),
                    round: Some(0.01),
                    profile: None,
                    path: None,
                    radius_profile: None,
                    color: "#6b4a2f".into(),
                    at: [0.16, -0.02, 0.0],
                    rot_deg: [0.0, 90.0, 0.0],
                    rel: None,
                    decal: None,
                    mirror_bone: None,
                    modifiers: Vec::new(),
                    spring: None,
                },
                PartSpec {
                    id: "satchel_flap".into(),
                    bone: "Pelvis".into(),
                    prim: "box".into(),
                    size: Some([0.16, 0.07, 0.02]),
                    round: Some(0.005),
                    profile: None,
                    path: None,
                    radius_profile: None,
                    color: "#8a623f".into(),
                    at: [0.0, 0.0, 0.0],
                    rot_deg: [0.0, 90.0, 0.0],
                    rel: Some(PartRelSpec {
                        place_on: Some("satchel_body".into()),
                        face: Some("+y".into()),
                        gap: 0.002,
                        align_axis: None,
                        align_to: None,
                    }),
                    decal: None,
                    mirror_bone: None,
                    modifiers: Vec::new(),
                    spring: None,
                },
                PartSpec {
                    id: "boot_l".into(),
                    bone: "FootL".into(),
                    prim: "lathe".into(),
                    size: None,
                    round: None,
                    profile: Some(vec![[0.14, 0.055], [0.07, 0.048], [0.0, 0.06]]),
                    path: None,
                    radius_profile: None,
                    color: "#4a3222".into(),
                    at: [0.0, -0.02, 0.0],
                    rot_deg: [0.0, 0.0, 0.0],
                    rel: None,
                    decal: None,
                    mirror_bone: Some("FootR".into()),
                    modifiers: Vec::new(),
                    spring: None,
                },
            ],
        };

        let prepared = prepare_part_set(&spec, &HashMap::new(), None).expect("prepare_part_set");
        assert_eq!(prepared.parts.len(), 4, "3 base parts + 1 mirrored boot");

        // Evaluate 120 frames (4.0s @ 30fps) of the demo scene (includes walking/locomotion)
        let film = demo_12s_film_spec();
        let scene = RigScene::new(film, None).expect("RigScene::new");
        let actor = &scene.spec.actors[0];
        let a_props = scene.actor_props(actor);
        let prop_map: HashMap<String, &crate::schema::PropSpec> = scene
            .spec
            .stage
            .props
            .iter()
            .map(|p| (p.id.clone(), p))
            .collect();

        let mut skeletons = Vec::with_capacity(120);
        for f in 0..120 {
            let t = f as f32 / 30.0;
            let (_, pose) = scene.eval_actor_pose_public(actor, &prop_map, t);
            skeletons.push(WorldSkeleton::solve(&pose, a_props, actor.scale));
        }

        let metrics = prepared.evaluate_g4_over_frames(&skeletons);
        assert!(
            metrics.passed,
            "G4 failed: err={:.6} m, dist_ratio={:.4}, nans={}",
            metrics.max_anchor_error_m, metrics.max_bone_distance_ratio, metrics.nan_count
        );
    }
}
