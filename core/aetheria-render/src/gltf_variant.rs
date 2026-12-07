//! Deterministic CPU character variations on top of a `.vrm`/`.glb` base mesh (Prompt 20 M2):
//! - Per-material HSV/tint recolor on a copied RGBA texture (base texture key stays untouched)
//! - UV-rect decal compositing via `decal_paint::rasterize_paint_spec` (G1/G2/G3)
//! - Experimental per-bone proportion scaling measurement (±10% measurement helper only; not enabled as feature)

use crate::decal_paint::{paint_to_rgba, validate_paint_spec, PaintSpec};
use crate::gltf_model::{GltfTexture, LoadedGltfModel};
use crate::part_attach::fnv1a_64;
use crate::schema::parse_hex_rgba;
use crate::skeleton::BoneId;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const MAX_DECALS_PER_MODEL: usize = 16;
pub const MAX_VARIANT_TEX_DIM: u32 = 2048;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialRecolorSpec {
    pub material: String,
    #[serde(default)]
    pub hue_shift_deg: f32,
    #[serde(default = "default_one")]
    pub sat_scale: f32,
    #[serde(default = "default_one")]
    pub val_scale: f32,
    #[serde(default)]
    pub tint_hex: Option<String>,
    #[serde(default)]
    pub tint_strength: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialDecalSpec {
    pub id: String,
    pub material: String,
    /// Target UV rectangle `[u0, v0, u1, v1]` in `0.0..=1.0`.
    pub uv_rect: [f32; 4],
    pub paint: PaintSpec,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfVariantSpec {
    #[serde(default)]
    pub recolors: Vec<MaterialRecolorSpec>,
    #[serde(default)]
    pub decals: Vec<MaterialDecalSpec>,
}

fn default_one() -> f32 {
    1.0
}

impl GltfVariantSpec {
    pub fn validate(&self, known_materials: &[String]) -> Result<(), String> {
        if self.decals.len() > MAX_DECALS_PER_MODEL {
            return Err(format!(
                "[PERIKSA] variant.decals.len()={} melebihi batas {}",
                self.decals.len(),
                MAX_DECALS_PER_MODEL
            ));
        }
        let known_lower: Vec<String> = known_materials
            .iter()
            .map(|m| m.to_ascii_lowercase())
            .collect();
        let mut seen_decal_ids = HashSet::new();

        for (i, r) in self.recolors.iter().enumerate() {
            let mat = r.material.trim();
            if mat.is_empty() || mat.contains("..") {
                return Err(format!(
                    "[PERIKSA] variant.recolors[{i}].material tidak valid"
                ));
            }
            if !known_lower.is_empty()
                && !known_lower.iter().any(|k| k == &mat.to_ascii_lowercase())
            {
                return Err(format!(
                    "[PERIKSA] variant.recolors[{i}].material='{}' tidak dikenal (nilai valid: [{}])",
                    mat,
                    known_materials.iter().take(20).cloned().collect::<Vec<_>>().join(", ")
                ));
            }
            if !r.hue_shift_deg.is_finite()
                || !r.sat_scale.is_finite()
                || !r.val_scale.is_finite()
                || !r.tint_strength.is_finite()
                || r.hue_shift_deg.abs() > 360.0
                || !(0.0..=3.0).contains(&r.sat_scale)
                || !(0.0..=3.0).contains(&r.val_scale)
                || !(0.0..=1.0).contains(&r.tint_strength)
            {
                return Err(format!(
                    "[PERIKSA] variant.recolors[{i}] parameter HSV/tint di luar rentang atau NaN/Inf"
                ));
            }
        }

        for (i, d) in self.decals.iter().enumerate() {
            let id = d.id.trim();
            if id.is_empty() || !seen_decal_ids.insert(id.to_ascii_lowercase()) {
                return Err(format!(
                    "[PERIKSA] variant.decals[{i}].id='{}' kosong atau ganda",
                    d.id
                ));
            }
            let mat = d.material.trim();
            if !known_lower.is_empty()
                && !known_lower.iter().any(|k| k == &mat.to_ascii_lowercase())
            {
                return Err(format!(
                    "[PERIKSA] variant.decals[{i}].material='{}' tidak dikenal (nilai valid: [{}])",
                    mat,
                    known_materials
                        .iter()
                        .take(20)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            let [u0, v0, u1, v1] = d.uv_rect;
            if ![u0, v0, u1, v1].iter().all(|v| v.is_finite())
                || u0 < 0.0
                || v0 < 0.0
                || u1 > 1.0
                || v1 > 1.0
                || u0 >= u1
                || v0 >= v1
            {
                return Err(format!(
                    "[PERIKSA] variant.decals[{i}].uvRect={:?} harus dalam 0..=1 dengan u0<u1, v0<v1",
                    d.uv_rect
                ));
            }
            validate_paint_spec(&d.paint)?;
        }
        Ok(())
    }
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 1e-6 {
        0.0
    } else if (max - r).abs() < 1e-6 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() < 1e-6 {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    let s = if max < 1e-6 { 0.0 } else { d / max };
    (h, s, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let c = v * s;
    let x = c * (1.0 - (((h / 60.0).rem_euclid(2.0)) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    (
        (r1 + m).clamp(0.0, 1.0),
        (g1 + m).clamp(0.0, 1.0),
        (b1 + m).clamp(0.0, 1.0),
    )
}

/// Applies deterministic CPU HSV + tint recolor onto a copied RGBA8 buffer.
pub fn recolor_rgba_copy(src: &GltfTexture, spec: &MaterialRecolorSpec) -> Result<Vec<u8>, String> {
    if src.width > MAX_VARIANT_TEX_DIM || src.height > MAX_VARIANT_TEX_DIM {
        return Err(format!(
            "[PERIKSA] Ukuran tekstur {}x{} melebihi batas {}x{}",
            src.width, src.height, MAX_VARIANT_TEX_DIM, MAX_VARIANT_TEX_DIM
        ));
    }
    let mut out = src.rgba.clone();
    let tint = spec
        .tint_hex
        .as_deref()
        .map(|h| parse_hex_rgba(h, [1.0, 1.0, 1.0, 1.0]));
    let ts = spec.tint_strength.clamp(0.0, 1.0);

    for px in out.chunks_exact_mut(4) {
        if px[3] == 0 {
            continue;
        }
        let r = px[0] as f32 / 255.0;
        let g = px[1] as f32 / 255.0;
        let b = px[2] as f32 / 255.0;
        let (h, s, v) = rgb_to_hsv(r, g, b);
        let nh = (h + spec.hue_shift_deg).rem_euclid(360.0);
        let ns = (s * spec.sat_scale).clamp(0.0, 1.0);
        let nv = (v * spec.val_scale).clamp(0.0, 1.0);
        let (mut rr, mut gg, mut bb) = hsv_to_rgb(nh, ns, nv);
        if let Some(t) = tint {
            rr = rr * (1.0 - ts) + t[0] * ts;
            gg = gg * (1.0 - ts) + t[1] * ts;
            bb = bb * (1.0 - ts) + t[2] * ts;
        }
        px[0] = (rr * 255.0).round() as u8;
        px[1] = (gg * 255.0).round() as u8;
        px[2] = (bb * 255.0).round() as u8;
    }
    Ok(out)
}

/// Composites a `PaintSpec` decal onto an RGBA8 texture copy within `uv_rect` (`[u0, v0, u1, v1]`).
pub fn composite_decal_onto_rgba(
    dst_rgba: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    decal: &MaterialDecalSpec,
) -> Result<(), String> {
    if dst_w > MAX_VARIANT_TEX_DIM || dst_h > MAX_VARIANT_TEX_DIM {
        return Err(format!(
            "[PERIKSA] Ukuran tekstur target {}x{} melebihi batas {}x{}",
            dst_w, dst_h, MAX_VARIANT_TEX_DIM, MAX_VARIANT_TEX_DIM
        ));
    }
    let src_rgba = paint_to_rgba(&decal.paint)?;
    let sw = decal.paint.size[0].max(1) as usize;
    let sh = decal.paint.size[1].max(1) as usize;
    let [u0, v0, u1, v1] = decal.uv_rect;
    let x0 = ((u0 * dst_w as f32).floor() as usize).min(dst_w as usize);
    let x1 = ((u1 * dst_w as f32).ceil() as usize).min(dst_w as usize);
    let y0 = ((v0 * dst_h as f32).floor() as usize).min(dst_h as usize);
    let y1 = ((v1 * dst_h as f32).ceil() as usize).min(dst_h as usize);
    let span_x = (x1.saturating_sub(x0)).max(1) as f32;
    let span_y = (y1.saturating_sub(y0)).max(1) as f32;

    for y in y0..y1 {
        let sy = (((y - y0) as f32 / span_y) * sh as f32)
            .floor()
            .clamp(0.0, (sh - 1) as f32) as usize;
        for x in x0..x1 {
            let sx = (((x - x0) as f32 / span_x) * sw as f32)
                .floor()
                .clamp(0.0, (sw - 1) as f32) as usize;
            let si = (sy * sw + sx) * 4;
            let sa = src_rgba[si + 3] as f32 / 255.0;
            if sa <= 1e-4 {
                continue;
            }
            let di = (y * dst_w as usize + x) * 4;
            let inv = 1.0 - sa;
            dst_rgba[di] = (src_rgba[si] as f32 * sa + dst_rgba[di] as f32 * inv).round() as u8;
            dst_rgba[di + 1] =
                (src_rgba[si + 1] as f32 * sa + dst_rgba[di + 1] as f32 * inv).round() as u8;
            dst_rgba[di + 2] =
                (src_rgba[si + 2] as f32 * sa + dst_rgba[di + 2] as f32 * inv).round() as u8;
            dst_rgba[di + 3] = dst_rgba[di + 3].max(src_rgba[si + 3]);
        }
    }
    Ok(())
}

/// Builds a cloned `LoadedGltfModel` variant with recolored/decaled textures and a fresh `cache_id`
/// so the base model's uploaded GPU textures remain 100% untouched.
pub fn build_gltf_model_variant(
    base: &LoadedGltfModel,
    variant_id: &str,
    spec: &GltfVariantSpec,
) -> Result<(LoadedGltfModel, HashMap<usize, u64>), String> {
    let known: Vec<String> = base
        .meshes
        .iter()
        .flat_map(|m| m.primitives.iter().map(|p| p.material_name.clone()))
        .collect();
    spec.validate(&known)?;

    let mut mat_to_tex: HashMap<String, usize> = HashMap::new();
    for m in &base.meshes {
        for p in &m.primitives {
            if let Some(ti) = p.texture_idx {
                mat_to_tex.insert(p.material_name.to_ascii_lowercase(), ti);
            }
        }
    }

    let mut variant = base.clone();
    variant.cache_id = format!("{}::var::{}", base.cache_id, variant_id);
    let mut hashes = HashMap::new();

    for r in &spec.recolors {
        if let Some(&ti) = mat_to_tex.get(&r.material.to_ascii_lowercase()) {
            let new_rgba = recolor_rgba_copy(&variant.textures[ti], r)?;
            hashes.insert(ti, fnv1a_64(&new_rgba));
            variant.textures[ti].rgba = new_rgba;
        }
    }
    for d in &spec.decals {
        if let Some(&ti) = mat_to_tex.get(&d.material.to_ascii_lowercase()) {
            let w = variant.textures[ti].width;
            let h = variant.textures[ti].height;
            composite_decal_onto_rgba(&mut variant.textures[ti].rgba, w, h, d)?;
            hashes.insert(ti, fnv1a_64(&variant.textures[ti].rgba));
        }
    }
    Ok((variant, hashes))
}

/// Measurement-only report for Prompt 20 M2.4 (±10% per-bone proportion scaling experiment).
#[derive(Debug, Clone)]
pub struct ProportionExperimentReport {
    pub nan_vertices: usize,
    pub max_vertex_displacement_m: f32,
}

/// Measures vertex displacement & NaN safety of ±10% per-bone scale on a VRM model (measurement only!).
pub fn measure_proportion_scale_experiment(
    model: &LoadedGltfModel,
    head_scale: f32,
    arm_scale: f32,
    leg_scale: f32,
) -> Result<ProportionExperimentReport, String> {
    for (name, v) in [("head", head_scale), ("arm", arm_scale), ("leg", leg_scale)] {
        if !v.is_finite() || !(0.90..=1.10).contains(&v) {
            return Err(format!(
                "[PERIKSA] proportion.{name}={v} di luar batas eksperimen 0.90..=1.10"
            ));
        }
    }
    let base_t: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_t).collect();
    let base_r: Vec<Quat> = model.nodes.iter().map(|n| n.rest_r).collect();
    let base_s: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_s).collect();
    let mut mod_s = base_s.clone();

    if let Some(&ni) = model.humanoid_map.get(&BoneId::Head) {
        mod_s[ni] *= head_scale;
    }
    for bid in [BoneId::UpperArmL, BoneId::UpperArmR] {
        if let Some(&ni) = model.humanoid_map.get(&bid) {
            mod_s[ni] *= Vec3::new(1.0, arm_scale, 1.0);
        }
    }
    for bid in [BoneId::ThighL, BoneId::ThighR] {
        if let Some(&ni) = model.humanoid_map.get(&bid) {
            mod_s[ni] *= Vec3::new(1.0, leg_scale, 1.0);
        }
    }

    let wm_base = crate::gltf_skinning::compute_world_matrices(model, &base_t, &base_r, &base_s);
    let wm_mod = crate::gltf_skinning::compute_world_matrices(model, &base_t, &base_r, &mod_s);

    let mut nan_vertices = 0usize;
    let mut max_disp = 0.0f32;
    for (ni, node) in model.nodes.iter().enumerate() {
        let Some(mi) = node.mesh_idx else { continue };
        let Some(mesh_def) = model.meshes.get(mi) else {
            continue;
        };
        let mats_base: Option<Vec<glam::Mat4>> =
            node.skin_idx.and_then(|si| model.skins.get(si)).map(|s| {
                s.joints
                    .iter()
                    .enumerate()
                    .map(|(ji, &jn)| {
                        wm_base[jn]
                            * s.inverse_bind_matrices
                                .get(ji)
                                .copied()
                                .unwrap_or(glam::Mat4::IDENTITY)
                    })
                    .collect()
            });
        let mats_mod: Option<Vec<glam::Mat4>> =
            node.skin_idx.and_then(|si| model.skins.get(si)).map(|s| {
                s.joints
                    .iter()
                    .enumerate()
                    .map(|(ji, &jn)| {
                        wm_mod[jn]
                            * s.inverse_bind_matrices
                                .get(ji)
                                .copied()
                                .unwrap_or(glam::Mat4::IDENTITY)
                    })
                    .collect()
            });
        for prim in &mesh_def.primitives {
            for i in 0..prim.positions.len() {
                let p = Vec3::from_array(prim.positions[i]);
                let eval = |mats: Option<&[glam::Mat4]>, nm: glam::Mat4| -> Vec3 {
                    if let (Some(ms), Some(&js), Some(&ws)) =
                        (mats, prim.joints.get(i), prim.weights.get(i))
                    {
                        let mut acc = Vec3::ZERO;
                        let mut wt = 0.0;
                        for k in 0..4 {
                            if ws[k] > 1e-5 && (js[k] as usize) < ms.len() {
                                acc += ms[js[k] as usize].transform_point3(p) * ws[k];
                                wt += ws[k];
                            }
                        }
                        if wt > 1e-4 {
                            acc / wt
                        } else {
                            nm.transform_point3(p)
                        }
                    } else {
                        nm.transform_point3(p)
                    }
                };
                let p0 = eval(mats_base.as_deref(), wm_base[ni]);
                let p1 = eval(mats_mod.as_deref(), wm_mod[ni]);
                if !p1.is_finite() {
                    nan_vertices += 1;
                } else {
                    max_disp = max_disp.max((p1 - p0).length());
                }
            }
        }
    }
    Ok(ProportionExperimentReport {
        nan_vertices,
        max_vertex_displacement_m: max_disp,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decal_paint::PaintOp;
    use std::time::Instant;

    #[test]
    fn g1_and_g3_recolor_and_decal_2048_are_deterministic_and_under_500ms() {
        let tex = GltfTexture {
            width: 2048,
            height: 2048,
            rgba: vec![200u8; 2048 * 2048 * 4],
        };
        let recolor = MaterialRecolorSpec {
            material: "Tops_01_CLOTH".into(),
            hue_shift_deg: 45.0,
            sat_scale: 1.2,
            val_scale: 0.95,
            tint_hex: Some("#2266aa".into()),
            tint_strength: 0.35,
        };
        let decal = MaterialDecalSpec {
            id: "star_badge".into(),
            material: "Tops_01_CLOTH".into(),
            uv_rect: [0.35, 0.35, 0.55, 0.55],
            paint: PaintSpec {
                version: 1,
                size: [128, 128],
                ops: vec![PaintOp::Ellipse {
                    cx: 64.0,
                    cy: 64.0,
                    rx: 46.0,
                    ry: 46.0,
                    color: Some("#ffdd44".into()),
                    stroke: None,
                }],
            },
        };
        let mut buf_a = recolor_rgba_copy(&tex, &recolor).expect("recolor a");
        let t0 = Instant::now();
        composite_decal_onto_rgba(&mut buf_a, 2048, 2048, &decal).expect("decal a");
        let decal_ms = t0.elapsed().as_millis();
        assert!(
            decal_ms <= 500,
            "G3 budget: 2048x2048 decal composite took {}ms (limit 500ms)",
            decal_ms
        );

        let mut buf_b = recolor_rgba_copy(&tex, &recolor).expect("recolor b");
        composite_decal_onto_rgba(&mut buf_b, 2048, 2048, &decal).expect("decal b");
        assert_eq!(
            fnv1a_64(&buf_a),
            fnv1a_64(&buf_b),
            "G1 CPU hash must be identical"
        );
    }

    #[test]
    fn g2_variant_validator_rejects_12_adversarial_inputs() {
        let known = vec!["Tops_01_CLOTH".to_string(), "Hair_00_HAIR".to_string()];
        let good_paint = PaintSpec {
            version: 1,
            size: [64, 64],
            ops: vec![],
        };
        let good_decal = |id: &str| MaterialDecalSpec {
            id: id.into(),
            material: "Tops_01_CLOTH".into(),
            uv_rect: [0.1, 0.1, 0.5, 0.5],
            paint: good_paint.clone(),
        };

        // 1. > 16 decals
        let v = GltfVariantSpec {
            recolors: vec![],
            decals: (0..17).map(|i| good_decal(&format!("d{i}"))).collect(),
        };
        assert!(v.validate(&known).unwrap_err().contains("[PERIKSA]"));
        // 2. duplicate decal id
        let v = GltfVariantSpec {
            recolors: vec![],
            decals: vec![good_decal("dup"), good_decal("dup")],
        };
        assert!(v.validate(&known).unwrap_err().contains("[PERIKSA]"));
        // 3. unknown decal material
        let mut d = good_decal("x");
        d.material = "UnknownMat".into();
        assert!(GltfVariantSpec {
            recolors: vec![],
            decals: vec![d]
        }
        .validate(&known)
        .unwrap_err()
        .contains("[PERIKSA]"));
        // 4. uv_rect out of bounds
        let mut d = good_decal("x");
        d.uv_rect = [-0.1, 0.0, 0.5, 0.5];
        assert!(GltfVariantSpec {
            recolors: vec![],
            decals: vec![d]
        }
        .validate(&known)
        .unwrap_err()
        .contains("[PERIKSA]"));
        // 5. uv_rect inverted
        let mut d = good_decal("x");
        d.uv_rect = [0.6, 0.1, 0.4, 0.5];
        assert!(GltfVariantSpec {
            recolors: vec![],
            decals: vec![d]
        }
        .validate(&known)
        .unwrap_err()
        .contains("[PERIKSA]"));
        // 6. uv_rect NaN
        let mut d = good_decal("x");
        d.uv_rect = [f32::NAN, 0.1, 0.4, 0.5];
        assert!(GltfVariantSpec {
            recolors: vec![],
            decals: vec![d]
        }
        .validate(&known)
        .unwrap_err()
        .contains("[PERIKSA]"));
        // 7. unknown recolor material
        let r = MaterialRecolorSpec {
            material: "Missing".into(),
            hue_shift_deg: 0.0,
            sat_scale: 1.0,
            val_scale: 1.0,
            tint_hex: None,
            tint_strength: 0.0,
        };
        assert!(GltfVariantSpec {
            recolors: vec![r],
            decals: vec![]
        }
        .validate(&known)
        .unwrap_err()
        .contains("[PERIKSA]"));
        // 8. path traversal in material
        let r = MaterialRecolorSpec {
            material: "../etc".into(),
            hue_shift_deg: 0.0,
            sat_scale: 1.0,
            val_scale: 1.0,
            tint_hex: None,
            tint_strength: 0.0,
        };
        assert!(GltfVariantSpec {
            recolors: vec![r],
            decals: vec![]
        }
        .validate(&known)
        .unwrap_err()
        .contains("[PERIKSA]"));
        // 9. NaN hue
        let r = MaterialRecolorSpec {
            material: "Tops_01_CLOTH".into(),
            hue_shift_deg: f32::NAN,
            sat_scale: 1.0,
            val_scale: 1.0,
            tint_hex: None,
            tint_strength: 0.0,
        };
        assert!(GltfVariantSpec {
            recolors: vec![r],
            decals: vec![]
        }
        .validate(&known)
        .unwrap_err()
        .contains("[PERIKSA]"));
        // 10. Inf sat_scale
        let r = MaterialRecolorSpec {
            material: "Tops_01_CLOTH".into(),
            hue_shift_deg: 0.0,
            sat_scale: f32::INFINITY,
            val_scale: 1.0,
            tint_hex: None,
            tint_strength: 0.0,
        };
        assert!(GltfVariantSpec {
            recolors: vec![r],
            decals: vec![]
        }
        .validate(&known)
        .unwrap_err()
        .contains("[PERIKSA]"));
        // 11. tint_strength > 1
        let r = MaterialRecolorSpec {
            material: "Tops_01_CLOTH".into(),
            hue_shift_deg: 0.0,
            sat_scale: 1.0,
            val_scale: 1.0,
            tint_hex: None,
            tint_strength: 1.5,
        };
        assert!(GltfVariantSpec {
            recolors: vec![r],
            decals: vec![]
        }
        .validate(&known)
        .unwrap_err()
        .contains("[PERIKSA]"));
        // 12. oversized texture rejected
        let huge = GltfTexture {
            width: 4096,
            height: 4096,
            rgba: vec![],
        };
        let r = MaterialRecolorSpec {
            material: "Tops_01_CLOTH".into(),
            hue_shift_deg: 0.0,
            sat_scale: 1.0,
            val_scale: 1.0,
            tint_hex: None,
            tint_strength: 0.0,
        };
        assert!(recolor_rgba_copy(&huge, &r)
            .unwrap_err()
            .contains("[PERIKSA]"));
    }

    #[test]
    fn silhouette_recolor_suggestion_extracts_dominant_palette_deterministically() {
        // 8x8 RGBA image: top half saturated blue (#2040d0), bottom half warm gold (#e0a020)
        let mut rgba = vec![0u8; 8 * 8 * 4];
        for y in 0..8 {
            for x in 0..8 {
                let i = (y * 8 + x) * 4;
                if y < 4 {
                    rgba[i] = 0x20;
                    rgba[i + 1] = 0x40;
                    rgba[i + 2] = 0xd0;
                    rgba[i + 3] = 255;
                } else {
                    rgba[i] = 0xe0;
                    rgba[i + 1] = 0xa0;
                    rgba[i + 2] = 0x20;
                    rgba[i + 3] = 255;
                }
            }
        }
        let mats = vec!["Tops_01_CLOTH".to_string(), "Hair_00_HAIR".to_string()];
        let s1 = suggest_recolors_from_silhouette(&rgba, 8, 8, &mats).expect("suggest 1");
        let s2 = suggest_recolors_from_silhouette(&rgba, 8, 8, &mats).expect("suggest 2");
        assert_eq!(s1.len(), 2);
        assert_eq!(s1[0].tint_hex, s2[0].tint_hex);
        assert_eq!(s1[1].tint_hex, s2[1].tint_hex);
        assert_ne!(s1[0].tint_hex, s1[1].tint_hex);
    }
}

/// Deterministic CPU silhouette-to-palette recolor suggestion (Prompt 20 M2.5):
/// quantizes opaque pixels of a reference silhouette/artwork RGBA buffer into 4-bit RGB bins,
/// picks the top distinct dominant colors, and emits `MaterialRecolorSpec` tint suggestions
/// for `target_materials`.
pub fn suggest_recolors_from_silhouette(
    rgba: &[u8],
    width: u32,
    height: u32,
    target_materials: &[String],
) -> Result<Vec<MaterialRecolorSpec>, String> {
    if width == 0 || height == 0 || rgba.len() < (width as usize * height as usize * 4) {
        return Err("[PERIKSA] Buffer RGBA siluet kosong atau ukurannya tidak cocok".to_string());
    }
    if target_materials.is_empty() {
        return Ok(Vec::new());
    }
    let mut bins: HashMap<(u8, u8, u8), (u64, u64, u64, u64)> = HashMap::new();
    for px in rgba.chunks_exact(4) {
        if px[3] < 128 {
            continue;
        }
        let key = (px[0] >> 4, px[1] >> 4, px[2] >> 4);
        let e = bins.entry(key).or_insert((0, 0, 0, 0));
        e.0 += 1;
        e.1 += px[0] as u64;
        e.2 += px[1] as u64;
        e.3 += px[2] as u64;
    }
    if bins.is_empty() {
        return Err("[PERIKSA] Siluet tidak memiliki piksel opak untuk saran palet".to_string());
    }
    let mut ranked: Vec<((u8, u8, u8), (u64, u64, u64, u64))> = bins.into_iter().collect();
    ranked.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(&b.0)));

    let mut chosen: Vec<[u8; 3]> = Vec::new();
    for (_, (cnt, sr, sg, sb)) in &ranked {
        let rgb = [(*sr / *cnt) as u8, (*sg / *cnt) as u8, (*sb / *cnt) as u8];
        let too_close = chosen.iter().any(|c| {
            let dr = rgb[0] as i32 - c[0] as i32;
            let dg = rgb[1] as i32 - c[1] as i32;
            let db = rgb[2] as i32 - c[2] as i32;
            dr * dr + dg * dg + db * db < 36 * 36
        });
        if !too_close {
            chosen.push(rgb);
            if chosen.len() >= target_materials.len() {
                break;
            }
        }
    }
    if chosen.is_empty() {
        let (_, (cnt, sr, sg, sb)) = ranked[0];
        chosen.push([(sr / cnt) as u8, (sg / cnt) as u8, (sb / cnt) as u8]);
    }

    Ok(target_materials
        .iter()
        .enumerate()
        .map(|(i, mat)| {
            let [r, g, b] = chosen[i % chosen.len()];
            MaterialRecolorSpec {
                material: mat.clone(),
                hue_shift_deg: 0.0,
                sat_scale: 1.0,
                val_scale: 1.0,
                tint_hex: Some(format!("#{:02x}{:02x}{:02x}", r, g, b)),
                tint_strength: 0.55,
            }
        })
        .collect())
}
