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

fn glyph_closed_outline(ch: char) -> (f64, Vec<Vec<[f64; 2]>>) {
    let poly_stroke = |pts: &[[f64; 2]], hw: f64| -> Vec<[f64; 2]> {
        if pts.len() < 2 {
            return Vec::new();
        }
        let mut left = Vec::with_capacity(pts.len());
        let mut right = Vec::with_capacity(pts.len());
        for i in 0..pts.len() {
            let p = pts[i];
            let dir = if i == 0 {
                let d = [pts[1][0] - p[0], pts[1][1] - p[1]];
                let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-9);
                [d[0] / l, d[1] / l]
            } else if i + 1 == pts.len() {
                let d = [p[0] - pts[i - 1][0], p[1] - pts[i - 1][1]];
                let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-9);
                [d[0] / l, d[1] / l]
            } else {
                let d1 = [p[0] - pts[i - 1][0], p[1] - pts[i - 1][1]];
                let l1 = (d1[0] * d1[0] + d1[1] * d1[1]).sqrt().max(1e-9);
                let d2 = [pts[i + 1][0] - p[0], pts[i + 1][1] - p[1]];
                let l2 = (d2[0] * d2[0] + d2[1] * d2[1]).sqrt().max(1e-9);
                let sx = d1[0] / l1 + d2[0] / l2;
                let sy = d1[1] / l1 + d2[1] / l2;
                let sl = (sx * sx + sy * sy).sqrt();
                if sl > 1e-6 { [sx / sl, sy / sl] } else { [d2[0] / l2, d2[1] / l2] }
            };
            let n = [-dir[1], dir[0]];
            left.push([p[0] + n[0] * hw, p[1] + n[1] * hw]);
            right.push([p[0] - n[0] * hw, p[1] - n[1] * hw]);
        }
        right.extend(left.into_iter().rev());
        right
    };
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| -> Vec<[f64; 2]> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    };

    let t = 0.055;
    match ch {
        ' ' => (0.35, Vec::new()),
        'A' => (
            0.70,
            vec![
                vec![[0.05, 0.0], [0.18, 0.0], [0.24, 0.25], [0.46, 0.25], [0.52, 0.0], [0.65, 0.0], [0.42, 1.0], [0.28, 1.0]],
                vec![[0.27, 0.37], [0.35, 0.78], [0.43, 0.37]],
            ],
        ),
        'B' => (
            0.66,
            vec![
                vec![[0.08, 0.0], [0.48, 0.0], [0.58, 0.14], [0.58, 0.42], [0.46, 0.50], [0.56, 0.60], [0.56, 0.86], [0.46, 1.0], [0.08, 1.0]],
                rect(0.20, 0.12, 0.45, 0.43),
                rect(0.20, 0.56, 0.44, 0.88),
            ],
        ),
        'C' => (0.65, vec![poly_stroke(&[[0.55, 0.15], [0.42, 0.06], [0.22, 0.06], [0.12, 0.24], [0.12, 0.76], [0.22, 0.94], [0.42, 0.94], [0.55, 0.85]], t)]),
        'D' => (
            0.68,
            vec![
                vec![[0.08, 0.0], [0.46, 0.0], [0.60, 0.18], [0.60, 0.82], [0.46, 1.0], [0.08, 1.0]],
                vec![[0.20, 0.12], [0.20, 0.88], [0.42, 0.88], [0.48, 0.76], [0.48, 0.24], [0.42, 0.12]],
            ],
        ),
        'E' => (
            0.62,
            vec![vec![
                [0.08, 0.0], [0.56, 0.0], [0.56, 0.12], [0.20, 0.12], [0.20, 0.44],
                [0.50, 0.44], [0.50, 0.56], [0.20, 0.56], [0.20, 0.88], [0.56, 0.88],
                [0.56, 1.0], [0.08, 1.0],
            ]],
        ),
        'F' => (
            0.58,
            vec![vec![
                [0.08, 0.0], [0.20, 0.0], [0.20, 0.44], [0.48, 0.44], [0.48, 0.56],
                [0.20, 0.56], [0.20, 0.88], [0.54, 0.88], [0.54, 1.0], [0.08, 1.0],
            ]],
        ),
        'G' => (0.68, vec![poly_stroke(&[[0.55, 0.84], [0.40, 0.94], [0.22, 0.94], [0.12, 0.76], [0.12, 0.24], [0.22, 0.06], [0.45, 0.06], [0.56, 0.18], [0.56, 0.46], [0.36, 0.46]], t)]),
        'H' => (
            0.68,
            vec![vec![
                [0.08, 0.0], [0.20, 0.0], [0.20, 0.44], [0.48, 0.44], [0.48, 0.0],
                [0.60, 0.0], [0.60, 1.0], [0.48, 1.0], [0.48, 0.56], [0.20, 0.56],
                [0.20, 1.0], [0.08, 1.0],
            ]],
        ),
        'I' => (
            0.38,
            vec![vec![
                [0.06, 0.0], [0.32, 0.0], [0.32, 0.12], [0.25, 0.12], [0.25, 0.88],
                [0.32, 0.88], [0.32, 1.0], [0.06, 1.0], [0.06, 0.88], [0.13, 0.88],
                [0.13, 0.12], [0.06, 0.12],
            ]],
        ),
        'J' => (0.52, vec![poly_stroke(&[[0.42, 0.95], [0.42, 0.18], [0.32, 0.06], [0.16, 0.06], [0.08, 0.20]], t)]),
        'K' => (
            0.64,
            vec![poly_stroke(&[[0.12, 0.0], [0.12, 1.0]], t), poly_stroke(&[[0.55, 0.96], [0.16, 0.50], [0.56, 0.04]], t)],
        ),
        'L' => (
            0.56,
            vec![vec![[0.08, 0.0], [0.52, 0.0], [0.52, 0.12], [0.20, 0.12], [0.20, 1.0], [0.08, 1.0]]],
        ),
        'M' => (0.78, vec![poly_stroke(&[[0.12, 0.02], [0.12, 0.95], [0.39, 0.25], [0.66, 0.95], [0.66, 0.02]], t)]),
        'N' => (0.68, vec![poly_stroke(&[[0.12, 0.02], [0.12, 0.95], [0.56, 0.05], [0.56, 0.98]], t)]),
        'O' | '0' => (
            0.70,
            vec![
                vec![[0.20, 0.0], [0.50, 0.0], [0.62, 0.18], [0.62, 0.82], [0.50, 1.0], [0.20, 1.0], [0.08, 0.82], [0.08, 0.18]],
                vec![[0.24, 0.12], [0.20, 0.22], [0.20, 0.78], [0.24, 0.88], [0.46, 0.88], [0.50, 0.78], [0.50, 0.22], [0.46, 0.12]],
            ],
        ),
        'P' => (
            0.62,
            vec![
                vec![[0.08, 0.0], [0.20, 0.0], [0.20, 0.45], [0.48, 0.45], [0.58, 0.60], [0.58, 0.86], [0.48, 1.0], [0.08, 1.0]],
                rect(0.20, 0.56, 0.46, 0.88),
            ],
        ),
        'Q' => (
            0.70,
            vec![
                vec![[0.20, 0.0], [0.50, 0.0], [0.62, 0.18], [0.62, 0.82], [0.50, 1.0], [0.20, 1.0], [0.08, 0.82], [0.08, 0.18]],
                vec![[0.24, 0.12], [0.20, 0.22], [0.20, 0.78], [0.24, 0.88], [0.46, 0.88], [0.50, 0.78], [0.50, 0.22], [0.46, 0.12]],
                poly_stroke(&[[0.40, 0.28], [0.64, -0.04]], t),
            ],
        ),
        'R' => (
            0.65,
            vec![
                vec![[0.08, 0.0], [0.20, 0.0], [0.20, 0.45], [0.34, 0.45], [0.50, 0.0], [0.62, 0.0], [0.45, 0.47], [0.58, 0.60], [0.58, 0.86], [0.48, 1.0], [0.08, 1.0]],
                rect(0.20, 0.56, 0.46, 0.88),
            ],
        ),
        'S' => (0.62, vec![poly_stroke(&[[0.52, 0.84], [0.38, 0.94], [0.18, 0.90], [0.12, 0.72], [0.22, 0.54], [0.44, 0.46], [0.54, 0.28], [0.46, 0.08], [0.22, 0.06], [0.10, 0.16]], t)]),
        'T' => (
            0.62,
            vec![vec![
                [0.25, 0.0], [0.37, 0.0], [0.37, 0.88], [0.58, 0.88], [0.58, 1.0],
                [0.04, 1.0], [0.04, 0.88], [0.25, 0.88],
            ]],
        ),
        'U' => (0.66, vec![poly_stroke(&[[0.12, 0.96], [0.12, 0.20], [0.24, 0.06], [0.42, 0.06], [0.54, 0.20], [0.54, 0.96]], t)]),
        'V' => (0.66, vec![poly_stroke(&[[0.08, 0.96], [0.33, 0.04], [0.58, 0.96]], t)]),
        'W' => (0.84, vec![poly_stroke(&[[0.08, 0.96], [0.25, 0.05], [0.42, 0.72], [0.59, 0.05], [0.76, 0.96]], t)]),
        'X' => (0.64, vec![poly_stroke(&[[0.10, 0.04], [0.54, 0.96]], t), poly_stroke(&[[0.10, 0.96], [0.54, 0.04]], t)]),
        'Y' => (0.62, vec![poly_stroke(&[[0.10, 0.96], [0.31, 0.48], [0.52, 0.96]], t), poly_stroke(&[[0.31, 0.50], [0.31, 0.02]], t)]),
        'Z' => (0.62, vec![poly_stroke(&[[0.08, 0.92], [0.54, 0.92], [0.08, 0.08], [0.54, 0.08]], t)]),
        '1' => (0.48, vec![poly_stroke(&[[0.14, 0.78], [0.28, 0.94], [0.28, 0.04]], t), rect(0.12, 0.0, 0.42, 0.10)]),
        '2' => (0.62, vec![poly_stroke(&[[0.12, 0.78], [0.24, 0.94], [0.44, 0.94], [0.52, 0.74], [0.12, 0.08], [0.54, 0.08]], t)]),
        '3' => (0.62, vec![poly_stroke(&[[0.12, 0.88], [0.46, 0.94], [0.52, 0.70], [0.24, 0.52], [0.54, 0.34], [0.46, 0.06], [0.12, 0.12]], t)]),
        '4' => (0.62, vec![poly_stroke(&[[0.44, 0.02], [0.44, 0.94], [0.10, 0.34], [0.56, 0.34]], t)]),
        '5' => (0.62, vec![poly_stroke(&[[0.52, 0.92], [0.16, 0.92], [0.14, 0.54], [0.46, 0.52], [0.54, 0.24], [0.38, 0.06], [0.12, 0.12]], t)]),
        '6' => (0.62, vec![poly_stroke(&[[0.48, 0.92], [0.20, 0.88], [0.12, 0.42], [0.22, 0.06], [0.48, 0.08], [0.54, 0.36], [0.38, 0.52], [0.14, 0.46]], t)]),
        '7' => (0.60, vec![poly_stroke(&[[0.08, 0.92], [0.52, 0.92], [0.22, 0.02]], t)]),
        '8' => (
            0.64,
            vec![
                vec![[0.14, 0.0], [0.50, 0.0], [0.56, 0.22], [0.46, 0.50], [0.54, 0.78], [0.46, 1.0], [0.18, 1.0], [0.10, 0.78], [0.18, 0.50], [0.08, 0.22]],
                rect(0.22, 0.12, 0.42, 0.42),
                rect(0.22, 0.58, 0.42, 0.88),
            ],
        ),
        '9' => (0.62, vec![poly_stroke(&[[0.14, 0.08], [0.42, 0.08], [0.52, 0.56], [0.44, 0.94], [0.16, 0.92], [0.10, 0.64], [0.28, 0.48], [0.50, 0.54]], t)]),
        '.' => (0.28, vec![rect(0.08, 0.0, 0.20, 0.12)]),
        ',' => (0.28, vec![vec![[0.08, -0.06], [0.18, -0.06], [0.20, 0.12], [0.08, 0.12]]]),
        '!' => (0.30, vec![rect(0.09, 0.0, 0.21, 0.12), rect(0.09, 0.26, 0.21, 1.0)]),
        '-' => (0.48, vec![rect(0.08, 0.44, 0.40, 0.56)]),
        '_' => (0.56, vec![rect(0.04, 0.0, 0.52, 0.10)]),
        '+' => (0.58, vec![rect(0.08, 0.44, 0.50, 0.56), rect(0.23, 0.28, 0.35, 0.72)]),
        '/' => (0.52, vec![poly_stroke(&[[0.10, 0.02], [0.42, 0.98]], t)]),
        ':' => (0.28, vec![rect(0.08, 0.06, 0.20, 0.18), rect(0.08, 0.64, 0.20, 0.76)]),
        c if c.is_ascii_lowercase() => {
            let (adv, mut polys) = glyph_closed_outline(c.to_ascii_uppercase());
            for lp in &mut polys {
                for p in lp {
                    p[0] *= 0.78;
                    p[1] *= 0.72;
                }
            }
            (adv * 0.78, polys)
        }
        _ => (0.58, vec![rect(0.08, 0.08, 0.50, 0.92), rect(0.18, 0.20, 0.40, 0.80)]),
    }
}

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
        GeoNodeKind::StringToCurves {
            input,
            size,
            align_x,
            character_spacing,
            word_spacing,
            line_spacing,
        } => {
            let s = as_string(&ev(input, visiting, cache)?, node_id, "StringToCurves")?;
            let em = size.abs().max(1e-6);
            let cspace = if character_spacing.is_finite() { *character_spacing } else { 1.0 };
            let wspace = if word_spacing.is_finite() { *word_spacing } else { 1.0 };
            let lspace = if line_spacing.is_finite() { *line_spacing } else { 1.0 };

            let mut points: Vec<Vec3> = Vec::new();
            let mut spline_offsets: Vec<i64> = Vec::new();
            let mut cyclic_flags: Vec<bool> = Vec::new();
            let mut glyph_indices: Vec<i64> = Vec::new();

            let mut line_data: Vec<(String, Vec<(char, f64, Vec<Vec<[f64; 2]>>)>, f64)> = Vec::new();
            let mut max_line_w = 0.0f64;
            for line in s.split('\n') {
                let mut items = Vec::new();
                let mut total_w = 0.0f64;
                for ch in line.chars() {
                    let (raw_adv, mut polys) = glyph_closed_outline(ch);
                    // Blender's default Bfont uses ~0.691 cap height per 1.0 em Size
                    // (vs 1.0 normalized height in `glyph_closed_outline`).
                    for lp in &mut polys {
                        for p in lp {
                            p[0] *= 0.90;
                            p[1] *= 0.691;
                        }
                    }
                    let base_adv = raw_adv * 0.90;
                    let step = if ch == ' ' { base_adv * wspace } else { base_adv * cspace };
                    items.push((ch, step, polys));
                    total_w += step;
                }
                if total_w > max_line_w {
                    max_line_w = total_w;
                }
                line_data.push((line.to_string(), items, total_w));
            }
            let align_lc = align_x.trim().to_ascii_lowercase();
            let mut glyph_cursor = 0i64;
            for (li, (line_str, line_advances, total_w)) in line_data.into_iter().enumerate() {
                let spaces = line_str.chars().filter(|&c| c == ' ').count();
                let extra_space = if align_lc == "justify" && spaces > 0 && max_line_w > total_w {
                    (max_line_w - total_w) / spaces as f64
                } else {
                    0.0
                };
                let x_shift = match align_lc.as_str() {
                    "center" => -total_w * 0.5,
                    "right" => -total_w,
                    _ => 0.0,
                };
                let y_base = -(li as f64) * 1.25 * lspace * em;
                let mut pen_x = x_shift;
                for (ch, step, polys) in line_advances {
                    for poly in polys {
                        if poly.len() < 3 {
                            continue;
                        }
                        spline_offsets.push(points.len() as i64);
                        cyclic_flags.push(true);
                        for p2 in poly {
                            points.push(Vec3::new((pen_x + p2[0]) * em, p2[1] * em + y_base, 0.0));
                            glyph_indices.push(glyph_cursor);
                        }
                    }
                    pen_x += step + if ch == ' ' { extra_space } else { 0.0 };
                    glyph_cursor += 1;
                }
            }

            let mut attributes = crate::core::attributes::GeometryAttributes::new();
            attributes.attributes.insert(
                "spline_offsets".into(),
                crate::core::attributes::NamedAttribute::new(
                    "spline_offsets",
                    crate::core::attributes::AttributeDomain::Curve,
                    crate::core::attributes::AttributeStorage::Int(spline_offsets),
                ),
            );
            attributes.attributes.insert(
                "cyclic".into(),
                crate::core::attributes::NamedAttribute::new(
                    "cyclic",
                    crate::core::attributes::AttributeDomain::Curve,
                    crate::core::attributes::AttributeStorage::Bool(cyclic_flags),
                ),
            );
            attributes.attributes.insert(
                "glyph_index".into(),
                crate::core::attributes::NamedAttribute::new(
                    "glyph_index",
                    crate::core::attributes::AttributeDomain::Point,
                    crate::core::attributes::AttributeStorage::Int(glyph_indices),
                ),
            );
            Ok(GeoValue::AttributedCurve {
                handles_left: points.clone(),
                handles_right: points.clone(),
                points,
                spline_type: crate::nodes::curve::CurveSplineType::Poly,
                attributes,
            })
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
