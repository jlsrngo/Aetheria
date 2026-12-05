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
//! 7. Forma single-source geometry execution (`construction_ir::execute_ir_in_forma` -> `FormaSceneSession` -> `forma-core`)
//! 8. Quantitative mesh & proportion validation (`MeshInvariants`, `SliceabilityReport`, `MeshFeatures`, character proportions)
//! 9. Targeted component repair (`construction_ir::repair_ir_component` updating ONLY offending component)
//! 10. Aetheria rigging integration (`WorldSkeleton::solve` + `auto_weight::compute_auto_skin_weights` + `skin_mesh_dqs_general`)
//! 11. Preview PNG, `.glb` export, `.construction-ir.json`, `.forma.pipe`, & `.provenance.json` emission.

use crate::studio::character_preview::render_rigged_character_preview_png;
use crate::studio::construction_ir::{
    component_emissive_rgb, execute_ir_in_forma, repair_ir_component, ComponentMeshPart,
    IrComponent, IrExecutionMetrics, IrRepairInstruction, UniversalConstructionIR,
};
use crate::studio::visual_understanding::{
    analyze_image_for_3d, apply_vision_semantic_annotation, AssetCategory, VisualUnderstandingReport,
};
use aetheria_rig::auto_weight::{compute_auto_skin_weights, skin_mesh_dqs_general, AutoWeightMode};
use aetheria_rig::mesh::MeshData;
use aetheria_rig::parametric::forma_bridge::{
    forma_check_invariants, forma_check_sliceability, forma_extract_features, SliceabilityReport,
};
use aetheria_rig::rigged_glb::{
    export_rigged_character_glb_textured, verify_rigged_glb_bytes, GlbTextureProjection,
    RiggedGlbPart, RiggedGlbVerification,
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
    #[serde(default)]
    pub semantic_annotation: Option<Value>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rigged_glb_verification: Option<RiggedGlbVerification>,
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
    pub execution_report: IrExecutionMetrics,
    pub validation: MeshValidationMetrics,
    pub repair: TargetedRepairSummary,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rigging: Option<RigDeformationSummary>,
    pub glb_bytes: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_glb_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_path: Option<String>,
    /// Renderer used for `previewPath` (`mtoon_gpu_rigged_glb` or `forma_cpu`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_renderer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub construction_ir_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance_path: Option<String>,
}

pub struct ImageTo3dWorkflowArtifacts {
    pub report: ImageTo3dWorkflowReport,
    pub mesh: MeshData,
    pub parts: Vec<ComponentMeshPart>,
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
            // Held props (staffs, banners) must not inflate the anatomical head:body ratio.
            let char_h = vu
                .anatomical_proportions
                .as_ref()
                .map(|p| p.total_height_m)
                .filter(|h| *h > 0.3)
                .map(|h| h.min(total_height_m.max(0.3)))
                .unwrap_or(total_height_m);
            let live_ratio = char_h / head_h;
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
    style_hint: Option<&str>,
    force_component: Option<&str>,
) -> Option<(String, String, IrComponent)> {
    if let Some(target_id) = force_component.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(existing) = ir.components.iter().find(|c| c.id == target_id) {
            let mut fixed = existing.clone();
            fixed.dimensions_m[0] *= 1.12;
            fixed.dimensions_m[1] *= 1.12;
            fixed.dimensions_m[2] *= 1.12;
            return Some((
                "REQUESTED_TARGETED_REPAIR".into(),
                format!("Adjusted dimensions of '{}' only (+12%) leaving sibling parts untouched.", target_id),
                fixed,
            ));
        }
    }

    if !metrics.proportion_issues.is_empty() && ir.asset_identity.category == AssetCategory::Character {
        if let Some(head_spec) = ir
            .components
            .iter()
            .find(|c| c.role.contains("head") || c.id == "head")
        {
            let want_chibi = style_hint
                .map(|s| s.to_ascii_lowercase().contains("chibi"))
                .unwrap_or(false);
            let mut fixed = head_spec.clone();
            let d = &mut fixed.dimensions_m;
            if want_chibi {
                d[0] = (d[0] * 1.65).clamp(0.28, 0.44);
                d[1] = (d[1] * 1.65).clamp(0.30, 0.46);
                d[2] = (d[2] * 1.65).clamp(0.28, 0.44);
            } else {
                d[0] = d[0].clamp(0.19, 0.24);
                d[1] = d[1].clamp(0.21, 0.27);
                d[2] = d[2].clamp(0.19, 0.24);
            }
            return Some((
                "PROPORTION_HEAD_BODY_RATIO".into(),
                format!(
                    "Targeted resize of '{}' to match requested character style proportion ({:?}).",
                    fixed.id, metrics.proportion_issues
                ),
                fixed,
            ));
        }
    }

    if !exec_ok || metrics.non_manifold_edges > 0 || !metrics.watertight {
        if let Some(root) = ir.components.first() {
            let mut fixed = root.clone();
            fixed.geometry_op.op = "prim_box".to_string();
            fixed.geometry_op.operators.clear();
            return Some((
                "TOPOLOGY_WATERTIGHT_REPAIR".into(),
                format!("Simplified root component '{}' to clean watertight manifold Forma primitive.", root.id),
                fixed,
            ));
        }
    }

    None
}

fn parse_hex_rgba(hex: &str) -> [f32; 4] {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        ) {
            return [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0];
        }
    }
    [0.72, 0.72, 0.76, 1.0]
}

/// Optional source-artwork projection forwarded into the rigged `.glb` exporter.
struct RigTextureInput<'a> {
    png: &'a [u8],
    bounds_m: [f32; 4],
    back_uv: [f32; 2],
}

fn verify_character_rig_dqs(
    mesh: &MeshData,
    mesh_height_m: f32,
    style_hint: Option<&str>,
    parts: &[ComponentMeshPart],
    ir: &UniversalConstructionIR,
    texture: Option<RigTextureInput<'_>>,
) -> Result<(RigDeformationSummary, Vec<u8>, WorldSkeleton), String> {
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

    let rig_parts: Vec<RiggedGlbPart<'_>> = if parts.is_empty() {
        vec![RiggedGlbPart {
            name: "character",
            mesh,
            base_color_rgba: [0.75, 0.75, 0.80, 1.0],
            metallic: 0.05,
            roughness: 0.65,
            primary_bone: Some("Pelvis"),
            emissive_rgb: [0.0; 3],
            projected: texture.is_some(),
            back_uv: None,
            part_texture_png: None,
            allowed_bones: None,
            mtoon: None,
        }]
    } else {
        parts
            .iter()
            .map(|p| RiggedGlbPart {
                name: &p.id,
                mesh: &p.mesh,
                base_color_rgba: parse_hex_rgba(&p.material.color_hex),
                metallic: p.material.metallic,
                roughness: p.material.roughness,
                primary_bone: p.rig_binding.as_ref().map(|b| b.bone.as_str()),
                emissive_rgb: ir
                    .components
                    .iter()
                    .find(|c| c.id == p.id)
                    .and_then(component_emissive_rgb)
                    .unwrap_or([0.0; 3]),
                projected: texture.is_some(),
                back_uv: texture
                    .as_ref()
                    .filter(|_| p.id == "head" || p.id.starts_with("hair"))
                    .map(|t| t.back_uv),
                part_texture_png: None,
                allowed_bones: None,
                mtoon: None,
            })
            .collect()
    };

    let tex = texture.as_ref().map(|t| GlbTextureProjection { png: t.png, bounds_m: t.bounds_m });
    let rigged_glb =
        export_rigged_character_glb_textured(&rig_parts, &rest_skel, AutoWeightMode::Heat, tex.as_ref())?;
    let glb_ver = verify_rigged_glb_bytes(&rigged_glb, "character_rigged.glb")?;

    let passed = !mesh.vertices.is_empty()
        && active_skinned_bones >= 2
        && (mean_weight_sum - 1.0).abs() < 0.02
        && max_disp > 0.02
        && nan_verts == 0
        && topology_preserved
        && glb_ver.passed;

    Ok((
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
            rigged_glb_verification: Some(glb_ver),
        },
        rigged_glb,
        rest_skel,
    ))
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
    let mut vu = analyze_image_for_3d(
        &req.image_bytes,
        req.category_hint.as_deref(),
        Some(workflow),
        req.prompt_hint.as_deref(),
    )?;
    if let Some(ann) = req.semantic_annotation.as_ref() {
        apply_vision_semantic_annotation(&mut vu, ann);
    }
    let style_owned = req
        .style_hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| vu.detected_style.clone());
    let style = style_owned.as_deref();

    // Stage 6: Universal Construction IR (Single Source of Truth)
    let mut ir = UniversalConstructionIR::from_visual_understanding(&vu, &req.asset_name, workflow);

    // Stage 7: Single Geometry Engine Execution directly on Forma (`FormaSceneSession` -> `forma-core`)
    let mut exec_res = execute_ir_in_forma(&ir, preview_out, 1, 1)?;

    // Stage 8: Quantitative mesh + proportion validation
    let mut validation = validate_mesh_and_proportions(&exec_res.merged_mesh, &vu, style);

    // Stage 9: Targeted component repair (touches ONLY offending component, preserving sibling cache)
    let mut repaired_components = Vec::new();
    let total_components = ir.components.len();
    if let Some((issue_code, guidance, replacement)) = find_targeted_repair_candidate(
        &validation,
        exec_res.metrics.ok,
        &ir,
        style,
        req.force_repair_component.as_deref(),
    ) {
        let comp_id = replacement.id.clone();
        exec_res = repair_ir_component(
            &mut ir,
            &comp_id,
            replacement,
            issue_code,
            guidance,
            preview_out,
            1,
            2,
        )?;
        validation = validate_mesh_and_proportions(&exec_res.merged_mesh, &vu, style);
        repaired_components.push(comp_id);
    }

    let forma_pipe_script = exec_res.forma_pipe_script.clone();
    let wasm_pipe_ok = req.verify_wasm_pipe.then_some(exec_res.metrics.ok);

    // Stage 10 & 11: Aetheria Rigging Integration + genuine skinned/animated `.glb` export & re-import verify
    let should_rig = req
        .enable_rig
        .unwrap_or(vu.asset_category == AssetCategory::Character);
    let mut preview_renderer = exec_res.metrics.preview_path.as_ref().map(|_| "forma_cpu".to_string());
    let (rigging, glb_bytes) = if should_rig {
        let rig_h = vu
            .anatomical_proportions
            .as_ref()
            .map(|p| p.total_height_m)
            .filter(|h| *h > 0.3)
            .unwrap_or(validation.total_height_m);
        let texture = match (vu.projected_texture_png.as_deref(), vu.texture_projection.as_ref()) {
            (Some(png), Some(tp)) => Some(RigTextureInput { png, bounds_m: tp.bounds_m, back_uv: tp.back_uv }),
            _ => None,
        };
        let (rig_summary, rigged_glb, rest_skel) = verify_character_rig_dqs(
            &exec_res.merged_mesh,
            rig_h,
            style,
            &exec_res.parts,
            &ir,
            texture,
        )?;
        if let Some(out) = preview_out {
            match render_rigged_character_preview_png(
                &rigged_glb,
                &rest_skel,
                validation.total_height_m,
                512,
                &[0.0, 35.0, 160.0],
            ) {
                Ok(png) => {
                    if std::fs::write(out, png).is_ok() {
                        preview_renderer = Some("mtoon_gpu_rigged_glb".into());
                    }
                }
                Err(e) => eprintln!("[aetheria] MToon GPU preview unavailable, keeping Forma preview: {e}"),
            }
        }
        (Some(rig_summary), rigged_glb)
    } else {
        (None, exec_res.scene_glb_bytes)
    };

    let rig_ok = rigging.as_ref().map(|r| r.passed).unwrap_or(true);
    let ok = exec_res.metrics.ok
        && validation.watertight
        && validation.non_manifold_edges == 0
        && validation.nan_verts == 0
        && validation.sliceability.passed
        && rig_ok;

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
        geometry_kernel: "forma_core".to_string(),
        execution_ms: t0.elapsed().as_secs_f64() * 1000.0,
        visual_understanding: vu,
        construction_ir: ir,
        forma_pipe_script,
        wasm_pipe_ok,
        preview_path: exec_res.metrics.preview_path.clone(),
        preview_renderer,
        execution_report: exec_res.metrics,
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
        mesh: exec_res.merged_mesh,
        parts: exec_res.parts,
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
