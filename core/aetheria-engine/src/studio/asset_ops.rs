//! Composable Asset Operation Contract & Capability Discovery (`T010` / `asset-engine` Fase 1).
//!
//! Wraps Aetheria's existing image/cutout/vectorize/mesh/manifest pipelines behind one
//! deterministic, non-destructive operation contract with explicit Native vs External
//! provider boundaries and workspace path isolation.

use crate::paths::contains_path;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

pub const MAX_RASTER_DIM: u32 = 8192;
pub const MAX_PIPELINE_STEPS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    NativeCpu,
    NativeGpu,
    OptionalSidecar,
    ExternalApi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetOperationKind {
    DecodeInspect,
    MatteKeyCleanup,
    CutoutExtract,
    SpriteLoopIngest,
    PaletteQuantize,
    VectorizeOklab,
    PackAtlas,
    CutoutProposePlacement,
    MeshCleanupDecimate,
    NativeSdfExtrude,
    GenerateImageRemote,
    ImageTo3dSidecar,
    RegisterManifest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetOperationDescriptor {
    pub id: AssetOperationKind,
    pub version: u32,
    pub name: String,
    pub provider_kind: ProviderKind,
    pub entrypoint: String,
    pub input_media: Vec<String>,
    pub output_media: Vec<String>,
    pub modifies_source_by_default: bool,
    pub limitations: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetPipelineStepSpec {
    pub step_id: String,
    pub operation: AssetOperationKind,
    pub source_rel: String,
    pub output_rel: String,
    #[serde(default = "default_true")]
    pub preserve_source: bool,
    #[serde(default)]
    pub max_width: Option<u32>,
    #[serde(default)]
    pub max_height: Option<u32>,
    #[serde(default)]
    pub params: Value,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetPipelinePlan {
    pub plan_id: String,
    pub steps: Vec<AssetPipelineStepSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidatedAssetStep {
    pub step_id: String,
    pub operation: AssetOperationKind,
    pub provider_kind: ProviderKind,
    pub entrypoint: String,
    pub source_rel: String,
    pub output_rel: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidatedAssetPipeline {
    pub plan_id: String,
    pub all_native: bool,
    pub steps: Vec<ValidatedAssetStep>,
}

/// Authoritative catalog of asset operations backed by real Rust/sidecar modules.
pub fn discover_asset_operations() -> Vec<AssetOperationDescriptor> {
    vec![
        AssetOperationDescriptor {
            id: AssetOperationKind::DecodeInspect,
            version: 1,
            name: "Decode & Dimension/Alpha Inspect".to_string(),
            provider_kind: ProviderKind::NativeCpu,
            entrypoint: "studio::asset_registry::inspect_asset".to_string(),
            input_media: vec!["png".into(), "jpg".into(), "webp".into(), "svg".into()],
            output_media: vec!["json".into()],
            modifies_source_by_default: false,
            limitations: "Reports header/pixel metadata without modifying asset bytes.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::MatteKeyCleanup,
            version: 1,
            name: "Corner Matte Keying & Halo De-Spill".to_string(),
            provider_kind: ProviderKind::NativeCpu,
            entrypoint: "aetheria_rig::sprite_clip::soft_matte_key_frame".to_string(),
            input_media: vec!["png".into(), "jpg".into()],
            output_media: vec!["png".into()],
            modifies_source_by_default: false,
            limitations: "Color-keying + border floodfill; not a semantic ML background remover.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::CutoutExtract,
            version: 1,
            name: "Connected-Component 2.5D Cutout Slicer".to_string(),
            provider_kind: ProviderKind::NativeCpu,
            entrypoint: "aetheria_rig::cutout_slice::slice_cutout_sheet_with_atlas".to_string(),
            input_media: vec!["png".into()],
            output_media: vec!["png".into(), "json".into()],
            modifies_source_by_default: false,
            limitations: "8-connected component separation; overlapping limbs on solid background require cutout_propose or manual split.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::SpriteLoopIngest,
            version: 1,
            name: "Sprite Clip Auto-Loop Seam Picker".to_string(),
            provider_kind: ProviderKind::NativeCpu,
            entrypoint: "aetheria_rig::sprite_clip".to_string(),
            input_media: vec!["png".into(), "mp4".into()],
            output_media: vec!["json".into(), "png".into()],
            modifies_source_by_default: false,
            limitations: "Deterministic L1 visual loop search and baseline ground crop.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::PaletteQuantize,
            version: 1,
            name: "OKLab Palette Extraction & Pinned/Excluded Edits".to_string(),
            provider_kind: ProviderKind::NativeCpu,
            entrypoint: "aetheria_rig::oklab+raster_vectorize::PaletteEdits".to_string(),
            input_media: vec!["png".into()],
            output_media: vec!["png".into(), "json".into()],
            modifies_source_by_default: false,
            limitations: "Perceptual OKLab shade-guarded quantization up to 32 palette entries.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::VectorizeOklab,
            version: 1,
            name: "Raster-to-Vector OKLab + Schneider Bezier SVG".to_string(),
            provider_kind: ProviderKind::NativeCpu,
            entrypoint: "aetheria_rig::raster_vectorize".to_string(),
            input_media: vec!["png".into()],
            output_media: vec!["svg".into(), "png".into()],
            modifies_source_by_default: false,
            limitations: "Supports optional pixel/mixel grid_snap and tiny-skia crisp upscale.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::PackAtlas,
            version: 1,
            name: "2D UV Texture Atlas Packer".to_string(),
            provider_kind: ProviderKind::NativeCpu,
            entrypoint: "aetheria_rig::atlas_packer".to_string(),
            input_media: vec!["png".into()],
            output_media: vec!["png".into(), "json".into()],
            modifies_source_by_default: false,
            limitations: "Deterministic shelf/rect UV packing for cutout sheets.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::CutoutProposePlacement,
            version: 1,
            name: "Non-Destructive Cutout Placement & Reversible Ledger".to_string(),
            provider_kind: ProviderKind::NativeCpu,
            entrypoint: "aetheria_rig::cutout_assist".to_string(),
            input_media: vec!["json".into(), "png".into()],
            output_media: vec!["json".into(), "png".into()],
            modifies_source_by_default: false,
            limitations: "Emits debug overlay PNG + revertible delta ledger.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::MeshCleanupDecimate,
            version: 1,
            name: "Native Mesh Cleanup, Decimation, Normals & UV".to_string(),
            provider_kind: ProviderKind::NativeCpu,
            entrypoint: "tool::mesh_process".to_string(),
            input_media: vec!["glb".into(), "obj".into()],
            output_media: vec!["glb".into()],
            modifies_source_by_default: false,
            limitations: "Pure-Rust mesh cleanup without external Blender requirement.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::NativeSdfExtrude,
            version: 1,
            name: "Native 2.5D/3D SDF Extrusion & Visual Hull".to_string(),
            provider_kind: ProviderKind::NativeCpu,
            entrypoint: "aetheria_rig::{sdf_extrude,visual_hull}".to_string(),
            input_media: vec!["png".into(), "json".into()],
            output_media: vec!["glb".into()],
            modifies_source_by_default: false,
            limitations: "Works offline without external AI 3D sidecars.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::GenerateImageRemote,
            version: 1,
            name: "Optional Remote Image Generation (Gemini/OpenAI)".to_string(),
            provider_kind: ProviderKind::ExternalApi,
            entrypoint: "tool::generate_image".to_string(),
            input_media: vec!["text".into(), "png".into()],
            output_media: vec!["png".into()],
            modifies_source_by_default: false,
            limitations: "Requires user-configured API provider; never hides native failures silently.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::ImageTo3dSidecar,
            version: 1,
            name: "Optional Local Image-to-3D Sidecar".to_string(),
            provider_kind: ProviderKind::OptionalSidecar,
            entrypoint: "tool::image_to_3d".to_string(),
            input_media: vec!["png".into()],
            output_media: vec!["glb".into()],
            modifies_source_by_default: false,
            limitations: "Falls back gracefully to native visual_hull/sdf_extrude when sidecar unavailable.".to_string(),
        },
        AssetOperationDescriptor {
            id: AssetOperationKind::RegisterManifest,
            version: 1,
            name: "Workspace Asset Registry & SHA-256 Provenance Gate".to_string(),
            provider_kind: ProviderKind::NativeCpu,
            entrypoint: "studio::asset_registry+aetheria_rig::asset_manifest".to_string(),
            input_media: vec!["png".into(), "svg".into(), "glb".into()],
            output_media: vec!["json".into()],
            modifies_source_by_default: false,
            limitations: "Updates assets.json / review.json inside isolated workspace only.".to_string(),
        },
    ]
}

fn normalize_rel(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return Err("[PERIKSA] Asset path cannot be empty".to_string());
    }
    if trimmed.contains("..") || trimmed.starts_with('/') || trimmed.contains(':') {
        return Err(format!(
            "[PERIKSA] Asset path '{}' must stay relative to the isolated workspace",
            raw
        ));
    }
    Ok(trimmed)
}

/// Validates a multi-step composable asset pipeline against workspace isolation,
/// resource bounds, non-destructive source preservation, and provider visibility.
pub fn validate_asset_pipeline_plan(
    workspace_dir: &Path,
    plan: &AssetPipelinePlan,
) -> Result<ValidatedAssetPipeline, String> {
    if plan.plan_id.trim().is_empty() {
        return Err("[PERIKSA] Asset pipeline planId cannot be empty".to_string());
    }
    if plan.steps.is_empty() || plan.steps.len() > MAX_PIPELINE_STEPS {
        return Err(format!(
            "[PERIKSA] Asset pipeline must contain 1..={} steps",
            MAX_PIPELINE_STEPS
        ));
    }

    let catalog: BTreeMap<AssetOperationKind, AssetOperationDescriptor> = discover_asset_operations()
        .into_iter()
        .map(|d| (d.id, d))
        .collect();

    let mut validated = Vec::with_capacity(plan.steps.len());
    let mut all_native = true;

    for step in &plan.steps {
        if step.step_id.trim().is_empty() {
            return Err("[PERIKSA] Each asset step requires a non-empty stepId".to_string());
        }
        let desc = catalog.get(&step.operation).ok_or_else(|| {
            format!("[PERIKSA] Unregistered asset operation '{:?}'", step.operation)
        })?;

        let src_norm = normalize_rel(&step.source_rel)?;
        let out_norm = normalize_rel(&step.output_rel)?;
        let src_abs = workspace_dir.join(&src_norm);
        let out_abs = workspace_dir.join(&out_norm);
        if !contains_path(workspace_dir, &src_abs) || !contains_path(workspace_dir, &out_abs) {
            return Err(format!(
                "[PERIKSA] Step '{}' escapes isolated workspace root",
                step.step_id
            ));
        }

        if step.preserve_source && src_norm == out_norm {
            return Err(format!(
                "[PERIKSA] Step '{}' violates preserveSource: outputRel matches sourceRel ('{}')",
                step.step_id, src_norm
            ));
        }

        if let Some(w) = step.max_width {
            if w == 0 || w > MAX_RASTER_DIM {
                return Err(format!(
                    "[PERIKSA] Step '{}' maxWidth {} outside [1, {}]",
                    step.step_id, w, MAX_RASTER_DIM
                ));
            }
        }
        if let Some(h) = step.max_height {
            if h == 0 || h > MAX_RASTER_DIM {
                return Err(format!(
                    "[PERIKSA] Step '{}' maxHeight {} outside [1, {}]",
                    step.step_id, h, MAX_RASTER_DIM
                ));
            }
        }

        let mut warnings = Vec::new();
        if !matches!(desc.provider_kind, ProviderKind::NativeCpu | ProviderKind::NativeGpu) {
            all_native = false;
            warnings.push(format!(
                "Step '{}' uses {:?}: native offline fallback remains intact if unavailable.",
                step.step_id, desc.provider_kind
            ));
        }

        validated.push(ValidatedAssetStep {
            step_id: step.step_id.clone(),
            operation: step.operation,
            provider_kind: desc.provider_kind,
            entrypoint: desc.entrypoint.clone(),
            source_rel: src_norm,
            output_rel: out_norm,
            warnings,
        });
    }

    Ok(ValidatedAssetPipeline {
        plan_id: plan.plan_id.clone(),
        all_native,
        steps: validated,
    })
}

pub fn describe_asset_operations_json() -> Value {
    let ops = discover_asset_operations();
    json!({
        "operationCount": ops.len(),
        "maxRasterDim": MAX_RASTER_DIM,
        "operations": ops,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_composable_native_cutout_to_vector_pipeline() {
        let ws = std::env::temp_dir().join("aetheria_asset_ops_test");
        let plan = AssetPipelinePlan {
            plan_id: "cutout_vector_chain".to_string(),
            steps: vec![
                AssetPipelineStepSpec {
                    step_id: "s1".to_string(),
                    operation: AssetOperationKind::MatteKeyCleanup,
                    source_rel: "raw/hero.png".to_string(),
                    output_rel: "work/hero_clean.png".to_string(),
                    preserve_source: true,
                    max_width: Some(2048),
                    max_height: Some(2048),
                    params: json!({}),
                },
                AssetPipelineStepSpec {
                    step_id: "s2".to_string(),
                    operation: AssetOperationKind::VectorizeOklab,
                    source_rel: "work/hero_clean.png".to_string(),
                    output_rel: "work/hero_vec.svg".to_string(),
                    preserve_source: true,
                    max_width: Some(2048),
                    max_height: Some(2048),
                    params: json!({ "maxColors": 16 }),
                },
            ],
        };
        let res = validate_asset_pipeline_plan(&ws, &plan).expect("valid native pipeline");
        assert!(res.all_native);
        assert_eq!(res.steps.len(), 2);
    }

    #[test]
    fn rejects_source_overwrite_and_path_traversal() {
        let ws = std::env::temp_dir().join("aetheria_asset_ops_test");
        let overwrite = AssetPipelinePlan {
            plan_id: "bad_overwrite".to_string(),
            steps: vec![AssetPipelineStepSpec {
                step_id: "s1".to_string(),
                operation: AssetOperationKind::VectorizeOklab,
                source_rel: "raw/hero.png".to_string(),
                output_rel: "raw/hero.png".to_string(),
                preserve_source: true,
                max_width: None,
                max_height: None,
                params: json!({}),
            }],
        };
        let err = validate_asset_pipeline_plan(&ws, &overwrite).unwrap_err();
        assert!(err.contains("preserveSource"), "got: {err}");

        let escape = AssetPipelinePlan {
            plan_id: "bad_escape".to_string(),
            steps: vec![AssetPipelineStepSpec {
                step_id: "s1".to_string(),
                operation: AssetOperationKind::DecodeInspect,
                source_rel: "../secret.png".to_string(),
                output_rel: "out.json".to_string(),
                preserve_source: true,
                max_width: None,
                max_height: None,
                params: json!({}),
            }],
        };
        let err2 = validate_asset_pipeline_plan(&ws, &escape).unwrap_err();
        assert!(err2.contains("[PERIKSA]"), "got: {err2}");
    }
}
