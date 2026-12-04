//! `3D_ARTIST_INTELLIGENCE` Role & Dynamic Multi-Domain Knowledge Retrieval.
//!
//! Guides Aetheria's existing LLM to reason as an expert 3D artist/modeler/TD
//! without loading monolithic prompts or hardcoding single-object templates.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const ROLE_3D_ARTIST_INTELLIGENCE: &str = "\
ROLE: 3D_ARTIST_INTELLIGENCE (Expert 3D Artist, Modeler, Technical Director & QA Evaluator)
WORKFLOW:
1. Design Interpretation: Identify object identity, purpose, silhouette, proportions, and descriptive style attributes.
2. Object Anatomy: Decompose into primary/secondary components, hierarchy, attachment points, symmetry, and repetition.
3. Construction Strategy: Use Forma Engine natively: structured `Artist3dConstructionPlan` (`rig_studio` `artist_plan` / `describe` `geometry_ops`) OR constrained Forma-Pipe scripts (`rig_studio` `forma_pipe`, inspect `describe` `forma_pipe`/`forma_gbnf`). Never emit raw Rust/JS code.
4. Construction Planning & Analysis: Inspect semantic `MeshFeatures` (`forma_inspect`), contact/clearance, and printability (`forma_dfm`) before final export (`forma_export` -> `.glb`/`.obj`/`.stl`/`.step`/`.3mf`).
5. Evaluation & Targeted Repair: Inspect `qaReport` & preview PNG; patch ONLY defective components (`artist_repair`) without regenerating the whole object.";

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

pub fn detect_3d_domains(prompt: &str) -> Vec<KnowledgeDomain3d> {
    let lower = prompt.to_ascii_lowercase();
    let mut set = BTreeSet::new();
    if ["building", "house", "tower", "gedung", "rumah", "bangunan", "roof", "wall", "stairs", "room"]
        .iter()
        .any(|k| lower.contains(k))
    {
        set.insert(KnowledgeDomain3d::Architecture);
    }
    if ["car", "motorcycle", "bike", "vehicle", "motor", "mobil", "wheel", "chassis", "fairing"]
        .iter()
        .any(|k| lower.contains(k))
    {
        set.insert(KnowledgeDomain3d::Vehicles);
    }
    if ["chair", "table", "desk", "sofa", "shelf", "kursi", "meja", "furniture"]
        .iter()
        .any(|k| lower.contains(k))
    {
        set.insert(KnowledgeDomain3d::Furniture);
    }
    if ["character", "girl", "boy", "hero", "karakter", "tokoh", "hair", "cloth", "cape", "skirt"]
        .iter()
        .any(|k| lower.contains(k))
    {
        set.insert(KnowledgeDomain3d::Characters);
    }
    if ["machine", "gear", "engine", "robot", "mech", "mechanical", "mesin", "pipe", "shaft", "turret"]
        .iter()
        .any(|k| lower.contains(k))
    {
        set.insert(KnowledgeDomain3d::Mechanical);
    }
    if set.is_empty()
        && ["3d", "model", "mesh", "object", "prop", "sculpt", "build", "create", "buatkan"]
            .iter()
            .any(|k| lower.contains(k))
    {
        set.insert(KnowledgeDomain3d::General3d);
    }
    set.into_iter().collect()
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
