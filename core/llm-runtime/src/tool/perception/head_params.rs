use crate::engine::universal_construction::{
    apply_measure_doc_to_ir, ComponentNode, ConstructionIr, GeometryIntent, MaterialSpec,
    MeasureDoc, SpatialRelation,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn slice_width_near(doc: &MeasureDoc, target_z: f64) -> Option<f64> {
    doc.slice_widths
        .iter()
        .min_by(|a, b| {
            (a.z_frac - target_z)
                .abs()
                .total_cmp(&(b.z_frac - target_z).abs())
        })
        .map(|s| s.width_ratio)
}

pub fn derive_head_spec_from_measure_doc(doc: &MeasureDoc, overrides: Option<&Value>) -> Value {
    let jaw_ref = slice_width_near(doc, 0.30).unwrap_or(doc.aspect_ratio * 0.85);
    let cheek_ref = slice_width_near(doc, 0.50).unwrap_or(doc.aspect_ratio);

    let jaw_width = ((jaw_ref / 0.55).clamp(0.70, 1.40) * 1000.0).round() / 1000.0;
    let cheek_width = ((cheek_ref / 0.65).clamp(0.70, 1.40) * 1000.0).round() / 1000.0;
    let scale = ((doc.reference_height_m / 0.25).clamp(0.5, 4.0) * 1000.0).round() / 1000.0;

    let mut spec = json!({
        "base": {
            "morphs": {
                "scale": scale,
                "male": 0.5,
                "jaw_width": jaw_width,
                "cheek_width": cheek_width,
                "eyes_closed": 0.0,
                "subsurf": 0
            }
        },
        "include_eyes": true,
        "include_brows": true
    });

    if let Some(ov) = overrides.and_then(Value::as_object) {
        if let Some(ov_morphs) = ov
            .get("base")
            .and_then(|b| b.get("morphs"))
            .and_then(Value::as_object)
        {
            if let Some(dst_morphs) = spec
                .pointer_mut("/base/morphs")
                .and_then(Value::as_object_mut)
            {
                for (k, v) in ov_morphs {
                    dst_morphs.insert(k.clone(), v.clone());
                }
            }
        }
        if let Some(dst) = spec.as_object_mut() {
            for (k, v) in ov {
                if k != "base" {
                    dst.insert(k.clone(), v.clone());
                }
            }
        }
    }

    spec
}

pub fn build_head_bust_ir_from_measure_doc(
    object_id: &str,
    doc: &MeasureDoc,
    overrides: Option<&Value>,
    include_attachments: bool,
) -> Result<ConstructionIr, String> {
    let spec = derive_head_spec_from_measure_doc(doc, overrides);
    let color = doc
        .palette
        .first()
        .map(|s| s.rgb)
        .unwrap_or([0.80, 0.68, 0.58]);
    let mut materials = BTreeMap::new();
    materials.insert(
        "bust_surface".to_string(),
        MaterialSpec {
            color,
            metallic: 0.0,
            roughness: 0.72,
            alpha: 1.0,
            double_sided: false,
        },
    );

    let mut ir = ConstructionIr {
        object_id: object_id.to_string(),
        description: format!("Parametric bust compiled from MeasureDoc ({})", doc.source),
        unit: "m".to_string(),
        materials,
        components: vec![ComponentNode {
            id: "bust".to_string(),
            role: "bust".to_string(),
            parent: None,
            geometry: GeometryIntent::ParametricSpec {
                builder: "head_bust".to_string(),
                spec,
                include_attachments: Some(include_attachments),
            },
            modifiers: vec![],
            placement: SpatialRelation::default(),
            material: Some("bust_surface".to_string()),
            rig_group: None,
        }],
        ..ConstructionIr::default()
    };

    apply_measure_doc_to_ir(&mut ir, doc, "bust", &BTreeMap::new())?;
    Ok(ir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::universal_construction::{plan_and_build, SliceWidthSample};

    #[test]
    fn derives_valid_head_spec_and_builds_through_construction_ir() {
        let doc = MeasureDoc {
            version: 1,
            source: "portrait_ref.png".into(),
            reference_height_m: 0.25,
            aspect_ratio: 0.68,
            depth_ratio: Some(0.75),
            symmetry_x: Some(0.95),
            slice_widths: vec![
                SliceWidthSample {
                    z_frac: 0.30,
                    width_ratio: 0.55,
                    center_x_offset: 0.0,
                },
                SliceWidthSample {
                    z_frac: 0.50,
                    width_ratio: 0.66,
                    center_x_offset: 0.0,
                },
            ],
            landmarks: BTreeMap::new(),
            pair_ratios: vec![],
            palette: vec![],
            default_tolerance: 0.15,
        };
        let overrides = json!({
            "base": { "morphs": { "male": 0.9, "subsurf": 0 } },
            "hair_groom": { "style": "pompadour", "clumps": 16, "strands": 3 }
        });
        let ir = build_head_bust_ir_from_measure_doc("portrait_bust", &doc, Some(&overrides), true)
            .expect("build ir from measure doc");
        let (res, _) = plan_and_build(&ir).expect("plan_and_build bust");
        assert!(res.total_vertices > 4300);
        assert!(res
            .constraint_results
            .iter()
            .any(|c| c.id == "ref:bust:aspect_ratio"));
    }
}
