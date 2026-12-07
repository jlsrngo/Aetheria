//! GPU MToon cel-shaded preview of a rigged character `.glb` (front / three-quarter / back panels).
//!
//! Re-imports the exported rigged glTF through `LoadedGltfModel` and renders it with Aetheria's
//! `wgpu` `RigRenderer` (projected source texture + MToon toon ramp + G-buffer ink outlines).
//! Returns `Err` when no GPU adapter is available so callers can keep the Forma CPU preview.

use crate::studio::character_style::{
    apply_toon_override, build_mtoon_spec_for_part, style_entry, style_light_dir,
};
use crate::studio::forma_texture_painter::{
    bake_part_maps_for_studio, bake_part_with_material_system, paint_procedural_part_texture_png,
    part_wants_texture,
};
use aetheria_render::auto_weight::AutoWeightMode;
use aetheria_render::parametric::forma_bridge::{poly_mesh_to_mesh_data, FormaSceneSession};
use aetheria_render::rigged_glb::{
    export_rigged_character_glb_textured, verify_rigged_glb_bytes, RiggedGlbPart,
    RiggedGlbVerification,
};
use aetheria_render::{
    emit_gltf_actor, encode_rgba_png, ensure_shared_meshes, BoneId, Camera3D, FaceState,
    LoadedGltfModel, MeshData, RenderProfile, RigProportions, RigRenderer, SkeletonPose,
    WorldSkeleton,
};
use glam::Vec3;
use material_core::PresetRegistry;
use material_lang::{resolve_binding, MaterialSystem};

/// Configurable preview options (Prompt 30 D1). Default uses `RenderProfile::NprV2` and
/// key light from `character_style.json`.
#[derive(Debug, Clone)]
pub struct PreviewOptions {
    pub profile: RenderProfile,
    pub light_dir: Vec3,
    pub bg: [f32; 4],
}

impl Default for PreviewOptions {
    fn default() -> Self {
        let entry = style_entry(None);
        Self {
            profile: RenderProfile::NprV2,
            light_dir: style_light_dir(None),
            bg: entry.bg,
        }
    }
}

const RIGID_HEAD: &[BoneId] = &[BoneId::Head];
const HAIR_FLOW: &[BoneId] = &[BoneId::Head, BoneId::SpineUpper];
const RIGID_NECK: &[BoneId] = &[BoneId::Neck];
const RIGID_SPINE_UP: &[BoneId] = &[BoneId::SpineUpper];
const TORSO_CHAIN: &[BoneId] = &[BoneId::SpineUpper, BoneId::SpineLower, BoneId::Pelvis];
const SKIRT_CHAIN: &[BoneId] = &[BoneId::Pelvis, BoneId::SpineLower];
const RIGID_HAND_L: &[BoneId] = &[BoneId::HandL];
const RIGID_HAND_R: &[BoneId] = &[BoneId::HandR];
const FOREARM_L_CHAIN: &[BoneId] = &[BoneId::ForeArmL, BoneId::HandL];
const FOREARM_R_CHAIN: &[BoneId] = &[BoneId::ForeArmR, BoneId::HandR];
const ARM_L_CHAIN: &[BoneId] = &[BoneId::ClavicleL, BoneId::UpperArmL, BoneId::ForeArmL];
const ARM_R_CHAIN: &[BoneId] = &[BoneId::ClavicleR, BoneId::UpperArmR, BoneId::ForeArmR];
const LEG_L_CHAIN: &[BoneId] = &[BoneId::ThighL, BoneId::ShinL, BoneId::FootL];
const LEG_R_CHAIN: &[BoneId] = &[BoneId::ThighR, BoneId::ShinR, BoneId::FootR];
const RIGID_FOOT_L: &[BoneId] = &[BoneId::FootL];
const RIGID_FOOT_R: &[BoneId] = &[BoneId::FootR];

fn infer_bone_binding(name: &str) -> (&'static str, &'static [BoneId]) {
    let n = name.to_ascii_lowercase();
    // Rigid facial features, head, and crown/bangs: 100% locked to Head (never melt into shoulders!)
    if n.contains("head")
        || n.contains("eye")
        || n.contains("lash")
        || n.contains("brow")
        || n.contains("blush")
        || n.contains("nose")
        || n.contains("mouth")
        || n.contains("ear")
        || n.contains("hair_dome")
        || n.contains("hair_crown")
        || n.contains("bang")
        || n.contains("ahoge")
        || n.contains("hat")
        || n.contains("halo")
    {
        ("Head", RIGID_HEAD)
    } else if n.contains("hair") || n.contains("curl") {
        // Long flowing back hair blends gently between Head and SpineUpper only
        ("Head", HAIR_FLOW)
    } else if n.contains("neck") || n.contains("choker") {
        ("Neck", RIGID_NECK)
    } else if n.contains("staff") || n.contains("orb") || n.contains("wand") {
        // Rigid held props move cleanly as one solid object with the gripping hand
        if n.ends_with("_r") {
            ("HandR", RIGID_HAND_R)
        } else {
            ("HandL", RIGID_HAND_L)
        }
    } else if n.contains("hand_l") || n.contains("glove_l") {
        ("HandL", RIGID_HAND_L)
    } else if n.contains("hand_r") || n.contains("glove_r") {
        ("HandR", RIGID_HAND_R)
    } else if n.contains("forearm_l") {
        ("ForeArmL", FOREARM_L_CHAIN)
    } else if n.contains("forearm_r") {
        ("ForeArmR", FOREARM_R_CHAIN)
    } else if n.contains("arm_l")
        || n.contains("sleeve_l")
        || (n.contains("cuff_l") && n.contains("sleeve"))
    {
        ("UpperArmL", ARM_L_CHAIN)
    } else if n.contains("arm_r")
        || n.contains("sleeve_r")
        || (n.contains("cuff_r") && n.contains("sleeve"))
    {
        ("UpperArmR", ARM_R_CHAIN)
    } else if n.contains("boot_l") || n.contains("foot_l") || n.contains("shoe_l") {
        ("FootL", RIGID_FOOT_L)
    } else if n.contains("boot_r") || n.contains("foot_r") || n.contains("shoe_r") {
        ("FootR", RIGID_FOOT_R)
    } else if n.contains("leg_l") || n.contains("cuff_l") || n.contains("shin_l") {
        ("ThighL", LEG_L_CHAIN)
    } else if n.contains("leg_r") || n.contains("cuff_r") || n.contains("shin_r") {
        ("ThighR", LEG_R_CHAIN)
    } else if n.contains("brooch")
        || n.contains("tab_")
        || n.contains("hood")
        || n.contains("collar")
    {
        ("SpineUpper", RIGID_SPINE_UP)
    } else if n.contains("torso")
        || n.contains("chest")
        || n.contains("cloak")
        || n.contains("cape")
    {
        ("SpineUpper", TORSO_CHAIN)
    } else {
        // Skirt, belt, pouches, straps, pelvis
        ("Pelvis", SKIRT_CHAIN)
    }
}

/// Conditions a Forma `PolyMesh` through our existing topological repair, smooth Catmull-Clark
/// subdivision (for closed rounded organic forms), and silhouette-preserving cotangent-Laplacian
/// fairing pipeline (zero new engine).
fn condition_forma_part_for_rig(name: &str, poly: &forma_core::PolyMesh) -> forma_core::PolyMesh {
    let (mut m, _stats) =
        forma_core::enhanced::repair::repair_topology_enhanced(poly, 1e-6, 0.0, false, 900);
    let ln = name.to_ascii_lowercase();
    let is_smooth_volume = ln == "head"
        || ln == "face"
        || ln == "anime_head"
        || ln == "hair_crown"
        || ln.contains("neck")
        || ln.contains("torso")
        || ln.contains("chest")
        || ln.contains("ear")
        || ln.contains("hand");
    let is_silhouette_organic = ln.contains("skirt")
        || ln.contains("hair")
        || ln.contains("bang")
        || ln.contains("ahoge")
        || ln.contains("sleeve")
        || ln.contains("arm")
        || ln.contains("leg")
        || ln.contains("boot");
    if is_smooth_volume && m.faces.len() >= 12 && m.faces.len() <= 700 {
        let inv = forma_core::invariants::MeshInvariants::compute(&m);
        if inv.watertight && inv.non_manifold_edges == 0 {
            // Uncreased Catmull-Clark rounds flat loft end-caps smoothly instead of creating hard rim flares.
            m = forma_core::ops::subsurf_catmull_clark_creased(&m, 1, None, 901);
            m = forma_core::enhanced::repair::fair_mesh_cotangent(&m, 0.0008, 45.0, true);
        }
    } else if is_silhouette_organic && m.faces.len() >= 12 && m.faces.len() <= 1400 {
        // Gentle cotangent fairing smooths faceted transitions while strictly preserving boot/sleeve/pleat silhouettes.
        m = forma_core::enhanced::repair::fair_mesh_cotangent(&m, 0.0005, 42.0, true);
    }
    m.materials = poly.materials.clone();
    m.smooth_angle_deg = poly.smooth_angle_deg.or(Some(58.0));
    m
}

/// Legacy/compatibility entrypoint (no Material IR sidecar) preserving B6 behavior.
pub fn forma_auto_rig_scene(
    sess: &FormaSceneSession,
    style_hint: Option<&str>,
) -> Result<(Vec<u8>, RiggedGlbVerification, WorldSkeleton, f32), String> {
    forma_auto_rig_scene_with_materials(sess, style_hint, None)
}

/// Converts every named part in a `FormaSceneSession` into Y-up `MeshData`, binds all parts to
/// Aetheria's 22-bone `WorldSkeleton` (`AutoWeightMode::GeodesicVoxel` via `rig-core` GVB), exports a verified skinned +
/// animated `.glb`, and returns `(glb_bytes, verification, rest_skel, total_height_m)`.
pub fn forma_auto_rig_scene_with_materials(
    sess: &FormaSceneSession,
    style_hint: Option<&str>,
    material_sys: Option<&MaterialSystem>,
) -> Result<(Vec<u8>, RiggedGlbVerification, WorldSkeleton, f32), String> {
    forma_auto_rig_scene_with_groups(sess, style_hint, material_sys, None)
}

/// Like [`forma_auto_rig_scene_with_materials`], plus optional explicit `rig_groups` map
/// (`part_name -> bone_or_rig_group_hint`) from `ConstructionBuildResult::rig_groups`.
pub fn forma_auto_rig_scene_with_groups(
    sess: &FormaSceneSession,
    style_hint: Option<&str>,
    material_sys: Option<&MaterialSystem>,
    rig_groups: Option<&std::collections::BTreeMap<String, String>>,
) -> Result<(Vec<u8>, RiggedGlbVerification, WorldSkeleton, f32), String> {
    let mut part_names: Vec<String> = sess.scene.part_names();
    part_names.sort();
    if part_names.is_empty() {
        return Err("[CHECK] forma_auto_rig_scene: scene has no named parts".into());
    }

    let registry = PresetRegistry::builtin();
    let empty_overrides = std::collections::BTreeMap::new();
    let mut converted: Vec<(
        String,
        Option<String>,
        MeshData,
        [f32; 4],
        f32,
        f32,
        [f32; 3],
        &'static str,
        &'static [BoneId],
    )> = Vec::with_capacity(part_names.len());
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    let mut conditioned_parts: Vec<forma_core::PolyMesh> = Vec::with_capacity(part_names.len());

    for name in &part_names {
        let Ok(poly) = sess.scene.get_part(name) else {
            continue;
        };
        let group = sess.scene.part_group(name).map(str::to_string);
        let (color, metallic, roughness, emissive) = poly
            .materials
            .first()
            .map(|m| (m.color, m.metallic, m.roughness, m.emissive))
            .unwrap_or(([0.75, 0.75, 0.78, 1.0], 0.05, 0.55, [0.0; 3]));
        // Route generated Forma parts through repair + subsurf + cotangent fairing, then Forma LSCM unwrap
        // BEFORE texture baking and GVB skinning (so UVs, tangents, baked texels, and skin weights align 1:1).
        let mut conditioned = condition_forma_part_for_rig(name, poly);
        let has_uvs = !conditioned.faces.is_empty()
            && conditioned
                .faces
                .iter()
                .all(|f| f.uvs.len() == f.verts.len() && !f.uvs.is_empty());
        let wants_bake = if let Some(sys) = material_sys {
            resolve_binding(
                sys,
                &registry,
                &conditioned,
                Some(name),
                group.as_deref(),
                &empty_overrides,
            )?
            .is_some()
        } else {
            part_wants_texture(name, metallic, emissive)
        };
        if !has_uvs && wants_bake {
            forma_core::uv::unwrap_lscm_with_policy(
                &mut conditioned,
                45.0,
                0.015,
                forma_core::uv_policy::UvPolicy::baseline(),
            )
            .map_err(|e| format!("[CHECK] Forma unwrap failed on part {name}: {e}"))?;
        }
        let mesh = poly_mesh_to_mesh_data(&conditioned);
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            continue;
        }
        for v in &mesh.vertices {
            min_y = min_y.min(v.pos[1]);
            max_y = max_y.max(v.pos[1]);
        }
        let rig_hint = rig_groups
            .and_then(|m| m.get(name.as_str()))
            .map(String::as_str)
            .unwrap_or(name.as_str());
        let (bone, allowed) = infer_bone_binding(rig_hint);
        converted.push((
            name.clone(),
            group,
            mesh,
            color,
            metallic,
            roughness,
            emissive,
            bone,
            allowed,
        ));
        conditioned_parts.push(conditioned);
    }
    if converted.is_empty() {
        return Err("[CHECK] forma_auto_rig_scene: all scene parts are empty".into());
    }

    // Ground character cleanly at y = 0 if slightly shifted
    if min_y.is_finite() && min_y.abs() > 1e-4 {
        for (_, _, mesh, ..) in &mut converted {
            for v in &mut mesh.vertices {
                v.pos[1] -= min_y;
            }
        }
        max_y -= min_y;
    }
    let total_h = max_y.clamp(0.4, 3.0);
    let props = RigProportions::for_preset("aria", style_hint);
    let canonical_h = (props.pelvis_height
        + props.spine_lower_len
        + props.spine_upper_len
        + props.neck_len
        + props.head_radius * 1.85)
        .max(0.8);
    let scale = (total_h / canonical_h).clamp(0.4, 2.2);
    let rest_skel = WorldSkeleton::solve(&SkeletonPose::default(), props, scale);

    struct EncodedPartMaps {
        albedo_png: Option<Vec<u8>>,
        normal_png: Option<Vec<u8>>,
        orm_png: Option<Vec<u8>>,
        ao_png: Option<Vec<u8>>,
        emissive_png: Option<Vec<u8>>,
        height_png: Option<Vec<u8>>,
        opacity_png: Option<Vec<u8>>,
        opacity_is_blend: bool,
        corner_tangents: Option<Vec<Vec<[f32; 4]>>>,
        toon: Option<material_core::ToonOverride>,
    }

    let encode_baked = |maps: material_core::BakedMaterialMaps,
                        toon: Option<material_core::ToonOverride>|
     -> Result<EncodedPartMaps, String> {
        let opacity_has_alpha = maps
            .opacity_map
            .as_ref()
            .is_some_and(|om| om.pixels.iter().any(|&v| v < 255));
        let opacity_is_blend = maps
            .opacity_map
            .as_ref()
            .is_some_and(|om| om.pixels.iter().any(|&v| v > 0 && v < 255));
        Ok(EncodedPartMaps {
            albedo_png: Some(maps.albedo.encode_png()?),
            normal_png: Some(maps.normal.encode_png()?),
            orm_png: Some(maps.orm.encode_png()?),
            ao_png: match maps.ao_map {
                Some(ref am)
                    if am.pixels.first().is_some_and(|&f0| am.pixels.iter().any(|&v| v != f0)) =>
                {
                    Some(am.encode_png()?)
                }
                _ => None,
            },
            emissive_png: match maps.emissive {
                Some(em) => Some(em.encode_png()?),
                None => None,
            },
            height_png: match maps.height_map {
                Some(ref hm)
                    if hm.pixels.first().is_some_and(|&f0| hm.pixels.iter().any(|&v| v != f0)) =>
                {
                    Some(hm.encode_png()?)
                }
                _ => None,
            },
            // `bake_material` already writes dilated `opacity_map` into `albedo.pixels[i * 4 + 3]` (`albedo.a`).
            // Keep `opacity_png: None` when `albedo_png` is present to avoid `opacity * opacity` double-attenuation (F-03).
            opacity_png: None,
            opacity_is_blend: opacity_has_alpha && opacity_is_blend,
            corner_tangents: Some(maps.corner_tangents),
            toon,
        })
    };

    let mut part_textures: Vec<EncodedPartMaps> = Vec::with_capacity(converted.len());
    for ((name, group, mesh, color, metallic, _, emissive, _, _), poly) in
        converted.iter_mut().zip(conditioned_parts.iter())
    {
        let tex = if let Some(sys) = material_sys {
            match bake_part_with_material_system(
                name,
                group.as_deref(),
                poly,
                *color,
                sys,
                &registry,
            )? {
                Some((maps, toon)) => encode_baked(maps, toon)?,
                None => EncodedPartMaps {
                    albedo_png: None,
                    normal_png: None,
                    orm_png: None,
                    ao_png: None,
                    emissive_png: None,
                    height_png: None,
                    opacity_png: None,
                    opacity_is_blend: false,
                    corner_tangents: None,
                    toon: None,
                },
            }
        } else {
            match bake_part_maps_for_studio(name, poly, *color, *metallic, *emissive)? {
                Some(maps) => encode_baked(maps, None)?,
                None => EncodedPartMaps {
                    albedo_png: paint_procedural_part_texture_png(
                        name, *color, *metallic, *emissive,
                    ),
                    normal_png: None,
                    orm_png: None,
                    ao_png: None,
                    emissive_png: None,
                    height_png: None,
                    opacity_png: None,
                    opacity_is_blend: false,
                    corner_tangents: None,
                    toon: None,
                },
            }
        };
        if let Some(ref cts) = tex.corner_tangents {
            let mut v_cursor = 0usize;
            for (fi, face) in poly.faces.iter().enumerate() {
                if poly.triangulate_face_corners(fi).is_empty() {
                    continue;
                }
                let face_tans = cts.get(fi);
                for ci in 0..face.verts.len() {
                    if let (Some(v), Some(t)) = (
                        mesh.vertices.get_mut(v_cursor),
                        face_tans.and_then(|ft| ft.get(ci)),
                    ) {
                        // Forma Z-up [tx, ty, tz, w] -> Aetheria Y-up [tx, tz, -ty, w] (proper rotation).
                        v.tangent = [t[0], t[2], -t[1], t[3]];
                    }
                    v_cursor += 1;
                }
            }
        }
        part_textures.push(tex);
    }

    let rig_parts: Vec<RiggedGlbPart<'_>> = converted
        .iter()
        .zip(part_textures.iter())
        .zip(conditioned_parts.iter())
        .map(
            |(((name, _, mesh, color, metallic, roughness, emissive, bone, allowed), maps), poly)| {
                let mut mtoon = build_mtoon_spec_for_part(
                    name,
                    *color,
                    *metallic,
                    *emissive,
                    maps.albedo_png.is_some(),
                    style_hint,
                );
                if let Some(ref ovr) = maps.toon {
                    apply_toon_override(&mut mtoon, ovr);
                }
                let part_double_sided = poly.faces.iter().any(|f| {
                    poly.materials
                        .get(f.mat_id as usize)
                        .is_some_and(|m| m.double_sided)
                });
                RiggedGlbPart {
                    name: name.as_str(),
                    mesh,
                    base_color_rgba: *color,
                    metallic: *metallic,
                    roughness: *roughness,
                    primary_bone: Some(*bone),
                    emissive_rgb: *emissive,
                    projected: false,
                    back_uv: None,
                    part_texture_png: maps.albedo_png.as_deref(),
                    normal_texture_png: maps.normal_png.as_deref(),
                    orm_texture_png: maps.orm_png.as_deref(),
                    emissive_texture_png: maps.emissive_png.as_deref(),
                    height_texture_png: maps.height_png.as_deref(),
                    ao_texture_png: maps.ao_png.as_deref(),
                    opacity_texture_png: maps.opacity_png.as_deref(),
                    alpha_cutoff: if !maps.opacity_is_blend && maps.opacity_png.is_some() {
                        Some(0.5)
                    } else {
                        None
                    },
                    alpha_blend: maps.opacity_is_blend || (maps.albedo_png.is_none() && color[3] < 0.99),
                    double_sided: part_double_sided,
                    normal_scale: 1.0,
                    ao_strength: 1.0,
                    allowed_bones: Some(*allowed),
                    mtoon: Some(mtoon),
                }
            },
        )
        .collect();

    let glb = export_rigged_character_glb_textured(
        &rig_parts,
        &rest_skel,
        AutoWeightMode::GeodesicVoxel,
        None,
    )?;
    let ver = verify_rigged_glb_bytes(&glb, "forma_auto_rigged.glb")?;
    Ok((glb, ver, rest_skel, total_h))
}

/// Auto-rigs ANY non-humanoid or arbitrary `FormaSceneSession` onto an arbitrary `rig_core::RigSkeleton`
/// using per-part Geodesic Voxel Binding (GVB) and exports a verified skinned `.glb` via `rig_core_bridge`.
pub fn forma_auto_rig_arbitrary_scene(
    sess: &FormaSceneSession,
    skeleton: &rig_core::RigSkeleton,
) -> Result<(Vec<u8>, RiggedGlbVerification), String> {
    let mut part_names = sess.scene.part_names();
    part_names.sort();
    if part_names.is_empty() {
        return Err("[CHECK] forma_auto_rig_arbitrary_scene: scene has no named parts".into());
    }
    let mut meshes = std::collections::BTreeMap::new();
    let mut rig = rig_core::RigSystem::new();
    rig.skeleton = skeleton.clone();
    for name in &part_names {
        if let Ok(poly) = sess.scene.get_part(name) {
            if !poly.verts.is_empty() && !poly.faces.is_empty() {
                let binding = rig_core::gvb::bind_forma_mesh_geodesic_voxel(
                    name,
                    poly,
                    &rig.skeleton,
                    None,
                    24,
                    3.0,
                )?;
                rig.bindings.insert(name.clone(), binding);
                meshes.insert(name.clone(), (**poly).clone());
            }
        }
    }
    if meshes.is_empty() {
        return Err("[CHECK] forma_auto_rig_arbitrary_scene: all scene parts are empty".into());
    }
    let glb = aetheria_render::rig_core_bridge::export_arbitrary_rig_glb_bytes(&meshes, &rig)?;
    let ver = verify_rigged_glb_bytes(&glb, "forma_arbitrary_rigged.glb")?;
    Ok((glb, ver))
}

/// Renders `yaws_deg.len()` side-by-side square panels of the rigged character using `PreviewOptions::default()` (NprV2).
pub fn render_rigged_character_preview_png(
    glb_bytes: &[u8],
    rest_skel: &WorldSkeleton,
    height_m: f32,
    panel_px: u32,
    yaws_deg: &[f32],
) -> Result<Vec<u8>, String> {
    render_rigged_character_preview_png_with_options(
        glb_bytes,
        rest_skel,
        height_m,
        panel_px,
        yaws_deg,
        &PreviewOptions::default(),
    )
}

/// Renders `yaws_deg.len()` side-by-side square panels of the rigged character with explicit `PreviewOptions`.
pub fn render_rigged_character_preview_png_with_options(
    glb_bytes: &[u8],
    rest_skel: &WorldSkeleton,
    height_m: f32,
    panel_px: u32,
    yaws_deg: &[f32],
    opts: &PreviewOptions,
) -> Result<Vec<u8>, String> {
    let model = LoadedGltfModel::load_from_bytes(glb_bytes, "image_to_3d_preview.glb")?;
    let mut renderer = RigRenderer::new()?;
    renderer.apply_spec_render_settings(None, None, opts.profile);
    ensure_shared_meshes(&mut renderer);
    let face = FaceState::default();
    let panel = panel_px.clamp(128, 1024);
    let n = yaws_deg.len().max(1) as u32;
    // `emit_gltf_actor` normalizes rendered actor height to `1.65 * scale` metres (with feet at y=0).
    let _ = height_m;
    let render_h = 1.65f32;
    let cam = Camera3D {
        eye: Vec3::new(0.0, render_h * 0.54, render_h * 2.55),
        target: Vec3::new(0.0, render_h * 0.51, 0.0),
        fov_deg: 31.0,
        ..Default::default()
    };
    let bg = opts.bg;
    let light = opts.light_dir;

    let row_bytes = (panel * n * 4) as usize;
    let mut sheet = vec![0u8; row_bytes * panel as usize];
    for (i, yaw) in yaws_deg.iter().enumerate() {
        let mut items = Vec::new();
        emit_gltf_actor(
            "image_to_3d_preview",
            &model,
            rest_skel,
            Vec3::ZERO,
            Vec3::ZERO,
            *yaw,
            1.0,
            0.0,
            0.0,
            "idle",
            None,
            &face,
            &mut renderer,
            &mut items,
        );
        if items.is_empty() {
            return Err("[CHECK] MToon preview produced no draw items".into());
        }
        let rgba = renderer.render_frame_rgba(panel, panel, bg, light, &cam, &items)?;
        let src_row = (panel * 4) as usize;
        for y in 0..panel as usize {
            let dst = y * row_bytes + i * src_row;
            sheet[dst..dst + src_row].copy_from_slice(&rgba[y * src_row..(y + 1) * src_row]);
        }
    }
    encode_rgba_png(panel * n, panel, sheet)
}
