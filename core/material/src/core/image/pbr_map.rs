//! Artist-convention PBR texture filename classifier & set resolver (`pbr_map.rs`).
//!
//! Adapted from TextureCraft `crates/formats/src/pbr_map/mod.rs`
//! (Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0).
//! Pure CPU, deterministic, `#![forbid(unsafe_code)]`, Edition 2021 / MSRV 1.82, WASM-safe.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapKind {
    BaseColor,
    Normal,
    Roughness,
    Metallic,
    AmbientOcclusion,
    Height,
    Opacity,
    Emissive,
    PackedOrm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormalFormat {
    OpenGl,
    #[default]
    None,
    DirectX,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PbrCandidate {
    pub path: String,
    pub kind: MapKind,
    pub normal_format: NormalFormat,
    pub strength: u8,
    pub resolution_hint: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PbrSet {
    pub base_color: Option<String>,
    pub normal: Option<String>,
    pub normal_format: NormalFormat,
    pub roughness: Option<String>,
    pub metallic: Option<String>,
    pub ao: Option<String>,
    pub height: Option<String>,
    pub opacity: Option<String>,
    pub emissive: Option<String>,
    pub packed_orm: Option<String>,
}

fn tokenize_stem(stem: &str) -> Vec<String> {
    let mut raw_tokens = Vec::new();
    let chars: Vec<char> = stem.chars().collect();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                raw_tokens.push(cur.to_ascii_lowercase());
                cur.clear();
            }
            continue;
        }
        let split_camel = i > 0 && chars[i - 1].is_ascii_lowercase() && c.is_ascii_uppercase();
        let split_acronym = i > 0
            && i + 1 < chars.len()
            && chars[i - 1].is_ascii_uppercase()
            && c.is_ascii_uppercase()
            && chars[i + 1].is_ascii_lowercase();
        let split_num = i > 0
            && ((chars[i - 1].is_ascii_alphabetic() && c.is_ascii_digit())
                || (chars[i - 1].is_ascii_digit() && c.is_ascii_alphabetic()));
        if (split_camel || split_acronym || split_num) && !cur.is_empty() {
            raw_tokens.push(cur.to_ascii_lowercase());
            cur.clear();
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        raw_tokens.push(cur.to_ascii_lowercase());
    }

    // Rejoin resolution/bitdepth pairs like `["4", "k"]`, `["16", "bit"]`, `["512", "px"]`.
    let mut out = Vec::with_capacity(raw_tokens.len());
    let mut i = 0;
    while i < raw_tokens.len() {
        if i + 1 < raw_tokens.len() && raw_tokens[i].chars().all(|c| c.is_ascii_digit()) {
            let nxt = raw_tokens[i + 1].as_str();
            if matches!(nxt, "k" | "bit" | "bits" | "px") {
                out.push(format!("{}{}", raw_tokens[i], nxt));
                i += 2;
                continue;
            }
        }
        out.push(raw_tokens[i].clone());
        i += 1;
    }
    out
}

fn parse_res_hint(tok: &str) -> Option<u32> {
    if let Some(num) = tok.strip_suffix('k') {
        if let Ok(v) = num.parse::<u32>() {
            return Some(v.saturating_mul(1024));
        }
    }
    if let Some(num) = tok.strip_suffix("px") {
        if let Ok(v) = num.parse::<u32>() {
            return Some(v);
        }
    }
    if matches!(tok, "256" | "512" | "1024" | "2048" | "4096" | "8192") {
        return tok.parse::<u32>().ok();
    }
    None
}

/// Classifies a single texture path into [`PbrCandidate`] if it matches standard PBR naming tokens.
pub fn classify_pbr_filename(path: &str) -> Option<PbrCandidate> {
    let lower_path = path.replace('\\', "/").to_ascii_lowercase();
    for junk in ["/preview", "/thumb", "/thumbnail", "preview.", "sphere."] {
        if lower_path.contains(junk) {
            return None;
        }
    }
    let stem = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(path);
    let tokens = tokenize_stem(stem);
    if tokens.is_empty() {
        return None;
    }

    let mut normal_format = NormalFormat::None;
    let mut res_hint = 0u32;
    for t in &tokens {
        if let Some(r) = parse_res_hint(t) {
            res_hint = res_hint.max(r);
        }
        if matches!(t.as_str(), "gl" | "ogl" | "opengl") {
            normal_format = NormalFormat::OpenGl;
        } else if matches!(t.as_str(), "dx" | "directx") {
            normal_format = NormalFormat::DirectX;
        }
    }

    let mut winner: Option<(MapKind, u8)> = None;
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i].as_str();
        if i + 2 < tokens.len()
            && matches!(
                (t, tokens[i + 1].as_str(), tokens[i + 2].as_str()),
                ("ao", "rough", "metal")
                    | ("ao", "roughness", "metallic")
                    | ("occlusion", "roughness", "metallic")
            )
        {
            winner = Some((MapKind::PackedOrm, 4));
            i += 3;
            continue;
        }
        if i + 1 < tokens.len() {
            let pair = match (t, tokens[i + 1].as_str()) {
                ("base", "color") | ("base", "col") | ("albedo", "map") => {
                    Some((MapKind::BaseColor, 4))
                }
                ("normal", "gl") | ("nor", "gl") | ("nrm", "gl") => {
                    normal_format = NormalFormat::OpenGl;
                    Some((MapKind::Normal, 4))
                }
                ("normal", "dx") | ("nor", "dx") | ("nrm", "dx") => {
                    normal_format = NormalFormat::DirectX;
                    Some((MapKind::Normal, 4))
                }
                ("ambient", "occlusion") => Some((MapKind::AmbientOcclusion, 4)),
                _ => None,
            };
            if let Some(w) = pair {
                winner = Some(w);
                i += 2;
                continue;
            }
        }

        let single = match t {
            "albedo" | "basecolor" | "diffuse" | "diff" | "color" | "col" => {
                Some((MapKind::BaseColor, 3))
            }
            "normal" | "norm" | "nrm" | "nor" => Some((MapKind::Normal, 3)),
            "roughness" | "rough" | "rgh" => Some((MapKind::Roughness, 3)),
            "metallic" | "metalness" | "metal" | "met" => Some((MapKind::Metallic, 3)),
            "ao" | "occlusion" | "occ" => Some((MapKind::AmbientOcclusion, 3)),
            "height" | "disp" | "displacement" => Some((MapKind::Height, 3)),
            "bump" => Some((MapKind::Height, 1)),
            "opacity" | "alpha" => Some((MapKind::Opacity, 3)),
            "emissive" | "emission" | "emit" | "glow" => Some((MapKind::Emissive, 3)),
            "orm" | "arm" => Some((MapKind::PackedOrm, 4)),
            _ => None,
        };
        if let Some(s) = single {
            // Later filename tokens override earlier descriptors (e.g. `brick_color_roughness` -> Roughness).
            winner = Some(s);
        }
        i += 1;
    }

    winner.map(|(kind, strength)| PbrCandidate {
        path: path.to_string(),
        kind,
        normal_format,
        strength,
        resolution_hint: res_hint,
    })
}

/// Groups a list of file paths into the highest-priority [`PbrSet`], ranking OpenGL normals above DirectX,
/// then stronger keyword matches, then higher resolution hints.
pub fn detect_pbr_set<S: AsRef<str>>(paths: &[S]) -> PbrSet {
    let mut cands: Vec<PbrCandidate> = paths
        .iter()
        .filter_map(|p| classify_pbr_filename(p.as_ref()))
        .collect();
    cands.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.normal_format.cmp(&b.normal_format))
            .then_with(|| b.strength.cmp(&a.strength))
            .then_with(|| b.resolution_hint.cmp(&a.resolution_hint))
            .then_with(|| a.path.cmp(&b.path))
    });

    let mut set = PbrSet::default();
    for c in cands {
        match c.kind {
            MapKind::BaseColor if set.base_color.is_none() => set.base_color = Some(c.path),
            MapKind::Normal if set.normal.is_none() => {
                set.normal_format = c.normal_format;
                set.normal = Some(c.path);
            }
            MapKind::Roughness if set.roughness.is_none() => set.roughness = Some(c.path),
            MapKind::Metallic if set.metallic.is_none() => set.metallic = Some(c.path),
            MapKind::AmbientOcclusion if set.ao.is_none() => set.ao = Some(c.path),
            MapKind::Height if set.height.is_none() => set.height = Some(c.path),
            MapKind::Opacity if set.opacity.is_none() => set.opacity = Some(c.path),
            MapKind::Emissive if set.emissive.is_none() => set.emissive = Some(c.path),
            MapKind::PackedOrm if set.packed_orm.is_none() => set.packed_orm = Some(c.path),
            _ => {}
        }
    }
    set
}
