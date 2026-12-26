use crate::core::primitives::{
    apply_head_sculpt_layer, make_head_base_mesh, make_head_brows, make_head_eyes,
    make_head_hair_groom, HairGroomStyle, HeadBaseMeshParams, HeadHairGroomParams,
    HeadSculptLayer, HeadSculptOp, HeadZone, HeroLockStyle,
};
use crate::mesh::PolyMesh;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct BuiltHeadBust {
    pub head: PolyMesh,
    pub eyes: Option<PolyMesh>,
    pub brows: Option<PolyMesh>,
    pub hair: Option<PolyMesh>,
}

fn f64_field(obj: &serde_json::Map<String, Value>, key: &str) -> Option<f64> {
    obj.get(key).and_then(|v| v.as_f64())
}

pub fn build_head_bust_from_json(json_str: &str, op_id: u32) -> Result<BuiltHeadBust, String> {
    let root: Value = serde_json::from_str(json_str).map_err(|e| format!("invalid head spec json: {e}"))?;
    let mut bp = HeadBaseMeshParams::default();
    if let Some(m) = root
        .get("base")
        .and_then(|b| b.get("morphs"))
        .and_then(|m| m.as_object())
    {
        if let Some(v) = f64_field(m, "scale") { bp.scale = v; }
        if let Some(v) = f64_field(m, "male") { bp.male = v; }
        if let Some(v) = f64_field(m, "jaw_width") { bp.jaw_width = v; }
        if let Some(v) = f64_field(m, "chin_proj") { bp.chin_proj = v; }
        if let Some(v) = f64_field(m, "chin_square") { bp.chin_square = v; }
        if let Some(v) = f64_field(m, "cheek_width") { bp.cheek_width = v; }
        if let Some(v) = f64_field(m, "cheek_hollow") { bp.cheek_hollow = v; }
        if let Some(v) = f64_field(m, "brow_prominence") { bp.brow_prominence = v; }
        if let Some(v) = f64_field(m, "nose_length") { bp.nose_length = v; }
        if let Some(v) = f64_field(m, "nose_width") { bp.nose_width = v; }
        if let Some(v) = f64_field(m, "nose_proj") { bp.nose_proj = v; }
        if let Some(v) = f64_field(m, "mouth_width") { bp.mouth_width = v; }
        if let Some(v) = f64_field(m, "lip_fullness") { bp.lip_fullness = v; }
        if let Some(v) = f64_field(m, "smile") { bp.smile = v; }
        if let Some(v) = f64_field(m, "eyes_closed") { bp.eyes_closed = v; }
        if let Some(v) = f64_field(m, "ear_size") { bp.ear_size = v; }
        if let Some(v) = m.get("subsurf").and_then(|v| v.as_u64()) {
            bp.subsurf_levels = (v as usize).min(2);
        }
    }

    let mut head = make_head_base_mesh(&bp, op_id)?;

    if let Some(layers) = root.get("sculpt_layers").and_then(|v| v.as_array()) {
        for (i, item) in layers.iter().enumerate() {
            let Some(obj) = item.as_object() else { continue };
            let op_s = obj.get("op").and_then(|v| v.as_str()).unwrap_or("inflate");
            let zone_s = obj.get("zone").and_then(|v| v.as_str()).unwrap_or("brow_ridge");
            let amount = f64_field(obj, "amount").or_else(|| f64_field(obj, "depth")).or_else(|| f64_field(obj, "strength")).unwrap_or(0.004);
            let sharpness = f64_field(obj, "sharpness").unwrap_or(1.0);
            let layer = HeadSculptLayer {
                op: HeadSculptOp::parse(op_s)?,
                zone: HeadZone::parse(zone_s)?,
                amount,
                sharpness,
            };
            head = apply_head_sculpt_layer(&head, &layer, op_id + 10 + i as u32)?;
        }
    }

    let include_eyes = root.get("include_eyes").and_then(|v| v.as_bool()).unwrap_or(bp.eyes_closed < 0.5);
    let include_brows = root.get("include_brows").and_then(|v| v.as_bool()).unwrap_or(true);
    let eyes = if include_eyes { Some(make_head_eyes(&head, op_id + 50)?) } else { None };
    let brows = if include_brows { Some(make_head_brows(&head, op_id + 60)?) } else { None };

    let hair = if let Some(hg) = root.get("hair_groom").and_then(|v| v.as_object()) {
        let mut gp = HeadHairGroomParams::default();
        if let Some(s) = hg.get("style").and_then(|v| v.as_str()) {
            gp.style = HairGroomStyle::parse(s)?;
        }
        if let Some(p) = hg.get("part_x").and_then(|v| v.as_f64()) { gp.part_x = p; }
        if let Some(p) = hg.get("volume").and_then(|v| v.as_f64()) { gp.volume = p; }
        if let Some(p) = hg.get("wave_amp").and_then(|v| v.as_f64()) { gp.wave_amp = p; }
        if let Some(p) = hg.get("wave_freq").and_then(|v| v.as_f64()) { gp.wave_freq = p; }
        if let Some(p) = hg.get("clumps").and_then(|v| v.as_u64()) { gp.clump_count = p as usize; }
        if let Some(p) = hg.get("strands").and_then(|v| v.as_u64()) { gp.strands_per_clump = p as usize; }
        if let Some(p) = hg.get("groove").and_then(|v| v.as_f64()) { gp.groove_depth = p; }
        if let Some(l) = hg.get("hero_lock").and_then(|v| v.as_str()) {
            gp.hero_lock = HeroLockStyle::parse(l)?;
        }
        Some(make_head_hair_groom(&head, &gp, op_id + 70)?)
    } else {
        None
    };

    Ok(BuiltHeadBust { head, eyes, brows, hair })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_full_head_bust_from_compact_json_spec() {
        let spec = r#"{
            "base": {
                "morphs": { "male": 1.0, "jaw_width": 1.25, "chin_square": 1.0, "eyes_closed": 0.0, "subsurf": 0 }
            },
            "sculpt_layers": [
                { "op": "crease", "zone": "glabella", "depth": 0.0045, "sharpness": 1.1 },
                { "op": "inflate", "zone": "brow_ridge", "amount": 0.0040 },
                { "op": "carve", "zone": "cheek_hollow", "amount": 0.0038 },
                { "op": "sharpen", "zone": "jawline", "strength": 0.55 }
            ],
            "hair_groom": {
                "style": "pompadour",
                "part_x": 0.28,
                "volume": 0.024,
                "clumps": 32,
                "strands": 5,
                "groove": 0.28,
                "hero_lock": "s_curl"
            }
        }"#;
        let bust = build_head_bust_from_json(spec, 1).expect("build bust from json");
        assert!(bust.head.verts.len() == 4387);
        assert!(bust.eyes.as_ref().map(|e| e.verts.len()).unwrap_or(0) > 200);
        assert!(bust.brows.as_ref().map(|b| b.faces.len()).unwrap_or(0) >= 20);
        assert!(bust.hair.as_ref().map(|h| h.faces.len()).unwrap_or(0) > 2500);
    }
}
