
use crate::math::{Aabb, Vec3};
use crate::mesh::{Face, PolyMesh};
use smallvec::SmallVec;
use std::collections::{BTreeMap, HashMap};

fn usd_m4_identity() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

fn usd_m4_mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0f64; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

fn usd_m4_translate(t: [f64; 3]) -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        t[0], t[1], t[2], 1.0,
    ]
}

fn usd_m4_scale(s: [f64; 3]) -> [f64; 16] {
    [
        s[0], 0.0, 0.0, 0.0,
        0.0, s[1], 0.0, 0.0,
        0.0, 0.0, s[2], 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

fn usd_m4_rot_xyz(deg: [f64; 3]) -> [f64; 16] {
    let (rx, ry, rz) = (deg[0].to_radians(), deg[1].to_radians(), deg[2].to_radians());
    let (sx, cx) = (rx.sin(), rx.cos());
    let (sy, cy) = (ry.sin(), ry.cos());
    let (sz, cz) = (rz.sin(), rz.cos());
    [
        cz * cy,
        sz * cy,
        -sy,
        0.0,
        cz * sy * sx - sz * cx,
        sz * sy * sx + cz * cx,
        cy * sx,
        0.0,
        cz * sy * cx + sz * sx,
        sz * sy * cx - cz * sx,
        cy * cx,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

fn usd_m4_inverse(m: &[f64; 16]) -> Option<[f64; 16]> {
    let mut aug = [[0.0f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            aug[r][c] = m[c * 4 + r];
        }
        aug[r][4 + r] = 1.0;
    }
    for col in 0..4 {
        let mut piv = col;
        let mut best = aug[col][col].abs();
        for r in col + 1..4 {
            let v = aug[r][col].abs();
            if v > best {
                best = v;
                piv = r;
            }
        }
        if best < 1e-18 {
            return None;
        }
        aug.swap(col, piv);
        let div = aug[col][col];
        for j in 0..8 {
            aug[col][j] /= div;
        }
        for r in 0..4 {
            if r != col {
                let f = aug[r][col];
                for j in 0..8 {
                    aug[r][j] -= f * aug[col][j];
                }
            }
        }
    }
    let mut out = [0.0f64; 16];
    for r in 0..4 {
        for c in 0..4 {
            out[c * 4 + r] = aug[r][4 + c];
        }
    }
    Some(out)
}

fn usd_m4_transform_pt(m: &[f64; 16], v: Vec3) -> Vec3 {
    Vec3::new(
        m[0] * v.x + m[4] * v.y + m[8] * v.z + m[12],
        m[1] * v.x + m[5] * v.y + m[9] * v.z + m[13],
        m[2] * v.x + m[6] * v.y + m[10] * v.z + m[14],
    )
}

fn usd_m4_normal_mat3(m: &[f64; 16]) -> [f64; 9] {
    let (a00, a01, a02) = (m[0], m[4], m[8]);
    let (a10, a11, a12) = (m[1], m[5], m[9]);
    let (a20, a21, a22) = (m[2], m[6], m[10]);
    let c00 = a11 * a22 - a12 * a21;
    let c01 = -(a10 * a22 - a12 * a20);
    let c02 = a10 * a21 - a11 * a20;
    let c10 = -(a01 * a22 - a02 * a21);
    let c11 = a00 * a22 - a02 * a20;
    let c12 = -(a00 * a21 - a01 * a20);
    let c20 = a01 * a12 - a02 * a11;
    let c21 = -(a00 * a12 - a02 * a10);
    let c22 = a00 * a11 - a01 * a10;
    let det = a00 * c00 + a01 * c01 + a02 * c02;
    let sign = if det < 0.0 { -1.0 } else { 1.0 };
    [
        c00 * sign, c01 * sign, c02 * sign,
        c10 * sign, c11 * sign, c12 * sign,
        c20 * sign, c21 * sign, c22 * sign,
    ]
}

fn usd_m3_dir(n3: &[f64; 9], v: Vec3) -> Vec3 {
    Vec3::new(
        n3[0] * v.x + n3[1] * v.y + n3[2] * v.z,
        n3[3] * v.x + n3[4] * v.y + n3[5] * v.z,
        n3[6] * v.x + n3[7] * v.y + n3[8] * v.z,
    )
}

fn parse_tuples(inner: &str) -> Result<Vec<Vec<f64>>, String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let b = inner.as_bytes();
    while i < b.len() {
        if b[i] == b'(' {
            let start = i + 1;
            let mut end = start;
            while end < b.len() && b[end] != b')' {
                end += 1;
            }
            if end < b.len() {
                let mut vals: Vec<f64> = Vec::new();
                for tok in inner[start..end].split(',') {
                    let tok = tok.trim();
                    if tok.is_empty() {
                        return Err("USDA tuple contains an empty entry".into());
                    }
                    vals.push(
                        tok.parse::<f64>()
                            .map_err(|_| format!("USDA invalid numeric token '{tok}'"))?,
                    );
                }
                if vals.is_empty() {
                    return Err("USDA empty tuple in array".into());
                }
                out.push(vals);
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    Ok(out)
}

fn extract_bracket_array<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    let mut search = 0usize;
    while let Some(rel) = body[search..].find(key) {
        let pos = search + rel;
        let prev_ok = pos == 0
            || body.as_bytes()[pos - 1].is_ascii_whitespace()
            || body.as_bytes()[pos - 1] == b':';
        let after = &body[pos + key.len()..];
        let after_trim = after.trim_start();
        if prev_ok && after_trim.starts_with('=') {
            if let Some(eq_rest) = after_trim.strip_prefix('=') {
                if let Some(lb) = eq_rest.find('[') {
                    if let Some(rb) = eq_rest[lb + 1..].find(']') {
                        return Some(&eq_rest[lb + 1..lb + 1 + rb]);
                    }
                }
            }
        }
        search = pos + key.len();
    }
    None
}

fn extract_attr_interp(body: &str, key: &str) -> Option<String> {
    let mut search = 0usize;
    while let Some(rel) = body[search..].find(key) {
        let pos = search + rel;
        let prev_ok = pos == 0 || body.as_bytes()[pos - 1].is_ascii_whitespace();
        let after = &body[pos + key.len()..];
        let after_trim = after.trim_start();
        if prev_ok && (after_trim.starts_with('=') || after_trim.starts_with(".timeSamples")) {
            let close_pos = if after_trim.starts_with(".timeSamples") {
                after_trim.find('{').and_then(|b| {
                    let mut d = 0usize;
                    for (off, ch) in after_trim[b..].char_indices() {
                        match ch {
                            '{' => d += 1,
                            '}' => {
                                d -= 1;
                                if d == 0 {
                                    return Some(b + off + 1);
                                }
                            }
                            _ => {}
                        }
                    }
                    None
                })
            } else {
                after_trim.find(']').map(|i| i + 1)
            };
            if let Some(end_off) = close_pos {
                let tail = after_trim[end_off..].trim_start();
                if let Some(meta_rest) = tail.strip_prefix('(') {
                    if let Some(close_m) = meta_rest.find(')') {
                        let meta = &meta_rest[..close_m];
                        if let Some(ir) = meta.find("interpolation") {
                            let rest = &meta[ir + "interpolation".len()..];
                            if let Some(eq) = rest.find('=') {
                                let q = rest[eq + 1..].trim();
                                if let Some(inner) = q.strip_prefix('"').and_then(|s| s.split('"').next()) {
                                    return Some(inner.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
        search = pos + key.len();
    }
    None
}

fn extract_timesample_array_at<'a>(body: &'a str, key: &str, sample_index: usize) -> Option<&'a str> {
    let idx = body.find(key)?;
    let brace = body[idx..].find('{')? + idx;
    let mut depth = 0usize;
    let mut close = body.len();
    for (off, ch) in body[brace..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = brace + off;
                    break;
                }
            }
            _ => {}
        }
    }
    let block = &body[brace + 1..close];
    let mut entries: Vec<(f64, &'a str)> = Vec::new();
    let mut cur = 0usize;
    while let Some(col_rel) = block[cur..].find(':') {
        let col = cur + col_rel;
        let line_start = block[..col].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let t_tok = block[line_start..col].trim();
        let after = &block[col + 1..];
        let Some(lb_rel) = after.find('[') else {
            cur = col + 1;
            continue;
        };
        let lb = col + 1 + lb_rel;
        let Some(rb_rel) = block[lb + 1..].find(']') else { break };
        let rb = lb + 1 + rb_rel;
        if let Ok(t) = t_tok.parse::<f64>() {
            entries.push((t, &block[lb + 1..rb]));
        }
        cur = rb + 1;
    }
    if entries.is_empty() {
        let lb = block.find('[')?;
        let rb = block[lb + 1..].find(']')? + lb + 1;
        return Some(&block[lb + 1..rb]);
    }
    entries.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(entries[sample_index.min(entries.len() - 1)].1)
}

fn extract_xform_vec3(body: &str, key: &str) -> Option<[f64; 3]> {
    for needle in [format!("{key} ="), format!("{key}=")] {
        if let Some(found) = body.find(&needle) {
            let start = found + needle.len();
            let rest = &body[start..];
            let lp = rest.find('(')?;
            let rp = rest[lp..].find(')')? + lp;
            let vals: Vec<f64> = rest[lp + 1..rp]
                .split(',')
                .filter_map(|s| s.trim().parse::<f64>().ok())
                .collect();
            if vals.len() >= 3 && vals[..3].iter().all(|v| v.is_finite()) {
                return Some([vals[0], vals[1], vals[2]]);
            }
        }
    }
    None
}

fn extract_xform_f64(body: &str, key: &str) -> Option<f64> {
    for needle in [format!("{key} ="), format!("{key}=")] {
        if let Some(found) = body.find(&needle) {
            let start = found + needle.len();
            let line = body[start..].lines().next().unwrap_or("");
            if let Ok(v) = line.trim().parse::<f64>() {
                if v.is_finite() {
                    return Some(v);
                }
            }
        }
    }
    None
}

fn parse_mat4_tuples(inner: &str) -> Option<[f64; 16]> {
    let rows = parse_tuples(inner).ok()?;
    if rows.len() < 4 || rows.iter().take(4).any(|r| r.len() < 4) {
        return None;
    }
    let mut m = [0.0f64; 16];
    for c in 0..4 {
        for r in 0..4 {
            let v = rows[c][r];
            if !v.is_finite() {
                return None;
            }
            m[c * 4 + r] = v;
        }
    }
    Some(m)
}

fn extract_xform_mat4(body: &str, key: &str, sample_index: usize) -> Option<[f64; 16]> {
    let ts_key = format!("{key}.timeSamples");
    if let Some(idx) = body.find(&ts_key) {
        if let Some(brace_rel) = body[idx..].find('{') {
            let brace = idx + brace_rel;
            let mut depth = 0usize;
            let mut close = body.len();
            for (off, ch) in body[brace..].char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            close = brace + off;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let block = &body[brace + 1..close];
            let mut entries: Vec<(f64, [f64; 16])> = Vec::new();
            let mut cur = 0usize;
            while let Some(col_rel) = block[cur..].find(':') {
                let col = cur + col_rel;
                let line_start = block[..col].rfind('\n').map(|i| i + 1).unwrap_or(0);
                let t_tok = block[line_start..col].trim();
                let after = &block[col + 1..];
                if let Some(op_rel) = after.find('(') {
                    let op = col + 1 + op_rel;
                    let mut pdepth = 0usize;
                    let mut cl = op;
                    for (off, ch) in block[op..].char_indices() {
                        match ch {
                            '(' => pdepth += 1,
                            ')' => {
                                pdepth -= 1;
                                if pdepth == 0 {
                                    cl = op + off;
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    if let (Ok(t), Some(mat)) = (t_tok.parse::<f64>(), parse_mat4_tuples(&block[op + 1..cl])) {
                        entries.push((t, mat));
                    }
                    cur = cl + 1;
                } else {
                    cur = col + 1;
                }
            }
            if !entries.is_empty() {
                entries.sort_by(|a, b| a.0.total_cmp(&b.0));
                return Some(entries[sample_index.min(entries.len() - 1)].1);
            }
        }
    }
    for needle in [format!("{key} ="), format!("{key}=")] {
        if let Some(found) = body.find(&needle) {
            let rest = &body[found + needle.len()..];
            let op = rest.find('(')?;
            let mut pdepth = 0usize;
            let mut cl = op;
            for (off, ch) in rest[op..].char_indices() {
                match ch {
                    '(' => pdepth += 1,
                    ')' => {
                        pdepth -= 1;
                        if pdepth == 0 {
                            cl = op + off;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(mat) = parse_mat4_tuples(&rest[op + 1..cl]) {
                return Some(mat);
            }
        }
    }
    None
}

fn eval_usda_level_matrix(direct: &str, sample_index: usize) -> [f64; 16] {
    let order: Vec<String> = extract_bracket_array(direct, "xformOpOrder")
        .map(|s| {
            s.split(',')
                .filter_map(|t| t.trim().strip_prefix('"').and_then(|x| x.strip_suffix('"')))
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default();

    let eval_op = |op_token: &str| -> Option<[f64; 16]> {
        let (invert, base) = match op_token.strip_prefix("!invert!") {
            Some(rest) => (true, rest),
            None => (false, op_token),
        };
        let mat = if base == "xformOp:transform" || base.starts_with("xformOp:transform:") {
            extract_xform_mat4(direct, base, sample_index)?
        } else if base == "xformOp:translate" || base.starts_with("xformOp:translate:") {
            usd_m4_translate(extract_xform_vec3(direct, base)?)
        } else if base == "xformOp:rotateXYZ" || base.starts_with("xformOp:rotateXYZ:") {
            usd_m4_rot_xyz(extract_xform_vec3(direct, base)?)
        } else if base == "xformOp:rotateX" || base.starts_with("xformOp:rotateX:") {
            usd_m4_rot_xyz([extract_xform_f64(direct, base)?, 0.0, 0.0])
        } else if base == "xformOp:rotateY" || base.starts_with("xformOp:rotateY:") {
            usd_m4_rot_xyz([0.0, extract_xform_f64(direct, base)?, 0.0])
        } else if base == "xformOp:rotateZ" || base.starts_with("xformOp:rotateZ:") {
            usd_m4_rot_xyz([0.0, 0.0, extract_xform_f64(direct, base)?])
        } else if base == "xformOp:scale" || base.starts_with("xformOp:scale:") {
            usd_m4_scale(extract_xform_vec3(direct, base)?)
        } else {
            return None;
        };
        Some(if invert { usd_m4_inverse(&mat).unwrap_or(mat) } else { mat })
    };

    if order.is_empty() {
        if let Some(m) = extract_xform_mat4(direct, "xformOp:transform", sample_index) {
            return m;
        }
        let mut out = usd_m4_identity();
        for op in ["xformOp:translate", "xformOp:rotateXYZ", "xformOp:scale"] {
            if let Some(m) = eval_op(op) {
                out = usd_m4_mul(&out, &m);
            }
        }
        return out;
    }

    let mut out = usd_m4_identity();
    for op in &order {
        if let Some(m) = eval_op(op) {
            out = usd_m4_mul(&out, &m);
        }
    }
    out
}

fn read_usda_bytes_with_limits(
    text: &str,
    max_faces: usize,
    sample_index: usize,
) -> Result<PolyMesh, String> {
    let yup = text.contains("upAxis = \"Y\"");
    let meters_per_unit = {
        let hdr_end = text.find("def ").unwrap_or(text.len());
        extract_xform_f64(&text[..hdr_end], "metersPerUnit").unwrap_or(1.0)
    };
    let mut mesh = PolyMesh::new();
    let mut normal_acc: Vec<Vec3> = Vec::new();
    let mut normal_cnt: Vec<u32> = Vec::new();
    let mut uv_layers_acc: BTreeMap<String, Vec<Vec<[f32; 2]>>> = BTreeMap::new();
    let mut uv_layer_order: Vec<String> = Vec::new();
    struct PrimInfo {
        type_name: String,
        start: usize,
        end: usize,
        body_start: usize,
        body_end: usize,
    }
    let mut prims: Vec<PrimInfo> = Vec::new();
    {
        let mut scan = 0usize;
        while let Some(rel) = text[scan..].find("def ") {
            let start = scan + rel;
            let after = &text[start + 4..];
            let type_name = after
                .split(|c: char| c.is_whitespace() || c == '"' || c == '{')
                .next()
                .unwrap_or("")
                .to_string();
            let Some(brace_rel) = text[start..].find('{') else { break };
            let brace = start + brace_rel;
            let mut depth = 0usize;
            let mut end = text.len();
            for (off, ch) in text[brace..].char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = brace + off + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            prims.push(PrimInfo {
                type_name,
                start,
                end,
                body_start: brace + 1,
                body_end: end - 1,
            });
            scan = brace + 1;
        }
    }

    let mut color_layer_name_found: Option<String> = None;

    for prim in prims.iter().filter(|p| p.type_name == "Mesh") {
        let body = &text[prim.body_start..prim.body_end];
        let direct_body = &body[..body.find("def ").unwrap_or(body.len())];
        let left_handed = direct_body.lines().any(|l| {
            let t = l.trim();
            t.contains("orientation") && t.contains("\"leftHanded\"")
        });

        let level_mats: Vec<[f64; 16]> = {
            let mut ancestors: Vec<&PrimInfo> = prims
                .iter()
                .filter(|p| p.start < prim.start && prim.end <= p.end)
                .collect();
            ancestors.sort_by_key(|p| p.end - p.start);
            let mut levels: Vec<&PrimInfo> = vec![prim];
            levels.extend(ancestors);
            levels
                .into_iter()
                .map(|lvl| {
                    let full = &text[lvl.body_start..lvl.body_end];
                    let direct = &full[..full.find("def ").unwrap_or(full.len())];
                    eval_usda_level_matrix(direct, sample_index)
                })
                .collect()
        };
        let mut world_m = usd_m4_identity();
        for lm in &level_mats {
            world_m = usd_m4_mul(lm, &world_m);
        }
        let nmat3 = usd_m4_normal_mat3(&world_m);

        let pts_raw = extract_bracket_array(body, "points")
            .or_else(|| extract_timesample_array_at(body, "points.timeSamples", sample_index));
        let Some(pts_str) = pts_raw else { continue };
        let mut orig_pts: Vec<Vec3> = Vec::new();
        for v in parse_tuples(pts_str)? {
            if v.len() < 3 || !v[0].is_finite() || !v[1].is_finite() || !v[2].is_finite() {
                return Err("USDA points contain an invalid or non-finite tuple".into());
            }
            orig_pts.push(Vec3::new(v[0], v[1], v[2]));
        }
        let raw_pts: Vec<Vec3> = orig_pts
            .iter()
            .map(|&p| {
                let q = usd_m4_transform_pt(&world_m, p) * meters_per_unit;
                if yup { Vec3::new(q.x, -q.z, q.y) } else { q }
            })
            .collect();

        let Some(counts_str) = extract_bracket_array(body, "faceVertexCounts") else {
            return Err("USDA Mesh prim is missing faceVertexCounts".into());
        };
        let Some(indices_str) = extract_bracket_array(body, "faceVertexIndices") else {
            return Err("USDA Mesh prim is missing faceVertexIndices".into());
        };
        let parse_usize_list = |s: &str, what: &str| -> Result<Vec<usize>, String> {
            let mut out = Vec::new();
            let toks: Vec<&str> = s.split(',').collect();
            for (idx, tok) in toks.iter().enumerate() {
                let tok = tok.trim();
                if tok.is_empty() {
                    if idx + 1 == toks.len() {
                        continue;
                    }
                    return Err(format!("USDA {what} contains an empty entry"));
                }
                out.push(
                    tok.parse::<usize>()
                        .map_err(|_| format!("USDA {what} contains invalid integer '{tok}'"))?,
                );
            }
            Ok(out)
        };
        let counts = parse_usize_list(counts_str, "faceVertexCounts")?;
        let indices = parse_usize_list(indices_str, "faceVertexIndices")?;
        if raw_pts.is_empty() {
            return Err("USDA Mesh prim has empty points".into());
        }
        if counts.is_empty() {
            return Err("USDA Mesh prim has empty faceVertexCounts".into());
        }
        if indices.is_empty() {
            return Err("USDA Mesh prim has empty faceVertexIndices".into());
        }

        struct ParsedUsdaUv {
            name: String,
            uvs: Vec<[f32; 2]>,
            indices: Vec<usize>,
            interp: Option<String>,
        }
        let mut parsed_uvs: Vec<ParsedUsdaUv> = Vec::new();
        {
            let mut uv_names: Vec<String> = Vec::new();
            for line in direct_body.lines() {
                let t = line.trim();
                if t.starts_with("texCoord2f[] primvars:") {
                    if let Some(after_tc) = t.strip_prefix("texCoord2f[] primvars:") {
                        let attr_part = after_tc.split(|c: char| c.is_whitespace() || c == '=').next().unwrap_or("");
                        if !attr_part.is_empty() && !uv_names.contains(&attr_part.to_string()) {
                            uv_names.push(attr_part.to_string());
                        }
                    }
                }
            }
            if let Some(st_pos) = uv_names.iter().position(|n| n == "st") {
                let st = uv_names.remove(st_pos);
                uv_names.insert(0, st);
            } else if extract_bracket_array(body, "primvars:st").is_some() {
                uv_names.insert(0, "st".to_string());
            }
            for un in uv_names {
                let key = format!("primvars:{un}");
                let idx_key = format!("primvars:{un}:indices");
                let Some(s) = extract_bracket_array(body, &key) else { continue };
                let mut uvs_vec = Vec::new();
                for v in parse_tuples(s)? {
                    if v.len() < 2 || !v[0].is_finite() || !v[1].is_finite() {
                        return Err(format!("USDA {key} contains an invalid tuple"));
                    }
                    uvs_vec.push([v[0] as f32, v[1] as f32]);
                }
                let uv_idx = match extract_bracket_array(body, &idx_key) {
                    Some(is) => parse_usize_list(is, &idx_key)?,
                    None => Vec::new(),
                };
                let interp = extract_attr_interp(body, &key);
                let layer_name = if un == "st" { "UVMap".to_string() } else { un };
                if !uv_layer_order.contains(&layer_name) {
                    uv_layer_order.push(layer_name.clone());
                    let prev_faces = mesh.faces.len();
                    let mut rows = Vec::with_capacity(prev_faces);
                    for f in &mesh.faces {
                        rows.push(vec![[0.0, 0.0]; f.verts.len()]);
                    }
                    uv_layers_acc.insert(layer_name.clone(), rows);
                }
                parsed_uvs.push(ParsedUsdaUv {
                    name: layer_name,
                    uvs: uvs_vec,
                    indices: uv_idx,
                    interp,
                });
            }
        }

        let (n_key, n_idx_key) = if extract_bracket_array(body, "primvars:normals").is_some()
            || extract_timesample_array_at(body, "primvars:normals.timeSamples", sample_index).is_some()
        {
            ("primvars:normals", "primvars:normals:indices")
        } else {
            ("normals", "normals:indices")
        };
        let n_interp = extract_attr_interp(body, n_key);
        let normals_raw: Vec<Vec3> = match extract_bracket_array(body, n_key)
            .or_else(|| extract_timesample_array_at(body, &format!("{n_key}.timeSamples"), sample_index))
        {
            Some(s) => {
                let mut out = Vec::new();
                for v in parse_tuples(s)? {
                    if v.len() < 3 || !v[..3].iter().all(|n| n.is_finite()) {
                        return Err(format!("USDA {n_key} contains an invalid tuple"));
                    }
                    out.push(Vec3::new(v[0], v[1], v[2]));
                }
                out
            }
            None => Vec::new(),
        };
        let normal_indices: Vec<usize> = match extract_bracket_array(body, n_idx_key) {
            Some(s) => parse_usize_list(s, n_idx_key)?,
            None => Vec::new(),
        };

        let mut color_key = String::new();
        let mut color_layer_name = "displayColor".to_string();
        if extract_bracket_array(body, "primvars:displayColor").is_some() {
            color_key = "primvars:displayColor".to_string();
        } else {
            for line in direct_body.lines() {
                let t = line.trim();
                for prefix in [
                    "color3f[] primvars:",
                    "color4f[] primvars:",
                    "color3d[] primvars:",
                    "color4d[] primvars:",
                ] {
                    if let Some(after) = t.strip_prefix(prefix) {
                        let attr_part = after.split(|c: char| c.is_whitespace() || c == '=').next().unwrap_or("");
                        if !attr_part.is_empty() && !attr_part.ends_with(":indices") {
                            color_key = format!("primvars:{attr_part}");
                            color_layer_name = attr_part.to_string();
                            break;
                        }
                    }
                }
                if !color_key.is_empty() {
                    break;
                }
            }
        }
        if !color_key.is_empty() {
            color_layer_name_found.get_or_insert_with(|| color_layer_name.clone());
        }
        let col_interp = if color_key.is_empty() { None } else { extract_attr_interp(body, &color_key) };
        let colors_raw: Vec<[f32; 4]> = if color_key.is_empty() {
            Vec::new()
        } else {
            match extract_bracket_array(body, &color_key) {
                Some(s) => {
                    let mut out = Vec::new();
                    for v in parse_tuples(s)? {
                        if v.len() < 3 || !v[..3].iter().all(|c| c.is_finite()) {
                            return Err(format!("USDA {color_key} contains an invalid tuple"));
                        }
                        let a = v.get(3).copied().unwrap_or(1.0);
                        out.push([v[0] as f32, v[1] as f32, v[2] as f32, a as f32]);
                    }
                    out
                }
                None => Vec::new(),
            }
        };
        let color_indices: Vec<usize> = if color_key.is_empty() {
            Vec::new()
        } else {
            let idx_k = format!("{color_key}:indices");
            match extract_bracket_array(body, &idx_k) {
                Some(s) => parse_usize_list(s, &idx_k)?,
                None => Vec::new(),
            }
        };

        let mut bb = Aabb::empty();
        for &p in &raw_pts {
            bb.include(p);
        }
        let extent = bb.size().len();
        let quant = if bb.is_valid() && extent.is_finite() && extent > 0.0 {
            (1e5 / extent.clamp(1e-12, 1.0)).min(1e12)
        } else {
            1e5
        };
        let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(raw_pts.len());
        let mut cursor = 0usize;
        for (face_idx, &cnt) in counts.iter().enumerate() {
            if cursor + cnt > indices.len() {
                return Err("USDA faceVertexIndices shorter than sum of faceVertexCounts".into());
            }
            let slice = &indices[cursor..cursor + cnt];
            let mut ring: SmallVec<[usize; 4]> = SmallVec::with_capacity(cnt);
            let mut ring_uvs_per_layer: Vec<Vec<[f32; 2]>> = vec![Vec::new(); parsed_uvs.len()];
            let mut ring_cns: Vec<Vec3> = Vec::new();
            let mut ring_cols: Vec<[f32; 4]> = Vec::new();
            for (k, &vi) in slice.iter().enumerate() {
                if vi >= raw_pts.len() {
                    return Err(format!("USDA face vertex index {vi} out of range"));
                }
                let p = raw_pts[vi];
                let key = (
                    (p.x * quant).round() as i64,
                    (p.y * quant).round() as i64,
                    (p.z * quant).round() as i64,
                );
                let mapped = *weld.entry(key).or_insert_with(|| mesh.add_vert(p));
                let mut corner_q: Option<Vec3> = None;
                if !normals_raw.is_empty() {
                    let ni = if !normal_indices.is_empty() {
                        normal_indices.get(cursor + k).copied().unwrap_or(vi)
                    } else {
                        match n_interp.as_deref() {
                            Some("uniform") => face_idx.min(normals_raw.len() - 1),
                            Some("constant") => 0,
                            Some("faceVarying") => cursor + k,
                            Some("vertex") => vi,
                            _ if normals_raw.len() == indices.len() => cursor + k,
                            _ => vi,
                        }
                    };
                    if let Some(&n0) = normals_raw.get(ni) {
                        let mut q = usd_m3_dir(&nmat3, n0);
                        if yup {
                            q = Vec3::new(q.x, -q.z, q.y);
                        }
                        if normal_acc.len() <= mapped {
                            normal_acc.resize(mapped + 1, Vec3::ZERO);
                            normal_cnt.resize(mapped + 1, 0);
                        }
                        normal_acc[mapped] = normal_acc[mapped] + q;
                        normal_cnt[mapped] += 1;
                        corner_q = Some(q);
                    }
                }
                if ring.last().copied() != Some(mapped) {
                    ring.push(mapped);
                    if let Some(q) = corner_q {
                        ring_cns.push(if q.len_sq() > 1e-18 { q.normalized() } else { q });
                    }
                    for (ui_layer, uvl) in parsed_uvs.iter().enumerate() {
                        if !uvl.uvs.is_empty() {
                            let ui = if !uvl.indices.is_empty() {
                                uvl.indices.get(cursor + k).copied().unwrap_or(vi)
                            } else {
                                match uvl.interp.as_deref() {
                                    Some("uniform") => face_idx.min(uvl.uvs.len() - 1),
                                    Some("constant") => 0,
                                    Some("faceVarying") => cursor + k,
                                    Some("vertex") => vi,
                                    _ if uvl.uvs.len() == indices.len() => cursor + k,
                                    _ => vi,
                                }
                            };
                            if let Some(&uv) = uvl.uvs.get(ui) {
                                ring_uvs_per_layer[ui_layer].push(uv);
                            }
                        }
                    }
                    if !colors_raw.is_empty() {
                        let ci = if !color_indices.is_empty() {
                            color_indices.get(cursor + k).copied().unwrap_or(vi)
                        } else {
                            match col_interp.as_deref() {
                                Some("uniform") => face_idx.min(colors_raw.len() - 1),
                                Some("constant") => 0,
                                Some("faceVarying") => cursor + k,
                                Some("vertex") => vi,
                                _ if colors_raw.len() == indices.len() => cursor + k,
                                _ => vi,
                            }
                        };
                        if let Some(&col) = colors_raw.get(ci) {
                            ring_cols.push(col);
                        }
                    }
                }
            }
            if ring.len() >= 3 && ring.first() == ring.last() {
                ring.pop();
                for ruv in &mut ring_uvs_per_layer {
                    ruv.pop();
                }
                ring_cns.pop();
                ring_cols.pop();
            }
            if left_handed && ring.len() >= 3 {
                ring.reverse();
                for ruv in &mut ring_uvs_per_layer {
                    ruv.reverse();
                }
                ring_cns.reverse();
                ring_cols.reverse();
            }
            if ring.len() >= 3 {
                if mesh.faces.len() >= max_faces {
                    return Err(format!("USD exceeds max face budget ({max_faces})"));
                }
                let mut f = Face::new(ring, mesh.alloc_lineage(), 0).with_tag("imported");
                let ncorners = f.verts.len();
                if let Some(first_uv) = ring_uvs_per_layer.first() {
                    if first_uv.len() == ncorners {
                        f.uvs = first_uv.clone();
                    }
                }
                for (name, rows) in &mut uv_layers_acc {
                    let matched = parsed_uvs
                        .iter()
                        .enumerate()
                        .find(|(_, l)| &l.name == name)
                        .and_then(|(li, _)| (ring_uvs_per_layer[li].len() == ncorners).then(|| ring_uvs_per_layer[li].clone()));
                    rows.push(matched.unwrap_or_else(|| vec![[0.0, 0.0]; ncorners]));
                }
                if ring_cns.len() == ncorners {
                    f.corner_normals = ring_cns;
                }
                if ring_cols.len() == ncorners {
                    f.colors = ring_cols;
                }
                mesh.faces.push(f);
            }
            cursor += cnt;
        }
    }

    if let Some(first_uv) = uv_layer_order.first() {
        mesh.active_uv_layer = Some(first_uv.clone());
        mesh.uv_layers = uv_layers_acc;
    }
    if mesh.faces.iter().all(|f| !f.colors.is_empty()) && !mesh.faces.is_empty() {
        let cols: Vec<Vec<[f32; 4]>> = mesh.faces.iter().map(|f| f.colors.clone()).collect();
        let layer_key = color_layer_name_found.unwrap_or_else(|| "displayColor".to_string());
        mesh.color_layers.insert(layer_key.clone(), cols);
        mesh.active_color_layer = Some(layer_key);
    }
    if normal_cnt.iter().any(|&c| c > 0) {
        mesh.vertex_normals = (0..mesh.verts.len())
            .map(|i| {
                let a = normal_acc.get(i).copied().unwrap_or(Vec3::ZERO);
                if a.len_sq() > 1e-18 { a.normalized() } else { Vec3::ZERO }
            })
            .collect();
    }
    if mesh.faces.is_empty() {
        return Err("USDA contained no valid Mesh geometry".into());
    }
    let inv = crate::invariants::MeshInvariants::compute(&mesh);
    if inv.boundary_edges == 0 && inv.signed_volume < 0.0 {
        mesh.flip_winding();
    }
    Ok(mesh)
}

#[path = "usd_usdc.rs"]
mod usd_usdc;
pub use self::usd_usdc::*;

#[cfg(test)]
#[path = "usd_tests.rs"]
mod tests;
