
use crate::core::Vec2;

#[derive(Debug, Clone, Copy)]
pub struct TwoBone2DConfig {
    pub bend_dir: i8,
    pub softness: f64,
    pub stretch: bool,
    pub max_stretch: f64,
}

impl Default for TwoBone2DConfig {
    fn default() -> Self {
        Self {
            bend_dir: 1,
            softness: 0.0,
            stretch: false,
            max_stretch: 1.35,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TwoBone2DResult {
    pub mid: Vec2,
    pub end: Vec2,
    pub angle1: f64,
    pub angle2: f64,
    pub stretch_scale: f64,
    pub reachable: bool,
}

#[must_use]
pub fn solve_two_bone_ik_2d(
    root: Vec2,
    l1: f64,
    l2: f64,
    target: Vec2,
    cfg: &TwoBone2DConfig,
) -> TwoBone2DResult {
    let base_l1 = l1.max(1e-9);
    let base_l2 = l2.max(1e-9);
    let max_reach = base_l1 + base_l2;
    let to_target = target - root;
    let raw_dist = to_target.length();
    let dir = if raw_dist > 1e-12 {
        to_target / raw_dist
    } else {
        Vec2::X
    };
    let sign = if cfg.bend_dir < 0 { -1.0 } else { 1.0 };
    let bend_perp = dir.perp() * sign;

    let mut stretch_scale = 1.0;
    if cfg.stretch && raw_dist > max_reach {
        stretch_scale = (raw_dist / max_reach).clamp(1.0, cfg.max_stretch.max(1.0));
    }
    let eff_l1 = base_l1 * stretch_scale;
    let eff_l2 = base_l2 * stretch_scale;
    let eff_max = eff_l1 + eff_l2;

    let soft = cfg.softness.clamp(0.0, 0.5 * eff_max);
    let mut d_target = raw_dist;
    if soft > 1e-9 && !cfg.stretch {
        let da = eff_max - soft;
        if d_target > da {
            let excess = (d_target - da) / soft;
            d_target = da + soft * (1.0 - (-excess).exp());
        }
    }

    let eps = 1e-6 * eff_max;
    let min_d = (eff_l1 - eff_l2).abs() + eps;
    let max_d = eff_max - eps;
    let reachable = raw_dist >= min_d && raw_dist <= eff_max + 1e-9;
    let d = d_target.clamp(min_d, max_d);

    let cos_alpha = ((eff_l1 * eff_l1 + d * d - eff_l2 * eff_l2) / (2.0 * eff_l1 * d)).clamp(-1.0, 1.0);
    let alpha = cos_alpha.acos();
    let sin_alpha = alpha.sin();

    let mid = root + dir * (eff_l1 * cos_alpha) + bend_perp * (eff_l1 * sin_alpha);
    let end = root + dir * d;
    let angle1 = (mid - root).angle();
    let angle2 = (end - mid).angle();

    TwoBone2DResult {
        mid,
        end,
        angle1,
        angle2,
        stretch_scale,
        reachable,
    }
}
