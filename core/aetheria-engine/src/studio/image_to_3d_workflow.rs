//! Unified AI Artist Image-to-3D / Image-to-Character Workflow Coordinator
//! (`core/aetheria-engine/src/studio/image_to_3d_workflow.rs`).
//!
//! Coordinates the full 11-stage reconstruction pipeline without owning a separate geometry kernel:
//! 1. Image input & preprocessing (`resolve_isolated_path`, RGBA PNG/JPEG decode)
//! 2. Shared visual understanding (`visual_understanding::analyze_image_for_3d`)
//! 3. View identification (`front`, `side`, `back`, `three_quarter_front`, multi-view flag)
//! 4. Semantic component decomposition (character anatomy/hair/clothing/accessories OR non-character parts)
//! 5. Anatomy / spatial & proportion analysis
//! 6. Universal Construction IR generation (`UniversalConstructionIR`, `aetheria.construction-ir/v1`)
//! 7. Forma single-source geometry execution (`artist_3d::execute_artist_plan_with_mesh` -> `forma_bridge` -> `forma-core`)
//! 8. Quantitative mesh & proportion validation (`MeshInvariants`, `SliceabilityReport`, `MeshFeatures`, character proportions)
//! 9. Targeted component repair (`artist_3d::repair_artist_component_with_mesh` updating ONLY offending component)
//! 10. Aetheria rigging integration (`WorldSkeleton::solve` + `auto_weight::compute_auto_skin_weights` + `skin_mesh_dqs_general`)
//! 11. Preview PNG, `.glb` export, `.construction-ir.json`, `.forma.pipe`, & `.provenance.json` emission.

use crate::studio::artist_3d::{
    execute_artist_plan_with_mesh, repair_artist_component_with_mesh, Artist3dConstructionPlan,
    ArtistComponentSpec, ArtistExecutionReport,
};
use crate::studio::construction_ir::{IrRepairInstruction, UniversalConstructionIR};
use crate::studio::visual_understanding::{
    analyze_image_for_3d, AssetCategory, VisualUnderstandingReport,
};
use aetheria_rig::auto_weight::{compute_auto_skin_weights, skin_mesh_dqs_general, AutoWeightMode};
use aetheria_rig::mesh::MeshData;
use aetheria_rig::parametric::forma_bridge::{
    forma_check_invariants, forma_check_sliceability, forma_eval_pipe_script, forma_extract_features,
    forma_mesh_to_glb, Dialect, SliceabilityReport,
};
use aetheria_rig::skeleton::{BoneId, RigProportions, SkeletonPose, WorldSkeleton, BONE_COUNT};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageTo3dWorkflowRequest {
    pub asset_name: String,
    pub image_bytes: Vec<u8>,
    pub input_source_label: String,
    #[serde(default)]
    pub output_glb_path: Option<String>,
    #[serde(default)]
    pub preview_out_path: Option<String>,
    #[serde(default)]
    pub category_hint: Option<String>,
    #[serde(default)]
    pub workflow_hint: Option<String>,
    #[serde(default)]
    pub prompt_hint: Option<String>,
    #[serde(default)]
    pub style_hint: Option<String>,
    #[serde(default)]
    pub enable_rig: Option<bool>,
    #[serde(default)]
    pub verify_wasm_pipe: bool,
    #[serde(default)]
    pub force_repair_component: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshValidationMetrics {
    pub vertices: usize,
    pub triangles: usize,
    pub watertight: bool,
    pub consistent_winding: bool,
    pub non_manifold_edges: usize,
    pub non_manifold_verts: usize,
    pub degenerate_faces: usize,
    pub nan_verts: usize,
    pub volume: f64,
    pub min_y_m: f32,
    pub max_y_m: f32,
    pub total_height_m: f32,
    pub sliceability: SliceabilityReport,
    pub symmetry_x_detected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_to_body_ratio: Option<f32>,
    #[serde(default)]
    pub proportion_issues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigDeformationSummary {
    pub enabled: bool,
    pub bone_count: usize,
    pub active_skinned_bones: usize,
    pub weight_mode: String,
    pub mean_weight_sum: f32,
    pub max_vertex_displacement_m: f32,
    pub nan_posed_verts: usize,
    pub topology_preserved: bool,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetedRepairSummary {
    pub triggered: bool,
    pub repaired_components: Vec<String>,
    pub untouched_components: usize,
    pub instructions: Vec<IrRepairInstruction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageTo3dWorkflowReport {
    pub ok: bool,
    pub workflow: String,
    pub asset_category: AssetCategory,
    pub honest_tier: String,
    pub geometry_kernel: String,
    pub execution_ms: f64,
    pub visual_understanding: VisualUnderstandingReport,
    pub construction_ir: UniversalConstructionIR,
    pub forma_pipe_script: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wasm_pipe_ok: Option<bool>,
    pub execution_report: ArtistExecutionReport,
    pub validation: MeshValidationMetrics,
    pub repair: TargetedRepairSummary,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rigging: Option<RigDeformationSummary>,
    pub glb_bytes: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_glb_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub construction_ir_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance_path: Option<String>,
}

pub struct ImageTo3dWorkflowArtifacts {
    pub report: ImageTo3dWorkflowReport,
    pub mesh: MeshData,
    pub glb_bytes: Vec<u8>,
}

fn validate_mesh_and_proportions(
    mesh: &MeshData,
    vu: &VisualUnderstandingReport,
    style_hint: Option<&str>,
) -> MeshValidationMetrics {
    let inv = forma_check_invariants(mesh);
    let feats = forma_extract_features(mesh);
    let slice = forma_check_sliceability(mesh, 16);

    // Note: Forma invariants bbox is Z-up (min[2]..max[2] == Aetheria Y-up min_y..max_y).
    let min_y_m = inv.bbox_min[2] as f32;
    let max_y_m = inv.bbox_max[2] as f32;
    let total_height_m = (max_y_m - min_y_m).max(0.0);

    let mut proportion_issues = Vec::new();
    let mut head_to_body_ratio = vu.anatomical_proportions.as_ref().map(|p| p.head_to_body_ratio);

    if vu.asset_category == AssetCategory::Character {
        if let Some(head_comp) = vu.components.iter().find(|c| c.id == "head") {
            let head_h = head_comp.dimensions_m[1].max(0.05);
            let live_ratio = total_height_m / head_h;
            head_to_body_ratio = Some(live_ratio);

            let want_chibi = style_hint
                .map(|s| {
                    let sl = s.to_ascii_lowercase();
                    sl.contains("chibi") || sl.contains("sd")
                })
                .unwrap_or(false);
            let (min_r, max_r) = if want_chibi { (2.4, 5.2) } else { (4.5, 9.0) };
            if live_ratio < min_r || live_ratio > max_r {
                proportion_issues.push(format!(
                    "head_to_body_ratio {:.2} outside [{:.1}, {:.1}]",
                    live_ratio, min_r, max_r
                ));
            }
        }
        if !(0.9..=2.6).contains(&total_height_m) {
            proportion_issues.push(format!(
                "character total_height_m {:.3}m outside [0.90, 2.60]",
                total_height_m
            ));
        }
        if min_y_m.abs() > 0.03 {
            proportion_issues.push(format!(
                "ground_clearance min_y={:.4}m exceeds 0.03m",
                min_y_m
            ));
        }
    }

    MeshValidationMetrics {
        vertices: mesh.vertices.len(),
        triangles: mesh.indices.len() / 3,
        watertight: inv.watertight,
        consistent_winding: inv.consistent_winding,
        non_manifold_edges: inv.non_manifold_edges,
        non_manifold_verts: inv.non_manifold_verts,
        degenerate_faces: inv.degenerate_faces,
        nan_verts: inv.nan_verts,
        volume: inv.volume,
        min_y_m,
        max_y_m,
        total_height_m,
        sliceability: slice,
        symmetry_x_detected: feats.symmetry[0],
        head_to_body_ratio,
        proportion_issues,
    }
}

fn find_targeted_repair_candidate(
    metrics: &MeshValidationMetrics,
    exec_ok: bool,
    ir: &UniversalConstructionIR,
    plan: &Artist3dConstructionPlan,
    style_hint: Option<&str>,
    force_component: Option<&str>,
) -> Option<(String, String, ArtistComponentSpec)> {
    if let Some(target_id) = force_component.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(existing) = plan.components.iter().find(|c| c.id == target_id) {
            let mut fixed = existing.clone();
            if let Some(mut d) = fixed.dimensions {
                d[0] *= 1.12;
                d[1] *= 1.12;
                d[2] *= 1.12;
                fixed.dimensions = Some(d);
            }
            return Some((
                "REQUESTED_TARGETED_REPAIR".into(),
                format!("Adjusted dimensions of '{}' only (+12%) leaving sibling parts untouched.", target_id),
                fixed,
            ));
        }
    }

    if !metrics.proportion_issues.is_empty() && ir.asset_identity.category == AssetCategory::Character {
        if let Some(head_spec) = plan.components.iter().find(|c| c.id == "head") {
            let want_chibi = style_hint
                .map(|s| s.to_ascii_lowercase().contains("chibi"))
                .unwrap_or(false);
            let mut fixed = head_spec.clone();
            if let Some(mut d) = fixed.dimensions {
                if want_chibi {
                    d[0] = (d[0] * 1.65).clamp(0.28, 0.44);
                    d[1] = (d[1] * 1.65).clamp(0.30, 0.46);
                    d[2] = (d[2] * 1.65).clamp(0.28, 0.44);
                } else {
                    d[0] = d[0].clamp(0.19, 0.24);
                    d[1] = d[1].clamp(0.21, 0.27);
                    d[2] = d[2].clamp(0.19, 0.24);
                }
                fixed.dimensions = Some(d);
                return Some((
                    "PROPORTION_HEAD_BODY_RATIO".into(),
                    format!(
                        "Targeted resize of 'head' to match requested character style proportion ({:?}).",
                        metrics.proportion_issues
                    ),
                    fixed,
                ));
            }
        }
    }

    if !exec_ok || metrics.non_manifold_edges > 0 || !metrics.watertight {
        if let Some(root) = plan.components.first() {
            let mut fixed = root.clone();
            fixed.construction = "prim_box".to_string();
            fixed.operators.clear();
            return Some((
                "TOPOLOGY_WATERTIGHT_REPAIR".into(),
                format!("Simplified root component '{}' to clean watertight manifold Forma primitive.", root.id),
                fixed,
            ));
        }
    }

    None
}

fn verify_character_rig_dqs(
    mesh: &MeshData,
    mesh_height_m: f32,
    style_hint: Option<&str>,
) -> RigDeformationSummary {
    let props = RigProportions::for_preset("aria", style_hint);
    let canonical_h = (props.pelvis_height
        + props.spine_lower_len
        + props.spine_upper_len
        + props.neck_len
        + props.head_radius * 1.85)
        .max(0.8);
    let scale = (mesh_height_m / canonical_h).clamp(0.4, 2.2);

    let rest_pose = SkeletonPose::default();
    let rest_skel = WorldSkeleton::solve(&rest_pose, props, scale);

    let mut posed_pose = SkeletonPose::default();
    posed_pose.set_euler(BoneId::UpperArmL, 0.72, 0.0, 0.35);
    posed_pose.set_euler(BoneId::UpperArmR, 0.0, 0.0, -0.35);
    posed_pose.set_euler(BoneId::ThighL, 0.42, 0.0, 0.0);
    posed_pose.set_euler(BoneId::ShinL, -0.55, 0.0, 0.0);
    posed_pose.set_euler(BoneId::Head, 0.12, 0.22, 0.0);
    let posed_skel = WorldSkeleton::solve(&posed_pose, props, scale);

    let mut bone_segments = Vec::with_capacity(BONE_COUNT);
    let mut rest_mats = Vec::with_capacity(BONE_COUNT);
    let mut posed_mats = Vec::with_capacity(BONE_COUNT);

    for bone in BoneId::ALL {
        let p0 = rest_skel.bone_pos(bone);
        let mut child_sum = Vec3::ZERO;
        let mut child_cnt = 0usize;
        for cb in BoneId::ALL {
            if cb.parent() == Some(bone) {
                child_sum += rest_skel.bone_pos(cb);
                child_cnt += 1;
            }
        }
        let p1 = if child_cnt > 0 {
            let avg = child_sum / (child_cnt as f32);
            if p0.distance_squared(avg) > 1e-5 {
                avg
            } else {
                p0 + rest_skel.bone_rot(bone) * Vec3::Y * (0.14 * scale)
            }
        } else {
            p0 + rest_skel.bone_rot(bone) * Vec3::Y * (0.14 * scale)
        };
        bone_segments.push((p0, p1));
        rest_mats.push(Mat4::from_rotation_translation(
            rest_skel.bone_rot(bone),
            rest_skel.bone_pos(bone),
        ));
        posed_mats.push(Mat4::from_rotation_translation(
            posed_skel.bone_rot(bone),
            posed_skel.bone_pos(bone),
        ));
    }

    let weights = compute_auto_skin_weights(&mesh.vertices, &bone_segments, &[], AutoWeightMode::Heat);
    let mut active_bones = [false; BONE_COUNT];
    let mut weight_sum_acc = 0.0f32;
    for vw in &weights {
        let mut s = 0.0f32;
        for inf in vw {
            s += inf.weight;
            if inf.bone_idx < BONE_COUNT && inf.weight > 0.01 {
                active_bones[inf.bone_idx] = true;
            }
        }
        weight_sum_acc += s;
    }
    let mean_weight_sum = if weights.is_empty() {
        0.0
    } else {
        weight_sum_acc / (weights.len() as f32)
    };
    let active_skinned_bones = active_bones.iter().filter(|&&b| b).count();

    let posed_mesh = skin_mesh_dqs_general(mesh, &weights, &rest_mats, &posed_mats);
    let mut max_disp = 0.0f32;
    let mut nan_verts = 0usize;
    for (vr, vp) in mesh.vertices.iter().zip(posed_mesh.vertices.iter()) {
        let a = Vec3::from_array(vr.pos);
        let b = Vec3::from_array(vp.pos);
        if !b.is_finite() || !Vec3::from_array(vp.normal).is_finite() {
            nan_verts += 1;
        } else {
            max_disp = max_disp.max(a.distance(b));
        }
    }
    let topology_preserved = posed_mesh.vertices.len() == mesh.vertices.len()
        && posed_mesh.indices.len() == mesh.indices.len();
    let passed = !mesh.vertices.is_empty()
        && active_skinned_bones >= 2
        && (mean_weight_sum - 1.0).abs() < 0.02
        && max_disp > 0.02
        && nan_verts == 0
        && topology_preserved;

    RigDeformationSummary {
        enabled: true,
        bone_count: BONE_COUNT,
        active_skinned_bones,
        weight_mode: "heat_dqs".into(),
        mean_weight_sum,
        max_vertex_displacement_m: max_disp,
        nan_posed_verts: nan_verts,
        topology_preserved,
        passed,
    }
}

/// Executes the unified AI Artist Image-to-3D / Image-to-Character pipeline end-to-end using
/// Visual Understanding + `UniversalConstructionIR` + Forma single geometry engine (+ Aetheria Rig).
pub fn execute_image_to_3d_workflow(
    preview_out: Option<&Path>,
    req: &ImageTo3dWorkflowRequest,
) -> Result<ImageTo3dWorkflowArtifacts, String> {
    let t0 = Instant::now();
    let workflow = req
        .workflow_hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("image_to_character");

    // Stages 1–5: Image decode, visual understanding, views, decomposition, anatomy/proportions
    let vu = analyze_image_for_3d(
        &req.image_bytes,
        req.category_hint.as_deref(),
        Some(workflow),
        req.prompt_hint.as_deref(),
    )?;

    // Stage 6: Universal Construction IR + identical Forma-Pipe source for Browser/WASM parity
    let mut ir = UniversalConstructionIR::from_visual_understanding(&vu, &req.asset_name, workflow);
    let mut plan = ir.to_artist_plan();

    // Stage 7: Single Geometry Engine Execution through Forma (`artist_3d` -> `forma_bridge` -> `forma-core`)
    let (mut exec_report, mut mesh) = execute_artist_plan_with_mesh(&plan, preview_out, 1, 1)?;

    // Stage 8: Quantitative mesh + proportion validation
    let mut validation = validate_mesh_and_proportions(&mesh, &vu, req.style_hint.as_deref());

    // Stage 9: Targeted component repair (touches ONLY offending component, preserving sibling definitions)
    let mut repaired_components = Vec::new();
    let total_components = plan.components.len();
    if let Some((issue_code, guidance, replacement)) = find_targeted_repair_candidate(
        &validation,
        exec_report.ok,
        &ir,
        &plan,
        req.style_hint.as_deref(),
        req.force_repair_component.as_deref(),
    ) {
        let comp_id = replacement.id.clone();
        let target_op = replacement.construction.clone();
        let (rep2, mesh2) =
            repair_artist_component_with_mesh(&mut plan, &comp_id, replacement, preview_out, 1, 2)?;
        exec_report = rep2;
        mesh = mesh2;
        validation = validate_mesh_and_proportions(&mesh, &vu, req.style_hint.as_deref());
        repaired_components.push(comp_id.clone());
        ir.repair_instructions.push(IrRepairInstruction {
            component_id: comp_id,
            issue_code,
            target_op,
            guidance,
        });
    }

    let forma_pipe_script = ir.to_forma_pipe();
    let wasm_pipe_ok = if req.verify_wasm_pipe {
        forma_eval_pipe_script(&forma_pipe_script, Dialect::Pipe, true)
            .map(|(_sess, obs)| obs.observation.ok)
            .ok()
    } else {
        None
    };

    // Stage 10: Aetheria Rigging Integration (Character or explicit `enableRig=true`)
    let should_rig = req
        .enable_rig
        .unwrap_or(vu.asset_category == AssetCategory::Character);
    let rigging = should_rig.then(|| {
        verify_character_rig_dqs(&mesh, validation.total_height_m, req.style_hint.as_deref())
    });

    // Stage 11: Final `.glb` export via Forma
    let glb_bytes = forma_mesh_to_glb(&mesh)?;

    let rig_ok = rigging.as_ref().map(|r| r.passed).unwrap_or(true);
    let ok = exec_report.ok
        && validation.watertight
        && validation.non_manifold_edges == 0
        && validation.nan_verts == 0
        && validation.sliceability.passed
        && rig_ok
        && wasm_pipe_ok.unwrap_or(true);

    let repair = TargetedRepairSummary {
        triggered: !repaired_components.is_empty(),
        untouched_components: total_components.saturating_sub(repaired_components.len()),
        repaired_components,
        instructions: ir.repair_instructions.clone(),
    };

    let report = ImageTo3dWorkflowReport {
        ok,
        workflow: workflow.to_string(),
        asset_category: vu.asset_category,
        honest_tier: "tier0_true_3d_forma_ai_workflow".to_string(),
        geometry_kernel: "forma_core + aetheria_artist_3d".to_string(),
        execution_ms: t0.elapsed().as_secs_f64() * 1000.0,
        visual_understanding: vu,
        construction_ir: ir,
        forma_pipe_script,
        wasm_pipe_ok,
        preview_path: exec_report.preview_path.clone(),
        execution_report: exec_report,
        validation,
        repair,
        rigging,
        glb_bytes: glb_bytes.len(),
        output_glb_path: req.output_glb_path.clone(),
        construction_ir_path: None,
        provenance_path: None,
    };

    Ok(ImageTo3dWorkflowArtifacts {
        report,
        mesh,
        glb_bytes,
    })
}

/// Builds a compact JSON provenance record for disk persistence alongside `.glb`.
pub fn build_workflow_provenance_json(
    report: &ImageTo3dWorkflowReport,
    input_source_label: &str,
) -> Value {
    json!({
        "schema": "aetheria.image-to-3d-provenance/v1",
        "workflow": report.workflow,
        "assetCategory": report.asset_category.as_str(),
        "honestTier": report.honest_tier,
        "geometryKernel": report.geometry_kernel,
        "inputSource": input_source_label,
        "views": report.visual_understanding.views.iter().map(|v| json!({
            "label": v.view_label,
            "angleDeg": v.angle_deg,
            "symmetryX": v.symmetry_x
        })).collect::<Vec<_>>(),
        "hasMultiView": report.visual_understanding.has_multi_view,
        "uncertaintyNotes": report.visual_understanding.uncertainty_notes,
        "constructionIrSchema": report.construction_ir.schema,
        "componentCount": report.construction_ir.components.len(),
        "repairedComponents": report.repair.repaired_components,
        "validation": report.validation,
        "rigging": report.rigging,
        "outputGlbPath": report.output_glb_path,
        "glbBytes": report.glb_bytes,
    })
}
