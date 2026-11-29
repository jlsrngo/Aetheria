//! 3D-Stickman & 2.5D Ghibli Chibi character builder and preset catalog
//! (`kribo`, `habibie`, `bos`, `nadia`, `sari`, `raka`) with `StyleOverride` support.

use crate::face_atlas::GlassesStyle;
use crate::mesh;
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::schema::{derive_cel_shadow, parse_hex_rgba, StyleOverride};
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

pub const MESH_SPHERE: u64 = 1001;
pub const MESH_CAPSULE_UNIT: u64 = 1002;
pub const MESH_LIMB_UNIT: u64 = 1003;
pub const MESH_BOX_UNIT: u64 = 1004;
pub const MESH_FACE_PATCH: u64 = 1005;
pub const MESH_GROUND_QUAD: u64 = 1006;
pub const MESH_QUAD_25D: u64 = 1007;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HairStyle {
    None,
    Afro,
    NeatPart,
    SweptBack,
    Hijab,
    Ponytail,
    Jambul,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterPresetInfo {
    pub id: String,
    pub label: String,
    pub description: String,
    pub hair_style: HairStyle,
    pub default_glasses: bool,
    pub shirt_hex: String,
    pub pants_hex: String,
    pub hair_hex: String,
}

#[derive(Debug, Clone)]
pub struct CharacterStyle {
    pub skin: [f32; 4],
    pub hair: [f32; 4],
    pub shirt: [f32; 4],
    pub bowtie: [f32; 4],
    pub pants: [f32; 4],
    pub shoes: [f32; 4],
    pub outline: [f32; 4],
    pub hair_style: HairStyle,
    pub glasses: GlassesStyle,
    pub has_bowtie: bool,
    pub is_mannequin: bool,
    pub has_hero_cloth: bool,
    pub has_sword: bool,
    pub scarf: [f32; 4],
    pub cape: [f32; 4],
}

pub fn list_character_presets() -> Vec<CharacterPresetInfo> {
    vec![
        CharacterPresetInfo {
            id: "aria".into(),
            label: "Aria (Anime Hero + Fisika Kain)".into(),
            description: "Proporsi anime 6.5 kepala dengan syal merah & jubah teal berfisika gravitasi Verlet + pedang".into(),
            hair_style: HairStyle::NeatPart,
            default_glasses: false,
            shirt_hex: "#7c553b".into(),
            pants_hex: "#3a3f4a".into(),
            hair_hex: "#4a2e22".into(),
        },
        CharacterPresetInfo {
            id: "mannequin".into(),
            label: "Mannequin (Patokan Gerak)".into(),
            description: "Manekin studio netral 22 sendi untuk patokan gerak manual & tempelan desain karakter LLM".into(),
            hair_style: HairStyle::None,
            default_glasses: false,
            shirt_hex: "#c9c4bc".into(),
            pants_hex: "#b5b0a8".into(),
            hair_hex: "#cf6613".into(),
        },
        CharacterPresetInfo {
            id: "kribo".into(),
            label: "Kribo".into(),
            description: "Ikonik 3D-stickman berambut afro membal, baju abu gelap, dasi kupu-kupu teal".into(),
            hair_style: HairStyle::Afro,
            default_glasses: false,
            shirt_hex: "#2c2e34".into(),
            pants_hex: "#a4a8ae".into(),
            hair_hex: "#231c19".into(),
        },
        CharacterPresetInfo {
            id: "habibie".into(),
            label: "Habibie".into(),
            description: "Kacamata bulat, rambut rapi belah pinggir, jaket krem, dasi biru tua".into(),
            hair_style: HairStyle::NeatPart,
            default_glasses: true,
            shirt_hex: "#ece6d8".into(),
            pants_hex: "#364559".into(),
            hair_hex: "#2b2420".into(),
        },
        CharacterPresetInfo {
            id: "bos".into(),
            label: "Bos".into(),
            description: "Kacamata kotak, rambut sisir belakang, blazer biru batu, dasi merah marun".into(),
            hair_style: HairStyle::SweptBack,
            default_glasses: true,
            shirt_hex: "#374b63".into(),
            pants_hex: "#2a2e36".into(),
            hair_hex: "#3a3533".into(),
        },
        CharacterPresetInfo {
            id: "nadia".into(),
            label: "Nadia".into(),
            description: "Hijab Ghibli lembut dengan pegas kain, kardigan hijau sage, celana krem hangat".into(),
            hair_style: HairStyle::Hijab,
            default_glasses: false,
            shirt_hex: "#73947a".into(),
            pants_hex: "#ded5c4".into(),
            hair_hex: "#c99b8c".into(),
        },
        CharacterPresetInfo {
            id: "sari".into(),
            label: "Sari".into(),
            description: "Rambut kuncir samping membal, sweater koral cerah, celana denim".into(),
            hair_style: HairStyle::Ponytail,
            default_glasses: false,
            shirt_hex: "#d96c5b".into(),
            pants_hex: "#466280".into(),
            hair_hex: "#32221c".into(),
        },
        CharacterPresetInfo {
            id: "raka".into(),
            label: "Raka".into(),
            description: "Rambut jambul dinamis, hoodie kuning oker, jogger arang".into(),
            hair_style: HairStyle::Jambul,
            default_glasses: false,
            shirt_hex: "#d49a38".into(),
            pants_hex: "#383b42".into(),
            hair_hex: "#241d19".into(),
        },
    ]
}

pub fn resolve_character_style(preset: &str, ov: Option<&StyleOverride>) -> CharacterStyle {
    let mut st = match preset.trim().to_ascii_lowercase().as_str() {
        "aria" | "hero" | "anime_hero" => CharacterStyle {
            skin: parse_hex_rgba("#f5d6be", [0.96, 0.84, 0.75, 1.0]),
            hair: parse_hex_rgba("#4a2e22", [0.29, 0.18, 0.13, 1.0]),
            shirt: parse_hex_rgba("#7c553b", [0.49, 0.33, 0.23, 1.0]),
            bowtie: parse_hex_rgba("#b8292f", [0.72, 0.16, 0.18, 1.0]),
            pants: parse_hex_rgba("#3a3f4a", [0.23, 0.25, 0.29, 1.0]),
            shoes: parse_hex_rgba("#6e452a", [0.43, 0.27, 0.16, 1.0]),
            outline: parse_hex_rgba("#241a16", [0.14, 0.10, 0.09, 1.0]),
            hair_style: HairStyle::NeatPart,
            glasses: GlassesStyle::None,
            has_bowtie: false,
            is_mannequin: false,
            has_hero_cloth: true,
            has_sword: true,
            scarf: parse_hex_rgba("#c92a2a", [0.79, 0.16, 0.16, 1.0]),
            cape: parse_hex_rgba("#2d828a", [0.18, 0.51, 0.54, 1.0]),
        },
        "mannequin" | "manekin" | "dummy" => CharacterStyle {
            skin: parse_hex_rgba("#dbd6ce", [0.86, 0.84, 0.81, 1.0]),
            hair: parse_hex_rgba("#cf6613", [0.81, 0.40, 0.07, 1.0]),
            shirt: parse_hex_rgba("#c9c4bc", [0.79, 0.77, 0.74, 1.0]),
            bowtie: parse_hex_rgba("#cf6613", [0.81, 0.40, 0.07, 1.0]),
            pants: parse_hex_rgba("#b5b0a8", [0.71, 0.69, 0.66, 1.0]),
            shoes: parse_hex_rgba("#524d47", [0.32, 0.30, 0.28, 1.0]),
            outline: parse_hex_rgba("#2f2a26", [0.18, 0.16, 0.15, 1.0]),
            hair_style: HairStyle::None,
            glasses: GlassesStyle::None,
            has_bowtie: false,
            is_mannequin: true,
            has_hero_cloth: false,
            has_sword: false,
            scarf: [0.79, 0.16, 0.16, 1.0],
            cape: [0.18, 0.51, 0.54, 1.0],
        },
        "habibie" => CharacterStyle {
            skin: parse_hex_rgba("#f5d4b8", [0.96, 0.83, 0.72, 1.0]),
            hair: parse_hex_rgba("#2b2420", [0.17, 0.14, 0.13, 1.0]),
            shirt: parse_hex_rgba("#ece6d8", [0.92, 0.90, 0.85, 1.0]),
            bowtie: parse_hex_rgba("#2c4c7c", [0.17, 0.30, 0.49, 1.0]),
            pants: parse_hex_rgba("#364559", [0.21, 0.27, 0.35, 1.0]),
            shoes: parse_hex_rgba("#3a2b22", [0.23, 0.17, 0.13, 1.0]),
            outline: parse_hex_rgba("#2a201c", [0.16, 0.13, 0.11, 1.0]),
            hair_style: HairStyle::NeatPart,
            glasses: GlassesStyle::Round,
            has_bowtie: true,
            is_mannequin: false,
            has_hero_cloth: false,
            has_sword: false,
            scarf: [0.79, 0.16, 0.16, 1.0],
            cape: [0.18, 0.51, 0.54, 1.0],
        },
        "bos" => CharacterStyle {
            skin: parse_hex_rgba("#f1cdb1", [0.95, 0.80, 0.69, 1.0]),
            hair: parse_hex_rgba("#3a3533", [0.23, 0.21, 0.20, 1.0]),
            shirt: parse_hex_rgba("#374b63", [0.22, 0.29, 0.39, 1.0]),
            bowtie: parse_hex_rgba("#8e2c34", [0.56, 0.17, 0.20, 1.0]),
            pants: parse_hex_rgba("#2a2e36", [0.16, 0.18, 0.21, 1.0]),
            shoes: parse_hex_rgba("#1f1c1b", [0.12, 0.11, 0.11, 1.0]),
            outline: parse_hex_rgba("#241c18", [0.14, 0.11, 0.09, 1.0]),
            hair_style: HairStyle::SweptBack,
            glasses: GlassesStyle::Square,
            has_bowtie: true,
            is_mannequin: false,
            has_hero_cloth: false,
            has_sword: false,
            scarf: [0.79, 0.16, 0.16, 1.0],
            cape: [0.18, 0.51, 0.54, 1.0],
        },
        "nadia" => CharacterStyle {
            skin: parse_hex_rgba("#f4d5be", [0.96, 0.84, 0.75, 1.0]),
            hair: parse_hex_rgba("#c99b8c", [0.79, 0.61, 0.55, 1.0]),
            shirt: parse_hex_rgba("#73947a", [0.45, 0.58, 0.48, 1.0]),
            bowtie: parse_hex_rgba("#e5c4a8", [0.90, 0.77, 0.66, 1.0]),
            pants: parse_hex_rgba("#ded5c4", [0.87, 0.84, 0.77, 1.0]),
            shoes: parse_hex_rgba("#6e4e3d", [0.43, 0.31, 0.24, 1.0]),
            outline: parse_hex_rgba("#2f231e", [0.18, 0.14, 0.12, 1.0]),
            hair_style: HairStyle::Hijab,
            glasses: GlassesStyle::None,
            has_bowtie: false,
            is_mannequin: false,
            has_hero_cloth: false,
            has_sword: false,
            scarf: [0.79, 0.16, 0.16, 1.0],
            cape: [0.18, 0.51, 0.54, 1.0],
        },
        "sari" => CharacterStyle {
            skin: parse_hex_rgba("#f5d4bc", [0.96, 0.83, 0.74, 1.0]),
            hair: parse_hex_rgba("#32221c", [0.20, 0.13, 0.11, 1.0]),
            shirt: parse_hex_rgba("#d96c5b", [0.85, 0.42, 0.36, 1.0]),
            bowtie: parse_hex_rgba("#f2d06b", [0.95, 0.82, 0.42, 1.0]),
            pants: parse_hex_rgba("#466280", [0.27, 0.38, 0.50, 1.0]),
            shoes: parse_hex_rgba("#ece7df", [0.93, 0.91, 0.87, 1.0]),
            outline: parse_hex_rgba("#2a201c", [0.16, 0.13, 0.11, 1.0]),
            hair_style: HairStyle::Ponytail,
            glasses: GlassesStyle::None,
            has_bowtie: false,
            is_mannequin: false,
            has_hero_cloth: false,
            has_sword: false,
            scarf: [0.79, 0.16, 0.16, 1.0],
            cape: [0.18, 0.51, 0.54, 1.0],
        },
        "raka" => CharacterStyle {
            skin: parse_hex_rgba("#ecc6a4", [0.93, 0.78, 0.64, 1.0]),
            hair: parse_hex_rgba("#241d19", [0.14, 0.11, 0.10, 1.0]),
            shirt: parse_hex_rgba("#d49a38", [0.83, 0.60, 0.22, 1.0]),
            bowtie: parse_hex_rgba("#2c2e34", [0.17, 0.18, 0.20, 1.0]),
            pants: parse_hex_rgba("#383b42", [0.22, 0.23, 0.26, 1.0]),
            shoes: parse_hex_rgba("#c94338", [0.79, 0.26, 0.22, 1.0]),
            outline: parse_hex_rgba("#2a201c", [0.16, 0.13, 0.11, 1.0]),
            hair_style: HairStyle::Jambul,
            glasses: GlassesStyle::None,
            has_bowtie: false,
            is_mannequin: false,
            has_hero_cloth: false,
            has_sword: false,
            scarf: [0.79, 0.16, 0.16, 1.0],
            cape: [0.18, 0.51, 0.54, 1.0],
        },
        _ => CharacterStyle {
            // Default: iconic `kribo`
            skin: parse_hex_rgba("#f4d5ba", [0.96, 0.84, 0.73, 1.0]),
            hair: parse_hex_rgba("#231c19", [0.14, 0.11, 0.10, 1.0]),
            shirt: parse_hex_rgba("#2c2e34", [0.17, 0.18, 0.20, 1.0]),
            bowtie: parse_hex_rgba("#448a90", [0.27, 0.54, 0.56, 1.0]),
            pants: parse_hex_rgba("#a4a8ae", [0.64, 0.66, 0.68, 1.0]),
            shoes: parse_hex_rgba("#35302e", [0.21, 0.19, 0.18, 1.0]),
            outline: parse_hex_rgba("#2a201c", [0.16, 0.13, 0.11, 1.0]),
            hair_style: HairStyle::Afro,
            glasses: GlassesStyle::None,
            has_bowtie: true,
            is_mannequin: false,
            has_hero_cloth: false,
            has_sword: false,
            scarf: [0.79, 0.16, 0.16, 1.0],
            cape: [0.18, 0.51, 0.54, 1.0],
        },
    };

    if let Some(o) = ov {
        if let Some(ref s) = o.skin { st.skin = parse_hex_rgba(s, st.skin); }
        if let Some(ref s) = o.hair { st.hair = parse_hex_rgba(s, st.hair); }
        if let Some(ref s) = o.shirt { st.shirt = parse_hex_rgba(s, st.shirt); }
        if let Some(ref s) = o.bowtie {
            st.bowtie = parse_hex_rgba(s, st.bowtie);
            st.has_bowtie = true;
        }
        if let Some(ref s) = o.pants { st.pants = parse_hex_rgba(s, st.pants); }
        if let Some(ref s) = o.shoes { st.shoes = parse_hex_rgba(s, st.shoes); }
        if let Some(ref s) = o.outline { st.outline = parse_hex_rgba(s, st.outline); }
        if let Some(g) = o.glasses {
            st.glasses = if g { GlassesStyle::Round } else { GlassesStyle::None };
        }
        if let Some(ref hs) = o.hair_style {
            st.hair_style = match hs.to_ascii_lowercase().as_str() {
                "none" | "bald" => HairStyle::None,
                "afro" => HairStyle::Afro,
                "neat_part" | "neat" => HairStyle::NeatPart,
                "swept_back" | "swept" => HairStyle::SweptBack,
                "hijab" => HairStyle::Hijab,
                "ponytail" => HairStyle::Ponytail,
                "jambul" => HairStyle::Jambul,
                _ => st.hair_style,
            };
        }
    }
    st
}

/// Uploads the shared primitive meshes used by all characters and stages once per `RigRenderer`.
pub fn ensure_shared_meshes(renderer: &mut RigRenderer) {
    if !renderer.has_mesh(MESH_SPHERE) {
        renderer.upload_mesh(MESH_SPHERE, &mesh::uv_sphere(1.0, 20, 28));
    }
    if !renderer.has_mesh(MESH_CAPSULE_UNIT) {
        renderer.upload_mesh(MESH_CAPSULE_UNIT, &mesh::capsule(0.5, 1.0, 20, 6, true));
    }
    if !renderer.has_mesh(MESH_LIMB_UNIT) {
        // Anatomically tapered proximal (0.52 at p0: hip/shoulder/knee/elbow) -> distal (0.44 at p1: knee/elbow/ankle/wrist)
        renderer.upload_mesh(MESH_LIMB_UNIT, &mesh::tapered_limb(0.52, 0.44, 1.0, 16));
    }
    if !renderer.has_mesh(MESH_BOX_UNIT) {
        renderer.upload_mesh(MESH_BOX_UNIT, &mesh::box_mesh([0.5, 0.5, 0.5]));
    }
    if !renderer.has_mesh(MESH_FACE_PATCH) {
        renderer.upload_mesh(
            MESH_FACE_PATCH,
            &mesh::curved_face_patch(1.0, 0.94, 0.78, 18, 18),
        );
    }
    if !renderer.has_mesh(MESH_GROUND_QUAD) {
        renderer.upload_mesh(MESH_GROUND_QUAD, &mesh::ground_quad(0.5, 0.5));
    }
    if !renderer.has_mesh(MESH_QUAD_25D) {
        renderer.upload_mesh(MESH_QUAD_25D, &mesh::quad_25d(1.0, 1.0));
    }
}

fn toon_item(mesh_key: u64, model: Mat4, color: [f32; 4], outline: [f32; 4], outline_w: f32) -> DrawItem {
    DrawItem {
        mesh_key,
        model,
        base_color: color,
        shadow_color: derive_cel_shadow(color),
        outline_color: outline,
        outline_width: outline_w,
        rim_strength: 0.52,
        fog_strength: 0.15,
        texture_key: None,
        kind: DrawKind::Toon,
    }
}

/// Generates all 3D toon body, limb, hair, bowtie, shoe, curved-2D-face, and contact shadow draw items.
pub fn build_character_draw_items(
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    hair_spring_offset: Vec3,
    bowtie_spring_offset: Vec3,
    face_tex_key: u64,
    out: &mut Vec<DrawItem>,
) {
    let s = skel.scale;
    let ow = 0.011 * s;
    let ol = style.outline;

    let pelvis = skel.bone_pos(BoneId::Pelvis);
    let spine_lo = skel.bone_pos(BoneId::SpineLower);
    let neck = skel.bone_pos(BoneId::Neck);
    let head = skel.bone_pos(BoneId::Head);
    let head_rot = skel.bone_rot(BoneId::Head);
    let chest_rot = skel.bone_rot(BoneId::SpineUpper);
    let root_fwd = (skel.bone_rot(BoneId::Root) * Vec3::Z).normalize();

    // 1. Soft radial contact shadow under character pelvis on y = 0.004
    out.push(DrawItem {
        mesh_key: MESH_GROUND_QUAD,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(0.84 * s, 1.0, 0.68 * s),
            Quat::IDENTITY,
            Vec3::new(pelvis.x, 0.004, pelvis.z),
        ),
        base_color: [0.12, 0.10, 0.16, 0.44],
        shadow_color: [0.12, 0.10, 0.16, 0.44],
        outline_color: [0.0; 4],
        outline_width: 0.0,
        rim_strength: 0.0,
        fog_strength: 0.0,
        texture_key: None,
        kind: DrawKind::ContactShadow,
    });

    // 2. Pelvis shorts/hips sphere (tucked neatly under shirt) + smooth tapered torso (shirt)
    out.push(toon_item(
        MESH_SPHERE,
        Mat4::from_scale_rotation_translation(
            Vec3::new(0.140 * s, 0.098 * s, 0.100 * s),
            skel.bone_rot(BoneId::Pelvis),
            pelvis + skel.bone_rot(BoneId::Pelvis) * Vec3::new(0.0, 0.024 * s, 0.008 * s),
        ),
        style.pants,
        ol,
        ow,
    ));
    let torso_mid = (spine_lo + neck) * 0.5;
    let torso_h = (neck - spine_lo).length().max(0.22 * s);
    let sq = skel.squash_stretch;
    out.push(toon_item(
        MESH_SPHERE,
        Mat4::from_scale_rotation_translation(
            Vec3::new(0.165 * s * sq.x, torso_h * 0.62 * sq.y, 0.125 * s * sq.z),
            chest_rot,
            torso_mid,
        ),
        style.shirt,
        ol,
        ow,
    ));

    // 3. Neck & Head sphere (with subtle cartoon/anime squash-and-stretch on jump/run impacts)
    out.push(toon_item(
        MESH_LIMB_UNIT,
        WorldSkeleton::segment_matrix(neck - Vec3::new(0.0, 0.02 * s, 0.0), head - Vec3::new(0.0, 0.08 * s, 0.0), root_fwd, 0.078 * s),
        style.skin,
        ol,
        ow * 0.7,
    ));
    let head_r = skel.props.head_radius * s;
    let head_sq = Vec3::ONE.lerp(sq, 0.55);
    out.push(toon_item(
        MESH_SPHERE,
        Mat4::from_scale_rotation_translation(Vec3::splat(head_r) * head_sq, head_rot, head),
        style.skin,
        ol,
        ow * 1.15,
    ));

    // Cute side ears (covered smoothly when wearing a hijab)
    if style.hair_style != HairStyle::Hijab {
        for side in [-1.0f32, 1.0f32] {
            let ear_pos = head + head_rot * Vec3::new(side * head_r * 0.95, -0.01 * s, 0.0);
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.042 * s, 0.052 * s, 0.032 * s),
                    head_rot,
                    ear_pos,
                ),
                style.skin,
                ol,
                ow * 0.75,
            ));
        }
    }

    // 4. Curved 2D expressive face patch hugging the front of the 3D head
    // (Skip face patch on neutral artist mannequin so head orientation cross/silhouette stays clean)
    if !style.is_mannequin {
        out.push(DrawItem {
            mesh_key: MESH_FACE_PATCH,
            model: Mat4::from_scale_rotation_translation(Vec3::splat(head_r), head_rot, head),
            base_color: [1.0, 1.0, 1.0, 1.0],
            shadow_color: [1.0, 1.0, 1.0, 1.0],
            outline_color: [0.0; 4],
            outline_width: 0.0,
            rim_strength: 0.0,
            fog_strength: 0.0,
            texture_key: Some(face_tex_key),
            kind: DrawKind::FacePatch,
        });
    } else {
        // Subtle articulated artist-mannequin joint balls at shoulders, elbows, knees, and nose guide
        let joint_col = style.hair;
        for b in [
            BoneId::UpperArmL,
            BoneId::ForeArmL,
            BoneId::UpperArmR,
            BoneId::ForeArmR,
            BoneId::ShinL,
            BoneId::ShinR,
        ] {
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(Vec3::splat(0.058 * s), skel.bone_rot(b), skel.bone_pos(b)),
                joint_col,
                ol,
                ow * 0.7,
            ));
        }
        // Small front nose/facing indicator dot on mannequin head so yaw/pitch are immediately obvious
        let nose_pos = head + head_rot * Vec3::new(0.0, -0.01 * s, head_r * 0.96);
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(Vec3::splat(0.028 * s), head_rot, nose_pos),
            joint_col,
            ol,
            ow * 0.55,
        ));
    }

    // 5. Hair / Hijab sculpted silhouette with deterministic spring-bone bounce
    let hair_base = head + hair_spring_offset;
    match style.hair_style {
        HairStyle::None => {}
        HairStyle::Afro => {
            // Iconic multi-lobe volumetric Kribo afro crown framing top/back/sides without blocking face
            let lobes: [([f32; 3], f32); 11] = [
                ([0.0, 0.16, -0.05], 0.195),
                ([-0.15, 0.13, -0.02], 0.155),
                ([0.15, 0.13, -0.02], 0.155),
                ([0.0, 0.24, -0.01], 0.165),
                ([-0.21, 0.02, -0.05], 0.135),
                ([0.21, 0.02, -0.05], 0.135),
                ([-0.12, 0.21, 0.06], 0.125),
                ([0.12, 0.21, 0.06], 0.125),
                ([0.0, 0.06, -0.18], 0.175),
                ([-0.14, -0.02, -0.14], 0.140),
                ([0.14, -0.02, -0.14], 0.140),
            ];
            for (off, rad) in lobes {
                let lp = hair_base + head_rot * (Vec3::from_array(off) * s);
                out.push(toon_item(
                    MESH_SPHERE,
                    Mat4::from_scale_rotation_translation(Vec3::splat(rad * s), head_rot, lp),
                    style.hair,
                    ol,
                    ow * 0.9,
                ));
            }
        }
        HairStyle::Hijab => {
            // Sculpted Ghibli hijab hood wrapping crown/back cleanly behind the front face oval + shoulder drape
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(head_r * 1.15, head_r * 1.14, head_r * 1.06),
                    head_rot,
                    hair_base + head_rot * Vec3::new(0.0, 0.015 * s, -0.068 * s),
                ),
                style.hair,
                ol,
                ow,
            ));
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.20 * s, 0.13 * s, 0.16 * s),
                    chest_rot,
                    neck + hair_spring_offset * 0.5 + chest_rot * Vec3::new(0.0, -0.03 * s, -0.01 * s),
                ),
                style.hair,
                ol,
                ow,
            ));
        }
        HairStyle::Ponytail => {
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(head_r * 1.07, head_r * 0.92, head_r * 1.06),
                    head_rot,
                    hair_base + head_rot * Vec3::new(0.0, 0.055 * s, -0.03 * s),
                ),
                style.hair,
                ol,
                ow,
            ));
            let tail_p = hair_base + head_rot * Vec3::new(0.18 * s, 0.02 * s, -0.16 * s);
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.095 * s, 0.155 * s, 0.095 * s),
                    head_rot * Quat::from_rotation_z(-0.35),
                    tail_p,
                ),
                style.hair,
                ol,
                ow * 0.9,
            ));
        }
        HairStyle::Jambul => {
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(head_r * 1.05, head_r * 0.88, head_r * 1.05),
                    head_rot,
                    hair_base + head_rot * Vec3::new(0.0, 0.055 * s, -0.03 * s),
                ),
                style.hair,
                ol,
                ow,
            ));
            let tuft = hair_base + head_rot * Vec3::new(0.02 * s, head_r * 1.04, 0.08 * s);
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.075 * s, 0.125 * s, 0.09 * s),
                    head_rot * Quat::from_rotation_x(0.45),
                    tuft,
                ),
                style.hair,
                ol,
                ow * 0.85,
            ));
        }
        HairStyle::NeatPart | HairStyle::SweptBack => {
            let z_off = if style.hair_style == HairStyle::SweptBack { -0.05 } else { -0.025 };
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(head_r * 1.06, head_r * 0.88, head_r * 1.06),
                    head_rot,
                    hair_base + head_rot * Vec3::new(0.0, 0.06 * s, z_off * s),
                ),
                style.hair,
                ol,
                ow,
            ));
        }
    }

    // 6. Optional Bowtie with subtle spring-bone bounce
    if style.has_bowtie {
        let bt = neck + chest_rot * Vec3::new(0.0, -0.03 * s, 0.115 * s) + bowtie_spring_offset;
        for side in [-1.0f32, 1.0f32] {
            let wing = bt + chest_rot * Vec3::new(side * 0.048 * s, 0.0, 0.0);
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.052 * s, 0.034 * s, 0.026 * s),
                    chest_rot * Quat::from_rotation_z(side * 0.15),
                    wing,
                ),
                style.bowtie,
                ol,
                ow * 0.65,
            ));
        }
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(Vec3::splat(0.024 * s), chest_rot, bt),
            style.bowtie,
            ol,
            ow * 0.55,
        ));
    }

    // 7. Smooth Tapered Arms + Shoulder/Elbow Joint Spheres + Rounded Hands (zero gaps at any angle!)
    for (uarm, farm, hand) in [
        (BoneId::UpperArmL, BoneId::ForeArmL, BoneId::HandL),
        (BoneId::UpperArmR, BoneId::ForeArmR, BoneId::HandR),
    ] {
        let p_sh = skel.bone_pos(uarm);
        let p_el = skel.bone_pos(farm);
        let p_wr = skel.bone_pos(hand);
        if !style.is_mannequin {
            // Flush joint filler spheres matched to limb radii (zero bulging pads or dark action-figure rings)
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(Vec3::splat(0.046 * s), skel.bone_rot(uarm), p_sh),
                style.shirt,
                ol,
                ow * 0.25,
            ));
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(Vec3::splat(0.040 * s), skel.bone_rot(farm), p_el),
                style.shirt,
                ol,
                ow * 0.25,
            ));
        }
        out.push(toon_item(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(p_sh, p_el, root_fwd, 0.095 * s),
            style.shirt,
            ol,
            ow * 0.85,
        ));
        out.push(toon_item(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(p_el, p_wr, root_fwd, 0.082 * s),
            style.shirt,
            ol,
            ow * 0.85,
        ));
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(
                Vec3::splat(0.056 * s),
                skel.bone_rot(hand),
                p_wr,
            ),
            style.skin,
            ol,
            ow * 0.75,
        ));
    }

    // 8. Smooth Tapered Legs + Grounded Rounded Shoes
    for (thigh, shin, foot) in [
        (BoneId::ThighL, BoneId::ShinL, BoneId::FootL),
        (BoneId::ThighR, BoneId::ShinR, BoneId::FootR),
    ] {
        let p_hip = skel.bone_pos(thigh);
        let p_knee = skel.bone_pos(shin);
        let p_ank = skel.bone_pos(foot);
        let f_rot = skel.bone_rot(foot);

        out.push(toon_item(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(p_hip, p_knee, root_fwd, 0.132 * s),
            style.pants,
            ol,
            ow * 0.9,
        ));
        // Flush knee filler sphere so 90° sitting/running bends stay full without a dark horizontal seam when straight
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(Vec3::splat(0.056 * s), skel.bone_rot(shin), p_knee),
            style.pants,
            ol,
            ow * 0.20,
        ));
        out.push(toon_item(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(p_knee, p_ank, root_fwd, 0.115 * s),
            style.pants,
            ol,
            ow * 0.9,
        ));
        // Shoe centered slightly forward so sole rests cleanly on y = 0 when ankle.y = ankle_height
        let shoe_h = skel.props.ankle_height * s;
        let shoe_center = p_ank + f_rot * Vec3::new(0.0, -shoe_h * 0.15, 0.036 * s);
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(
                Vec3::new(0.068 * s, shoe_h * 0.85, 0.105 * s),
                f_rot,
                shoe_center,
            ),
            style.shoes,
            ol,
            ow * 0.85,
        ));
    }

    // 9. Optional Hero Sword in HandR (for `aria` anime hero preset)
    if style.has_sword {
        let hand_r = skel.bone_pos(BoneId::HandR);
        let hand_rot = skel.bone_rot(BoneId::HandR);
        let blade_dir = (hand_rot * Vec3::new(0.0, -0.35, 0.94)).normalize_or_zero();
        let hilt_start = hand_r - blade_dir * (0.12 * s);
        let guard_pos = hand_r + blade_dir * (0.06 * s);
        let blade_tip = hand_r + blade_dir * (0.74 * s);
        // Leather grip
        out.push(toon_item(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(hilt_start, guard_pos, root_fwd, 0.036 * s),
            [0.24, 0.17, 0.13, 1.0],
            ol,
            ow * 0.6,
        ));
        // Crossguard
        out.push(toon_item(
            MESH_BOX_UNIT,
            Mat4::from_scale_rotation_translation(
                Vec3::new(0.16 * s, 0.032 * s, 0.036 * s),
                hand_rot,
                guard_pos,
            ),
            [0.74, 0.77, 0.82, 1.0],
            ol,
            ow * 0.6,
        ));
        // Sleek tapered steel blade
        out.push(toon_item(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(guard_pos, blade_tip, root_fwd, 0.044 * s),
            [0.84, 0.89, 0.95, 1.0],
            ol,
            ow * 0.65,
        ));
    }
}

/// Renders Verlet-physics cloth ribbons (flowing hero red scarf + layered teal shoulder cloak)
/// driven by real 9.81 m/s² gravity, inertia, and traveling wind gusts.
pub fn build_verlet_cloth_draw_items(
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    scarf_nodes: &[Vec3],
    cape_nodes: &[Vec3],
    out: &mut Vec<DrawItem>,
) {
    let s = skel.scale;
    let ow = 0.009 * s;
    let ol = style.outline;
    let root_fwd = (skel.bone_rot(BoneId::Root) * Vec3::Z).normalize();
    let neck = skel.bone_pos(BoneId::Neck);
    let chest_rot = skel.bone_rot(BoneId::SpineUpper);

    // Teal shoulder cowl collar + layered cape segments
    if !cape_nodes.is_empty() {
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(
                Vec3::new(0.22 * s, 0.095 * s, 0.17 * s),
                chest_rot,
                neck + chest_rot * Vec3::new(0.0, -0.04 * s, -0.02 * s),
            ),
            style.cape,
            ol,
            ow,
        ));
        for i in 0..cape_nodes.len().saturating_sub(1) {
            let p0 = cape_nodes[i];
            let p1 = cape_nodes[i + 1];
            let width = (0.21 + i as f32 * 0.032) * s;
            let diff = p1 - p0;
            let len = diff.length().max(0.01);
            let rot = crate::ik::rotation_from_limb_axis(diff / len, root_fwd, false);
            out.push(toon_item(
                MESH_BOX_UNIT,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(width, len * 1.12, 0.038 * s),
                    rot,
                    (p0 + p1) * 0.5,
                ),
                style.cape,
                ol,
                ow * 0.8,
            ));
        }
    }

    // Flowing red scarf collar wrap + Verlet ribbon tail segments
    if !scarf_nodes.is_empty() {
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(
                Vec3::new(0.115 * s, 0.055 * s, 0.115 * s),
                chest_rot,
                neck + chest_rot * Vec3::new(0.0, 0.01 * s, 0.01 * s),
            ),
            style.scarf,
            ol,
            ow * 0.85,
        ));
        for i in 0..scarf_nodes.len().saturating_sub(1) {
            let p0 = scarf_nodes[i];
            let p1 = scarf_nodes[i + 1];
            let taper = 1.0 - (i as f32 / scarf_nodes.len() as f32) * 0.42;
            let diff = p1 - p0;
            let len = diff.length().max(0.01);
            let rot = crate::ik::rotation_from_limb_axis(diff / len, root_fwd, false);
            out.push(toon_item(
                MESH_BOX_UNIT,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.075 * s * taper, len * 1.15, 0.024 * s),
                    rot,
                    (p0 + p1) * 0.5,
                ),
                style.scarf,
                ol,
                ow * 0.75,
            ));
        }
    }
}
