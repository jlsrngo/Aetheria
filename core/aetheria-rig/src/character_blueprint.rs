//! Creative Character Blueprint compiler (`"aetheria.character-blueprint/v1"`).
//!
//! Composes 22-bone Humanoid OR Unified Anime Base + dynamic custom skeletal chains (`mirrorX`,
//! spring lag), `SculptSpec` (`tube_lathe`, `extrude`) / `Vector2dSpec` meshes,
//! `AutoWeight` DQS skinning, `ModifierSpec` stack, `PaintSpec` decals, and `WarpOverrideSpec` MLS.

use crate::auto_weight::{compute_auto_skin_weights, skin_mesh_dqs_general, AutoWeightMode};
use crate::character_presets::CharacterStyle;
use crate::custom_skeleton::{compile_custom_chains, CompiledCustomSkeleton, CustomBoneChainSpec};
use crate::decal_paint::{paint_to_rgba, validate_paint_spec, PaintSpec};
use crate::mesh::MeshData;
use crate::mesh_modifiers::{apply_modifiers, validate_modifiers, ModifierSpec};
use crate::part_tree::{
    apply_palette_swap_rgba, apply_palette_swap_rgba_f32, palette_swap_cache_hash,
    resolve_skin_preset_and_swap, validate_part_tree_and_skins, PaletteSwapSpec, SkinPresetSpec,
};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::schema::{derive_cel_shadow, parse_hex_rgba};
use crate::sculpt25d::{
    build_extruded_polygon_mesh, build_revolve_mesh, build_sdf_extrude_mesh,
    build_tube_lathe_along_chain, rest_chain_world_points, SculptSpec,
};
use crate::skeleton::{BoneId, RigProportions, SkeletonPose, WorldSkeleton};
use crate::skin25d::BoneInfluence;
use crate::unified_anime_base::{AnimeMorphSpec, UnifiedAnimeRig};
use crate::vector2d::{build_ribbon_2d_mesh, extrude_contour_plate, generate_shape_contour, Vector2dSpec};
use crate::warp25d::{apply_warp_override_to_mesh, validate_warp_override, WarpOverrideSpec};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const BLUEPRINT_SCHEMA: &str = "aetheria.character-blueprint/v1";
pub const MAX_BLUEPRINT_PARTS: usize = 64;
pub const MAX_BLUEPRINT_TOTAL_VERTS: usize = 24_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlueprintSkeletonSpec {
    #[serde(default = "default_skel_mode")]
    pub mode: String,
    #[serde(default)]
    pub proportions: Option<String>,
    #[serde(default, alias = "customChains", alias = "custom_chains")]
    pub custom_chains: Vec<CustomBoneChainSpec>,
}

fn default_skel_mode() -> String { "humanoid22".to_string() }

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlueprintBaseSpec {
    #[serde(default, alias = "unified_anime")]
    pub unified_anime: Option<bool>,
    #[serde(default)]
    pub morphs: Option<AnimeMorphSpec>,
    /// Base surfaces to suppress because blueprint parts replace them:
    /// `hair`, `shirt`, `pants`, `shoes`. Hidden shirt/pants fall back to skin.
    #[serde(default, alias = "hide_surfaces")]
    pub hide_surfaces: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlueprintSkinSpec {
    #[serde(default)]
    pub bones: Vec<String>,
    #[serde(default, alias = "autoWeight")]
    pub auto_weight: Option<AutoWeightMode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlueprintPartSpec {
    pub id: String,
    #[serde(default)]
    pub geometry: Option<SculptSpec>,
    #[serde(default, alias = "vector2d")]
    pub vector_2d: Option<Vector2dSpec>,
    #[serde(default)]
    pub skin: Option<BlueprintSkinSpec>,
    #[serde(default, alias = "mirrorTo", alias = "mirror_to")]
    pub mirror_to: Option<String>,
    #[serde(default, alias = "mirrorBones", alias = "mirror_bones")]
    pub mirror_bones: HashMap<String, String>,
    #[serde(default)]
    pub modifiers: Vec<ModifierSpec>,
    #[serde(default, alias = "warpOverrides", alias = "warp_overrides")]
    pub warp_overrides: Vec<WarpOverrideSpec>,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default = "default_outline", alias = "outline_width")]
    pub outline_width: f32,
    #[serde(default)]
    pub paint: Option<PaintSpec>,
    #[serde(default, alias = "attach_bone")]
    pub attach_bone: Option<String>,
    #[serde(default)]
    pub offset: Option<[f32; 3]>,
    #[serde(default, alias = "rot_deg")]
    pub rot_deg: Option<[f32; 3]>,
}

fn default_color() -> String { "#F2A65A".to_string() }
fn default_outline() -> f32 { 0.012 }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterBlueprintSpec {
    pub schema: String,
    pub name: String,
    #[serde(default)]
    pub skeleton: BlueprintSkeletonSpec,
    #[serde(default)]
    pub base: Option<BlueprintBaseSpec>,
    #[serde(default)]
    pub parts: Vec<BlueprintPartSpec>,
    #[serde(default, alias = "skin_presets")]
    pub skin_presets: Vec<SkinPresetSpec>,
}

fn fnv1a_u64(s: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn validate_hex_color(hex: &str, ctx: &str) -> Result<[f32; 4], String> {
    let t = hex.trim();
    if !t.starts_with('#') || (t.len() != 7 && t.len() != 9) {
        return Err(format!("[PERIKSA] {ctx}.color='{hex}' harus hex `#RRGGBB` atau `#RRGGBBAA`"));
    }
    Ok(parse_hex_rgba(t, [0.95, 0.65, 0.35, 1.0]))
}

pub fn validate_character_blueprint(spec: &CharacterBlueprintSpec) -> Result<(), String> {
    if spec.schema.trim() != BLUEPRINT_SCHEMA {
        return Err(format!(
            "[PERIKSA] blueprint.schema harus '{}' (dapat '{}')",
            BLUEPRINT_SCHEMA, spec.schema
        ));
    }
    if spec.name.trim().is_empty() {
        return Err("[PERIKSA] blueprint.name wajib diisi".into());
    }
    if spec.parts.len() > MAX_BLUEPRINT_PARTS {
        return Err(format!(
            "[PERIKSA] blueprint.parts melebihi batas {} (dapat {})",
            MAX_BLUEPRINT_PARTS,
            spec.parts.len()
        ));
    }
    if let Some(base) = &spec.base {
        if let Some(morphs) = &base.morphs {
            morphs.validate("blueprint.base.morphs")?;
        }
    }
    let compiled_skel = compile_custom_chains(&spec.skeleton.custom_chains)?;
    let mut seen_ids = HashSet::new();
    for (idx, part) in spec.parts.iter().enumerate() {
        let pctx = format!("blueprint.parts[{}]({})", idx, part.id);
        if part.id.trim().is_empty() || !seen_ids.insert(part.id.clone()) {
            return Err(format!("[PERIKSA] {} id kosong atau duplikat", pctx));
        }
        if part.geometry.is_none() && part.vector_2d.is_none() {
            return Err(format!("[PERIKSA] {} wajib punya `geometry` atau `vector2d`", pctx));
        }
        if let Some(geom) = &part.geometry {
            geom.validate(&pctx)?;
        }
        if let Some(v2) = &part.vector_2d {
            v2.validate(&pctx)?;
        }
        validate_hex_color(&part.color, &pctx)?;
        if !part.outline_width.is_finite() || part.outline_width < 0.0 || part.outline_width > 0.08 {
            return Err(format!("[PERIKSA] {}.outlineWidth harus [0..=0.08]", pctx));
        }
        validate_modifiers(&part.modifiers, &pctx)?;
        for w in &part.warp_overrides {
            validate_warp_override(w, &pctx)?;
        }
        if let Some(paint) = &part.paint {
            validate_paint_spec(paint).map_err(|e| format!("[PERIKSA] {}.paint: {}", pctx, e))?;
        }
        if let Some(skin) = &part.skin {
            for bname in &skin.bones {
                if BoneId::from_name(bname).is_none() && compiled_skel.chain_bone_indices(bname).is_none() {
                    return Err(format!(
                        "[PERIKSA] {}.skin.bones menyebut bone tidak dikenal '{}'",
                        pctx, bname
                    ));
                }
            }
        }
        if let Some(ab) = &part.attach_bone {
            if BoneId::from_name(ab).is_none() {
                return Err(format!("[PERIKSA] {}.attachBone '{}' bukan bone humanoid valid", pctx, ab));
            }
        }
        if let Some(off) = part.offset {
            if !off.iter().all(|v| v.is_finite() && v.abs() <= 5.0) {
                return Err(format!("[PERIKSA] {}.offset harus finite dengan |v| <= 5.0", pctx));
            }
        }
        if let Some(rot) = part.rot_deg {
            if !rot.iter().all(|v| v.is_finite() && v.abs() <= 360.0) {
                return Err(format!("[PERIKSA] {}.rotDeg harus finite dengan |deg| <= 360.0", pctx));
            }
        }
    }
    validate_part_tree_and_skins(&[], &[], &[], &spec.skin_presets)?;
    Ok(())
}

#[derive(Debug, Clone)]
struct CompiledPart {
    id: String,
    rest_mesh: MeshData,
    weights: Vec<Vec<BoneInfluence>>,
    warp_overrides: Vec<WarpOverrideSpec>,
    color: [f32; 4],
    outline_width: f32,
    tex_opt: Option<(u64, u32, u32, Vec<u8>)>,
}

#[derive(Debug, Clone)]
pub struct CompiledBlueprint {
    pub name: String,
    pub vertex_count: usize,
    pub triangle_count: usize,
    custom_skeleton: CompiledCustomSkeleton,
    rest_mats: Vec<Mat4>,
    unified_base: Option<UnifiedAnimeRig>,
    /// `[shirt, pants, hair, shoes]` base surfaces replaced by blueprint parts.
    hide_base: [bool; 4],
    parts: Vec<CompiledPart>,
    pub skin_presets: Vec<SkinPresetSpec>,
}

fn mirror_mesh_x(mesh: &MeshData) -> MeshData {
    let mut vertices = mesh.vertices.clone();
    for v in &mut vertices {
        v.pos[0] = -v.pos[0];
        v.normal[0] = -v.normal[0];
        v.smooth_normal[0] = -v.smooth_normal[0];
    }
    let mut indices = Vec::with_capacity(mesh.indices.len());
    for tri in mesh.indices.chunks_exact(3) {
        indices.extend_from_slice(&[tri[0], tri[2], tri[1]]);
    }
    MeshData { vertices, indices }
}

fn resolve_standard_tube_chain(
    start: BoneId,
    skin_opt: Option<&BlueprintSkinSpec>,
    pctx: &str,
) -> Result<Vec<BoneId>, String> {
    if let Some(skin) = skin_opt {
        let explicit: Vec<BoneId> = skin
            .bones
            .iter()
            .filter_map(|b| BoneId::from_name(b))
            .collect();
        if explicit.len() >= 2 {
            return Ok(explicit);
        }
    }
    let auto: Vec<BoneId> = match start {
        BoneId::ThighL => vec![BoneId::ThighL, BoneId::ShinL, BoneId::FootL],
        BoneId::ThighR => vec![BoneId::ThighR, BoneId::ShinR, BoneId::FootR],
        BoneId::ShinL => vec![BoneId::ShinL, BoneId::FootL, BoneId::ToeL],
        BoneId::ShinR => vec![BoneId::ShinR, BoneId::FootR, BoneId::ToeR],
        BoneId::FootL => vec![BoneId::FootL, BoneId::ToeL],
        BoneId::FootR => vec![BoneId::FootR, BoneId::ToeR],
        BoneId::ClavicleL => vec![BoneId::ClavicleL, BoneId::UpperArmL, BoneId::ForeArmL, BoneId::HandL],
        BoneId::ClavicleR => vec![BoneId::ClavicleR, BoneId::UpperArmR, BoneId::ForeArmR, BoneId::HandR],
        BoneId::UpperArmL => vec![BoneId::UpperArmL, BoneId::ForeArmL, BoneId::HandL],
        BoneId::UpperArmR => vec![BoneId::UpperArmR, BoneId::ForeArmR, BoneId::HandR],
        BoneId::ForeArmL => vec![BoneId::ForeArmL, BoneId::HandL],
        BoneId::ForeArmR => vec![BoneId::ForeArmR, BoneId::HandR],
        BoneId::Pelvis => vec![BoneId::Pelvis, BoneId::SpineLower, BoneId::SpineUpper, BoneId::Neck, BoneId::Head],
        BoneId::SpineLower => vec![BoneId::SpineLower, BoneId::SpineUpper, BoneId::Neck, BoneId::Head],
        BoneId::SpineUpper => vec![BoneId::SpineUpper, BoneId::Neck, BoneId::Head],
        BoneId::Neck => vec![BoneId::Neck, BoneId::Head],
        _ => Vec::new(),
    };
    if auto.len() >= 2 {
        Ok(auto)
    } else {
        Err(format!(
            "[PERIKSA] {}.geometry.chain='{}' tidak ditemukan di customChains dan bone leaf standar perlu >= 2 tulang di skin.bones",
            pctx,
            start.name()
        ))
    }
}

fn resolve_bone_indices(
    bones: &[String],
    skel_compiled: &CompiledCustomSkeleton,
    default_bone: Option<&str>,
) -> Vec<usize> {
    let mut out = Vec::new();
    for b in bones {
        if let Some(bid) = BoneId::from_name(b) {
            out.push(bid.idx());
        } else if let Some(chain) = skel_compiled.chain_bone_indices(b) {
            out.extend(chain);
        }
    }
    if out.is_empty() {
        if let Some(db) = default_bone.and_then(BoneId::from_name) {
            out.push(db.idx());
        } else {
            out.push(BoneId::Head.idx());
        }
    }
    out
}

/// Base surfaces replaced by blueprint parts, indexed `[shirt, pants, hair, shoes]`.
/// Explicit `base.hideSurfaces` wins; otherwise part ids are matched by category keyword.
fn detect_hidden_base(spec: &CharacterBlueprintSpec) -> [bool; 4] {
    let mut h = [false; 4];
    if let Some(b) = &spec.base {
        for s in &b.hide_surfaces {
            match s.to_ascii_lowercase().as_str() {
                "shirt" | "top" | "jacket" => h[0] = true,
                "pants" | "shorts" | "jeans" | "skirt" => h[1] = true,
                "hair" | "cap" | "hat" => h[2] = true,
                "shoes" | "boots" | "boot" => h[3] = true,
                _ => {}
            }
        }
    }
    for p in &spec.parts {
        let id = p.id.to_ascii_lowercase();
        if ["hair", "cap", "hat", "bob", "pigtail", "twintail"].iter().any(|k| id.contains(k)) {
            h[2] = true;
        }
        if ["jacket", "shirt", "top", "vest", "coat"].iter().any(|k| id.contains(k)) {
            h[0] = true;
        }
        if ["shorts", "pants", "jeans", "skirt"].iter().any(|k| id.contains(k)) {
            h[1] = true;
        }
        if ["boot", "shoe", "sneaker"].iter().any(|k| id.contains(k)) {
            h[3] = true;
        }
    }
    h
}

impl CompiledBlueprint {
    pub fn has_unified_base(&self) -> bool {
        self.unified_base.is_some()
    }

    pub fn compile(spec: &CharacterBlueprintSpec, actor_id: &str) -> Result<Self, String> {
        validate_character_blueprint(spec)?;
        let props = RigProportions::for_preset(&spec.name, spec.skeleton.proportions.as_deref());
        let rest = WorldSkeleton::solve(&SkeletonPose::default(), props, 1.0);
        let custom_skeleton = compile_custom_chains(&spec.skeleton.custom_chains)?;
        let (rest_mats, all_segs) = custom_skeleton.evaluate_world_matrices(&rest, 0.0);

        let mut parts = Vec::new();
        let mut total_verts = 0usize;

        for (idx, part) in spec.parts.iter().enumerate() {
            let pctx = format!("blueprint.parts[{}]({})", idx, part.id);
            let color = validate_hex_color(&part.color, &pctx)?;
            let mut standard_tube_ids: Option<Vec<BoneId>> = None;
            let mut rest_mesh = if let Some(geom) = &part.geometry {
                match geom.kind.trim().to_ascii_lowercase().as_str() {
                    "tube_lathe" | "tubelathe" => {
                        let chain_name = geom.chain.as_deref().unwrap_or("");
                        if let Some(range) = custom_skeleton.chain_ranges.get(chain_name).copied() {
                            let chain_bones: Vec<_> = custom_skeleton.bones[range.0..range.0 + range.1].iter().collect();
                            let attach_bone = chain_bones.first().and_then(|b| b.parent_base_bone).unwrap_or(BoneId::Head);
                            let pts = rest_chain_world_points(
                                &chain_bones,
                                rest.bone_pos(attach_bone),
                                rest.bone_rot(attach_bone),
                                rest.scale,
                            );
                            build_tube_lathe_along_chain(&pts, &geom.profile_width, geom.radial_segments)?
                        } else if let Some(start_bid) = BoneId::from_name(chain_name) {
                            let chain_ids = resolve_standard_tube_chain(start_bid, part.skin.as_ref(), &pctx)?;
                            let pts: Vec<Vec3> = chain_ids.iter().map(|&bid| rest.bone_pos(bid)).collect();
                            standard_tube_ids = Some(chain_ids);
                            build_tube_lathe_along_chain(&pts, &geom.profile_width, geom.radial_segments)?
                        } else {
                            return Err(format!(
                                "[PERIKSA] {}.geometry.chain='{}' tidak ditemukan di customChains maupun tulang standar humanoid22",
                                pctx, chain_name
                            ));
                        }
                    }
                    "revolve" => build_revolve_mesh(&geom.points, geom.radial_segments)?,
                    "sdf_extrude" | "sdfextrude" => build_sdf_extrude_mesh(
                        &geom.points,
                        geom.depth,
                        geom.voxel_size,
                        geom.smooth_passes.unwrap_or(2),
                    )?,
                    _ => build_extruded_polygon_mesh(&geom.points, geom.depth)?,
                }
            } else if let Some(v2) = &part.vector_2d {
                let s = v2.shape.trim().to_ascii_lowercase();
                if matches!(s.as_str(), "freehand" | "ribbon" | "ribbon_2d") {
                    build_ribbon_2d_mesh(&v2.stroke_points, v2.width, v2.smooth)?
                } else {
                    let contour = generate_shape_contour(&v2.shape, v2.size)?;
                    extrude_contour_plate(&contour, v2.width.clamp(0.005, 0.4) * 0.5)
                }
            } else {
                unreachable!("validated above")
            };

            let bone_indices = if part.skin.as_ref().is_some_and(|s| !s.bones.is_empty()) {
                resolve_bone_indices(
                    &part.skin.as_ref().expect("checked").bones,
                    &custom_skeleton,
                    part.attach_bone.as_deref(),
                )
            } else if let Some(ref std_ids) = standard_tube_ids {
                std_ids.iter().map(|b| b.idx()).collect()
            } else {
                resolve_bone_indices(&[], &custom_skeleton, part.attach_bone.as_deref())
            };

            let is_tube = part
                .geometry
                .as_ref()
                .is_some_and(|g| matches!(g.kind.trim().to_ascii_lowercase().as_str(), "tube_lathe" | "tubelathe"));
            // Head-attached props (cap/hair shells/face patches) are authored against the
            // base head radius; scale them with `headRatio` so they are not buried in a big head.
            let head_scale = if !is_tube
                && part
                    .attach_bone
                    .as_deref()
                    .is_some_and(|b| b.eq_ignore_ascii_case("head"))
            {
                let ratio = spec
                    .base
                    .as_ref()
                    .and_then(|b| b.morphs.as_ref())
                    .map(|m| m.head_ratio)
                    .unwrap_or(1.0);
                props.head_radius / 0.145 * ratio
            } else {
                1.0
            };
            if (head_scale - 1.0).abs() > 1e-4 {
                for v in &mut rest_mesh.vertices {
                    v.pos[0] *= head_scale;
                    v.pos[1] *= head_scale;
                    v.pos[2] *= head_scale;
                }
            }
            if !part.modifiers.is_empty() {
                apply_modifiers(&mut rest_mesh, &part.modifiers, &part.id)?;
            }
            if !is_tube {
                if let Some([rx, ry, rz]) = part.rot_deg {
                    let q = Quat::from_euler(glam::EulerRot::YXZ, ry.to_radians(), rx.to_radians(), rz.to_radians());
                    for v in &mut rest_mesh.vertices {
                        let p = q * Vec3::from_array(v.pos);
                        let n = q * Vec3::from_array(v.normal);
                        let sn = q * Vec3::from_array(v.smooth_normal);
                        v.pos = p.to_array();
                        v.normal = n.to_array();
                        v.smooth_normal = sn.to_array();
                    }
                }
                let local_off = Vec3::from_array(part.offset.unwrap_or([0.0, 0.0, 0.0])) * head_scale;
                if let Some(ab) = part.attach_bone.as_deref().and_then(BoneId::from_name) {
                    let total_off = rest.bone_pos(ab) + rest.bone_rot(ab) * local_off;
                    for v in &mut rest_mesh.vertices {
                        v.pos[0] += total_off.x;
                        v.pos[1] += total_off.y;
                        v.pos[2] += total_off.z;
                    }
                } else if part.offset.is_some() {
                    for v in &mut rest_mesh.vertices {
                        v.pos[0] += local_off.x;
                        v.pos[1] += local_off.y;
                        v.pos[2] += local_off.z;
                    }
                }
            }

            let tex_opt = if let Some(paint) = &part.paint {
                let rgba = paint_to_rgba(paint)?;
                let key = fnv1a_u64(&format!("bp-tex:{}:{}", spec.name, part.id));
                Some((key, paint.size[0], paint.size[1], rgba))
            } else {
                None
            };

            let mode = part.skin.as_ref().and_then(|s| s.auto_weight).unwrap_or(AutoWeightMode::Heat);
            let weights = compute_auto_skin_weights(&rest_mesh.vertices, &all_segs, &bone_indices, mode);

            total_verts += rest_mesh.vertices.len();
            if total_verts > MAX_BLUEPRINT_TOTAL_VERTS {
                return Err(format!(
                    "[PERIKSA] Total vertex blueprint ({}) melebihi batas {}",
                    total_verts, MAX_BLUEPRINT_TOTAL_VERTS
                ));
            }

            parts.push(CompiledPart {
                id: part.id.clone(),
                rest_mesh: rest_mesh.clone(),
                weights,
                warp_overrides: part.warp_overrides.clone(),
                color,
                outline_width: part.outline_width,
                tex_opt: tex_opt.clone(),
            });

            if let Some(mirror_id) = &part.mirror_to {
                let mir_bones_vec: Vec<String> = part
                    .skin
                    .as_ref()
                    .map(|s| {
                        s.bones
                            .iter()
                            .map(|b| part.mirror_bones.get(b).cloned().unwrap_or_else(|| b.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                let mir_indices = resolve_bone_indices(&mir_bones_vec, &custom_skeleton, part.attach_bone.as_deref());
                let mir_mesh = mirror_mesh_x(&rest_mesh);
                let mir_w = compute_auto_skin_weights(&mir_mesh.vertices, &all_segs, &mir_indices, mode);
                total_verts += mir_mesh.vertices.len();
                if total_verts > MAX_BLUEPRINT_TOTAL_VERTS {
                    return Err(format!(
                        "[PERIKSA] Total vertex blueprint (termasuk mirror '{}') melebihi batas {}",
                        mirror_id, MAX_BLUEPRINT_TOTAL_VERTS
                    ));
                }
                parts.push(CompiledPart {
                    id: mirror_id.clone(),
                    rest_mesh: mir_mesh,
                    weights: mir_w,
                    warp_overrides: part.warp_overrides.clone(),
                    color,
                    outline_width: part.outline_width,
                    tex_opt,
                });
            }
        }

        let unified_base = match &spec.base {
            Some(b) if b.unified_anime == Some(true) => {
                let morphs = b.morphs.clone().unwrap_or_default();
                Some(UnifiedAnimeRig::build(actor_id, props, &morphs))
            }
            _ => None,
        };
        let hide_base = detect_hidden_base(spec);
        let triangle_count = parts.iter().map(|p| p.rest_mesh.indices.len() / 3).sum();
        Ok(Self {
            name: spec.name.clone(),
            vertex_count: total_verts,
            triangle_count,
            custom_skeleton,
            rest_mats,
            unified_base,
            hide_base,
            parts,
            skin_presets: spec.skin_presets.clone(),
        })
    }

    pub fn emit_draw_items(
        &self,
        actor_id: &str,
        skel: &WorldSkeleton,
        t_sec: f32,
        style: Option<&CharacterStyle>,
        renderer: &mut RigRenderer,
        out: &mut Vec<DrawItem>,
    ) {
        self.emit_draw_items_with_skin(actor_id, skel, t_sec, style, None, None, renderer, out);
    }

    /// Evaluates skinned part meshes in world space without GPU upload (for T7 color checks & T8 deformation QA).
    pub fn evaluate_deformed_parts<'a>(
        &'a self,
        skel: &WorldSkeleton,
        t_sec: f32,
    ) -> Vec<(&'a str, &'a MeshData, MeshData, [f32; 4])> {
        let (posed_mats, _) = self.custom_skeleton.evaluate_world_matrices(skel, t_sec);
        self.parts
            .iter()
            .map(|part| {
                let mut work_mesh = part.rest_mesh.clone();
                for warp in &part.warp_overrides {
                    apply_warp_override_to_mesh(&mut work_mesh, warp, t_sec);
                }
                let deformed =
                    skin_mesh_dqs_general(&work_mesh, &part.weights, &self.rest_mats, &posed_mats);
                (part.id.as_str(), &part.rest_mesh, deformed, part.color)
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn emit_draw_items_with_skin(
        &self,
        actor_id: &str,
        skel: &WorldSkeleton,
        t_sec: f32,
        style: Option<&CharacterStyle>,
        skin_preset: Option<&str>,
        palette_swap: Option<&PaletteSwapSpec>,
        renderer: &mut RigRenderer,
        out: &mut Vec<DrawItem>,
    ) {
        if let (Some(base), Some(st)) = (&self.unified_base, style) {
            base.emit_draw_items(actor_id, skel, st, self.hide_base, renderer, out);
        }
        let (_, merged_swap) =
            resolve_skin_preset_and_swap(&[], &self.skin_presets, skin_preset, palette_swap);
        let swap_active = !merged_swap.entries.is_empty();
        let swap_hash = palette_swap_cache_hash(swap_active.then_some(&merged_swap));
        let (posed_mats, _) = self.custom_skeleton.evaluate_world_matrices(skel, t_sec);

        for part in &self.parts {
            let mut work_mesh = part.rest_mesh.clone();
            for warp in &part.warp_overrides {
                apply_warp_override_to_mesh(&mut work_mesh, warp, t_sec);
            }
            let deformed = skin_mesh_dqs_general(&work_mesh, &part.weights, &self.rest_mats, &posed_mats);
            let mesh_key = fnv1a_u64(&format!("bp-mesh:{}:{}:{}", self.name, actor_id, part.id));
            renderer.upload_mesh(mesh_key, &deformed);

            let tex_key = if let Some((k, w, h, rgba)) = &part.tex_opt {
                let effective_k = if swap_hash != 0 { *k ^ swap_hash } else { *k };
                if !renderer.has_texture(effective_k) {
                    if swap_active {
                        let mut swapped = rgba.clone();
                        apply_palette_swap_rgba(&mut swapped, &merged_swap);
                        renderer.upload_rgba_texture(effective_k, *w, *h, &swapped);
                    } else {
                        renderer.upload_rgba_texture(effective_k, *w, *h, rgba);
                    }
                }
                Some(effective_k)
            } else {
                None
            };
            let base_c = if swap_active {
                apply_palette_swap_rgba_f32(part.color, &merged_swap)
            } else {
                part.color
            };
            let kind = if tex_key.is_some() { DrawKind::MToon } else { DrawKind::Toon };
            out.push(DrawItem {
                mesh_key,
                model: Mat4::IDENTITY,
                base_color: base_c,
                shadow_color: derive_cel_shadow(base_c),
                outline_color: [0.12, 0.11, 0.14, 1.0],
                outline_width: part.outline_width,
                rim_strength: 0.48,
                fog_strength: 0.15,
                texture_key: tex_key,
                kind,
                ..Default::default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample_fox_chibi_blueprint() -> CharacterBlueprintSpec {
        serde_json::from_value(serde_json::json!({
            "schema": "aetheria.character-blueprint/v1",
            "name": "fox_chibi",
            "skeleton": {
                "mode": "humanoid22",
                "proportions": "chibi",
                "customChains": [
                    { "name": "tail", "attach": "Pelvis", "offset": [0, 0.05, -0.10], "dir": [0, 0.3, -1.0], "segments": 4, "length": 0.65, "spring": "fluffy" },
                    { "name": "ear_L", "attach": "Head", "offset": [-0.11, 0.16, 0], "dir": [-0.35, 1.0, 0], "segments": 2, "length": 0.22, "spring": "bouncy", "mirrorX": "ear_R" }
                ]
            },
            "base": {
                "unifiedAnime": true,
                "morphs": { "headRatio": 1.15, "cheekFullness": 0.35, "chinSharpness": 0.5 }
            },
            "parts": [
                {
                    "id": "fox_tail",
                    "geometry": { "type": "tubeLathe", "chain": "tail", "radii": [0.05, 0.12, 0.14, 0.02], "radialSegments": 12 },
                    "skin": { "bones": ["tail"], "autoWeight": "heat" },
                    "color": "#F2A65A",
                    "outlineWidth": 0.015
                },
                {
                    "id": "fox_ear_L",
                    "geometry": { "type": "tubeLathe", "chain": "ear_L", "radii": [0.06, 0.03, 0.005], "radialSegments": 10 },
                    "skin": { "bones": ["ear_L"], "autoWeight": "heat" },
                    "mirrorTo": "fox_ear_R",
                    "mirrorBones": { "ear_L": "ear_R" },
                    "color": "#E67E22"
                }
            ]
        })).expect("valid fox_chibi json")
    }

    #[test]
    fn blueprint_parts_suppress_matching_base_surfaces() {
        let fox = sample_fox_chibi_blueprint();
        assert_eq!(detect_hidden_base(&fox), [false, false, false, false]);

        let mut spec = fox;
        spec.parts.push(serde_json::from_value(serde_json::json!({
            "id": "jacket_torso",
            "geometry": { "type": "revolve", "points": [[0.0, 0.0], [0.1, 0.2]], "radialSegments": 10 },
            "color": "#d73f4e"
        })).unwrap());
        spec.parts.push(serde_json::from_value(serde_json::json!({
            "id": "cap_crown",
            "geometry": { "type": "revolve", "points": [[0.0, 0.0], [0.1, 0.2]], "radialSegments": 10 },
            "color": "#222222"
        })).unwrap());
        spec.base.as_mut().unwrap().hide_surfaces = vec!["boots".into()];
        assert_eq!(detect_hidden_base(&spec), [true, false, true, true]);
    }

    #[test]
    fn blueprint_compiles_mirrors_deforms_and_rejects_bad_inputs() {
        let bp = sample_fox_chibi_blueprint();
        let compiled = CompiledBlueprint::compile(&bp, "fuxy").expect("compile");
        assert_eq!(compiled.parts.len(), 3);

        let mut bad = bp.clone();
        bad.parts[0].skin.as_mut().unwrap().bones = vec!["nonexistent_bone".into()];
        assert!(CompiledBlueprint::compile(&bad, "x").unwrap_err().contains("[PERIKSA]"));
    }

    #[test]
    fn blueprint_supports_standard_bone_tube_lathe_and_attach_offset_rot_deg() {
        let bp: CharacterBlueprintSpec = serde_json::from_value(serde_json::json!({
            "schema": "aetheria.character-blueprint/v1",
            "name": "leg_and_basket",
            "base": { "unifiedAnime": false },
            "parts": [
                {
                    "id": "balloon_pant_L",
                    "geometry": { "kind": "tube_lathe", "chain": "ThighL", "profileWidth": [0.10, 0.16, 0.06], "radialSegments": 12 },
                    "skin": { "bones": ["ThighL", "ShinL", "FootL"] },
                    "color": "#3a475c"
                },
                {
                    "id": "basket_hip",
                    "geometry": { "kind": "revolve", "points": [[0.08, 0.0], [0.12, 0.14], [0.06, 0.22]], "radialSegments": 12 },
                    "attachBone": "Pelvis",
                    "offset": [0.22, -0.05, 0.04],
                    "rotDeg": [0.0, 90.0, 0.0],
                    "color": "#b07c56"
                }
            ]
        })).expect("valid leg_and_basket json");
        let compiled = CompiledBlueprint::compile(&bp, "test_leg").expect("compile");
        assert_eq!(compiled.parts.len(), 2);

        let rest = WorldSkeleton::solve(&SkeletonPose::default(), RigProportions::for_preset("leg_and_basket", None), 1.0);
        let pelvis = rest.bone_pos(BoneId::Pelvis);
        let basket = &compiled.parts[1];
        let avg_pos = basket.rest_mesh.vertices.iter().fold(Vec3::ZERO, |acc, v| acc + Vec3::from_array(v.pos))
            / (basket.rest_mesh.vertices.len() as f32);
        assert!(
            (avg_pos.x - (pelvis.x + 0.22)).abs() < 0.05,
            "expected basket X shifted to ~{}, got {}",
            pelvis.x + 0.22,
            avg_pos.x
        );

        let mut bad_offset = bp.clone();
        bad_offset.parts[1].offset = Some([9.0, 0.0, 0.0]);
        assert!(CompiledBlueprint::compile(&bad_offset, "x").unwrap_err().contains("[PERIKSA]"));

        let mut bad_leaf = bp.clone();
        bad_leaf.parts[0].geometry.as_mut().unwrap().chain = Some("ToeL".into());
        bad_leaf.parts[0].skin = None;
        assert!(CompiledBlueprint::compile(&bad_leaf, "x").unwrap_err().contains("[PERIKSA]"));
    }

    #[test]
    fn blueprint_supports_sdf_extrude_with_smooth_passes() {
        let bp_json = serde_json::json!({
            "schema": "aetheria.character-blueprint/v1",
            "name": "sdf_prop_test",
            "skeleton": { "mode": "humanoid22", "proportions": "anime" },
            "base": { "unifiedAnime": true, "hideSurfaces": ["hair", "shirt", "pants", "shoes"] },
            "parts": [
                {
                    "id": "visor",
                    "geometry": {
                        "type": "sdfExtrude",
                        "points": [[-0.09, -0.02], [0.09, -0.02], [0.08, 0.08], [-0.08, 0.08]],
                        "depth": 0.03,
                        "voxelSize": 0.015,
                        "smoothPasses": 2
                    },
                    "attachBone": "Head",
                    "offset": [0.0, 0.16, 0.10],
                    "skin": { "bones": ["Head"], "autoWeight": "heat" },
                    "color": "#2b252a"
                }
            ]
        });
        let bp: CharacterBlueprintSpec = serde_json::from_value(bp_json).expect("parse sdfExtrude bp");
        let compiled = CompiledBlueprint::compile(&bp, "sdf_actor").expect("compile sdfExtrude");
        assert!(compiled.vertex_count > 12, "SDF Surface Nets must emit smooth mesh");
        assert_eq!(compiled.parts.len(), 1);
    }
}
