//! Data-driven OKLab palette clustering and blueprint color ΔE validation (Prompt 24 M1, gate T4 & T7).

use crate::oklab::{oklab_to_gamut_srgb_u8, srgb_u8_to_oklab, Oklab};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SheetPaletteEntry {
    pub slot: String,
    pub hex: String,
    pub oklab: [f32; 3],
    pub coverage: f32,
    pub pixel_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blueprint_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta_e: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaletteSlotRule {
    pub slot: String,
    pub l_min: f32,
    pub l_max: f32,
    pub c_min: f32,
    pub c_max: f32,
    #[serde(default)]
    pub h_min_deg: Option<f32>,
    #[serde(default)]
    pub h_max_deg: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaletteSlotRules {
    pub version: u32,
    #[serde(default = "default_clusters")]
    pub clusters: usize,
    pub rules: Vec<PaletteSlotRule>,
}

fn default_clusters() -> usize {
    8
}

impl PaletteSlotRules {
    pub fn load_embedded() -> Result<Self, String> {
        Self::from_json_str(include_str!("../assets/palette_slot_rules.json"))
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let parsed: Self = serde_json::from_str(raw)
            .map_err(|e| format!("[PERIKSA] JSON palette_slot_rules tidak valid: {e}"))?;
        if parsed.version != 1
            || parsed.rules.is_empty()
            || parsed.clusters == 0
            || parsed.clusters > 24
        {
            return Err("[PERIKSA] palette_slot_rules version/clusters/rules tidak valid".into());
        }
        Ok(parsed)
    }

    pub fn match_slot(&self, lab: Oklab) -> String {
        let c = lab.chroma();
        let h_deg = lab.b.atan2(lab.a).to_degrees().rem_euclid(360.0);
        for rule in &self.rules {
            if lab.l < rule.l_min || lab.l > rule.l_max || c < rule.c_min || c > rule.c_max {
                continue;
            }
            if let (Some(h0), Some(h1)) = (rule.h_min_deg, rule.h_max_deg) {
                let in_hue = if h0 <= h1 {
                    h_deg >= h0 && h_deg <= h1
                } else {
                    h_deg >= h0 || h_deg <= h1
                };
                if !in_hue {
                    continue;
                }
            }
            return rule.slot.clone();
        }
        "other".to_string()
    }
}

pub fn format_hex_rgb(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

pub fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    Some([
        u8::from_str_radix(&s[0..2], 16).ok()?,
        u8::from_str_radix(&s[2..4], 16).ok()?,
        u8::from_str_radix(&s[4..6], 16).ok()?,
    ])
}

pub fn oklab_distance(a: Oklab, b: Oklab) -> f32 {
    let dl = a.l - b.l;
    let da = a.a - b.a;
    let db = a.b - b.b;
    (dl * dl + da * da + db * db).sqrt()
}

/// Deterministic OKLab k-means clustering over foreground pixels, mapped to slots via data rules.
pub fn extract_oklab_palette(
    rgba: &[u8],
    _w: u32,
    _h: u32,
    mask: &[bool],
    rules: &PaletteSlotRules,
) -> Vec<SheetPaletteEntry> {
    let fg_indices: Vec<usize> = mask
        .iter()
        .enumerate()
        .filter_map(|(i, &b)| b.then_some(i))
        .collect();
    if fg_indices.is_empty() {
        return Vec::new();
    }
    let stride = (fg_indices.len() / 20_000).max(1);
    let samples: Vec<Oklab> = fg_indices
        .iter()
        .step_by(stride)
        .map(|&idx| {
            let p = &rgba[idx * 4..idx * 4 + 4];
            srgb_u8_to_oklab([p[0], p[1], p[2]])
        })
        .collect();
    let k = rules.clusters.min(samples.len()).max(1);

    // Deterministic farthest-point seeding (zero RNG, bit-exact across runs)
    let mut centroids: Vec<Oklab> = Vec::with_capacity(k);
    centroids.push(samples[0]);
    while centroids.len() < k {
        let mut best_i = 0usize;
        let mut best_d = -1.0f32;
        for (i, &s) in samples.iter().enumerate() {
            let min_d = centroids
                .iter()
                .map(|&c| oklab_distance(s, c))
                .fold(f32::INFINITY, f32::min);
            if min_d > best_d {
                best_d = min_d;
                best_i = i;
            }
        }
        centroids.push(samples[best_i]);
    }

    let mut counts = vec![0usize; k];
    for _ in 0..12 {
        let mut sum_l = vec![0.0f64; k];
        let mut sum_a = vec![0.0f64; k];
        let mut sum_b = vec![0.0f64; k];
        counts.fill(0);
        for &s in &samples {
            let mut best = 0usize;
            let mut bd = f32::INFINITY;
            for (ci, &c) in centroids.iter().enumerate() {
                let d = oklab_distance(s, c);
                if d < bd {
                    bd = d;
                    best = ci;
                }
            }
            counts[best] += 1;
            sum_l[best] += s.l as f64;
            sum_a[best] += s.a as f64;
            sum_b[best] += s.b as f64;
        }
        for ci in 0..k {
            if counts[ci] > 0 {
                let inv = 1.0 / counts[ci] as f64;
                centroids[ci] = Oklab::new(
                    (sum_l[ci] * inv) as f32,
                    (sum_a[ci] * inv) as f32,
                    (sum_b[ci] * inv) as f32,
                );
            }
        }
    }

    let total = samples.len().max(1) as f32;
    let mut entries: Vec<SheetPaletteEntry> = centroids
        .into_iter()
        .zip(counts.into_iter())
        .filter(|(_, c)| *c > 0)
        .map(|(lab, cnt)| {
            let rgb = oklab_to_gamut_srgb_u8(lab);
            let r4 = |v: f32| (v * 10000.0).round() / 10000.0;
            SheetPaletteEntry {
                slot: rules.match_slot(lab),
                hex: format_hex_rgb(rgb),
                oklab: [r4(lab.l), r4(lab.a), r4(lab.b)],
                coverage: ((cnt as f32 / total) * 10000.0).round() / 10000.0,
                pixel_count: cnt * stride,
                blueprint_color: None,
                delta_e: None,
            }
        })
        .collect();
    entries.sort_by(|a, b| b.pixel_count.cmp(&a.pixel_count).then(a.hex.cmp(&b.hex)));
    entries
}

/// Evaluates OKLab ΔE between blueprint hex colors keyed by slot and extracted sidecar palette centroids (T4).
pub fn compare_blueprint_palette_delta_e(
    palette: &mut [SheetPaletteEntry],
    blueprint_slot_hex: &BTreeMap<String, String>,
) -> f32 {
    let mut max_de = 0.0f32;
    for entry in palette.iter_mut() {
        if let Some(bp_hex) = blueprint_slot_hex.get(&entry.slot) {
            if let Some(rgb) = parse_hex_rgb(bp_hex) {
                let bp_lab = srgb_u8_to_oklab(rgb);
                let ref_lab = Oklab::new(entry.oklab[0], entry.oklab[1], entry.oklab[2]);
                let de = (oklab_distance(bp_lab, ref_lab) * 10000.0).round() / 10000.0;
                entry.blueprint_color = Some(bp_hex.clone());
                entry.delta_e = Some(de);
                max_de = max_de.max(de);
            }
        }
    }
    max_de
}
