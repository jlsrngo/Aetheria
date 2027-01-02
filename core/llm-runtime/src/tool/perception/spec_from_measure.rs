use crate::engine::universal_construction::{
    build_parametric_ir_from_measure, derive_spec_from_measure, ConstructionIr, MeasureDoc,
    ParametricMapCatalog,
};
use serde_json::Value;

pub fn derive_spec_from_measure_doc(
    doc: &MeasureDoc,
    builder_id: &str,
    overrides: Option<&Value>,
) -> Result<Value, String> {
    let catalog = ParametricMapCatalog::load_embedded();
    let map = catalog.find(builder_id).ok_or_else(|| {
        format!(
            "[CHECK] Unknown parametric builder '{}' (registered: {:?})",
            builder_id,
            catalog.list_ids()
        )
    })?;
    Ok(derive_spec_from_measure(doc, map, overrides))
}

pub fn build_parametric_ir_from_measure_doc(
    object_id: &str,
    builder_id: &str,
    doc: &MeasureDoc,
    overrides: Option<&Value>,
) -> Result<ConstructionIr, String> {
    let catalog = ParametricMapCatalog::load_embedded();
    build_parametric_ir_from_measure(object_id, builder_id, doc, overrides, &catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::universal_construction::{
        plan_and_build, ParametricBuilderMap, ParametricRule, SliceWidthSample,
    };
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn derives_spec_from_data_catalog_and_builds_registered_parametric_ir() {
        let catalog = ParametricMapCatalog::load_embedded();
        let builder_id = catalog
            .list_ids()
            .into_iter()
            .next()
            .expect("catalog must have at least one registered builder");

        let doc = MeasureDoc {
            version: 1,
            source: "reference_profile.png".into(),
            reference_height_m: 0.25,
            aspect_ratio: 0.72,
            depth_ratio: Some(0.80),
            symmetry_x: Some(0.95),
            slice_widths: vec![
                SliceWidthSample {
                    z_frac: 0.30,
                    width_ratio: 0.56,
                    center_x_offset: 0.0,
                },
                SliceWidthSample {
                    z_frac: 0.50,
                    width_ratio: 0.70,
                    center_x_offset: 0.0,
                },
            ],
            landmarks: BTreeMap::new(),
            pair_ratios: vec![],
            palette: vec![],
            default_tolerance: 0.15,
        };
        let overrides = json!({ "sub": 4 });
        let ir = build_parametric_ir_from_measure_doc(
            "measured_subject",
            &builder_id,
            &doc,
            Some(&overrides),
        )
        .expect("build ir from measure doc");
        let (res, _) = plan_and_build(&ir).expect("plan_and_build parametric ir");
        assert!(res.total_vertices > 1000);
        assert!(res
            .constraint_results
            .iter()
            .any(|c| c.id.ends_with(":aspect_ratio")));

        let custom_map = ParametricBuilderMap {
            id: "custom_box".into(),
            aliases: vec![],
            description: "Generic test map".into(),
            morph_rules: vec![],
            measure_rules: vec![ParametricRule {
                param: "w".into(),
                source: "aspect_ratio".into(),
                pre_offset: 0.0,
                scale: 2.0,
                offset: 0.1,
                min: 0.2,
                max: 3.0,
                fallback_source: None,
                fallback_scale: 1.0,
                fallback_min: None,
                fallback_max: None,
                divide_by: None,
                divide_min: None,
            }],
            measure_defaults: serde_json::Map::new(),
            round_decimals: 3,
            default_part_id: "box".into(),
            default_material: None,
            forma_pipe_recipe: None,
        };
        let derived = derive_spec_from_measure(&doc, &custom_map, None);
        assert!((derived["w"].as_f64().unwrap_or(0.0) - 1.54).abs() <= 1e-3);
    }
}
