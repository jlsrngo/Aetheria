use super::*;

fn parse_ascii_numbers<T: std::str::FromStr>(text: &str) -> Vec<T> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<T>().ok())
        .collect()
}

fn find_block_payload<'a>(block: &'a str, key: &str) -> Option<&'a str> {
    let idx = block.find(key)?;
    let brace = block[idx..].find('{')? + idx;
    let mut depth = 0usize;
    for (off, ch) in block[brace..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let inner = &block[brace + 1..brace + off];
                    return Some(inner.find("a:").map(|ai| &inner[ai + 2..]).unwrap_or(inner));
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_ascii_lcl(body: &str, prop: &str) -> Option<[f64; 3]> {
    let needle = format!("\"{prop}\"");
    let mut search = 0usize;
    while let Some(rel) = body[search..].find(&needle) {
        let start = search + rel;
        let line_end = body[start..].find('\n').map(|i| start + i).unwrap_or(body.len());
        let line = &body[start..line_end];
        let nums: Vec<f64> = line
            .split(',')
            .filter_map(|t| t.trim().parse::<f64>().ok())
            .collect();
        if nums.len() >= 3 {
            let v = [nums[nums.len() - 3], nums[nums.len() - 2], nums[nums.len() - 1]];
            if v.iter().all(|n| n.is_finite()) {
                return Some(v);
            }
        }
        search = start + needle.len();
    }
    None
}

fn ascii_prop_f64(block: &str, name: &str) -> Option<f64> {
    let needle = format!("\"{name}\"");
    for line in block.lines() {
        if line.contains(&needle) {
            for tok in line
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|t| !t.is_empty())
                .rev()
            {
                if let Ok(v) = tok.trim_matches('"').parse::<f64>() {
                    if v.is_finite() {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

fn ascii_prop_str(block: &str, name: &str) -> Option<String> {
    let needle = format!("\"{name}\"");
    for line in block.lines() {
        if line.contains(&needle) {
            if let Some(last) = ascii_header_quoted(line).into_iter().last() {
                if !last.is_empty() && last != name {
                    return Some(last);
                }
            }
        }
    }
    None
}
fn ascii_prop_int(block: &str, name: &str) -> Option<i32> {
    let needle = format!("\"{name}\"");
    for line in block.lines() {
        if line.contains(&needle) {
            for tok in line
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|t| !t.is_empty())
                .rev()
            {
                if let Ok(v) = tok.trim_matches('"').parse::<i32>() {
                    return Some(v);
                }
            }
        }
    }
    None
}

fn ascii_header_id(header: &str, keyword: &str) -> Option<i64> {
    let rest = header.split(keyword).nth(1)?;
    let num: String = rest
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    num.parse::<i64>().ok()
}

fn ascii_header_quoted(header: &str) -> Vec<String> {
    header
        .split('"')
        .enumerate()
        .filter(|(i, _)| i % 2 == 1)
        .map(|(_, s)| s.to_string())
        .collect()
}

fn ascii_brace_end(text: &str, brace: usize) -> usize {
    let mut depth = 0usize;
    for (off, ch) in text[brace..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return brace + off + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

fn ascii_scan_blocks<'a>(text: &'a str, keyword: &str) -> Vec<(String, &'a str)> {
    let mut out = Vec::new();
    let mut search = 0usize;
    while let Some(rel) = text[search..].find(keyword) {
        let start = search + rel;
        let Some(brace_rel) = text[start..].find('{') else { break };
        let brace = start + brace_rel;
        let end = ascii_brace_end(text, brace);
        out.push((text[start..brace].to_string(), &text[brace..end]));
        search = end;
    }
    out
}

fn extract_ascii_fbx(text: &str) -> Result<ParsedFbxScene, String> {
    let mut raw_geoms: Vec<ParsedFbxGeom> = Vec::new();
    let mut models: Vec<ParsedFbxModel> = Vec::new();
    let mut model_id_by_name: HashMap<String, i64> = HashMap::new();
    let mut next_synthetic_id = -1000i64;
    for (header, body) in ascii_scan_blocks(text, "Model:") {
        let Some(name) = header.split("::").nth(1).and_then(|s| s.split('"').next()) else {
            continue;
        };
        let name = name.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let subtype = ascii_header_quoted(&header).last().cloned().unwrap_or_default();
        let id = ascii_header_id(&header, "Model:").unwrap_or_else(|| {
            next_synthetic_id -= 1;
            next_synthetic_id
        });
        let mut m = ParsedFbxModel::new(id, name.clone(), subtype);
        for prop_name in [
            "Lcl Translation",
            "Lcl Rotation",
            "Lcl Scaling",
            "PreRotation",
            "PostRotation",
            "RotationOffset",
            "RotationPivot",
            "ScalingOffset",
            "ScalingPivot",
            "GeometricTranslation",
            "GeometricRotation",
            "GeometricScaling",
        ] {
            if let Some(v) = parse_ascii_lcl(body, prop_name) {
                m.apply_prop(prop_name, v);
            }
        }
        model_id_by_name.entry(name).or_insert(id);
        models.push(m);
    }

    let mut materials_by_id: HashMap<i64, ParsedFbxMaterial> = HashMap::new();
    for (header, body) in ascii_scan_blocks(text, "Material:") {
        let Some(id) = ascii_header_id(&header, "Material:") else { continue };
        let mname = ascii_header_quoted(&header)
            .first()
            .map(|q| q.split("::").nth(1).unwrap_or(q.as_str()).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Material_{id}"));
        let mut mat = ParsedFbxMaterial {
            name: mname,
            ..Default::default()
        };
        if let Some(c) = parse_ascii_lcl(body, "DiffuseColor").or_else(|| parse_ascii_lcl(body, "Diffuse")) {
            mat.diffuse = [c[0] as f32, c[1] as f32, c[2] as f32, 1.0];
        }
        if let Some(e) = parse_ascii_lcl(body, "EmissiveColor").or_else(|| parse_ascii_lcl(body, "Emissive")) {
            mat.emissive = [e[0] as f32, e[1] as f32, e[2] as f32];
        }
        if let Some(r) = ascii_prop_f64(body, "Roughness") {
            mat.roughness = (r as f32).clamp(0.0, 1.0);
        } else if let Some(sh) = ascii_prop_f64(body, "Shininess").or_else(|| ascii_prop_f64(body, "ShininessExponent")) {
            mat.roughness = (1.0 - ((sh as f32).max(0.0).sqrt() / 10.0)).clamp(0.04, 1.0);
        }
        if let Some(mt) = ascii_prop_f64(body, "Metallic").or_else(|| ascii_prop_f64(body, "ReflectionFactor")) {
            mat.metallic = (mt as f32).clamp(0.0, 1.0);
        }
        materials_by_id.insert(id, mat);
    }

    for (header, body) in ascii_scan_blocks(text, "Geometry:") {
        if !header.contains("\"Mesh\"") {
            continue;
        }
        let mut verts = Vec::new();
        if let Some(vp) = find_block_payload(body, "Vertices:") {
            let nums: Vec<f64> = parse_ascii_numbers(vp);
            for c in nums.chunks_exact(3) {
                if !c[0].is_finite() || !c[1].is_finite() || !c[2].is_finite() {
                    return Err("FBX ASCII contains non-finite vertex".into());
                }
                verts.push(Vec3::new(c[0], c[1], c[2]));
            }
        }
        let poly_idx: Vec<i32> = find_block_payload(body, "PolygonVertexIndex:")
            .map(parse_ascii_numbers)
            .unwrap_or_default();

        let mut uv_layers: Vec<ParsedFbxUvLayer> = Vec::new();
        for (_uh, uv_blk) in ascii_scan_blocks(body, "LayerElementUV:") {
            let mapping = ascii_prop_str(uv_blk, "MappingInformationType")
                .map(|s| FbxElemMap::parse(&s))
                .unwrap_or_else(|| {
                    if uv_blk.contains("\"ByVertice\"") || uv_blk.contains("\"ByVertex\"") {
                        FbxElemMap::ByVertex
                    } else if uv_blk.contains("\"ByPolygon\"") {
                        FbxElemMap::ByPolygon
                    } else if uv_blk.contains("\"AllSame\"") {
                        FbxElemMap::AllSame
                    } else {
                        FbxElemMap::ByPolygonVertex
                    }
                });
            let mut layer_name = uv_blk
                .lines()
                .find_map(|l| l.trim().strip_prefix("Name:").map(|r| r.trim().trim_matches('"').to_string()))
                .unwrap_or_default();
            let uvs: Vec<[f32; 2]> = find_block_payload(uv_blk, "UV:")
                .map(|u_pay| {
                    parse_ascii_numbers::<f64>(u_pay)
                        .chunks_exact(2)
                        .map(|c| [c[0] as f32, c[1] as f32])
                        .collect()
                })
                .unwrap_or_default();
            let uv_idx: Vec<i32> = find_block_payload(uv_blk, "UVIndex:")
                .map(parse_ascii_numbers)
                .unwrap_or_default();
            if !uvs.is_empty() {
                if layer_name.is_empty() {
                    layer_name = if uv_layers.is_empty() {
                        "UVMap".to_string()
                    } else {
                        format!("UVMap.{}", uv_layers.len())
                    };
                }
                uv_layers.push(ParsedFbxUvLayer {
                    name: layer_name,
                    uvs,
                    uv_idx,
                    mapping,
                });
            }
        }

        let mut normals: Vec<Vec3> = Vec::new();
        let mut norm_idx: Vec<i32> = Vec::new();
        let mut norm_mapping = FbxElemMap::ByPolygonVertex;
        if let Some((_, n_blk)) = ascii_scan_blocks(body, "LayerElementNormal:").into_iter().next() {
            norm_mapping = if n_blk.contains("\"ByVertice\"") || n_blk.contains("\"ByVertex\"") {
                FbxElemMap::ByVertex
            } else if n_blk.contains("\"ByPolygon\"") {
                FbxElemMap::ByPolygon
            } else if n_blk.contains("\"AllSame\"") {
                FbxElemMap::AllSame
            } else {
                FbxElemMap::ByPolygonVertex
            };
            if let Some(n_pay) = find_block_payload(n_blk, "Normals:") {
                let nums: Vec<f64> = parse_ascii_numbers(n_pay);
                for c in nums.chunks_exact(3) {
                    if !c.iter().all(|v| v.is_finite()) {
                        return Err("FBX ASCII contains non-finite normal".into());
                    }
                    normals.push(Vec3::new(c[0], c[1], c[2]));
                }
            }
            if let Some(ni_pay) = find_block_payload(n_blk, "NormalsIndex:") {
                norm_idx = parse_ascii_numbers(ni_pay);
            }
        }

        let mut color_layers: Vec<ParsedFbxColorLayer> = Vec::new();
        for (_, c_blk) in ascii_scan_blocks(body, "LayerElementColor:") {
            let mapping = if c_blk.contains("\"ByVertice\"") || c_blk.contains("\"ByVertex\"") {
                FbxElemMap::ByVertex
            } else if c_blk.contains("\"ByPolygon\"") {
                FbxElemMap::ByPolygon
            } else if c_blk.contains("\"AllSame\"") {
                FbxElemMap::AllSame
            } else {
                FbxElemMap::ByPolygonVertex
            };
            let mut layer_name = c_blk
                .lines()
                .find_map(|l| l.trim().strip_prefix("Name:").map(|r| r.trim().trim_matches('"').to_string()))
                .unwrap_or_default();
            let colors: Vec<[f32; 4]> = find_block_payload(c_blk, "Colors:")
                .map(|pay| {
                    let nums = parse_ascii_numbers::<f64>(pay);
                    if nums.len() % 4 == 0 {
                        nums.chunks_exact(4)
                            .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32])
                            .collect()
                    } else {
                        nums.chunks_exact(3)
                            .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, 1.0])
                            .collect()
                    }
                })
                .unwrap_or_default();
            let col_idx: Vec<i32> = find_block_payload(c_blk, "ColorsIndex:")
                .or_else(|| find_block_payload(c_blk, "ColorIndex:"))
                .map(parse_ascii_numbers)
                .unwrap_or_default();
            if !colors.is_empty() {
                if layer_name.is_empty() {
                    layer_name = if color_layers.is_empty() {
                        "Col".to_string()
                    } else {
                        format!("Col.{}", color_layers.len())
                    };
                }
                color_layers.push(ParsedFbxColorLayer {
                    name: layer_name,
                    colors,
                    col_idx,
                    mapping,
                });
            }
        }

        let mut tangent_layer: Option<ParsedFbxTangentLayer> = None;
        if let Some((_, t_blk)) = ascii_scan_blocks(body, "LayerElementTangent:").into_iter().next() {
            let mapping = if t_blk.contains("\"ByVertice\"") || t_blk.contains("\"ByVertex\"") {
                FbxElemMap::ByVertex
            } else if t_blk.contains("\"AllSame\"") {
                FbxElemMap::AllSame
            } else {
                FbxElemMap::ByPolygonVertex
            };
            let tangents: Vec<[f64; 4]> = find_block_payload(t_blk, "Tangents:")
                .map(|pay| {
                    let nums = parse_ascii_numbers::<f64>(pay);
                    if nums.len() % 4 == 0 && !nums.is_empty() {
                        nums.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect()
                    } else {
                        nums.chunks_exact(3).map(|c| [c[0], c[1], c[2], 1.0]).collect()
                    }
                })
                .unwrap_or_default();
            let idx: Vec<i32> = find_block_payload(t_blk, "TangentsIndex:")
                .map(parse_ascii_numbers)
                .unwrap_or_default();
            if !tangents.is_empty() {
                tangent_layer = Some(ParsedFbxTangentLayer { tangents, idx, mapping });
            }
        }

        let mut mat_indices = Vec::new();
        let mut mat_mapping = FbxElemMap::ByPolygon;
        if let Some((_, m_blk)) = ascii_scan_blocks(body, "LayerElementMaterial:").into_iter().next() {
            if m_blk.contains("\"AllSame\"") {
                mat_mapping = FbxElemMap::AllSame;
            }
            if let Some(mp) = find_block_payload(m_blk, "Materials:") {
                mat_indices = parse_ascii_numbers(mp);
            }
        }

        if !verts.is_empty() && !poly_idx.is_empty() {
            let geom_name = header
                .split("::")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let geom_id = ascii_header_id(&header, "Geometry:").unwrap_or(0);
            raw_geoms.push(ParsedFbxGeom {
                id: geom_id,
                name: geom_name,
                verts,
                poly_idx,
                uv_layers,
                normals,
                norm_idx,
                norm_mapping,
                color_layers,
                tangent_layer,
                mat_indices,
                mat_mapping,
            });
        }
    }
    let mut anim_stacks: Vec<(i64, String)> = Vec::new();
    for (header, _body) in ascii_scan_blocks(text, "AnimationStack:") {
        if let Some(id) = ascii_header_id(&header, "AnimationStack:") {
            let sname = ascii_header_quoted(&header)
                .first()
                .map(|q| q.split("::").nth(1).unwrap_or(q.as_str()).trim().to_string())
                .unwrap_or_default();
            anim_stacks.push((id, sname));
        }
    }
    let mut anim_layers: HashSet<i64> = HashSet::new();
    for (header, _body) in ascii_scan_blocks(text, "AnimationLayer:") {
        if let Some(id) = ascii_header_id(&header, "AnimationLayer:") {
            anim_layers.insert(id);
        }
    }
    let takes_current = ascii_scan_blocks(text, "Takes:")
        .into_iter()
        .next()
        .and_then(|(_h, body)| {
            body.lines().find_map(|l| {
                let t = l.trim();
                t.strip_prefix("Current:")
                    .and_then(|r| ascii_header_quoted(r).into_iter().next())
                    .filter(|s| !s.is_empty())
            })
        });
    let mut deformers: HashMap<i64, (String, String)> = HashMap::new();
    let mut clusters_raw: HashMap<i64, ParsedFbxCluster> = HashMap::new();
    for (header, body) in ascii_scan_blocks(text, "Deformer:") {
        let Some(id) = ascii_header_id(&header, "Deformer:") else { continue };
        let quoted = ascii_header_quoted(&header);
        let subtype = quoted.last().cloned().unwrap_or_default();
        let dname = quoted
            .first()
            .map(|q| {
                q.split("::")
                    .nth(1)
                    .unwrap_or(q.as_str())
                    .trim()
                    .to_string()
            })
            .unwrap_or_default();
        deformers.insert(id, (dname, subtype.clone()));
        if subtype == "Cluster" {
            let indexes: Vec<i64> = find_block_payload(body, "Indexes:")
                .map(parse_ascii_numbers)
                .unwrap_or_default();
            let weights: Vec<f64> = find_block_payload(body, "Weights:")
                .map(parse_ascii_numbers)
                .unwrap_or_default();
            let transform_link = find_block_payload(body, "TransformLink:")
                .and_then(|p| fbx_mat16(&parse_ascii_numbers::<f64>(p)));
            clusters_raw.insert(
                id,
                ParsedFbxCluster {
                    bone_id: 0,
                    indexes,
                    weights,
                    transform_link,
                },
            );
        }
    }
    let mut bind_matrices: HashMap<i64, [f64; 16]> = HashMap::new();
    for (header, body) in ascii_scan_blocks(text, "Pose:") {
        if !header.contains("BindPose") {
            continue;
        }
        for (_ph, pbody) in ascii_scan_blocks(body, "PoseNode:") {
            let Some(node_line) = pbody
                .lines()
                .find(|l| l.trim_start().starts_with("Node:"))
            else {
                continue;
            };
            let Some(node_id) = node_line
                .trim_start()
                .strip_prefix("Node:")
                .and_then(|r| r.trim().split(',').next())
                .and_then(|n| n.trim().parse::<i64>().ok())
            else {
                continue;
            };
            if let Some(payload) = find_block_payload(pbody, "Matrix:") {
                if let Some(m) = fbx_mat16(&parse_ascii_numbers::<f64>(payload)) {
                    bind_matrices.insert(node_id, m);
                }
            }
        }
    }
    let mut curve_data: HashMap<i64, (Vec<f64>, Vec<f64>)> = HashMap::new();
    for (header, body) in ascii_scan_blocks(text, "AnimationCurve:") {
        let Some(id) = ascii_header_id(&header, "AnimationCurve:") else { continue };
        let times_raw: Vec<i64> = find_block_payload(body, "KeyTime:")
            .map(parse_ascii_numbers)
            .unwrap_or_default();
        let values: Vec<f64> = find_block_payload(body, "KeyValueFloat:")
            .map(parse_ascii_numbers)
            .unwrap_or_default();
        if !times_raw.is_empty() && !values.is_empty() {
            let times_sec: Vec<f64> = times_raw
                .iter()
                .map(|&t| t as f64 / FBX_KTIME_TICKS_PER_SEC)
                .collect();
            curve_data.insert(id, (times_sec, values));
        }
    }
    let mut conns: Vec<ParsedFbxConn> = Vec::new();
    for (_header, body) in ascii_scan_blocks(text, "Connections:") {
        for line in body.lines() {
            let trimmed = line.trim();
            let Some(rest) = trimmed.strip_prefix("C:") else { continue };
            let parts: Vec<String> = rest
                .split(',')
                .map(|p| p.trim().trim_matches('"').trim().to_string())
                .collect();
            if parts.len() < 3 {
                continue;
            }
            let (Ok(child), Ok(parent)) = (
                parts[1].parse::<i64>(),
                parts[2].parse::<i64>(),
            ) else {
                continue;
            };
            conns.push(ParsedFbxConn {
                kind: parts[0].clone(),
                child,
                parent,
                property: parts.get(3).cloned(),
            });
        }
    }
    let model_by_id: HashMap<i64, &ParsedFbxModel> = models.iter().map(|m| (m.id, m)).collect();
    let mut model_parent: HashMap<i64, i64> = HashMap::new();
    let mut geom_to_model: HashMap<i64, i64> = HashMap::new();
    let mut model_mats: HashMap<i64, Vec<ParsedFbxMaterial>> = HashMap::new();
    for c in conns.iter().filter(|c| c.kind == "OO") {
        if model_by_id.contains_key(&c.child) && model_by_id.contains_key(&c.parent) {
            model_parent.entry(c.child).or_insert(c.parent);
        } else if model_by_id.contains_key(&c.parent) {
            if let Some(mat) = materials_by_id.get(&c.child) {
                model_mats.entry(c.parent).or_default().push(mat.clone());
            } else {
                geom_to_model.entry(c.child).or_insert(c.parent);
            }
        }
    }
    let out: Vec<(ParsedFbxGeom, [f64; 16], Vec<ParsedFbxMaterial>)> = raw_geoms
        .into_iter()
        .map(|g| {
            let mid_opt = geom_to_model
                .get(&g.id)
                .copied()
                .or_else(|| model_id_by_name.get(&g.name).copied());
            let mat4 = if let Some(mid) = mid_opt {
                let world = resolve_model_world_matrix(mid, &model_by_id, &model_parent);
                let gm = model_by_id
                    .get(&mid)
                    .map(|m| m.geometric_matrix())
                    .unwrap_or_else(fbx_m4_identity);
                fbx_m4_mul(&world, &gm)
            } else {
                fbx_m4_identity()
            };
            let mats = mid_opt
                .and_then(|mid| model_mats.get(&mid).cloned())
                .unwrap_or_default();
            (g, mat4, mats)
        })
        .collect();
    let geom_index_by_id: HashMap<i64, usize> = out
        .iter()
        .enumerate()
        .map(|(i, (g, _, _))| (g.id, i))
        .collect();
    let gs_block = ascii_scan_blocks(text, "GlobalSettings:");
    let axis = gs_block
        .first()
        .and_then(|(_h, body)| {
            let coord = ascii_prop_int(body, "CoordAxis")?;
            let front = ascii_prop_int(body, "FrontAxis")?;
            let up = ascii_prop_int(body, "UpAxis")?;
            FbxAxisDecl::new(
                coord,
                ascii_prop_int(body, "CoordAxisSign").unwrap_or(1) as f64,
                front,
                ascii_prop_int(body, "FrontAxisSign").unwrap_or(1) as f64,
                up,
                ascii_prop_int(body, "UpAxisSign").unwrap_or(1) as f64,
            )
        });
    let unit_scale = gs_block
        .first()
        .and_then(|(_h, body)| ascii_prop_f64(body, "UnitScaleFactor"))
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|u| u / 100.0)
        .unwrap_or(1.0);
    let (bones, clusters_by_geom, curves) = resolve_fbx_rig(
        &models,
        &deformers,
        &clusters_raw,
        &bind_matrices,
        &curve_data,
        &anim_stacks,
        &anim_layers,
        takes_current.as_deref(),
        &conns,
        &geom_index_by_id,
        axis,
        unit_scale,
    );
    Ok(ParsedFbxScene {
        geoms: out,
        bones,
        clusters_by_geom,
        curves,
        axis,
        unit_scale,
    })
}

pub fn write_fbx_ascii_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    write_fbx_ascii_bytes_with_unit(mesh, Unit::Meter)
}

pub fn write_fbx_ascii_bytes_with_unit(mesh: &PolyMesh, unit: Unit) -> Result<Vec<u8>, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] FBX export: empty mesh".into());
    }
    let has_vnorm =
        mesh.vertex_normals.len() == mesh.verts.len() && !mesh.vertex_normals.is_empty();
    let any_mat = !mesh.materials.is_empty() || mesh.faces.iter().any(|f| f.mat_id > 0);
    let unit_scale_factor = unit.meters_per_unit() * 100.0;

    let fmt = |v: f64| -> String { format!("{v}") };
    let mut s = String::new();
    s.push_str("; FBX 7.4.0 project file\n");
    s.push_str("FBXHeaderExtension:  {\n    FBXHeaderVersion: 1003\n    FBXVersion: 7400\n}\n");
    s.push_str("GlobalSettings:  {\n    Version: 1000\n    Properties70:  {\n");
    s.push_str("        P: \"UpAxis\", \"int\", \"Integer\", \"\", 2\n");
    s.push_str("        P: \"UpAxisSign\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str("        P: \"FrontAxis\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str("        P: \"FrontAxisSign\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str("        P: \"CoordAxis\", \"int\", \"Integer\", \"\", 0\n");
    s.push_str("        P: \"CoordAxisSign\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str(&format!(
        "        P: \"UnitScaleFactor\", \"double\", \"Number\", \"\", {}\n",
        fmt(unit_scale_factor)
    ));
    s.push_str("    }\n}\n");
    s.push_str("Documents:  {\n    Count: 1\n    Document: 3900000, \"Unnamed\", \"Scene\" {\n        RootNode: 0\n    }\n}\n");
    s.push_str("References:  {\n}\n");
    s.push_str("Objects:  {\n");

    s.push_str("    Geometry: 3900100, \"Geometry::Mesh\", \"Mesh\" {\n");
    let vert_nums: Vec<String> = mesh
        .verts
        .iter()
        .flat_map(|v| [fmt(v.x), fmt(v.y), fmt(v.z)])
        .collect();
    s.push_str(&format!(
        "        Vertices: *{} {{ a: {} }}\n",
        vert_nums.len(),
        vert_nums.join(",")
    ));
    let mut poly_vals: Vec<String> = Vec::new();
    for f in &mesh.faces {
        let n = f.verts.len();
        for (i, &vi) in f.verts.iter().enumerate() {
            poly_vals.push(if i + 1 == n {
                (-(vi as i64) - 1).to_string()
            } else {
                vi.to_string()
            });
        }
    }
    s.push_str(&format!(
        "        PolygonVertexIndex: *{} {{ a: {} }}\n",
        poly_vals.len(),
        poly_vals.join(",")
    ));
    s.push_str("        LayerElementNormal: 0 {\n");
    s.push_str("            Version: 101\n            Name: \"\"\n");
    s.push_str("            MappingInformationType: \"ByPolygonVertex\"\n");
    s.push_str("            ReferenceInformationType: \"Direct\"\n");
    let mut norm_nums: Vec<String> = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fn_ = mesh.face_normal(fi);
        let fn_unit = if fn_.len_sq() > 1e-18 { fn_.normalized() } else { Vec3::Z };
        for (k, &vi) in f.verts.iter().enumerate() {
            let n = if f.corner_normals.len() == f.verts.len() {
                let cn = f.corner_normals[k];
                if cn.len_sq() > 1e-18 { cn.normalized() } else { fn_unit }
            } else if has_vnorm {
                let vn = mesh.vertex_normals[vi];
                if vn.len_sq() > 1e-18 { vn.normalized() } else { fn_unit }
            } else {
                fn_unit
            };
            norm_nums.push(fmt(n.x));
            norm_nums.push(fmt(n.y));
            norm_nums.push(fmt(n.z));
        }
    }
    s.push_str(&format!(
        "            Normals: *{} {{ a: {} }}\n",
        norm_nums.len(),
        norm_nums.join(",")
    ));
    s.push_str("        }\n");

    let mut uv_sets: Vec<(String, Vec<&[[f32; 2]]>)> = Vec::new();
    if !mesh.uv_layers.is_empty() {
        let mut names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
        if let Some(act) = &mesh.active_uv_layer {
            if let Some(pos) = names.iter().position(|n| n == act) {
                let active_nm = names.remove(pos);
                names.insert(0, active_nm);
            }
        }
        for nm in names {
            if let Some(per_face) = mesh.uv_layers.get(&nm) {
                if per_face.len() == mesh.faces.len()
                    && per_face.iter().zip(&mesh.faces).all(|(u, f)| u.len() == f.verts.len())
                {
                    let refs: Vec<&[[f32; 2]]> = per_face.iter().map(|v| v.as_slice()).collect();
                    uv_sets.push((nm, refs));
                }
            }
        }
    }
    if uv_sets.is_empty() && mesh.faces.iter().all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len()) {
        let nm = mesh.active_uv_layer.clone().unwrap_or_else(|| "UVMap".to_string());
        let refs: Vec<&[[f32; 2]]> = mesh.faces.iter().map(|f| f.uvs.as_slice()).collect();
        uv_sets.push((nm, refs));
    }
    for (li, (lname, per_face)) in uv_sets.iter().enumerate() {
        s.push_str(&format!("        LayerElementUV: {li} {{\n"));
        s.push_str(&format!("            Version: 101\n            Name: \"{lname}\"\n"));
        s.push_str("            MappingInformationType: \"ByPolygonVertex\"\n");
        s.push_str("            ReferenceInformationType: \"IndexToDirect\"\n");
        let mut uv_nums: Vec<String> = Vec::new();
        let mut uv_idx: Vec<String> = Vec::new();
        for fuvs in per_face {
            for uv in *fuvs {
                uv_idx.push((uv_nums.len() / 2).to_string());
                uv_nums.push(fmt(uv[0] as f64));
                uv_nums.push(fmt(uv[1] as f64));
            }
        }
        s.push_str(&format!(
            "            UV: *{} {{ a: {} }}\n",
            uv_nums.len(),
            uv_nums.join(",")
        ));
        s.push_str(&format!(
            "            UVIndex: *{} {{ a: {} }}\n",
            uv_idx.len(),
            uv_idx.join(",")
        ));
        s.push_str("        }\n");
    }

    let mut color_sets: Vec<(String, Vec<&[[f32; 4]]>)> = Vec::new();
    if !mesh.color_layers.is_empty() {
        for (nm, per_face) in &mesh.color_layers {
            if per_face.len() == mesh.faces.len()
                && per_face.iter().zip(&mesh.faces).all(|(c, f)| c.len() == f.verts.len())
            {
                let refs: Vec<&[[f32; 4]]> = per_face.iter().map(|v| v.as_slice()).collect();
                color_sets.push((nm.clone(), refs));
            }
        }
    }
    if color_sets.is_empty() && mesh.faces.iter().all(|f| !f.colors.is_empty() && f.colors.len() == f.verts.len()) {
        let nm = mesh.active_color_layer.clone().unwrap_or_else(|| "Col".to_string());
        let refs: Vec<&[[f32; 4]]> = mesh.faces.iter().map(|f| f.colors.as_slice()).collect();
        color_sets.push((nm, refs));
    }
    for (ci, (cname, per_face)) in color_sets.iter().enumerate() {
        s.push_str(&format!("        LayerElementColor: {ci} {{\n"));
        s.push_str(&format!("            Version: 101\n            Name: \"{cname}\"\n"));
        s.push_str("            MappingInformationType: \"ByPolygonVertex\"\n");
        s.push_str("            ReferenceInformationType: \"IndexToDirect\"\n");
        let mut col_nums: Vec<String> = Vec::new();
        let mut col_idx: Vec<String> = Vec::new();
        for fcols in per_face {
            for c in *fcols {
                col_idx.push((col_nums.len() / 4).to_string());
                col_nums.push(fmt(c[0] as f64));
                col_nums.push(fmt(c[1] as f64));
                col_nums.push(fmt(c[2] as f64));
                col_nums.push(fmt(c[3] as f64));
            }
        }
        s.push_str(&format!(
            "            Colors: *{} {{ a: {} }}\n",
            col_nums.len(),
            col_nums.join(",")
        ));
        s.push_str(&format!(
            "            ColorIndex: *{} {{ a: {} }}\n",
            col_idx.len(),
            col_idx.join(",")
        ));
        s.push_str("        }\n");
    }

    if any_mat {
        let mat_vals: Vec<String> = mesh.faces.iter().map(|f| f.mat_id.to_string()).collect();
        s.push_str("        LayerElementMaterial: 0 {\n");
        s.push_str("            Version: 101\n            Name: \"\"\n");
        s.push_str("            MappingInformationType: \"ByPolygon\"\n");
        s.push_str("            ReferenceInformationType: \"IndexToDirect\"\n");
        s.push_str(&format!(
            "            Materials: *{} {{ a: {} }}\n",
            mat_vals.len(),
            mat_vals.join(",")
        ));
        s.push_str("        }\n");
    }
    s.push_str("    }\n");

    s.push_str("    Model: 3900200, \"Model::Mesh\", \"Mesh\" {\n");
    s.push_str("        Version: 232\n");
    s.push_str("        Properties70:  {\n");
    s.push_str("            P: \"Lcl Translation\", \"Lcl Translation\", \"\", \"A\", 0, 0, 0\n");
    s.push_str("            P: \"Lcl Rotation\", \"Lcl Rotation\", \"\", \"A\", 0, 0, 0\n");
    s.push_str("            P: \"Lcl Scaling\", \"Lcl Scaling\", \"\", \"A\", 1, 1, 1\n");
    s.push_str("        }\n");
    s.push_str("        Shading: 1\n");
    s.push_str("        Culling: \"CullingOff\"\n");
    s.push_str("    }\n");

    let mut used_mats: Vec<u16> = Vec::new();
    if any_mat {
        for mid in 0..mesh.materials.len() {
            used_mats.push(mid as u16);
        }
        for f in &mesh.faces {
            if !used_mats.contains(&f.mat_id) {
                used_mats.push(f.mat_id);
            }
        }
        for &mid in &used_mats {
            let mat_opt = mesh.materials.get(mid as usize);
            let raw_name = mat_opt
                .map(|m| m.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("Material_{mid}"));
            let safe: String = raw_name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
                .collect();
            let node_id = 3900300i64 + mid as i64;
            let (col, em, met, rgh) = mat_opt
                .map(|m| (m.color, m.emissive, m.metallic, m.roughness))
                .unwrap_or(([0.78, 0.80, 0.84, 1.0], [0.0, 0.0, 0.0], 0.0, 0.55));
            s.push_str(&format!(
                "    Material: {node_id}, \"Material::{safe}\", \"\" {{\n        Version: 102\n        Properties70:  {{\n            P: \"DiffuseColor\", \"Color\", \"\", \"A\", {}, {}, {}\n            P: \"EmissiveColor\", \"Color\", \"\", \"A\", {}, {}, {}\n            P: \"Metallic\", \"double\", \"Number\", \"\", {}\n            P: \"Roughness\", \"double\", \"Number\", \"\", {}\n        }}\n    }}\n",
                col[0], col[1], col[2], em[0], em[1], em[2], met, rgh
            ));
        }
    }
    s.push_str("}\n");

    s.push_str("Connections:  {\n");
    s.push_str("    C: \"OO\", 3900100, 3900200\n");
    s.push_str("    C: \"OO\", 3900200, 0\n");
    if any_mat {
        for &mid in &used_mats {
            s.push_str(&format!("    C: \"OO\", {}, 3900200\n", 3900300i64 + mid as i64));
        }
    }
    s.push_str("}\n");
    s.push_str("Takes:  {\n    Current: \"\"\n}\n");
    Ok(s.into_bytes())
}

fn bin_fbx_node<F: FnOnce(&mut Vec<u8>)>(
    buf: &mut Vec<u8>,
    name: &str,
    props: &[(u8, Vec<u8>)],
    children: Option<F>,
) {
    let header_pos = buf.len();
    buf.extend_from_slice(&[0u8; 13]);
    buf[header_pos + 12] = name.len() as u8;
    buf.extend_from_slice(name.as_bytes());
    let prop_start = buf.len();
    for (ty, payload) in props {
        buf.push(*ty);
        buf.extend_from_slice(payload);
    }
    let prop_len = (buf.len() - prop_start) as u32;
    if let Some(f) = children {
        f(buf);
        buf.extend_from_slice(&[0u8; 13]);
    }
    let end_off = buf.len() as u32;
    buf[header_pos..header_pos + 4].copy_from_slice(&end_off.to_le_bytes());
    buf[header_pos + 4..header_pos + 8].copy_from_slice(&(props.len() as u32).to_le_bytes());
    buf[header_pos + 8..header_pos + 12].copy_from_slice(&prop_len.to_le_bytes());
}

fn fbx_p_i32(v: i32) -> (u8, Vec<u8>) {
    (b'I', v.to_le_bytes().to_vec())
}
fn fbx_p_i64(v: i64) -> (u8, Vec<u8>) {
    (b'L', v.to_le_bytes().to_vec())
}
fn fbx_p_f64(v: f64) -> (u8, Vec<u8>) {
    (b'D', v.to_le_bytes().to_vec())
}
fn fbx_p_bool(v: u8) -> (u8, Vec<u8>) {
    (b'C', vec![v])
}
fn fbx_p_str_raw(s: &[u8]) -> (u8, Vec<u8>) {
    let mut out = Vec::with_capacity(4 + s.len());
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s);
    (b'S', out)
}
fn fbx_p_str(s: &str) -> (u8, Vec<u8>) {
    fbx_p_str_raw(s.as_bytes())
}
fn fbx_p_bin_name(name: &str, class: &str) -> (u8, Vec<u8>) {
    let mut s = Vec::with_capacity(name.len() + 2 + class.len());
    s.extend_from_slice(name.as_bytes());
    s.extend_from_slice(&[0u8, 1u8]);
    s.extend_from_slice(class.as_bytes());
    fbx_p_str_raw(&s)
}
fn fbx_p_raw(r: &[u8]) -> (u8, Vec<u8>) {
    let mut out = Vec::with_capacity(4 + r.len());
    out.extend_from_slice(&(r.len() as u32).to_le_bytes());
    out.extend_from_slice(r);
    (b'R', out)
}
fn fbx_p_f64_arr(vals: &[f64]) -> (u8, Vec<u8>) {
    let raw_len = vals.len() * 8;
    let mut out = Vec::with_capacity(12 + raw_len);
    out.extend_from_slice(&(vals.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(raw_len as u32).to_le_bytes());
    for &v in vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
    (b'd', out)
}
fn fbx_p_i32_arr(vals: &[i32]) -> (u8, Vec<u8>) {
    let raw_len = vals.len() * 4;
    let mut out = Vec::with_capacity(12 + raw_len);
    out.extend_from_slice(&(vals.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(raw_len as u32).to_le_bytes());
    for &v in vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
    (b'i', out)
}
fn fbx_prop70_int(buf: &mut Vec<u8>, name: &str, v: i32) {
    let no_c: Option<fn(&mut Vec<u8>)> = None;
    bin_fbx_node(
        buf,
        "P",
        &[fbx_p_str(name), fbx_p_str("int"), fbx_p_str("Integer"), fbx_p_str(""), fbx_p_i32(v)],
        no_c,
    );
}
fn fbx_prop70_f64(buf: &mut Vec<u8>, name: &str, ptype: &str, label: &str, v: f64) {
    let no_c: Option<fn(&mut Vec<u8>)> = None;
    bin_fbx_node(
        buf,
        "P",
        &[fbx_p_str(name), fbx_p_str(ptype), fbx_p_str(label), fbx_p_str(""), fbx_p_f64(v)],
        no_c,
    );
}

pub fn write_fbx_binary_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    write_fbx_binary_bytes_with_unit(mesh, Unit::Meter)
}

pub fn write_fbx_binary_bytes_with_unit(mesh: &PolyMesh, unit: Unit) -> Result<Vec<u8>, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] FBX export: empty mesh".into());
    }
    let has_vnorm =
        mesh.vertex_normals.len() == mesh.verts.len() && !mesh.vertex_normals.is_empty();
    let any_mat = !mesh.materials.is_empty() || mesh.faces.iter().any(|f| f.mat_id > 0);
    let unit_scale_factor = unit.meters_per_unit() * 100.0;
    let no_c: Option<fn(&mut Vec<u8>)> = None;

    let verts_f64: Vec<f64> = mesh.verts.iter().flat_map(|v| [v.x, v.y, v.z]).collect();
    let mut poly_i32: Vec<i32> = Vec::new();
    for f in &mesh.faces {
        let n = f.verts.len();
        for (i, &vi) in f.verts.iter().enumerate() {
            poly_i32.push(if i + 1 == n { -(vi as i32) - 1 } else { vi as i32 });
        }
    }

    let mut norm_f64: Vec<f64> = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fn_ = mesh.face_normal(fi);
        let fn_unit = if fn_.len_sq() > 1e-18 { fn_.normalized() } else { Vec3::Z };
        for (k, &vi) in f.verts.iter().enumerate() {
            let n = if f.corner_normals.len() == f.verts.len() {
                let cn = f.corner_normals[k];
                if cn.len_sq() > 1e-18 { cn.normalized() } else { fn_unit }
            } else if has_vnorm {
                let vn = mesh.vertex_normals[vi];
                if vn.len_sq() > 1e-18 { vn.normalized() } else { fn_unit }
            } else {
                fn_unit
            };
            norm_f64.extend_from_slice(&[n.x, n.y, n.z]);
        }
    }

    let mut uv_sets: Vec<(String, Vec<&[[f32; 2]]>)> = Vec::new();
    if !mesh.uv_layers.is_empty() {
        let mut names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
        if let Some(act) = &mesh.active_uv_layer {
            if let Some(pos) = names.iter().position(|n| n == act) {
                let active_nm = names.remove(pos);
                names.insert(0, active_nm);
            }
        }
        for nm in names {
            if let Some(per_face) = mesh.uv_layers.get(&nm) {
                if per_face.len() == mesh.faces.len()
                    && per_face.iter().zip(&mesh.faces).all(|(u, f)| u.len() == f.verts.len())
                {
                    let refs: Vec<&[[f32; 2]]> = per_face.iter().map(|v| v.as_slice()).collect();
                    uv_sets.push((nm, refs));
                }
            }
        }
    }
    if uv_sets.is_empty()
        && mesh.faces.iter().all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len())
    {
        let nm = mesh.active_uv_layer.clone().unwrap_or_else(|| "UVMap".to_string());
        let refs: Vec<&[[f32; 2]]> = mesh.faces.iter().map(|f| f.uvs.as_slice()).collect();
        uv_sets.push((nm, refs));
    }

    let mut color_sets: Vec<(String, Vec<&[[f32; 4]]>)> = Vec::new();
    if !mesh.color_layers.is_empty() {
        for (nm, per_face) in &mesh.color_layers {
            if per_face.len() == mesh.faces.len()
                && per_face.iter().zip(&mesh.faces).all(|(c, f)| c.len() == f.verts.len())
            {
                let refs: Vec<&[[f32; 4]]> = per_face.iter().map(|v| v.as_slice()).collect();
                color_sets.push((nm.clone(), refs));
            }
        }
    }
    if color_sets.is_empty()
        && mesh.faces.iter().all(|f| !f.colors.is_empty() && f.colors.len() == f.verts.len())
    {
        let nm = mesh.active_color_layer.clone().unwrap_or_else(|| "Col".to_string());
        let refs: Vec<&[[f32; 4]]> = mesh.faces.iter().map(|f| f.colors.as_slice()).collect();
        color_sets.push((nm, refs));
    }

    let mut used_mats: Vec<u16> = Vec::new();
    if any_mat {
        for mid in 0..mesh.materials.len() {
            used_mats.push(mid as u16);
        }
        for f in &mesh.faces {
            if !used_mats.contains(&f.mat_id) {
                used_mats.push(f.mat_id);
            }
        }
    }

    let mut bin = Vec::with_capacity(4096 + verts_f64.len() * 8 + norm_f64.len() * 8);
    bin.extend_from_slice(FBX_BINARY_MAGIC);
    bin.extend_from_slice(&[0x1A, 0x00]);
    bin.extend_from_slice(&7400u32.to_le_bytes());

    bin_fbx_node(&mut bin, "FBXHeaderExtension", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "FBXHeaderVersion", &[fbx_p_i32(1003)], no_c);
        bin_fbx_node(b, "FBXVersion", &[fbx_p_i32(7400)], no_c);
        bin_fbx_node(b, "EncryptionType", &[fbx_p_i32(0)], no_c);
        bin_fbx_node(b, "Creator", &[fbx_p_str("Aetheria Geometry Kernel")], no_c);
    }));
    bin_fbx_node(&mut bin, "FileId", &[fbx_p_raw(&[0x41u8; 16])], no_c);
    bin_fbx_node(&mut bin, "CreationTime", &[fbx_p_str("1970-01-01 00:00:00:000")], no_c);
    bin_fbx_node(&mut bin, "Creator", &[fbx_p_str("Aetheria Geometry Kernel")], no_c);

    bin_fbx_node(&mut bin, "GlobalSettings", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "Version", &[fbx_p_i32(1000)], no_c);
        bin_fbx_node(b, "Properties70", &[], Some(|pb: &mut Vec<u8>| {
            fbx_prop70_int(pb, "UpAxis", 2);
            fbx_prop70_int(pb, "UpAxisSign", 1);
            fbx_prop70_int(pb, "FrontAxis", 1);
            fbx_prop70_int(pb, "FrontAxisSign", 1);
            fbx_prop70_int(pb, "CoordAxis", 0);
            fbx_prop70_int(pb, "CoordAxisSign", 1);
            fbx_prop70_int(pb, "OriginalUpAxis", 2);
            fbx_prop70_int(pb, "OriginalUpAxisSign", 1);
            fbx_prop70_f64(pb, "UnitScaleFactor", "double", "Number", unit_scale_factor);
            fbx_prop70_f64(pb, "OriginalUnitScaleFactor", "double", "Number", unit_scale_factor);
        }));
    }));

    bin_fbx_node(&mut bin, "Documents", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "Count", &[fbx_p_i32(1)], no_c);
        bin_fbx_node(b, "Document", &[fbx_p_i64(3900000), fbx_p_bin_name("Scene", "Scene"), fbx_p_str("Scene")], Some(|db: &mut Vec<u8>| {
            bin_fbx_node(db, "RootNode", &[fbx_p_i64(0)], no_c);
        }));
    }));
    bin_fbx_node(&mut bin, "References", &[], Some(|_: &mut Vec<u8>| {}));

    let def_count = 3 + if used_mats.is_empty() { 0 } else { 1 };
    bin_fbx_node(&mut bin, "Definitions", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "Version", &[fbx_p_i32(100)], no_c);
        bin_fbx_node(b, "Count", &[fbx_p_i32(def_count)], no_c);
        bin_fbx_node(b, "ObjectType", &[fbx_p_str("GlobalSettings")], Some(|ob: &mut Vec<u8>| {
            bin_fbx_node(ob, "Count", &[fbx_p_i32(1)], no_c);
        }));
        bin_fbx_node(b, "ObjectType", &[fbx_p_str("Geometry")], Some(|ob: &mut Vec<u8>| {
            bin_fbx_node(ob, "Count", &[fbx_p_i32(1)], no_c);
        }));
        bin_fbx_node(b, "ObjectType", &[fbx_p_str("Model")], Some(|ob: &mut Vec<u8>| {
            bin_fbx_node(ob, "Count", &[fbx_p_i32(1)], no_c);
        }));
        if !used_mats.is_empty() {
            bin_fbx_node(b, "ObjectType", &[fbx_p_str("Material")], Some(|ob: &mut Vec<u8>| {
                bin_fbx_node(ob, "Count", &[fbx_p_i32(used_mats.len() as i32)], no_c);
            }));
        }
    }));

    bin_fbx_node(&mut bin, "Objects", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(
            b,
            "Geometry",
            &[fbx_p_i64(3900100), fbx_p_bin_name("Mesh", "Geometry"), fbx_p_str("Mesh")],
            Some(|gb: &mut Vec<u8>| {
                bin_fbx_node(gb, "GeometryVersion", &[fbx_p_i32(124)], no_c);
                bin_fbx_node(gb, "Vertices", &[fbx_p_f64_arr(&verts_f64)], no_c);
                bin_fbx_node(gb, "PolygonVertexIndex", &[fbx_p_i32_arr(&poly_i32)], no_c);

                bin_fbx_node(gb, "LayerElementNormal", &[fbx_p_i32(0)], Some(|nb: &mut Vec<u8>| {
                    bin_fbx_node(nb, "Version", &[fbx_p_i32(101)], no_c);
                    bin_fbx_node(nb, "Name", &[fbx_p_str("")], no_c);
                    bin_fbx_node(nb, "MappingInformationType", &[fbx_p_str("ByPolygonVertex")], no_c);
                    bin_fbx_node(nb, "ReferenceInformationType", &[fbx_p_str("Direct")], no_c);
                    bin_fbx_node(nb, "Normals", &[fbx_p_f64_arr(&norm_f64)], no_c);
                }));

                for (li, (lname, per_face)) in uv_sets.iter().enumerate() {
                    let mut uv_f64 = Vec::new();
                    let mut uv_idx = Vec::new();
                    for fuvs in per_face {
                        for uv in *fuvs {
                            uv_idx.push((uv_f64.len() / 2) as i32);
                            uv_f64.push(uv[0] as f64);
                            uv_f64.push(uv[1] as f64);
                        }
                    }
                    bin_fbx_node(gb, "LayerElementUV", &[fbx_p_i32(li as i32)], Some(|ub: &mut Vec<u8>| {
                        bin_fbx_node(ub, "Version", &[fbx_p_i32(101)], no_c);
                        bin_fbx_node(ub, "Name", &[fbx_p_str(lname)], no_c);
                        bin_fbx_node(ub, "MappingInformationType", &[fbx_p_str("ByPolygonVertex")], no_c);
                        bin_fbx_node(ub, "ReferenceInformationType", &[fbx_p_str("IndexToDirect")], no_c);
                        bin_fbx_node(ub, "UV", &[fbx_p_f64_arr(&uv_f64)], no_c);
                        bin_fbx_node(ub, "UVIndex", &[fbx_p_i32_arr(&uv_idx)], no_c);
                    }));
                }

                for (ci, (cname, per_face)) in color_sets.iter().enumerate() {
                    let mut col_f64 = Vec::new();
                    let mut col_idx = Vec::new();
                    for fcols in per_face {
                        for c in *fcols {
                            col_idx.push((col_f64.len() / 4) as i32);
                            col_f64.extend_from_slice(&[c[0] as f64, c[1] as f64, c[2] as f64, c[3] as f64]);
                        }
                    }
                    bin_fbx_node(gb, "LayerElementColor", &[fbx_p_i32(ci as i32)], Some(|cb: &mut Vec<u8>| {
                        bin_fbx_node(cb, "Version", &[fbx_p_i32(101)], no_c);
                        bin_fbx_node(cb, "Name", &[fbx_p_str(cname)], no_c);
                        bin_fbx_node(cb, "MappingInformationType", &[fbx_p_str("ByPolygonVertex")], no_c);
                        bin_fbx_node(cb, "ReferenceInformationType", &[fbx_p_str("IndexToDirect")], no_c);
                        bin_fbx_node(cb, "Colors", &[fbx_p_f64_arr(&col_f64)], no_c);
                        bin_fbx_node(cb, "ColorIndex", &[fbx_p_i32_arr(&col_idx)], no_c);
                    }));
                }

                if any_mat {
                    let mat_vals: Vec<i32> = mesh.faces.iter().map(|f| f.mat_id as i32).collect();
                    bin_fbx_node(gb, "LayerElementMaterial", &[fbx_p_i32(0)], Some(|mb: &mut Vec<u8>| {
                        bin_fbx_node(mb, "Version", &[fbx_p_i32(101)], no_c);
                        bin_fbx_node(mb, "Name", &[fbx_p_str("")], no_c);
                        bin_fbx_node(mb, "MappingInformationType", &[fbx_p_str("ByPolygon")], no_c);
                        bin_fbx_node(mb, "ReferenceInformationType", &[fbx_p_str("IndexToDirect")], no_c);
                        bin_fbx_node(mb, "Materials", &[fbx_p_i32_arr(&mat_vals)], no_c);
                    }));
                }

                let emit_smoothing = !mesh.sharp_faces.is_empty();
                if emit_smoothing {
                    let sm_vals: Vec<i32> = (0..mesh.faces.len())
                        .map(|fi| if mesh.is_face_sharp(fi) { 0 } else { 1 })
                        .collect();
                    bin_fbx_node(gb, "LayerElementSmoothing", &[fbx_p_i32(0)], Some(|sb: &mut Vec<u8>| {
                        bin_fbx_node(sb, "Version", &[fbx_p_i32(102)], no_c);
                        bin_fbx_node(sb, "Name", &[fbx_p_str("")], no_c);
                        bin_fbx_node(sb, "MappingInformationType", &[fbx_p_str("ByPolygon")], no_c);
                        bin_fbx_node(sb, "ReferenceInformationType", &[fbx_p_str("Direct")], no_c);
                        bin_fbx_node(sb, "Smoothing", &[fbx_p_i32_arr(&sm_vals)], no_c);
                    }));
                }

                bin_fbx_node(gb, "Layer", &[fbx_p_i32(0)], Some(|lb: &mut Vec<u8>| {
                    bin_fbx_node(lb, "Version", &[fbx_p_i32(100)], no_c);
                    bin_fbx_node(lb, "LayerElement", &[], Some(|eb: &mut Vec<u8>| {
                        bin_fbx_node(eb, "Type", &[fbx_p_str("LayerElementNormal")], no_c);
                        bin_fbx_node(eb, "TypedIndex", &[fbx_p_i32(0)], no_c);
                    }));
                    for li in 0..uv_sets.len() {
                        bin_fbx_node(lb, "LayerElement", &[], Some(|eb: &mut Vec<u8>| {
                            bin_fbx_node(eb, "Type", &[fbx_p_str("LayerElementUV")], no_c);
                            bin_fbx_node(eb, "TypedIndex", &[fbx_p_i32(li as i32)], no_c);
                        }));
                    }
                    for ci in 0..color_sets.len() {
                        bin_fbx_node(lb, "LayerElement", &[], Some(|eb: &mut Vec<u8>| {
                            bin_fbx_node(eb, "Type", &[fbx_p_str("LayerElementColor")], no_c);
                            bin_fbx_node(eb, "TypedIndex", &[fbx_p_i32(ci as i32)], no_c);
                        }));
                    }
                    if any_mat {
                        bin_fbx_node(lb, "LayerElement", &[], Some(|eb: &mut Vec<u8>| {
                            bin_fbx_node(eb, "Type", &[fbx_p_str("LayerElementMaterial")], no_c);
                            bin_fbx_node(eb, "TypedIndex", &[fbx_p_i32(0)], no_c);
                        }));
                    }
                    if emit_smoothing {
                        bin_fbx_node(lb, "LayerElement", &[], Some(|eb: &mut Vec<u8>| {
                            bin_fbx_node(eb, "Type", &[fbx_p_str("LayerElementSmoothing")], no_c);
                            bin_fbx_node(eb, "TypedIndex", &[fbx_p_i32(0)], no_c);
                        }));
                    }
                }));
            }),
        );

        bin_fbx_node(
            b,
            "Model",
            &[fbx_p_i64(3900200), fbx_p_bin_name("Mesh", "Model"), fbx_p_str("Mesh")],
            Some(|mb: &mut Vec<u8>| {
                bin_fbx_node(mb, "Version", &[fbx_p_i32(232)], no_c);
                bin_fbx_node(mb, "Properties70", &[], Some(|pb: &mut Vec<u8>| {
                    for prop in ["Lcl Translation", "Lcl Rotation"] {
                        bin_fbx_node(pb, "P", &[
                            fbx_p_str(prop), fbx_p_str(prop), fbx_p_str(""), fbx_p_str("A"),
                            fbx_p_f64(0.0), fbx_p_f64(0.0), fbx_p_f64(0.0),
                        ], no_c);
                    }
                    bin_fbx_node(pb, "P", &[
                        fbx_p_str("Lcl Scaling"), fbx_p_str("Lcl Scaling"), fbx_p_str(""), fbx_p_str("A"),
                        fbx_p_f64(1.0), fbx_p_f64(1.0), fbx_p_f64(1.0),
                    ], no_c);
                }));
                bin_fbx_node(mb, "MultiLayer", &[fbx_p_i32(0)], no_c);
                bin_fbx_node(mb, "MultiTake", &[fbx_p_i32(0)], no_c);
                bin_fbx_node(mb, "Shading", &[fbx_p_bool(1)], no_c);
                bin_fbx_node(mb, "Culling", &[fbx_p_str("CullingOff")], no_c);
            }),
        );

        if any_mat {
            for &mid in &used_mats {
                let mat_opt = mesh.materials.get(mid as usize);
                let raw_name = mat_opt
                    .map(|m| m.name.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| format!("Material_{mid}"));
                let safe: String = raw_name
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
                    .collect();
                let node_id = 3900300i64 + mid as i64;
                let (col, em, met, rgh) = mat_opt
                    .map(|m| (m.color, m.emissive, m.metallic, m.roughness))
                    .unwrap_or(([0.78, 0.80, 0.84, 1.0], [0.0, 0.0, 0.0], 0.0, 0.55));
                bin_fbx_node(
                    b,
                    "Material",
                    &[fbx_p_i64(node_id), fbx_p_bin_name(&safe, "Material"), fbx_p_str("")],
                    Some(|mb: &mut Vec<u8>| {
                        bin_fbx_node(mb, "Version", &[fbx_p_i32(102)], no_c);
                        bin_fbx_node(mb, "Properties70", &[], Some(|pb: &mut Vec<u8>| {
                            bin_fbx_node(pb, "P", &[
                                fbx_p_str("DiffuseColor"), fbx_p_str("Color"), fbx_p_str(""), fbx_p_str("A"),
                                fbx_p_f64(col[0] as f64), fbx_p_f64(col[1] as f64), fbx_p_f64(col[2] as f64),
                            ], no_c);
                            bin_fbx_node(pb, "P", &[
                                fbx_p_str("EmissiveColor"), fbx_p_str("Color"), fbx_p_str(""), fbx_p_str("A"),
                                fbx_p_f64(em[0] as f64), fbx_p_f64(em[1] as f64), fbx_p_f64(em[2] as f64),
                            ], no_c);
                            fbx_prop70_f64(pb, "Metallic", "double", "Number", met as f64);
                            fbx_prop70_f64(pb, "Roughness", "double", "Number", rgh as f64);
                        }));
                    }),
                );
            }
        }
    }));

    bin_fbx_node(&mut bin, "Connections", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "C", &[fbx_p_str("OO"), fbx_p_i64(3900100), fbx_p_i64(3900200)], no_c);
        bin_fbx_node(b, "C", &[fbx_p_str("OO"), fbx_p_i64(3900200), fbx_p_i64(0)], no_c);
        if any_mat {
            for &mid in &used_mats {
                bin_fbx_node(
                    b,
                    "C",
                    &[fbx_p_str("OO"), fbx_p_i64(3900300i64 + mid as i64), fbx_p_i64(3900200)],
                    no_c,
                );
            }
        }
    }));
    bin_fbx_node(&mut bin, "Takes", &[], Some(|b: &mut Vec<u8>| {
        bin_fbx_node(b, "Current", &[fbx_p_str("")], no_c);
    }));
    bin.extend_from_slice(&[0u8; 13]);
    Ok(bin)
}

fn extract_fbx_scene(bytes: &[u8], max_bytes: usize) -> Result<ParsedFbxScene, String> {
    if bytes.len() > max_bytes {
        return Err(format!("FBX exceeds max size ({max_bytes} bytes)"));
    }
    if bytes.starts_with(FBX_BINARY_MAGIC) {
        extract_binary_fbx(bytes)
    } else {
        let text = std::str::from_utf8(bytes).map_err(|e| format!("FBX ASCII invalid UTF-8: {e}"))?;
        extract_ascii_fbx(text)
    }
}

fn build_fbx_mesh(
    geoms: Vec<(ParsedFbxGeom, [f64; 16], Vec<ParsedFbxMaterial>)>,
    max_faces: usize,
    axis: Option<FbxAxisDecl>,
    unit_scale: f64,
) -> Result<(PolyMesh, Vec<Vec<Option<usize>>>), String> {
    if geoms.is_empty() {
        return Err("FBX contained no mesh geometry".into());
    }
    let resolve_elem_idx = |mapping: FbxElemMap, idx_arr: &[i32], vi: usize, pvi: usize, face_idx: usize| -> usize {
        let raw_i = match mapping {
            FbxElemMap::ByVertex => vi,
            FbxElemMap::ByPolygon => face_idx,
            FbxElemMap::AllSame => 0,
            FbxElemMap::ByPolygonVertex => pvi,
        };
        if !idx_arr.is_empty() && !matches!(mapping, FbxElemMap::AllSame) {
            idx_arr.get(raw_i).copied().unwrap_or(-1).max(0) as usize
        } else {
            raw_i
        }
    };

    let mut mesh = PolyMesh::new();
    let mut normal_acc: Vec<Vec3> = Vec::new();
    let mut normal_cnt: Vec<u32> = Vec::new();
    let mut tangent_acc: Vec<[f64; 4]> = Vec::new();
    let mut tangent_cnt: Vec<u32> = Vec::new();
    let mut vert_maps: Vec<Vec<Option<usize>>> = Vec::with_capacity(geoms.len());
    let mut face_uv_maps: BTreeMap<String, Vec<Vec<[f32; 2]>>> = BTreeMap::new();
    let mut uv_layer_order: Vec<String> = Vec::new();
    let mut face_col_maps: BTreeMap<String, Vec<Vec<[f32; 4]>>> = BTreeMap::new();
    let mut col_layer_order: Vec<String> = Vec::new();

    for (geom, mat4, mats) in geoms {
        let mat_base = mesh.materials.len();
        for pm in mats {
            mesh.materials.push(Material {
                name: pm.name,
                color: pm.diffuse,
                metallic: pm.metallic,
                roughness: pm.roughness,
                emissive: pm.emissive,
                ..Material::default()
            });
        }
        let nmat3 = fbx_m4_normal_mat3(&mat4);
        let mut bb = Aabb::empty();
        let shifted: Vec<Vec3> = geom
            .verts
            .iter()
            .map(|&v| {
                let p = fbx_m4_transform_point(&mat4, v);
                let p = axis.map(|a| a.convert(p)).unwrap_or(p) * unit_scale;
                bb.include(p);
                p
            })
            .collect();
        let extent = bb.size().len();
        let quant = if bb.is_valid() && extent.is_finite() && extent > 0.0 {
            (1e5 / extent.clamp(1e-12, 1.0)).min(1e12)
        } else {
            1e5
        };
        let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(shifted.len());
        let mut vert_map: Vec<Option<usize>> = vec![None; shifted.len()];
        let mut cur_verts: SmallVec<[usize; 4]> = SmallVec::new();
        let mut cur_uvs: Vec<Vec<[f32; 2]>> = vec![Vec::new(); geom.uv_layers.len()];
        let mut cur_cols: Vec<Vec<[f32; 4]>> = vec![Vec::new(); geom.color_layers.len()];
        let mut cur_cns: Vec<Vec3> = Vec::new();
        let mut face_idx = 0usize;

        for uv_l in &geom.uv_layers {
            if !uv_layer_order.contains(&uv_l.name) {
                uv_layer_order.push(uv_l.name.clone());
                let prev_faces = mesh.faces.len();
                let mut rows = Vec::with_capacity(prev_faces);
                for f in &mesh.faces {
                    rows.push(vec![[0.0, 0.0]; f.verts.len()]);
                }
                face_uv_maps.insert(uv_l.name.clone(), rows);
            }
        }
        for col_l in &geom.color_layers {
            if !col_layer_order.contains(&col_l.name) {
                col_layer_order.push(col_l.name.clone());
                let prev_faces = mesh.faces.len();
                let mut rows = Vec::with_capacity(prev_faces);
                for f in &mesh.faces {
                    rows.push(vec![[1.0, 1.0, 1.0, 1.0]; f.verts.len()]);
                }
                face_col_maps.insert(col_l.name.clone(), rows);
            }
        }

        for (pvi, &raw_i) in geom.poly_idx.iter().enumerate() {
            let is_end = raw_i < 0;
            let vi = if is_end { (!raw_i) as usize } else { raw_i as usize };
            if vi >= shifted.len() {
                return Err(format!("FBX vertex index {vi} out of range"));
            }
            let p = shifted[vi];
            let key = (
                (p.x * quant).round() as i64,
                (p.y * quant).round() as i64,
                (p.z * quant).round() as i64,
            );
            let mapped = *weld.entry(key).or_insert_with(|| mesh.add_vert(p));
            if vert_map[vi].is_none() {
                vert_map[vi] = Some(mapped);
            }
            let corner_normal = if !geom.normals.is_empty() {
                let ni = resolve_elem_idx(geom.norm_mapping, &geom.norm_idx, vi, pvi, face_idx);
                geom.normals.get(ni).copied().map(|n| {
                    let q = fbx_m3_transform_dir(&nmat3, n);
                    axis.map(|a| a.convert(q)).unwrap_or(q)
                })
            } else {
                None
            };
            if let Some(n) = corner_normal {
                if normal_acc.len() <= mapped {
                    normal_acc.resize(mapped + 1, Vec3::ZERO);
                    normal_cnt.resize(mapped + 1, 0);
                }
                normal_acc[mapped] = normal_acc[mapped] + n;
                normal_cnt[mapped] += 1;
            }
            if let Some(tl) = &geom.tangent_layer {
                let ti = resolve_elem_idx(tl.mapping, &tl.idx, vi, pvi, face_idx);
                if let Some(&t_raw) = tl.tangents.get(ti) {
                    let tv = fbx_m3_transform_dir(&nmat3, Vec3::new(t_raw[0], t_raw[1], t_raw[2]));
                    let tv = axis.map(|a| a.convert(tv)).unwrap_or(tv);
                    let tv = if tv.len_sq() > 1e-18 { tv.normalized() } else { Vec3::X };
                    if tangent_acc.len() <= mapped {
                        tangent_acc.resize(mapped + 1, [0.0; 4]);
                        tangent_cnt.resize(mapped + 1, 0);
                    }
                    tangent_acc[mapped][0] += tv.x;
                    tangent_acc[mapped][1] += tv.y;
                    tangent_acc[mapped][2] += tv.z;
                    tangent_acc[mapped][3] += t_raw[3];
                    tangent_cnt[mapped] += 1;
                }
            }
            if cur_verts.last().copied() != Some(mapped) {
                cur_verts.push(mapped);
                for (li, uvl) in geom.uv_layers.iter().enumerate() {
                    let ui = resolve_elem_idx(uvl.mapping, &uvl.uv_idx, vi, pvi, face_idx);
                    if let Some(&uv) = uvl.uvs.get(ui) {
                        cur_uvs[li].push(uv);
                    }
                }
                for (ci, coll) in geom.color_layers.iter().enumerate() {
                    let ki = resolve_elem_idx(coll.mapping, &coll.col_idx, vi, pvi, face_idx);
                    if let Some(&col) = coll.colors.get(ki) {
                        cur_cols[ci].push(col);
                    }
                }
                if let Some(n) = corner_normal {
                    cur_cns.push(if n.len_sq() > 1e-18 { n.normalized() } else { n });
                }
            }
            if is_end {
                if cur_verts.len() >= 3 && cur_verts.first() == cur_verts.last() {
                    cur_verts.pop();
                    for uvec in &mut cur_uvs {
                        uvec.pop();
                    }
                    for cvec in &mut cur_cols {
                        cvec.pop();
                    }
                    cur_cns.pop();
                }
                if cur_verts.len() >= 3 {
                    if mesh.faces.len() >= max_faces {
                        return Err(format!("FBX exceeds max face budget ({max_faces})"));
                    }
                    let mut f = Face::new(std::mem::take(&mut cur_verts), mesh.alloc_lineage(), 0)
                        .with_tag("imported");
                    let ncorners = f.verts.len();
                    if let Some(first_uvs) = cur_uvs.first() {
                        if first_uvs.len() == ncorners {
                            f.uvs = first_uvs.clone();
                        }
                    }
                    for (name, rows) in &mut face_uv_maps {
                        let matched = geom
                            .uv_layers
                            .iter()
                            .enumerate()
                            .find(|(_, l)| &l.name == name)
                            .and_then(|(li, _)| (cur_uvs[li].len() == ncorners).then(|| cur_uvs[li].clone()));
                        rows.push(matched.unwrap_or_else(|| vec![[0.0, 0.0]; ncorners]));
                    }
                    if let Some(first_cols) = cur_cols.first() {
                        if first_cols.len() == ncorners {
                            f.colors = first_cols.clone();
                        }
                    }
                    for (name, rows) in &mut face_col_maps {
                        let matched = geom
                            .color_layers
                            .iter()
                            .enumerate()
                            .find(|(_, l)| &l.name == name)
                            .and_then(|(ci, _)| (cur_cols[ci].len() == ncorners).then(|| cur_cols[ci].clone()));
                        rows.push(matched.unwrap_or_else(|| vec![[1.0, 1.0, 1.0, 1.0]; ncorners]));
                    }
                    if cur_cns.len() == ncorners {
                        f.corner_normals = std::mem::take(&mut cur_cns);
                    }
                    let mat_slot = if geom.mat_mapping == FbxElemMap::AllSame {
                        geom.mat_indices.first().copied()
                    } else {
                        geom.mat_indices.get(face_idx).copied()
                    };
                    if let Some(mid) = mat_slot {
                        f.mat_id = (mat_base + mid.max(0) as usize) as u16;
                    } else if mat_base > 0 && mat_base < mesh.materials.len() {
                        f.mat_id = mat_base as u16;
                    }
                    mesh.faces.push(f);
                }
                cur_verts.clear();
                for uvec in &mut cur_uvs {
                    uvec.clear();
                }
                for cvec in &mut cur_cols {
                    cvec.clear();
                }
                cur_cns.clear();
                face_idx += 1;
            }
        }
        vert_maps.push(vert_map);
    }
    if let Some(first_uv) = uv_layer_order.first() {
        mesh.active_uv_layer = Some(first_uv.clone());
        mesh.uv_layers = face_uv_maps;
    }
    if let Some(first_col) = col_layer_order.first() {
        mesh.active_color_layer = Some(first_col.clone());
        mesh.color_layers = face_col_maps;
    }
    if normal_cnt.iter().any(|&c| c > 0) {
        mesh.vertex_normals = (0..mesh.verts.len())
            .map(|i| {
                let a = normal_acc.get(i).copied().unwrap_or(Vec3::ZERO);
                if a.len_sq() > 1e-18 { a.normalized() } else { Vec3::ZERO }
            })
            .collect();
    }
    if tangent_cnt.iter().any(|&c| c > 0) {
        let mut quats = Vec::with_capacity(mesh.verts.len());
        for i in 0..mesh.verts.len() {
            let cnt = tangent_cnt.get(i).copied().unwrap_or(0);
            if cnt > 0 {
                let a = tangent_acc[i];
                let tv = Vec3::new(a[0], a[1], a[2]);
                let tv = if tv.len_sq() > 1e-18 { tv.normalized() } else { Vec3::X };
                let w = if (a[3] / cnt as f64) < 0.0 { -1.0 } else { 1.0 };
                quats.push([tv.x, tv.y, tv.z, w]);
            } else {
                quats.push([1.0, 0.0, 0.0, 1.0]);
            }
        }
        mesh.named_attributes.attributes.insert(
            "tangent".into(),
            NamedAttribute::new("tangent", AttributeDomain::Point, AttributeStorage::Quaternion(quats)),
        );
    }
    if mesh.faces.is_empty() {
        return Err("FBX contained no valid polygon faces".into());
    }
    if axis.is_some_and(|a| a.det_sign() < 0.0) {
        mesh.flip_winding();
    }
    let inv = crate::invariants::MeshInvariants::compute(&mesh);
    if inv.boundary_edges == 0 && inv.signed_volume < 0.0 {
        mesh.flip_winding();
    }
    Ok((mesh, vert_maps))
}

pub fn read_fbx_bytes_with_limits(
    bytes: &[u8],
    max_bytes: usize,
    max_faces: usize,
) -> Result<PolyMesh, String> {
    let scene = extract_fbx_scene(bytes, max_bytes)?;
    Ok(build_fbx_mesh(scene.geoms, max_faces, scene.axis, scene.unit_scale)?.0)
}

pub fn read_fbx_rigged_bytes_with_limits(
    bytes: &[u8],
    max_bytes: usize,
    max_faces: usize,
) -> Result<FbxRiggedMesh, String> {
    let scene = extract_fbx_scene(bytes, max_bytes)?;
    let ParsedFbxScene {
        geoms,
        bones,
        clusters_by_geom,
        curves,
        axis,
        unit_scale,
    } = scene;
    let (mesh, vert_maps) = build_fbx_mesh(geoms, max_faces, axis, unit_scale)?;
    let mut skin_weights: Vec<FbxSkinWeight> = Vec::new();
    let mut geom_keys: Vec<usize> = clusters_by_geom.keys().copied().collect();
    geom_keys.sort_unstable();
    for gi in geom_keys {
        let Some(vert_map) = vert_maps.get(gi) else { continue };
        for cluster in &clusters_by_geom[&gi] {
            for (k, &raw_idx) in cluster.indexes.iter().enumerate() {
                let Some(&weight) = cluster.weights.get(k) else { continue };
                if !weight.is_finite() || weight == 0.0 {
                    continue;
                }
                let Ok(vi) = usize::try_from(raw_idx) else { continue };
                let Some(Some(vertex)) = vert_map.get(vi).copied() else {
                    continue;
                };
                skin_weights.push(FbxSkinWeight {
                    vertex,
                    bone_id: cluster.bone_id,
                    weight,
                });
            }
        }
    }
    Ok(FbxRiggedMesh {
        mesh,
        bones,
        skin_weights,
        animations: curves,
    })
}


