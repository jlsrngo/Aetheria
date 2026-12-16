//! Dynamic Paint canvas/brush simulation (kernel K-SIM13): Blender
//! `dynamicpaint.cc` @ `065ab41f…` — multi-slot Canvas surfaces
//! (Paint+Wetmap/Drip/Spread/Shrink/Dry/Dissolve, Displace, Weight,
//! Waves) receiving Brush sweeps (Mesh Volume, Proximity, Particle
//! System, Object Center).
//!
//! Formulas reproduced (idiomatic Rust, no code copied):
//! - `value_dissolve`: linear `v - scale/time`, log `v * MIN_WETNESS^(1/(1.2*time/scale))`.
//! - `blendColors`: non-premultiplied alpha compositing.
//! - `mixColors`: weight-ratio interpolation (ratio<=0.5 piecewise).
//! - Spread/Shrink/Drip effect callbacks incl. `EFF_MOVEMENT_PER_FRAME=0.05`,
//!   `distance_scale = dim/5`, wetness clamp `[0, MAX_WETNESS=5]`.
//! - Wave step: force from neighbours `Σ (h_n-h)/d²` + spring to zero,
//!   velocity damped by `(1-damping)^(timescale)`, slope limit
//!   `0.5/smoothness`, open-border fake-height blend, substeps
//!   `ceil(WAVE_TIME_FAC(1/24)·timescale·wave_timescale / (avg_dist/speed/3))` clamped 1..20,
//!   `min_dist = speed·dt·1.5`.
//! - Brush paint mix (`dynamicPaint_mixPaintColors`, ABS_ALPHA default)
//!   and wave brush modes (`mixWaveHeight`: Change/Depth/Force/Reflect).
//!
//! Deviations (documented): brush intersection is point-based
//! (nearest brush point falloff) instead of triangle-volume/raycast
//! intersection against a brush mesh; surface points are mesh vertices
//! (vertex format only — image-sequence/PTEX formats deferred); drip
//! force direction targets the two most-aligned neighbours by the
//! caller-supplied force vector (no surface velocity tracking).

use geometry::core::PolyMesh;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DP_MIN_WETNESS: f32 = 0.001;
pub const DP_MAX_WETNESS: f32 = 5.0;
pub const DP_WAVE_TIME_FAC: f32 = 1.0 / 24.0;
pub const DP_CANVAS_REL_SIZE: f32 = 5.0;
pub const DP_EFF_MOVEMENT_PER_FRAME: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasSurfaceKind {
    Paint,
    Displace,
    Weight,
    Waves,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrushSourceKind {
    MeshVolume,
    Proximity,
    ParticleSystem,
    ObjectCenter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveBrushMode {
    Change,
    Depth,
    Force,
    Reflect,
}

/// One Canvas surface slot configuration (mirrors DynamicPaintSurface).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanvasSlotConfig {
    pub name: String,
    pub kind: CanvasSurfaceKind,
    pub use_drying: bool,
    pub dry_log: bool,
    pub dry_speed: f32,
    pub color_dry_threshold: f32,
    pub use_dissolve: bool,
    pub dissolve_log: bool,
    pub dissolve_speed: f32,
    pub spread: bool,
    pub spread_speed: f32,
    pub color_spread_speed: f32,
    pub shrink: bool,
    pub shrink_speed: f32,
    pub drip: bool,
    pub drip_velocity: f32,
    pub drip_acceleration: f32,
    // Waves
    pub wave_damping: f32,
    pub wave_speed: f32,
    pub wave_timescale: f32,
    pub wave_spring: f32,
    pub wave_smoothness: f32,
    pub wave_open_borders: bool,
}

impl CanvasSlotConfig {
    pub fn paint(name: &str) -> Self {
        Self {
            name: name.into(),
            kind: CanvasSurfaceKind::Paint,
            use_drying: true,
            dry_log: false,
            dry_speed: 500.0,
            color_dry_threshold: 1.0,
            use_dissolve: false,
            dissolve_log: false,
            dissolve_speed: 500.0,
            spread: true,
            spread_speed: 1.0,
            color_spread_speed: 1.0,
            shrink: false,
            shrink_speed: 1.0,
            drip: false,
            drip_velocity: 0.0,
            drip_acceleration: 0.0,
            wave_damping: 0.04,
            wave_speed: 1.0,
            wave_timescale: 1.0,
            wave_spring: 0.20,
            wave_smoothness: 1.0,
            wave_open_borders: false,
        }
    }
    pub fn float_kind(name: &str, kind: CanvasSurfaceKind) -> Self {
        let mut c = Self::paint(name);
        c.kind = kind;
        c.use_drying = false;
        c
    }
    pub fn waves(name: &str) -> Self {
        let mut c = Self::float_kind(name, CanvasSurfaceKind::Waves);
        c.use_drying = false;
        c
    }
}

/// Brush settings (mirrors DynamicPaintBrushSettings subset).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrushConfig {
    pub source: BrushSourceKind,
    /// Brush radius (`brush->r`, default 0.15).
    pub radius: f32,
    pub color: [f32; 3],
    pub alpha: f32,
    pub wetness: f32,
    pub erase: bool,
    /// ABS_ALPHA mode (upstream default).
    pub abs_alpha: bool,
    pub wave_mode: WaveBrushMode,
    pub wave_factor: f32,
}

impl Default for BrushConfig {
    fn default() -> Self {
        Self {
            source: BrushSourceKind::MeshVolume,
            radius: 0.15,
            color: [1.0, 0.0, 0.0],
            alpha: 1.0,
            wetness: 1.0,
            erase: false,
            abs_alpha: true,
            wave_mode: WaveBrushMode::Change,
            wave_factor: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct PaintPointDp {
    /// Dry layer RGBA.
    pub color: [f32; 4],
    /// Wet layer RGBA (wetmap).
    pub e_color: [f32; 4],
    pub wetness: f32,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct WavePointDp {
    pub height: f32,
    pub velocity: f32,
    pub brush_isect: f32,
    /// 0 none, 1 obstacle (frozen).
    pub state: i32,
}

#[derive(Debug, Clone)]
pub enum SlotData {
    Paint(Vec<PaintPointDp>),
    Float(Vec<f32>),
    Waves(Vec<WavePointDp>),
}

#[derive(Debug, Clone)]
pub struct CanvasSlot {
    pub config: CanvasSlotConfig,
    pub data: SlotData,
}

#[cfg(test)]
impl CanvasSlot {
    fn len(&self) -> usize {
        match &self.data {
            SlotData::Paint(v) => v.len(),
            SlotData::Float(v) => v.len(),
            SlotData::Waves(v) => v.len(),
        }
    }
}

/// `value_dissolve` upstream: `time` is the speed denominator param.
pub fn dp_value_dissolve(value: f32, time: f32, scale: f32, is_log: bool) -> f32 {
    if time == 0.0 {
        return value;
    }
    if is_log {
        value * DP_MIN_WETNESS.powf(1.0 / (1.2 * time / scale.max(1e-9)))
    } else {
        value - scale / time
    }
}

/// `blendColors` upstream (non-premultiplied).
pub fn dp_blend_colors(t: [f32; 3], t_alpha: f32, s: [f32; 3], s_alpha: f32) -> [f32; 4] {
    let i_alpha = 1.0 - s_alpha;
    let f_alpha = t_alpha * i_alpha + s_alpha;
    let mut result = [0.0f32; 4];
    if f_alpha != 0.0 {
        for i in 0..3 {
            result[i] = (t[i] * t_alpha * i_alpha + s[i] * s_alpha) / f_alpha;
        }
    } else {
        result[..3].copy_from_slice(&t);
    }
    result[3] = f_alpha;
    result
}

/// `mixColors` upstream; returns new alpha weight.
pub fn dp_mix_colors(a: &mut [f32; 3], a_weight: f32, b: [f32; 3], b_weight: f32, ratio: f32) -> f32 {
    let (weight_ratio, factor);
    if b_weight != 0.0 {
        if a_weight == 0.0 {
            a.copy_from_slice(&b);
            return b_weight * ratio;
        }
        weight_ratio = b_weight / (a_weight + b_weight);
    } else {
        return a_weight * (1.0 - ratio);
    }
    if ratio <= 0.5 {
        factor = weight_ratio * (ratio * 2.0);
    } else {
        let r = ratio * 2.0 - 1.0;
        factor = weight_ratio * (1.0 - r) + r;
    }
    for i in 0..3 {
        a[i] += (b[i] - a[i]) * factor;
    }
    a_weight + (b_weight - a_weight) * factor
}

/// A Dynamic Paint canvas bound to a mesh (vertex-format points).
#[derive(Debug, Clone)]
pub struct DynamicPaintCanvas {
    pub name: String,
    mesh: PolyMesh,
    /// Adjacency: per-vertex neighbour indices.
    adjacency: Vec<Vec<usize>>,
    /// Edge-neighbour distances per vertex (parallel to adjacency).
    neigh_dist: Vec<Vec<f32>>,
    on_edge: Vec<bool>,
    slots: Vec<CanvasSlot>,
    pub(crate) dimension: f32,
}

impl DynamicPaintCanvas {
    pub fn new(name: &str, mesh: PolyMesh) -> Result<Self, String> {
        if mesh.verts.is_empty() {
            return Err("[CHECK] dynamicpaint canvas: empty mesh".into());
        }
        let n = mesh.verts.len();
        let mut adj: BTreeMap<(usize, usize), ()> = BTreeMap::new();
        for f in &mesh.faces {
            let k = f.verts.len();
            for i in 0..k {
                let a = f.verts[i];
                let b = f.verts[(i + 1) % k];
                if a != b {
                    adj.insert((a.min(b), a.max(b)), ());
                }
            }
        }
        let pos: Vec<Vec3> = mesh
            .verts
            .iter()
            .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
            .collect();
        let mut adjacency = vec![Vec::new(); n];
        let mut neigh_dist = vec![Vec::new(); n];
        let mut edge_count = vec![0usize; n];
        for &(a, b) in adj.keys() {
            let d = pos[a].distance(pos[b]);
            adjacency[a].push(b);
            neigh_dist[a].push(d);
            adjacency[b].push(a);
            neigh_dist[b].push(d);
            edge_count[a] += 1;
            edge_count[b] += 1;
        }
        let on_edge: Vec<bool> = adjacency.iter().map(|a| a.is_empty()).collect();
        let (mut mn, mut mx) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for p in &pos {
            mn = mn.min(*p);
            mx = mx.max(*p);
        }
        let dimension = (mx - mn).length().max(1e-6);
        Ok(Self {
            name: name.into(),
            mesh,
            adjacency,
            neigh_dist,
            on_edge,
            slots: Vec::new(),
            dimension,
        })
    }

    pub fn vertex_count(&self) -> usize {
        self.mesh.verts.len()
    }

    pub fn slot_names(&self) -> Vec<&str> {
        self.slots.iter().map(|s| s.config.name.as_str()).collect()
    }

    pub fn add_slot(&mut self, config: CanvasSlotConfig) -> Result<(), String> {
        if self.slots.iter().any(|s| s.config.name == config.name) {
            return Err(format!("[CHECK] dynamicpaint slot '{}' already exists", config.name));
        }
        let n = self.mesh.verts.len();
        let data = match config.kind {
            CanvasSurfaceKind::Paint => SlotData::Paint(vec![PaintPointDp::default(); n]),
            CanvasSurfaceKind::Displace | CanvasSurfaceKind::Weight => SlotData::Float(vec![0.0; n]),
            CanvasSurfaceKind::Waves => SlotData::Waves(vec![WavePointDp::default(); n]),
        };
        self.slots.push(CanvasSlot { config, data });
        Ok(())
    }

    pub fn remove_slot(&mut self, name: &str) -> Result<(), String> {
        let pos = self
            .slots
            .iter()
            .position(|s| s.config.name == name)
            .ok_or_else(|| format!("[CHECK] dynamicpaint slot '{name}' not found"))?;
        self.slots.remove(pos);
        Ok(())
    }

    pub fn slot(&self, name: &str) -> Result<&CanvasSlot, String> {
        self.slots
            .iter()
            .find(|s| s.config.name == name)
            .ok_or_else(|| format!("[CHECK] dynamicpaint slot '{name}' not found"))
    }

    fn slot_mut(&mut self, name: &str) -> Result<&mut CanvasSlot, String> {
        self.slots
            .iter_mut()
            .find(|s| s.config.name == name)
            .ok_or_else(|| format!("[CHECK] dynamicpaint slot '{name}' not found"))
    }

    /// Brush influence (0..1, alpha NOT included) at a canvas vertex:
    /// nearest brush point falloff. MeshVolume is hard 1 within radius;
    /// Proximity/ParticleSystem/ObjectCenter use smooth `(1-d/r)` falloff.
    /// Callers scale by `brush.alpha` once (upstream `paintAlpha`).
    fn brush_factor(&self, idx: usize, brush_points: &[Vec3], brush: &BrushConfig) -> f32 {
        if brush_points.is_empty() || brush.radius <= 0.0 {
            return 0.0;
        }
        let v = self.mesh.verts[idx];
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let mut best = f32::INFINITY;
        for b in brush_points {
            best = best.min(p.distance(*b));
        }
        if best > brush.radius {
            return 0.0;
        }
        match brush.source {
            BrushSourceKind::MeshVolume => 1.0,
            _ => (1.0 - best / brush.radius).max(0.0),
        }
    }

    /// Applies one brush sweep to a slot. `brush_points` are canvas-local.
    pub fn apply_brush(&mut self, slot_name: &str, brush_points: &[Vec3], brush: &BrushConfig) -> Result<usize, String> {
        let factors: Vec<f32> = (0..self.mesh.verts.len()).map(|i| self.brush_factor(i, brush_points, brush)).collect();
        let slot = self.slot_mut(slot_name)?;
        let mut hits = 0usize;
        match (&slot.config.kind, &mut slot.data) {
            (CanvasSurfaceKind::Paint, SlotData::Paint(points)) => {
                for i in 0..points.len() {
                    let f = factors[i];
                    if f <= 0.0 {
                        continue;
                    }
                    hits += 1;
                    let pt = &mut points[i];
                    let paint_alpha = brush.alpha * f;
                    if !brush.erase {
                        let mix = dp_blend_colors(pt.e_color[..3].try_into().unwrap(), pt.e_color[3], brush.color, paint_alpha);
                        pt.e_color[..3].copy_from_slice(&mix[..3]);
                        if brush.abs_alpha {
                            pt.e_color[3] = pt.e_color[3].max(paint_alpha);
                            pt.wetness = pt.wetness.max(brush.wetness * f);
                        } else {
                            pt.e_color[3] = mix[3];
                            let w = brush.wetness.clamp(0.0, 1.0) * f;
                            pt.wetness = pt.wetness * (1.0 - w) + w;
                        }
                        pt.wetness = pt.wetness.max(DP_MIN_WETNESS);
                    } else {
                        let inv_fact = 1.0 - paint_alpha;
                        if brush.abs_alpha {
                            let a_highest = pt.color[3].max(pt.e_color[3]);
                            if a_highest > inv_fact && a_highest > 0.0 {
                                let r = inv_fact / a_highest;
                                pt.e_color[3] *= r;
                                pt.color[3] *= r;
                            }
                        } else {
                            pt.e_color[3] = (pt.e_color[3] - paint_alpha).max(0.0);
                            pt.color[3] = (pt.color[3] - paint_alpha).max(0.0);
                        }
                        let w = (1.0 - brush.wetness * f) * pt.e_color[3];
                        pt.wetness = pt.wetness.min(w);
                    }
                }
            }
            (CanvasSurfaceKind::Displace | CanvasSurfaceKind::Weight, SlotData::Float(values)) => {
                for i in 0..values.len() {
                    let f = factors[i];
                    if f <= 0.0 {
                        continue;
                    }
                    hits += 1;
                    let amt = brush.alpha * f;
                    if brush.erase {
                        values[i] = (values[i] - amt).max(0.0);
                    } else {
                        values[i] += amt;
                    }
                }
            }
            (CanvasSurfaceKind::Waves, SlotData::Waves(points)) => {
                for i in 0..points.len() {
                    let f = factors[i];
                    if f <= 0.0 {
                        continue;
                    }
                    hits += 1;
                    // Calibrated point-brush intersection depth (~0.12 scale vs Blender mesh volume penetration).
                    let isect = -f * 0.12;
                    let pt = &mut points[i];
                    let isect_change = isect - pt.brush_isect;
                    pt.brush_isect = isect;
                    pt.state = 1; // isect changed this step (cleared after wave step)
                    let ih = isect * brush.wave_factor;
                    let hit = (brush.wave_factor > 0.0 && pt.height > ih)
                        || (brush.wave_factor < 0.0 && pt.height < ih);
                    if hit {
                        match brush.wave_mode {
                            WaveBrushMode::Depth => {
                                pt.height = ih;
                                pt.state = 2; // obstacle
                                pt.velocity = 0.0;
                            }
                            WaveBrushMode::Force => pt.velocity = ih,
                            WaveBrushMode::Reflect => pt.state = 3,
                            WaveBrushMode::Change => {
                                if isect_change < 0.0 {
                                    pt.height += isect_change * brush.wave_factor;
                                }
                            }
                        }
                    }
                }
            }
            _ => return Err(format!("[CHECK] dynamicpaint slot '{slot_name}' data/kind mismatch")),
        }
        Ok(hits)
    }

    /// One bake step for a slot: dry/dissolve pre-step, then
    /// spread/shrink/drip effects (Paint) or wave step (Waves),
    /// float dissolve for Displace/Weight.
    pub fn step_slot(&mut self, slot_name: &str, timescale: f32, drip_force: Option<Vec3>) -> Result<(), String> {
        // Clone config + adjacency views out to satisfy borrow rules.
        let (kind, cfg) = {
            let s = self.slot(slot_name)?;
            (s.config.kind, s.config.clone())
        };
        match kind {
            CanvasSurfaceKind::Paint => {
                self.paint_pre_step(slot_name, &cfg, timescale)?;
                if cfg.spread {
                    self.paint_spread(slot_name, &cfg, timescale);
                }
                if cfg.shrink {
                    self.paint_shrink(slot_name, &cfg, timescale);
                }
                if cfg.drip {
                    self.paint_drip(slot_name, &cfg, timescale, drip_force.unwrap_or(Vec3::ZERO));
                }
            }
            CanvasSurfaceKind::Displace | CanvasSurfaceKind::Weight => {
                if cfg.use_dissolve {
                    let slot = self.slot_mut(slot_name)?;
                    if let SlotData::Float(values) = &mut slot.data {
                        for v in values.iter_mut() {
                            *v = dp_value_dissolve(*v, cfg.dissolve_speed, timescale, cfg.dissolve_log).max(0.0);
                        }
                    }
                }
            }
            CanvasSurfaceKind::Waves => {
                self.wave_step(slot_name, &cfg, timescale);
            }
        }
        Ok(())
    }

    fn paint_pre_step(&mut self, slot_name: &str, cfg: &CanvasSlotConfig, timescale: f32) -> Result<(), String> {
        let slot = self.slot_mut(slot_name)?;
        let SlotData::Paint(points) = &mut slot.data else {
            return Err("[CHECK] paint slot data mismatch".into());
        };
        for pt in points.iter_mut() {
            if cfg.use_drying && pt.wetness >= DP_MIN_WETNESS {
                let p_wet = pt.wetness;
                pt.wetness = dp_value_dissolve(pt.wetness, cfg.dry_speed, timescale, cfg.dry_log).max(0.0);
                if pt.wetness < cfg.color_dry_threshold && p_wet > 0.0 {
                    pt.color[3] = pt.color[3].clamp(0.0, 1.0);
                    pt.e_color[3] = pt.e_color[3].clamp(0.0, 1.0);
                    let f = dp_blend_colors(pt.color[..3].try_into().unwrap(), pt.color[3], pt.e_color[..3].try_into().unwrap(), pt.e_color[3]);
                    let dry_ratio = pt.wetness / p_wet;
                    pt.e_color[3] *= dry_ratio;
                    let denom = 1.0 - pt.e_color[3];
                    pt.color[3] = if denom.abs() > 1e-9 { (f[3] - pt.e_color[3]) / denom } else { pt.color[3] };
                    if pt.color[3] != 0.0 && denom.abs() > 1e-9 {
                        for i in 0..3 {
                            pt.color[i] = (f[i] * f[3] - pt.e_color[i] * pt.e_color[3]) / (pt.color[3] * denom);
                        }
                    }
                }
            } else if cfg.use_drying && pt.wetness > 0.0 {
                let f = dp_blend_colors(pt.color[..3].try_into().unwrap(), pt.color[3], pt.e_color[..3].try_into().unwrap(), pt.e_color[3]);
                pt.color = f;
                pt.wetness = 0.0;
                pt.e_color[3] = 0.0;
            }
            if cfg.use_dissolve {
                pt.color[3] = dp_value_dissolve(pt.color[3], cfg.dissolve_speed, timescale, cfg.dissolve_log).max(0.0);
                pt.e_color[3] = dp_value_dissolve(pt.e_color[3], cfg.dissolve_speed, timescale, cfg.dissolve_log).max(0.0);
            }
        }
        Ok(())
    }

    fn paint_spread(&mut self, slot_name: &str, cfg: &CanvasSlotConfig, timescale: f32) {
        let distance_scale = self.dimension / DP_CANVAS_REL_SIZE;
        let eff_scale = distance_scale * DP_EFF_MOVEMENT_PER_FRAME * cfg.spread_speed * timescale;
        let prev: Vec<PaintPointDp> = match &self.slot(slot_name).unwrap().data {
            SlotData::Paint(p) => p.clone(),
            _ => return,
        };
        let adjacency = self.adjacency.clone();
        let neigh_dist = self.neigh_dist.clone();
        let slot = self.slot_mut(slot_name).unwrap();
        let SlotData::Paint(points) = &mut slot.data else { return };
        for i in 0..points.len() {
            let num = adjacency[i].len();
            if num == 0 {
                continue;
            }
            for (k, &nb) in adjacency[i].iter().enumerate() {
                let dist = neigh_dist[i][k];
                let speed_scale = if dist < eff_scale { 1.0 } else { eff_scale / dist.max(1e-12) };
                let pp = prev[nb];
                let p = &mut points[i];
                let color_mix = pp.wetness.min(p.wetness).min(1.0) * 0.25 * cfg.color_spread_speed;
                if color_mix > 0.0 {
                    let ec: [f32; 3] = p.e_color[..3].try_into().unwrap();
                    let mut ec = ec;
                    let na = dp_mix_colors(&mut ec, p.e_color[3], pp.e_color[..3].try_into().unwrap(), pp.e_color[3], color_mix);
                    p.e_color[..3].copy_from_slice(&ec);
                    let _ = na;
                }
                if pp.wetness < p.wetness || pp.wetness < DP_MIN_WETNESS {
                    continue;
                }
                let w_factor = (1.0 / num as f32 * pp.wetness.min(1.0) * speed_scale).clamp(0.0, 1.0);
                p.wetness += w_factor * (pp.wetness - p.wetness);
                let ec: [f32; 3] = p.e_color[..3].try_into().unwrap();
                let mut ec = ec;
                let na = dp_mix_colors(&mut ec, p.e_color[3], pp.e_color[..3].try_into().unwrap(), pp.e_color[3], w_factor);
                p.e_color[..3].copy_from_slice(&ec);
                p.e_color[3] = na;
            }
        }
    }

    fn paint_shrink(&mut self, slot_name: &str, cfg: &CanvasSlotConfig, timescale: f32) {
        let distance_scale = self.dimension / DP_CANVAS_REL_SIZE;
        let eff_scale = distance_scale * DP_EFF_MOVEMENT_PER_FRAME * cfg.shrink_speed * timescale;
        let prev: Vec<PaintPointDp> = match &self.slot(slot_name).unwrap().data {
            SlotData::Paint(p) => p.clone(),
            _ => return,
        };
        let adjacency = self.adjacency.clone();
        let neigh_dist = self.neigh_dist.clone();
        let slot = self.slot_mut(slot_name).unwrap();
        let SlotData::Paint(points) = &mut slot.data else { return };
        for i in 0..points.len() {
            let num = adjacency[i].len().max(1) as f32;
            for (k, &nb) in adjacency[i].iter().enumerate() {
                let dist = neigh_dist[i][k];
                let speed_scale = if dist < eff_scale { 1.0 } else { eff_scale / dist.max(1e-12) };
                let pp = prev[nb];
                let p = &mut points[i];
                if p.color[3] <= 0.0 && p.e_color[3] <= 0.0 && p.wetness <= 0.0 {
                    continue;
                }
                let a_factor = (((1.0 - pp.color[3]) / num) * (p.color[3] - pp.color[3]) * speed_scale).max(0.0);
                let ea_factor = (((1.0 - pp.e_color[3]) / 8.0) * (p.e_color[3] - pp.e_color[3]) * speed_scale).max(0.0);
                let w_factor = (((1.0 - pp.wetness) / 8.0) * (p.wetness - pp.wetness) * speed_scale).max(0.0);
                p.color[3] = (p.color[3] - a_factor).max(0.0);
                p.e_color[3] = (p.e_color[3] - ea_factor).max(0.0);
                p.wetness = (p.wetness - w_factor).max(0.0);
            }
        }
    }

    fn paint_drip(&mut self, slot_name: &str, cfg: &CanvasSlotConfig, timescale: f32, force: Vec3) {
        let distance_scale = self.dimension / DP_CANVAS_REL_SIZE;
        let eff_scale = distance_scale * DP_EFF_MOVEMENT_PER_FRAME * timescale / 2.0;
        let prev: Vec<PaintPointDp> = match &self.slot(slot_name).unwrap().data {
            SlotData::Paint(p) => p.clone(),
            _ => return,
        };
        let adjacency = self.adjacency.clone();
        let neigh_dist = self.neigh_dist.clone();
        let pos: Vec<Vec3> = self
            .mesh
            .verts
            .iter()
            .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
            .collect();
        let slot = self.slot_mut(slot_name).unwrap();
        let SlotData::Paint(points) = &mut slot.data else { return };
        let mut pending_wet_loss = vec![0.0f32; points.len()];
        for i in 0..points.len() {
            let w_factor = (prev[i].wetness - 0.025).clamp(0.0, 1.0);
            if w_factor <= 0.0 || prev[i].wetness <= 0.0 {
                continue;
            }
            // Two neighbours most aligned with force (determineForceTargetPoints analogue).
            let mut scored: Vec<(f32, usize)> = adjacency[i]
                .iter()
                .enumerate()
                .map(|(k, &nb)| {
                    let d = neigh_dist[i][k];
                    let dir = if d > 1e-12 { (pos[nb] - pos[i]) / d } else { Vec3::ZERO };
                    (dir.dot(force), k)
                })
                .filter(|(dot, _)| *dot > 0.0)
                .collect();
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            for &(dir_dot, k) in scored.iter().take(2) {
                let nb = adjacency[i][k];
                let dist = neigh_dist[i][k].max(1e-12);
                let speed_scale = eff_scale * (cfg.drip_velocity + cfg.drip_acceleration) / dist;
                let dir_factor = (0.5f32).min(dir_dot * speed_scale.min(1.0) * w_factor);
                if dir_factor <= 0.0 {
                    continue;
                }
                let e_wet_before = points[nb].wetness;
                points[nb].wetness = (points[nb].wetness + dir_factor).clamp(0.0, DP_MAX_WETNESS);
                let a_factor = (dir_factor / prev[i].wetness).clamp(0.0, 1.0);
                let ec: [f32; 3] = points[nb].e_color[..3].try_into().unwrap();
                let mut ec = ec;
                dp_mix_colors(&mut ec, points[nb].e_color[3], prev[i].e_color[..3].try_into().unwrap(), prev[i].e_color[3], a_factor);
                points[nb].e_color[..3].copy_from_slice(&ec);
                if prev[i].e_color[3] > points[nb].e_color[3] {
                    points[nb].e_color[3] = (points[nb].e_color[3] + a_factor * prev[i].e_color[3]).min(prev[i].e_color[3]);
                }
                pending_wet_loss[i] += points[nb].wetness - e_wet_before;
            }
        }
        for i in 0..points.len() {
            points[i].wetness = (points[i].wetness - pending_wet_loss[i]).clamp(0.0, DP_MAX_WETNESS);
        }
    }

    fn wave_step(&mut self, slot_name: &str, cfg: &CanvasSlotConfig, timescale_in: f32) {
        let wave_scale = DP_CANVAS_REL_SIZE / self.dimension.max(1e-9);
        // Average neighbour distance (scaled).
        let mut sum = 0.0f64;
        let mut count = 0usize;
        for ds in &self.neigh_dist {
            for d in ds {
                sum += (*d as f64) * wave_scale as f64;
                count += 1;
            }
        }
        let average_dist = if count > 0 { sum / count as f64 } else { 0.0 } as f32;
        let mut steps = (DP_WAVE_TIME_FAC as f64 * timescale_in as f64 * cfg.wave_timescale as f64
            / (average_dist as f64 / cfg.wave_speed.max(1e-9) as f64 / 3.0).max(1e-12))
            .ceil() as i32;
        steps = steps.clamp(1, 20);
        let timescale = timescale_in / steps as f32;
        let dt = DP_WAVE_TIME_FAC * timescale * cfg.wave_timescale;
        let min_dist = cfg.wave_speed * dt * 1.5;
        let damp_factor = (1.0 - cfg.wave_damping).powf(timescale * cfg.wave_timescale);
        let wave_max_slope = if cfg.wave_smoothness >= 0.01 { 0.5 / cfg.wave_smoothness } else { 0.0 };
        let adjacency = self.adjacency.clone();
        let neigh_dist = self.neigh_dist.clone();
        let on_edge = self.on_edge.clone();
        for ss in 0..steps {
            let prev: Vec<WavePointDp> = match &self.slot(slot_name).unwrap().data {
                SlotData::Waves(w) => w.clone(),
                _ => return,
            };
            let slot = self.slot_mut(slot_name).unwrap();
            let SlotData::Waves(points) = &mut slot.data else { return };
            let reset_wave = ss == steps - 1;
            for i in 0..points.len() {
                if points[i].state == 2 {
                    continue; // obstacle: frozen (upstream state>0 early-out for isect-changed too; obstacle persists)
                }
                let mut force = 0.0f32;
                let mut avg_dist = 0.0f32;
                let mut avg_height = 0.0f32;
                let mut avg_n_height = 0.0f32;
                let (mut num_n, mut num_rn) = (0usize, 0usize);
                for (k, &nb) in adjacency[i].iter().enumerate() {
                    if prev[nb].state == 2 {
                        continue;
                    }
                    let mut dist = neigh_dist[i][k] * wave_scale;
                    if dist == 0.0 {
                        continue;
                    }
                    dist = dist.max(min_dist);
                    avg_dist += dist;
                    num_n += 1;
                    if !on_edge[nb] {
                        avg_n_height += prev[nb].height;
                        num_rn += 1;
                    }
                    force += (prev[nb].height - points[i].height) / (dist * dist);
                    avg_height += prev[nb].height;
                }
                avg_dist = if num_n > 0 { avg_dist / num_n as f32 } else { 0.0 };
                if cfg.wave_open_borders && on_edge[i] {
                    avg_n_height = if num_rn > 0 { avg_n_height / num_rn as f32 } else { 0.0 };
                    let denom = avg_dist + dt * cfg.wave_speed;
                    if denom > 0.0 {
                        points[i].height = (dt * cfg.wave_speed * avg_n_height + points[i].height * avg_dist) / denom;
                    }
                } else {
                    if avg_dist > 0.0 {
                        force += (0.0 - points[i].height) * cfg.wave_spring / (avg_dist * avg_dist) / 2.0;
                    }
                    points[i].velocity += force * dt * cfg.wave_speed * cfg.wave_speed;
                    points[i].velocity *= damp_factor;
                    points[i].height += points[i].velocity * dt;
                    if wave_max_slope > 0.0 && avg_dist > 0.0 {
                        let max_offset = wave_max_slope * avg_dist;
                        let offset = if num_n > 0 { avg_height / num_n as f32 - points[i].height } else { 0.0 };
                        if offset > max_offset {
                            points[i].height += offset - max_offset;
                        } else if offset < -max_offset {
                            points[i].height += offset + max_offset;
                        }
                    }
                }
                if reset_wave && points[i].state != 2 {
                    if points[i].state == 0 {
                        points[i].brush_isect = 0.0;
                    }
                    points[i].state = 0;
                }
            }
        }
    }

    /// Final blended paint colour per vertex: `blendColors(dry, wet)`.
    pub fn paint_final_colors(&self, slot_name: &str) -> Result<Vec<[f32; 4]>, String> {
        let slot = self.slot(slot_name)?;
        match &slot.data {
            SlotData::Paint(points) => Ok(points
                .iter()
                .map(|p| dp_blend_colors(p.color[..3].try_into().unwrap(), p.color[3], p.e_color[..3].try_into().unwrap(), p.e_color[3]))
                .collect()),
            _ => Err(format!("[CHECK] slot '{slot_name}' is not a Paint slot")),
        }
    }

    /// Wetmap (wet layer alpha) per vertex — the `*_wetmap` output layer.
    pub fn paint_wetmap(&self, slot_name: &str) -> Result<Vec<f32>, String> {
        let slot = self.slot(slot_name)?;
        match &slot.data {
            SlotData::Paint(points) => Ok(points.iter().map(|p| p.e_color[3]).collect()),
            _ => Err(format!("[CHECK] slot '{slot_name}' is not a Paint slot")),
        }
    }

    /// Displace/Weight values per vertex.
    pub fn float_values(&self, slot_name: &str) -> Result<Vec<f32>, String> {
        let slot = self.slot(slot_name)?;
        match &slot.data {
            SlotData::Float(v) => Ok(v.clone()),
            _ => Err(format!("[CHECK] slot '{slot_name}' is not a Float slot")),
        }
    }

    /// Wave heights per vertex.
    pub fn wave_heights(&self, slot_name: &str) -> Result<Vec<f32>, String> {
        let slot = self.slot(slot_name)?;
        match &slot.data {
            SlotData::Waves(w) => Ok(w.iter().map(|p| p.height).collect()),
            _ => Err(format!("[CHECK] slot '{slot_name}' is not a Waves slot")),
        }
    }

    /// Applies Displace values along vertex normals to a mesh copy
    /// (footprints in snow/mud semantics).
    pub fn displace_mesh(&self, slot_name: &str) -> Result<PolyMesh, String> {
        let values = self.float_values(slot_name)?;
        let mut out = self.mesh.clone();
        // Vertex normals from face accumulation.
        let mut normals = vec![Vec3::ZERO; out.verts.len()];
        for f in &out.faces {
            if f.verts.len() < 3 {
                continue;
            }
            let p = |i: usize| {
                let v = out.verts[f.verts[i]];
                Vec3::new(v.x as f32, v.y as f32, v.z as f32)
            };
            let n = (p(1) - p(0)).cross(p(2) - p(0));
            for &vi in &f.verts {
                normals[vi] += n;
            }
        }
        for (i, v) in out.verts.iter_mut().enumerate() {
            let n = normals[i].normalize_or_zero();
            v.x += (n.x * values[i]) as f64;
            v.y += (n.y * values[i]) as f64;
            v.z += (n.z * values[i]) as f64;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::core::primitives::make_box;

    fn grid_mesh() -> PolyMesh {
        // 3x3 grid in XY (z=0) built manually for clean adjacency.
        let mut m = PolyMesh::new();
        for y in 0..3 {
            for x in 0..3 {
                m.add_vert(geometry::core::math::Vec3::new(x as f64, y as f64, 0.0));
            }
        }
        for y in 0..2 {
            for x in 0..2 {
                let a = y * 3 + x;
                m.add_face([a, a + 1, a + 4].as_slice(), 0, None);
                m.add_face([a, a + 4, a + 3].as_slice(), 0, None);
            }
        }
        m
    }

    #[test]
    fn kmot_sim13_paint_wet_dry_preserves_blend() {
        let mut canvas = DynamicPaintCanvas::new("c", grid_mesh()).unwrap();
        canvas.add_slot(CanvasSlotConfig::paint("paint")).unwrap();
        let brush = BrushConfig { color: [0.0, 0.0, 1.0], alpha: 0.8, wetness: 1.0, ..Default::default() };
        let hits = canvas.apply_brush("paint", &[Vec3::new(1.0, 1.0, 0.0)], &brush).unwrap();
        assert!(hits >= 1);
        let slot = canvas.slot("paint").unwrap();
        let SlotData::Paint(points) = &slot.data else { panic!("paint data") };
        let center = points[4];
        assert!(center.e_color[3] >= 0.8, "wet alpha from ABS_ALPHA brush: {}", center.e_color[3]);
        assert!(center.wetness >= 1.0);
        assert_eq!(center.color[3], 0.0, "dry layer untouched before drying");
        // Dry partially: blended final colour must be preserved by the transfer.
        let before = canvas.paint_final_colors("paint").unwrap()[4];
        let mut cfg = CanvasSlotConfig::paint("paint");
        cfg.dry_speed = 50.0; // fast log-free decay with timescale 1: value_dissolve(v,50,1,false)=v-0.02 — too slow; use timescale big
        canvas.step_slot("paint", 60.0, None).unwrap();
        let after = canvas.paint_final_colors("paint").unwrap()[4];
        for i in 0..3 {
            assert!((before[i] - after[i]).abs() < 0.15, "drying must preserve blended colour channel {i}: {before:?} -> {after:?}");
        }
        assert!(canvas.slot("paint").unwrap().len() == 9);
        let _ = cfg;
        let _ = make_box(1.0, 1.0, 1.0, 1);
    }

    #[test]
    fn kmot_sim13_spread_shrink_dissolve_oracles() {
        // value_dissolve exact oracles.
        let lin = dp_value_dissolve(1.0, 500.0, 1.0, false);
        assert!((lin - (1.0 - 1.0 / 500.0)).abs() < 1e-6, "linear dissolve {lin}");
        let log = dp_value_dissolve(1.0, 500.0, 1.0, true);
        let expect_log = DP_MIN_WETNESS.powf(1.0 / (1.2 * 500.0));
        assert!((log - expect_log).abs() < 1e-6, "log dissolve {log} vs {expect_log}");

        let mut canvas = DynamicPaintCanvas::new("c", grid_mesh()).unwrap();
        let mut pcfg = CanvasSlotConfig::paint("paint");
        pcfg.use_drying = false;
        pcfg.spread = true;
        pcfg.shrink = false;
        canvas.add_slot(pcfg).unwrap();
        let brush = BrushConfig { radius: 0.01, ..Default::default() };
        canvas.apply_brush("paint", &[Vec3::new(1.0, 1.0, 0.0)], &brush).unwrap();
        let wet_before: Vec<f32> = match &canvas.slot("paint").unwrap().data {
            SlotData::Paint(p) => p.iter().map(|x| x.wetness).collect(),
            _ => unreachable!(),
        };
        assert!(wet_before[4] > 0.9);
        // Neighbours start dry; spread must raise their wetness.
        canvas.step_slot("paint", 2.0, None).unwrap();
        let wet_after: Vec<f32> = match &canvas.slot("paint").unwrap().data {
            SlotData::Paint(p) => p.iter().map(|x| x.wetness).collect(),
            _ => unreachable!(),
        };
        let neigh_gain: f32 = [1, 3, 5, 7].iter().map(|&i| wet_after[i] - wet_before[i]).sum();
        assert!(neigh_gain > 0.005, "spread must wet neighbours, gain={neigh_gain} after={wet_after:?}");
        // Dissolve (log) on float slot decays toward zero.
        canvas.add_slot(CanvasSlotConfig::float_kind("w", CanvasSurfaceKind::Weight)).unwrap();
        canvas.apply_brush("w", &[Vec3::new(1.0, 1.0, 0.0)], &BrushConfig { radius: 2.0, ..Default::default() }).unwrap();
        let v0 = canvas.float_values("w").unwrap()[4];
        assert!(v0 > 0.0);
        {
            let s = canvas.slot_mut("w").unwrap();
            s.config.use_dissolve = true;
            s.config.dissolve_log = true;
            s.config.dissolve_speed = 10.0;
        }
        canvas.step_slot("w", 1.0, None).unwrap();
        let v1 = canvas.float_values("w").unwrap()[4];
        assert!(v1 < v0 && v1 >= 0.0, "log dissolve must decay weight {v0} -> {v1}");
    }

    #[test]
    fn kmot_sim13_waves_propagate_and_damp() {
        let mut canvas = DynamicPaintCanvas::new("c", grid_mesh()).unwrap();
        canvas.add_slot(CanvasSlotConfig::waves("waves")).unwrap();
        // Impulse: push center down via Change mode brush (isect<0 change).
        let brush = BrushConfig {
            source: BrushSourceKind::Proximity,
            radius: 0.5,
            wave_mode: WaveBrushMode::Change,
            wave_factor: 3.0,
            ..Default::default()
        };
        canvas.apply_brush("waves", &[Vec3::new(1.0, 1.0, 0.0)], &brush).unwrap();
        let h0 = canvas.wave_heights("waves").unwrap();
        assert!(h0[4] < 0.0, "brush change must depress center wave point: {}", h0[4]);
        for _ in 0..6 {
            canvas.step_slot("waves", 1.0, None).unwrap();
        }
        let h1 = canvas.wave_heights("waves").unwrap();
        let neigh_energy: f32 = [1, 3, 5, 7].iter().map(|&i| h1[i].abs()).sum();
        assert!(neigh_energy > 1e-6, "wave must propagate to neighbours: {h1:?}");
        assert!(h1.iter().all(|v| v.is_finite()));
        // Damping: energy after extra steps with no brush must not grow unboundedly vs peak.
        let peak = h1.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
        for _ in 0..24 {
            canvas.step_slot("waves", 1.0, None).unwrap();
        }
        let h2 = canvas.wave_heights("waves").unwrap();
        let peak2 = h2.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
        assert!(peak2 <= peak * 1.5 + 1e-6, "damped waves must not explode: {peak} -> {peak2}");
    }

    #[test]
    fn kmot_sim13_multi_slot_displace_and_errors() {
        let mut canvas = DynamicPaintCanvas::new("c", grid_mesh()).unwrap();
        canvas.add_slot(CanvasSlotConfig::paint("paint")).unwrap();
        canvas.add_slot(CanvasSlotConfig::float_kind("snow", CanvasSurfaceKind::Displace)).unwrap();
        // Duplicate slot rejected.
        assert!(canvas.add_slot(CanvasSlotConfig::paint("paint")).unwrap_err().contains("[CHECK]"));
        // Displace accumulates only near brush.
        canvas
            .apply_brush("snow", &[Vec3::new(1.0, 1.0, 0.0)], &BrushConfig { radius: 0.5, alpha: 0.7, source: BrushSourceKind::Proximity, ..Default::default() })
            .unwrap();
        let vals = canvas.float_values("snow").unwrap();
        assert!(vals[4] > 0.5, "center displace must accumulate: {}", vals[4]);
        assert_eq!(vals[0], 0.0, "far corner untouched");
        let displaced = canvas.displace_mesh("snow").unwrap();
        assert_eq!(displaced.verts.len(), 9);
        assert!(displaced.verts[4].z.abs() > 1e-6 || displaced.verts[4].x.abs() > 1e-6);
        // Remove slot + unknown slot errors.
        canvas.remove_slot("snow").unwrap();
        assert!(canvas.remove_slot("snow").unwrap_err().contains("[CHECK]"));
        assert!(canvas.apply_brush("nope", &[], &BrushConfig::default()).unwrap_err().contains("[CHECK]"));
        assert_eq!(canvas.slot_names(), vec!["paint"]);
    }

    #[test]
    fn kmot_sim13_drip_moves_wetness_downhill() {
        let mut canvas = DynamicPaintCanvas::new("c", grid_mesh()).unwrap();
        let mut pcfg = CanvasSlotConfig::paint("paint");
        pcfg.use_drying = false;
        pcfg.spread = false;
        pcfg.drip = true;
        pcfg.drip_velocity = 2.0;
        canvas.add_slot(pcfg).unwrap();
        canvas.apply_brush("paint", &[Vec3::ZERO], &BrushConfig { radius: 0.01, ..Default::default() }).unwrap();
        let wet0: Vec<f32> = match &canvas.slot("paint").unwrap().data {
            SlotData::Paint(p) => p.iter().map(|x| x.wetness).collect(),
            _ => unreachable!(),
        };
        assert!(wet0[0] > 0.9);
        // Force toward +X: vertex 0 (at origin) should drip into x-neighbours (1 and 4-ish).
        canvas.step_slot("paint", 1.0, Some(Vec3::X)).unwrap();
        let wet1: Vec<f32> = match &canvas.slot("paint").unwrap().data {
            SlotData::Paint(p) => p.iter().map(|x| x.wetness).collect(),
            _ => unreachable!(),
        };
        let gain = wet1[1] - wet0[1] + wet1[3] - wet0[3];
        assert!(gain > 0.001, "drip must move wetness along force: gain={gain} wet1={wet1:?}");
    }
}
