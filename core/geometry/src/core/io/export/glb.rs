//! Binary glTF 2.0 (.glb) export: materials, primitive packing, scene assembly.
use crate::math::Vec3;
use crate::mesh::{Material, PolyMesh};
use crate::units::Unit;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use super::color::{srgb_rgba_to_linear, srgb_to_linear};

/// Build a spec-compliant glTF 2.0 material JSON object from a Sculta `Material`.
/// Converts sRGB `color[0..3]` and `emissive[0..3]` to linear RGB per glTF 2.0,
/// emits `alphaMode: "BLEND"` whenever `color[3] < 1.0`, and records any used KHR
/// material extensions (`KHR_materials_transmission`, `KHR_materials_ior`,
/// `KHR_materials_emissive_strength`) in `used_extensions`.
fn build_gltf_material(
    mat: &Material,
    used_extensions: &mut BTreeSet<&'static str>,
) -> serde_json::Value {
    let base_color = srgb_rgba_to_linear(mat.color);
    let mut obj = serde_json::json!({
        "name": mat.name,
        "pbrMetallicRoughness": {
            "baseColorFactor": base_color,
            "metallicFactor": mat.metallic.clamp(0.0, 1.0),
            "roughnessFactor": mat.roughness.clamp(0.0, 1.0)
        }
    });
    if mat.is_alpha_blended() {
        obj["alphaMode"] = serde_json::json!("BLEND");
    }
    if mat.double_sided {
        obj["doubleSided"] = serde_json::json!(true);
    }
    if mat.has_emissive() {
        let em = [
            srgb_to_linear(mat.emissive[0]),
            srgb_to_linear(mat.emissive[1]),
            srgb_to_linear(mat.emissive[2]),
        ];
        obj["emissiveFactor"] = serde_json::json!(em);
    }
    if let Some(exts) = material_extensions_json(mat, used_extensions) {
        obj["extensions"] = exts;
    }
    obj
}

/// K-MAT18: builds the glTF material `extensions` object for a `Material`
/// (emissive strength / transmission / ior / clearcoat / sheen /
/// iridescence / anisotropy / VRMC MToon), recording used extension names.
/// Shared by the geometry exporter and the scene-core rig bridge exporter.
pub fn material_extensions_json(
    mat: &Material,
    used_extensions: &mut BTreeSet<&'static str>,
) -> Option<serde_json::Value> {
    let mut mat_exts = serde_json::Map::new();
    if mat.has_emissive() && (mat.emissive_strength - 1.0).abs() > 1e-4 {
        used_extensions.insert("KHR_materials_emissive_strength");
        mat_exts.insert(
            "KHR_materials_emissive_strength".into(),
            serde_json::json!({ "emissiveStrength": mat.emissive_strength.max(0.0) }),
        );
    }
    let trans = mat.transmission.clamp(0.0, 1.0);
    if trans > 1e-4 {
        used_extensions.insert("KHR_materials_transmission");
        mat_exts.insert(
            "KHR_materials_transmission".into(),
            serde_json::json!({ "transmissionFactor": trans }),
        );
    }
    let ior = mat.ior.clamp(1.0, 3.0);
    if (ior - 1.5).abs() > 1e-4 {
        used_extensions.insert("KHR_materials_ior");
        mat_exts.insert(
            "KHR_materials_ior".into(),
            serde_json::json!({ "ior": ior }),
        );
    }
    let clearcoat = mat.clearcoat.clamp(0.0, 1.0);
    if clearcoat > 1e-4 {
        used_extensions.insert("KHR_materials_clearcoat");
        mat_exts.insert(
            "KHR_materials_clearcoat".into(),
            serde_json::json!({
                "clearcoatFactor": clearcoat,
                "clearcoatRoughnessFactor": mat.clearcoat_roughness.clamp(0.0, 1.0)
            }),
        );
    }
    let sheen = mat.sheen.clamp(0.0, 1.0);
    if sheen > 1e-4 {
        used_extensions.insert("KHR_materials_sheen");
        mat_exts.insert(
            "KHR_materials_sheen".into(),
            serde_json::json!({
                "sheenColorFactor": [
                    srgb_to_linear(mat.sheen_color[0]),
                    srgb_to_linear(mat.sheen_color[1]),
                    srgb_to_linear(mat.sheen_color[2])
                ],
                "sheenRoughnessFactor": mat.sheen_roughness.clamp(0.0, 1.0)
            }),
        );
    }
    let iridescence = mat.iridescence.clamp(0.0, 1.0);
    if iridescence > 1e-4 {
        used_extensions.insert("KHR_materials_iridescence");
        mat_exts.insert(
            "KHR_materials_iridescence".into(),
            serde_json::json!({ "iridescenceFactor": iridescence }),
        );
    }
    let anisotropy = mat.anisotropy.clamp(0.0, 1.0);
    if anisotropy > 1e-4 {
        used_extensions.insert("KHR_materials_anisotropy");
        mat_exts.insert(
            "KHR_materials_anisotropy".into(),
            serde_json::json!({ "anisotropyStrength": anisotropy }),
        );
    }
    if let Some(mt) = &mat.mtoon {
        used_extensions.insert("VRMC_materials_mtoon");
        let lin = |c: [f32; 3]| {
            [
                srgb_to_linear(c[0]),
                srgb_to_linear(c[1]),
                srgb_to_linear(c[2]),
            ]
        };
        mat_exts.insert(
            "VRMC_materials_mtoon".into(),
            serde_json::json!({
                "baseColorFactor": srgb_rgba_to_linear(mat.color),
                "shadeColorFactor": lin(mt.shade_color),
                "outlineWidthFactor": mt.outline_width.max(0.0),
                "outlineColorFactor": lin(mt.outline_color)
            }),
        );
    }
    if mat_exts.is_empty() {
        None
    } else {
        Some(serde_json::Value::Object(mat_exts))
    }
}

fn gltf_material_dedup_key(mat: &Material) -> String {
    format!(
        "{}:{:?}:{}:{}:{:?}:{}:{}:{}:{}:{}:{}:{:?}:{}:{}:{}:{}:{:?}",
        mat.name,
        mat.color,
        mat.metallic,
        mat.roughness,
        mat.emissive,
        mat.emissive_strength,
        mat.transmission,
        mat.ior,
        mat.double_sided,
        mat.clearcoat,
        mat.clearcoat_roughness,
        mat.sheen_color,
        mat.sheen_roughness,
        mat.sheen,
        mat.iridescence,
        mat.anisotropy,
        mat.mtoon,
    )
}

/// Compute deterministic triplanar box UV coordinates for vertex `p` on a face with normal `n`.
#[inline]
fn triplanar_uv(p: Vec3, n: Vec3) -> [f32; 2] {
    let ax = n.x.abs();
    let ay = n.y.abs();
    let az = n.z.abs();
    if az >= ax && az >= ay {
        [p.x as f32, p.y as f32]
    } else if ax >= ay {
        [p.y as f32, p.z as f32]
    } else {
        [p.x as f32, p.z as f32]
    }
}

#[inline]
fn normalize_f32_unit(n: [f32; 3], fallback: [f32; 3], yup: bool) -> [f32; 3] {
    if n[0].is_finite() && n[1].is_finite() && n[2].is_finite() {
        let l2 = (n[0] as f64) * (n[0] as f64)
            + (n[1] as f64) * (n[1] as f64)
            + (n[2] as f64) * (n[2] as f64);
        if l2 > 1e-12 {
            let inv = 1.0 / l2.sqrt();
            return [
                (n[0] as f64 * inv) as f32,
                (n[1] as f64 * inv) as f32,
                (n[2] as f64 * inv) as f32,
            ];
        }
    }
    if fallback[0].is_finite() && fallback[1].is_finite() && fallback[2].is_finite() {
        let l2 = (fallback[0] as f64) * (fallback[0] as f64)
            + (fallback[1] as f64) * (fallback[1] as f64)
            + (fallback[2] as f64) * (fallback[2] as f64);
        if l2 > 1e-12 {
            let inv = 1.0 / l2.sqrt();
            return [
                (fallback[0] as f64 * inv) as f32,
                (fallback[1] as f64 * inv) as f32,
                (fallback[2] as f64 * inv) as f32,
            ];
        }
    }
    if yup {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    }
}

struct PackedGlbPrim {
    gid: usize,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    /// Extra named UV layers parallel to uvs (audit F20), exported
    /// as TEXCOORD_1.. in order.
    uv_layers: Vec<Vec<[f32; 2]>>,
    uv_layer_names: Vec<String>,
    colors: Vec<[u16; 4]>,
    extra_color_layers: Vec<(String, Vec<[u16; 4]>)>,
    tangents: Vec<[f32; 4]>,
    joints_0: Vec<[u16; 4]>,
    weights_0: Vec<[f32; 4]>,
    morph_targets: Vec<(String, Vec<[f32; 3]>)>,
    custom_floats: Vec<(String, Vec<f32>)>,
    custom_vec3s: Vec<(String, Vec<[f32; 3]>)>,
    indices: Vec<u32>,
    bmin: [f32; 3],
    bmax: [f32; 3],
}

/// Build per-material-group compacted, unconditionally welded triangle primitives with
/// strictly unit-length normals for compact, engine-clean glTF 2.0 export.
/// Positions are scaled by `scale` (`unit.meters_per_unit()`) to glTF metres.
fn pack_glb_primitives(mesh: &PolyMesh, yup: bool, scale: f64) -> Vec<PackedGlbPrim> {
    use std::collections::HashMap;
    let pos_quant = 1e6 / scale.clamp(1e-12, 1.0);
    let conv = |p: Vec3| -> [f32; 3] {
        if yup {
            [p.x as f32, p.z as f32, (-p.y) as f32]
        } else {
            p.to_f32_array()
        }
    };

    let has_mats = !mesh.materials.is_empty();
    let num_groups = if has_mats { mesh.materials.len() } else { 1 };
    let mut group_has_uvs = vec![false; num_groups];
    let mut group_has_colors = vec![false; num_groups];
    for f in &mesh.faces {
        let gid = if has_mats {
            (f.mat_id as usize).min(num_groups - 1)
        } else {
            0
        };
        if !f.uvs.is_empty() && f.uvs.len() == f.verts.len() {
            group_has_uvs[gid] = true;
        }
        if !f.colors.is_empty() && f.colors.len() == f.verts.len() {
            group_has_colors[gid] = true;
        }
    }
    let corner_normals = mesh.compute_corner_normals();

    // Audit F20 residual: named UV layers beyond the active layer
    // export as TEXCOORD_1.. (glTF has no layer names). Only fully
    // aligned layers qualify; a layer mirroring Face::uvs exactly is
    // skipped (it would duplicate TEXCOORD_0).
    let active_name = mesh.active_uv_layer.as_deref();
    let extra_layer_pairs: Vec<(String, &Vec<Vec<[f32; 2]>>)> = mesh
        .uv_layers
        .iter()
        .filter(|(name, rows)| {
            Some(name.as_str()) != active_name
                && rows.len() == mesh.faces.len()
                && rows
                    .iter()
                    .zip(mesh.faces.iter())
                    .all(|(row, f)| row.len() == f.verts.len())
                && !rows
                    .iter()
                    .zip(mesh.faces.iter())
                    .all(|(row, f)| row == &f.uvs)
        })
        .map(|(n, rows)| (n.clone(), rows))
        .collect();
    let extra_layer_names: Vec<String> = extra_layer_pairs.iter().map(|(n, _)| n.clone()).collect();
    let extra_layers: Vec<&Vec<Vec<[f32; 2]>>> = extra_layer_pairs.iter().map(|(_, r)| *r).collect();

    let active_col_name = mesh.active_color_layer.as_deref();
    let extra_col_pairs: Vec<(String, &Vec<Vec<[f32; 4]>>)> = mesh
        .color_layers
        .iter()
        .filter(|(name, rows)| {
            Some(name.as_str()) != active_col_name
                && rows.len() == mesh.faces.len()
                && rows
                    .iter()
                    .zip(mesh.faces.iter())
                    .all(|(row, f)| row.len() == f.verts.len())
        })
        .map(|(n, rows)| (n.clone(), rows))
        .collect();

    use crate::core::model::attributes::{AttributeDomain, AttributeStorage};
    let conv_vec = |p: Vec3| -> [f32; 3] {
        if yup {
            [p.x as f32, p.z as f32, (-p.y) as f32]
        } else {
            [p.x as f32, p.y as f32, p.z as f32]
        }
    };
    let src_tangents: Option<Vec<[f32; 4]>> = mesh.named_attributes.get("tangent").and_then(|a| {
        if a.domain != AttributeDomain::Point {
            return None;
        }
        match &a.storage {
            AttributeStorage::Quaternion(q) if q.len() == mesh.verts.len() => Some(
                q.iter()
                    .map(|&[w, x, y, z]| {
                        let t = conv_vec(Vec3::new(x, y, z));
                        [t[0], t[1], t[2], w as f32]
                    })
                    .collect(),
            ),
            AttributeStorage::Float3(v) if v.len() == mesh.verts.len() => Some(
                v.iter()
                    .map(|&vec| {
                        let t = conv_vec(vec);
                        [t[0], t[1], t[2], 1.0]
                    })
                    .collect(),
            ),
            _ => None,
        }
    });
    let src_joints: Option<Vec<[u16; 4]>> = mesh.named_attributes.get("gltf_joints_0").and_then(|a| {
        if a.domain != AttributeDomain::Point {
            return None;
        }
        if let AttributeStorage::Quaternion(q) = &a.storage {
            if q.len() == mesh.verts.len() {
                return Some(
                    q.iter()
                        .map(|&[a, b, c, d]| [a as u16, b as u16, c as u16, d as u16])
                        .collect(),
                );
            }
        }
        None
    });
    let src_weights: Option<Vec<[f32; 4]>> = mesh.named_attributes.get("gltf_weights_0").and_then(|a| {
        if a.domain != AttributeDomain::Point {
            return None;
        }
        if let AttributeStorage::Quaternion(q) = &a.storage {
            if q.len() == mesh.verts.len() {
                return Some(
                    q.iter()
                        .map(|&[a, b, c, d]| [a as f32, b as f32, c as f32, d as f32])
                        .collect(),
                );
            }
        }
        None
    });
    let mut src_morphs: Vec<(String, Vec<[f32; 3]>)> = Vec::new();
    let mut src_custom_floats: Vec<(String, Vec<f32>)> = Vec::new();
    let mut src_custom_vec3s: Vec<(String, Vec<[f32; 3]>)> = Vec::new();
    for (aname, attr) in mesh.named_attributes.iter() {
        if attr.domain != AttributeDomain::Point {
            continue;
        }
        if aname.starts_with("morph_target_") {
            if let AttributeStorage::Float3(v) = &attr.storage {
                if v.len() == mesh.verts.len() {
                    src_morphs.push((
                        aname.clone(),
                        v.iter().map(|&d| conv_vec(d * scale)).collect(),
                    ));
                }
            }
            continue;
        }
        if matches!(aname.as_str(), "tangent" | "gltf_joints_0" | "gltf_weights_0" | "uv_layer_names") {
            continue;
        }
        match &attr.storage {
            AttributeStorage::Float(v) if v.len() == mesh.verts.len() => {
                let gltf_name = if aname.starts_with('_') {
                    aname.clone()
                } else {
                    format!("_{aname}")
                };
                src_custom_floats.push((gltf_name, v.iter().map(|&x| x as f32).collect()));
            }
            AttributeStorage::Float3(v) if v.len() == mesh.verts.len() => {
                let gltf_name = if aname.starts_with('_') {
                    aname.clone()
                } else {
                    format!("_{aname}")
                };
                src_custom_vec3s.push((gltf_name, v.iter().map(|&d| conv_vec(d)).collect()));
            }
            _ => {}
        }
    }

    type WeldKey = ([i64; 3], [i64; 3], [u32; 2], [u16; 4], Vec<u32>);
    struct GroupBuilder {
        positions: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>,
        uv_layers: Vec<Vec<[f32; 2]>>,
        colors: Vec<[u16; 4]>,
        extra_color_layers: Vec<(String, Vec<[u16; 4]>)>,
        tangents: Vec<[f32; 4]>,
        joints_0: Vec<[u16; 4]>,
        weights_0: Vec<[f32; 4]>,
        morph_targets: Vec<(String, Vec<[f32; 3]>)>,
        custom_floats: Vec<(String, Vec<f32>)>,
        custom_vec3s: Vec<(String, Vec<[f32; 3]>)>,
        indices: Vec<u32>,
        bmin: [f32; 3],
        bmax: [f32; 3],
        cache: HashMap<WeldKey, u32>,
    }

    let mut groups: Vec<GroupBuilder> = (0..num_groups)
        .map(|_| GroupBuilder {
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            uv_layers: vec![Vec::new(); extra_layers.len()],
            colors: Vec::new(),
            extra_color_layers: extra_col_pairs
                .iter()
                .map(|(n, _)| (n.clone(), Vec::new()))
                .collect(),
            tangents: Vec::new(),
            joints_0: Vec::new(),
            weights_0: Vec::new(),
            morph_targets: src_morphs.iter().map(|(n, _)| (n.clone(), Vec::new())).collect(),
            custom_floats: src_custom_floats
                .iter()
                .map(|(n, _)| (n.clone(), Vec::new()))
                .collect(),
            custom_vec3s: src_custom_vec3s
                .iter()
                .map(|(n, _)| (n.clone(), Vec::new()))
                .collect(),
            indices: Vec::new(),
            bmin: [f32::INFINITY; 3],
            bmax: [f32::NEG_INFINITY; 3],
            cache: HashMap::new(),
        })
        .collect();

    for (fi, f) in mesh.faces.iter().enumerate() {
        let raw_n = mesh.face_normal(fi);
        let gid = if has_mats {
            (f.mat_id as usize).min(num_groups - 1)
        } else {
            0
        };
        let emit_group_uvs = group_has_uvs[gid];
        let emit_group_colors = group_has_colors[gid];
        let grp = &mut groups[gid];
        let has_face_uvs = f.uvs.len() == f.verts.len();
        let has_face_colors = f.colors.len() == f.verts.len();
        let cn = &corner_normals[fi];

        for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
            let va = mesh.verts[f.verts[ca]];
            let vb = mesh.verts[f.verts[cb]];
            let vc = mesh.verts[f.verts[cc]];
            let tri_n = (vb - va).cross(vc - va).normalized();
            let fallback_n = if tri_n.len_sq() > 1e-18 {
                conv(tri_n)
            } else {
                conv(raw_n)
            };
            let proj_n = if raw_n.len_sq() > 1e-18 {
                raw_n
            } else if tri_n.len_sq() > 1e-18 {
                tri_n
            } else {
                cn[ca]
            };

            let mut tri_idx = [0u32; 3];
            for (slot, ci) in [ca, cb, cc].into_iter().enumerate() {
                let vi = f.verts[ci];
                let v = mesh.verts[vi] * scale;
                let p = conv(v);
                let n = normalize_f32_unit(conv(cn[ci]), fallback_n, yup);
                let uv_opt = if emit_group_uvs {
                    let uv = if has_face_uvs {
                        let u = f.uvs[ci];
                        [
                            if u[0].is_finite() { u[0] } else { 0.0 },
                            if u[1].is_finite() { u[1] } else { 0.0 },
                        ]
                    } else {
                        triplanar_uv(v, proj_n)
                    };
                    // glTF's V axis points down; Sculta's unwrap is V-up, so flip it here
                    // (without this every UV triangle arrives mirrored in Blender and other glTF tools).
                    Some([uv[0], 1.0 - uv[1]])
                } else {
                    None
                };
                let col_opt = if emit_group_colors {
                    let rgba = if has_face_colors {
                        let c = f.colors[ci];
                        srgb_rgba_to_linear([
                            if c[0].is_finite() { c[0] } else { 1.0 },
                            if c[1].is_finite() { c[1] } else { 1.0 },
                            if c[2].is_finite() { c[2] } else { 1.0 },
                            if c[3].is_finite() { c[3] } else { 1.0 },
                        ])
                    } else {
                        [1.0, 1.0, 1.0, 1.0]
                    };
                    let q = |x: f32| -> u16 { (x.clamp(0.0, 1.0) * 65535.0).round() as u16 };
                    Some([q(rgba[0]), q(rgba[1]), q(rgba[2]), q(rgba[3])])
                } else {
                    None
                };
                let uv_bits = |x: f32| -> u32 {
                    if x == 0.0 {
                        0
                    } else {
                        x.to_bits()
                    }
                };
                let extra_opts: Vec<Option<[f32; 2]>> = if emit_group_uvs {
                    extra_layers
                        .iter()
                        .map(|rows| {
                            let u = rows[fi][ci];
                            Some([
                                if u[0].is_finite() { u[0] } else { 0.0 },
                                1.0 - if u[1].is_finite() { u[1] } else { 0.0 },
                            ])
                        })
                        .collect()
                } else {
                    vec![None; extra_layers.len()]
                };
                let mut extra_key: Vec<u32> = Vec::with_capacity(extra_opts.len() * 2);
                for eo in &extra_opts {
                    match eo {
                        Some(uv) => {
                            extra_key.push(uv_bits(uv[0]));
                            extra_key.push(uv_bits(uv[1]));
                        }
                        None => {
                            extra_key.push(0);
                            extra_key.push(0);
                        }
                    }
                }
                let uv_key = match uv_opt {
                    Some(uv) => [uv_bits(uv[0]), uv_bits(uv[1])],
                    None => [0, 0],
                };
                let col_key = col_opt.unwrap_or([0, 0, 0, 0]);
                let key = (
                    [
                        (p[0] as f64 * pos_quant).round() as i64,
                        (p[1] as f64 * pos_quant).round() as i64,
                        (p[2] as f64 * pos_quant).round() as i64,
                    ],
                    [
                        (n[0] as f64 * 1e4).round() as i64,
                        (n[1] as f64 * 1e4).round() as i64,
                        (n[2] as f64 * 1e4).round() as i64,
                    ],
                    uv_key,
                    col_key,
                    extra_key,
                );
                let idx = *grp.cache.entry(key).or_insert_with(|| {
                    let id = grp.positions.len() as u32;
                    for (k, &coord) in p.iter().enumerate() {
                        grp.bmin[k] = grp.bmin[k].min(coord);
                        grp.bmax[k] = grp.bmax[k].max(coord);
                    }
                    grp.positions.push(p);
                    grp.normals.push(n);
                    if let Some(uv) = uv_opt {
                        grp.uvs.push(uv);
                    }
                    for (li, eo) in extra_opts.iter().enumerate() {
                        if let Some(uv) = eo {
                            grp.uv_layers[li].push(*uv);
                        }
                    }
                    if let Some(col) = col_opt {
                        grp.colors.push(col);
                    }
                    let q16 = |x: f32| -> u16 { (x.clamp(0.0, 1.0) * 65535.0).round() as u16 };
                    for (cli, (_, rows)) in extra_col_pairs.iter().enumerate() {
                        let c = rows[fi][ci];
                        let rgba = srgb_rgba_to_linear([
                            if c[0].is_finite() { c[0] } else { 1.0 },
                            if c[1].is_finite() { c[1] } else { 1.0 },
                            if c[2].is_finite() { c[2] } else { 1.0 },
                            if c[3].is_finite() { c[3] } else { 1.0 },
                        ]);
                        grp.extra_color_layers[cli].1.push([q16(rgba[0]), q16(rgba[1]), q16(rgba[2]), q16(rgba[3])]);
                    }
                    if let Some(ref ts) = src_tangents {
                        grp.tangents.push(ts[vi]);
                    }
                    if let Some(ref js) = src_joints {
                        grp.joints_0.push(js[vi]);
                    }
                    if let Some(ref ws) = src_weights {
                        grp.weights_0.push(ws[vi]);
                    }
                    for (mi, (_, deltas)) in src_morphs.iter().enumerate() {
                        grp.morph_targets[mi].1.push(deltas[vi]);
                    }
                    for (fi_a, (_, vals)) in src_custom_floats.iter().enumerate() {
                        grp.custom_floats[fi_a].1.push(vals[vi]);
                    }
                    for (vi_a, (_, vals)) in src_custom_vec3s.iter().enumerate() {
                        grp.custom_vec3s[vi_a].1.push(vals[vi]);
                    }
                    id
                });
                tri_idx[slot] = idx;
            }
            if tri_idx[0] != tri_idx[1] && tri_idx[1] != tri_idx[2] && tri_idx[2] != tri_idx[0] {
                grp.indices.extend_from_slice(&tri_idx);
            }
        }
    }

    groups
        .into_iter()
        .enumerate()
        .filter(|(_, g)| !g.indices.is_empty() && !g.positions.is_empty())
        .map(|(gid, g)| PackedGlbPrim {
            gid,
            positions: g.positions,
            normals: g.normals,
            uvs: g.uvs,
            uv_layers: g.uv_layers,
            uv_layer_names: extra_layer_names.clone(),
            colors: g.colors,
            extra_color_layers: g.extra_color_layers,
            tangents: g.tangents,
            joints_0: g.joints_0,
            weights_0: g.weights_0,
            morph_targets: g.morph_targets,
            custom_floats: g.custom_floats,
            custom_vec3s: g.custom_vec3s,
            indices: g.indices,
            bmin: g.bmin,
            bmax: g.bmax,
        })
        .collect()
}

/// Serialize a PolyMesh to binary glTF 2.0 (.glb) bytes in memory (zero disk I/O),
/// treating model coordinates as metres.
pub fn write_glb_bytes(mesh: &PolyMesh, yup: bool) -> Result<Vec<u8>, String> {
    write_glb_bytes_with_unit(mesh, yup, Unit::Meter)
}

/// Serialize a PolyMesh to binary glTF 2.0 (.glb) bytes. glTF positions are defined in metres,
/// so vertex positions are scaled from `unit` to metres (normals are unaffected).
pub fn write_glb_bytes_with_unit(
    mesh: &PolyMesh,
    yup: bool,
    unit: Unit,
) -> Result<Vec<u8>, String> {
    write_named_glb_bytes(mesh, yup, unit, "sculta_mesh")
}

pub(crate) fn write_named_glb_bytes(
    mesh: &PolyMesh,
    yup: bool,
    unit: Unit,
    name: &str,
) -> Result<Vec<u8>, String> {
    let has_mats = !mesh.materials.is_empty();
    let prims = pack_glb_primitives(mesh, yup, unit.meters_per_unit());
    if prims.is_empty() {
        return Err("cannot export empty mesh to GLB".into());
    }

    let est_bytes: usize = prims
        .iter()
        .map(|p| {
            p.positions.len() * if p.uvs.is_empty() { 24 } else { 32 } + p.indices.len() * 4 + 16
        })
        .sum();
    let mut bin = Vec::with_capacity(est_bytes);
    let mut bviews_json = String::new();
    let mut accs_json = String::new();
    let mut prims_json = String::new();
    let mut bv_idx = 0usize;
    let mut acc_idx = 0usize;

    for (k, p) in prims.iter().enumerate() {
        while (bin.len() & 3) != 0 {
            bin.push(0);
        }
        let pos_off = bin.len();
        for v in &p.positions {
            bin.extend_from_slice(&v[0].to_le_bytes());
            bin.extend_from_slice(&v[1].to_le_bytes());
            bin.extend_from_slice(&v[2].to_le_bytes());
        }
        let pos_blen = p.positions.len() * 12;

        let nrm_off = bin.len();
        for n in &p.normals {
            bin.extend_from_slice(&n[0].to_le_bytes());
            bin.extend_from_slice(&n[1].to_le_bytes());
            bin.extend_from_slice(&n[2].to_le_bytes());
        }
        let nrm_blen = p.normals.len() * 12;

        let has_uvs = !p.uvs.is_empty();
        let uv_slice = if has_uvs {
            let uv_off = bin.len();
            for uv in &p.uvs {
                bin.extend_from_slice(&uv[0].to_le_bytes());
                bin.extend_from_slice(&uv[1].to_le_bytes());
            }
            Some((uv_off, p.uvs.len() * 8))
        } else {
            None
        };

        // Audit F20: extra UV layers as TEXCOORD_1.. slices (only
        // when the primitive carries TEXCOORD_0 data).
        let mut extra_slices: Vec<(usize, usize)> = Vec::new();
        if has_uvs {
            for layer in &p.uv_layers {
                let off = bin.len();
                for uv in layer.iter() {
                    bin.extend_from_slice(&uv[0].to_le_bytes());
                    bin.extend_from_slice(&uv[1].to_le_bytes());
                }
                extra_slices.push((off, layer.len() * 8));
            }
        }

        let col_slice = if !p.colors.is_empty() {
            let col_off = bin.len();
            for col in &p.colors {
                for &ch in col {
                    bin.extend_from_slice(&ch.to_le_bytes());
                }
            }
            Some((col_off, p.colors.len() * 8))
        } else {
            None
        };

        let idx_off = bin.len();
        let use_u16 = p.positions.len() < u16::MAX as usize;
        let (idx_ctype, idx_blen) = if use_u16 {
            for &ix in &p.indices {
                bin.extend_from_slice(&(ix as u16).to_le_bytes());
            }
            (5123u32, p.indices.len() * 2)
        } else {
            for &ix in &p.indices {
                bin.extend_from_slice(&ix.to_le_bytes());
            }
            (5125u32, p.indices.len() * 4)
        };
        while (bin.len() & 3) != 0 {
            bin.push(0);
        }

        if k > 0 {
            bviews_json.push(',');
            accs_json.push(',');
            prims_json.push(',');
        }
        let pos_bv = bv_idx;
        let pos_acc = acc_idx;
        let nrm_bv = bv_idx + 1;
        let nrm_acc = acc_idx + 1;
        bv_idx += 2;
        acc_idx += 2;

        bviews_json.push_str(&format!(
            r#"{{"buffer":0,"byteOffset":{pos_off},"byteLength":{pos_blen},"target":34962}},{{"buffer":0,"byteOffset":{nrm_off},"byteLength":{nrm_blen},"target":34962}}"#
        ));
        accs_json.push_str(&format!(
            r#"{{"bufferView":{pos_bv},"componentType":5126,"count":{},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},{{"bufferView":{nrm_bv},"componentType":5126,"count":{},"type":"VEC3"}}"#,
            p.positions.len(),
            p.bmin[0], p.bmin[1], p.bmin[2],
            p.bmax[0], p.bmax[1], p.bmax[2],
            p.normals.len(),
        ));

        let uv_acc_opt = if let Some((uv_off, uv_blen)) = uv_slice {
            let uv_bv = bv_idx;
            let uv_acc = acc_idx;
            bv_idx += 1;
            acc_idx += 1;
            bviews_json.push_str(&format!(
                r#",{{"buffer":0,"byteOffset":{uv_off},"byteLength":{uv_blen},"target":34962}}"#
            ));
            accs_json.push_str(&format!(
                r#",{{"bufferView":{uv_bv},"componentType":5126,"count":{},"type":"VEC2"}}"#,
                p.uvs.len(),
            ));
            Some(uv_acc)
        } else {
            None
        };

        let mut extra_accs: Vec<usize> = Vec::new();
        for (off, blen) in &extra_slices {
            let ebv = bv_idx;
            let eacc = acc_idx;
            bv_idx += 1;
            acc_idx += 1;
            bviews_json.push_str(&format!(
                r#",{{"buffer":0,"byteOffset":{off},"byteLength":{blen},"target":34962}}"#
            ));
            accs_json.push_str(&format!(
                r#",{{"bufferView":{ebv},"componentType":5126,"count":{},"type":"VEC2"}}"#,
                p.uvs.len(),
            ));
            extra_accs.push(eacc);
        }

        let col_acc_opt = if let Some((col_off, col_blen)) = col_slice {
            let col_bv = bv_idx;
            let col_acc = acc_idx;
            bv_idx += 1;
            acc_idx += 1;
            bviews_json.push_str(&format!(
                r#",{{"buffer":0,"byteOffset":{col_off},"byteLength":{col_blen},"target":34962}}"#
            ));
            accs_json.push_str(&format!(
                r#",{{"bufferView":{col_bv},"componentType":5123,"normalized":true,"count":{},"type":"VEC4"}}"#,
                p.colors.len(),
            ));
            Some(col_acc)
        } else {
            None
        };

        let mut extra_col_accs: Vec<usize> = Vec::new();
        for (_, cols) in &p.extra_color_layers {
            let off = bin.len();
            for c in cols {
                for &ch in c {
                    bin.extend_from_slice(&ch.to_le_bytes());
                }
            }
            let bv = bv_idx;
            let acc = acc_idx;
            bv_idx += 1;
            acc_idx += 1;
            bviews_json.push_str(&format!(
                r#",{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                cols.len() * 8
            ));
            accs_json.push_str(&format!(
                r#",{{"bufferView":{bv},"componentType":5123,"normalized":true,"count":{},"type":"VEC4"}}"#,
                cols.len()
            ));
            extra_col_accs.push(acc);
        }

        let tangent_acc_opt = if p.tangents.len() == p.positions.len() && !p.tangents.is_empty() {
            let off = bin.len();
            for t in &p.tangents {
                for c in t {
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
            let bv = bv_idx;
            let acc = acc_idx;
            bv_idx += 1;
            acc_idx += 1;
            bviews_json.push_str(&format!(
                r#",{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                p.tangents.len() * 16
            ));
            accs_json.push_str(&format!(
                r#",{{"bufferView":{bv},"componentType":5126,"count":{},"type":"VEC4"}}"#,
                p.tangents.len()
            ));
            Some(acc)
        } else {
            None
        };

        let joints_acc_opt = if p.joints_0.len() == p.positions.len() && !p.joints_0.is_empty() {
            let off = bin.len();
            for j in &p.joints_0 {
                for c in j {
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
            let bv = bv_idx;
            let acc = acc_idx;
            bv_idx += 1;
            acc_idx += 1;
            bviews_json.push_str(&format!(
                r#",{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                p.joints_0.len() * 8
            ));
            accs_json.push_str(&format!(
                r#",{{"bufferView":{bv},"componentType":5123,"count":{},"type":"VEC4"}}"#,
                p.joints_0.len()
            ));
            Some(acc)
        } else {
            None
        };

        let weights_acc_opt = if p.weights_0.len() == p.positions.len() && !p.weights_0.is_empty() {
            let off = bin.len();
            for w in &p.weights_0 {
                for c in w {
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
            let bv = bv_idx;
            let acc = acc_idx;
            bv_idx += 1;
            acc_idx += 1;
            bviews_json.push_str(&format!(
                r#",{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                p.weights_0.len() * 16
            ));
            accs_json.push_str(&format!(
                r#",{{"bufferView":{bv},"componentType":5126,"count":{},"type":"VEC4"}}"#,
                p.weights_0.len()
            ));
            Some(acc)
        } else {
            None
        };

        let mut morph_accs: Vec<usize> = Vec::new();
        for (_, deltas) in &p.morph_targets {
            let off = bin.len();
            let (mut dmin, mut dmax) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
            for d in deltas {
                for k in 0..3 {
                    dmin[k] = dmin[k].min(d[k]);
                    dmax[k] = dmax[k].max(d[k]);
                    bin.extend_from_slice(&d[k].to_le_bytes());
                }
            }
            let bv = bv_idx;
            let acc = acc_idx;
            bv_idx += 1;
            acc_idx += 1;
            bviews_json.push_str(&format!(
                r#",{{"buffer":0,"byteOffset":{off},"byteLength":{}}}"#,
                deltas.len() * 12
            ));
            accs_json.push_str(&format!(
                r#",{{"bufferView":{bv},"componentType":5126,"count":{},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
                deltas.len(),
                dmin[0], dmin[1], dmin[2],
                dmax[0], dmax[1], dmax[2],
            ));
            morph_accs.push(acc);
        }

        let mut custom_scalar_accs: Vec<(String, usize)> = Vec::new();
        for (cname, vals) in &p.custom_floats {
            let off = bin.len();
            for v in vals {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            let bv = bv_idx;
            let acc = acc_idx;
            bv_idx += 1;
            acc_idx += 1;
            bviews_json.push_str(&format!(
                r#",{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                vals.len() * 4
            ));
            accs_json.push_str(&format!(
                r#",{{"bufferView":{bv},"componentType":5126,"count":{},"type":"SCALAR"}}"#,
                vals.len()
            ));
            custom_scalar_accs.push((cname.clone(), acc));
        }

        let mut custom_vec3_accs: Vec<(String, usize)> = Vec::new();
        for (cname, vals) in &p.custom_vec3s {
            let off = bin.len();
            for v in vals {
                for c in v {
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
            let bv = bv_idx;
            let acc = acc_idx;
            bv_idx += 1;
            acc_idx += 1;
            bviews_json.push_str(&format!(
                r#",{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                vals.len() * 12
            ));
            accs_json.push_str(&format!(
                r#",{{"bufferView":{bv},"componentType":5126,"count":{},"type":"VEC3"}}"#,
                vals.len()
            ));
            custom_vec3_accs.push((cname.clone(), acc));
        }

        let idx_bv = bv_idx;
        let idx_acc = acc_idx;
        bv_idx += 1;
        acc_idx += 1;
        bviews_json.push_str(&format!(
            r#",{{"buffer":0,"byteOffset":{idx_off},"byteLength":{idx_blen},"target":34963}}"#
        ));
        accs_json.push_str(&format!(
            r#",{{"bufferView":{idx_bv},"componentType":{idx_ctype},"count":{},"type":"SCALAR"}}"#,
            p.indices.len(),
        ));

        let mut attrs = format!(r#"{{"POSITION":{pos_acc},"NORMAL":{nrm_acc}"#);
        if let Some(uv_acc) = uv_acc_opt {
            attrs.push_str(&format!(r#","TEXCOORD_0":{uv_acc}"#));
        }
        for (li, eacc) in extra_accs.iter().enumerate() {
            attrs.push_str(&format!(r#","TEXCOORD_{}":{eacc}"#, li + 1));
        }
        let mut color_idx = 0usize;
        if let Some(col_acc) = col_acc_opt {
            attrs.push_str(&format!(r#","COLOR_0":{col_acc}"#));
            color_idx = 1;
        }
        for eca in extra_col_accs {
            attrs.push_str(&format!(r#","COLOR_{color_idx}":{eca}"#));
            color_idx += 1;
        }
        if let Some(tacc) = tangent_acc_opt {
            attrs.push_str(&format!(r#","TANGENT":{tacc}"#));
        }
        if let Some(jacc) = joints_acc_opt {
            attrs.push_str(&format!(r#","JOINTS_0":{jacc}"#));
        }
        if let Some(wacc) = weights_acc_opt {
            attrs.push_str(&format!(r#","WEIGHTS_0":{wacc}"#));
        }
        for (cname, cacc) in &custom_scalar_accs {
            attrs.push_str(&format!(r#",{}:{}"#, serde_json::json!(cname), cacc));
        }
        for (cname, cacc) in &custom_vec3_accs {
            attrs.push_str(&format!(r#",{}:{}"#, serde_json::json!(cname), cacc));
        }
        attrs.push('}');
        let targets_json = if morph_accs.is_empty() {
            String::new()
        } else {
            let entries: Vec<String> = morph_accs
                .iter()
                .map(|acc| format!(r#"{{"POSITION":{acc}}}"#))
                .collect();
            format!(r#","targets":[{}]"#, entries.join(","))
        };
        let prim_extras = if !p.uv_layer_names.is_empty() {
            format!(
                r#","extras":{{"aetheria_uv_names":{}}}"#,
                serde_json::json!(p.uv_layer_names)
            )
        } else {
            String::new()
        };
        if has_mats {
            prims_json.push_str(&format!(
                r#"{{"attributes":{attrs},"indices":{idx_acc},"material":{},"mode":4{targets_json}{prim_extras}}}"#,
                p.gid
            ));
        } else {
            prims_json.push_str(&format!(
                r#"{{"attributes":{attrs},"indices":{idx_acc},"mode":4{targets_json}{prim_extras}}}"#,
            ));
        }
    }

    let mut used_extensions: BTreeSet<&'static str> = BTreeSet::new();
    let mats_json = if has_mats {
        let mats: Vec<serde_json::Value> = mesh
            .materials
            .iter()
            .map(|mat| build_gltf_material(mat, &mut used_extensions))
            .collect();
        format!(r#","materials":{}"#, serde_json::Value::Array(mats))
    } else {
        String::new()
    };
    let exts_json = if used_extensions.is_empty() {
        String::new()
    } else {
        let list: Vec<&str> = used_extensions.into_iter().collect();
        format!(r#","extensionsUsed":{}"#, serde_json::json!(list))
    };

    let yup_flag = if yup { "true" } else { "false" };
    let name_json = serde_json::json!(name);
    let mut json_bytes = format!(
        r#"{{"asset":{{"version":"2.0","generator":"sculta-core 0.4","extras":{{"sculta_yup":{}}}}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":{name_json}}}],"meshes":[{{"name":{name_json},"primitives":[{}]}}]{}{},"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        yup_flag,
        prims_json,
        mats_json,
        exts_json,
        bin.len(),
        bviews_json,
        accs_json,
    )
    .into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total_len);
    // GLB Header
    out.extend_from_slice(&0x46546C67u32.to_le_bytes()); // "glTF"
    out.extend_from_slice(&2u32.to_le_bytes()); // version 2
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    // JSON Chunk
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes()); // "JSON"
    out.extend_from_slice(&json_bytes);
    // BIN Chunk
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E4942u32.to_le_bytes()); // "BIN\0"
    out.extend_from_slice(&bin);
    Ok(out)
}

/// Export a multi-object named scene graph to binary glTF 2.0 (`.glb`) with true mesh instancing.
/// Multiple nodes referencing the same `Arc<PolyMesh>` share a single glTF mesh buffer.
pub fn write_scene_glb_bytes(
    nodes: &[(&str, &std::sync::Arc<PolyMesh>, [f64; 3])],
    yup: bool,
) -> Result<Vec<u8>, String> {
    write_scene_glb_bytes_with_unit(nodes, yup, Unit::Meter)
}

/// Multi-node glTF export with positions and node translations scaled from `unit` to metres.
/// Automatically runs O(V) structural/geometric deduplication (`deduplicate_scene_nodes`) so
/// translated, rotated, or scaled copies share a single glTF mesh buffer.
pub fn write_scene_glb_bytes_with_unit(
    nodes: &[(&str, &std::sync::Arc<PolyMesh>, [f64; 3])],
    yup: bool,
    unit: Unit,
) -> Result<Vec<u8>, String> {
    use crate::instancing::{GlbSceneOptions, SceneExportNode, Trs};
    let wrapped: Vec<SceneExportNode<'_>> = nodes
        .iter()
        .map(|&(name, mesh, trans)| SceneExportNode {
            name,
            group: None,
            mesh,
            trs: Trs::from_translation(Vec3::new(trans[0], trans[1], trans[2])),
        })
        .collect();
    let opts = GlbSceneOptions {
        yup,
        ..Default::default()
    };
    write_scene_glb_bytes_with_options(&wrapped, unit, opts)
}

/// Hierarchical multi-node glTF 2.0 export with O(V) structural/geometric deduplication,
/// nested slash-path group nodes, and quantized `int4` packaging policy (`DataInstance`,
/// `EXT_mesh_gpu_instancing`, or spatial-cell GPU instancing).
pub fn write_scene_glb_bytes_with_options(
    nodes: &[crate::instancing::SceneExportNode<'_>],
    unit: Unit,
    opts: crate::instancing::GlbSceneOptions,
) -> Result<Vec<u8>, String> {
    use crate::instancing::{
        choose_scene_pack_strategy, deduplicate_scene_nodes, partition_spatial_cells,
        ClusterPackFeatures, DedupInstance, ScenePackStrategy,
    };
    use std::collections::{BTreeMap, HashMap};

    let k = unit.meters_per_unit();
    if nodes.is_empty() {
        return Err("cannot export empty scene to GLB".into());
    }

    let (prototypes, instances): (Vec<&std::sync::Arc<PolyMesh>>, Vec<DedupInstance<'_>>) =
        if opts.deduplicate {
            let dedup = deduplicate_scene_nodes(nodes);
            (dedup.prototypes, dedup.instances)
        } else {
            let mut protos: Vec<&std::sync::Arc<PolyMesh>> = Vec::new();
            let mut ptr_map: HashMap<usize, usize> = HashMap::new();
            let mut insts: Vec<DedupInstance<'_>> = Vec::with_capacity(nodes.len());
            for n in nodes {
                if n.mesh.faces.is_empty() || n.mesh.verts.is_empty() {
                    continue;
                }
                let ptr = std::sync::Arc::as_ptr(n.mesh) as usize;
                let proto_idx = *ptr_map.entry(ptr).or_insert_with(|| {
                    let id = protos.len();
                    protos.push(n.mesh);
                    id
                });
                insts.push(DedupInstance {
                    name: n.name,
                    group: n.group,
                    proto_idx,
                    trs: n.trs,
                });
            }
            (protos, insts)
        };

    if prototypes.is_empty() || instances.is_empty() {
        return Err("scene had no non-empty meshes to export".into());
    }

    let mut bin: Vec<u8> = Vec::new();
    let mut bviews: Vec<serde_json::Value> = Vec::new();
    let mut accessors: Vec<serde_json::Value> = Vec::new();
    let mut gltf_materials: Vec<serde_json::Value> = Vec::new();
    let mut mat_dedup: HashMap<String, usize> = HashMap::new();
    let mut used_extensions: BTreeSet<&'static str> = BTreeSet::new();
    let mut gltf_meshes: Vec<serde_json::Value> = Vec::new();
    let mut proto_to_gltf_mesh: Vec<Option<usize>> = vec![None; prototypes.len()];

    let mut proto_clusters: Vec<Vec<usize>> = vec![Vec::new(); prototypes.len()];
    for (ii, inst) in instances.iter().enumerate() {
        proto_clusters[inst.proto_idx].push(ii);
    }

    for (pi, arc_mesh) in prototypes.iter().enumerate() {
        let mesh = arc_mesh.as_ref();
        let has_mats = !mesh.materials.is_empty();
        let packed = pack_glb_primitives(mesh, opts.yup, k);
        if packed.is_empty() {
            continue;
        }

        let mut prims: Vec<serde_json::Value> = Vec::with_capacity(packed.len());
        for p in &packed {
            while (bin.len() & 3) != 0 {
                bin.push(0);
            }
            let pos_off = bin.len();
            for v in &p.positions {
                for c in v {
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
            let pos_bv = bviews.len();
            bviews.push(serde_json::json!({"buffer":0,"byteOffset":pos_off,"byteLength":p.positions.len()*12,"target":34962}));
            let pos_acc = accessors.len();
            accessors.push(serde_json::json!({"bufferView":pos_bv,"componentType":5126,"count":p.positions.len(),"type":"VEC3","min":p.bmin,"max":p.bmax}));

            let nrm_off = bin.len();
            for n in &p.normals {
                for c in n {
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
            let nrm_bv = bviews.len();
            bviews.push(serde_json::json!({"buffer":0,"byteOffset":nrm_off,"byteLength":p.normals.len()*12,"target":34962}));
            let nrm_acc = accessors.len();
            accessors.push(serde_json::json!({"bufferView":nrm_bv,"componentType":5126,"count":p.normals.len(),"type":"VEC3"}));

            let mut attrs = serde_json::json!({"POSITION": pos_acc, "NORMAL": nrm_acc});
            if !p.uvs.is_empty() {
                let uv_off = bin.len();
                for uv in &p.uvs {
                    for c in uv {
                        bin.extend_from_slice(&c.to_le_bytes());
                    }
                }
                let uv_bv = bviews.len();
                bviews.push(serde_json::json!({"buffer":0,"byteOffset":uv_off,"byteLength":p.uvs.len()*8,"target":34962}));
                let uv_acc = accessors.len();
                accessors.push(serde_json::json!({"bufferView":uv_bv,"componentType":5126,"count":p.uvs.len(),"type":"VEC2"}));
                attrs["TEXCOORD_0"] = serde_json::json!(uv_acc);
            }
            if !p.colors.is_empty() {
                let col_off = bin.len();
                for col in &p.colors {
                    for &c in col {
                        bin.extend_from_slice(&c.to_le_bytes());
                    }
                }
                let col_bv = bviews.len();
                bviews.push(serde_json::json!({"buffer":0,"byteOffset":col_off,"byteLength":p.colors.len()*8,"target":34962}));
                let col_acc = accessors.len();
                accessors.push(serde_json::json!({"bufferView":col_bv,"componentType":5123,"normalized":true,"count":p.colors.len(),"type":"VEC4"}));
                attrs["COLOR_0"] = serde_json::json!(col_acc);
            }

            let ioff = bin.len();
            let use_u16 = p.positions.len() < u16::MAX as usize;
            let (ictype, iblen) = if use_u16 {
                for &ix in &p.indices {
                    bin.extend_from_slice(&(ix as u16).to_le_bytes());
                }
                (5123u32, p.indices.len() * 2)
            } else {
                for &ix in &p.indices {
                    bin.extend_from_slice(&ix.to_le_bytes());
                }
                (5125u32, p.indices.len() * 4)
            };
            while (bin.len() & 3) != 0 {
                bin.push(0);
            }
            let ibv = bviews.len();
            bviews.push(
                serde_json::json!({"buffer":0,"byteOffset":ioff,"byteLength":iblen,"target":34963}),
            );
            let iacc = accessors.len();
            accessors.push(serde_json::json!({"bufferView":ibv,"componentType":ictype,"count":p.indices.len(),"type":"SCALAR"}));

            let mut prim = serde_json::json!({
                "attributes": attrs,
                "indices": iacc,
                "mode": 4
            });
            if has_mats {
                let mat = &mesh.materials[p.gid];
                let key = gltf_material_dedup_key(mat);
                let mslot = *mat_dedup.entry(key).or_insert_with(|| {
                    let idx = gltf_materials.len();
                    gltf_materials.push(build_gltf_material(mat, &mut used_extensions));
                    idx
                });
                prim["material"] = serde_json::json!(mslot);
            }
            prims.push(prim);
        }

        let mesh_name = proto_clusters[pi]
            .first()
            .map(|&ii| instances[ii].name)
            .unwrap_or("mesh");
        let mid = gltf_meshes.len();
        gltf_meshes.push(serde_json::json!({"name": mesh_name, "primitives": prims}));
        proto_to_gltf_mesh[pi] = Some(mid);
    }

    let mut gltf_nodes: Vec<serde_json::Value> = Vec::new();
    let mut root_node_indices: Vec<usize> = Vec::new();
    let mut group_node_map: HashMap<String, usize> = HashMap::new();
    let mut group_children: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

    let ensure_group = |group_path: &str,
                        gltf_nodes: &mut Vec<serde_json::Value>,
                        root_nodes: &mut Vec<usize>,
                        group_map: &mut HashMap<String, usize>,
                        children_map: &mut BTreeMap<usize, Vec<usize>>|
     -> Option<usize> {
        let mut cur_path = String::new();
        let mut parent_idx: Option<usize> = None;
        for seg in group_path
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !cur_path.is_empty() {
                cur_path.push('/');
            }
            cur_path.push_str(seg);
            let idx = if let Some(&existing) = group_map.get(&cur_path) {
                existing
            } else {
                let id = gltf_nodes.len();
                gltf_nodes.push(serde_json::json!({"name": seg}));
                group_map.insert(cur_path.clone(), id);
                if let Some(pidx) = parent_idx {
                    children_map.entry(pidx).or_default().push(id);
                } else {
                    root_nodes.push(id);
                }
                id
            };
            parent_idx = Some(idx);
        }
        parent_idx
    };

    let push_child_node =
        |node_obj: serde_json::Value,
         group: Option<&str>,
         gltf_nodes: &mut Vec<serde_json::Value>,
         root_nodes: &mut Vec<usize>,
         group_map: &mut HashMap<String, usize>,
         children_map: &mut BTreeMap<usize, Vec<usize>>| {
            let parent = group
                .and_then(|g| ensure_group(g, gltf_nodes, root_nodes, group_map, children_map));
            let node_idx = gltf_nodes.len();
            gltf_nodes.push(node_obj);
            if let Some(pidx) = parent {
                children_map.entry(pidx).or_default().push(node_idx);
            } else {
                root_nodes.push(node_idx);
            }
        };

    let emit_trs_node =
        |name: &str, mesh_idx: usize, trs: crate::instancing::Trs| -> serde_json::Value {
            let mut node_obj = serde_json::json!({"name": name, "mesh": mesh_idx});
            if trs.has_translation() {
                node_obj["translation"] = serde_json::json!([
                    trs.translation[0] as f32,
                    trs.translation[1] as f32,
                    trs.translation[2] as f32
                ]);
            }
            if trs.has_rotation() {
                node_obj["rotation"] = serde_json::json!([
                    trs.rotation[0] as f32,
                    trs.rotation[1] as f32,
                    trs.rotation[2] as f32,
                    trs.rotation[3] as f32
                ]);
            }
            if trs.has_scale() {
                node_obj["scale"] = serde_json::json!([
                    trs.scale[0] as f32,
                    trs.scale[1] as f32,
                    trs.scale[2] as f32
                ]);
            }
            node_obj
        };

    let mut used_gpu_instancing = false;

    let mut proto_strategies: Vec<ScenePackStrategy> =
        vec![ScenePackStrategy::Standalone; prototypes.len()];
    for (pi, idxs) in proto_clusters.iter().enumerate() {
        let Some(_) = proto_to_gltf_mesh[pi] else {
            continue;
        };
        let proto = prototypes[pi];
        let proto_bb = proto.aabb();
        let proto_diag = proto_bb.size().len().max(1e-6);
        let proto_center = (proto_bb.min + proto_bb.max) * 0.5;

        let mut cmin = [f64::INFINITY; 3];
        let mut cmax = [f64::NEG_INFINITY; 3];
        let mut has_rot = false;
        let mut has_nonunif = false;
        let mut group_counts: HashMap<Option<&str>, usize> = HashMap::new();
        for &ii in idxs {
            let inst = &instances[ii];
            let c = inst.trs.apply_point(proto_center);
            cmin[0] = cmin[0].min(c.x);
            cmin[1] = cmin[1].min(c.y);
            cmin[2] = cmin[2].min(c.z);
            cmax[0] = cmax[0].max(c.x);
            cmax[1] = cmax[1].max(c.y);
            cmax[2] = cmax[2].max(c.z);
            has_rot |= inst.trs.has_rotation();
            has_nonunif |= inst.trs.is_nonuniform_scale();
            *group_counts.entry(inst.group).or_insert(0) += 1;
        }
        let spread_diag = ((cmax[0] - cmin[0]).powi(2)
            + (cmax[1] - cmin[1]).powi(2)
            + (cmax[2] - cmin[2]).powi(2))
        .sqrt();
        let max_grp = group_counts.values().copied().max().unwrap_or(0);
        let feats = ClusterPackFeatures {
            instance_count: idxs.len(),
            faces_per_instance: proto.faces.len(),
            verts_per_instance: proto.verts.len(),
            material_count: proto.materials.len().max(1),
            has_uvs: proto.faces.iter().any(|f| !f.uvs.is_empty()),
            has_rotation: has_rot,
            has_nonuniform_scale: has_nonunif,
            spatial_spread_ratio: spread_diag / proto_diag,
            same_group_fraction: if idxs.is_empty() {
                0.0
            } else {
                max_grp as f64 / idxs.len() as f64
            },
            allow_gpu_instancing: opts.gpu_instancing,
            preserve_node_names: opts.preserve_node_names,
        };
        proto_strategies[pi] = choose_scene_pack_strategy(&feats);
    }

    let mut emitted_gpu_proto = vec![false; prototypes.len()];
    for inst in &instances {
        let Some(mesh_idx) = proto_to_gltf_mesh[inst.proto_idx] else {
            continue;
        };
        let strat = proto_strategies[inst.proto_idx];
        match strat {
            ScenePackStrategy::Standalone | ScenePackStrategy::DataInstance => {
                let gtrs = inst.trs.to_gltf_space(opts.yup, k);
                push_child_node(
                    emit_trs_node(inst.name, mesh_idx, gtrs),
                    inst.group,
                    &mut gltf_nodes,
                    &mut root_node_indices,
                    &mut group_node_map,
                    &mut group_children,
                );
            }
            ScenePackStrategy::GpuInstance | ScenePackStrategy::GpuInstanceSpatialCells => {
                if emitted_gpu_proto[inst.proto_idx] {
                    continue;
                }
                emitted_gpu_proto[inst.proto_idx] = true;
                let cluster = &proto_clusters[inst.proto_idx];
                let proto = prototypes[inst.proto_idx];
                let proto_center = {
                    let bb = proto.aabb();
                    (bb.min + bb.max) * 0.5
                };
                let mut by_group: BTreeMap<Option<&str>, Vec<usize>> = BTreeMap::new();
                for &ii in cluster {
                    by_group.entry(instances[ii].group).or_default().push(ii);
                }

                let world_centers: Vec<[f64; 3]> = instances
                    .iter()
                    .map(|it| {
                        let c = it.trs.apply_point(proto_center);
                        [c.x, c.y, c.z]
                    })
                    .collect();

                for (grp_opt, grp_idxs) in by_group {
                    let batches = if strat == ScenePackStrategy::GpuInstanceSpatialCells {
                        partition_spatial_cells(&world_centers, &grp_idxs)
                    } else {
                        vec![grp_idxs]
                    };
                    let multi_cell = batches.len() > 1;
                    for (cell_i, batch) in batches.into_iter().enumerate() {
                        if batch.len() == 1 {
                            let one = &instances[batch[0]];
                            let gtrs = one.trs.to_gltf_space(opts.yup, k);
                            push_child_node(
                                emit_trs_node(one.name, mesh_idx, gtrs),
                                grp_opt,
                                &mut gltf_nodes,
                                &mut root_node_indices,
                                &mut group_node_map,
                                &mut group_children,
                            );
                            continue;
                        }
                        let gtrs_list: Vec<crate::instancing::Trs> = batch
                            .iter()
                            .map(|&ii| instances[ii].trs.to_gltf_space(opts.yup, k))
                            .collect();
                        let any_rot = gtrs_list.iter().any(|t| t.has_rotation());
                        let any_scale = gtrs_list.iter().any(|t| t.has_scale());

                        let mut inst_attrs = serde_json::Map::new();

                        while (bin.len() & 3) != 0 {
                            bin.push(0);
                        }
                        let t_off = bin.len();
                        for t in &gtrs_list {
                            for c in t.translation {
                                bin.extend_from_slice(&(c as f32).to_le_bytes());
                            }
                        }
                        let t_bv = bviews.len();
                        bviews.push(serde_json::json!({"buffer":0,"byteOffset":t_off,"byteLength":gtrs_list.len()*12}));
                        let t_acc = accessors.len();
                        accessors.push(serde_json::json!({"bufferView":t_bv,"componentType":5126,"count":gtrs_list.len(),"type":"VEC3"}));
                        inst_attrs.insert("TRANSLATION".into(), serde_json::json!(t_acc));

                        if any_rot {
                            let r_off = bin.len();
                            for t in &gtrs_list {
                                for c in t.rotation {
                                    bin.extend_from_slice(&(c as f32).to_le_bytes());
                                }
                            }
                            let r_bv = bviews.len();
                            bviews.push(serde_json::json!({"buffer":0,"byteOffset":r_off,"byteLength":gtrs_list.len()*16}));
                            let r_acc = accessors.len();
                            accessors.push(serde_json::json!({"bufferView":r_bv,"componentType":5126,"count":gtrs_list.len(),"type":"VEC4"}));
                            inst_attrs.insert("ROTATION".into(), serde_json::json!(r_acc));
                        }

                        if any_scale {
                            let s_off = bin.len();
                            for t in &gtrs_list {
                                for c in t.scale {
                                    bin.extend_from_slice(&(c as f32).to_le_bytes());
                                }
                            }
                            let s_bv = bviews.len();
                            bviews.push(serde_json::json!({"buffer":0,"byteOffset":s_off,"byteLength":gtrs_list.len()*12}));
                            let s_acc = accessors.len();
                            accessors.push(serde_json::json!({"bufferView":s_bv,"componentType":5126,"count":gtrs_list.len(),"type":"VEC3"}));
                            inst_attrs.insert("SCALE".into(), serde_json::json!(s_acc));
                        }

                        let base_name = instances[batch[0]].name;
                        let node_name = if multi_cell {
                            format!("{base_name}_cell{cell_i}")
                        } else {
                            format!("{base_name}_instances")
                        };
                        push_child_node(
                            serde_json::json!({
                                "name": node_name,
                                "mesh": mesh_idx,
                                "extensions": {
                                    "EXT_mesh_gpu_instancing": {
                                        "attributes": serde_json::Value::Object(inst_attrs)
                                    }
                                }
                            }),
                            grp_opt,
                            &mut gltf_nodes,
                            &mut root_node_indices,
                            &mut group_node_map,
                            &mut group_children,
                        );
                        used_gpu_instancing = true;
                    }
                }
            }
        }
    }

    for (pidx, children) in group_children {
        if !children.is_empty() {
            gltf_nodes[pidx]["children"] = serde_json::json!(children);
        }
    }

    if gltf_nodes.is_empty() || root_node_indices.is_empty() {
        return Err("scene had no non-empty meshes to export".into());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let mut root = serde_json::json!({
        "asset": {"version": "2.0", "generator": "sculta-core 0.4", "extras": {"sculta_yup": opts.yup}},
        "scene": 0,
        "scenes": [{"nodes": root_node_indices}],
        "nodes": gltf_nodes,
        "meshes": gltf_meshes,
        "accessors": accessors,
        "bufferViews": bviews,
        "buffers": [{"byteLength": bin.len()}]
    });
    if !gltf_materials.is_empty() {
        root["materials"] = serde_json::json!(gltf_materials);
    }
    if used_gpu_instancing {
        used_extensions.insert("EXT_mesh_gpu_instancing");
        root["extensionsRequired"] = serde_json::json!(["EXT_mesh_gpu_instancing"]);
    }
    if !used_extensions.is_empty() {
        let list: Vec<&str> = used_extensions.into_iter().collect();
        root["extensionsUsed"] = serde_json::json!(list);
    }

    let mut json_bytes = root.to_string().into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&0x46546C67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    Ok(out)
}

/// Export a PolyMesh to binary glTF 2.0 (.glb) with flat/smooth normals,
/// optional explicit `TEXCOORD_0` UVs (omitted when no UVs exist so smooth `(POSITION, NORMAL)` vertices weld cleanly),
/// and optional per-face PBR `materials`.
/// Note: `yup = true` emits glTF 2.0 spec-compliant Y-up coordinates (`(x,y,z) -> (x,z,-y)`).
pub fn write_glb(mesh: &PolyMesh, path: &Path, yup: bool) -> Result<(), String> {
    write_glb_with_unit(mesh, path, yup, Unit::Meter)
}

/// Write a `.glb` file, scaling positions from `unit` to glTF metres.
pub fn write_glb_with_unit(
    mesh: &PolyMesh,
    path: &Path,
    yup: bool,
    unit: Unit,
) -> Result<(), String> {
    write_named_glb(mesh, path, yup, unit, "sculta_mesh")
}

pub(crate) fn write_named_glb(
    mesh: &PolyMesh,
    path: &Path,
    yup: bool,
    unit: Unit,
    name: &str,
) -> Result<(), String> {
    let bytes = write_named_glb_bytes(mesh, yup, unit, name)?;
    let f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut w = BufWriter::new(f);
    w.write_all(&bytes).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())
}
