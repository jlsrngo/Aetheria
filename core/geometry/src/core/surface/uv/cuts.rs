//! Split-cut candidates and offline split-oracle sample types.
use crate::uv_policy::{score_split_cut, SPLIT_FRACS, UV_SPLIT_FEATURE_DIM};

use super::types::Chart;

/// A single candidate 2D chart split cut (`4 axes × 7 fractions = 28` candidates) with cheap O(F) features.
pub(crate) struct CutCandidate {
    pub(crate) axis: usize,
    pub(crate) cut_val: f64,
    pub(crate) feats: [f32; UV_SPLIT_FEATURE_DIM],
    pub(crate) score: i32,
}

/// Offline oracle sample for training the tiny `int4` chart split-cut pre-ranker (`UvSplitNet`).
#[derive(Debug, Clone)]
pub struct SplitOracleCandidate {
    pub feats: [f32; UV_SPLIT_FEATURE_DIM],
    /// Exact post-LSCM relative bbox reduction `(parent_bb - sum_child_bb) / parent_bb` (or -1.0 if bad).
    pub exact_gain: f64,
}

#[derive(Debug, Clone)]
pub struct SplitOracleGroup {
    pub candidates: Vec<SplitOracleCandidate>,
}

const CUT_AXES: [(f64, f64, f64, f64); 4] = [
    (1.0, 0.0, 0.0, 1.0),
    (0.0, 1.0, -1.0, 0.0),
    (
        std::f64::consts::FRAC_1_SQRT_2,
        std::f64::consts::FRAC_1_SQRT_2,
        -std::f64::consts::FRAC_1_SQRT_2,
        std::f64::consts::FRAC_1_SQRT_2,
    ),
    (
        std::f64::consts::FRAC_1_SQRT_2,
        -std::f64::consts::FRAC_1_SQRT_2,
        std::f64::consts::FRAC_1_SQRT_2,
        std::f64::consts::FRAC_1_SQRT_2,
    ),
];

/// Extract cheap O(F_chart) 2D features for up to 28 candidate cuts (`U / V / +45° / -45° × 7 fracs`)
/// on a concave chart, and score each candidate with `score_split_cut`.
pub(crate) fn generate_cut_candidates(
    ch: &Chart,
    face_a: &[f64],
    ch_bb: f64,
    area3: f64,
    fill: f64,
    depth: usize,
    min_child_faces: usize,
) -> Vec<CutCandidate> {
    let nf = ch.faces.len();
    let max_wh = ch.w.max(ch.h).max(1e-9);
    let area3_safe = area3.max(1e-12);

    // Precompute per-face UV centroid and 3D area once
    let mut f_uv_c: Vec<[f64; 2]> = Vec::with_capacity(nf);
    let mut f_area: Vec<f64> = Vec::with_capacity(nf);
    for (lfi, &fi) in ch.faces.iter().enumerate() {
        let lv = &ch.face_local_verts[lfi];
        let inv_k = 1.0 / (lv.len().max(1) as f64);
        let (mut su, mut sv) = (0.0, 0.0);
        for &v in lv {
            su += ch.uvs[v][0];
            sv += ch.uvs[v][1];
        }
        f_uv_c.push([su * inv_k, sv * inv_k]);
        f_area.push(face_a[fi]);
    }

    let mut cands = Vec::with_capacity(28);
    let mut f_p = vec![0.0f64; nf];
    let mut f_q = vec![0.0f64; nf];
    let mut f_pmin = vec![0.0f64; nf];
    let mut f_pmax = vec![0.0f64; nf];
    let mut f_qmin = vec![0.0f64; nf];
    let mut f_qmax = vec![0.0f64; nf];

    for (axis, &(dx, dy, qx, qy)) in CUT_AXES.iter().enumerate() {
        let (mut lo_p, mut hi_p) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut lo_q, mut hi_q) = (f64::INFINITY, f64::NEG_INFINITY);
        for lfi in 0..nf {
            let cp = f_uv_c[lfi][0] * dx + f_uv_c[lfi][1] * dy;
            let cq = f_uv_c[lfi][0] * qx + f_uv_c[lfi][1] * qy;
            f_p[lfi] = cp;
            f_q[lfi] = cq;
            let (mut pmn, mut pmx) = (f64::INFINITY, f64::NEG_INFINITY);
            let (mut qmn, mut qmx) = (f64::INFINITY, f64::NEG_INFINITY);
            for &v in &ch.face_local_verts[lfi] {
                let p = ch.uvs[v][0] * dx + ch.uvs[v][1] * dy;
                let q = ch.uvs[v][0] * qx + ch.uvs[v][1] * qy;
                pmn = pmn.min(p);
                pmx = pmx.max(p);
                qmn = qmn.min(q);
                qmx = qmx.max(q);
            }
            f_pmin[lfi] = pmn;
            f_pmax[lfi] = pmx;
            f_qmin[lfi] = qmn;
            f_qmax[lfi] = qmx;
            lo_p = lo_p.min(pmn);
            hi_p = hi_p.max(pmx);
            lo_q = lo_q.min(qmn);
            hi_q = hi_q.max(qmx);
        }
        let span_p = (hi_p - lo_p).max(1e-9);
        let span_q = (hi_q - lo_q).max(1e-9);
        let slab_half = span_p * 0.055;

        for &frac in &SPLIT_FRACS {
            let cut_val = lo_p + span_p * frac;
            let mut l_cnt = 0usize;
            let mut r_cnt = 0usize;
            let mut l_area = 0.0f64;
            let mut r_area = 0.0f64;
            let mut slab_area = 0.0f64;
            let mut cross_cnt = 0usize;

            let (mut l_pmn, mut l_pmx, mut l_qmn, mut l_qmx) = (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            );
            let (mut r_pmn, mut r_pmx, mut r_qmn, mut r_qmx) = (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            );
            let (mut c_qmn, mut c_qmx) = (f64::INFINITY, f64::NEG_INFINITY);

            for lfi in 0..nf {
                let a = f_area[lfi];
                if f_p[lfi] <= cut_val {
                    l_cnt += 1;
                    l_area += a;
                    l_pmn = l_pmn.min(f_pmin[lfi]);
                    l_pmx = l_pmx.max(f_pmax[lfi]);
                    l_qmn = l_qmn.min(f_qmin[lfi]);
                    l_qmx = l_qmx.max(f_qmax[lfi]);
                } else {
                    r_cnt += 1;
                    r_area += a;
                    r_pmn = r_pmn.min(f_pmin[lfi]);
                    r_pmx = r_pmx.max(f_pmax[lfi]);
                    r_qmn = r_qmn.min(f_qmin[lfi]);
                    r_qmx = r_qmx.max(f_qmax[lfi]);
                }
                if (f_p[lfi] - cut_val).abs() <= slab_half {
                    slab_area += a;
                }
                if f_pmin[lfi] <= cut_val && f_pmax[lfi] >= cut_val {
                    cross_cnt += 1;
                    c_qmn = c_qmn.min(f_qmin[lfi]);
                    c_qmx = c_qmx.max(f_qmax[lfi]);
                }
            }
            if l_cnt < min_child_faces || r_cnt < min_child_faces {
                continue;
            }
            let l_bb = ((l_pmx - l_pmn).max(1e-7) * (l_qmx - l_qmn).max(1e-7)).max(1e-9);
            let r_bb = ((r_pmx - r_pmn).max(1e-7) * (r_qmx - r_qmn).max(1e-7)).max(1e-9);
            let aabb_gain = ((ch_bb - (l_bb + r_bb)) / ch_bb).clamp(-0.5, 1.0);
            let cross_span_fill = if c_qmn <= c_qmx {
                ((c_qmx - c_qmn) / span_q).clamp(0.0, 1.0)
            } else {
                0.0
            };

            let feats = [
                frac as f32,
                ((frac - 0.5).abs() * 2.0) as f32,
                if axis >= 2 { 1.0 } else { 0.0 },
                (span_p / max_wh).clamp(0.0, 1.5) as f32,
                (l_area / area3_safe).clamp(0.0, 1.0) as f32,
                ((l_cnt.min(r_cnt) as f64 / (nf as f64)) * 2.0).clamp(0.0, 1.0) as f32,
                (l_bb / ch_bb).clamp(0.0, 1.5) as f32,
                (r_bb / ch_bb).clamp(0.0, 1.5) as f32,
                aabb_gain as f32,
                (l_area / l_bb).clamp(0.0, 1.0) as f32,
                (r_area / r_bb).clamp(0.0, 1.0) as f32,
                (slab_area / area3_safe).clamp(0.0, 1.0) as f32,
                cross_span_fill as f32,
                ((cross_cnt as f64) / (nf as f64)).clamp(0.0, 1.0) as f32,
                fill.clamp(0.0, 1.0) as f32,
                ((depth as f64) / 5.0).clamp(0.0, 1.0) as f32,
            ];
            let score = score_split_cut(&feats);
            cands.push(CutCandidate {
                axis,
                cut_val,
                feats,
                score,
            });
        }
    }
    cands
}

pub(crate) fn partition_chart_by_cut(
    ch: &Chart,
    axis: usize,
    cut_val: f64,
) -> (Vec<usize>, Vec<usize>) {
    let (dx, dy, _, _) = CUT_AXES[axis];
    let mut a_faces = Vec::new();
    let mut b_faces = Vec::new();
    for (lfi, &fi) in ch.faces.iter().enumerate() {
        let lv = &ch.face_local_verts[lfi];
        let inv_k = 1.0 / (lv.len().max(1) as f64);
        let (mut su, mut sv) = (0.0, 0.0);
        for &v in lv {
            su += ch.uvs[v][0];
            sv += ch.uvs[v][1];
        }
        let proj = (su * dx + sv * dy) * inv_k;
        if proj <= cut_val {
            a_faces.push(fi);
        } else {
            b_faces.push(fi);
        }
    }
    (a_faces, b_faces)
}
