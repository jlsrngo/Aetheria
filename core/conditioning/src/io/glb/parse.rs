//! Binary glTF 2.0 (.glb) reader.
use super::json::{parse_json, JVal};
use crate::io::prelude::*;

/// Pure-Rust zero-dependency binary glTF 2.0 (`.glb`) mesh reader!
/// Traverses scene-graph `nodes` (composing `matrix` / `translation`/`rotation`/`scale`, handling
/// mirrored negative-determinant winding flips), supports TRIANGLES/STRIP/FAN modes, preserves
/// `TEXCOORD_0`, `COLOR_0`, and decodes embedded PNG `baseColorTexture` for albedo re-baking!
/// Converts glTF Y-up `(x, y, z)` to HullYeah Z-up `(x, -z, y)`.
pub fn parse_glb(bytes: &[u8], name: impl Into<String>) -> Result<Mesh, String> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err("not a valid binary .glb (missing glTF header)".into());
    }
    let mut off = 12usize;
    let mut json_slice: Option<&str> = None;
    let mut bin_slice: Option<&[u8]> = None;

    while off + 8 <= bytes.len() {
        let chunk_len =
            u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
                as usize;
        let chunk_type = u32::from_le_bytes([
            bytes[off + 4],
            bytes[off + 5],
            bytes[off + 6],
            bytes[off + 7],
        ]);
        off += 8;
        if off
            .checked_add(chunk_len)
            .map_or(true, |end| end > bytes.len())
        {
            break;
        }
        if chunk_type == 0x4E4F534A {
            json_slice = std::str::from_utf8(&bytes[off..off + chunk_len]).ok();
        } else if chunk_type == 0x004E4942 {
            bin_slice = Some(&bytes[off..off + chunk_len]);
        }
        off += chunk_len;
    }

    let json_str = json_slice.ok_or("GLB missing JSON chunk")?;
    let bin = bin_slice.ok_or("GLB missing BIN chunk")?;
    let root = parse_json(json_str)?;

    let buffer_views = root
        .get("bufferViews")
        .and_then(|v| v.as_arr())
        .ok_or("GLB missing bufferViews")?;
    let accessors = root
        .get("accessors")
        .and_then(|v| v.as_arr())
        .ok_or("GLB missing accessors")?;
    let meshes = root
        .get("meshes")
        .and_then(|v| v.as_arr())
        .ok_or("GLB missing meshes")?;

    let read_accessor_vec3 = |acc_idx: usize| -> Result<Vec<Vec3>, String> {
        let acc = accessors.get(acc_idx).ok_or("accessor out of bounds")?;
        let bv_idx = acc
            .get("bufferView")
            .and_then(|v| v.as_usize())
            .ok_or("accessor missing bufferView")?;
        let count = acc.get("count").and_then(|v| v.as_usize()).unwrap_or(0);
        let comp = acc
            .get("componentType")
            .and_then(|v| v.as_usize())
            .unwrap_or(5126);
        let normalized = matches!(acc.get("normalized"), Some(JVal::Bool(true)));
        let bpc = match comp {
            5126 => 4usize,
            5122 | 5123 => 2,
            5120 | 5121 => 1,
            _ => return Err(format!("unsupported POSITION componentType {comp}")),
        };
        let elem_sz = 3 * bpc;
        let acc_off = acc
            .get("byteOffset")
            .and_then(|v| v.as_usize())
            .unwrap_or(0);
        let bv = buffer_views.get(bv_idx).ok_or("bufferView out of bounds")?;
        let bv_off = bv.get("byteOffset").and_then(|v| v.as_usize()).unwrap_or(0);
        let stride = bv
            .get("byteStride")
            .and_then(|v| v.as_usize())
            .unwrap_or(elem_sz)
            .max(elem_sz);
        let start = bv_off
            .checked_add(acc_off)
            .ok_or("accessor offset overflow")?;
        if start >= bin.len() {
            return Err("accessor start past end of BIN chunk".into());
        }
        let max_count = (bin.len() - start) / stride;
        let actual = count.min(max_count);
        let mut out = Vec::with_capacity(actual);
        let decode_c = |ko: usize| -> f64 {
            match comp {
                5126 => f32::from_le_bytes([bin[ko], bin[ko + 1], bin[ko + 2], bin[ko + 3]]) as f64,
                5122 => {
                    let v = i16::from_le_bytes([bin[ko], bin[ko + 1]]) as f64;
                    if normalized {
                        (v / 32767.0).max(-1.0)
                    } else {
                        v
                    }
                }
                5123 => {
                    let v = u16::from_le_bytes([bin[ko], bin[ko + 1]]) as f64;
                    if normalized {
                        v / 65535.0
                    } else {
                        v
                    }
                }
                5120 => {
                    let v = (bin[ko] as i8) as f64;
                    if normalized {
                        (v / 127.0).max(-1.0)
                    } else {
                        v
                    }
                }
                5121 => {
                    let v = bin[ko] as f64;
                    if normalized {
                        v / 255.0
                    } else {
                        v
                    }
                }
                _ => 0.0,
            }
        };
        for i in 0..actual {
            let o = start + i * stride;
            if o + elem_sz > bin.len() {
                break;
            }
            let x = decode_c(o);
            let y = decode_c(o + bpc);
            let z = decode_c(o + 2 * bpc);
            out.push(Vec3::new(
                if x.is_finite() { x } else { 0.0 },
                if y.is_finite() { y } else { 0.0 },
                if z.is_finite() { z } else { 0.0 },
            ));
        }
        Ok(out)
    };

    let read_accessor_vec2 = |acc_idx: usize| -> Result<Vec<Vec2>, String> {
        let acc = accessors.get(acc_idx).ok_or("uv accessor out of bounds")?;
        let bv_idx = acc
            .get("bufferView")
            .and_then(|v| v.as_usize())
            .ok_or("uv accessor missing bufferView")?;
        let count = acc.get("count").and_then(|v| v.as_usize()).unwrap_or(0);
        let comp = acc
            .get("componentType")
            .and_then(|v| v.as_usize())
            .unwrap_or(5126);
        let acc_off = acc
            .get("byteOffset")
            .and_then(|v| v.as_usize())
            .unwrap_or(0);
        let bv = buffer_views.get(bv_idx).ok_or("bufferView out of bounds")?;
        let bv_off = bv.get("byteOffset").and_then(|v| v.as_usize()).unwrap_or(0);
        let elem_sz = match comp {
            5126 => 8,
            5123 => 4,
            5121 => 2,
            _ => return Ok(Vec::new()),
        };
        let stride = bv
            .get("byteStride")
            .and_then(|v| v.as_usize())
            .unwrap_or(elem_sz)
            .max(elem_sz);
        let start = bv_off.checked_add(acc_off).ok_or("uv offset overflow")?;
        if start >= bin.len() {
            return Ok(Vec::new());
        }
        let actual = count.min((bin.len() - start) / stride);
        let mut out = Vec::with_capacity(actual);
        for i in 0..actual {
            let o = start + i * stride;
            if o + elem_sz > bin.len() {
                break;
            }
            let (u, v) = match comp {
                5126 => (
                    f32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]]) as f64,
                    f32::from_le_bytes([bin[o + 4], bin[o + 5], bin[o + 6], bin[o + 7]]) as f64,
                ),
                5123 => (
                    u16::from_le_bytes([bin[o], bin[o + 1]]) as f64 / 65535.0,
                    u16::from_le_bytes([bin[o + 2], bin[o + 3]]) as f64 / 65535.0,
                ),
                5121 => (bin[o] as f64 / 255.0, bin[o + 1] as f64 / 255.0),
                _ => (0.0, 0.0),
            };
            // Convert glTF top-down v to internal OBJ bottom-up v
            out.push(Vec2::new(
                if u.is_finite() { u } else { 0.0 },
                if v.is_finite() { 1.0 - v } else { 0.0 },
            ));
        }
        Ok(out)
    };

    let read_accessor_colors = |acc_idx: usize| -> Result<Vec<[f32; 4]>, String> {
        let acc = accessors
            .get(acc_idx)
            .ok_or("color accessor out of bounds")?;
        let bv_idx = acc
            .get("bufferView")
            .and_then(|v| v.as_usize())
            .ok_or("color accessor missing bufferView")?;
        let count = acc.get("count").and_then(|v| v.as_usize()).unwrap_or(0);
        let comp = acc
            .get("componentType")
            .and_then(|v| v.as_usize())
            .unwrap_or(5126);
        let ty = acc.get("type").and_then(|v| v.as_str()).unwrap_or("VEC3");
        let comps = if ty == "VEC4" { 4usize } else { 3usize };
        let bpc = match comp {
            5126 => 4usize,
            5123 => 2,
            5121 => 1,
            _ => return Ok(Vec::new()),
        };
        let elem_sz = comps * bpc;
        let acc_off = acc
            .get("byteOffset")
            .and_then(|v| v.as_usize())
            .unwrap_or(0);
        let bv = buffer_views.get(bv_idx).ok_or("bufferView out of bounds")?;
        let bv_off = bv.get("byteOffset").and_then(|v| v.as_usize()).unwrap_or(0);
        let stride = bv
            .get("byteStride")
            .and_then(|v| v.as_usize())
            .unwrap_or(elem_sz)
            .max(elem_sz);
        let start = bv_off.checked_add(acc_off).ok_or("color offset overflow")?;
        if start >= bin.len() {
            return Ok(Vec::new());
        }
        let actual = count.min((bin.len() - start) / stride);
        let mut out = Vec::with_capacity(actual);
        for i in 0..actual {
            let o = start + i * stride;
            if o + elem_sz > bin.len() {
                break;
            }
            let mut c = [1.0f32; 4];
            for k in 0..comps {
                let ko = o + k * bpc;
                c[k] = match comp {
                    5126 => f32::from_le_bytes([bin[ko], bin[ko + 1], bin[ko + 2], bin[ko + 3]]),
                    5123 => u16::from_le_bytes([bin[ko], bin[ko + 1]]) as f32 / 65535.0,
                    5121 => bin[ko] as f32 / 255.0,
                    _ => 1.0,
                };
            }
            out.push(c);
        }
        Ok(out)
    };

    let read_accessor_indices = |acc_idx: usize| -> Result<Vec<usize>, String> {
        let acc = accessors
            .get(acc_idx)
            .ok_or("index accessor out of bounds")?;
        let bv_idx = acc
            .get("bufferView")
            .and_then(|v| v.as_usize())
            .ok_or("index accessor missing bufferView")?;
        let count = acc.get("count").and_then(|v| v.as_usize()).unwrap_or(0);
        let comp = acc
            .get("componentType")
            .and_then(|v| v.as_usize())
            .unwrap_or(5123);
        let acc_off = acc
            .get("byteOffset")
            .and_then(|v| v.as_usize())
            .unwrap_or(0);
        let bv = buffer_views.get(bv_idx).ok_or("bufferView out of bounds")?;
        let bv_off = bv.get("byteOffset").and_then(|v| v.as_usize()).unwrap_or(0);
        let start = bv_off.checked_add(acc_off).ok_or("index offset overflow")?;
        if start >= bin.len() {
            return Err("index accessor past end of BIN chunk".into());
        }
        let elem = match comp {
            5121 => 1,
            5123 => 2,
            5125 => 4,
            other => return Err(format!("unsupported glTF index componentType {other}")),
        };
        let actual = count.min((bin.len() - start) / elem);
        let mut out = Vec::with_capacity(actual);
        match comp {
            5121 => {
                for i in 0..actual {
                    out.push(bin[start + i] as usize);
                }
            }
            5123 => {
                for i in 0..actual {
                    let o = start + i * 2;
                    out.push(u16::from_le_bytes([bin[o], bin[o + 1]]) as usize);
                }
            }
            5125 => {
                for i in 0..actual {
                    let o = start + i * 4;
                    out.push(
                        u32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]]) as usize,
                    );
                }
            }
            _ => unreachable!(),
        }
        Ok(out)
    };

    // Build list of `(mesh_idx, world_transform, part_name)` by traversing the scene graph (or fallback to all meshes)
    let mut mesh_instances: Vec<(usize, Mat4, String)> = Vec::new();
    let mut name_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut alloc_part_name = |raw: Option<&str>, fallback_idx: usize| -> String {
        let base = raw
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| format!("part_{fallback_idx}"));
        let cnt = name_counts.entry(base.clone()).or_insert(0);
        *cnt += 1;
        if *cnt == 1 {
            base
        } else {
            format!("{base}_{}", *cnt)
        }
    };
    if let Some(nodes) = root.get("nodes").and_then(|v| v.as_arr()) {
        let node_local = |node: &JVal| -> Mat4 {
            if let Some(mat_arr) = node.get("matrix").and_then(|v| v.as_arr()) {
                if mat_arr.len() == 16 {
                    let mut m = [0.0; 16];
                    for k in 0..16 {
                        m[k] = mat_arr[k]
                            .as_f64()
                            .unwrap_or(if k % 5 == 0 { 1.0 } else { 0.0 });
                    }
                    return Mat4 { m };
                }
            }
            let t = node
                .get("translation")
                .and_then(|v| v.as_arr())
                .map(|a| {
                    [
                        a.first().and_then(|x| x.as_f64()).unwrap_or(0.0),
                        a.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0),
                        a.get(2).and_then(|x| x.as_f64()).unwrap_or(0.0),
                    ]
                })
                .unwrap_or([0.0, 0.0, 0.0]);
            let r = node
                .get("rotation")
                .and_then(|v| v.as_arr())
                .map(|a| {
                    [
                        a.first().and_then(|x| x.as_f64()).unwrap_or(0.0),
                        a.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0),
                        a.get(2).and_then(|x| x.as_f64()).unwrap_or(0.0),
                        a.get(3).and_then(|x| x.as_f64()).unwrap_or(1.0),
                    ]
                })
                .unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let s = node
                .get("scale")
                .and_then(|v| v.as_arr())
                .map(|a| {
                    [
                        a.first().and_then(|x| x.as_f64()).unwrap_or(1.0),
                        a.get(1).and_then(|x| x.as_f64()).unwrap_or(1.0),
                        a.get(2).and_then(|x| x.as_f64()).unwrap_or(1.0),
                    ]
                })
                .unwrap_or([1.0, 1.0, 1.0]);
            Mat4::from_trs(t, r, s)
        };

        // Find root nodes from default scene (or nodes that are not children of any other node)
        let mut root_indices: Vec<usize> = Vec::new();
        let scene_idx = root.get("scene").and_then(|v| v.as_usize()).unwrap_or(0);
        if let Some(scenes) = root.get("scenes").and_then(|v| v.as_arr()) {
            if let Some(sc) = scenes.get(scene_idx).or_else(|| scenes.first()) {
                if let Some(snodes) = sc.get("nodes").and_then(|v| v.as_arr()) {
                    for sn in snodes {
                        if let Some(ni) = sn.as_usize() {
                            root_indices.push(ni);
                        }
                    }
                }
            }
        }
        if root_indices.is_empty() {
            let mut is_child = vec![false; nodes.len()];
            for n in nodes {
                if let Some(ch) = n.get("children").and_then(|v| v.as_arr()) {
                    for c in ch {
                        if let Some(ci) = c.as_usize() {
                            if ci < is_child.len() {
                                is_child[ci] = true;
                            }
                        }
                    }
                }
            }
            for (ni, &ch) in is_child.iter().enumerate() {
                if !ch {
                    root_indices.push(ni);
                }
            }
        }

        // Iterative DFS traversal with cycle guard
        let mut stack: Vec<(usize, Mat4, usize)> = root_indices
            .into_iter()
            .rev()
            .map(|ni| (ni, Mat4::IDENTITY, 0))
            .collect();
        while let Some((ni, parent_m, depth)) = stack.pop() {
            if depth > 64 {
                continue;
            }
            let Some(node) = nodes.get(ni) else { continue };
            let world = parent_m.mul(&node_local(node));
            if let Some(mi) = node.get("mesh").and_then(|v| v.as_usize()) {
                let raw_name = node.get("name").and_then(|v| v.as_str()).or_else(|| {
                    meshes
                        .get(mi)
                        .and_then(|m| m.get("name"))
                        .and_then(|v| v.as_str())
                });
                let pname = alloc_part_name(raw_name, mesh_instances.len());
                mesh_instances.push((mi, world, pname));
            }
            if let Some(children) = node.get("children").and_then(|v| v.as_arr()) {
                for c in children.iter().rev() {
                    if let Some(ci) = c.as_usize() {
                        stack.push((ci, world, depth + 1));
                    }
                }
            }
        }
    }
    if mesh_instances.is_empty() {
        for mi in 0..meshes.len() {
            let raw_name = meshes
                .get(mi)
                .and_then(|m| m.get("name"))
                .and_then(|v| v.as_str());
            let pname = alloc_part_name(raw_name, mi);
            mesh_instances.push((mi, Mat4::IDENTITY, pname));
        }
    }

    let mut mesh = Mesh::new(name);
    let mut all_have_uv = true;
    let mut all_have_color = true;

    // Decode all PBR materials from glTF `materials[]` (preserving baseColorFactor, metallic,
    // roughness, emissive, names, and per-material embedded PNG baseColorTextures).
    let mut decoded_imgs: BTreeMap<usize, Arc<Texture2D>> = BTreeMap::new();
    let textures_arr = root.get("textures").and_then(|v| v.as_arr());
    let images_arr = root.get("images").and_then(|v| v.as_arr());
    let mut parsed_mats: Vec<PbrMaterial> = Vec::new();
    if let Some(mats_arr) = root.get("materials").and_then(|v| v.as_arr()) {
        for (mi, jm) in mats_arr.iter().enumerate() {
            let mname = jm
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("mat_{mi}"));
            let pbr = jm.get("pbrMetallicRoughness");
            let mut albedo_tex: Option<Arc<Texture2D>> = None;
            if let Some(tex_idx) = pbr
                .and_then(|p| p.get("baseColorTexture"))
                .and_then(|t| t.get("index"))
                .and_then(|v| v.as_usize())
            {
                if let Some(img_idx) = textures_arr
                    .and_then(|ts| ts.get(tex_idx))
                    .and_then(|t| t.get("source"))
                    .and_then(|v| v.as_usize())
                {
                    if let Some(cached) = decoded_imgs.get(&img_idx) {
                        albedo_tex = Some(Arc::clone(cached));
                    } else if let Some(bv_idx) = images_arr
                        .and_then(|is| is.get(img_idx))
                        .and_then(|img| img.get("bufferView"))
                        .and_then(|v| v.as_usize())
                    {
                        if let Some(bv) = buffer_views.get(bv_idx) {
                            let b_off =
                                bv.get("byteOffset").and_then(|v| v.as_usize()).unwrap_or(0);
                            let b_len =
                                bv.get("byteLength").and_then(|v| v.as_usize()).unwrap_or(0);
                            if b_off
                                .checked_add(b_len)
                                .map_or(false, |end| end <= bin.len())
                            {
                                if let Ok(tex) = decode_png(&bin[b_off..b_off + b_len]) {
                                    let arc = Arc::new(tex);
                                    decoded_imgs.insert(img_idx, Arc::clone(&arc));
                                    albedo_tex = Some(arc);
                                }
                            }
                        }
                    }
                }
            }
            let base_color = pbr
                .and_then(|p| p.get("baseColorFactor"))
                .and_then(|v| v.as_arr())
                .map(|a| {
                    [
                        a.first()
                            .and_then(|x| x.as_f64())
                            .unwrap_or(1.0)
                            .clamp(0.0, 1.0) as f32,
                        a.get(1)
                            .and_then(|x| x.as_f64())
                            .unwrap_or(1.0)
                            .clamp(0.0, 1.0) as f32,
                        a.get(2)
                            .and_then(|x| x.as_f64())
                            .unwrap_or(1.0)
                            .clamp(0.0, 1.0) as f32,
                        a.get(3)
                            .and_then(|x| x.as_f64())
                            .unwrap_or(1.0)
                            .clamp(0.0, 1.0) as f32,
                    ]
                })
                .unwrap_or_else(|| {
                    if albedo_tex.is_some() {
                        [1.0, 1.0, 1.0, 1.0]
                    } else {
                        [0.74, 0.78, 0.84, 1.0]
                    }
                });
            let metallic = pbr
                .and_then(|p| p.get("metallicFactor"))
                .and_then(|v| v.as_f64())
                .map(|v| v.clamp(0.0, 1.0) as f32)
                .unwrap_or(if pbr.is_some() { 1.0 } else { 0.1 });
            let roughness = pbr
                .and_then(|p| p.get("roughnessFactor"))
                .and_then(|v| v.as_f64())
                .map(|v| v.clamp(0.0, 1.0) as f32)
                .unwrap_or(if pbr.is_some() { 1.0 } else { 0.6 });
            let emissive = jm
                .get("emissiveFactor")
                .and_then(|v| v.as_arr())
                .map(|a| {
                    [
                        a.first()
                            .and_then(|x| x.as_f64())
                            .unwrap_or(0.0)
                            .clamp(0.0, 1.0) as f32,
                        a.get(1)
                            .and_then(|x| x.as_f64())
                            .unwrap_or(0.0)
                            .clamp(0.0, 1.0) as f32,
                        a.get(2)
                            .and_then(|x| x.as_f64())
                            .unwrap_or(0.0)
                            .clamp(0.0, 1.0) as f32,
                    ]
                })
                .unwrap_or([0.0, 0.0, 0.0]);
            parsed_mats.push(PbrMaterial {
                name: mname,
                base_color,
                metallic,
                roughness,
                emissive,
                albedo_tex,
            });
        }
    }
    let mut fallback_mat_slot: Option<u16> = None;
    let mut any_prim_mat = false;
    let multi_part_scene = mesh_instances.len() > 1;
    let mut parsed_parts: Vec<String> = Vec::new();

    for (mi, world, pname) in mesh_instances {
        let Some(m) = meshes.get(mi) else { continue };
        let Some(prims) = m.get("primitives").and_then(|v| v.as_arr()) else {
            continue;
        };
        let mirrored = world.det3() < 0.0;
        let part_id = parsed_parts.len() as u16;
        let tri_start = mesh.tris.len();

        for prim in prims {
            let mode = prim.get("mode").and_then(|v| v.as_usize()).unwrap_or(4);
            if mode != 4 && mode != 5 && mode != 6 {
                continue; // skip POINTS / LINES
            }
            let Some(attrs) = prim.get("attributes") else {
                continue;
            };
            let Some(pos_idx) = attrs.get("POSITION").and_then(|v| v.as_usize()) else {
                continue;
            };
            let prim_mat_id: u16 = match prim.get("material").and_then(|v| v.as_usize()) {
                Some(idx) if idx < parsed_mats.len() => {
                    any_prim_mat = true;
                    idx as u16
                }
                _ => {
                    if let Some(slot) = fallback_mat_slot {
                        slot
                    } else {
                        let slot = parsed_mats.len() as u16;
                        parsed_mats.push(PbrMaterial::default());
                        fallback_mat_slot = Some(slot);
                        slot
                    }
                }
            };

            let raw_verts = read_accessor_vec3(pos_idx)?;
            let v_count = raw_verts.len();
            if v_count == 0 {
                continue;
            }

            let prim_uvs = attrs
                .get("TEXCOORD_0")
                .and_then(|v| v.as_usize())
                .and_then(|i| read_accessor_vec2(i).ok())
                .filter(|u| u.len() == v_count);
            if prim_uvs.is_none() {
                all_have_uv = false;
            }

            let prim_cols = attrs
                .get("COLOR_0")
                .and_then(|v| v.as_usize())
                .and_then(|i| read_accessor_colors(i).ok())
                .filter(|c| c.len() == v_count);
            if prim_cols.is_none() {
                all_have_color = false;
            }

            let base = mesh.verts.len();
            for p_local in &raw_verts {
                let p_w = world.transform_point(*p_local);
                // glTF Y-up -> HullYeah Z-up: (x, -z, y)
                mesh.verts.push(Vec3::new(p_w.x, -p_w.z, p_w.y));
            }
            if let Some(ref cols) = prim_cols {
                mesh.colors.extend_from_slice(cols);
            } else if !mesh.colors.is_empty() {
                mesh.colors
                    .extend(std::iter::repeat([1.0f32; 4]).take(v_count));
            }

            let raw_idxs: Vec<usize> =
                if let Some(idx_acc) = prim.get("indices").and_then(|v| v.as_usize()) {
                    read_accessor_indices(idx_acc)?
                } else {
                    (0..v_count).collect()
                };

            let mut emit_tri = |a: usize, b: usize, c: usize| {
                if a >= v_count || b >= v_count || c >= v_count {
                    return;
                }
                let (i0, i1, i2) = if mirrored { (a, c, b) } else { (a, b, c) };
                mesh.tris.push([base + i0, base + i1, base + i2]);
                mesh.tri_mat.push(prim_mat_id);
                if multi_part_scene {
                    mesh.tri_part.push(part_id);
                }
                if let Some(ref uvs) = prim_uvs {
                    mesh.uvs.push([uvs[i0], uvs[i1], uvs[i2]]);
                } else {
                    mesh.uvs.push([Vec2::ZERO; 3]);
                }
            };

            match mode {
                4 => {
                    for chunk in raw_idxs.chunks_exact(3) {
                        emit_tri(chunk[0], chunk[1], chunk[2]);
                    }
                }
                5 => {
                    // TRIANGLE_STRIP
                    for k in 0..raw_idxs.len().saturating_sub(2) {
                        if k % 2 == 0 {
                            emit_tri(raw_idxs[k], raw_idxs[k + 1], raw_idxs[k + 2]);
                        } else {
                            emit_tri(raw_idxs[k], raw_idxs[k + 2], raw_idxs[k + 1]);
                        }
                    }
                }
                6 => {
                    // TRIANGLE_FAN
                    if raw_idxs.len() >= 3 {
                        let root_v = raw_idxs[0];
                        for k in 1..(raw_idxs.len() - 1) {
                            emit_tri(root_v, raw_idxs[k], raw_idxs[k + 1]);
                        }
                    }
                }
                _ => {}
            }
        }
        if multi_part_scene && mesh.tris.len() > tri_start {
            parsed_parts.push(pname);
        }
    }

    if !all_have_uv {
        mesh.uvs.clear();
    }
    if !all_have_color || mesh.colors.len() != mesh.verts.len() {
        mesh.colors.clear();
    }

    if any_prim_mat {
        // Populate legacy `mesh.albedo_tex` from the first material that carries a decoded PNG
        mesh.albedo_tex = parsed_mats.iter().find_map(|m| m.albedo_tex.clone());
        mesh.materials = parsed_mats;
    } else {
        mesh.tri_mat.clear();
    }
    if parsed_parts.len() > 1 && mesh.tri_part.len() == mesh.tris.len() {
        mesh.part_names = parsed_parts;
    } else {
        mesh.tri_part.clear();
    }

    if mesh.tris.is_empty() {
        return Err("GLB contained no mesh triangles".into());
    }
    Ok(mesh)
}
