use crate::construction::ir::{AnchorDef, ConstructionIr, SemanticConstraint};
use geometry::measure::{AnchorRule, MeasureAxis, MeasureDir, SectionStatKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_version() -> u32 {
    1
}

fn default_ref_height() -> f64 {
    1.0
}

fn default_measure_tol() -> f64 {
    0.08
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SliceWidthSample {
    pub z_frac: f64,
    pub width_ratio: f64,
    #[serde(default)]
    pub center_x_offset: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRatioSample {
    pub id: String,
    pub num: [String; 2],
    pub den: [String; 2],
    #[serde(default)]
    pub axis: Option<String>,
    pub ratio: f64,
    #[serde(default)]
    pub tolerance: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaletteSwatch {
    pub rgb: [f64; 3],
    pub share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasureDoc {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub source: String,
    #[serde(default = "default_ref_height")]
    pub reference_height_m: f64,
    pub aspect_ratio: f64,
    #[serde(default)]
    pub depth_ratio: Option<f64>,
    #[serde(default)]
    pub symmetry_x: Option<f64>,
    #[serde(default)]
    pub slice_widths: Vec<SliceWidthSample>,
    #[serde(default)]
    pub landmarks: BTreeMap<String, [f64; 2]>,
    #[serde(default)]
    pub pair_ratios: Vec<PairRatioSample>,
    #[serde(default)]
    pub palette: Vec<PaletteSwatch>,
    #[serde(default = "default_measure_tol")]
    pub default_tolerance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledMeasureConstraints {
    pub overall_bounds: [f64; 3],
    pub overall_bounds_tolerance: [f64; 2],
    pub anchors: BTreeMap<String, AnchorDef>,
    pub constraints: Vec<SemanticConstraint>,
}

fn validate_measure_doc(doc: &MeasureDoc) -> Result<(), String> {
    if !doc.reference_height_m.is_finite() || doc.reference_height_m <= 0.0 {
        return Err("[CHECK] MeasureDoc.referenceHeightM must be finite and > 0".into());
    }
    if !doc.aspect_ratio.is_finite() || doc.aspect_ratio <= 0.0 {
        return Err("[CHECK] MeasureDoc.aspectRatio must be finite and > 0".into());
    }
    if !doc.default_tolerance.is_finite()
        || doc.default_tolerance <= 0.0
        || doc.default_tolerance >= 0.5
    {
        return Err("[CHECK] MeasureDoc.defaultTolerance must be in (0.0, 0.5)".into());
    }
    for (i, s) in doc.slice_widths.iter().enumerate() {
        if !s.z_frac.is_finite() || s.z_frac <= 0.0 || s.z_frac >= 1.0 {
            return Err(format!(
                "[CHECK] MeasureDoc.sliceWidths[{i}].zFrac must be in (0, 1)"
            ));
        }
        if !s.width_ratio.is_finite() || s.width_ratio <= 0.0 {
            return Err(format!(
                "[CHECK] MeasureDoc.sliceWidths[{i}].widthRatio must be > 0"
            ));
        }
    }
    for (i, p) in doc.pair_ratios.iter().enumerate() {
        if !p.ratio.is_finite() || p.ratio <= 0.0 {
            return Err(format!(
                "[CHECK] MeasureDoc.pairRatios[{i}].ratio must be > 0"
            ));
        }
        if let Some(t) = p.tolerance {
            if !t.is_finite() || t <= 0.0 || t >= 1.0 {
                return Err(format!(
                    "[CHECK] MeasureDoc.pairRatios[{i}].tolerance must be in (0, 1)"
                ));
            }
        }
    }
    Ok(())
}

pub fn compile_measure_doc(
    doc: &MeasureDoc,
    target_part: &str,
    landmark_anchors: &BTreeMap<String, String>,
) -> Result<CompiledMeasureConstraints, String> {
    validate_measure_doc(doc)?;
    let part = target_part.trim();
    if part.is_empty() {
        return Err("[CHECK] compile_measure_doc requires a non-empty target_part".into());
    }

    let tol = doc.default_tolerance;
    let h = doc.reference_height_m;
    let w = h * doc.aspect_ratio;
    let d = h * doc.depth_ratio.unwrap_or(doc.aspect_ratio);

    let mut anchors: BTreeMap<String, AnchorDef> = BTreeMap::new();
    let mut constraints: Vec<SemanticConstraint> = Vec::new();

    let z_min_id = format!("ref_{part}_z_min");
    let z_max_id = format!("ref_{part}_z_max");
    anchors.insert(
        z_min_id.clone(),
        AnchorDef {
            part: part.to_string(),
            rule: AnchorRule::Extremum {
                axis: MeasureAxis::Z,
                dir: MeasureDir::Min,
            },
        },
    );
    anchors.insert(
        z_max_id.clone(),
        AnchorDef {
            part: part.to_string(),
            rule: AnchorRule::Extremum {
                axis: MeasureAxis::Z,
                dir: MeasureDir::Max,
            },
        },
    );

    let x_min_id = format!("ref_{part}_x_min");
    let x_max_id = format!("ref_{part}_x_max");
    anchors.insert(
        x_min_id.clone(),
        AnchorDef {
            part: part.to_string(),
            rule: AnchorRule::Extremum {
                axis: MeasureAxis::X,
                dir: MeasureDir::Min,
            },
        },
    );
    anchors.insert(
        x_max_id.clone(),
        AnchorDef {
            part: part.to_string(),
            rule: AnchorRule::Extremum {
                axis: MeasureAxis::X,
                dir: MeasureDir::Max,
            },
        },
    );

    let aspect_band = (doc.aspect_ratio * tol).max(0.02);
    constraints.push(SemanticConstraint::RatioOfDistances {
        id: Some(format!("ref:{part}:aspect_ratio")),
        num: [x_min_id, x_max_id],
        den: [z_min_id.clone(), z_max_id.clone()],
        axis: None,
        min: (doc.aspect_ratio - aspect_band).max(0.01),
        max: doc.aspect_ratio + aspect_band,
    });

    for s in &doc.slice_widths {
        let pct = (s.z_frac * 100.0).round() as usize;
        let s_min_id = format!("ref_{part}_slice_{pct}_min");
        let s_max_id = format!("ref_{part}_slice_{pct}_max");
        anchors.insert(
            s_min_id.clone(),
            AnchorDef {
                part: part.to_string(),
                rule: AnchorRule::SectionStat {
                    axis: MeasureAxis::Z,
                    at: s.z_frac,
                    stat_axis: Some(MeasureAxis::X),
                    stat: SectionStatKind::Min,
                },
            },
        );
        anchors.insert(
            s_max_id.clone(),
            AnchorDef {
                part: part.to_string(),
                rule: AnchorRule::SectionStat {
                    axis: MeasureAxis::Z,
                    at: s.z_frac,
                    stat_axis: Some(MeasureAxis::X),
                    stat: SectionStatKind::Max,
                },
            },
        );
        let band = (s.width_ratio * tol).max(0.02);
        constraints.push(SemanticConstraint::RatioOfDistances {
            id: Some(format!("ref:{part}:slice_{pct}_width_ratio")),
            num: [s_min_id, s_max_id],
            den: [z_min_id.clone(), z_max_id.clone()],
            axis: None,
            min: (s.width_ratio - band).max(0.01),
            max: s.width_ratio + band,
        });
    }

    for pr in &doc.pair_ratios {
        let resolve = |name: &str| -> String {
            landmark_anchors
                .get(name)
                .cloned()
                .unwrap_or_else(|| name.to_string())
        };
        let p_tol = pr.tolerance.unwrap_or(tol);
        let band = (pr.ratio * p_tol).max(0.015);
        constraints.push(SemanticConstraint::RatioOfDistances {
            id: Some(format!("ref:pair:{}", pr.id)),
            num: [resolve(&pr.num[0]), resolve(&pr.num[1])],
            den: [resolve(&pr.den[0]), resolve(&pr.den[1])],
            axis: pr.axis.clone(),
            min: (pr.ratio - band).max(0.005),
            max: pr.ratio + band,
        });
    }

    if doc.symmetry_x.is_some_and(|s| s >= 0.85) {
        let sym_tol = (h * tol * 0.5).max(1e-4);
        constraints.push(SemanticConstraint::Symmetry {
            left: part.to_string(),
            right: part.to_string(),
            axis: "x".to_string(),
            tolerance: sym_tol,
        });
    }

    let bounds_tol = [(1.0 - tol).max(0.5), 1.0 + tol];
    Ok(CompiledMeasureConstraints {
        overall_bounds: [w, d, h],
        overall_bounds_tolerance: bounds_tol,
        anchors,
        constraints,
    })
}

pub fn apply_measure_doc_to_ir(
    ir: &mut ConstructionIr,
    doc: &MeasureDoc,
    target_part: &str,
    landmark_anchors: &BTreeMap<String, String>,
) -> Result<CompiledMeasureConstraints, String> {
    let compiled = compile_measure_doc(doc, target_part, landmark_anchors)?;
    for (k, v) in &compiled.anchors {
        ir.anchors.entry(k.clone()).or_insert_with(|| v.clone());
    }
    ir.constraints.extend(compiled.constraints.clone());
    if ir.overall_bounds.is_none() {
        ir.overall_bounds = Some(compiled.overall_bounds);
    }
    if ir.overall_bounds_tolerance.is_none() {
        ir.overall_bounds_tolerance = Some(compiled.overall_bounds_tolerance);
    }
    Ok(compiled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::construction::{
        plan_and_build, ComponentNode, GeometryIntent, LoftSectionSpec, SpatialRelation,
    };

    fn make_tapered_vessel_ir(bottom_rx: f64, q1_rx: f64, mid_rx: f64, q3_rx: f64, top_rx: f64, h: f64) -> ConstructionIr {
        ConstructionIr {
            object_id: "tapered_vessel".into(),
            description: "Symmetric tapered loft".into(),
            components: vec![ComponentNode {
                id: "body".into(),
                role: "body".into(),
                parent: None,
                geometry: GeometryIntent::Loft {
                    sections: vec![
                        LoftSectionSpec::Ellipse {
                            z: 0.0,
                            rx: bottom_rx,
                            ry: bottom_rx,
                            cx: 0.0,
                            cy: 0.0,
                        },
                        LoftSectionSpec::Ellipse {
                            z: h * 0.25,
                            rx: q1_rx,
                            ry: q1_rx,
                            cx: 0.0,
                            cy: 0.0,
                        },
                        LoftSectionSpec::Ellipse {
                            z: h * 0.5,
                            rx: mid_rx,
                            ry: mid_rx,
                            cx: 0.0,
                            cy: 0.0,
                        },
                        LoftSectionSpec::Ellipse {
                            z: h * 0.75,
                            rx: q3_rx,
                            ry: q3_rx,
                            cx: 0.0,
                            cy: 0.0,
                        },
                        LoftSectionSpec::Ellipse {
                            z: h,
                            rx: top_rx,
                            ry: top_rx,
                            cx: 0.0,
                            cy: 0.0,
                        },
                    ],
                    segments: Some(24),
                    thickness: None,
                    smooth: Some(false),
                },
                modifiers: vec![],
                placement: SpatialRelation::default(),
                material: None,
                rig_group: None,
            }],
            ..ConstructionIr::default()
        }
    }

    #[test]
    fn compiled_measure_doc_passes_matching_loft_and_rejects_mismatched_slice() {
        let doc = MeasureDoc {
            version: 1,
            source: "analytic_ref.png".into(),
            reference_height_m: 1.0,
            aspect_ratio: 0.60,
            depth_ratio: Some(0.60),
            symmetry_x: Some(0.98),
            slice_widths: vec![
                SliceWidthSample {
                    z_frac: 0.25,
                    width_ratio: 0.40,
                    center_x_offset: 0.0,
                },
                SliceWidthSample {
                    z_frac: 0.50,
                    width_ratio: 0.60,
                    center_x_offset: 0.0,
                },
                SliceWidthSample {
                    z_frac: 0.75,
                    width_ratio: 0.45,
                    center_x_offset: 0.0,
                },
            ],
            landmarks: BTreeMap::new(),
            pair_ratios: vec![],
            palette: vec![],
            default_tolerance: 0.08,
        };

        let mut good_ir = make_tapered_vessel_ir(0.10, 0.20, 0.30, 0.225, 0.15, 1.0);
        apply_measure_doc_to_ir(&mut good_ir, &doc, "body", &BTreeMap::new())
            .expect("apply measure doc");
        let (res_ok, _) = plan_and_build(&good_ir).expect("build matching loft");
        assert!(
            res_ok.overall_passed,
            "matching loft failed measure_doc constraints: {:#?}",
            res_ok.constraint_results
        );

        let mut bad_ir = make_tapered_vessel_ir(0.10, 0.20, 0.15, 0.225, 0.15, 1.0);
        apply_measure_doc_to_ir(&mut bad_ir, &doc, "body", &BTreeMap::new())
            .expect("apply measure doc to bad ir");
        let (res_bad, _) = plan_and_build(&bad_ir).expect("build mismatched loft");
        assert!(!res_bad.overall_passed);
        let mid_slice = res_bad
            .constraint_results
            .iter()
            .find(|r| r.id == "ref:body:slice_50_width_ratio")
            .expect("slice_50_width_ratio result");
        assert!(!mid_slice.passed);
        assert!(
            (mid_slice.measured - 0.30).abs() <= 0.02,
            "expected ~0.30 measured width ratio, got {}",
            mid_slice.measured
        );
        assert!(mid_slice.error < -0.20);
    }

    #[test]
    fn generic_parametric_registry_processes_custom_non_organic_builder_from_data_map() {
        use crate::construction::parametric_maps::{
            derive_spec_from_measure, ParametricBuilderMap, ParametricBuilderRegistry,
            ParametricRule,
        };
        use geometry::core::primitives::make_box;

        let map = ParametricBuilderMap {
            id: "test_prism".into(),
            aliases: vec!["prism_alias".into()],
            description: "Synthetic test builder".into(),
            morph_rules: vec![
                ParametricRule {
                    param: "sx".into(),
                    source: "raw.w".into(),
                    pre_offset: 0.0,
                    scale: 2.0,
                    offset: 0.0,
                    min: 0.1,
                    max: 4.0,
                    fallback_source: None,
                    fallback_scale: 1.0,
                    fallback_min: None,
                    fallback_max: None,
                    divide_by: None,
                    divide_min: None,
                },
                ParametricRule {
                    param: "sz".into(),
                    source: "raw.h".into(),
                    pre_offset: -0.5,
                    scale: 1.0,
                    offset: 1.0,
                    min: 0.2,
                    max: 3.0,
                    fallback_source: None,
                    fallback_scale: 1.0,
                    fallback_min: None,
                    fallback_max: None,
                    divide_by: None,
                    divide_min: None,
                },
            ],
            measure_rules: vec![
                ParametricRule {
                    param: "sz".into(),
                    source: "reference_height_m".into(),
                    pre_offset: 0.0,
                    scale: 1.0,
                    offset: 0.0,
                    min: 0.2,
                    max: 5.0,
                    fallback_source: None,
                    fallback_scale: 1.0,
                    fallback_min: None,
                    fallback_max: None,
                    divide_by: None,
                    divide_min: None,
                },
                ParametricRule {
                    param: "sx".into(),
                    source: "slice_width@0.50".into(),
                    pre_offset: 0.0,
                    scale: 1.0,
                    offset: 0.0,
                    min: 0.1,
                    max: 4.0,
                    fallback_source: Some("aspect_ratio".into()),
                    fallback_scale: 1.0,
                    fallback_min: None,
                    fallback_max: None,
                    divide_by: None,
                    divide_min: None,
                },
            ],
            measure_defaults: serde_json::Map::new(),
            round_decimals: 3,
            default_part_id: "prism".into(),
            default_material: None,
            forma_pipe_recipe: None,
        };

        let mut reg = ParametricBuilderRegistry::with_embedded_catalog();
        reg.register_builder(map.clone(), |mapped, op_id| {
            let sx = mapped.get("sx").and_then(|v| v.as_f64()).unwrap_or(1.0);
            let sy = mapped.get("sy").and_then(|v| v.as_f64()).unwrap_or(sx);
            let sz = mapped.get("sz").and_then(|v| v.as_f64()).unwrap_or(1.0);
            Ok(make_box(sx, sy, sz, op_id))
        });

        let mesh = reg
            .materialize(
                "prism_alias",
                &serde_json::json!({ "raw": { "w": 0.4, "h": 1.25 }, "sy": 0.5 }),
                7,
            )
            .expect("materialize custom builder");
        let bb = mesh.aabb();
        assert!(((bb.max.x - bb.min.x) - 0.8).abs() <= 1e-6);
        assert!(((bb.max.y - bb.min.y) - 0.5).abs() <= 1e-6);
        assert!(((bb.max.z - bb.min.z) - 1.75).abs() <= 1e-6);

        let doc = MeasureDoc {
            version: 1,
            source: "prism_ref.png".into(),
            reference_height_m: 1.2,
            aspect_ratio: 0.5,
            depth_ratio: Some(0.5),
            symmetry_x: Some(1.0),
            slice_widths: vec![SliceWidthSample {
                z_frac: 0.50,
                width_ratio: 0.6,
                center_x_offset: 0.0,
            }],
            landmarks: BTreeMap::new(),
            pair_ratios: vec![],
            palette: vec![],
            default_tolerance: 0.08,
        };
        let derived = derive_spec_from_measure(&doc, &map, None);
        let mesh2 = reg
            .materialize("test_prism", &derived, 8)
            .expect("materialize from MeasureDoc");
        let bb2 = mesh2.aabb();
        assert!(((bb2.max.x - bb2.min.x) - 0.6).abs() <= 1e-6);
        assert!(((bb2.max.z - bb2.min.z) - 1.2).abs() <= 1e-6);
    }
}
