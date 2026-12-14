//! Drawing guides snapping (kernel K-GP27 / C10) in 2D plane
//! coordinates: circular, grid, isometric, parallel, and radial
//! guides constrain a point to the guide set through the origin
//! (or the guide center where applicable).

/// Guide kind for 2D point snapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GpGuideKind {
    /// Snap angle around `center` to multiples of `step_rad`.
    Circular { center: (f64, f64), step_rad: f64 },
    /// Snap each coordinate to a regular grid.
    Grid { spacing: f64 },
    /// Project onto the nearest isometric axis (0/120/240 degrees).
    Iso,
    /// Project onto the line through the origin at `angle_rad`.
    Parallel { angle_rad: f64 },
    /// Snap angle around `center` to `spokes` radial lines.
    Radial { center: (f64, f64), spokes: usize },
}

/// Snaps `p` to the guide set (2D plane coordinates).
pub fn gp_snap_to_guide(p: (f64, f64), kind: &GpGuideKind) -> (f64, f64) {
    match *kind {
        GpGuideKind::Grid { spacing } => {
            if spacing <= 0.0 {
                return p;
            }
            (
                (p.0 / spacing).round() * spacing,
                (p.1 / spacing).round() * spacing,
            )
        }
        GpGuideKind::Circular { center, step_rad } => {
            if step_rad <= 0.0 {
                return p;
            }
            let d = (p.0 - center.0, p.1 - center.1);
            let r = d.0.hypot(d.1);
            let a = d.1.atan2(d.0);
            let snapped = (a / step_rad).round() * step_rad;
            (center.0 + r * snapped.cos(), center.1 + r * snapped.sin())
        }
        GpGuideKind::Iso => {
            let mut best: Option<(f64, (f64, f64))> = None;
            for k in 0..3 {
                let a = (k as f64) * (2.0 * std::f64::consts::PI / 3.0);
                let dir = (a.cos(), a.sin());
                let t = p.0 * dir.0 + p.1 * dir.1;
                let proj = if t >= 0.0 {
                    (dir.0 * t, dir.1 * t)
                } else {
                    // Opposite ray of this axis counts as the same line.
                    (dir.0 * t, dir.1 * t)
                };
                let dist_sq = (p.0 - proj.0).powi(2) + (p.1 - proj.1).powi(2);
                if best.as_ref().is_none_or(|(bd, _)| dist_sq < *bd) {
                    best = Some((dist_sq, proj));
                }
            }
            best.map(|(_, proj)| proj).unwrap_or(p)
        }
        GpGuideKind::Parallel { angle_rad } => {
            let dir = (angle_rad.cos(), angle_rad.sin());
            let t = p.0 * dir.0 + p.1 * dir.1;
            (dir.0 * t, dir.1 * t)
        }
        GpGuideKind::Radial { center, spokes } => {
            if spokes == 0 {
                return p;
            }
            let step = 2.0 * std::f64::consts::PI / spokes as f64;
            let d = (p.0 - center.0, p.1 - center.1);
            let r = d.0.hypot(d.1);
            let a = d.1.atan2(d.0);
            let snapped = (a / step).round() * step;
            (center.0 + r * snapped.cos(), center.1 + r * snapped.sin())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_snap_expected_points() {
        let g = gp_snap_to_guide((1.3, 2.7), &GpGuideKind::Grid { spacing: 1.0 });
        assert!((g.0 - 1.0).abs() < 1e-9 && (g.1 - 3.0).abs() < 1e-9, "{g:?}");
        let c = gp_snap_to_guide(
            (1.0, 0.2),
            &GpGuideKind::Circular {
                center: (0.0, 0.0),
                step_rad: std::f64::consts::FRAC_PI_2,
            },
        );
        assert!(c.1.abs() < 1e-9 && c.0 > 0.0, "angle snapped to 0: {c:?}");
        let par = gp_snap_to_guide((1.0, 2.0), &GpGuideKind::Parallel { angle_rad: 0.0 });
        assert_eq!(par, (1.0, 0.0));
        let iso = gp_snap_to_guide((1.0, 0.05), &GpGuideKind::Iso);
        assert!(iso.1.abs() < 1e-9 && (iso.0 - 1.0).abs() < 1e-9, "iso axis 0: {iso:?}");
        let rad = gp_snap_to_guide(
            (1.0, 0.3),
            &GpGuideKind::Radial {
                center: (0.0, 0.0),
                spokes: 4,
            },
        );
        assert!(rad.1.abs() < 1e-9 && rad.0 > 0.0, "radial spoke 0: {rad:?}");
    }
}
