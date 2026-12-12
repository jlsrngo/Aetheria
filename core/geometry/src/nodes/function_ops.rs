//! Function nodes (kernel K-SIM19): 4x4 matrix ops, string suite, and
//! list/bundle/closure remainder ops. Dispatch stays in `graph.rs`.
//!
//! Matrix convention: row-major `[f64; 16]`, column-vector application
//! `p' = M * p`; `CombineMatrix` builds `T * R * S` (scale first).
//! String values ride in `GeoValue::Str`; numbers stringify with
//! integer-valued floats printed without decimals (Blender-style).

use super::graph::GeometryNodeGraph;
use super::rotation_field::{quat_from_euler_xyz, quat_normalize};
use super::*;
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

type Mat4 = [f64; 16];

fn mat_identity() -> Mat4 {
    let mut m = [0.0; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m
}

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut o = [0.0; 16];
    for i in 0..4 {
        for j in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[i * 4 + k] * b[k * 4 + j];
            }
            o[i * 4 + j] = s;
        }
    }
    o
}

fn mat_from_euler_deg(deg: [f64; 3]) -> Mat4 {
    let e = Vec3::new(deg[0].to_radians(), deg[1].to_radians(), deg[2].to_radians());
    let q = quat_normalize(quat_from_euler_xyz(e));
    let [w, x, y, z] = q;
    [
        1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y), 0.0,
        2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x), 0.0,
        2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y), 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

fn mat_compose(translate: [f64; 3], rotate_deg: [f64; 3], scale: [f64; 3]) -> Mat4 {
    let mut t = mat_identity();
    t[3] = translate[0];
    t[7] = translate[1];
    t[11] = translate[2];
    let r = mat_from_euler_deg(rotate_deg);
    let mut s = mat_identity();
    s[0] = scale[0];
    s[5] = scale[1];
    s[10] = scale[2];
    mat_mul(&t, &mat_mul(&r, &s))
}

fn mat_apply(m: &Mat4, p: Vec3) -> Vec3 {
    let x = m[0] * p.x + m[1] * p.y + m[2] * p.z + m[3];
    let y = m[4] * p.x + m[5] * p.y + m[6] * p.z + m[7];
    let z = m[8] * p.x + m[9] * p.y + m[10] * p.z + m[11];
    let w = m[12] * p.x + m[13] * p.y + m[14] * p.z + m[15];
    if w.abs() > 1e-15 && (w - 1.0).abs() > 1e-15 {
        Vec3::new(x / w, y / w, z / w)
    } else {
        Vec3::new(x, y, z)
    }
}

fn mat_det(m: &Mat4) -> f64 {
    // Gaussian elimination with partial pivoting on a copy.
    let mut a = *m;
    let mut det = 1.0f64;
    for col in 0..4 {
        let mut piv = col;
        let mut best = a[col * 4 + col].abs();
        for r in col + 1..4 {
            let v = a[r * 4 + col].abs();
            if v > best {
                best = v;
                piv = r;
            }
        }
        if best < 1e-300 {
            return 0.0;
        }
        if piv != col {
            for j in 0..4 {
                a.swap(col * 4 + j, piv * 4 + j);
            }
            det = -det;
        }
        det *= a[col * 4 + col];
        for r in col + 1..4 {
            let f = a[r * 4 + col] / a[col * 4 + col];
            for j in col..4 {
                a[r * 4 + j] -= f * a[col * 4 + j];
            }
        }
    }
    det
}

fn mat_invert(m: &Mat4) -> Option<Mat4> {
    // Gauss-Jordan with partial pivoting on augmented [M | I].
    let mut a = [[0.0f64; 8]; 4];
    for i in 0..4 {
        for j in 0..4 {
            a[i][j] = m[i * 4 + j];
        }
        a[i][4 + i] = 1.0;
    }
    for col in 0..4 {
        let mut piv = col;
        let mut best = a[col][col].abs();
        for r in col + 1..4 {
            let v = a[r][col].abs();
            if v > best {
                best = v;
                piv = r;
            }
        }
        if best < 1e-300 {
            return None;
        }
        if piv != col {
            a.swap(col, piv);
        }
        let d = a[col][col];
        for j in 0..8 {
            a[col][j] /= d;
        }
        for r in 0..4 {
            if r != col {
                let f = a[r][col];
                if f != 0.0 {
                    for j in 0..8 {
                        let v = a[col][j] * f;
                        a[r][j] -= v;
                    }
                }
            }
        }
    }
    let mut o = [0.0; 16];
    for i in 0..4 {
        for j in 0..4 {
            o[i * 4 + j] = a[i][4 + j];
        }
    }
    Some(o)
}

fn mat_transpose(m: &Mat4) -> Mat4 {
    let mut o = [0.0; 16];
    for i in 0..4 {
        for j in 0..4 {
            o[j * 4 + i] = m[i * 4 + j];
        }
    }
    o
}

fn glob_match(pattern: &str, text: &str) -> bool {
    // Classic iterative wildcard match ('*', '?').
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = ti;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn stringify(v: &GeoValue) -> String {
    match v {
        GeoValue::Str(s) => s.clone(),
        GeoValue::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        GeoValue::Matrix(_) => "[matrix]".to_string(),
        _ => String::new(),
    }
}

fn as_string(v: &GeoValue, node_id: &str, op: &str) -> Result<String, String> {
    match v {
        GeoValue::Str(s) => Ok(s.clone()),
        GeoValue::Float(_) => Ok(stringify(v)),
        _ => Err(format!("[CHECK] {op} '{node_id}' expected String/Float input")),
    }
}

pub(super) fn eval_function_op(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let ev = |id: &str, visiting: &mut BTreeSet<String>, cache: &mut BTreeMap<String, GeoValue>| {
        graph.eval_node(id, external, visiting, cache)
    };
    match kind {
        GeoNodeKind::CombineMatrix { translate, rotate_deg, scale } => {
            Ok(GeoValue::Matrix(mat_compose(*translate, *rotate_deg, *scale)))
        }
        GeoNodeKind::MatrixMultiply { a, b } => {
            let ma = match ev(a, visiting, cache)? {
                GeoValue::Matrix(m) => m,
                _ => return Err(format!("[CHECK] MatrixMultiply '{node_id}' expected Matrix a")),
            };
            let mb = match ev(b, visiting, cache)? {
                GeoValue::Matrix(m) => m,
                _ => return Err(format!("[CHECK] MatrixMultiply '{node_id}' expected Matrix b")),
            };
            Ok(GeoValue::Matrix(mat_mul(&ma, &mb)))
        }
        GeoNodeKind::MatrixInvert { input } => {
            let m = match ev(input, visiting, cache)? {
                GeoValue::Matrix(m) => m,
                _ => return Err(format!("[CHECK] MatrixInvert '{node_id}' expected Matrix")),
            };
            mat_invert(&m)
                .map(GeoValue::Matrix)
                .ok_or_else(|| format!("[CHECK] MatrixInvert '{node_id}': singular matrix"))
        }
        GeoNodeKind::MatrixTranspose { input } => {
            let m = match ev(input, visiting, cache)? {
                GeoValue::Matrix(m) => m,
                _ => return Err(format!("[CHECK] MatrixTranspose '{node_id}' expected Matrix")),
            };
            Ok(GeoValue::Matrix(mat_transpose(&m)))
        }
        GeoNodeKind::MatrixDeterminant { input } => {
            let m = match ev(input, visiting, cache)? {
                GeoValue::Matrix(m) => m,
                _ => return Err(format!("[CHECK] MatrixDeterminant '{node_id}' expected Matrix")),
            };
            Ok(GeoValue::Float(mat_det(&m)))
        }
        GeoNodeKind::MatrixTransformPoint { matrix, point } => {
            let m = match ev(matrix, visiting, cache)? {
                GeoValue::Matrix(m) => m,
                _ => return Err(format!("[CHECK] MatrixTransformPoint '{node_id}' expected Matrix")),
            };
            Ok(GeoValue::Curve(vec![mat_apply(&m, Vec3::new(point[0], point[1], point[2]))]))
        }
        GeoNodeKind::MatrixProjectPoint { matrix, point } => {
            let m = match ev(matrix, visiting, cache)? {
                GeoValue::Matrix(m) => m,
                _ => return Err(format!("[CHECK] MatrixProjectPoint '{node_id}' expected Matrix")),
            };
            let p = Vec3::new(point[0], point[1], point[2]);
            let origin = Vec3::new(m[3], m[7], m[11]);
            let mut n = Vec3::new(m[2], m[6], m[10]).normalized();
            if n.len_sq() < 1e-24 {
                n = Vec3::Z;
            }
            let proj = p - n * (p - origin).dot(n);
            Ok(GeoValue::Curve(vec![proj]))
        }
        GeoNodeKind::InputString { value } => Ok(GeoValue::Str(value.clone())),
        GeoNodeKind::StringLength { input } => {
            let s = as_string(&ev(input, visiting, cache)?, node_id, "StringLength")?;
            Ok(GeoValue::Float(s.chars().count() as f64))
        }
        GeoNodeKind::StringFind { input, pattern } => {
            let s = as_string(&ev(input, visiting, cache)?, node_id, "StringFind")?;
            let idx = s.find(pattern.as_str()).map(|i| s[..i].chars().count() as f64).unwrap_or(-1.0);
            Ok(GeoValue::Float(idx))
        }
        GeoNodeKind::StringFormat { template, value_input } => {
            let v = ev(value_input, visiting, cache)?;
            Ok(GeoValue::Str(template.replace("{}", &stringify(&v))))
        }
        GeoNodeKind::StringMatch { input, pattern } => {
            let s = as_string(&ev(input, visiting, cache)?, node_id, "StringMatch")?;
            Ok(GeoValue::Float(if glob_match(pattern, &s) { 1.0 } else { 0.0 }))
        }
        GeoNodeKind::StringReplace { input, from, to } => {
            let s = as_string(&ev(input, visiting, cache)?, node_id, "StringReplace")?;
            Ok(GeoValue::Str(s.replace(from.as_str(), to.as_str())))
        }
        GeoNodeKind::StringReverse { input } => {
            let s = as_string(&ev(input, visiting, cache)?, node_id, "StringReverse")?;
            Ok(GeoValue::Str(s.chars().rev().collect()))
        }
        GeoNodeKind::StringSetCase { input, mode } => {
            let s = as_string(&ev(input, visiting, cache)?, node_id, "StringSetCase")?;
            let out = match mode.as_str() {
                "upper" | "uppercase" => s.to_uppercase(),
                "lower" | "lowercase" => s.to_lowercase(),
                "capitalize" => {
                    let mut c = s.chars();
                    match c.next() {
                        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                        None => String::new(),
                    }
                }
                _ => s,
            };
            Ok(GeoValue::Str(out))
        }
        GeoNodeKind::StringSlice { input, start, end } => {
            let s = as_string(&ev(input, visiting, cache)?, node_id, "StringSlice")?;
            let chars: Vec<char> = s.chars().collect();
            let n = chars.len() as i64;
            let a = (*start).clamp(0, n) as usize;
            let b = (*end).clamp(0, n) as usize;
            if b <= a {
                return Ok(GeoValue::Str(String::new()));
            }
            Ok(GeoValue::Str(chars[a..b].iter().collect()))
        }
        GeoNodeKind::StringSplit { input, delimiter } => {
            let s = as_string(&ev(input, visiting, cache)?, node_id, "StringSplit")?;
            let delim = if delimiter.is_empty() { " " } else { delimiter.as_str() };
            Ok(GeoValue::List(
                s.split(delim).map(|p| GeoValue::Str(p.to_string())).collect(),
            ))
        }
        GeoNodeKind::StringJoin { input, delimiter } => {
            let v = ev(input, visiting, cache)?;
            let parts: Vec<String> = match &v {
                GeoValue::List(items) => items.iter().map(stringify).collect(),
                other => vec![stringify(other)],
            };
            Ok(GeoValue::Str(parts.join(delimiter.as_str())))
        }
        GeoNodeKind::StringToValue { input } => {
            let s = as_string(&ev(input, visiting, cache)?, node_id, "StringToValue")?;
            Ok(GeoValue::Float(s.trim().parse::<f64>().unwrap_or(0.0)))
        }
        GeoNodeKind::ValueToString { input } => {
            let v = ev(input, visiting, cache)?;
            Ok(GeoValue::Str(stringify(&v)))
        }
        GeoNodeKind::SpecialCharacters { char_kind: sk } => {
            let s = match sk.as_str() {
                "newline" => "\n",
                "tab" => "\t",
                "space" => " ",
                _ => "",
            };
            Ok(GeoValue::Str(s.to_string()))
        }
        GeoNodeKind::StringToCurves { input, size } => {
            let s = as_string(&ev(input, visiting, cache)?, node_id, "StringToCurves")?;
            let pts: Vec<Vec3> = s
                .chars()
                .enumerate()
                .map(|(i, _)| Vec3::new(i as f64 * *size, 0.0, 0.0))
                .collect();
            Ok(GeoValue::Curve(pts))
        }
        GeoNodeKind::ListLength { input } => {
            let list = match ev(input, visiting, cache)? {
                GeoValue::List(l) => l,
                _ => return Err(format!("[CHECK] ListLength '{node_id}' expected List")),
            };
            Ok(GeoValue::Float(list.len() as f64))
        }
        GeoNodeKind::SortList { input, descending } => {
            let mut list = match ev(input, visiting, cache)? {
                GeoValue::List(l) => l,
                _ => return Err(format!("[CHECK] SortList '{node_id}' expected List")),
            };
            let mut floats: Vec<f64> = list
                .iter()
                .filter_map(|v| match v { GeoValue::Float(f) => Some(*f), _ => None })
                .collect();
            floats.sort_by(|a, b| if *descending { b.total_cmp(a) } else { a.total_cmp(b) });
            let mut fi = floats.into_iter();
            for v in list.iter_mut() {
                if let GeoValue::Float(f) = v {
                    *f = fi.next().unwrap_or(*f);
                }
            }
            Ok(GeoValue::List(list))
        }
        GeoNodeKind::FilterList { input } => {
            let list = match ev(input, visiting, cache)? {
                GeoValue::List(l) => l,
                _ => return Err(format!("[CHECK] FilterList '{node_id}' expected List")),
            };
            Ok(GeoValue::List(
                list.into_iter()
                    .filter(|v| matches!(v, GeoValue::Float(f) if *f > 0.5))
                    .collect(),
            ))
        }
        GeoNodeKind::FieldToList { mesh, field } => {
            let m = GeometryNodeGraph::coerce_to_mesh(ev(mesh, visiting, cache)?)
                .map_err(|e| format!("[CHECK] FieldToList '{node_id}': {e}"))?;
            let out: Vec<GeoValue> = m
                .verts
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let ctx = super::field::FieldContext {
                        index: i,
                        count: m.verts.len(),
                        pos: *p,
                        id: i as i64,
                        scene_time_s: super::field::scene_time_scope(),
                        ..Default::default()
                    };
                    GeoValue::Float(field.eval(&ctx))
                })
                .collect();
            Ok(GeoValue::List(out))
        }
        GeoNodeKind::GetBundleItem { bundle, item } => {
            let b = match ev(bundle, visiting, cache)? {
                GeoValue::Bundle(b) => b,
                _ => return Err(format!("[CHECK] GetBundleItem '{node_id}' expected Bundle")),
            };
            b.get(item)
                .cloned()
                .ok_or_else(|| format!("[CHECK] GetBundleItem '{node_id}': no item '{item}'"))
        }
        GeoNodeKind::StoreBundleItem { bundle, item, value_input } => {
            let mut b = match ev(bundle, visiting, cache)? {
                GeoValue::Bundle(b) => b,
                _ => BTreeMap::new(),
            };
            let v = ev(value_input, visiting, cache)?;
            b.insert(item.clone(), v);
            Ok(GeoValue::Bundle(b))
        }
        GeoNodeKind::ClosureToList { input } => {
            let v = ev(input, visiting, cache)?;
            Ok(GeoValue::List(vec![v]))
        }
        _ => Err(format!("[CHECK] function op '{node_id}' not handled by eval_function_op")),
    }
}
