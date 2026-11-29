//! Character preset catalog & style resolver (`aria`, `mannequin`, `kribo`, `habibie`, `bos`, `nadia`, `sari`, `raka`).

use crate::face_atlas::GlassesStyle;
use crate::schema::{parse_hex_rgba, StyleOverride};
use serde::{Deserialize, Serialize};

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
