//! Binary glTF 2.0 (.glb) writer.
use super::json::json_escape_str;
use crate::io::normals::baked_corner_normals;
use crate::io::prelude::*;

/// Export pure-Rust binary glTF 2.0 `.glb` (Y-up, normals, UVs, multi-material PBR or
/// single-draw-call baked Normal + Packed ORM + Albedo PBR, LODs, optional `UCX_*` collision hulls).
pub fn export_glb(asset: &AssetState, include_hulls: bool) -> Vec<u8> {
    export_glb_with_options(asset, include_hulls, false)
}

/// Export compact binary glTF 2.0 `.glb` using `KHR_mesh_quantization` (`i16` positions +
/// node TRS dequantization, `i8` normalized normals/tangents, `u16` normalized UVs & indices)
/// for ~2.3x-3.5x smaller geometry buffers with zero decoder dependencies.
pub fn export_glb_quantized(asset: &AssetState, include_hulls: bool) -> Vec<u8> {
    export_glb_with_options(asset, include_hulls, true)
}

pub fn export_glb_with_options(asset: &AssetState, include_hulls: bool, quantize: bool) -> Vec<u8> {
    let to_yup = |p: Vec3| -> [f32; 3] { [p.x as f32, p.z as f32, (-p.y) as f32] };

    struct MeshPack {
        name: String,
        positions: Vec<f32>,
        normals: Vec<f32>,
        tangents: Vec<f32>,
        uvs: Vec<f32>,
        /// `(gltf_material_idx, triangle_indices)` sharing the same vertex buffer.
        primitives: Vec<(usize, Vec<u32>)>,
        min_p: [f32; 3],
        max_p: [f32; 3],
    }

    let is_baked = asset.bake_report.is_some() && asset.mesh.has_uvs();
    let multi_mat_source = asset
        .high_mesh
        .as_deref()
        .map_or(false, |h| h.used_material_count() > 1)
        || asset.mesh.used_material_count() > 1;

    // Build material remap for unbaked multi-material meshes (mapping mesh material slot -> glTF material index)
    let mut unbaked_mats: Vec<PbrMaterial> = Vec::new();
    let mut mat_remap: BTreeMap<u16, usize> = BTreeMap::new();
    if !is_baked && asset.mesh.has_materials() {
        let mut register_mat = |mi: u16, mats: &[PbrMaterial]| {
            if !mat_remap.contains_key(&mi) {
                let idx = unbaked_mats.len();
                let m = mats.get(mi as usize).cloned().unwrap_or_default();
                unbaked_mats.push(m);
                mat_remap.insert(mi, idx);
            }
        };
        for &mi in &asset.mesh.tri_mat {
            register_mat(mi, &asset.mesh.materials);
        }
        for (_, lod_m) in asset.lods.iter() {
            if lod_m.has_materials() {
                for &mi in &lod_m.tri_mat {
                    register_mat(mi, &lod_m.materials);
                }
            }
        }
    }
    let hull_mat_idx: usize = if is_baked || unbaked_mats.is_empty() {
        1
    } else {
        unbaked_mats.len()
    };

    let pack_indexed = |name: String,
                        verts: &[Vec3],
                        tris: &[[usize; 3]],
                        tri_uvs: Option<&[[Vec2; 3]]>,
                        tri_mats: Option<&[u16]>,
                        fixed_mat: usize|
     -> MeshPack {
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut tangents = Vec::new();
        let mut uvs = Vec::new();
        let mut buckets: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        let mut min_p = [f32::INFINITY; 3];
        let mut max_p = [f32::NEG_INFINITY; 3];

        if let Some(t_uvs) = tri_uvs {
            // Use the exact same area-weighted seam tangent basis as `bake_pbr_maps_with_mode`!
            let corner_normals = baked_corner_normals(verts, tris);
            let corner_t = compute_seam_tangents(verts, tris, t_uvs, &corner_normals);
            let mut key_map = std::collections::HashMap::with_capacity(verts.len() * 2);

            for (ti, &t) in tris.iter().enumerate() {
                let gltf_m = tri_mats
                    .and_then(|tm| tm.get(ti))
                    .and_then(|mi| mat_remap.get(mi).copied())
                    .unwrap_or(fixed_mat);
                let bucket = buckets.entry(gltf_m).or_default();
                let u3 = t_uvs.get(ti).copied().unwrap_or([Vec2::ZERO; 3]);
                for k in 0..3 {
                    let vi = t[k];
                    let uv = u3[k];
                    let (tv, w) = corner_t[ti][k];
                    let normal = corner_normals[ti][k];
                    let key = seam_key(vi, uv, normal);
                    let idx = *key_map.entry(key).or_insert_with(|| {
                        let id = (positions.len() / 3) as u32;
                        let p = to_yup(verts[vi]);
                        let n = to_yup(normal);
                        let ty = to_yup(tv);
                        for ax in 0..3 {
                            min_p[ax] = min_p[ax].min(p[ax]);
                            max_p[ax] = max_p[ax].max(p[ax]);
                        }
                        positions.extend_from_slice(&p);
                        normals.extend_from_slice(&n);
                        tangents.extend_from_slice(&[ty[0], ty[1], ty[2], w as f32]);
                        uvs.push(uv.x as f32);
                        uvs.push((1.0 - uv.y) as f32);
                        id
                    });
                    bucket.push(idx);
                }
            }
        } else {
            // Pure indexed shared vertices (watertight & strictly convex in trimesh / PhysX / Godot!)
            // Compute smooth area-weighted vertex normals
            let mut v_norms = vec![Vec3::ZERO; verts.len()];
            for &t in tris {
                let n = (verts[t[1]] - verts[t[0]]).cross(verts[t[2]] - verts[t[0]]);
                v_norms[t[0]] = v_norms[t[0]] + n;
                v_norms[t[1]] = v_norms[t[1]] + n;
                v_norms[t[2]] = v_norms[t[2]] + n;
            }
            for n in &mut v_norms {
                *n = n.norm();
            }

            for (vi, &v) in verts.iter().enumerate() {
                let p = to_yup(v);
                let n = to_yup(v_norms[vi]);
                for ax in 0..3 {
                    min_p[ax] = min_p[ax].min(p[ax]);
                    max_p[ax] = max_p[ax].max(p[ax]);
                }
                positions.extend_from_slice(&p);
                normals.extend_from_slice(&n);
                uvs.push(0.0);
                uvs.push(0.0);
            }
            for (ti, &t) in tris.iter().enumerate() {
                let gltf_m = tri_mats
                    .and_then(|tm| tm.get(ti))
                    .and_then(|mi| mat_remap.get(mi).copied())
                    .unwrap_or(fixed_mat);
                let bucket = buckets.entry(gltf_m).or_default();
                bucket.push(t[0] as u32);
                bucket.push(t[1] as u32);
                bucket.push(t[2] as u32);
            }
        }

        if positions.is_empty() {
            min_p = [0.0; 3];
            max_p = [0.0; 3];
        }
        let primitives: Vec<(usize, Vec<u32>)> = if buckets.is_empty() {
            vec![(fixed_mat, Vec::new())]
        } else {
            buckets.into_iter().collect()
        };
        MeshPack {
            name,
            positions,
            normals,
            tangents,
            uvs,
            primitives,
            min_p,
            max_p,
        }
    };

    let mut packs = Vec::new();
    let part_ids = asset.mesh.used_part_ids();
    if part_ids.len() > 1 {
        // Multi-part assembly: export one named glTF visual node per preserved sub-part!
        for &pid in &part_ids {
            let sub = asset.mesh.extract_part_mesh(pid);
            let sub_uv = if sub.has_uvs() {
                Some(sub.uvs.as_slice())
            } else {
                None
            };
            let sub_mat = if !is_baked && !unbaked_mats.is_empty() && sub.has_materials() {
                Some(sub.tri_mat.as_slice())
            } else {
                None
            };
            packs.push(pack_indexed(
                sub.name, &sub.verts, &sub.tris, sub_uv, sub_mat, 0,
            ));
        }
    } else {
        let uv_opt = if asset.mesh.has_uvs() {
            Some(asset.mesh.uvs.as_slice())
        } else {
            None
        };
        let mat_slice = if !is_baked && !unbaked_mats.is_empty() {
            Some(asset.mesh.tri_mat.as_slice())
        } else {
            None
        };
        packs.push(pack_indexed(
            asset.mesh.name.clone(),
            &asset.mesh.verts,
            &asset.mesh.tris,
            uv_opt,
            mat_slice,
            0,
        ));
    }

    // Export generated QEM LOD chain (`<name>_LOD1`, `<part>_LOD1`, ...)
    for (lod_name, lod_m) in asset.lods.iter() {
        let lod_parts = lod_m.used_part_ids();
        if lod_parts.len() > 1 {
            for &pid in &lod_parts {
                let sub = lod_m.extract_part_mesh(pid);
                let sub_uv = if sub.has_uvs() {
                    Some(sub.uvs.as_slice())
                } else {
                    None
                };
                let sub_mat = if !is_baked && !unbaked_mats.is_empty() && sub.has_materials() {
                    Some(sub.tri_mat.as_slice())
                } else {
                    None
                };
                packs.push(pack_indexed(
                    format!("{}_{lod_name}", sub.name),
                    &sub.verts,
                    &sub.tris,
                    sub_uv,
                    sub_mat,
                    0,
                ));
            }
        } else {
            let lod_uv = if lod_m.has_uvs() {
                Some(lod_m.uvs.as_slice())
            } else {
                None
            };
            let lod_mat = if !is_baked && !unbaked_mats.is_empty() && lod_m.has_materials() {
                Some(lod_m.tri_mat.as_slice())
            } else {
                None
            };
            packs.push(pack_indexed(
                format!("{}_{lod_name}", asset.mesh.name),
                &lod_m.verts,
                &lod_m.tris,
                lod_uv,
                lod_mat,
                0,
            ));
        }
    }

    if include_hulls {
        if let Some(ref hr) = asset.hull_report {
            for h in &hr.hulls {
                packs.push(pack_indexed(
                    h.name.clone(),
                    &h.verts,
                    &h.tris,
                    None,
                    None,
                    hull_mat_idx,
                ));
            }
        }
    }

    let mut bin: Vec<u8> = Vec::new();
    let mut bvs: Vec<String> = Vec::new();
    let mut accs: Vec<String> = Vec::new();
    let mut meshes_json: Vec<String> = Vec::new();
    let mut nodes_json: Vec<String> = Vec::new();
    let mut scene_nodes: Vec<String> = Vec::new();

    for (mi, pk) in packs.iter().enumerate() {
        let vcnt = pk.positions.len() / 3;
        let escaped_name = json_escape_str(&pk.name);

        let (acc_pos, acc_norm, acc_uv, acc_tan_opt, node_trs) = if quantize && vcnt > 0 {
            let mut center = [0.0f64; 3];
            let mut scale = [1.0f64; 3];
            let mut inv_scale = [1.0f64; 3];
            for ax in 0..3 {
                let lo = pk.min_p[ax] as f64;
                let hi = pk.max_p[ax] as f64;
                center[ax] = 0.5 * (lo + hi);
                let half = (0.5 * (hi - lo)).max(1e-6);
                scale[ax] = half / 32767.0;
                inv_scale[ax] = 32767.0 / half;
            }

            // POSITION: i16 VEC3 padded to 8-byte stride (glTF 2.0 4-byte alignment rule)
            while bin.len() % 4 != 0 {
                bin.push(0);
            }
            let bv_pos = bvs.len();
            let off = bin.len();
            let mut qmin = [i16::MAX; 3];
            let mut qmax = [i16::MIN; 3];
            for p in pk.positions.chunks_exact(3) {
                for ax in 0..3 {
                    let q = (((p[ax] as f64) - center[ax]) * inv_scale[ax])
                        .round()
                        .clamp(-32767.0, 32767.0) as i16;
                    qmin[ax] = qmin[ax].min(q);
                    qmax[ax] = qmax[ax].max(q);
                    bin.extend_from_slice(&q.to_le_bytes());
                }
                bin.extend_from_slice(&0i16.to_le_bytes());
            }
            bvs.push(format!(
                r#"{{"buffer":0,"byteOffset":{off},"byteLength":{},"byteStride":8,"target":34962}}"#,
                bin.len() - off
            ));
            let acc_pos = accs.len();
            accs.push(format!(
                r#"{{"bufferView":{bv_pos},"componentType":5122,"count":{vcnt},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
                qmin[0], qmin[1], qmin[2], qmax[0], qmax[1], qmax[2]
            ));

            // NORMAL: i8 VEC3 normalized, padded to 4-byte stride (3x smaller than f32!)
            while bin.len() % 4 != 0 {
                bin.push(0);
            }
            let bv_norm = bvs.len();
            let off = bin.len();
            for n in pk.normals.chunks_exact(3) {
                let qx = (n[0] * 127.0).round().clamp(-127.0, 127.0) as i8;
                let qy = (n[1] * 127.0).round().clamp(-127.0, 127.0) as i8;
                let qz = (n[2] * 127.0).round().clamp(-127.0, 127.0) as i8;
                bin.push(qx as u8);
                bin.push(qy as u8);
                bin.push(qz as u8);
                bin.push(0);
            }
            bvs.push(format!(
                r#"{{"buffer":0,"byteOffset":{off},"byteLength":{},"byteStride":4,"target":34962}}"#,
                bin.len() - off
            ));
            let acc_norm = accs.len();
            accs.push(format!(
                r#"{{"bufferView":{bv_norm},"componentType":5120,"normalized":true,"count":{vcnt},"type":"VEC3"}}"#
            ));

            // TEXCOORD_0: u16 VEC2 normalized when in [0, 1], else f32 fallback
            let uv_in_unit = pk.uvs.iter().all(|&u| u >= -1e-4 && u <= 1.0 + 1e-4);
            while bin.len() % 4 != 0 {
                bin.push(0);
            }
            let bv_uv = bvs.len();
            let off = bin.len();
            let acc_uv = accs.len();
            if uv_in_unit {
                for &u in &pk.uvs {
                    let q = (u.clamp(0.0, 1.0) * 65535.0).round() as u16;
                    bin.extend_from_slice(&q.to_le_bytes());
                }
                bvs.push(format!(
                    r#"{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                    bin.len() - off
                ));
                accs.push(format!(
                    r#"{{"bufferView":{bv_uv},"componentType":5123,"normalized":true,"count":{vcnt},"type":"VEC2"}}"#
                ));
            } else {
                for &u in &pk.uvs {
                    bin.extend_from_slice(&u.to_le_bytes());
                }
                bvs.push(format!(
                    r#"{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                    bin.len() - off
                ));
                accs.push(format!(
                    r#"{{"bufferView":{bv_uv},"componentType":5126,"count":{vcnt},"type":"VEC2"}}"#
                ));
            }

            // TANGENT: i8 VEC4 normalized (4x smaller than f32!)
            let acc_tan_opt = if !pk.tangents.is_empty() {
                while bin.len() % 4 != 0 {
                    bin.push(0);
                }
                let bv_tan = bvs.len();
                let off = bin.len();
                for t4 in pk.tangents.chunks_exact(4) {
                    bin.push((t4[0] * 127.0).round().clamp(-127.0, 127.0) as i8 as u8);
                    bin.push((t4[1] * 127.0).round().clamp(-127.0, 127.0) as i8 as u8);
                    bin.push((t4[2] * 127.0).round().clamp(-127.0, 127.0) as i8 as u8);
                    bin.push(if t4[3] < 0.0 { (-127i8) as u8 } else { 127u8 });
                }
                bvs.push(format!(
                    r#"{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                    bin.len() - off
                ));
                let acc_tan = accs.len();
                accs.push(format!(
                    r#"{{"bufferView":{bv_tan},"componentType":5120,"normalized":true,"count":{vcnt},"type":"VEC4"}}"#
                ));
                Some(acc_tan)
            } else {
                None
            };

            let trs = format!(
                r#","translation":[{:.7},{:.7},{:.7}],"scale":[{:.9},{:.9},{:.9}]"#,
                center[0], center[1], center[2], scale[0], scale[1], scale[2]
            );
            (acc_pos, acc_norm, acc_uv, acc_tan_opt, trs)
        } else {
            while bin.len() % 4 != 0 {
                bin.push(0);
            }
            let bv_pos = bvs.len();
            let off = bin.len();
            for v in &pk.positions {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            bvs.push(format!(
                r#"{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                bin.len() - off
            ));

            let bv_norm = bvs.len();
            let off = bin.len();
            for v in &pk.normals {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            bvs.push(format!(
                r#"{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                bin.len() - off
            ));

            let bv_uv = bvs.len();
            let off = bin.len();
            for v in &pk.uvs {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            bvs.push(format!(
                r#"{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                bin.len() - off
            ));

            let acc_tan_opt = if !pk.tangents.is_empty() {
                let bv_tan = bvs.len();
                let off = bin.len();
                for v in &pk.tangents {
                    bin.extend_from_slice(&v.to_le_bytes());
                }
                bvs.push(format!(
                    r#"{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34962}}"#,
                    bin.len() - off
                ));
                let acc_tan = accs.len();
                accs.push(format!(
                    r#"{{"bufferView":{bv_tan},"componentType":5126,"count":{vcnt},"type":"VEC4"}}"#
                ));
                Some(acc_tan)
            } else {
                None
            };

            let acc_pos = accs.len();
            accs.push(format!(
                r#"{{"bufferView":{bv_pos},"componentType":5126,"count":{vcnt},"type":"VEC3","min":[{:.4},{:.4},{:.4}],"max":[{:.4},{:.4},{:.4}]}}"#,
                pk.min_p[0], pk.min_p[1], pk.min_p[2], pk.max_p[0], pk.max_p[1], pk.max_p[2]
            ));
            let acc_norm = accs.len();
            accs.push(format!(
                r#"{{"bufferView":{bv_norm},"componentType":5126,"count":{vcnt},"type":"VEC3"}}"#
            ));
            let acc_uv = accs.len();
            accs.push(format!(
                r#"{{"bufferView":{bv_uv},"componentType":5126,"count":{vcnt},"type":"VEC2"}}"#
            ));
            (acc_pos, acc_norm, acc_uv, acc_tan_opt, String::new())
        };

        let attrs = if let Some(acc_tan) = acc_tan_opt {
            format!(
                r#""POSITION":{acc_pos},"NORMAL":{acc_norm},"TANGENT":{acc_tan},"TEXCOORD_0":{acc_uv}"#
            )
        } else {
            format!(r#""POSITION":{acc_pos},"NORMAL":{acc_norm},"TEXCOORD_0":{acc_uv}"#)
        };

        let mut prims_json: Vec<String> = Vec::with_capacity(pk.primitives.len());
        let use_u16_idx = quantize && vcnt <= 65535;
        for (mat_idx, indices) in &pk.primitives {
            while bin.len() % 4 != 0 {
                bin.push(0);
            }
            let bv_idx = bvs.len();
            let off = bin.len();
            let comp_type = if use_u16_idx {
                for &idx in indices {
                    bin.extend_from_slice(&(idx as u16).to_le_bytes());
                }
                5123u32
            } else {
                for &idx in indices {
                    bin.extend_from_slice(&idx.to_le_bytes());
                }
                5125u32
            };
            bvs.push(format!(
                r#"{{"buffer":0,"byteOffset":{off},"byteLength":{},"target":34963}}"#,
                bin.len() - off
            ));
            let acc_idx = accs.len();
            accs.push(format!(
                r#"{{"bufferView":{bv_idx},"componentType":{comp_type},"count":{},"type":"SCALAR"}}"#,
                indices.len()
            ));
            prims_json.push(format!(
                r#"{{"attributes":{{{attrs}}},"indices":{acc_idx},"material":{mat_idx}}}"#
            ));
        }

        meshes_json.push(format!(
            r#"{{"name":{escaped_name},"primitives":[{}]}}"#,
            prims_json.join(",")
        ));
        nodes_json.push(format!(
            r#"{{"mesh":{mi},"name":{escaped_name}{node_trs}}}"#
        ));
        scene_nodes.push(mi.to_string());
    }

    let fmt_emissive = |e: [f32; 3]| -> String {
        if e[0] > 1e-4 || e[1] > 1e-4 || e[2] > 1e-4 {
            format!(r#","emissiveFactor":[{:.4},{:.4},{:.4}]"#, e[0], e[1], e[2])
        } else {
            String::new()
        }
    };

    // Build glTF materials[] & optional embedded PBR Normal / ORM / AO / Albedo PNG textures
    let mut textures_chunk = String::new();
    let mut materials_json: Vec<String> = Vec::new();

    if let (Some(ref br), true) = (&asset.bake_report, asset.mesh.has_uvs()) {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let bv_nrm = bvs.len();
        let off_n = bin.len();
        bin.extend_from_slice(&br.normal_png);
        bvs.push(format!(
            r#"{{"buffer":0,"byteOffset":{off_n},"byteLength":{}}}"#,
            br.normal_png.len()
        ));

        // Multi-material Forma assemblies share a single glTF 2.0 Packed ORM PNG (`R=AO, G=Roughness, B=Metallic`)
        // across both `occlusionTexture` and `metallicRoughnessTexture` (1 draw call, zero duplicate image!).
        let use_packed_orm = multi_mat_source && br.orm_png.is_some();
        let occ_bytes: &[u8] = if use_packed_orm {
            br.orm_png.as_deref().unwrap_or(&br.ao_png)
        } else {
            &br.ao_png
        };
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let bv_occ = bvs.len();
        let off_a = bin.len();
        bin.extend_from_slice(occ_bytes);
        bvs.push(format!(
            r#"{{"buffer":0,"byteOffset":{off_a},"byteLength":{}}}"#,
            occ_bytes.len()
        ));

        let mut images = vec![
            format!(r#"{{"bufferView":{bv_nrm},"mimeType":"image/png"}}"#),
            format!(r#"{{"bufferView":{bv_occ},"mimeType":"image/png"}}"#),
        ];
        let mut textures = vec![
            r#"{"sampler":0,"source":0}"#.to_string(),
            r#"{"sampler":0,"source":1}"#.to_string(),
        ];

        let primary_mat = asset
            .mesh
            .materials
            .first()
            .or_else(|| asset.high_mesh.as_deref().and_then(|h| h.materials.first()))
            .cloned()
            .unwrap_or_default();

        let pbr_base = if let Some(ref alb_png) = br.albedo_png {
            while bin.len() % 4 != 0 {
                bin.push(0);
            }
            let bv_alb = bvs.len();
            let off_c = bin.len();
            bin.extend_from_slice(alb_png);
            bvs.push(format!(
                r#"{{"buffer":0,"byteOffset":{off_c},"byteLength":{}}}"#,
                alb_png.len()
            ));
            images.push(format!(
                r#"{{"bufferView":{bv_alb},"mimeType":"image/png"}}"#
            ));
            textures.push(r#"{"sampler":0,"source":2}"#.to_string());
            if use_packed_orm {
                r#""baseColorTexture":{"index":2},"metallicRoughnessTexture":{"index":1},"metallicFactor":1.0,"roughnessFactor":1.0"#.to_string()
            } else {
                format!(
                    r#""baseColorTexture":{{"index":2}},"metallicFactor":{:.4},"roughnessFactor":{:.4}"#,
                    primary_mat.metallic, primary_mat.roughness
                )
            }
        } else if use_packed_orm {
            format!(
                r#""baseColorFactor":[{:.4},{:.4},{:.4},{:.4}],"metallicRoughnessTexture":{{"index":1}},"metallicFactor":1.0,"roughnessFactor":1.0"#,
                primary_mat.base_color[0],
                primary_mat.base_color[1],
                primary_mat.base_color[2],
                primary_mat.base_color[3]
            )
        } else {
            format!(
                r#""baseColorFactor":[{:.4},{:.4},{:.4},{:.4}],"metallicFactor":{:.4},"roughnessFactor":{:.4}"#,
                primary_mat.base_color[0],
                primary_mat.base_color[1],
                primary_mat.base_color[2],
                primary_mat.base_color[3],
                primary_mat.metallic,
                primary_mat.roughness
            )
        };

        textures_chunk = format!(
            r#""samplers":[{{"magFilter":9729,"minFilter":9987,"wrapS":33071,"wrapT":33071}}],"images":[{}],"textures":[{}],"#,
            images.join(","),
            textures.join(",")
        );
        let mname = if multi_mat_source {
            json_escape_str("asset_baked_pbr")
        } else {
            json_escape_str(&primary_mat.name)
        };
        let em = if multi_mat_source {
            String::new()
        } else {
            fmt_emissive(primary_mat.emissive)
        };
        materials_json.push(format!(
            r#"{{"name":{mname},"pbrMetallicRoughness":{{{pbr_base}}},"normalTexture":{{"index":0}},"occlusionTexture":{{"index":1,"strength":1.0}}{em}}}"#
        ));
    } else if !unbaked_mats.is_empty() {
        for m in &unbaked_mats {
            let mname = json_escape_str(&m.name);
            let em = fmt_emissive(m.emissive);
            materials_json.push(format!(
                r#"{{"name":{mname},"pbrMetallicRoughness":{{"baseColorFactor":[{:.4},{:.4},{:.4},{:.4}],"metallicFactor":{:.4},"roughnessFactor":{:.4}}}{em}}}"#,
                m.base_color[0], m.base_color[1], m.base_color[2], m.base_color[3],
                m.metallic, m.roughness
            ));
        }
    } else {
        materials_json.push(
            r#"{"name":"asset_pbr","pbrMetallicRoughness":{"baseColorFactor":[0.74,0.78,0.84,1],"metallicFactor":0.1,"roughnessFactor":0.6}}"#.to_string()
        );
    }

    materials_json.push(
        r#"{"name":"collision_hull","alphaMode":"BLEND","pbrMetallicRoughness":{"baseColorFactor":[0.20,0.82,0.55,0.30],"metallicFactor":0.0,"roughnessFactor":0.9}}"#.to_string()
    );

    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let ext_chunk = if quantize {
        r#""extensionsUsed":["KHR_mesh_quantization"],"extensionsRequired":["KHR_mesh_quantization"],"#
    } else {
        ""
    };

    let json = format!(
        concat!(
            r#"{{"asset":{{"version":"2.0","generator":"hullyeah"}},{}"scene":0,"scenes":[{{"nodes":[{}]}}],"#,
            r#""nodes":[{}],"#,
            r#"{}"#,
            r#""materials":[{}],"#,
            r#""meshes":[{}],"#,
            r#""buffers":[{{"byteLength":{}}}],"#,
            r#""bufferViews":[{}],"#,
            r#""accessors":[{}]}}"#
        ),
        ext_chunk,
        scene_nodes.join(","),
        nodes_json.join(","),
        textures_chunk,
        materials_json.join(","),
        meshes_json.join(","),
        bin.len(),
        bvs.join(","),
        accs.join(","),
    );

    let mut json_bytes = json.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    glb
}
