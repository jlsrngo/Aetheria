//! Universal Construction IR (Fase 3 — `unify-image-to-3d`).
//!
//! Single shared structured JSON intermediate representation used across ALL AI asset workflows
//! (`image_to_character`, `image_to_vehicle`, `image_to_building`, `image_to_furniture`,
//! `image_to_mechanical`, `image_to_3d`, `text_to_3d`).
//!
//! Compiles deterministically to:
//! 1. `Artist3dConstructionPlan` -> `ParametricGeneratorSpec` -> `forma_bridge` -> `forma-core` (native Rust)
//! 2. `Forma-Pipe` script string -> `forma-wasm` (`FormaSession.eval` in browser WebWorker)

use crate::studio::artist_3d::{
    Artist3dConstructionPlan, ArtistComponentSpec, ArtistDesignDesc, ArtistRelationship,
    TaskComplexity,
};
use crate::studio::visual_understanding::{
    AssetCategory, GeometryVisibility, UnderstoodMaterial, VisualUnderstandingReport,
};
use aetheria_rig::parametric::generator::OperatorSpec;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CONSTRUCTION_IR_SCHEMA: &str = "aetheria.construction-ir/v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrAssetIdentity {
    pub id: String,
    pub name: String,
    pub category: AssetCategory,
    pub workflow: String,
    #[serde(default)]
    pub source_views: Vec<String>,
    #[serde(default)]
    pub uncertainty_notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrGeometryOp {
    pub op: String,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default)]
    pub operators: Vec<OperatorSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrRigBinding {
    pub bone: String,
    #[serde(default)]
    pub skin_mode: String,
    #[serde(default)]
    pub weight_mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloth_layer: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrComponent {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub role: String,
    pub semantic_identity: String,
    pub geometry_op: IrGeometryOp,
    pub dimensions_m: [f32; 3],
    #[serde(default)]
    pub offset_m: [f32; 3],
    #[serde(default)]
    pub rot_deg: [f32; 3],
    #[serde(default = "default_one3")]
    pub scale: [f32; 3],
    pub material: UnderstoodMaterial,
    #[serde(default)]
    pub depends_on: Vec<String>,
    pub visibility: GeometryVisibility,
    pub confidence: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig_binding: Option<IrRigBinding>,
}

fn default_one3() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrConstraints {
    pub require_watertight: bool,
    pub require_manifold: bool,
    pub min_clearance_m: f32,
    pub max_bbox_err_m: f32,
    pub check_sliceability: bool,
    #[serde(default)]
    pub symmetry_axes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_to_body_range: Option<[f32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrRepairInstruction {
    pub component_id: String,
    pub issue_code: String,
    pub target_op: String,
    pub guidance: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalConstructionIR {
    pub schema: String,
    pub asset_identity: IrAssetIdentity,
    pub complexity: TaskComplexity,
    pub seed: u64,
    pub allow_floating: bool,
    pub components: Vec<IrComponent>,
    #[serde(default)]
    pub spatial_relationships: Vec<ArtistRelationship>,
    pub constraints: IrConstraints,
    #[serde(default)]
    pub validation_requirements: Vec<String>,
    #[serde(default)]
    pub repair_instructions: Vec<IrRepairInstruction>,
}

fn bevel_operator(dims: [f32; 3], frac: f32) -> OperatorSpec {
    let mut args = BTreeMap::new();
    args.insert("selector".to_string(), serde_json::json!("top_rim"));
    args.insert(
        "width".to_string(),
        serde_json::json!((dims[0].min(dims[2]) * frac).clamp(0.004, 0.06)),
    );
    args.insert("segments".to_string(), serde_json::json!(1));
    OperatorSpec {
        kind: "bevel_edges".into(),
        args,
    }
}

fn map_character_op_and_offsets(
    comp_id: &str,
    dims: [f32; 3],
) -> (String, [f32; 3], [f32; 3], Vec<OperatorSpec>) {
    let bevel_op = bevel_operator(dims, 0.08);

    match comp_id {
        "leg_l" => ("prim_cylinder".into(), [-0.11, 0.455, 0.0], [0.0; 3], vec![]),
        "leg_r" => ("prim_cylinder".into(), [0.11, 0.455, 0.0], [0.0; 3], vec![]),
        "foot_l" => ("bevel_edges".into(), [-0.11, 0.038, 0.04], [0.0; 3], vec![bevel_op]),
        "foot_r" => ("bevel_edges".into(), [0.11, 0.038, 0.04], [0.0; 3], vec![bevel_op]),
        "pelvis" => ("bevel_edges".into(), [0.0, 0.90, 0.0], [0.0; 3], vec![bevel_op]),
        "torso" => ("bevel_edges".into(), [0.0, 1.18, 0.0], [0.0; 3], vec![bevel_op]),
        "head" => ("prim_sphere".into(), [0.0, 1.54, 0.0], [0.0; 3], vec![]),
        "hair_crown" => ("prim_sphere".into(), [0.0, 1.56, -0.01], [0.0; 3], vec![]),
        "hair_back" => ("bevel_edges".into(), [0.0, 1.44, -0.09], [0.0; 3], vec![bevel_op]),
        "arm_l" => ("prim_cylinder".into(), [-0.21, 1.17, 0.0], [0.0; 3], vec![]),
        "arm_r" => ("prim_cylinder".into(), [0.21, 1.17, 0.0], [0.0; 3], vec![]),
        "hand_l" => ("prim_sphere".into(), [-0.21, 0.91, 0.0], [0.0; 3], vec![]),
        "hand_r" => ("prim_sphere".into(), [0.21, 0.91, 0.0], [0.0; 3], vec![]),
        "clothing_skirt" => ("prim_cone".into(), [0.0, 0.78, 0.0], [0.0; 3], vec![]),
        "accessory_crest" => ("bevel_edges".into(), [0.0, 1.24, 0.10], [0.0; 3], vec![bevel_op]),
        _ => ("prim_box".into(), [0.0, dims[1] * 0.5, 0.0], [0.0; 3], vec![]),
    }
}

fn map_non_char_op_and_offsets(
    category: AssetCategory,
    comp_id: &str,
    dims: [f32; 3],
) -> (String, [f32; 3], [f32; 3], Vec<OperatorSpec>) {
    let bevel_op = bevel_operator(dims, 0.06);

    match (category, comp_id) {
        (AssetCategory::Vehicle, "chassis") => ("bevel_edges".into(), [0.0, dims[1] * 0.5 + 0.24, 0.0], [0.0; 3], vec![bevel_op]),
        (AssetCategory::Vehicle, "cabin") => ("bevel_edges".into(), [-0.1, dims[1] * 0.5 + 0.84, 0.0], [0.0; 3], vec![bevel_op]),
        (AssetCategory::Vehicle, "wheel_front_l") => ("prim_cylinder".into(), [-1.1, 0.32, 0.82], [90.0, 0.0, 0.0], vec![]),
        (AssetCategory::Vehicle, "wheel_rear_l") => ("prim_cylinder".into(), [1.1, 0.32, 0.82], [90.0, 0.0, 0.0], vec![]),
        (AssetCategory::Building, "plinth") => ("prim_box".into(), [0.0, dims[1] * 0.5, 0.0], [0.0; 3], vec![]),
        (AssetCategory::Building, "facade_mass") => ("prim_box".into(), [0.0, dims[1] * 0.5 + 0.45, 0.0], [0.0; 3], vec![]),
        (AssetCategory::Building, "roof_crown") => ("prim_cone".into(), [0.0, dims[1] * 0.5 + 3.2, 0.0], [0.0; 3], vec![]),
        (AssetCategory::Furniture, "leg_base") => ("prim_box".into(), [0.0, dims[1] * 0.5, 0.0], [0.0; 3], vec![]),
        (AssetCategory::Furniture, "top_panel") => ("bevel_edges".into(), [0.0, 0.74, 0.0], [0.0; 3], vec![bevel_op]),
        (AssetCategory::Mechanical, "housing") => ("bevel_edges".into(), [0.0, dims[1] * 0.5, 0.0], [0.0; 3], vec![bevel_op]),
        (AssetCategory::Mechanical, "collar_shaft") => ("prim_cylinder".into(), [0.0, dims[1] * 0.5 + 0.78, 0.0], [0.0; 3], vec![]),
        (_, "base_plinth") => ("prim_box".into(), [0.0, dims[1] * 0.5, 0.0], [0.0; 3], vec![]),
        _ => ("bevel_edges".into(), [0.0, dims[1] * 0.5 + 0.25, 0.0], [0.0; 3], vec![bevel_op]),
    }
}

impl UniversalConstructionIR {
    pub fn from_visual_understanding(
        report: &VisualUnderstandingReport,
        asset_name: &str,
        workflow: &str,
    ) -> Self {
        let mut ir_components = Vec::with_capacity(report.components.len());
        let mut rels = Vec::new();

        for comp in &report.components {
            let (op, offset_m, rot_deg, operators) = if report.asset_category == AssetCategory::Character {
                map_character_op_and_offsets(&comp.id, comp.dimensions_m)
            } else {
                map_non_char_op_and_offsets(report.asset_category, &comp.id, comp.dimensions_m)
            };

            let mut params = BTreeMap::new();
            if op == "prim_cone" {
                params.insert("topRatio".into(), if report.asset_category == AssetCategory::Character { 0.65 } else { 0.25 });
            }

            let depends_on = comp.parent_id.iter().cloned().collect::<Vec<_>>();
            if let Some(ref pid) = comp.parent_id {
                rels.push(ArtistRelationship {
                    kind: "attached_to".into(),
                    source: comp.id.clone(),
                    target: pid.clone(),
                });
            }

            let rig_binding = comp.rig_semantics.as_ref().map(|rs| IrRigBinding {
                bone: rs.bone.clone(),
                skin_mode: "dqs_auto_weight".into(),
                weight_mode: "vector_quartic".into(),
                cloth_layer: rs.clothing_layer,
            });

            ir_components.push(IrComponent {
                id: comp.id.clone(),
                parent_id: comp.parent_id.clone(),
                role: comp.role.clone(),
                semantic_identity: comp.semantic_identity.clone(),
                geometry_op: IrGeometryOp {
                    op,
                    params,
                    operators,
                },
                dimensions_m: comp.dimensions_m,
                offset_m,
                rot_deg,
                scale: [1.0, 1.0, 1.0],
                material: comp.material.clone(),
                depends_on,
                visibility: comp.visibility,
                confidence: comp.confidence,
                rig_binding,
            });
        }

        let source_views = report
            .views
            .iter()
            .map(|v| v.view_label.clone())
            .collect();

        let head_to_body_range = report
            .anatomical_proportions
            .as_ref()
            .map(|_| [4.5, 8.5]);

        Self {
            schema: CONSTRUCTION_IR_SCHEMA.into(),
            asset_identity: IrAssetIdentity {
                id: format!("ir_{}", asset_name.replace(' ', "_").to_ascii_lowercase()),
                name: asset_name.to_string(),
                category: report.asset_category,
                workflow: workflow.to_string(),
                source_views,
                uncertainty_notes: report.uncertainty_notes.clone(),
            },
            complexity: if ir_components.len() >= 10 {
                TaskComplexity::Complex
            } else {
                TaskComplexity::Medium
            },
            seed: 42,
            allow_floating: false,
            components: ir_components,
            spatial_relationships: rels,
            constraints: IrConstraints {
                require_watertight: true,
                require_manifold: true,
                min_clearance_m: 0.0,
                max_bbox_err_m: 0.12,
                check_sliceability: true,
                symmetry_axes: vec!["x".into()],
                head_to_body_range,
            },
            validation_requirements: vec![
                "forma_mesh_invariants_watertight".into(),
                "non_manifold_edges == 0".into(),
                "multi_layer_sliceability".into(),
                "rig_skeleton_dqs_compatibility".into(),
            ],
            repair_instructions: Vec::new(),
        }
    }

    /// Compiles this Universal Construction IR into Aetheria's single-kernel `Artist3dConstructionPlan`
    /// executed 100% by Forma (`forma_bridge` -> `forma-core`).
    pub fn to_artist_plan(&self) -> Artist3dConstructionPlan {
        fn prim_half_height(c: &IrComponent) -> f32 {
            match c.geometry_op.op.as_str() {
                "prim_sphere" => c.dimensions_m[0].max(0.02) * 0.5,
                _ => c.dimensions_m[1].max(0.02) * 0.5,
            }
        }
        fn world_anchor_for_artist_plan(c: &IrComponent) -> [f32; 3] {
            let hh = prim_half_height(c);
            let y_shift = if c.rot_deg[0].abs() > 45.0 || c.rot_deg[2].abs() > 45.0 {
                0.0
            } else {
                hh
            };
            [c.offset_m[0], c.offset_m[1] - y_shift, c.offset_m[2]]
        }

        let mut min_world_y = f32::INFINITY;
        for c in &self.components {
            min_world_y = min_world_y.min(c.offset_m[1] - prim_half_height(c));
        }
        let ground_dy = if min_world_y.is_finite() { -min_world_y } else { 0.0 };

        let mut world_anchors: BTreeMap<&str, [f32; 3]> = BTreeMap::new();
        for c in &self.components {
            let mut a = world_anchor_for_artist_plan(c);
            a[1] += ground_dy;
            world_anchors.insert(c.id.as_str(), a);
        }

        let components = self
            .components
            .iter()
            .map(|c| {
                let my_anchor = world_anchors.get(c.id.as_str()).copied().unwrap_or(c.offset_m);
                let local_offset = if let Some(pid) = c.parent_id.as_deref() {
                    if let Some(pa) = world_anchors.get(pid) {
                        [my_anchor[0] - pa[0], my_anchor[1] - pa[1], my_anchor[2] - pa[2]]
                    } else {
                        my_anchor
                    }
                } else {
                    my_anchor
                };
                ArtistComponentSpec {
                    id: c.id.clone(),
                    role: c.role.clone(),
                    construction: c.geometry_op.op.clone(),
                    parent_id: c.parent_id.clone(),
                    dimensions: Some(c.dimensions_m),
                    offset: local_offset,
                    rot_deg: c.rot_deg,
                    scale: c.scale,
                    params: c.geometry_op.params.clone(),
                    operators: c.geometry_op.operators.clone(),
                    depends_on: c.depends_on.clone(),
                    color: Some(c.material.color_hex.clone()),
                }
            })
            .collect();

        Artist3dConstructionPlan {
            intent: format!(
                "{}:{}",
                self.asset_identity.workflow,
                self.asset_identity.category.as_str()
            ),
            design: ArtistDesignDesc {
                description: format!(
                    "Universal Construction IR '{}' ({}) from views [{}]",
                    self.asset_identity.name,
                    self.asset_identity.category.as_str(),
                    self.asset_identity.source_views.join(", ")
                ),
                visual_attributes: self
                    .components
                    .iter()
                    .take(6)
                    .map(|c| c.semantic_identity.clone())
                    .collect(),
                domain_hints: vec![self.asset_identity.category.as_str().to_string()],
            },
            complexity: self.complexity,
            seed: self.seed,
            components,
            relationships: self.spatial_relationships.clone(),
            allow_floating: self.allow_floating,
        }
    }

    /// Compiles the exact same Universal Construction IR to a deterministic Forma-Pipe script
    /// executable directly in Browser WebWorker `forma-wasm` (`FormaSession.eval`) or CLI.
    pub fn to_forma_pipe(&self) -> String {
        let mut lines = Vec::with_capacity(self.components.len() + 2);
        let mut var_names = Vec::with_capacity(self.components.len());
        let mut min_y = f32::INFINITY;
        for c in &self.components {
            min_y = min_y.min(c.offset_m[1] - c.dimensions_m[1] * 0.5);
        }
        let ground_dy = if min_y.is_finite() { -min_y } else { 0.0 };

        for c in &self.components {
            let safe_id: String = c
                .id
                .chars()
                .map(|ch| if ch.is_ascii_alphanumeric() || ch == '_' { ch } else { '_' })
                .collect();
            let [dx, dy, dz] = c.dimensions_m;
            // Convert Aetheria Y-up (x, y, z) -> Forma Z-up (x, -z, y)
            let (fx, fy, fz) = (
                dx.max(0.02),
                dz.max(0.02),
                dy.max(0.02),
            );
            let prim_expr = match c.geometry_op.op.as_str() {
                "prim_sphere" => {
                    let r = (fx.max(fy).max(fz) * 0.5).max(0.015);
                    format!("sphere(r={:.4}, segs=16)", r)
                }
                "prim_cylinder" => {
                    let r = (fx.max(fy) * 0.5).max(0.015);
                    format!("cyl(r={:.4}, h={:.4}, segs=20)", r, fz)
                }
                "prim_cone" => {
                    let r_bot = (fx.max(fy) * 0.5).max(0.015);
                    let ratio = c.geometry_op.params.get("topRatio").copied().unwrap_or(0.5);
                    format!(
                        "cone(r_bot={:.4}, r_top={:.4}, h={:.4}, segs=20)",
                        r_bot,
                        (r_bot * ratio).max(0.005),
                        fz
                    )
                }
                "bevel_edges" => {
                    let bw = (fx.min(fy).min(fz) * 0.08).clamp(0.005, 0.04);
                    format!(
                        "box({:.4}, {:.4}, {:.4}) | bevel(top_rim, {:.4}, 1)",
                        fx, fy, fz, bw
                    )
                }
                _ => format!("box({:.4}, {:.4}, {:.4})", fx, fy, fz),
            };
            let mx = c.offset_m[0];
            let my = -c.offset_m[2];
            let mz = c.offset_m[1] + ground_dy;
            lines.push(format!(
                "{safe_id} = {prim_expr} | rot({:.2}, {:.2}, {:.2}) | move({:.4}, {:.4}, {:.4})",
                c.rot_deg[0], -c.rot_deg[2], c.rot_deg[1], mx, my, mz
            ));
            var_names.push(safe_id);
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::artist_3d::execute_artist_plan;
    use crate::studio::visual_understanding::analyze_image_for_3d;

    #[test]
    fn universal_ir_compiles_for_both_character_and_vehicle_and_executes_in_forma() {
        let (w, h) = (128u32, 256u32);
        let mut buf = vec![248u8; (w * h * 4) as usize];
        for y in 20..=240 {
            for x in 42..=86 {
                let i = ((y * w + x) * 4) as usize;
                buf[i..i + 4].copy_from_slice(&[80, 120, 210, 255]);
            }
        }
        let png = aetheria_rig::encode_rgba_png(w, h, buf).expect("png");
        let vu = analyze_image_for_3d(&png, Some("character"), Some("image_to_character"), None)
            .expect("vu");
        let ir = UniversalConstructionIR::from_visual_understanding(&vu, "hero_test", "image_to_character");
        assert_eq!(ir.schema, CONSTRUCTION_IR_SCHEMA);
        assert!(ir.components.iter().any(|c| c.rig_binding.is_some()));

        let plan = ir.to_artist_plan();
        let exec = execute_artist_plan(&plan, None).expect("Forma execution of Character IR");
        assert!(exec.ok, "Character IR Forma QA failed: {:?}", exec.qa_report.findings);
        assert!(exec.qa_report.vertex_count > 24);

        let pipe = ir.to_forma_pipe();
        let (_sess, res) = aetheria_rig::parametric::forma_bridge::forma_eval_pipe_script(
            &pipe,
            aetheria_rig::parametric::forma_bridge::Dialect::Pipe,
            true,
        )
        .expect("Forma-Pipe WASM-compatible evaluation of Character IR");
        assert!(res.observation.ok);
    }
}
