use crate::tool::rig_studio::reference_analyzer::{
    analyze_dynamic_image, build_foreground_mask, compare_reference_masks, compute_metrics,
};
use serde_json::{json, Value};
use std::collections::VecDeque;

#[derive(Debug, Clone)]
pub struct GlbPartBounds {
    pub index: usize,
    pub name: String,
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl GlbPartBounds {
    fn volume(&self) -> f32 {
        let sx = (self.max[0] - self.min[0]).max(0.0);
        let sy = (self.max[1] - self.min[1]).max(0.0);
        let sz = (self.max[2] - self.min[2]).max(0.0);
        sx * sy * sz
    }

    fn touches(&self, other: &GlbPartBounds, tol: f32) -> bool {
        self.min[0] <= other.max[0] + tol
            && self.max[0] >= other.min[0] - tol
            && self.min[1] <= other.max[1] + tol
            && self.max[1] >= other.min[1] - tol
            && self.min[2] <= other.max[2] + tol
            && self.max[2] >= other.min[2] - tol
    }

    fn overlap_fraction_inside(&self, outer: &GlbPartBounds) -> f32 {
        let v = self.volume();
        if v <= 1e-9 {
            return 0.0;
        }
        let ox = (self.max[0].min(outer.max[0]) - self.min[0].max(outer.min[0])).max(0.0);
        let oy = (self.max[1].min(outer.max[1]) - self.min[1].max(outer.min[1])).max(0.0);
        let oz = (self.max[2].min(outer.max[2]) - self.min[2].max(outer.min[2])).max(0.0);
        (ox * oy * oz) / v
    }
}

fn mat4_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    out
}

fn mat4_identity() -> [[f32; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn node_local_mat4(node: &Value) -> [[f32; 4]; 4] {
    if let Some(m) = node.get("matrix").and_then(|v| v.as_array()) {
        if m.len() == 16 {
            let mut out = [[0.0f32; 4]; 4];
            for c in 0..4 {
                for r in 0..4 {
                    out[c][r] = m[c * 4 + r].as_f64().unwrap_or(0.0) as f32;
                }
            }
            return out;
        }
    }
    let t = node
        .get("translation")
        .and_then(|v| v.as_array())
        .map(|a| {
            [
                a.first().and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
                a.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
                a.get(2).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
            ]
        })
        .unwrap_or([0.0, 0.0, 0.0]);
    let s = node
        .get("scale")
        .and_then(|v| v.as_array())
        .map(|a| {
            [
                a.first().and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
                a.get(1).and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
                a.get(2).and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
            ]
        })
        .unwrap_or([1.0, 1.0, 1.0]);
    let q = node
        .get("rotation")
        .and_then(|v| v.as_array())
        .map(|a| {
            [
                a.first().and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
                a.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
                a.get(2).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
                a.get(3).and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
            ]
        })
        .unwrap_or([0.0, 0.0, 0.0, 1.0]);

    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let xx = x * x;
    let yy = y * y;
    let zz = z * z;
    let xy = x * y;
    let xz = x * z;
    let yz = y * z;
    let wx = w * x;
    let wy = w * y;
    let wz = w * z;

    [
        [(1.0 - 2.0 * (yy + zz)) * s[0], (2.0 * (xy + wz)) * s[0], (2.0 * (xz - wy)) * s[0], 0.0],
        [(2.0 * (xy - wz)) * s[1], (1.0 - 2.0 * (xx + zz)) * s[1], (2.0 * (yz + wx)) * s[1], 0.0],
        [(2.0 * (xz + wy)) * s[2], (2.0 * (yz - wx)) * s[2], (1.0 - 2.0 * (xx + yy)) * s[2], 0.0],
        [t[0], t[1], t[2], 1.0],
    ]
}

fn transform_aabb(m: [[f32; 4]; 4], mn: [f32; 3], mx: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let mut out_min = [f32::INFINITY; 3];
    let mut out_max = [f32::NEG_INFINITY; 3];
    for ix in [mn[0], mx[0]] {
        for iy in [mn[1], mx[1]] {
            for iz in [mn[2], mx[2]] {
                let px = m[0][0] * ix + m[1][0] * iy + m[2][0] * iz + m[3][0];
                let py = m[0][1] * ix + m[1][1] * iy + m[2][1] * iz + m[3][1];
                let pz = m[0][2] * ix + m[1][2] * iy + m[2][2] * iz + m[3][2];
                out_min[0] = out_min[0].min(px);
                out_min[1] = out_min[1].min(py);
                out_min[2] = out_min[2].min(pz);
                out_max[0] = out_max[0].max(px);
                out_max[1] = out_max[1].max(py);
                out_max[2] = out_max[2].max(pz);
            }
        }
    }
    (out_min, out_max)
}

fn parse_glb_json(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() < 20 {
        return Err("[CHECK] GLB file too small".to_string());
    }
    let magic = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if magic != 0x4654_6C67 {
        return Err("[CHECK] Invalid GLB magic header".to_string());
    }
    let chunk_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    let chunk_type = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    if chunk_type != 0x4E4F_534A || 20 + chunk_len > bytes.len() {
        return Err("[CHECK] Invalid GLB JSON chunk".to_string());
    }
    serde_json::from_slice(&bytes[20..20 + chunk_len])
        .map_err(|e| format!("[CHECK] Failed parsing GLB JSON: {e}"))
}

fn collect_glb_parts(
    doc: &Value,
    node_idx: usize,
    parent: [[f32; 4]; 4],
    out: &mut Vec<GlbPartBounds>,
) {
    let Some(nodes) = doc.get("nodes").and_then(|v| v.as_array()) else {
        return;
    };
    let Some(node) = nodes.get(node_idx) else {
        return;
    };
    let world = mat4_mul(parent, node_local_mat4(node));

    if let Some(mesh_idx) = node.get("mesh").and_then(|v| v.as_u64()).map(|v| v as usize) {
        if let Some(mesh) = doc
            .get("meshes")
            .and_then(|v| v.as_array())
            .and_then(|a| a.get(mesh_idx))
        {
            if let Some(prims) = mesh.get("primitives").and_then(|v| v.as_array()) {
                let mut m_min = [f32::INFINITY; 3];
                let mut m_max = [f32::NEG_INFINITY; 3];
                let mut any = false;
                for prim in prims {
                    let Some(acc_idx) = prim
                        .pointer("/attributes/POSITION")
                        .and_then(|v| v.as_u64())
                        .map(|v| v as usize)
                    else {
                        continue;
                    };
                    let Some(acc) = doc
                        .get("accessors")
                        .and_then(|v| v.as_array())
                        .and_then(|a| a.get(acc_idx))
                    else {
                        continue;
                    };
                    let (Some(mn), Some(mx)) = (
                        acc.get("min").and_then(|v| v.as_array()),
                        acc.get("max").and_then(|v| v.as_array()),
                    ) else {
                        continue;
                    };
                    if mn.len() == 3 && mx.len() == 3 {
                        let lmin = [
                            mn[0].as_f64().unwrap_or(0.0) as f32,
                            mn[1].as_f64().unwrap_or(0.0) as f32,
                            mn[2].as_f64().unwrap_or(0.0) as f32,
                        ];
                        let lmax = [
                            mx[0].as_f64().unwrap_or(0.0) as f32,
                            mx[1].as_f64().unwrap_or(0.0) as f32,
                            mx[2].as_f64().unwrap_or(0.0) as f32,
                        ];
                        let (wmin, wmax) = transform_aabb(world, lmin, lmax);
                        for k in 0..3 {
                            m_min[k] = m_min[k].min(wmin[k]);
                            m_max[k] = m_max[k].max(wmax[k]);
                        }
                        any = true;
                    }
                }
                if any {
                    let name = node
                        .get("name")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .or_else(|| mesh.get("name").and_then(|v| v.as_str()).filter(|s| !s.is_empty()))
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("part_{}", out.len()));
                    out.push(GlbPartBounds {
                        index: out.len(),
                        name,
                        min: m_min,
                        max: m_max,
                    });
                }
            }
        }
    }

    if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
        for c in children {
            if let Some(ci) = c.as_u64() {
                collect_glb_parts(doc, ci as usize, world, out);
            }
        }
    }
}

pub fn review_glb_bytes(bytes: &[u8], label: &str) -> Result<Value, String> {
    let doc = parse_glb_json(bytes)?;
    let mut parts = Vec::new();
    let scene_idx = doc.get("scene").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    if let Some(scene_nodes) = doc
        .get("scenes")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(scene_idx))
        .and_then(|s| s.get("nodes"))
        .and_then(|v| v.as_array())
    {
        for n in scene_nodes {
            if let Some(ni) = n.as_u64() {
                collect_glb_parts(&doc, ni as usize, mat4_identity(), &mut parts);
            }
        }
    }
    if parts.is_empty() {
        return Err("[CHECK] GLB contains no bounded mesh nodes".to_string());
    }

    let mut g_min = [f32::INFINITY; 3];
    let mut g_max = [f32::NEG_INFINITY; 3];
    for p in &parts {
        for k in 0..3 {
            g_min[k] = g_min[k].min(p.min[k]);
            g_max[k] = g_max[k].max(p.max[k]);
        }
    }
    let width = g_max[0] - g_min[0];
    let height = g_max[1] - g_min[1];
    let depth = g_max[2] - g_min[2];
    let span = width.max(height).max(depth).max(0.1);
    let ground_tol = (span * 0.025).clamp(0.015, 0.06);
    let touch_tol = (span * 0.02).clamp(0.012, 0.04);

    let mut issues = Vec::new();
    let mut score = 100.0f32;

    if g_min[1].abs() > ground_tol {
        issues.push(json!({
            "code": "NOT_GROUNDED",
            "severity": "warn",
            "message": format!("Model bottom Y is {:.3}m (expected near 0.0m floor).", g_min[1]),
        }));
        score -= 10.0;
    }

    let mut grounded = vec![false; parts.len()];
    let mut queue = VecDeque::new();
    let floor_ref = g_min[1];
    for p in &parts {
        if (p.min[1] - floor_ref).abs() <= ground_tol {
            grounded[p.index] = true;
            queue.push_back(p.index);
        }
    }
    while let Some(cur) = queue.pop_front() {
        for other in &parts {
            if !grounded[other.index] && parts[cur].touches(other, touch_tol) {
                grounded[other.index] = true;
                queue.push_back(other.index);
            }
        }
    }
    let floating_parts: Vec<String> = parts
        .iter()
        .filter(|p| !grounded[p.index])
        .map(|p| p.name.clone())
        .collect();
    if !floating_parts.is_empty() {
        score -= (floating_parts.len() as f32 * 8.0).min(32.0);
        issues.push(json!({
            "code": "FLOATING_PARTS",
            "severity": "error",
            "parts": floating_parts,
            "message": format!("{} part(s) are disconnected from the grounded assembly.", floating_parts.len()),
        }));
    }

    let is_intentional_cavity = |name: &str| {
        let lower = name.to_ascii_lowercase();
        lower.contains("eye_dark")
            || lower.contains("mouth_gap")
            || lower.contains("cavity")
            || lower.contains("socket")
            || lower.contains("pupil")
            || lower.contains("iris")
            || lower.contains("inner_")
            || lower.contains("core_")
    };

    let mut buried_parts = Vec::new();
    for p in &parts {
        if is_intentional_cavity(&p.name) {
            continue;
        }
        let pv = p.volume();
        if pv <= 1e-9 {
            continue;
        }
        for outer in &parts {
            if outer.index == p.index || outer.volume() <= pv * 1.4 {
                continue;
            }
            let frac = p.overlap_fraction_inside(outer);
            if frac >= 0.92 {
                buried_parts.push(json!({
                    "part": p.name,
                    "inside": outer.name,
                    "overlap": (frac * 1000.0).round() / 1000.0,
                }));
                break;
            }
        }
    }
    if !buried_parts.is_empty() {
        score -= (buried_parts.len() as f32 * 6.0).min(24.0);
        issues.push(json!({
            "code": "BURIED_PARTS",
            "severity": "warn",
            "parts": buried_parts,
            "message": format!("{} part(s) are >=92% enclosed inside a larger part (may appear missing in renders).", buried_parts.len()),
        }));
    }

    let r3 = |v: f32| (v * 1000.0).round() / 1000.0;
    let clamped_score = score.clamp(0.0, 100.0);
    Ok(json!({
        "ok": true,
        "source": label,
        "partCount": parts.len(),
        "boundsMin": g_min.map(r3),
        "boundsMax": g_max.map(r3),
        "dimensionsMeters": {
            "width": r3(width),
            "height": r3(height),
            "depth": r3(depth),
        },
        "groundGap": r3(g_min[1]),
        "floatingParts": floating_parts,
        "buriedParts": buried_parts,
        "issues": issues,
        "issueCount": issues.len(),
        "qualityScore": r3(clamped_score),
    }))
}

pub fn execute_review_model_action(workspace_dir: &str, args: &Value) -> Value {
    let raw_in = args
        .get("inputPath")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(rel_in) = raw_in else {
        return json!({
            "ok": false,
            "error": "[CHECK] review_model requires 'inputPath' (workspace-relative .glb)."
        });
    };
    let in_path = match crate::tool::path_guard::resolve_isolated_path(workspace_dir, rel_in) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let bytes = match std::fs::read(&in_path) {
        Ok(b) => b,
        Err(e) => {
            return json!({
                "ok": false,
                "error": format!("[CHECK] Failed reading '{}': {e}", rel_in)
            })
        }
    };

    let mut report = match review_glb_bytes(&bytes, rel_in) {
        Ok(v) => v,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let ref_rel = args
        .get("referencePath")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let cmp_rel = args
        .get("comparePath")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let (Some(r_rel), Some(c_rel)) = (ref_rel, cmp_rel) {
        if let (Ok(rp), Ok(cp)) = (
            crate::tool::path_guard::resolve_isolated_path(workspace_dir, r_rel),
            crate::tool::path_guard::resolve_isolated_path(workspace_dir, c_rel),
        ) {
            if let (Ok(ri), Ok(ci)) = (image::open(&rp), image::open(&cp)) {
                let (r_rgba, r_fm) = build_foreground_mask(&ri, 320);
                let r_m = compute_metrics(&r_rgba, &r_fm);
                let (c_rgba, c_fm) = build_foreground_mask(&ci, 320);
                let c_m = compute_metrics(&c_rgba, &c_fm);
                let cmp = compare_reference_masks(&r_fm, &r_m, &c_fm, &c_m);
                let ref_summary = analyze_dynamic_image(&ri, r_rel);
                if let Some(obj) = report.as_object_mut() {
                    obj.insert("visualComparison".to_string(), cmp);
                    obj.insert("referenceAspectRatio".to_string(), ref_summary["aspectRatio"].clone());
                }
            }
        }
    }

    if let Some(prev_score) = args.get("previousScore").and_then(|v| v.as_f64()).map(|v| v as f32) {
        let cur_score = report
            .get("qualityScore")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let delta = ((cur_score - prev_score) * 1000.0).round() / 1000.0;
        let regressed = delta < -0.5;
        let recommendation = if regressed {
            "ROLLBACK_RECOMMENDED"
        } else if delta > 0.5 {
            "KEEP_IMPROVEMENT"
        } else {
            "NEUTRAL"
        };
        if let Some(obj) = report.as_object_mut() {
            obj.insert("previousScore".to_string(), json!(((prev_score * 1000.0).round()) / 1000.0));
            obj.insert("scoreDelta".to_string(), json!(delta));
            obj.insert("regressed".to_string(), json!(regressed));
            obj.insert("recommendation".to_string(), json!(recommendation));
        }
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn reviews_real_generated_glbs_for_floating_and_buried_parts() {
        let chair_path = Path::new(r"F:\JS\Aetheria\target\debug\models\chair_001.glb");
        if chair_path.is_file() {
            let bytes = std::fs::read(chair_path).unwrap();
            let rep = review_glb_bytes(&bytes, "chair_001.glb").unwrap();
            println!("REVIEW_CHAIR_001: {}", serde_json::to_string_pretty(&rep).unwrap());
            assert_eq!(rep["partCount"], 9);
            assert!(rep["issueCount"].as_u64().unwrap() >= 1, "chair_001.glb should flag grounding/floating issues");
        }

        #[cfg(test)]
        let skel_path = Path::new(r"C:\Users\AMD\.gemini\antigravity\brain\f2e86698-5818-42b3-9095-2479720752cb\scratch\skeleton_v2_ws\models\skeleton_v2.glb");
        if skel_path.is_file() {
            let bytes = std::fs::read(skel_path).unwrap();
            let rep = review_glb_bytes(&bytes, "skeleton_v2.glb").unwrap();
            println!("REVIEW_SKELETON_V2: {}", serde_json::to_string_pretty(&rep).unwrap());
            assert!(rep["partCount"].as_u64().unwrap() >= 100);
            assert!(rep["floatingParts"].as_array().unwrap().is_empty(), "all skeleton parts should be connected to floor");
        }
    }

    #[test]
    fn regression_guard_flags_lower_score_and_recommends_rollback() {
        let chair_path = Path::new(r"F:\JS\Aetheria\target\debug\models\chair_001.glb");
        if !chair_path.is_file() {
            return;
        }
        let ws = r"F:\JS\Aetheria\target\debug";
        let regressed = execute_review_model_action(
            ws,
            &json!({ "inputPath": "models/chair_001.glb", "previousScore": 85.0 }),
        );
        assert_eq!(regressed["ok"], true);
        assert_eq!(regressed["regressed"], true);
        assert_eq!(regressed["recommendation"], "ROLLBACK_RECOMMENDED");
        assert!(regressed["scoreDelta"].as_f64().unwrap() < 0.0);

        let improved = execute_review_model_action(
            ws,
            &json!({ "inputPath": "models/chair_001.glb", "previousScore": 40.0 }),
        );
        assert_eq!(improved["regressed"], false);
        assert_eq!(improved["recommendation"], "KEEP_IMPROVEMENT");
        assert!(improved["scoreDelta"].as_f64().unwrap() > 0.0);
    }
}
