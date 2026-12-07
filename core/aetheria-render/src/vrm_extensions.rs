//! VRM 0.x / 1.0 MToon material parameters, eye bone detection, and
//! `VRMC_vrm.expressions` / `blendShapeMaster` (morph, UV transform & material color binds).

use crate::face_atlas::{FaceState, Viseme};
use crate::gltf_model::GltfNode;
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct MToonMaterialParams {
    pub outline_width: Option<f32>,
    pub shade_color: Option<[f32; 4]>,
    pub rim_color: [f32; 3],
    pub rim_strength: f32,
    pub rim_lift: f32,
    pub rim_power: f32,
    pub shade_shift: f32,
    pub shade_toony: f32,
    /// `[scale_x, scale_y, offset_x, offset_y]`
    pub uv_transform: [f32; 4],
    pub matcap_tex_idx: Option<usize>,
    /// When `true` (`extras.aetheria.shadeExact`), `gltf_actor` applies `shade_color` verbatim
    /// without clamping to the external-VRM bright floor.
    pub shade_exact: bool,
}

impl Default for MToonMaterialParams {
    fn default() -> Self {
        Self {
            outline_width: None,
            shade_color: None,
            rim_color: [1.0, 0.96, 0.90],
            rim_strength: 0.65,
            rim_lift: 0.0,
            rim_power: 3.0,
            shade_shift: 0.0,
            shade_toony: 0.90,
            uv_transform: [1.0, 1.0, 0.0, 0.0],
            matcap_tex_idx: None,
            shade_exact: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct VrmMorphBind {
    pub node_idx: Option<usize>,
    pub mesh_idx: Option<usize>,
    pub index: usize,
    pub weight: f32,
}

#[derive(Debug, Clone)]
pub struct VrmTextureTransformBind {
    pub material_idx: usize,
    pub scale: [f32; 2],
    pub offset: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VrmMaterialColorType {
    Color,
    ShadeColor,
    EmissionColor,
    RimColor,
    OutlineColor,
}

#[derive(Debug, Clone)]
pub struct VrmMaterialColorBind {
    pub material_idx: Option<usize>,
    pub material_name: Option<String>,
    pub bind_type: VrmMaterialColorType,
    pub target_value: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct VrmExpression {
    pub name: String,
    pub morph_binds: Vec<VrmMorphBind>,
    pub texture_transform_binds: Vec<VrmTextureTransformBind>,
    pub material_color_binds: Vec<VrmMaterialColorBind>,
}

#[derive(Debug, Clone, Default)]
pub struct EvaluatedMaterialOverrides {
    pub base_color: Option<[f32; 4]>,
    pub shade_color: Option<[f32; 4]>,
    pub rim_color: Option<[f32; 3]>,
    pub emissive_color: Option<[f32; 3]>,
    pub outline_color: Option<[f32; 4]>,
    pub uv_transform: Option<[f32; 4]>,
}

#[derive(Debug, Clone, Default)]
pub struct EvaluatedVrmExpressions {
    /// `(mesh_idx, morph_idx) -> weight in [0, 1]`
    pub morph_weights: HashMap<(usize, usize), f32>,
    /// Keyed by material index in glTF `materials[]`
    pub by_material_idx: HashMap<usize, EvaluatedMaterialOverrides>,
    /// Keyed by lowercase material name (used by VRM 0.x `materialValues`)
    pub by_material_name: HashMap<String, EvaluatedMaterialOverrides>,
}

fn read_vec2_arr(v: &Value, default: [f32; 2]) -> [f32; 2] {
    v.as_array()
        .map(|a| {
            [
                a.first()
                    .and_then(Value::as_f64)
                    .unwrap_or(default[0] as f64) as f32,
                a.get(1)
                    .and_then(Value::as_f64)
                    .unwrap_or(default[1] as f64) as f32,
            ]
        })
        .unwrap_or(default)
}

fn read_vec3_arr(v: &Value, default: [f32; 3]) -> [f32; 3] {
    v.as_array()
        .map(|a| {
            [
                (a.first()
                    .and_then(Value::as_f64)
                    .unwrap_or(default[0] as f64) as f32)
                    .clamp(0.0, 2.0),
                (a.get(1)
                    .and_then(Value::as_f64)
                    .unwrap_or(default[1] as f64) as f32)
                    .clamp(0.0, 2.0),
                (a.get(2)
                    .and_then(Value::as_f64)
                    .unwrap_or(default[2] as f64) as f32)
                    .clamp(0.0, 2.0),
            ]
        })
        .unwrap_or(default)
}

fn read_vec4_arr(v: &Value, default: [f32; 4]) -> [f32; 4] {
    v.as_array()
        .map(|a| {
            [
                (a.first()
                    .and_then(Value::as_f64)
                    .unwrap_or(default[0] as f64) as f32)
                    .clamp(0.0, 2.0),
                (a.get(1)
                    .and_then(Value::as_f64)
                    .unwrap_or(default[1] as f64) as f32)
                    .clamp(0.0, 2.0),
                (a.get(2)
                    .and_then(Value::as_f64)
                    .unwrap_or(default[2] as f64) as f32)
                    .clamp(0.0, 2.0),
                (a.get(3)
                    .and_then(Value::as_f64)
                    .unwrap_or(default[3] as f64) as f32)
                    .clamp(0.0, 1.0),
            ]
        })
        .unwrap_or(default)
}

fn resolve_gltf_image_source(raw_json: &Value, tex_idx: usize) -> Option<usize> {
    raw_json
        .pointer(&format!("/textures/{}/source", tex_idx))
        .and_then(Value::as_u64)
        .map(|s| s as usize)
}

pub fn parse_mtoon_material_params(
    raw_json: &Value,
    mat_idx: Option<usize>,
    mat_name: &str,
) -> MToonMaterialParams {
    let mut out = MToonMaterialParams::default();

    // Base color KHR_texture_transform (glTF standard)
    if let Some(idx) = mat_idx {
        if let Some(tt) = raw_json.pointer(&format!(
            "/materials/{}/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform",
            idx
        )) {
            let s = tt
                .get("scale")
                .map(|v| read_vec2_arr(v, [1.0, 1.0]))
                .unwrap_or([1.0, 1.0]);
            let o = tt
                .get("offset")
                .map(|v| read_vec2_arr(v, [0.0, 0.0]))
                .unwrap_or([0.0, 0.0]);
            out.uv_transform = [s[0], s[1], o[0], o[1]];
        }

        // VRM 1.0: VRMC_materials_mtoon
        if let Some(mt) = raw_json.pointer(&format!(
            "/materials/{}/extensions/VRMC_materials_mtoon",
            idx
        )) {
            out.shade_exact = raw_json
                .pointer(&format!("/materials/{}/extras/aetheria/shadeExact", idx))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mode = mt
                .get("outlineWidthMode")
                .and_then(Value::as_str)
                .unwrap_or("none");
            out.outline_width = if mode == "none" {
                Some(0.0)
            } else {
                let factor = mt
                    .get("outlineWidthFactor")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0012) as f32;
                Some(factor.clamp(0.0, 0.015))
            };
            if let Some(sc) = mt.get("shadeColorFactor") {
                let c = read_vec3_arr(sc, [0.82, 0.78, 0.86]);
                out.shade_color = Some([
                    c[0].clamp(0.0, 1.0),
                    c[1].clamp(0.0, 1.0),
                    c[2].clamp(0.0, 1.0),
                    1.0,
                ]);
            }
            if let Some(rc) = mt.get("parametricRimColorFactor") {
                let c = read_vec3_arr(rc, [1.0, 0.96, 0.90]);
                out.rim_color = [
                    c[0].clamp(0.0, 1.0),
                    c[1].clamp(0.0, 1.0),
                    c[2].clamp(0.0, 1.0),
                ];
                let peak = out.rim_color[0].max(out.rim_color[1]).max(out.rim_color[2]);
                out.rim_strength = (peak * 0.72).clamp(0.0, 1.0);
            }
            if let Some(rl) = mt.get("parametricRimLiftFactor").and_then(Value::as_f64) {
                out.rim_lift = (rl as f32).clamp(-0.5, 1.0);
            }
            if let Some(rp) = mt
                .get("parametricRimFresnelPowerFactor")
                .and_then(Value::as_f64)
            {
                out.rim_power = (rp as f32).clamp(0.5, 20.0);
            }
            if let Some(ss) = mt.get("shadingShiftFactor").and_then(Value::as_f64) {
                out.shade_shift = (ss as f32).clamp(-1.0, 1.0);
            }
            if let Some(st) = mt.get("shadingToonyFactor").and_then(Value::as_f64) {
                out.shade_toony = (st as f32).clamp(0.0, 1.0);
            }
            if let Some(mci) = mt.pointer("/matcapTexture/index").and_then(Value::as_u64) {
                out.matcap_tex_idx = resolve_gltf_image_source(raw_json, mci as usize);
            }
            return out;
        }
    }

    // VRM 0.x: extensions.VRM.materialProperties
    if let Some(props) = raw_json
        .pointer("/extensions/VRM/materialProperties")
        .and_then(Value::as_array)
    {
        let matched = props
            .iter()
            .find(|mp| mp.get("name").and_then(Value::as_str) == Some(mat_name))
            .or_else(|| mat_idx.and_then(|idx| props.get(idx)));
        if let Some(mp) = matched {
            if let Some(fp) = mp.get("floatProperties") {
                let mode = fp
                    .get("_OutlineWidthMode")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                out.outline_width = if mode < 0.5 {
                    Some(0.0)
                } else {
                    let w_cm = fp
                        .get("_OutlineWidth")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.15) as f32;
                    Some((w_cm * 0.005).clamp(0.0, 0.015))
                };
                if let Some(v) = fp.get("_RimLift").and_then(Value::as_f64) {
                    out.rim_lift = (v as f32).clamp(-0.5, 1.0);
                }
                if let Some(v) = fp.get("_RimFresnelPower").and_then(Value::as_f64) {
                    out.rim_power = (v as f32).clamp(0.5, 20.0);
                }
                if let Some(v) = fp.get("_ShadeShift").and_then(Value::as_f64) {
                    out.shade_shift = (v as f32).clamp(-1.0, 1.0);
                }
                if let Some(v) = fp.get("_ShadeToony").and_then(Value::as_f64) {
                    out.shade_toony = (v as f32).clamp(0.0, 1.0);
                }
            }
            if let Some(vp) = mp.get("vectorProperties") {
                if let Some(sc) = vp.get("_ShadeColor") {
                    let c = read_vec4_arr(sc, [0.82, 0.78, 0.86, 1.0]);
                    out.shade_color = Some([
                        c[0].clamp(0.0, 1.0),
                        c[1].clamp(0.0, 1.0),
                        c[2].clamp(0.0, 1.0),
                        1.0,
                    ]);
                }
                if let Some(rc) = vp.get("_RimColor") {
                    let c = read_vec4_arr(rc, [1.0, 0.96, 0.90, 1.0]);
                    out.rim_color = [
                        c[0].clamp(0.0, 1.0),
                        c[1].clamp(0.0, 1.0),
                        c[2].clamp(0.0, 1.0),
                    ];
                    let peak = out.rim_color[0].max(out.rim_color[1]).max(out.rim_color[2]);
                    out.rim_strength = (peak * 0.72).clamp(0.0, 1.0);
                }
            }
            if let Some(tp) = mp.get("textureProperties") {
                if let Some(ti) = tp.get("_SphereAdd").and_then(Value::as_u64) {
                    out.matcap_tex_idx = resolve_gltf_image_source(raw_json, ti as usize);
                }
            }
        }
    }

    out
}

/// Locates VRM / Mixamo / Rigify left & right eye bone node indices without polluting 22-bone `BoneId`.
pub fn find_vrm_eye_nodes(
    nodes: &[GltfNode],
    raw_json: Option<&Value>,
) -> (Option<usize>, Option<usize>) {
    let mut left_eye = None;
    let mut right_eye = None;

    if let Some(arr) = raw_json.and_then(|v| {
        v.get("extensions")?
            .get("VRM")?
            .get("humanoid")?
            .get("humanBones")?
            .as_array()
    }) {
        for entry in arr {
            let b = entry
                .get("bone")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let ni = entry
                .get("node")
                .and_then(Value::as_u64)
                .map(|x| x as usize);
            if let Some(idx) = ni.filter(|&i| i < nodes.len()) {
                match b.as_str() {
                    "lefteye" if left_eye.is_none() => left_eye = Some(idx),
                    "righteye" if right_eye.is_none() => right_eye = Some(idx),
                    _ => {}
                }
            }
        }
    }

    if let Some(obj) = raw_json.and_then(|v| {
        v.get("extensions")?
            .get("VRMC_vrm")?
            .get("humanoid")?
            .get("humanBones")?
            .as_object()
    }) {
        for (b, val) in obj {
            let bl = b.trim().to_ascii_lowercase();
            let ni = val.get("node").and_then(Value::as_u64).map(|x| x as usize);
            if let Some(idx) = ni.filter(|&i| i < nodes.len()) {
                match bl.as_str() {
                    "lefteye" if left_eye.is_none() => left_eye = Some(idx),
                    "righteye" if right_eye.is_none() => right_eye = Some(idx),
                    _ => {}
                }
            }
        }
    }

    for (ni, n) in nodes.iter().enumerate() {
        let low: String = n
            .name
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        if left_eye.is_none() && matches!(low.as_str(), "lefteye" | "eyel" | "jadjleyel") {
            left_eye = Some(ni);
        } else if right_eye.is_none() && matches!(low.as_str(), "righteye" | "eyer" | "jadjreyer") {
            right_eye = Some(ni);
        }
    }
    (left_eye, right_eye)
}

fn parse_color_bind_type(raw: &str) -> Option<VrmMaterialColorType> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "color" | "_color" => Some(VrmMaterialColorType::Color),
        "shadecolor" | "_shadecolor" => Some(VrmMaterialColorType::ShadeColor),
        "emissioncolor" | "_emissioncolor" => Some(VrmMaterialColorType::EmissionColor),
        "rimcolor" | "_rimcolor" => Some(VrmMaterialColorType::RimColor),
        "outlinecolor" | "_outlinecolor" => Some(VrmMaterialColorType::OutlineColor),
        _ => None,
    }
}

fn parse_vrm1_expr_entry(name: String, val: &Value) -> VrmExpression {
    let mut morph_binds = Vec::new();
    if let Some(arr) = val.get("morphTargetBinds").and_then(Value::as_array) {
        for b in arr {
            let Some(ni) = b.get("node").and_then(Value::as_u64) else {
                continue;
            };
            let Some(idx) = b.get("index").and_then(Value::as_u64) else {
                continue;
            };
            let w = b.get("weight").and_then(Value::as_f64).unwrap_or(1.0) as f32;
            morph_binds.push(VrmMorphBind {
                node_idx: Some(ni as usize),
                mesh_idx: None,
                index: idx as usize,
                weight: w.clamp(0.0, 1.0),
            });
        }
    }
    let mut texture_transform_binds = Vec::new();
    if let Some(arr) = val.get("textureTransformBinds").and_then(Value::as_array) {
        for b in arr {
            let Some(mi) = b.get("material").and_then(Value::as_u64) else {
                continue;
            };
            let scale = b
                .get("scale")
                .map(|v| read_vec2_arr(v, [1.0, 1.0]))
                .unwrap_or([1.0, 1.0]);
            let offset = b
                .get("offset")
                .map(|v| read_vec2_arr(v, [0.0, 0.0]))
                .unwrap_or([0.0, 0.0]);
            texture_transform_binds.push(VrmTextureTransformBind {
                material_idx: mi as usize,
                scale,
                offset,
            });
        }
    }
    let mut material_color_binds = Vec::new();
    if let Some(arr) = val.get("materialColorBinds").and_then(Value::as_array) {
        for b in arr {
            let Some(mi) = b.get("material").and_then(Value::as_u64) else {
                continue;
            };
            let Some(bt) = b
                .get("type")
                .and_then(Value::as_str)
                .and_then(parse_color_bind_type)
            else {
                continue;
            };
            let tv = b
                .get("targetValue")
                .map(|v| read_vec4_arr(v, [1.0, 1.0, 1.0, 1.0]))
                .unwrap_or([1.0; 4]);
            material_color_binds.push(VrmMaterialColorBind {
                material_idx: Some(mi as usize),
                material_name: None,
                bind_type: bt,
                target_value: tv,
            });
        }
    }
    VrmExpression {
        name,
        morph_binds,
        texture_transform_binds,
        material_color_binds,
    }
}

pub fn parse_vrm_expressions(raw_json: Option<&Value>) -> Vec<VrmExpression> {
    let Some(root) = raw_json else {
        return Vec::new();
    };
    let mut out = Vec::new();

    // VRM 1.0: extensions.VRMC_vrm.expressions.{preset, custom}
    if let Some(exprs) = root.pointer("/extensions/VRMC_vrm/expressions") {
        for section in ["preset", "custom"] {
            if let Some(obj) = exprs.get(section).and_then(Value::as_object) {
                for (name, val) in obj {
                    out.push(parse_vrm1_expr_entry(name.to_ascii_lowercase(), val));
                }
            }
        }
    }

    // VRM 0.x: extensions.VRM.blendShapeMaster.blendShapeGroups
    if let Some(groups) = root
        .pointer("/extensions/VRM/blendShapeMaster/blendShapeGroups")
        .and_then(Value::as_array)
    {
        for g in groups {
            let preset = g
                .get("presetName")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let raw_name = if !preset.is_empty() && !preset.eq_ignore_ascii_case("unknown") {
                preset
            } else {
                g.get("name").and_then(Value::as_str).unwrap_or("")
            };
            let name = raw_name.trim().to_ascii_lowercase();
            if name.is_empty() {
                continue;
            }
            let mut morph_binds = Vec::new();
            if let Some(binds) = g.get("binds").and_then(Value::as_array) {
                for b in binds {
                    let Some(mesh_idx) = b.get("mesh").and_then(Value::as_u64) else {
                        continue;
                    };
                    let Some(index) = b.get("index").and_then(Value::as_u64) else {
                        continue;
                    };
                    let w = (b.get("weight").and_then(Value::as_f64).unwrap_or(100.0) as f32
                        / 100.0)
                        .clamp(0.0, 1.0);
                    morph_binds.push(VrmMorphBind {
                        node_idx: None,
                        mesh_idx: Some(mesh_idx as usize),
                        index: index as usize,
                        weight: w,
                    });
                }
            }
            let mut material_color_binds = Vec::new();
            if let Some(mvs) = g.get("materialValues").and_then(Value::as_array) {
                for mv in mvs {
                    let Some(mname) = mv.get("materialName").and_then(Value::as_str) else {
                        continue;
                    };
                    let Some(bt) = mv
                        .get("propertyName")
                        .and_then(Value::as_str)
                        .and_then(parse_color_bind_type)
                    else {
                        continue;
                    };
                    let tv = mv
                        .get("targetValue")
                        .map(|v| read_vec4_arr(v, [1.0, 1.0, 1.0, 1.0]))
                        .unwrap_or([1.0; 4]);
                    material_color_binds.push(VrmMaterialColorBind {
                        material_idx: None,
                        material_name: Some(mname.to_ascii_lowercase()),
                        bind_type: bt,
                        target_value: tv,
                    });
                }
            }
            out.push(VrmExpression {
                name,
                morph_binds,
                texture_transform_binds: Vec::new(),
                material_color_binds,
            });
        }
    }

    out
}

fn expression_weight_for_state(
    name: &str,
    face: &FaceState,
    global_t: f32,
    action_name: &str,
) -> f32 {
    let mo = face.mouth_open.clamp(0.0, 1.0);
    let expr = face.expr.trim().to_ascii_lowercase();
    let is_joy_dance = action_name.eq_ignore_ascii_case("joy_dance");
    let look_x = face.look[0].clamp(-1.0, 1.0);
    let look_y = face.look[1].clamp(-1.0, 1.0);

    if is_joy_dance {
        let jt = global_t % 6.0;
        let beat2 = ((jt - 1.2) / 0.16).clamp(0.0, 1.0) * ((2.1 - jt) / 0.16).clamp(0.0, 1.0);
        let beat3 = ((jt - 2.0) / 0.16).clamp(0.0, 1.0) * ((3.9 - jt) / 0.16).clamp(0.0, 1.0);
        match name {
            "happy" | "joy" => return (0.45 + beat2 * 0.45).clamp(0.0, 1.0),
            "blink" | "blinkleft" | "blinkright" => {
                return (beat3 * 0.9 + face.blink).clamp(0.0, 1.0)
            }
            "aa" | "a" => return (0.35 + (global_t * 6.8).sin().abs() * 0.45).clamp(0.0, 0.9),
            _ => {}
        }
    }

    match name {
        "aa" | "a" => {
            if face.viseme == Viseme::A {
                mo.max(0.15)
            } else {
                0.0
            }
        }
        "ih" | "i" => {
            if face.viseme == Viseme::I {
                mo.max(0.15)
            } else {
                0.0
            }
        }
        "ou" | "u" => {
            if face.viseme == Viseme::U {
                mo.max(0.15)
            } else {
                0.0
            }
        }
        "ee" | "e" => {
            if face.viseme == Viseme::E {
                mo.max(0.15)
            } else {
                0.0
            }
        }
        "oh" | "o" => {
            if face.viseme == Viseme::O {
                mo.max(0.15)
            } else {
                0.0
            }
        }
        "blink" | "blinkleft" | "blinkright" | "blink_l" | "blink_r" => face.blink.clamp(0.0, 1.0),
        "happy" | "joy" | "fun" => {
            if matches!(expr.as_str(), "senang" | "semangat" | "happy" | "joy") {
                0.85
            } else {
                0.0
            }
        }
        "angry" => {
            if matches!(expr.as_str(), "marah" | "angry") {
                0.85
            } else {
                0.0
            }
        }
        "sad" | "sorrow" => {
            if matches!(expr.as_str(), "sedih" | "sad") {
                0.85
            } else {
                0.0
            }
        }
        "relaxed" => {
            if matches!(expr.as_str(), "santai" | "relaxed" | "calm") {
                0.80
            } else {
                0.0
            }
        }
        "surprised" | "shock" => {
            if matches!(expr.as_str(), "kaget" | "surprised" | "shock") {
                0.85
            } else {
                0.0
            }
        }
        "lookleft" => (-look_x).max(0.0),
        "lookright" => look_x.max(0.0),
        "lookup" => look_y.max(0.0),
        "lookdown" => (-look_y).max(0.0),
        other => {
            if other == expr {
                0.90
            } else {
                0.0
            }
        }
    }
}

fn merge_color_override(
    slot: &mut EvaluatedMaterialOverrides,
    bt: VrmMaterialColorType,
    tv: [f32; 4],
    w: f32,
) {
    let blend3 = |cur: Option<[f32; 3]>| {
        let base = cur.unwrap_or([1.0, 1.0, 1.0]);
        [
            base[0] + (tv[0] - base[0]) * w,
            base[1] + (tv[1] - base[1]) * w,
            base[2] + (tv[2] - base[2]) * w,
        ]
    };
    let blend4 = |cur: Option<[f32; 4]>| {
        let base = cur.unwrap_or([1.0, 1.0, 1.0, 1.0]);
        [
            base[0] + (tv[0] - base[0]) * w,
            base[1] + (tv[1] - base[1]) * w,
            base[2] + (tv[2] - base[2]) * w,
            base[3] + (tv[3] - base[3]) * w,
        ]
    };
    match bt {
        VrmMaterialColorType::Color => slot.base_color = Some(blend4(slot.base_color)),
        VrmMaterialColorType::ShadeColor => slot.shade_color = Some(blend4(slot.shade_color)),
        VrmMaterialColorType::RimColor => slot.rim_color = Some(blend3(slot.rim_color)),
        VrmMaterialColorType::EmissionColor => {
            slot.emissive_color = Some(blend3(slot.emissive_color))
        }
        VrmMaterialColorType::OutlineColor => slot.outline_color = Some(blend4(slot.outline_color)),
    }
}

pub fn evaluate_vrm_expressions(
    expressions: &[VrmExpression],
    nodes: &[GltfNode],
    face: &FaceState,
    global_t: f32,
    action_name: &str,
) -> EvaluatedVrmExpressions {
    let mut res = EvaluatedVrmExpressions::default();
    if expressions.is_empty() {
        return res;
    }

    for expr in expressions {
        let w = expression_weight_for_state(&expr.name, face, global_t, action_name);
        if w <= 1e-4 {
            continue;
        }
        for mb in &expr.morph_binds {
            let mesh_idx_opt = mb.mesh_idx.or_else(|| {
                mb.node_idx
                    .and_then(|ni| nodes.get(ni).and_then(|n| n.mesh_idx))
            });
            if let Some(mesh_idx) = mesh_idx_opt {
                let entry = res.morph_weights.entry((mesh_idx, mb.index)).or_insert(0.0);
                *entry = (*entry + mb.weight * w).clamp(0.0, 1.0);
            }
        }
        for tb in &expr.texture_transform_binds {
            let entry = res.by_material_idx.entry(tb.material_idx).or_default();
            let cur = entry.uv_transform.get_or_insert([1.0, 1.0, 0.0, 0.0]);
            cur[0] += (tb.scale[0] - 1.0) * w;
            cur[1] += (tb.scale[1] - 1.0) * w;
            cur[2] += tb.offset[0] * w;
            cur[3] += tb.offset[1] * w;
        }
        for cb in &expr.material_color_binds {
            if let Some(mi) = cb.material_idx {
                let slot = res.by_material_idx.entry(mi).or_default();
                merge_color_override(slot, cb.bind_type, cb.target_value, w);
            }
            if let Some(ref mn) = cb.material_name {
                let slot = res.by_material_name.entry(mn.clone()).or_default();
                merge_color_override(slot, cb.bind_type, cb.target_value, w);
            }
        }
    }

    res
}
