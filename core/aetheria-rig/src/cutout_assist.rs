//! Clean-room 2.5D Cutout Placement Proposal, Overlap Depth Graph,
//! Debug Overlay Renderer, and Reversible Adjustment Ledger (P1.1).
//!
//! Strictly non-destructive: proposals emit JSON + debug overlay PNG for review
//! without overwriting `cutout-rig.json`, and every adjustment is recorded with
//! rollback (`beforeState` / `revert`).

use crate::asset_manifest::ReviewVerdict;
use crate::encode_rgba_png;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone)]
pub struct CutoutProposalPartInput {
    pub part_id: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposedPartPlacement {
    pub part_id: String,
    pub offset_px: [i32; 2],
    pub size_px: [u32; 2],
    pub scale: f32,
    pub center_norm: [f32; 2],
    pub pivot_norm: [f32; 2],
    pub suggested_z_order: i32,
    pub confidence: f32,
    pub cycle_broken: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutoutPlacementProposal {
    pub schema: String,
    pub binding: bool,
    pub note: String,
    pub assembled_size: [u32; 2],
    pub overlap_cycles_detected: usize,
    pub placements: Vec<ProposedPartPlacement>,
    #[serde(default)]
    pub overlay_path: Option<String>,
}

fn eval_candidate_score(
    asm_w: u32,
    asm_h: u32,
    asm_rgba: &[u8],
    part: &CutoutProposalPartInput,
    ox: i32,
    oy: i32,
    scale: f32,
    stride: u32,
) -> (f32, f32, usize) {
    let pw = part.width;
    let ph = part.height;
    let out_w = ((pw as f32 * scale).round() as i32).max(1);
    let out_h = ((ph as f32 * scale).round() as i32).max(1);

    let mut weighted_err = 0.0f32;
    let mut fg_count = 0usize;
    let mut matched_fg = 0usize;

    let step = stride.max(1) as i32;
    let mut sy = 0i32;
    while sy < out_h {
        let py = ((sy as f32 / scale).floor() as u32).min(ph - 1);
        let ay = oy + sy;
        let mut sx = 0i32;
        while sx < out_w {
            let px = ((sx as f32 / scale).floor() as u32).min(pw - 1);
            let p_idx = ((py * pw + px) * 4) as usize;
            let pa = part.rgba[p_idx + 3];
            if pa >= 48 {
                fg_count += 1;
                let ax = ox + sx;
                if ax < 0 || ay < 0 || ax >= asm_w as i32 || ay >= asm_h as i32 {
                    weighted_err += 1.25;
                } else {
                    let a_idx = (((ay as u32) * asm_w + (ax as u32)) * 4) as usize;
                    let aa = asm_rgba[a_idx + 3];
                    if aa < 32 {
                        weighted_err += 1.1;
                    } else {
                        matched_fg += 1;
                        let dr = (part.rgba[p_idx] as f32 - asm_rgba[a_idx] as f32).abs();
                        let dg = (part.rgba[p_idx + 1] as f32 - asm_rgba[a_idx + 1] as f32).abs();
                        let db = (part.rgba[p_idx + 2] as f32 - asm_rgba[a_idx + 2] as f32).abs();
                        weighted_err += (dr + dg + db) / (3.0 * 255.0);
                    }
                }
            }
            sx += step;
        }
        sy += step;
    }

    if fg_count == 0 {
        return (f32::MAX, 0.0, 0);
    }
    let mean_err = weighted_err / fg_count as f32;
    let overlap_ratio = matched_fg as f32 / fg_count as f32;
    let conf = ((1.0 - mean_err).clamp(0.0, 1.0) * overlap_ratio).clamp(0.0, 1.0);
    (mean_err, conf, fg_count)
}

fn match_single_part(
    asm_w: u32,
    asm_h: u32,
    asm_rgba: &[u8],
    part: &CutoutProposalPartInput,
    scales: &[f32],
) -> (i32, i32, f32, f32) {
    let mut best_err = f32::MAX;
    let mut best_x = 0i32;
    let mut best_y = 0i32;
    let mut best_s = 1.0f32;
    let mut best_conf = 0.0f32;

    let mut has_part_fg = false;
    for px in part.rgba.chunks_exact(4) {
        if px[3] >= 48 {
            has_part_fg = true;
            break;
        }
    }
    if !has_part_fg || part.width == 0 || part.height == 0 {
        return (0, 0, 1.0, 0.0);
    }

    let coarse_step = (asm_w.min(asm_h) / 48).clamp(2, 6) as i32;
    for &s in scales {
        let out_w = ((part.width as f32 * s).round() as i32).max(1);
        let out_h = ((part.height as f32 * s).round() as i32).max(1);
        if out_w > asm_w as i32 + 32 || out_h > asm_h as i32 + 32 {
            continue;
        }
        let min_x = -(out_w / 4);
        let max_x = (asm_w as i32) - (out_w * 3 / 4);
        let min_y = -(out_h / 4);
        let max_y = (asm_h as i32) - (out_h * 3 / 4);

        let mut oy = min_y;
        while oy <= max_y.max(min_y) {
            let mut ox = min_x;
            while ox <= max_x.max(min_x) {
                let (err, conf, _) =
                    eval_candidate_score(asm_w, asm_h, asm_rgba, part, ox, oy, s, 2);
                if err < best_err {
                    best_err = err;
                    best_x = ox;
                    best_y = oy;
                    best_s = s;
                    best_conf = conf;
                }
                ox += coarse_step;
            }
            oy += coarse_step;
        }
    }

    // 1 px fine local refinement around best coarse match
    let r = coarse_step + 1;
    let bx = best_x;
    let by = best_y;
    for oy in (by - r)..=(by + r) {
        for ox in (bx - r)..=(bx + r) {
            let (err, conf, _) =
                eval_candidate_score(asm_w, asm_h, asm_rgba, part, ox, oy, best_s, 1);
            if err < best_err {
                best_err = err;
                best_x = ox;
                best_y = oy;
                best_conf = conf;
            }
        }
    }

    (best_x, best_y, best_s, best_conf)
}

fn overlap_front_evidence(
    asm_w: u32,
    asm_h: u32,
    asm_rgba: &[u8],
    a: (&CutoutProposalPartInput, i32, i32, f32),
    b: (&CutoutProposalPartInput, i32, i32, f32),
) -> Option<bool> {
    let (pa, ax0, ay0, sa) = a;
    let (pb, bx0, by0, sb) = b;
    let ax1 = ax0 + (pa.width as f32 * sa).round() as i32;
    let ay1 = ay0 + (pa.height as f32 * sa).round() as i32;
    let bx1 = bx0 + (pb.width as f32 * sb).round() as i32;
    let by1 = by0 + (pb.height as f32 * sb).round() as i32;

    let ix0 = ax0.max(bx0).max(0);
    let iy0 = ay0.max(by0).max(0);
    let ix1 = ax1.min(bx1).min(asm_w as i32);
    let iy1 = ay1.min(by1).min(asm_h as i32);
    if ix1 <= ix0 || iy1 <= iy0 {
        return None;
    }

    let mut cnt = 0usize;
    let mut err_a = 0.0f32;
    let mut err_b = 0.0f32;
    for y in iy0..iy1 {
        let pay = (((y - ay0) as f32 / sa).floor() as i32).clamp(0, pa.height as i32 - 1) as u32;
        let pby = (((y - by0) as f32 / sb).floor() as i32).clamp(0, pb.height as i32 - 1) as u32;
        for x in ix0..ix1 {
            let pax = (((x - ax0) as f32 / sa).floor() as i32).clamp(0, pa.width as i32 - 1) as u32;
            let pbx = (((x - bx0) as f32 / sb).floor() as i32).clamp(0, pb.width as i32 - 1) as u32;
            let ai = ((pay * pa.width + pax) * 4) as usize;
            let bi = ((pby * pb.width + pbx) * 4) as usize;
            if pa.rgba[ai + 3] < 48 || pb.rgba[bi + 3] < 48 {
                continue;
            }
            let asmi = (((y as u32) * asm_w + (x as u32)) * 4) as usize;
            if asm_rgba[asmi + 3] < 32 {
                continue;
            }
            cnt += 1;
            for c in 0..3 {
                err_a += (pa.rgba[ai + c] as f32 - asm_rgba[asmi + c] as f32).abs();
                err_b += (pb.rgba[bi + c] as f32 - asm_rgba[asmi + c] as f32).abs();
            }
        }
    }
    if cnt < 4 {
        return None;
    }
    let ma = err_a / (cnt as f32 * 3.0);
    let mb = err_b / (cnt as f32 * 3.0);
    if (ma - mb).abs() < 4.0 {
        None
    } else {
        // True means `a` explains assembled pixels significantly better -> `a` is IN FRONT of `b`!
        Some(ma < mb)
    }
}

fn draw_box_border(
    buf: &mut [u8],
    w: u32,
    h: u32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    col: [u8; 4],
) {
    let lx0 = x0.clamp(0, w as i32 - 1) as u32;
    let ly0 = y0.clamp(0, h as i32 - 1) as u32;
    let lx1 = x1.clamp(0, w as i32 - 1) as u32;
    let ly1 = y1.clamp(0, h as i32 - 1) as u32;
    for x in lx0..=lx1 {
        for yy in [ly0, ly1] {
            let p = ((yy * w + x) * 4) as usize;
            buf[p..p + 4].copy_from_slice(&col);
        }
    }
    for y in ly0..=ly1 {
        for xx in [lx0, lx1] {
            let p = ((y * w + xx) * 4) as usize;
            buf[p..p + 4].copy_from_slice(&col);
        }
    }
}

/// Estimates 2.5D part placements + topological Z-order + debug overlay PNG without modifying rigs.
pub fn propose_cutout_placements(
    assembled_w: u32,
    assembled_h: u32,
    assembled_rgba: &[u8],
    parts: &[CutoutProposalPartInput],
    scales: &[f32],
) -> Result<(CutoutPlacementProposal, Vec<u8>), String> {
    if assembled_w == 0 || assembled_h == 0 || parts.is_empty() {
        return Err("[PERIKSA] propose_cutout_placements membutuhkan assembled view valid dan minimal 1 part.".into());
    }
    let search_scales = if scales.is_empty() { &[0.9, 1.0, 1.1][..] } else { scales };

    let mut matched = Vec::with_capacity(parts.len());
    for part in parts {
        let (ox, oy, scale, conf) =
            match_single_part(assembled_w, assembled_h, assembled_rgba, part, search_scales);
        matched.push((part, ox, oy, scale, conf));
    }

    // Build directed graph edges: back -> front (`u -> v` means `u` is behind `v`)
    let n = matched.len();
    let mut adj = vec![Vec::<usize>::new(); n];
    let mut indeg = vec![0usize; n];
    for i in 0..n {
        for j in (i + 1)..n {
            let a = (matched[i].0, matched[i].1, matched[i].2, matched[i].3);
            let b = (matched[j].0, matched[j].1, matched[j].2, matched[j].3);
            if let Some(a_front_of_b) =
                overlap_front_evidence(assembled_w, assembled_h, assembled_rgba, a, b)
            {
                if a_front_of_b {
                    adj[j].push(i);
                    indeg[i] += 1;
                } else {
                    adj[i].push(j);
                    indeg[j] += 1;
                }
            }
        }
    }

    // Kahn's topological sort with deterministic cycle breaking
    let mut q = VecDeque::new();
    for i in 0..n {
        if indeg[i] == 0 {
            q.push_back(i);
        }
    }
    let mut order = Vec::with_capacity(n);
    let mut placed_flag = vec![false; n];
    let mut cycle_broken_nodes = vec![false; n];
    let mut overlap_cycles_detected = 0usize;

    while order.len() < n {
        if q.is_empty() {
            // Break cycle at remaining node with minimum in-degree (highest confidence fallback)
            if let Some((pick, _)) = (0..n)
                .filter(|&i| !placed_flag[i])
                .map(|i| (i, indeg[i]))
                .min_by_key(|&(_, d)| d)
            {
                overlap_cycles_detected += 1;
                cycle_broken_nodes[pick] = true;
                q.push_back(pick);
            }
        }
        if let Some(u) = q.pop_front() {
            if placed_flag[u] {
                continue;
            }
            placed_flag[u] = true;
            order.push(u);
            for &v in &adj[u] {
                indeg[v] = indeg[v].saturating_sub(1);
                if indeg[v] == 0 && !placed_flag[v] {
                    q.push_back(v);
                }
            }
        }
    }

    let mut z_orders = vec![0i32; n];
    for (z, &node_idx) in order.iter().enumerate() {
        z_orders[node_idx] = z as i32;
    }

    // Render debug overlay PNG (dimmed assembled background + tinted boxes in back-to-front order)
    let mut overlay = vec![0u8; (assembled_w as usize) * (assembled_h as usize) * 4];
    for (i, px) in assembled_rgba.chunks_exact(4).enumerate() {
        let d = i * 4;
        if px[3] >= 16 {
            overlay[d] = ((px[0] as u16 + 255) / 2) as u8;
            overlay[d + 1] = ((px[1] as u16 + 255) / 2) as u8;
            overlay[d + 2] = ((px[2] as u16 + 255) / 2) as u8;
            overlay[d + 3] = 255;
        } else {
            overlay[d..d + 4].copy_from_slice(&[240, 240, 245, 255]);
        }
    }

    let palette: [[u8; 4]; 6] = [
        [230, 75, 75, 255],
        [45, 165, 220, 255],
        [55, 185, 105, 255],
        [235, 165, 45, 255],
        [165, 85, 220, 255],
        [235, 95, 165, 255],
    ];

    let mut placements = Vec::with_capacity(n);
    for idx in 0..n {
        let (part, ox, oy, scale, conf) = matched[idx];
        let bw = ((part.width as f32 * scale).round() as u32).max(1);
        let bh = ((part.height as f32 * scale).round() as u32).max(1);
        let col = palette[idx % palette.len()];

        // Composite proposed pixels inside overlay + bounding box
        for sy in 0..bh as i32 {
            let ay = oy + sy;
            if ay < 0 || ay >= assembled_h as i32 {
                continue;
            }
            let py = ((sy as f32 / scale).floor() as u32).min(part.height - 1);
            for sx in 0..bw as i32 {
                let ax = ox + sx;
                if ax < 0 || ax >= assembled_w as i32 {
                    continue;
                }
                let px = ((sx as f32 / scale).floor() as u32).min(part.width - 1);
                let si = ((py * part.width + px) * 4) as usize;
                if part.rgba[si + 3] >= 48 {
                    let di = (((ay as u32) * assembled_w + (ax as u32)) * 4) as usize;
                    overlay[di] = ((part.rgba[si] as u16 * 3 + col[0] as u16) / 4) as u8;
                    overlay[di + 1] = ((part.rgba[si + 1] as u16 * 3 + col[1] as u16) / 4) as u8;
                    overlay[di + 2] = ((part.rgba[si + 2] as u16 * 3 + col[2] as u16) / 4) as u8;
                    overlay[di + 3] = 255;
                }
            }
        }
        draw_box_border(
            &mut overlay,
            assembled_w,
            assembled_h,
            ox,
            oy,
            ox + bw as i32 - 1,
            oy + bh as i32 - 1,
            col,
        );

        let cx = ((ox as f32 + bw as f32 * 0.5) / assembled_w as f32).clamp(0.0, 1.0);
        let cy = ((oy as f32 + bh as f32 * 0.5) / assembled_h as f32).clamp(0.0, 1.0);
        placements.push(ProposedPartPlacement {
            part_id: part.part_id.clone(),
            offset_px: [ox, oy],
            size_px: [bw, bh],
            scale,
            center_norm: [(cx * 1000.0).round() / 1000.0, (cy * 1000.0).round() / 1000.0],
            pivot_norm: [0.5, 0.5],
            suggested_z_order: z_orders[idx],
            confidence: (conf * 1000.0).round() / 1000.0,
            cycle_broken: cycle_broken_nodes[idx],
        });
    }

    let overlay_png = encode_rgba_png(assembled_w, assembled_h, overlay)?;
    let proposal = CutoutPlacementProposal {
        schema: "aetheria.cutout_proposal.v1".to_string(),
        binding: false,
        note: "Non-destructive placement proposal; apply explicitly via cutout_adjust or review.".to_string(),
        assembled_size: [assembled_w, assembled_h],
        overlap_cycles_detected,
        placements,
        overlay_path: None,
    };
    Ok((proposal, overlay_png))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartPlacementState {
    pub part_id: String,
    pub offset_px: [f32; 2],
    pub pivot_norm: [f32; 2],
    pub z_order: i32,
    pub scale: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustmentDelta {
    #[serde(default)]
    pub dx_px: f32,
    #[serde(default)]
    pub dy_px: f32,
    #[serde(default)]
    pub pivot_dx: f32,
    #[serde(default)]
    pub pivot_dy: f32,
    #[serde(default)]
    pub z_order_delta: i32,
    #[serde(default = "default_one")]
    pub scale_mul: f32,
}

fn default_one() -> f32 {
    1.0
}

impl Default for AdjustmentDelta {
    fn default() -> Self {
        Self {
            dx_px: 0.0,
            dy_px: 0.0,
            pivot_dx: 0.0,
            pivot_dy: 0.0,
            z_order_delta: 0,
            scale_mul: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustmentReview {
    pub status: ReviewVerdict,
    pub evidence: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustmentRecord {
    pub id: usize,
    pub part_id: String,
    pub source: String,
    pub delta: AdjustmentDelta,
    pub before_state: PartPlacementState,
    pub after_state: PartPlacementState,
    pub review: AdjustmentReview,
    pub reverted: bool,
}

/// Clean-room reversible adjustment ledger (`cutout-adjustments.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustmentLedger {
    pub schema: String,
    pub states: Vec<PartPlacementState>,
    pub records: Vec<AdjustmentRecord>,
}

impl Default for AdjustmentLedger {
    fn default() -> Self {
        Self {
            schema: "aetheria.cutout_adjustments.v1".to_string(),
            states: Vec::new(),
            records: Vec::new(),
        }
    }
}

impl AdjustmentLedger {
    pub fn from_proposal(proposal: &CutoutPlacementProposal) -> Self {
        let states = proposal
            .placements
            .iter()
            .map(|p| PartPlacementState {
                part_id: p.part_id.clone(),
                offset_px: [p.offset_px[0] as f32, p.offset_px[1] as f32],
                pivot_norm: p.pivot_norm,
                z_order: p.suggested_z_order,
                scale: p.scale,
            })
            .collect();
        Self {
            schema: "aetheria.cutout_adjustments.v1".to_string(),
            states,
            records: Vec::new(),
        }
    }

    pub fn apply_adjustment(
        &mut self,
        part_id: &str,
        source: &str,
        delta: AdjustmentDelta,
        evidence: &str,
    ) -> Result<&AdjustmentRecord, String> {
        if !delta.dx_px.is_finite()
            || !delta.dy_px.is_finite()
            || !delta.pivot_dx.is_finite()
            || !delta.pivot_dy.is_finite()
            || !delta.scale_mul.is_finite()
            || delta.dx_px.abs() > 1e5
            || delta.dy_px.abs() > 1e5
            || delta.scale_mul <= 0.0
            || delta.scale_mul < 1e-3
            || delta.scale_mul > 1e3
        {
            return Err("[PERIKSA] Adjustment delta harus finite dan berada di rentang [-100000, 100000] px, scaleMul [0.001, 1000].".into());
        }
        let Some(state) = self.states.iter_mut().find(|s| s.part_id == part_id) else {
            return Err(format!("[PERIKSA] partId '{}' tidak ditemukan di adjustment ledger.", part_id));
        };
        if !state.offset_px.iter().all(|v| v.is_finite())
            || !state.scale.is_finite()
            || state.scale <= 0.0
        {
            return Err(format!("[PERIKSA] State part '{}' tidak valid (offset/scale harus finite, scale > 0).", part_id));
        }
        let before = state.clone();
        let mut after = before.clone();
        after.offset_px[0] += delta.dx_px;
        after.offset_px[1] += delta.dy_px;
        after.pivot_norm[0] = (after.pivot_norm[0] + delta.pivot_dx).clamp(0.0, 1.0);
        after.pivot_norm[1] = (after.pivot_norm[1] + delta.pivot_dy).clamp(0.0, 1.0);
        after.z_order = after.z_order.checked_add(delta.z_order_delta)
            .ok_or_else(|| "[PERIKSA] zOrder overflow pada adjustment.".to_string())?;
        after.scale *= delta.scale_mul;
        if !after.offset_px.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
            || !after.pivot_norm.iter().all(|v| v.is_finite())
            || !after.scale.is_finite()
            || !(1e-6..=1e6).contains(&after.scale)
        {
            return Err("[PERIKSA] Hasil adjustment di luar rentang aman (offset ±1000000 px, scale [0.000001, 1000000]).".into());
        }
        *state = after.clone();

        let id = self.records.len() + 1;
        self.records.push(AdjustmentRecord {
            id,
            part_id: part_id.to_string(),
            source: source.trim().to_string(),
            delta,
            before_state: before,
            after_state: after,
            review: AdjustmentReview {
                status: ReviewVerdict::Pending,
                evidence: evidence.trim().to_string(),
            },
            reverted: false,
        });
        Ok(self.records.last().unwrap())
    }

    pub fn revert_last(&mut self) -> Result<usize, String> {
        let Some(pos) = self.records.iter().rposition(|r| !r.reverted) else {
            return Err("[PERIKSA] Tidak ada adjustment aktif untuk di-revert.".into());
        };
        let rec_id = self.records[pos].id;
        let part_id = self.records[pos].part_id.clone();
        let before = self.records[pos].before_state.clone();
        if let Some(state) = self.states.iter_mut().find(|s| s.part_id == part_id) {
            *state = before;
        }
        self.records[pos].reverted = true;
        Ok(rec_id)
    }

    pub fn approve_record(&mut self, record_id: usize, verdict: ReviewVerdict, evidence: &str) -> Result<(), String> {
        let Some(rec) = self.records.iter_mut().find(|r| r.id == record_id) else {
            return Err(format!("[PERIKSA] Adjustment record #{} tidak ditemukan.", record_id));
        };
        rec.review.status = verdict;
        if !evidence.trim().is_empty() {
            rec.review.evidence = evidence.trim().to_string();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid(w: u32, h: u32, col: [u8; 4]) -> Vec<u8> {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for px in buf.chunks_exact_mut(4) {
            px.copy_from_slice(&col);
        }
        buf
    }

    fn blit(dst: &mut [u8], dw: u32, dh: u32, src: &[u8], sw: u32, sh: u32, ox: u32, oy: u32) {
        for y in 0..sh {
            for x in 0..sw {
                let dx = ox + x;
                let dy = oy + y;
                if dx < dw && dy < dh {
                    let s = ((y * sw + x) * 4) as usize;
                    if src[s + 3] >= 48 {
                        let d = ((dy * dw + dx) * 4) as usize;
                        dst[d..d + 4].copy_from_slice(&src[s..s + 4]);
                    }
                }
            }
        }
    }

    #[test]
    fn adjustment_rejects_non_finite_and_overflow_without_mutating_state() {
        let proposal = CutoutPlacementProposal {
            schema: "aetheria.cutout_proposal.v1".into(),
            binding: false,
            note: String::new(),
            assembled_size: [16, 16],
            overlap_cycles_detected: 0,
            placements: vec![ProposedPartPlacement {
                part_id: "part".into(), offset_px: [1, 2], size_px: [4, 4], scale: 1.0,
                center_norm: [0.5, 0.5], pivot_norm: [0.5, 0.5], suggested_z_order: 0,
                confidence: 1.0, cycle_broken: false,
            }],
            overlay_path: None,
        };
        let mut ledger = AdjustmentLedger::from_proposal(&proposal);
        let before = ledger.states[0].clone();
        assert!(ledger.apply_adjustment("part", "test", AdjustmentDelta { dx_px: f32::INFINITY, ..Default::default() }, "").is_err());
        assert!(ledger.apply_adjustment("part", "test", AdjustmentDelta { scale_mul: 1e30, ..Default::default() }, "").is_err());
        ledger.states[0].z_order = 1;
        assert!(ledger.apply_adjustment("part", "test", AdjustmentDelta { z_order_delta: i32::MAX, ..Default::default() }, "").is_err());
        assert_eq!(ledger.states[0].offset_px, before.offset_px);
        assert_eq!(ledger.states[0].scale, before.scale);
    }

    #[test]
    fn proposes_known_part_offsets_and_occlusion_order_plus_reversible_ledger() {
        let aw = 120u32;
        let ah = 120u32;
        let mut assembled = vec![0u8; (aw * ah * 4) as usize];

        let back_part = make_solid(40, 40, [40, 90, 210, 255]);
        let front_part = make_solid(24, 24, [235, 70, 60, 255]);

        // Composite back at (20, 30), then front overlapping at (36, 42)
        blit(&mut assembled, aw, ah, &back_part, 40, 40, 20, 30);
        blit(&mut assembled, aw, ah, &front_part, 24, 24, 36, 42);

        let inputs = vec![
            CutoutProposalPartInput { part_id: "back".into(), width: 40, height: 40, rgba: back_part },
            CutoutProposalPartInput { part_id: "front".into(), width: 24, height: 24, rgba: front_part },
        ];
        let (proposal, overlay_png) =
            propose_cutout_placements(aw, ah, &assembled, &inputs, &[1.0]).expect("proposal");
        assert!(!proposal.binding);
        assert!(overlay_png.len() > 100);

        let back_p = proposal.placements.iter().find(|p| p.part_id == "back").unwrap();
        let front_p = proposal.placements.iter().find(|p| p.part_id == "front").unwrap();
        assert!((back_p.offset_px[0] - 20).abs() <= 1, "back x={}", back_p.offset_px[0]);
        assert!((back_p.offset_px[1] - 30).abs() <= 1, "back y={}", back_p.offset_px[1]);
        assert!((front_p.offset_px[0] - 36).abs() <= 1, "front x={}", front_p.offset_px[0]);
        assert!((front_p.offset_px[1] - 42).abs() <= 1, "front y={}", front_p.offset_px[1]);
        assert!(
            front_p.suggested_z_order > back_p.suggested_z_order,
            "front z ({}) must be > back z ({})",
            front_p.suggested_z_order,
            back_p.suggested_z_order
        );

        let mut ledger = AdjustmentLedger::from_proposal(&proposal);
        let orig_state = ledger.states.iter().find(|s| s.part_id == "front").unwrap().clone();
        ledger
            .apply_adjustment(
                "front",
                "vision_qa",
                AdjustmentDelta { dx_px: 5.0, dy_px: -3.0, z_order_delta: 2, ..Default::default() },
                "align shoulder seam",
            )
            .unwrap();
        let moved_state = ledger.states.iter().find(|s| s.part_id == "front").unwrap();
        assert_eq!(moved_state.offset_px[0], orig_state.offset_px[0] + 5.0);
        assert_eq!(moved_state.z_order, orig_state.z_order + 2);

        ledger.revert_last().unwrap();
        let reverted_state = ledger.states.iter().find(|s| s.part_id == "front").unwrap();
        assert_eq!(reverted_state, &orig_state);
        assert!(ledger.records[0].reverted);
    }
}
