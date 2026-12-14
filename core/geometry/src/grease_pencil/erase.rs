//! GP eraser modes (kernel K-GP10-erase / C3): hard sphere-clipped
//! splitting, soft radius/alpha falloff, and whole-stroke removal.
//! `KeepCaps` shares the hard geometry; cap style on split ends is a
//! datablock concern handled by the scene-core wrapper.

use crate::core::math::Vec3;
use crate::grease_pencil::interpolate::GpStrokeData;

/// Eraser mode (subset of Blender `erase.cc`: Hard/Soft/Stroke, with
/// KeepCaps as the hard variant preserving round caps at cuts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpEraseMode {
    Hard,
    Soft,
    Stroke,
    KeepCaps,
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn lerp_point(s: &GpStrokeData, i: usize, j: usize, t: f64) -> (Vec3, Vec3, Vec3, f64, [f64; 4]) {
    let at = |v: &[Vec3], k: usize| {
        v.get(k)
            .copied()
            .unwrap_or_else(|| s.points[k.min(s.points.len().saturating_sub(1))])
    };
    let col = |k: usize| {
        s.colors
            .get(k)
            .copied()
            .unwrap_or([0.0, 0.0, 0.0, 1.0])
    };
    let rad = |k: usize| {
        s.radii
            .get(k)
            .copied()
            .unwrap_or(1.0)
    };
    let pl = |v: Vec3, w: Vec3| v * (1.0 - t) + w * t;
    (
        pl(s.points[i], s.points[j]),
        pl(at(&s.handles_left, i), at(&s.handles_left, j)),
        pl(at(&s.handles_right, i), at(&s.handles_right, j)),
        lerp(rad(i), rad(j), t),
        [
            lerp(col(i)[0], col(j)[0], t),
            lerp(col(i)[1], col(j)[1], t),
            lerp(col(i)[2], col(j)[2], t),
            lerp(col(i)[3], col(j)[3], t),
        ],
    )
}

struct RunBuilder {
    points: Vec<Vec3>,
    handles_left: Vec<Vec3>,
    handles_right: Vec<Vec3>,
    radii: Vec<f64>,
    colors: Vec<[f64; 4]>,
}

impl RunBuilder {
    fn new() -> Self {
        Self {
            points: Vec::new(),
            handles_left: Vec::new(),
            handles_right: Vec::new(),
            radii: Vec::new(),
            colors: Vec::new(),
        }
    }

    fn push(&mut self, p: Vec3, hl: Vec3, hr: Vec3, r: f64, c: [f64; 4]) {
        if let Some(last) = self.points.last() {
            if (*last - p).len_sq() < 1e-18 {
                return;
            }
        }
        self.points.push(p);
        self.handles_left.push(hl);
        self.handles_right.push(hr);
        self.radii.push(r);
        self.colors.push(c);
    }

    fn finish(self, out: &mut Vec<GpStrokeData>) {
        if self.points.len() >= 2 {
            out.push(GpStrokeData {
                points: self.points,
                handles_left: self.handles_left,
                handles_right: self.handles_right,
                radii: self.radii,
                colors: self.colors,
                cyclic: false,
            });
        }
    }

    fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
}

/// Erases `stroke` around `center` with the given mode. Returns the
/// resulting stroke pieces (1 for Soft/untouched, 0..n for Hard).
pub fn gp_erase_stroke(
    stroke: &GpStrokeData,
    center: Vec3,
    radius: f64,
    mode: GpEraseMode,
) -> Vec<GpStrokeData> {
    if stroke.points.is_empty() || !(radius > 0.0) {
        return vec![stroke.clone()];
    }
    match mode {
        GpEraseMode::Stroke => {
            let n = stroke.points.len();
            let touched = if n == 1 {
                (stroke.points[0] - center).len() <= radius
            } else {
                (0..n - 1)
                    .map(|i| (i, i + 1))
                    .chain(if stroke.cyclic { Some((n - 1, 0)) } else { None })
                    .any(|(i, j)| {
                        let a = stroke.points[i];
                        let b = stroke.points[j];
                        let ab = b - a;
                        let len_sq = ab.dot(ab);
                        let t = if len_sq > 1e-24 {
                            ((center - a).dot(ab) / len_sq).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let closest = a + ab * t;
                        (closest - center).len() <= radius
                    })
            };
            if touched {
                Vec::new()
            } else {
                vec![stroke.clone()]
            }
        }
        GpEraseMode::Soft => {
            let mut out = stroke.clone();
            for i in 0..out.points.len() {
                let d = (out.points[i] - center).len();
                let x = ((d - radius * 0.5) / (radius * 0.5)).clamp(0.0, 1.0);
                let f = x * x * (3.0 - 2.0 * x);
                if i < out.radii.len() {
                    out.radii[i] *= f;
                }
                if i < out.colors.len() {
                    out.colors[i][3] *= f;
                }
            }
            vec![out]
        }
        GpEraseMode::Hard | GpEraseMode::KeepCaps => {
            let n = stroke.points.len();
            if n < 2 {
                let inside = (stroke.points[0] - center).len() <= radius;
                return if inside { Vec::new() } else { vec![stroke.clone()] };
            }
            let spans: Vec<(usize, usize)> = (0..n - 1)
                .map(|i| (i, i + 1))
                .chain(if stroke.cyclic { Some((n - 1, 0)) } else { None })
                .collect();
            let mut out: Vec<GpStrokeData> = Vec::new();
            let mut run = RunBuilder::new();
            let mut erased_any = false;
            for (i, j) in spans {
                let (a, b) = (stroke.points[i], stroke.points[j]);
                let dvec = b - a;
                let oc = a - center;
                let qa = dvec.dot(dvec);
                let qb = 2.0 * oc.dot(dvec);
                let qc = oc.dot(oc) - radius * radius;
                // Erased interval(s) inside the sphere along [0,1].
                let mut intervals: Vec<(f64, f64)> = Vec::new();
                if qa > 1e-24 {
                    let disc = qb * qb - 4.0 * qa * qc;
                    if disc >= 0.0 {
                        let sq = disc.sqrt();
                        let t0 = ((-qb - sq) / (2.0 * qa)).clamp(0.0, 1.0);
                        let t1 = ((-qb + sq) / (2.0 * qa)).clamp(0.0, 1.0);
                        if t1 > t0 {
                            intervals.push((t0, t1));
                            erased_any = true;
                        }
                    }
                } else if qc <= 0.0 {
                    intervals.push((0.0, 1.0));
                    erased_any = true;
                }
                // Kept portions: [0, t0] and [t1, 1] (single interval).
                let kept: Vec<(f64, f64)> = if intervals.is_empty() {
                    vec![(0.0, 1.0)]
                } else {
                    let (t0, t1) = intervals[0];
                    let mut v = Vec::new();
                    if t0 > 1e-9 {
                        v.push((0.0, t0));
                    }
                    if t1 < 1.0 - 1e-9 {
                        v.push((t1, 1.0));
                    }
                    v
                };
                for (idx, (t0, t1)) in kept.iter().enumerate() {
                    if idx > 0 || (*t0 > 1e-9 && !run.is_empty()) {
                        run.finish(&mut out);
                        run = RunBuilder::new();
                    }
                    for t in [*t0, *t1] {
                        let (p, hl, hr, r, c) = if (t - 0.0).abs() < 1e-12 {
                            lerp_point(stroke, i, j, 0.0)
                        } else if (t - 1.0).abs() < 1e-12 {
                            lerp_point(stroke, i, j, 1.0)
                        } else {
                            lerp_point(stroke, i, j, t)
                        };
                        run.push(p, hl, hr, r, c);
                    }
                }
                if kept.is_empty() || kept.last().is_some_and(|(_, t1)| *t1 < 1.0 - 1e-9) {
                    run.finish(&mut out);
                    run = RunBuilder::new();
                }
            }
            run.finish(&mut out);
            if !erased_any {
                return vec![stroke.clone()];
            }
            if stroke.cyclic && out.len() >= 2 {
                let first_start = out[0].points[0];
                let last_end = *out.last().unwrap().points.last().unwrap();
                if (first_start - last_end).len() <= 1e-6 {
                    let first = out.remove(0);
                    let last = out.last_mut().unwrap();
                    last.points.extend(first.points.into_iter().skip(1));
                    last.handles_left.extend(first.handles_left.into_iter().skip(1));
                    last.handles_right.extend(first.handles_right.into_iter().skip(1));
                    last.radii.extend(first.radii.into_iter().skip(1));
                    last.colors.extend(first.colors.into_iter().skip(1));
                }
            }
            out
        }
    }
}

/// Soft-erases `stroke` around `center` and prunes/splits vertices whose
/// attenuated radius and alpha both fall to `<= 1e-4` (splitting cleanly at
/// deleted interior runs while preserving valid kept pieces of `>= 2` points).
pub fn gp_erase_soft_split(
    stroke: &GpStrokeData,
    center: Vec3,
    radius: f64,
) -> Vec<GpStrokeData> {
    if stroke.points.is_empty() || !(radius > 0.0) {
        return vec![stroke.clone()];
    }
    let attenuated = gp_erase_stroke(stroke, center, radius, GpEraseMode::Soft)
        .into_iter()
        .next()
        .unwrap_or_else(|| stroke.clone());
    let n = attenuated.points.len();
    let kept: Vec<bool> = (0..n)
        .map(|i| {
            let r = attenuated.radii.get(i).copied().unwrap_or(1.0);
            let a = attenuated.colors.get(i).map(|c| c[3]).unwrap_or(1.0);
            !(r <= 1e-4 && a <= 1e-4)
        })
        .collect();
    if kept.iter().all(|&k| k) {
        return vec![attenuated];
    }
    let mut runs: Vec<RunBuilder> = Vec::new();
    let mut cur = RunBuilder::new();
    for (i, &keep) in kept.iter().enumerate() {
        if keep {
            let hl = attenuated
                .handles_left
                .get(i)
                .copied()
                .unwrap_or(attenuated.points[i]);
            let hr = attenuated
                .handles_right
                .get(i)
                .copied()
                .unwrap_or(attenuated.points[i]);
            let r = attenuated.radii.get(i).copied().unwrap_or(1.0);
            let c = attenuated
                .colors
                .get(i)
                .copied()
                .unwrap_or([0.0, 0.0, 0.0, 1.0]);
            cur.push(attenuated.points[i], hl, hr, r, c);
        } else if !cur.is_empty() {
            runs.push(cur);
            cur = RunBuilder::new();
        }
    }
    if !cur.is_empty() {
        runs.push(cur);
    }
    if stroke.cyclic && runs.len() >= 2 && kept[0] && kept[n - 1] {
        let first = runs.remove(0);
        let last = runs.last_mut().unwrap();
        for idx in 0..first.points.len() {
            last.push(
                first.points[idx],
                first.handles_left[idx],
                first.handles_right[idx],
                first.radii[idx],
                first.colors[idx],
            );
        }
    }
    let mut out = Vec::new();
    for run in runs {
        run.finish(&mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> GpStrokeData {
        GpStrokeData::new(vec![
            Vec3::new(-2.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ])
    }

    #[test]
    fn erase_hard_splits_at_sphere_boundary() {
        let out = gp_erase_stroke(&line(), Vec3::ZERO, 1.0, GpEraseMode::Hard);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].points.len(), 2);
        assert!((out[0].points[1].x + 1.0).abs() < 1e-9, "{:?}", out[0].points);
        assert!((out[1].points[0].x - 1.0).abs() < 1e-9);
        // Untouched eraser returns the original stroke.
        let far = gp_erase_stroke(&line(), Vec3::new(0.0, 10.0, 0.0), 1.0, GpEraseMode::Hard);
        assert_eq!(far.len(), 1);
        assert_eq!(far[0].points.len(), 2);
    }

    #[test]
    fn erase_soft_scales_radius_and_alpha() {
        let mut s = line();
        s.radii = vec![1.0, 1.0];
        s.colors = vec![[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]];
        let out = gp_erase_stroke(&s, Vec3::new(-2.0, 0.0, 0.0), 1.0, GpEraseMode::Soft);
        assert_eq!(out.len(), 1);
        assert!(out[0].radii[0].abs() < 1e-9, "centre radius erased to 0");
        assert!(out[0].colors[0][3].abs() < 1e-9);
        assert!((out[0].radii[1] - 1.0).abs() < 1e-9, "far point untouched");
    }

    #[test]
    fn erase_stroke_mode_removes_touched_stroke() {
        let gone = gp_erase_stroke(&line(), Vec3::ZERO, 2.5, GpEraseMode::Stroke);
        assert!(gone.is_empty());
        let kept = gp_erase_stroke(&line(), Vec3::new(0.0, 5.0, 0.0), 1.0, GpEraseMode::Stroke);
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn erase_soft_split_prunes_dead_interior_runs() {
        let mut s = GpStrokeData::new(vec![
            Vec3::new(-3.0, 0.0, 0.0),
            Vec3::new(-2.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
        ]);
        s.radii = vec![1.0; 5];
        s.colors = vec![[0.0, 0.0, 0.0, 1.0]; 5];
        let split = gp_erase_soft_split(&s, Vec3::ZERO, 1.0);
        assert_eq!(split.len(), 2, "interior point at origin pruned and stroke split");
        assert_eq!(split[0].points.len(), 2);
        assert_eq!(split[1].points.len(), 2);
        assert!(!split[0].cyclic && !split[1].cyclic);
    }
}
