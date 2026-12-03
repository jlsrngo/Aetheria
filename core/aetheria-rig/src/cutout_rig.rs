//! 2.5D Cut-Out Puppet Rig contract (`cutout-rig.json`), anatomical bone-fit & pivot defaults,
//! and multi-layer GPU draw-item emitter (`CutoutPart`) with DQS skinning (`skin25d.rs`) and
//! GreasePencil-inspired layer attributes (`source/blender/blenkernel/intern/grease_pencil.cc`).

use crate::animation_state::EvaluatedClipExtras;
use crate::camera::Camera3D;
use crate::character::{MESH_GROUND_QUAD, MESH_QUAD_25D};
use crate::cutout_slice::CutoutSliceManifest;
use crate::part_tree::{
    apply_palette_swap_rgba, eval_part_tree_world, palette_swap_cache_hash,
    resolve_skin_preset_and_swap, validate_part_tree_and_skins, CutoutSkinSpec, PaletteSwapSpec,
    PartTreeNodeSpec, SkinPresetSpec,
};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::skeleton::{BoneId, RigProportions, WorldSkeleton};
use crate::skin25d::{
    apply_2d_vertex_deform, build_skinned_attachment_mesh_with_pivot,
    build_transformed_quad_grid_mesh, camera_facing_billboard_rot,
    clip_mesh_by_convex_polygon_with_mode, make_25d_card_draw_item, CutoutClipPolygonSpec,
};
use glam::{Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

fn default_one() -> f32 {
    1.0
}
fn default_white_rgb() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}
fn default_proportions() -> String {
    "anime".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutoutRigSpec {
    pub schema: String,
    pub name: String,
    #[serde(default = "default_proportions")]
    pub proportions: String,
    pub views: CutoutViewsSpec,
    #[serde(default, alias = "part_tree")]
    pub part_tree: Vec<PartTreeNodeSpec>,
    #[serde(default)]
    pub skins: Vec<CutoutSkinSpec>,
    #[serde(default, alias = "skin_presets")]
    pub skin_presets: Vec<SkinPresetSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutoutViewsSpec {
    #[serde(default)]
    pub front: Vec<CutoutPartSpec>,
    #[serde(default, alias = "threeQuarter")]
    pub three_quarter: Vec<CutoutPartSpec>,
    #[serde(default)]
    pub side: Vec<CutoutPartSpec>,
    #[serde(default, alias = "threeQuarterBack")]
    pub three_quarter_back: Vec<CutoutPartSpec>,
    #[serde(default)]
    pub back: Vec<CutoutPartSpec>,
}

impl CutoutViewsSpec {
    pub fn all_parts(&self) -> impl Iterator<Item = &CutoutPartSpec> {
        self.front
            .iter()
            .chain(self.three_quarter.iter())
            .chain(self.side.iter())
            .chain(self.three_quarter_back.iter())
            .chain(self.back.iter())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutoutPartSpec {
    pub id: String,
    #[serde(default)]
    pub slot: Option<String>,
    /// Relative path from the `cutout-rig.json` directory (e.g. `parts/part_01.png`).
    pub image: String,
    /// Optional normalized atlas rectangle `[x, y, width, height]` with top-left origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atlas_uv: Option<[f32; 4]>,
    /// Original part dimensions, used for auto-fit when `image` points at an atlas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_size: Option<[u32; 2]>,
    /// Target skeleton bone (`Head`, `SpineUpper`, `UpperArmL`, `ForeArmL`, `ThighL`, `ShinL`, `FootL`, ...).
    pub target: String,
    /// Normalized image UV pivot `[u, v]` (`[0,0]`=top-left, `[1,1]`=bottom-right) pinned to bone origin.
    #[serde(default)]
    pub pivot: Option<[f32; 2]>,
    /// Auto-fit scale multiplier on top of bone-length proportions (default `1.0`).
    #[serde(default = "default_one")]
    pub scale: f32,
    /// Optional explicit world `[width_m, height_m]` overriding `auto_fit_part_size`.
    #[serde(default)]
    pub size: Option<[f32; 2]>,
    /// Local bone-space fine offset `[x, y, z]` in meters.
    #[serde(default)]
    pub offset: [f32; 3],
    /// Extra 2D Z-roll in degrees.
    #[serde(default)]
    pub rotation_deg: f32,
    /// Layer stack order (smaller = back, larger = front; matches Blender `GreasePencil::Layer` order).
    #[serde(default)]
    pub z_order: Option<i32>,
    /// Layer opacity multiplier `0.0..=1.0`.
    #[serde(default = "default_one")]
    pub opacity: f32,
    /// Layer RGB tint multiplier.
    #[serde(default = "default_white_rgb")]
    pub tint: [f32; 3],
    /// Horizontal mirror flip (useful for symmetrical limb reuse).
    #[serde(default)]
    pub mirror_x: bool,
    /// If true, billboards card toward camera rather than rotating in bone plane.
    #[serde(default)]
    pub billboard: bool,
    /// Optional 2+ bone chain (`["UpperArmL", "ForeArmL"]`) bent smoothly with DQS (`skin25d.rs`).
    #[serde(default)]
    pub skin_bones: Vec<String>,
    /// Optional GreasePencil-style clipping mask layer reference (`mask_layer`).
    #[serde(default, alias = "mask_layer")]
    pub mask_layer: Option<String>,
    /// Optional geometric convex polygon clip cutting triangles cleanly in `"uv"` or `"world_xy"` space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_polygon: Option<CutoutClipPolygonSpec>,
}

/// Optional rich binding entry passed to `bind_cutout_rig` (or derived from simple `"1": "Head"` pairs).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutoutBindInput {
    /// Piece reference: `"1"`, `"part_01"`, or relative path `"parts/part_01.png"`.
    pub part: String,
    pub target: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub pivot: Option<[f32; 2]>,
    #[serde(default)]
    pub scale: Option<f32>,
    #[serde(default)]
    pub size: Option<[f32; 2]>,
    #[serde(default)]
    pub offset: Option<[f32; 3]>,
    #[serde(default)]
    pub rotation_deg: Option<f32>,
    #[serde(default)]
    pub z_order: Option<i32>,
    #[serde(default)]
    pub opacity: Option<f32>,
    #[serde(default)]
    pub tint: Option<[f32; 3]>,
    #[serde(default)]
    pub mirror_x: Option<bool>,
    #[serde(default)]
    pub billboard: Option<bool>,
    #[serde(default)]
    pub skin_bones: Vec<String>,
    #[serde(default, alias = "mask_layer")]
    pub mask_layer: Option<String>,
}

/// Default anatomical UV pivot `[u, v]` in `[0..1]` (`0,0`=top-left) so limbs hinge at true joints.
pub fn default_pivot_for_bone(bone: BoneId) -> [f32; 2] {
    match bone {
        BoneId::Head => [0.5, 0.86],
        BoneId::Neck => [0.5, 0.86],
        BoneId::SpineUpper => [0.5, 0.48],
        BoneId::SpineLower | BoneId::Pelvis => [0.5, 0.50],
        BoneId::ClavicleL | BoneId::ClavicleR => [0.5, 0.50],
        BoneId::UpperArmL | BoneId::UpperArmR => [0.5, 0.14],
        BoneId::ForeArmL | BoneId::ForeArmR => [0.5, 0.14],
        BoneId::HandL | BoneId::HandR => [0.5, 0.22],
        BoneId::ThighL | BoneId::ThighR => [0.5, 0.14],
        BoneId::ShinL | BoneId::ShinR => [0.5, 0.14],
        // Foot anchor sits at `ankle_height` (~0.068m); pv=0.65 places sole right on Y=0 floor!
        BoneId::FootL | BoneId::FootR | BoneId::ToeL | BoneId::ToeR => [0.5, 0.65],
        BoneId::Root => [0.5, 0.50],
    }
}

/// Default anatomical back-to-front layer order (low = back, high = front).
pub fn default_z_order_for_bone(bone: BoneId) -> i32 {
    match bone {
        BoneId::Root | BoneId::Pelvis => 16,
        BoneId::ThighL | BoneId::ThighR => 18,
        BoneId::ShinL | BoneId::ShinR => 20,
        BoneId::SpineLower => 23,
        BoneId::SpineUpper => 25,
        BoneId::FootL | BoneId::FootR | BoneId::ToeL | BoneId::ToeR => 28,
        BoneId::Neck => 30,
        BoneId::Head => 32,
        BoneId::ClavicleL | BoneId::ClavicleR | BoneId::UpperArmL | BoneId::UpperArmR => 36,
        BoneId::ForeArmL | BoneId::ForeArmR | BoneId::HandL | BoneId::HandR => 40,
    }
}

/// Computes unscaled world `[width_m, height_m]` fitting the PNG aspect ratio to `RigProportions`.
pub fn auto_fit_part_size(
    bone: BoneId,
    tex_w: u32,
    tex_h: u32,
    skin_bones: &[BoneId],
    props: &RigProportions,
    scale_mult: f32,
) -> [f32; 2] {
    let aspect = (tex_w.max(1) as f32 / tex_h.max(1) as f32).clamp(0.15, 6.0);
    let m = scale_mult.clamp(0.1, 4.0);
    let base_h = if skin_bones.len() >= 2
        && (skin_bones.contains(&BoneId::ForeArmL) || skin_bones.contains(&BoneId::ForeArmR))
    {
        (props.upper_arm_len + props.fore_arm_len + 0.11) * 1.10
    } else if skin_bones.len() >= 2
        && (skin_bones.contains(&BoneId::ShinL) || skin_bones.contains(&BoneId::ShinR))
    {
        (props.thigh_len + props.shin_len) * 1.18
    } else if skin_bones.len() >= 2 && skin_bones.contains(&BoneId::Pelvis) {
        (props.spine_lower_len + props.spine_upper_len + 0.04) * 1.28
    } else {
        match bone {
            BoneId::Head => props.head_radius * 2.45,
            BoneId::Neck => props.neck_len * 1.85,
            BoneId::SpineUpper => (props.spine_lower_len + props.spine_upper_len + 0.04) * 1.28,
            BoneId::SpineLower => props.spine_lower_len * 1.45,
            BoneId::Pelvis => props.hip_half_width * 2.6,
            BoneId::UpperArmL | BoneId::UpperArmR => props.upper_arm_len * 1.24,
            BoneId::ForeArmL | BoneId::ForeArmR => (props.fore_arm_len + 0.09) * 1.18,
            BoneId::HandL | BoneId::HandR => 0.16,
            BoneId::ThighL | BoneId::ThighR => props.thigh_len * 1.25,
            BoneId::ShinL | BoneId::ShinR => props.shin_len * 1.24,
            BoneId::FootL | BoneId::FootR | BoneId::ToeL | BoneId::ToeR => {
                (props.ankle_height / 0.35).max(props.foot_len * 0.95)
            }
            BoneId::ClavicleL | BoneId::ClavicleR => props.shoulder_half_width * 1.2,
            BoneId::Root => 0.35,
        }
    };
    let h = base_h * m;
    [h * aspect, h]
}

fn resolve_part_entry<'a>(
    part_ref: &str,
    slices: Option<&'a CutoutSliceManifest>,
) -> (String, String) {
    let trimmed = part_ref.trim();
    if let Some(man) = slices {
        let num_str = trimmed.strip_prefix('#').unwrap_or(trimmed);
        if let Ok(idx) = num_str.parse::<usize>() {
            if let Some(p) = man.parts.iter().find(|p| p.index == idx) {
                return (p.id.clone(), p.file.clone());
            }
        }
        if let Some(p) = man.parts.iter().find(|p| p.id == trimmed || p.file == trimmed) {
            return (p.id.clone(), p.file.clone());
        }
    }
    let clean = trimmed.replace('\\', "/");
    let stem = Path::new(&clean)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("part")
        .to_string();
    let img = if clean.contains('/') || clean.ends_with(".png") {
        clean
    } else {
        format!("parts/{}.png", clean)
    };
    (stem, img)
}

/// Builds a `CutoutRigSpec` from slice manifest + bindings and writes `cutout-rig.json` into `char_dir`.
pub fn bind_cutout_rig(
    char_dir: &Path,
    name: &str,
    proportions: Option<&str>,
    view: &str,
    bindings: &[CutoutBindInput],
) -> Result<CutoutRigSpec, String> {
    if bindings.is_empty() {
        return Err("cutout_bind requires at least one part binding".to_string());
    }
    let slices_path = char_dir.join("cutout-slices.json");
    let slices: Option<CutoutSliceManifest> = if slices_path.is_file() {
        let raw = std::fs::read_to_string(&slices_path)
            .map_err(|e| format!("Failed reading cutout-slices.json: {}", e))?;
        Some(
            serde_json::from_str(&raw)
                .map_err(|e| format!("Invalid cutout-slices.json: {}", e))?,
        )
    } else {
        None
    };

    let mut parts = Vec::with_capacity(bindings.len());
    for (i, b) in bindings.iter().enumerate() {
        if BoneId::from_name(&b.target).is_none() {
            return Err(format!(
                "Invalid BoneId target '{}' in cutout binding '{}'",
                b.target, b.part
            ));
        }
        let (default_id, part_rel) = resolve_part_entry(&b.part, slices.as_ref());
        let slice_part = slices.as_ref().and_then(|manifest| {
            manifest.parts.iter().find(|part| part.id == default_id || part.file == part_rel)
        });
        let atlas_uv = slice_part.and_then(|part| part.atlas_uv.map(|uv| [uv.x, uv.y, uv.width, uv.height]));
        let image_rel = if atlas_uv.is_some() {
            slices.as_ref().and_then(|manifest| manifest.atlas_file.clone()).unwrap_or(part_rel)
        } else {
            part_rel
        };
        if image_rel.contains("..") || Path::new(&image_rel).is_absolute() {
            return Err(format!("Cut-out part image '{}' escapes character dir", image_rel));
        }
        let full_img = char_dir.join(&image_rel);
        if !full_img.is_file() {
            return Err(format!("Cut-out part image not found: {}", image_rel));
        }
        for sb in &b.skin_bones {
            if BoneId::from_name(sb).is_none() {
                return Err(format!("Invalid skin_bones BoneId '{}'", sb));
            }
        }
        let id = b
            .id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("{}_{}", default_id, i + 1));

        parts.push(CutoutPartSpec {
            id,
            slot: None,
            image: image_rel,
            atlas_uv,
            source_size: slice_part.map(|part| [part.width, part.height]),
            target: b.target.trim().to_string(),
            pivot: b.pivot,
            scale: b.scale.unwrap_or(1.0),
            size: b.size,
            offset: b.offset.unwrap_or([0.0, 0.0, 0.0]),
            rotation_deg: b.rotation_deg.unwrap_or(0.0),
            z_order: b.z_order,
            opacity: b.opacity.unwrap_or(1.0).clamp(0.0, 1.0),
            tint: b.tint.unwrap_or([1.0, 1.0, 1.0]),
            mirror_x: b.mirror_x.unwrap_or(false),
            billboard: b.billboard.unwrap_or(false),
            skin_bones: b.skin_bones.clone(),
            mask_layer: b.mask_layer.clone(),
            clip_polygon: None,
        });
    }

    let rig_path = char_dir.join("cutout-rig.json");
    let mut spec = if rig_path.is_file() {
        serde_json::from_str::<CutoutRigSpec>(
            &std::fs::read_to_string(&rig_path)
                .map_err(|e| format!("Failed reading existing cutout-rig.json: {}", e))?,
        )
        .unwrap_or(CutoutRigSpec {
            schema: "aetheria.cutout_rig.v1".to_string(),
            name: name.to_string(),
            proportions: proportions.unwrap_or("anime").to_string(),
            views: CutoutViewsSpec::default(),
            ..Default::default()
        })
    } else {
        CutoutRigSpec {
            schema: "aetheria.cutout_rig.v1".to_string(),
            name: name.to_string(),
            proportions: proportions.unwrap_or("anime").to_string(),
            views: CutoutViewsSpec::default(),
            ..Default::default()
        }
    };

    spec.name = name.to_string();
    if let Some(prop) = proportions.map(str::trim).filter(|s| !s.is_empty()) {
        spec.proportions = prop.to_string();
    }
    let norm_view = view.trim().to_ascii_lowercase();
    match norm_view.as_str() {
        "side" => spec.views.side = parts,
        "back" | "rear" => spec.views.back = parts,
        "three_quarter_back" | "threequarterback" | "3/4_back" | "34_back" => {
            spec.views.three_quarter_back = parts
        }
        "three_quarter" | "threequarter" | "3/4" | "34" => spec.views.three_quarter = parts,
        _ => spec.views.front = parts,
    }

    std::fs::create_dir_all(char_dir)
        .map_err(|e| format!("Failed creating character dir '{}': {}", char_dir.display(), e))?;
    let json_txt = serde_json::to_string_pretty(&spec)
        .map_err(|e| format!("Failed serializing cutout-rig.json: {}", e))?;
    std::fs::write(&rig_path, json_txt)
        .map_err(|e| format!("Failed writing cutout-rig.json: {}", e))?;
    Ok(spec)
}

#[derive(Debug, Clone)]
pub struct LoadedCutoutRig {
    pub spec: CutoutRigSpec,
    pub base_dir: PathBuf,
    /// Cached image dimensions `[w, h]` keyed by relative image path inside `base_dir`.
    pub image_dims: HashMap<String, (u32, u32)>,
}

impl LoadedCutoutRig {
    pub fn load_from_path(rig_json: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(rig_json)
            .map_err(|e| format!("Failed reading '{}': {}", rig_json.display(), e))?;
        let spec: CutoutRigSpec = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid cutout-rig JSON '{}': {}", rig_json.display(), e))?;
        let base_dir = rig_json
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let canon_base = base_dir
            .canonicalize()
            .unwrap_or_else(|_| base_dir.clone());

        let declared_slots: Vec<&str> = spec
            .views
            .all_parts()
            .filter_map(|p| p.slot.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .collect();
        validate_part_tree_and_skins(&spec.part_tree, &declared_slots, &spec.skins, &spec.skin_presets)?;

        let mut image_dims = HashMap::new();
        let all_part_imgs = spec.views.all_parts().map(|p| p.image.trim());
        let all_skin_imgs = spec
            .skins
            .iter()
            .flat_map(|s| s.overrides.iter().filter_map(|ov| ov.image.as_deref().map(str::trim)));
        for rel in all_part_imgs.chain(all_skin_imgs) {
            if rel.is_empty() || rel.contains("..") || Path::new(rel).is_absolute() {
                return Err(format!("Cut-out part '{}' escapes character directory", rel));
            }
            if !image_dims.contains_key(rel) {
                let full = base_dir.join(rel);
                let canon_full = full
                    .canonicalize()
                    .map_err(|e| format!("Missing cut-out part '{}': {}", rel, e))?;
                if !canon_full.starts_with(&canon_base) {
                    return Err(format!("Cut-out part '{}' escapes character directory", rel));
                }
                let (dw, dh) = image::image_dimensions(&canon_full)
                    .map_err(|e| format!("Failed reading PNG dimensions '{}': {}", rel, e))?;
                image_dims.insert(rel.to_string(), (dw, dh));
            }
        }
        Ok(Self {
            spec,
            base_dir,
            image_dims,
        })
    }
}

fn cutout_tex_key(path: &Path, skin_hash: u64) -> u64 {
    let mut h = DefaultHasher::new();
    0xC070_25D1u64.hash(&mut h);
    path.to_string_lossy().hash(&mut h);
    if skin_hash != 0 {
        skin_hash.hash(&mut h);
    }
    h.finish()
}

fn cutout_dqs_mesh_key(actor_id: &str, part_id: &str) -> u64 {
    let mut h = DefaultHasher::new();
    0xC070_D052u64.hash(&mut h);
    actor_id.hash(&mut h);
    part_id.hash(&mut h);
    h.finish()
}

fn maybe_clip_mesh(
    mesh: crate::mesh::MeshData,
    clip_ov: Option<&CutoutClipPolygonSpec>,
) -> Option<crate::mesh::MeshData> {
    let out = if let Some(clip) = clip_ov {
        let poly: Vec<Vec2> = clip.vertices.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        let uv_space = !clip.space.eq_ignore_ascii_case("world_xy");
        clip_mesh_by_convex_polygon_with_mode(&mesh, &poly, uv_space, clip.inverted)
    } else {
        mesh
    };
    if out.indices.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Emits floor contact shadow + all layered 2.5D Cut-Out Puppet parts driven by `WorldSkeleton`.
pub fn append_cutout_actor_draw_items(
    actor_id: &str,
    loaded: &LoadedCutoutRig,
    skel: &WorldSkeleton,
    camera: &Camera3D,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) {
    append_cutout_actor_draw_items_with_skin(actor_id, loaded, skel, camera, None, None, renderer, out);
}

/// Emits layered 2.5D Cut-Out Puppet parts with optional `part_tree`, `SkinPreset`, and OKLab `PaletteSwap`.
#[allow(clippy::too_many_arguments)]
pub fn append_cutout_actor_draw_items_with_skin(
    actor_id: &str,
    loaded: &LoadedCutoutRig,
    skel: &WorldSkeleton,
    camera: &Camera3D,
    active_skin_preset: Option<&str>,
    active_palette_swap: Option<&PaletteSwapSpec>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) {
    append_cutout_actor_draw_items_with_pivots(
        actor_id, loaded, skel, camera, active_skin_preset, active_palette_swap, None, renderer, out,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn append_cutout_actor_draw_items_with_pivots(
    actor_id: &str,
    loaded: &LoadedCutoutRig,
    skel: &WorldSkeleton,
    camera: &Camera3D,
    active_skin_preset: Option<&str>,
    active_palette_swap: Option<&PaletteSwapSpec>,
    part_pivots: Option<&HashMap<String, [f32; 2]>>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) {
    append_cutout_actor_draw_items_full(
        actor_id,
        loaded,
        skel,
        camera,
        active_skin_preset,
        active_palette_swap,
        part_pivots,
        None,
        renderer,
        out,
    );
}

/// Emits layered 2.5D Cut-Out Puppet parts supporting dynamic slot/drawOrder/deform timelines.
#[allow(clippy::too_many_arguments)]
pub fn append_cutout_actor_draw_items_full(
    actor_id: &str,
    loaded: &LoadedCutoutRig,
    skel: &WorldSkeleton,
    camera: &Camera3D,
    active_skin_preset: Option<&str>,
    active_palette_swap: Option<&PaletteSwapSpec>,
    part_pivots: Option<&HashMap<String, [f32; 2]>>,
    clip_extras: Option<&EvaluatedClipExtras>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) {
    let s = skel.scale;
    let pelvis = skel.bone_pos(BoneId::Pelvis);
    out.push(DrawItem {
        mesh_key: MESH_GROUND_QUAD,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(0.84 * s, 1.0, 0.68 * s),
            Quat::IDENTITY,
            Vec3::new(pelvis.x, 0.004, pelvis.z),
        ),
        base_color: [0.12, 0.10, 0.16, 0.40],
        shadow_color: [0.12, 0.10, 0.16, 0.40],
        outline_color: [0.0; 4],
        outline_width: 0.0,
        rim_strength: 0.0,
        fog_strength: 0.0,
        texture_key: None,
        kind: DrawKind::ContactShadow,
        ..Default::default()
    });

    // Discrete 5-sector multi-angle view swap across optional
    // `front`, `threeQuarter`, `side`, `threeQuarterBack`, `back`.
    let root_fwd = (skel.bone_rot(BoneId::Root) * Vec3::Z).normalize_or_zero();
    let to_cam = Vec3::new(camera.eye.x - pelvis.x, 0.0, camera.eye.z - pelvis.z).normalize_or_zero();
    let cos_facing = root_fwd.dot(to_cam).clamp(-1.0, 1.0);
    let parts: &[CutoutPartSpec] = if cos_facing < -0.82 && !loaded.spec.views.back.is_empty() {
        &loaded.spec.views.back
    } else if cos_facing < -0.32 && !loaded.spec.views.three_quarter_back.is_empty() {
        &loaded.spec.views.three_quarter_back
    } else if cos_facing < -0.57 && !loaded.spec.views.back.is_empty() {
        &loaded.spec.views.back
    } else if cos_facing.abs() < 0.30 && !loaded.spec.views.side.is_empty() {
        &loaded.spec.views.side
    } else if cos_facing.abs() < 0.80 && !loaded.spec.views.three_quarter.is_empty() {
        &loaded.spec.views.three_quarter
    } else if cos_facing.abs() < 0.57 && !loaded.spec.views.side.is_empty() {
        &loaded.spec.views.side
    } else {
        &loaded.spec.views.front
    };

    let part_tree_world = eval_part_tree_world(&loaded.spec.part_tree);
    let (slot_overrides, merged_swap) = resolve_skin_preset_and_swap(
        &loaded.spec.skins,
        &loaded.spec.skin_presets,
        active_skin_preset,
        active_palette_swap,
    );
    let skin_hash = palette_swap_cache_hash((!merged_swap.entries.is_empty()).then_some(&merged_swap));

    let has_neck_part = parts
        .iter()
        .any(|p| BoneId::from_name(&p.target) == Some(BoneId::Neck));

    for part in parts {
        let slot_key = part.slot.as_deref().unwrap_or(&part.id);
        let ov = slot_overrides.get(slot_key).copied();
        let tree_node = part_tree_world
            .get(&part.id)
            .or_else(|| {
                part_tree_world
                    .values()
                    .find(|n| n.slot.as_deref() == Some(slot_key))
            });
        let slot_attach_ov = clip_extras.and_then(|ex| {
            ex.slot_attachments
                .get(slot_key)
                .or_else(|| ex.slot_attachments.get(&part.id))
        });
        let hidden_by_slot_clip = matches!(slot_attach_ov, Some(None));
        let visible = !hidden_by_slot_clip
            && ov.and_then(|o| o.visible).unwrap_or(true)
            && tree_node.map_or(true, |n| n.visible);
        if !visible {
            continue;
        }

        let rel_img = slot_attach_ov
            .and_then(|o| o.as_deref())
            .filter(|s| !s.contains("..") && !Path::new(s).is_absolute())
            .or_else(|| ov.and_then(|o| o.image.as_deref()))
            .unwrap_or(&part.image);
        let img_path = loaded.base_dir.join(rel_img);
        let tex_key = cutout_tex_key(&img_path, skin_hash);
        if !renderer.has_texture(tex_key) {
            if let Ok(img) = image::open(&img_path) {
                let mut rgba = img.to_rgba8();
                if !merged_swap.entries.is_empty() {
                    apply_palette_swap_rgba(rgba.as_mut(), &merged_swap);
                }
                renderer.upload_rgba_texture(tex_key, rgba.width(), rgba.height(), rgba.as_raw());
            } else {
                continue;
            }
        }

        let bone_name = tree_node
            .and_then(|n| n.bone.as_deref())
            .unwrap_or(&part.target);
        let bone = BoneId::from_name(bone_name).unwrap_or(BoneId::SpineUpper);
        let pivot = part_pivots
            .and_then(|pivots| pivots.get(&part.id).or_else(|| pivots.get(slot_key)))
            .copied()
            .or(part.pivot)
            .unwrap_or_else(|| default_pivot_for_bone(bone));
        let mut z_order = ov
            .and_then(|o| o.z_order)
            .or(part.z_order)
            .unwrap_or_else(|| default_z_order_for_bone(bone));
        if let Some(tn) = tree_node {
            z_order += tn.total_z_order;
        }
        if let Some(dz) = clip_extras.and_then(|ex| {
            ex.slot_z_deltas
                .get(slot_key)
                .or_else(|| ex.slot_z_deltas.get(&part.id))
        }) {
            z_order += *dz;
        }
        if let Some(ref mask_id) = part.mask_layer {
            if let Some(mask_part) = parts.iter().find(|p| p.id == *mask_id) {
                let mb = BoneId::from_name(&mask_part.target).unwrap_or(BoneId::SpineUpper);
                let mask_z = mask_part.z_order.unwrap_or_else(|| default_z_order_for_bone(mb));
                z_order = mask_z + 1;
            }
        }
        let skin_chain: Vec<BoneId> = part
            .skin_bones
            .iter()
            .filter_map(|name| BoneId::from_name(name))
            .collect();
        let (tw, th) = part.source_size.map(|[w, h]| (w, h))
            .or_else(|| loaded.image_dims.get(rel_img).copied()).unwrap_or((128, 128));
        let world_size = part
            .size
            .unwrap_or_else(|| auto_fit_part_size(bone, tw, th, &skin_chain, &skel.props, part.scale));
        let tint = ov.and_then(|o| o.tint).unwrap_or(part.tint);
        let base_color = [
            tint[0].clamp(0.0, 2.0),
            tint[1].clamp(0.0, 2.0),
            tint[2].clamp(0.0, 2.0),
            part.opacity.clamp(0.0, 1.0),
        ];
        let eff_offset = Vec3::from_array(ov.and_then(|o| o.offset).unwrap_or(part.offset))
            + tree_node.map_or(Vec3::ZERO, |n| n.total_offset);
        let eff_rot_deg = ov.and_then(|o| o.rotation_deg).unwrap_or(part.rotation_deg);

        let deform_ov = clip_extras.and_then(|ex| {
            ex.slot_deforms
                .get(slot_key)
                .or_else(|| ex.slot_deforms.get(&part.id))
                .filter(|d| !d.is_empty())
        });

        let clip_ov = part.clip_polygon.as_ref().filter(|c| c.vertices.len() >= 3);

        if skin_chain.len() >= 2 {
            let mut mesh = build_skinned_attachment_mesh_with_pivot(
                skel,
                &skin_chain,
                world_size,
                pivot,
                eff_offset,
                part.mirror_x,
                6,
                14,
            );
            if let Some(deltas) = deform_ov {
                let cam_right = camera_facing_billboard_rot(camera.eye, skel.bone_pos(bone), false, 0.0) * Vec3::X;
                apply_2d_vertex_deform(&mut mesh, deltas, cam_right, Vec3::Y, s);
            }
            let Some(mesh) = maybe_clip_mesh(mesh, clip_ov) else {
                continue;
            };
            let mkey = cutout_dqs_mesh_key(actor_id, &part.id);
            renderer.upload_mesh(mkey, &mesh);
            let mut item = make_25d_card_draw_item(
                mkey,
                Mat4::IDENTITY,
                tex_key,
                base_color,
                DrawKind::CutoutPart(z_order),
            );
            if rel_img == part.image {
                if let Some([u, v, uw, vh]) = part.atlas_uv {
                    item.uv_transform = [uw, vh, u, v];
                }
            }
            out.push(item);
            continue;
        }

        let bone_rot = skel.bone_rot(bone);
        let bone_pos = if bone == BoneId::Head && !has_neck_part {
            // Cut-out sheets normally crop right below the chin with no separate neck piece;
            // anchor head rotation near neck base so chin sits naturally over the collar/scarf.
            skel.bone_pos(BoneId::Neck)
                + skel.bone_rot(BoneId::Neck) * Vec3::new(0.0, skel.props.neck_len * 0.25 * s, 0.0)
        } else {
            skel.bone_pos(bone)
        };
        let anchor_pos = bone_pos + bone_rot * (eff_offset * s);
        let rot = if part.billboard {
            camera_facing_billboard_rot(camera.eye, anchor_pos, false, eff_rot_deg)
        } else {
            bone_rot * Quat::from_rotation_z(eff_rot_deg.to_radians())
        };

        let w = world_size[0].clamp(0.04, 4.0) * s;
        let h = world_size[1].clamp(0.04, 4.0) * s;
        let pu = pivot[0].clamp(0.0, 1.0);
        let pv = pivot[1].clamp(0.0, 1.0);
        let sx = if part.mirror_x { -w } else { w };
        let pivot_local = Mat4::from_translation(Vec3::new((0.5 - pu) * sx, (pv - 0.5) * h, 0.0))
            * Mat4::from_scale(Vec3::new(sx, h, 1.0));
        let model = Mat4::from_rotation_translation(rot, anchor_pos) * pivot_local;

        let mut item = if deform_ov.is_some() || clip_ov.is_some() {
            let mut mesh = build_transformed_quad_grid_mesh(model, 4, 4, false);
            if let Some(deltas) = deform_ov {
                apply_2d_vertex_deform(&mut mesh, deltas, rot * Vec3::X, rot * Vec3::Y, s);
            }
            let Some(mesh) = maybe_clip_mesh(mesh, clip_ov) else {
                continue;
            };
            let mkey = cutout_dqs_mesh_key(actor_id, &part.id);
            renderer.upload_mesh(mkey, &mesh);
            make_25d_card_draw_item(
                mkey,
                Mat4::IDENTITY,
                tex_key,
                base_color,
                DrawKind::CutoutPart(z_order),
            )
        } else {
            make_25d_card_draw_item(
                MESH_QUAD_25D,
                model,
                tex_key,
                base_color,
                DrawKind::CutoutPart(z_order),
            )
        };
        if rel_img == part.image {
            if let Some([u, v, uw, vh]) = part.atlas_uv {
                item.uv_transform = [uw, vh, u, v];
            }
        }
        out.push(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cutout_slice::{slice_cutout_sheet, CutoutSliceOptions};
    use crate::skeleton::SkeletonPose;

    #[test]
    fn cutout_bind_writes_valid_manifest_and_renders_mirrored_and_z_ordered_layers() {
        let tmp = std::env::temp_dir().join(format!("aetheria_cutout_rig_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir tmp");

        // Synthesize 2 pieces: #1 Head (warm beige), #2 Arm/Torso (teal)
        let w = 140u32;
        let h = 100u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for px in rgba.chunks_exact_mut(4) {
            px[0] = 247;
            px[1] = 242;
            px[2] = 224;
            px[3] = 255;
        }
        for y in 15..55 {
            for x in 15..55 {
                let p = ((y * w + x) * 4) as usize;
                rgba[p..p + 4].copy_from_slice(&[225, 170, 140, 255]);
            }
        }
        for y in 15..85 {
            for x in 75..115 {
                let p = ((y * w + x) * 4) as usize;
                rgba[p..p + 4].copy_from_slice(&[42, 118, 122, 255]);
            }
        }
        let sheet = tmp.join("sheet.png");
        std::fs::write(&sheet, crate::encode_rgba_png(w, h, rgba).expect("png")).expect("write");

        let slice_man = slice_cutout_sheet(&sheet, &tmp, &CutoutSliceOptions::default()).expect("slice");
        assert_eq!(slice_man.parts.len(), 2);

        let rig = bind_cutout_rig(
            &tmp,
            "ghibli_girl",
            Some("anime"),
            "front",
            &[
                CutoutBindInput {
                    part: "1".into(),
                    target: "Head".into(),
                    z_order: Some(40),
                    ..Default::default()
                },
                CutoutBindInput {
                    part: "2".into(),
                    target: "UpperArmL".into(),
                    z_order: Some(20),
                    mirror_x: Some(true),
                    skin_bones: vec!["UpperArmL".into(), "ForeArmL".into()],
                    ..Default::default()
                },
            ],
        )
        .expect("bind");
        assert_eq!(rig.views.front.len(), 2);
        assert!(tmp.join("cutout-rig.json").is_file());

        let loaded = LoadedCutoutRig::load_from_path(&tmp.join("cutout-rig.json")).expect("load");
        let props = RigProportions::anime_hero();
        let mut pose = SkeletonPose::default();
        pose.set_euler(BoneId::ForeArmL, -1.35, 0.0, 0.0);
        let skel = WorldSkeleton::solve(&pose, props, 1.0);
        let cam = Camera3D::default();

        let mut renderer = RigRenderer::new().expect("wgpu init");
        crate::character::ensure_shared_meshes(&mut renderer);
        let mut items = Vec::new();
        append_cutout_actor_draw_items("hero", &loaded, &skel, &cam, &mut renderer, &mut items);
        assert!(items.len() >= 3); // contact shadow + 2 cutout layers
        let frame = renderer
            .render_frame_rgba(256, 256, [0.95, 0.94, 0.90, 1.0], Vec3::new(0.4, 0.8, 0.5), &cam, &items)
            .expect("render frame");
        assert_eq!(frame.len(), 256 * 256 * 4);

        // Verify geometric convex clipping + dynamic slot drawOrder + hide overrides cleanly
        let mut clipped_loaded = loaded.clone();
        clipped_loaded.spec.views.front[0].clip_polygon = Some(CutoutClipPolygonSpec {
            vertices: vec![[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0]],
            space: "uv".into(),
            inverted: false,
        });
        let mut ex = EvaluatedClipExtras::default();
        ex.slot_z_deltas.insert(clipped_loaded.spec.views.front[1].id.clone(), 50);
        ex.slot_deforms.insert(
            clipped_loaded.spec.views.front[0].id.clone(),
            vec![[0.04, 0.0], [0.04, 0.0], [0.0, 0.0], [0.0, 0.0]],
        );
        let mut c_items = Vec::new();
        append_cutout_actor_draw_items_full(
            "hero_clip",
            &clipped_loaded,
            &skel,
            &cam,
            None,
            None,
            None,
            Some(&ex),
            &mut renderer,
            &mut c_items,
        );
        let max_z = c_items
            .iter()
            .filter_map(|it| match it.kind {
                DrawKind::CutoutPart(z) => Some(z),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        assert!(max_z >= 70, "slot_z_deltas should boost z_order dynamically: {max_z}");
        let clip_frame = renderer
            .render_frame_rgba(256, 256, [0.0, 0.0, 0.0, 0.0], Vec3::new(0.4, 0.8, 0.5), &cam, &c_items)
            .expect("render clipped frame");
        let opaque_clipped = clip_frame.chunks_exact(4).filter(|p| p[3] > 200).count();
        assert!(opaque_clipped > 20);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn five_view_cutout_swaps_to_three_quarter_back_at_135_deg() {
        let tmp = std::env::temp_dir().join(format!("aetheria_cutout_5v_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let parts_dir = tmp.join("parts");
        std::fs::create_dir_all(&parts_dir).unwrap();

        let mk_img = |name: &str, rgba: [u8; 4]| {
            let mut buf = Vec::with_capacity(32 * 32 * 4);
            for _ in 0..(32 * 32) {
                buf.extend_from_slice(&rgba);
            }
            let png = crate::encode_rgba_png(32, 32, buf).unwrap();
            std::fs::write(parts_dir.join(name), png).unwrap();
        };
        mk_img("v_front.png", [220, 40, 40, 255]);
        mk_img("v_3q.png", [40, 200, 60, 255]);
        mk_img("v_side.png", [40, 80, 220, 255]);
        mk_img("v_3qb.png", [230, 190, 30, 255]);
        mk_img("v_back.png", [180, 40, 200, 255]);

        let mk_part = |index: usize, id: &str, file: &str, x: u32| {
            crate::cutout_slice::CutoutSlicePart {
                index,
                id: id.into(),
                file: file.into(),
                svg_file: None,
                palette_hex: vec![],
                bbox: [x, 0, 32, 32],
                width: 32,
                height: 32,
                area_px: 1024,
                aspect: 1.0,
                atlas_uv: None,
            }
        };
        let manifest = CutoutSliceManifest {
            schema: "aetheria.cutout_slices.v1".to_string(),
            source_width: 160,
            source_height: 32,
            key_color_hex: "#FFFFFF".to_string(),
            grid_preview: "cutout-grid.png".into(),
            atlas_file: None,
            parts: vec![
                mk_part(1, "vf", "parts/v_front.png", 0),
                mk_part(2, "vq", "parts/v_3q.png", 32),
                mk_part(3, "vs", "parts/v_side.png", 64),
                mk_part(4, "vqb", "parts/v_3qb.png", 96),
                mk_part(5, "vb", "parts/v_back.png", 128),
            ],
        };
        std::fs::write(tmp.join("cutout-slices.json"), serde_json::to_string_pretty(&manifest).unwrap()).unwrap();

        for (view, part_id) in [
            ("front", "vf"),
            ("three_quarter", "vq"),
            ("side", "vs"),
            ("three_quarter_back", "vqb"),
            ("back", "vb"),
        ] {
            bind_cutout_rig(
                &tmp,
                "five_view",
                Some("anime"),
                view,
                &[CutoutBindInput {
                    part: part_id.to_string(),
                    target: "SpineUpper".to_string(),
                    ..Default::default()
                }],
            )
            .expect("bind view");
        }

        let loaded = LoadedCutoutRig::load_from_path(&tmp.join("cutout-rig.json")).expect("load");
        assert_eq!(loaded.spec.views.three_quarter_back.len(), 1);
        assert_eq!(loaded.spec.views.all_parts().count(), 5);

        let skel = WorldSkeleton::solve(&SkeletonPose::default(), RigProportions::anime_hero(), 1.0);
        let mut renderer = RigRenderer::new().expect("wgpu");
        crate::character::ensure_shared_meshes(&mut renderer);

        let mut prev_keys = Vec::new();
        for yaw_deg in [0.0f32, 45.0, 90.0, 135.0, 180.0] {
            let r = yaw_deg.to_radians();
            let mut cam = Camera3D::default();
            cam.target = Vec3::new(0.0, 0.9, 0.0);
            cam.eye = Vec3::new(3.0 * r.sin(), 0.9, 3.0 * r.cos());
            let mut items = Vec::new();
            append_cutout_actor_draw_items("hero5v", &loaded, &skel, &cam, &mut renderer, &mut items);
            let tkey = items
                .iter()
                .find_map(|it| match it.kind {
                    DrawKind::CutoutPart(_) => it.texture_key,
                    _ => None,
                })
                .expect("cutout texture key");
            prev_keys.push(tkey);
        }
        let unique: std::collections::HashSet<u64> = prev_keys.iter().copied().collect();
        assert_eq!(unique.len(), 5, "each 45 deg sector must pick its distinct view texture: {:?}", prev_keys);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
