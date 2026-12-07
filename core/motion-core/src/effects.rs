//! Composable Effect State Machine (`MovePivot`, `HoldEnd`, `ClipToPrevious`, `Deferred`)
//! & Prefix-Checkpointed Byte-Budgeted LRU Render Cache (Pilar 5).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectMoves {
    pub shift: [f32; 2],
    pub sum: [f32; 2],
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl EffectMoves {
    pub fn step_non_clipped(&mut self, reported: [f32; 2], move_pivot: bool) {
        self.sum[0] += reported[0];
        self.sum[1] += reported[1];
        if move_pivot {
            self.shift[0] += reported[0];
            self.shift[1] += reported[1];
        }
        self.min[0] = self.min[0].min(self.sum[0]);
        self.min[1] = self.min[1].min(self.sum[1]);
        self.max[0] = self.max[0].max(self.sum[0]);
        self.max[1] = self.max[1].max(self.sum[1]);
    }

    pub fn step_clipped(&mut self, reported: [f32; 2]) {
        // Clipped effects leave `shift` & `sum` untouched, expanding only padding bounds `[min, max]`.
        let px = self.sum[0] + reported[0];
        let py = self.sum[1] + reported[1];
        self.min[0] = self.min[0].min(px);
        self.min[1] = self.min[1].min(py);
        self.max[0] = self.max[0].max(px);
        self.max[1] = self.max[1].max(py);
    }

    pub fn effective_pivot(&self, base_pivot: [f32; 2]) -> [f32; 2] {
        [base_pivot[0] + self.shift[0], base_pivot[1] + self.shift[1]]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectSpec {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub t: Option<[f32; 2]>,
    #[serde(default)]
    pub delta: [f32; 2],
    #[serde(default = "default_one")]
    pub intensity: f32,
    #[serde(default)]
    pub radius: f32,
    #[serde(default, alias = "base_pivot")]
    pub base_pivot: [f32; 2],
    #[serde(default, alias = "move_pivot")]
    pub move_pivot: bool,
    #[serde(default, alias = "hold_end")]
    pub hold_end: bool,
    #[serde(default, alias = "clip_to_previous")]
    pub clip_to_previous: bool,
    #[serde(default)]
    pub deferred: bool,
    #[serde(default, alias = "linked_content")]
    pub linked_content: Option<bool>,
    #[serde(default)]
    pub color: Option<[u8; 4]>,
    #[serde(default)]
    pub params: HashMap<String, f32>,
}

const KNOWN_EFFECT_KINDS: &[&str] = &[
    "move_pivot",
    "translate",
    "glow",
    "outline",
    "drop_shadow",
    "tint",
    "afterimage",
    "motion_blur",
    "shockwave",
    "hitflash",
    "rimlight",
    "innerglow",
    "hologram",
    "shine",
    "squash",
    "shake",
    "bob",
    "explode",
    "melt",
    "appear",
    "fade",
];

pub fn validate_effects(effects: &[EffectSpec], owner: &str) -> Result<(), String> {
    let mut ids = HashSet::new();
    for (idx, eff) in effects.iter().enumerate() {
        let id = eff.id.trim();
        if id.is_empty() || !ids.insert(id) {
            return Err(format!(
                "[PERIKSA] {}.effects[{}] id kosong atau duplikat '{}'",
                owner, idx, eff.id
            ));
        }
        let k = eff.kind.trim().to_ascii_lowercase();
        if !KNOWN_EFFECT_KINDS.contains(&k.as_str()) {
            return Err(format!(
                "[PERIKSA] {}.effects[{}].kind='{}' tidak dikenal (valid: [{}])",
                owner,
                idx,
                eff.kind,
                KNOWN_EFFECT_KINDS.join(", ")
            ));
        }
        if let Some(span) = eff.t {
            if !span[0].is_finite() || !span[1].is_finite() || span[0] < 0.0 || span[1] <= span[0] {
                return Err(format!(
                    "[PERIKSA] {}.effects[{}].t=[{}, {}] tidak valid (harus 0 <= t0 < t1)",
                    owner, idx, span[0], span[1]
                ));
            }
        }
        if !eff.delta[0].is_finite()
            || !eff.delta[1].is_finite()
            || !eff.intensity.is_finite()
            || !(0.0..=10.0).contains(&eff.intensity)
            || !eff.radius.is_finite()
            || eff.radius < 0.0
            || eff.radius > 256.0
        {
            return Err(format!(
                "[PERIKSA] {}.effects[{}] memiliki angka out-of-range atau NaN/Inf",
                owner, idx
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluatedEffectSample {
    pub active: bool,
    pub factor: f32,
    pub reported: [f32; 2],
    pub frozen_at_end: bool,
    pub inherited_pivot_only: bool,
}

/// Evaluates an effect at time `t` obeying the `HoldEnd` rule:
/// - Inside `[t0, t1]`: linear progress `u in 0..=1`
/// - After `t1` with `hold_end == true`:
///   - `content_changed == false` (linked): locks full evaluation (`factor = 1.0`, `reported = delta`)
///   - `content_changed == true` (unlinked): locks ONLY translation delta + pivot shift if `move_pivot`, resetting surface factor to `0.0`.
pub fn eval_effect_at_time(
    eff: &EffectSpec,
    t: f32,
    content_changed: bool,
) -> EvaluatedEffectSample {
    let (t0, t1) = eff.t.map(|s| (s[0], s[1])).unwrap_or((0.0, f32::INFINITY));
    if t < t0 {
        return EvaluatedEffectSample {
            active: false,
            factor: 0.0,
            reported: [0.0, 0.0],
            frozen_at_end: false,
            inherited_pivot_only: false,
        };
    }
    if t <= t1 {
        let u = if t1.is_finite() {
            ((t - t0) / (t1 - t0).max(1e-5)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        return EvaluatedEffectSample {
            active: true,
            factor: u,
            reported: [eff.delta[0] * u, eff.delta[1] * u],
            frozen_at_end: false,
            inherited_pivot_only: false,
        };
    }
    if !eff.hold_end {
        return EvaluatedEffectSample {
            active: false,
            factor: 0.0,
            reported: [0.0, 0.0],
            frozen_at_end: false,
            inherited_pivot_only: false,
        };
    }
    if !content_changed {
        EvaluatedEffectSample {
            active: true,
            factor: 1.0,
            reported: eff.delta,
            frozen_at_end: true,
            inherited_pivot_only: false,
        }
    } else if eff.move_pivot {
        EvaluatedEffectSample {
            active: true,
            factor: 0.0,
            reported: eff.delta,
            frozen_at_end: true,
            inherited_pivot_only: true,
        }
    } else {
        EvaluatedEffectSample {
            active: false,
            factor: 0.0,
            reported: [0.0, 0.0],
            frozen_at_end: false,
            inherited_pivot_only: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeferredPassSpec {
    pub target_id: String,
    pub effect_id: String,
    pub kind: String,
    pub phase: u8,
    pub clip_to_previous: bool,
    pub group_index: usize,
    pub effective_pivot: [f32; 2],
    pub factor: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectExecutionStep {
    pub index: usize,
    pub effect_id: String,
    pub kind: String,
    pub phase: u8,
    pub clip_group: Option<usize>,
    pub clip_to_previous: bool,
    pub effective_pivot: [f32; 2],
    pub factor: f32,
    pub reported: [f32; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectStackEvaluation {
    pub moves: EffectMoves,
    pub steps: Vec<EffectExecutionStep>,
    pub deferred_passes: Vec<DeferredPassSpec>,
    pub checkpoint_eligible: bool,
}

/// Evaluates an effect stack deterministically across all 3 execution phases:
/// - Phase 1 (Immediate): non-deferred effects in sequence (`ClipGroup` tracked cleanly)
/// - Phase 2 (Non-Clipped Deferred): temporal effects (`afterimage` / `motion_blur`)
/// - Phase 3 (Clipped Deferred): deferred effects anchored to a `ClipGroup` (`deferred && clipToPrevious`)
pub fn evaluate_effect_stack(
    target_id: &str,
    effects: &[EffectSpec],
    t: f32,
) -> EffectStackEvaluation {
    let mut moves = EffectMoves::default();
    let mut phase1 = Vec::new();
    let mut phase2 = Vec::new();
    let mut phase3 = Vec::new();
    let mut deferred_passes = Vec::new();
    let mut active_group: Option<usize> = None;
    let mut next_group_id = 0usize;

    let has_clipped_deferred = effects.iter().any(|e| e.deferred && e.clip_to_previous);
    let checkpoint_eligible = effects.len() >= 2 && !has_clipped_deferred;

    for (idx, eff) in effects.iter().enumerate() {
        let content_changed = eff.linked_content == Some(false);
        let sample = eval_effect_at_time(eff, t, content_changed);
        let eff_pivot = moves.effective_pivot(eff.base_pivot);
        let next_clips = effects.get(idx + 1).is_some_and(|n| n.clip_to_previous);

        if eff.clip_to_previous {
            moves.step_clipped(sample.reported);
            let gid = active_group.unwrap_or_else(|| {
                let g = next_group_id;
                next_group_id += 1;
                active_group = Some(g);
                g
            });
            if eff.deferred {
                deferred_passes.push(DeferredPassSpec {
                    target_id: target_id.to_string(),
                    effect_id: eff.id.clone(),
                    kind: eff.kind.clone(),
                    phase: 3,
                    clip_to_previous: true,
                    group_index: gid,
                    effective_pivot: eff_pivot,
                    factor: sample.factor,
                });
                phase3.push(EffectExecutionStep {
                    index: idx,
                    effect_id: eff.id.clone(),
                    kind: eff.kind.clone(),
                    phase: 3,
                    clip_group: Some(gid),
                    clip_to_previous: true,
                    effective_pivot: eff_pivot,
                    factor: sample.factor,
                    reported: sample.reported,
                });
            } else {
                phase1.push(EffectExecutionStep {
                    index: idx,
                    effect_id: eff.id.clone(),
                    kind: eff.kind.clone(),
                    phase: 1,
                    clip_group: Some(gid),
                    clip_to_previous: true,
                    effective_pivot: eff_pivot,
                    factor: sample.factor,
                    reported: sample.reported,
                });
            }
        } else {
            moves.step_non_clipped(sample.reported, eff.move_pivot);
            if eff.deferred {
                active_group = None;
                let gid = next_group_id;
                next_group_id += 1;
                deferred_passes.push(DeferredPassSpec {
                    target_id: target_id.to_string(),
                    effect_id: eff.id.clone(),
                    kind: eff.kind.clone(),
                    phase: 2,
                    clip_to_previous: false,
                    group_index: gid,
                    effective_pivot: eff_pivot,
                    factor: sample.factor,
                });
                phase2.push(EffectExecutionStep {
                    index: idx,
                    effect_id: eff.id.clone(),
                    kind: eff.kind.clone(),
                    phase: 2,
                    clip_group: None,
                    clip_to_previous: false,
                    effective_pivot: eff_pivot,
                    factor: sample.factor,
                    reported: sample.reported,
                });
            } else {
                let grp = if next_clips {
                    let g = next_group_id;
                    next_group_id += 1;
                    active_group = Some(g);
                    Some(g)
                } else {
                    active_group = None;
                    None
                };
                phase1.push(EffectExecutionStep {
                    index: idx,
                    effect_id: eff.id.clone(),
                    kind: eff.kind.clone(),
                    phase: 1,
                    clip_group: grp,
                    clip_to_previous: false,
                    effective_pivot: eff_pivot,
                    factor: sample.factor,
                    reported: sample.reported,
                });
            }
        }
    }

    let mut steps = Vec::with_capacity(phase1.len() + phase2.len() + phase3.len());
    steps.extend(phase1);
    steps.extend(phase2);
    steps.extend(phase3);

    EffectStackEvaluation {
        moves,
        steps,
        deferred_passes,
        checkpoint_eligible,
    }
}

fn apply_single_rgba_effect(buf: &mut [u8], w: u32, h: u32, eff: &EffectSpec, factor: f32) {
    if factor <= 1e-4 {
        return;
    }
    let kind = eff.kind.trim().to_ascii_lowercase();
    let iw = w as i32;
    let ih = h as i32;
    match kind.as_str() {
        "tint" => {
            let tint = eff.color.unwrap_or([255, 80, 120, 255]);
            let a = (factor * eff.intensity).clamp(0.0, 1.0);
            for px in buf.chunks_exact_mut(4) {
                if px[3] > 0 {
                    px[0] = ((px[0] as f32) * (1.0 - a) + (tint[0] as f32) * a)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    px[1] = ((px[1] as f32) * (1.0 - a) + (tint[1] as f32) * a)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    px[2] = ((px[2] as f32) * (1.0 - a) + (tint[2] as f32) * a)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
        }
        "translate" | "move_pivot" => {
            let dx = (eff.delta[0] * factor).round() as i32;
            let dy = (eff.delta[1] * factor).round() as i32;
            if dx == 0 && dy == 0 {
                return;
            }
            let src = buf.to_vec();
            buf.fill(0);
            for y in 0..ih {
                for x in 0..iw {
                    let sx = x - dx;
                    let sy = y - dy;
                    if sx >= 0 && sx < iw && sy >= 0 && sy < ih {
                        let di = ((y * iw + x) * 4) as usize;
                        let si = ((sy * iw + sx) * 4) as usize;
                        buf[di..di + 4].copy_from_slice(&src[si..si + 4]);
                    }
                }
            }
        }
        "drop_shadow" => {
            let dx = eff.delta[0].mul_add(factor, 0.0).round() as i32;
            let dy = eff.delta[1].mul_add(factor, 0.0).round() as i32;
            let radius = (eff.radius * factor).round().clamp(0.0, 8.0) as i32;
            let color = eff.color.unwrap_or([0, 0, 0, 160]);
            let src = buf.to_vec();
            let mut shadow = vec![0u8; buf.len()];
            for y in 0..ih {
                for x in 0..iw {
                    let sx = x - dx;
                    let sy = y - dy;
                    if sx < 0 || sx >= iw || sy < 0 || sy >= ih {
                        continue;
                    }
                    let si = ((sy * iw + sx) * 4) as usize;
                    let alpha = src[si + 3] as f32 / 255.0;
                    if alpha == 0.0 {
                        continue;
                    }
                    for oy in -radius..=radius {
                        for ox in -radius..=radius {
                            if ox * ox + oy * oy > radius * radius.max(1) {
                                continue;
                            }
                            let tx = x + ox;
                            let ty = y + oy;
                            if tx < 0 || tx >= iw || ty < 0 || ty >= ih {
                                continue;
                            }
                            let di = ((ty * iw + tx) * 4) as usize;
                            shadow[di..di + 3].copy_from_slice(&color[..3]);
                            let a = (color[3] as f32 * alpha * eff.intensity.clamp(0.0, 1.0))
                                .round() as u8;
                            shadow[di + 3] = shadow[di + 3].max(a);
                        }
                    }
                }
            }
            for (dst, sh) in buf.chunks_exact_mut(4).zip(shadow.chunks_exact(4)) {
                let sa = sh[3] as f32 / 255.0;
                let da = dst[3] as f32 / 255.0;
                let out_a = da + sa * (1.0 - da);
                if out_a > 0.0 {
                    for c in 0..3 {
                        dst[c] = ((dst[c] as f32 * da + sh[c] as f32 * sa * (1.0 - da)) / out_a)
                            .round() as u8;
                    }
                    dst[3] = (out_a * 255.0).round() as u8;
                }
            }
        }
        "motion_blur" => {
            let dx = (eff.delta[0] * factor).round() as i32;
            let dy = (eff.delta[1] * factor).round() as i32;
            let samples = eff
                .params
                .get("samples")
                .copied()
                .unwrap_or(4.0)
                .round()
                .clamp(2.0, 16.0) as i32;
            let src = buf.to_vec();
            for y in 0..ih {
                for x in 0..iw {
                    let di = ((y * iw + x) * 4) as usize;
                    let mut sum = [0u32; 4];
                    let mut count = 0u32;
                    for n in 0..samples {
                        let u = n as f32 / (samples - 1) as f32;
                        let sx = x - (dx as f32 * u).round() as i32;
                        let sy = y - (dy as f32 * u).round() as i32;
                        if sx >= 0 && sx < iw && sy >= 0 && sy < ih {
                            let si = ((sy * iw + sx) * 4) as usize;
                            for c in 0..4 {
                                sum[c] += src[si + c] as u32;
                            }
                            count += 1;
                        }
                    }
                    if count > 0 {
                        for c in 0..4 {
                            buf[di + c] = (sum[c] / count) as u8;
                        }
                    }
                }
            }
        }
        "glow" | "outline" => {
            let col = eff.color.unwrap_or([255, 220, 90, 255]);
            let r = (eff.radius.max(1.0) * factor).round().clamp(1.0, 8.0) as i32;
            let src = buf.to_vec();
            for y in 0..ih {
                for x in 0..iw {
                    let di = ((y * iw + x) * 4) as usize;
                    if src[di + 3] > 0 {
                        continue;
                    }
                    let mut near = false;
                    'nbr: for oy in -r..=r {
                        for ox in -r..=r {
                            if ox * ox + oy * oy > r * r {
                                continue;
                            }
                            let nx = x + ox;
                            let ny = y + oy;
                            if nx >= 0 && nx < iw && ny >= 0 && ny < ih {
                                let ni = ((ny * iw + nx) * 4) as usize;
                                if src[ni + 3] > 0 {
                                    near = true;
                                    break 'nbr;
                                }
                            }
                        }
                    }
                    if near {
                        buf[di] = col[0];
                        buf[di + 1] = col[1];
                        buf[di + 2] = col[2];
                        buf[di + 3] = ((col[3] as f32) * (factor * eff.intensity).clamp(0.0, 1.0))
                            .round() as u8;
                    }
                }
            }
        }
        _ => {}
    }
}

/// Executes 3-phase compositing with Delta-Pixel `ClipToPrevious` isolation onto an RGBA8 buffer.
pub fn composite_effects_rgba(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    effects: &[EffectSpec],
    prev_frame_rgba: Option<&[u8]>,
    t: f32,
) -> EffectStackEvaluation {
    let eval = evaluate_effect_stack("canvas", effects, t);
    let len = (w as usize) * (h as usize) * 4;
    if rgba.len() < len {
        return eval;
    }

    let mut i = 0usize;
    // Phase 1 Immediate (handle ClipGroup anchors cleanly)
    while i < effects.len() {
        let eff = &effects[i];
        if eff.deferred || eff.clip_to_previous {
            i += 1;
            continue;
        }
        let sample = eval_effect_at_time(eff, t, eff.linked_content == Some(false));
        let mut group_end = i + 1;
        while group_end < effects.len()
            && effects[group_end].clip_to_previous
            && !effects[group_end].deferred
        {
            group_end += 1;
        }
        if group_end > i + 1 {
            let before = rgba[..len].to_vec();
            let mut anchored = before.clone();
            apply_single_rgba_effect(&mut anchored, w, h, eff, sample.factor);

            let mut changed = vec![false; (w as usize) * (h as usize)];
            let mut clip_layer = vec![0u8; len];
            for p in 0..changed.len() {
                let off = p * 4;
                if before[off..off + 4] != anchored[off..off + 4] {
                    changed[p] = true;
                    if anchored[off + 3] == 0 {
                        // Pixel erased by anchor -> prevent old pixel leak
                        rgba[off..off + 4].copy_from_slice(&[0, 0, 0, 0]);
                    } else {
                        clip_layer[off..off + 4].copy_from_slice(&anchored[off..off + 4]);
                    }
                }
            }
            for ce in &effects[i + 1..group_end] {
                let cs = eval_effect_at_time(ce, t, ce.linked_content == Some(false));
                apply_single_rgba_effect(&mut clip_layer, w, h, ce, cs.factor);
            }
            // Composite clip_layer onto target ONLY at baseline-changed pixels
            for (p, &ch) in changed.iter().enumerate() {
                if ch {
                    let off = p * 4;
                    if clip_layer[off + 3] > 0 {
                        rgba[off..off + 4].copy_from_slice(&clip_layer[off..off + 4]);
                    }
                }
            }
            i = group_end;
        } else {
            apply_single_rgba_effect(&mut rgba[..len], w, h, eff, sample.factor);
            i += 1;
        }
    }

    // Phase 2 Non-clipped deferred (e.g. afterimage blends previous frame cleanly)
    if let Some(prev) = prev_frame_rgba {
        if prev.len() >= len {
            for eff in effects.iter().filter(|e| e.deferred && !e.clip_to_previous) {
                let sample = eval_effect_at_time(eff, t, eff.linked_content == Some(false));
                if sample.factor <= 1e-4 {
                    continue;
                }
                let blend = (0.35 * eff.intensity * sample.factor).clamp(0.0, 0.8);
                for p in 0..((w as usize) * (h as usize)) {
                    let off = p * 4;
                    if rgba[off + 3] == 0 && prev[off + 3] > 0 {
                        rgba[off] = prev[off];
                        rgba[off + 1] = prev[off + 1];
                        rgba[off + 2] = prev[off + 2];
                        rgba[off + 3] = ((prev[off + 3] as f32) * blend).round() as u8;
                    }
                }
            }
        }
    }

    eval
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PrefixCacheKey {
    pub target_id: String,
    pub checkpoint_idx: usize,
    pub prefix_hash: u64,
}

#[derive(Debug, Clone)]
struct PrefixCacheEntry {
    bytes: Vec<u8>,
    last_used_tick: u64,
}

/// Prefix-checkpointed LRU render cache with monotonic `generation` stale-async guard.
#[derive(Debug)]
pub struct EffectPrefixCache {
    generation: u64,
    max_bytes: usize,
    used_bytes: usize,
    tick: u64,
    entries: HashMap<PrefixCacheKey, PrefixCacheEntry>,
}

impl Default for EffectPrefixCache {
    fn default() -> Self {
        Self::new(64 * 1024 * 1024)
    }
}

impl EffectPrefixCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            generation: 1,
            max_bytes: max_bytes.max(1024),
            used_bytes: 0,
            tick: 0,
            entries: HashMap::new(),
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.used_bytes = 0;
        self.generation = self.generation.saturating_add(1);
    }

    pub fn is_checkpoint_eligible(effects: &[EffectSpec]) -> bool {
        effects.len() >= 2 && !effects.iter().any(|e| e.clip_to_previous && e.deferred)
    }

    /// Returns true when pausing/checkpointing after effect `idx` never slices inside a `ClipGroup`.
    pub fn is_safe_checkpoint(effects: &[EffectSpec], idx: usize) -> bool {
        Self::is_checkpoint_eligible(effects)
            && idx + 1 < effects.len()
            && !effects[idx + 1].clip_to_previous
    }

    pub fn put(&mut self, expected_generation: u64, key: PrefixCacheKey, bytes: Vec<u8>) -> bool {
        if expected_generation != self.generation || bytes.len() > self.max_bytes {
            return false;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.used_bytes = self.used_bytes.saturating_sub(old.bytes.len());
        }
        while self.used_bytes + bytes.len() > self.max_bytes && !self.entries.is_empty() {
            if let Some(oldest_k) = self
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_used_tick)
                .map(|(k, _)| k.clone())
            {
                if let Some(evicted) = self.entries.remove(&oldest_k) {
                    self.used_bytes = self.used_bytes.saturating_sub(evicted.bytes.len());
                }
            } else {
                break;
            }
        }
        self.tick += 1;
        self.used_bytes += bytes.len();
        self.entries.insert(
            key,
            PrefixCacheEntry {
                bytes,
                last_used_tick: self.tick,
            },
        );
        true
    }

    pub fn get(&mut self, key: &PrefixCacheKey) -> Option<&[u8]> {
        if !self.entries.contains_key(key) {
            return None;
        }
        self.tick += 1;
        let tick = self.tick;
        if let Some(entry) = self.entries.get_mut(key) {
            entry.last_used_tick = tick;
            Some(entry.bytes.as_slice())
        } else {
            None
        }
    }

    /// Finds the highest cached safe checkpoint index `<= changed_from_idx.saturating_sub(1)`
    /// so editing effect `k` resumes cleanly from `checkpoint_idx < k` without re-running `0..=checkpoint_idx`.
    pub fn resume_from(
        &mut self,
        target_id: &str,
        changed_from_idx: usize,
        prefix_hashes: &[u64],
        effects: &[EffectSpec],
    ) -> Option<(usize, Vec<u8>)> {
        if changed_from_idx == 0 || !Self::is_checkpoint_eligible(effects) {
            return None;
        }
        for idx in (0..changed_from_idx).rev() {
            if !Self::is_safe_checkpoint(effects, idx) {
                continue;
            }
            let Some(&ph) = prefix_hashes.get(idx) else {
                continue;
            };
            let key = PrefixCacheKey {
                target_id: target_id.to_string(),
                checkpoint_idx: idx,
                prefix_hash: ph,
            };
            if let Some(bytes) = self.get(&key) {
                return Some((idx, bytes.to_vec()));
            }
        }
        None
    }
}

pub fn hash_effects_prefix(effects: &[EffectSpec]) -> Vec<u64> {
    let mut hashes = Vec::with_capacity(effects.len());
    let mut h = 0xcbf29ce484222325u64;
    for eff in effects {
        for b in eff.id.as_bytes().iter().chain(eff.kind.as_bytes()) {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^= eff.delta[0].to_bits() as u64 ^ ((eff.delta[1].to_bits() as u64) << 32);
        h = h.wrapping_mul(0x100000001b3);
        h ^= eff.intensity.to_bits() as u64
            ^ ((eff.move_pivot as u64) << 8)
            ^ ((eff.hold_end as u64) << 9)
            ^ ((eff.clip_to_previous as u64) << 10)
            ^ ((eff.deferred as u64) << 11);
        h = h.wrapping_mul(0x100000001b3);
        hashes.push(h);
    }
    hashes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_eff(id: &str, kind: &str) -> EffectSpec {
        EffectSpec {
            id: id.into(),
            kind: kind.into(),
            t: None,
            delta: [0.0, 0.0],
            intensity: 1.0,
            radius: 1.0,
            base_pivot: [0.0, 0.0],
            move_pivot: false,
            hold_end: false,
            clip_to_previous: false,
            deferred: false,
            linked_content: None,
            color: None,
            params: HashMap::new(),
        }
    }

    #[test]
    fn drop_shadow_and_motion_blur_change_rgba_pixels() {
        let mut rgba = vec![0u8; 5 * 1 * 4];
        rgba[4..8].copy_from_slice(&[240, 20, 10, 255]);
        let mut shadow = mk_eff("shadow", "drop_shadow");
        shadow.delta = [1.0, 0.0];
        shadow.color = Some([0, 0, 0, 255]);
        composite_effects_rgba(&mut rgba, 5, 1, &[shadow], None, 1.0);
        assert_eq!(&rgba[4..8], &[240, 20, 10, 255]);
        assert_eq!(&rgba[8..12], &[0, 0, 0, 255]);

        let mut blur_pixels = vec![0u8; 5 * 1 * 4];
        blur_pixels[8..12].copy_from_slice(&[200, 100, 50, 255]);
        let mut blur = mk_eff("blur", "motion_blur");
        blur.delta = [2.0, 0.0];
        composite_effects_rgba(&mut blur_pixels, 5, 1, &[blur], None, 1.0);
        assert!(blur_pixels[8..12].iter().all(|channel| *channel < 200));
        assert!(blur_pixels[16..20].iter().any(|channel| *channel > 0));
    }

    #[test]
    fn composable_effect_catalog_accepts_requested_kinds() {
        let kinds = [
            "shockwave",
            "hitflash",
            "rimlight",
            "innerglow",
            "hologram",
            "shine",
            "squash",
            "shake",
            "bob",
            "explode",
            "melt",
            "appear",
            "fade",
        ];
        let effects: Vec<_> = kinds
            .iter()
            .enumerate()
            .map(|(i, kind)| mk_eff(&format!("effect-{i}"), kind))
            .collect();

        assert!(validate_effects(&effects, "layer").is_ok());
    }

    #[test]
    fn move_pivot_and_hold_end_propagate_across_linked_and_unlinked_layers() {
        let mut e0 = mk_eff("shift1", "translate");
        e0.t = Some([0.0, 1.0]);
        e0.delta = [20.0, -10.0];
        e0.move_pivot = true;
        e0.hold_end = true;
        e0.linked_content = Some(true);

        let mut e1 = mk_eff("glow_clip", "glow");
        e1.t = Some([0.0, 1.0]);
        e1.delta = [5.0, 5.0];
        e1.clip_to_previous = true;
        e1.hold_end = true;

        let mut e2 = mk_eff("after", "rotate");
        e2.kind = "tint".into();
        e2.base_pivot = [10.0, 10.0];

        // At t=1.5 (> t1=1.0), HoldEnd linked keeps delta [20, -10] and shifts e2's effectivePivot to [30, 0]!
        // Clipped e1 MUST NOT alter shift or sum, only expand bounds.
        let eval_linked =
            evaluate_effect_stack("layer", &[e0.clone(), e1.clone(), e2.clone()], 1.5);
        assert_eq!(eval_linked.moves.shift, [20.0, -10.0]);
        assert_eq!(eval_linked.moves.sum, [20.0, -10.0]);
        assert_eq!(eval_linked.moves.max, [25.0, 0.0]);
        assert_eq!(eval_linked.steps[2].effective_pivot, [30.0, 0.0]);
        assert_eq!(eval_linked.steps[0].factor, 1.0);

        // Unlinked artwork change: inherits ONLY translation + pivot shift, resets factor = 0.0
        let sample_unlinked = eval_effect_at_time(&e0, 1.5, true);
        assert!(sample_unlinked.inherited_pivot_only);
        assert_eq!(sample_unlinked.reported, [20.0, -10.0]);
        assert_eq!(sample_unlinked.factor, 0.0);
    }

    #[test]
    fn delta_pixel_clip_to_previous_does_not_leak_onto_unchanged_background_and_respects_cache_gen()
    {
        // 8x8 RGBA: unrelated white pixel at (0,0) + red core pixel at (4,4).
        // Anchor is glow(r=1) adding new yellow glow pixels around (4,4);
        // clipped tint changes ONLY newly changed glow pixels to green while (0,0) & (4,4) stay untouched!
        let mut rgba = vec![0u8; 8 * 8 * 4];
        rgba[0..4].copy_from_slice(&[255, 255, 255, 255]);
        let p44 = (4 * 8 + 4) * 4;
        rgba[p44..p44 + 4].copy_from_slice(&[240, 20, 20, 255]);

        let mut anchor = mk_eff("glow_base", "glow");
        anchor.radius = 1.0;
        anchor.color = Some([255, 220, 40, 255]);
        let mut clipped_tint = mk_eff("tint", "tint");
        clipped_tint.clip_to_previous = true;
        clipped_tint.color = Some([0, 255, 0, 255]);

        let _ = composite_effects_rgba(
            &mut rgba,
            8,
            8,
            &[anchor.clone(), clipped_tint.clone()],
            None,
            0.5,
        );
        // Unchanged background pixel (0,0) and original core pixel (4,4) stay untouched!
        assert_eq!(&rgba[0..4], &[255, 255, 255, 255]);
        assert_eq!(&rgba[p44..p44 + 4], &[240, 20, 20, 255]);
        // Newly added glow pixel at (4,5) changed from baseline transparent -> tinted green
        let p45 = (5 * 8 + 4) * 4;
        assert_eq!(&rgba[p45..p45 + 4], &[0, 255, 0, 255]);

        // Also verify translate anchor clears erased pixels so old pixel never leaks back
        let mut t_buf = vec![0u8; 8 * 8 * 4];
        let p22 = (2 * 8 + 2) * 4;
        t_buf[p22..p22 + 4].copy_from_slice(&[240, 20, 20, 255]);
        let mut mv = mk_eff("mv", "translate");
        mv.delta = [2.0, 0.0];
        let _ = composite_effects_rgba(
            &mut t_buf,
            8,
            8,
            &[mv.clone(), clipped_tint.clone()],
            None,
            0.5,
        );
        assert_eq!(t_buf[p22 + 3], 0);
        let p42 = (2 * 8 + 4) * 4;
        assert_eq!(&t_buf[p42..p42 + 4], &[0, 255, 0, 255]);

        // Prefix-cache: boundary between (anchor, clipped_tint) is UNSAFE, boundary after group is SAFE!
        let mut tail = mk_eff("tail", "tint");
        tail.color = Some([0, 0, 255, 255]);
        let stack = vec![mv, clipped_tint, tail];
        assert!(!EffectPrefixCache::is_safe_checkpoint(&stack, 0));
        assert!(EffectPrefixCache::is_safe_checkpoint(&stack, 1));

        let hashes = hash_effects_prefix(&stack);
        let mut cache = EffectPrefixCache::new(1024);
        let g1 = cache.generation();
        assert!(cache.put(
            g1,
            PrefixCacheKey {
                target_id: "x".into(),
                checkpoint_idx: 1,
                prefix_hash: hashes[1]
            },
            vec![7; 64]
        ));
        assert!(cache.resume_from("x", 2, &hashes, &stack).is_some());

        cache.clear();
        // Stale generation write rejected silently
        assert!(!cache.put(
            g1,
            PrefixCacheKey {
                target_id: "x".into(),
                checkpoint_idx: 1,
                prefix_hash: hashes[1]
            },
            vec![9; 64]
        ));
    }
}
