//! `3D_ARTIST_INTELLIGENCE` Role & Dynamic Multi-Domain Knowledge Retrieval.
//!
//! Guides Aetheria's existing LLM to reason as an expert 3D artist/modeler/TD
//! without loading monolithic prompts or hardcoding single-object templates.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const ROLE_3D_ARTIST_INTELLIGENCE: &str = "\
ROLE: 3D_ARTIST_INTELLIGENCE (Expert 3D Artist, Modeler, Technical Director & QA Evaluator)
WORKFLOW:
1. Interpret: Object identity, silhouette, proportions, style.
2. Decompose: Parts, hierarchy, joints, symmetry, repetition.
3. Construct: Forma natively via `artist_plan`, `forma_pipe` (`describe` `forma_gbnf`), or `image_to_character` / `image_to_asset` (`UniversalConstructionIR`). Never raw code.
4. Inspect: `MeshFeatures` (`forma_inspect`), clearance, DFM (`forma_dfm`) -> `forma_export`.
5. Repair: Check `qaReport` & preview PNG; patch ONLY broken parts (`artist_repair`).";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnowledgeDomain3d {
    Architecture,
    Vehicles,
    Furniture,
    Characters,
    Mechanical,
    General3d,
}

pub fn domain_knowledge_snippet(domain: KnowledgeDomain3d) -> &'static str {
    match domain {
        KnowledgeDomain3d::Architecture => {
            "[3D:Architecture] Structural massing -> floor slabs -> facade mullions/ledges (`facade_division`) -> openings (door 1.8-2.6m) -> columns -> roof loft. Ground min_y=0."
        }
        KnowledgeDomain3d::Vehicles => {
            "[3D:Vehicles] Wheelbase & ground clearance -> mirrored wheel cylinders -> lower chassis box -> upper cabin loft/box -> fairing/lights attached to chassis."
        }
        KnowledgeDomain3d::Furniture => {
            "[3D:Furniture] Ergonomic height (table ~0.75m, seat ~0.45m) -> horizontal top/seat panel -> mirrored/grid supports/legs -> backrest/armrests."
        }
        KnowledgeDomain3d::Characters => {
            "[3D:Characters] Use `WorldSkeleton` proportions + `UnifiedAnimeRig` (`skinMode=\"unified\"`) + `clothMeshes` (`pinnedBindings`, `collidersFrom`) + `vrm_spring` hair + Forma `artist_plan` props."
        }
        KnowledgeDomain3d::Mechanical => {
            "[3D:Mechanical] Base frame -> central shaft (`prim_cylinder`) -> radial gear/fin teeth -> swept pipes (`sweep_along_path`) -> strict parent-child joints."
        }
        KnowledgeDomain3d::General3d => {
            "[3D:General] Decompose unfamiliar objects into primary silhouette volume + secondary swept/revolved/extruded parts + `snap_to_floor` + `DescriptiveStyleSpec` slots."
        }
    }
}

fn fold_and_tokenize(text: &str) -> (String, Vec<String>) {
    let mut normalized = String::with_capacity(text.len());
    for ch in text.chars() {
        let low = ch.to_ascii_lowercase();
        if low.is_ascii_alphanumeric() {
            normalized.push(low);
        } else {
            normalized.push(' ');
        }
    }
    let tokens: Vec<String> = normalized
        .split_whitespace()
        .map(str::to_string)
        .collect();
    (normalized, tokens)
}

pub fn detect_3d_domains(prompt: &str) -> Vec<KnowledgeDomain3d> {
    const TABLE: &[(KnowledgeDomain3d, &[(&str, f32)])] = &[
        (
            KnowledgeDomain3d::Architecture,
            &[
                ("building", 2.0), ("house", 2.0), ("tower", 2.0), ("gedung", 2.0),
                ("rumah", 2.0), ("bangunan", 2.0), ("roof", 1.5), ("wall", 1.2),
                ("stairs", 1.8), ("room", 1.3), ("facade", 2.0), ("column", 1.5),
                ("bridge", 1.6), ("arch", 1.5),
            ],
        ),
        (
            KnowledgeDomain3d::Vehicles,
            &[
                ("car", 2.0), ("motorcycle", 2.2), ("bike", 1.8), ("vehicle", 2.2),
                ("motor", 1.6), ("mobil", 2.0), ("wheel", 1.6), ("chassis", 2.0),
                ("fairing", 2.0),
            ],
        ),
        (
            KnowledgeDomain3d::Furniture,
            &[
                ("chair", 2.0), ("table", 2.0), ("desk", 2.0), ("sofa", 2.0),
                ("shelf", 2.0), ("kursi", 2.0), ("meja", 2.0), ("furniture", 2.2),
            ],
        ),
        (
            KnowledgeDomain3d::Characters,
            &[
                ("character", 2.2), ("girl", 1.6), ("boy", 1.6), ("hero", 1.8),
                ("karakter", 2.2), ("tokoh", 2.0), ("hair", 1.8), ("cloth", 1.8),
                ("cape", 1.8), ("skirt", 1.8), ("humanoid", 2.2), ("rig", 1.5),
            ],
        ),
        (
            KnowledgeDomain3d::Mechanical,
            &[
                ("machine", 2.0), ("gear", 2.0), ("engine", 2.0), ("robot", 2.0),
                ("mech", 1.8), ("mechanical", 2.2), ("mesin", 2.0), ("pipe", 1.6),
                ("shaft", 1.8), ("turret", 1.8), ("flange", 2.2), ("bracket", 2.0),
                ("enclosure", 2.0), ("bolt", 1.6), ("nut", 1.5), ("cad", 2.0),
            ],
        ),
    ];

    let (normalized, tokens) = fold_and_tokenize(prompt);
    if tokens.is_empty() {
        return Vec::new();
    }
    let token_set: BTreeSet<&str> = tokens.iter().map(String::as_str).collect();

    // Hybrid BM25-inspired TF saturation + exact token bonus (from Forma RAG query_rag.py)
    let mut scored: Vec<(KnowledgeDomain3d, f32)> = Vec::new();
    for &(domain, keywords) in TABLE {
        let mut score = 0.0f32;
        for &(kw, weight) in keywords {
            let tf = tokens.iter().filter(|t| t.as_str() == kw).count() as f32;
            if tf > 0.0 {
                let bm25_tf = (tf * 2.2) / (tf + 1.2);
                score += weight * bm25_tf + 0.25;
            } else if normalized.contains(kw) && kw.len() >= 5 && token_set.iter().any(|t| t.starts_with(kw)) {
                score += weight * 0.6;
            }
        }
        if score > 0.0 {
            scored.push((domain, score));
        }
    }

    if scored.is_empty() {
        let general_kws = ["3d", "model", "mesh", "object", "prop", "sculpt", "build", "create", "buatkan"];
        if general_kws.iter().any(|k| token_set.contains(k)) {
            scored.push((KnowledgeDomain3d::General3d, 1.0));
        }
    }

    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored.into_iter().map(|(d, _)| d).collect()
}

/// Retrieves bounded, turn-relevant `3D_ARTIST_INTELLIGENCE` role + multi-domain knowledge.
pub fn retrieve_3d_artist_context(prompt: &str, max_chars: usize) -> String {
    let domains = detect_3d_domains(prompt);
    if domains.is_empty() || max_chars == 0 {
        return String::new();
    }
    let mut out = String::from(ROLE_3D_ARTIST_INTELLIGENCE);
    for d in domains {
        let snip = domain_knowledge_snippet(d);
        if out.chars().count() + snip.chars().count() + 1 <= max_chars {
            out.push('\n');
            out.push_str(snip);
        }
    }
    if out.chars().count() > max_chars {
        out.chars().take(max_chars).collect()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_scoring_ranks_primary_domain_and_avoids_substring_false_positives() {
        // "scarf" contains "car" as substring, must detect Characters not Vehicles!
        let d_scarf = detect_3d_domains("Buat karakter gadis memakai scarf dan cape");
        assert!(d_scarf.contains(&KnowledgeDomain3d::Characters));
        assert!(!d_scarf.contains(&KnowledgeDomain3d::Vehicles));

        // Multiple mechanical CAD terms outrank secondary table mention
        let d_cad = detect_3d_domains("Build a mechanical mounting flange bracket with stepped shaft for table");
        assert_eq!(d_cad[0], KnowledgeDomain3d::Mechanical);
        assert!(d_cad.contains(&KnowledgeDomain3d::Furniture));
    }
}
