//! Boundary flood-fill and image tracing (kernel K-GP5/K-GP18 / C8):
//! raster-region flood fill with leak closing, and marching-squares
//! contour tracing of a scalar image, both returning 2D loops.

use std::collections::{HashMap, HashSet, VecDeque};

fn seg_point_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let ab = (b.0 - a.0, b.1 - a.1);
    let ap = (p.0 - a.0, p.1 - a.1);
    let len2 = ab.0 * ab.0 + ab.1 * ab.1;
    let t = if len2 > 1e-30 {
        ((ap.0 * ab.0 + ap.1 * ab.1) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let q = (a.0 + ab.0 * t, a.1 + ab.1 * t);
    ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt()
}

fn signed_area(pts: &[(f64, f64)]) -> f64 {
    let mut a = 0.0;
    for i in 0..pts.len() {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % pts.len()];
        a += x1 * y2 - x2 * y1;
    }
    a * 0.5
}

fn perpendicular_dist_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let ab = (b.0 - a.0, b.1 - a.1);
    let len2 = ab.0 * ab.0 + ab.1 * ab.1;
    if len2 <= 1e-24 {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    let t = (((p.0 - a.0) * ab.0 + (p.1 - a.1) * ab.1) / len2).clamp(0.0, 1.0);
    let q = (a.0 + ab.0 * t, a.1 + ab.1 * t);
    ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt()
}

fn rdp_open_2d(points: &[(f64, f64)], tolerance: f64) -> Vec<(f64, f64)> {
    if points.len() <= 2 || !(tolerance > 0.0) {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0usize, points.len() - 1)];
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let mut max_d = -1.0;
        let mut max_idx = start;
        for i in (start + 1)..end {
            let d = perpendicular_dist_2d(points[i], points[start], points[end]);
            if d > max_d {
                max_d = d;
                max_idx = i;
            }
        }
        if max_d > tolerance {
            keep[max_idx] = true;
            stack.push((start, max_idx));
            stack.push((max_idx, end));
        }
    }
    points
        .iter()
        .zip(keep.iter())
        .filter(|(_, &k)| k)
        .map(|(&p, _)| p)
        .collect()
}

/// Ramer–Douglas–Peucker 2D polyline/loop simplification.
pub fn gp_simplify_polyline_2d(
    points: &[(f64, f64)],
    tolerance: f64,
    closed: bool,
) -> Vec<(f64, f64)> {
    if points.len() <= 2 || !(tolerance > 0.0) {
        return points.to_vec();
    }
    if !closed {
        return rdp_open_2d(points, tolerance);
    }
    if points.len() <= 3 {
        return points.to_vec();
    }
    let p0 = points[0];
    let split = (1..points.len())
        .max_by(|&a, &b| {
            let da = (points[a].0 - p0.0).powi(2) + (points[a].1 - p0.1).powi(2);
            let db = (points[b].0 - p0.0).powi(2) + (points[b].1 - p0.1).powi(2);
            da.total_cmp(&db)
        })
        .unwrap_or(1);
    let left = rdp_open_2d(&points[..=split], tolerance);
    let mut right_in = points[split..].to_vec();
    right_in.push(p0);
    let right = rdp_open_2d(&right_in, tolerance);
    let mut combined = Vec::with_capacity(left.len() + right.len());
    combined.extend_from_slice(&left[..left.len().saturating_sub(1)]);
    combined.extend_from_slice(&right[..right.len().saturating_sub(1)]);
    if combined.len() >= 3 {
        combined
    } else {
        points.to_vec()
    }
}

fn cw_turn_angle_grid(in_dir: (i64, i64), out_dir: (i64, i64)) -> f64 {
    let bx = -in_dir.0 as f64;
    let by = -in_dir.1 as f64;
    let dx = out_dir.0 as f64;
    let dy = out_dir.1 as f64;
    let cross = bx * dy - by * dx;
    let dot = bx * dx + by * dy;
    let mut cw = (-cross).atan2(dot);
    if cw <= 1e-12 {
        cw += std::f64::consts::TAU;
    }
    cw
}

fn stitch_directed(edges: &[(i64, i64, i64, i64)]) -> Vec<Vec<(f64, f64)>> {
    // Edges over integer grid; stitch by endpoints using sharpest left turn
    // so 4-way diagonal corner touches do not twist into figure-8s.
    let mut by_start: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, e) in edges.iter().enumerate() {
        by_start.entry((e.0, e.1)).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut loops = Vec::new();
    for s in 0..edges.len() {
        if used[s] {
            continue;
        }
        let start_pt = (edges[s].0, edges[s].1);
        let mut cur = s;
        let mut ring: Vec<(f64, f64)> = Vec::new();
        loop {
            if used[cur] {
                break;
            }
            used[cur] = true;
            ring.push((edges[cur].0 as f64, edges[cur].1 as f64));
            let end = (edges[cur].2, edges[cur].3);
            let in_dir = (edges[cur].2 - edges[cur].0, edges[cur].3 - edges[cur].1);
            let best_next = by_start.get(&end).and_then(|cands| {
                cands
                    .iter()
                    .copied()
                    .filter(|&i| !used[i] || (i == s && end == start_pt))
                    .min_by(|&a, &b| {
                        let da = (edges[a].2 - edges[a].0, edges[a].3 - edges[a].1);
                        let db = (edges[b].2 - edges[b].0, edges[b].3 - edges[b].1);
                        cw_turn_angle_grid(in_dir, da).total_cmp(&cw_turn_angle_grid(in_dir, db))
                    })
            });
            match best_next {
                Some(next) => {
                    if next == s {
                        break;
                    }
                    cur = next;
                }
                None => break,
            }
            if ring.len() > edges.len() + 2 {
                break;
            }
        }
        if ring.len() >= 3 {
            loops.push(ring);
        }
    }
    loops
}

fn flood_fill_loops_inner(
    strokes_2d: &[&[(f64, f64)]],
    seed: (f64, f64),
    leak_size: f64,
    cell: f64,
    abort_on_exterior: bool,
) -> Option<Vec<Vec<(f64, f64)>>> {
    if !(cell > 0.0) || strokes_2d.is_empty() {
        return None;
    }
    let mut min = (f64::INFINITY, f64::INFINITY);
    let mut max = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for line in strokes_2d {
        for p in *line {
            min.0 = min.0.min(p.0);
            min.1 = min.1.min(p.1);
            max.0 = max.0.max(p.0);
            max.1 = max.1.max(p.1);
        }
    }
    min.0 = min.0.min(seed.0);
    min.1 = min.1.min(seed.1);
    max.0 = max.0.max(seed.0);
    max.1 = max.1.max(seed.1);
    let margin = leak_size + 2.0 * cell;
    let origin = (min.0 - margin, min.1 - margin);
    let nx = (((max.0 - min.0) + 2.0 * margin) / cell).ceil() as i64 + 1;
    let ny = (((max.1 - min.1) + 2.0 * margin) / cell).ceil() as i64 + 1;
    if nx <= 0 || ny <= 0 || nx * ny > 4_000_000 {
        return None;
    }
    let cell_center = |cx: i64, cy: i64| {
        (
            origin.0 + (cx as f64 + 0.5) * cell,
            origin.1 + (cy as f64 + 0.5) * cell,
        )
    };
    let mut barrier: HashSet<(i64, i64)> = HashSet::new();
    for line in strokes_2d {
        for w in line.windows(2) {
            let (a, b) = (w[0], w[1]);
            let lo = (
                ((a.0.min(b.0) - leak_size - origin.0) / cell).floor() as i64,
                ((a.1.min(b.1) - leak_size - origin.1) / cell).floor() as i64,
            );
            let hi = (
                ((a.0.max(b.0) + leak_size - origin.0) / cell).ceil() as i64,
                ((a.1.max(b.1) + leak_size - origin.1) / cell).ceil() as i64,
            );
            for cy in lo.1.max(0)..hi.1.min(ny - 1) + 1 {
                for cx in lo.0.max(0)..hi.0.min(nx - 1) + 1 {
                    if seg_point_dist(cell_center(cx, cy), a, b) <= leak_size {
                        barrier.insert((cx, cy));
                    }
                }
            }
        }
    }
    let seed_cell = (
        ((seed.0 - origin.0) / cell).floor() as i64,
        ((seed.1 - origin.1) / cell).floor() as i64,
    );
    if seed_cell.0 < 0 || seed_cell.1 < 0 || seed_cell.0 >= nx || seed_cell.1 >= ny {
        return None;
    }
    if barrier.contains(&seed_cell) {
        return None;
    }
    let is_border = |c: (i64, i64)| c.0 == 0 || c.1 == 0 || c.0 == nx - 1 || c.1 == ny - 1;
    if abort_on_exterior && is_border(seed_cell) {
        return None;
    }
    let mut filled: HashSet<(i64, i64)> = HashSet::new();
    let mut queue: VecDeque<(i64, i64)> = VecDeque::new();
    queue.push_back(seed_cell);
    filled.insert(seed_cell);
    while let Some((cx, cy)) = queue.pop_front() {
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let n = (cx + dx, cy + dy);
            if n.0 < 0 || n.1 < 0 || n.0 >= nx || n.1 >= ny {
                continue;
            }
            if barrier.contains(&n) || filled.contains(&n) {
                continue;
            }
            if abort_on_exterior && is_border(n) {
                return None;
            }
            filled.insert(n);
            queue.push_back(n);
        }
    }
    // Directed boundary edges on the integer corner grid.
    let mut edges: Vec<(i64, i64, i64, i64)> = Vec::new();
    for &(cx, cy) in &filled {
        let free = |x: i64, y: i64| !filled.contains(&(x, y));
        if free(cx - 1, cy) {
            edges.push((cx, cy + 1, cx, cy));
        }
        if free(cx + 1, cy) {
            edges.push((cx + 1, cy, cx + 1, cy + 1));
        }
        if free(cx, cy - 1) {
            edges.push((cx, cy, cx + 1, cy));
        }
        if free(cx, cy + 1) {
            edges.push((cx + 1, cy + 1, cx, cy + 1));
        }
    }
    let mut loops = stitch_directed(&edges)
        .into_iter()
        .map(|ring| {
            ring.iter()
                .map(|&(gx, gy)| (origin.0 + gx * cell, origin.1 + gy * cell))
                .collect::<Vec<(f64, f64)>>()
        })
        .collect::<Vec<_>>();
    loops.sort_by(|a, b| signed_area(b).abs().total_cmp(&signed_area(a).abs()));
    Some(loops)
}

/// Flood-fills the free region containing `seed` among stroke
/// polylines thickened by `leak_size`, returning the region's outer
/// boundary loop (grid-aligned, simplified to corner points).
/// `cell` is the raster cell size in the same units as the input.
pub fn gp_flood_fill_loop(
    strokes_2d: &[&[(f64, f64)]],
    seed: (f64, f64),
    leak_size: f64,
    cell: f64,
) -> Option<Vec<(f64, f64)>> {
    flood_fill_loops_inner(strokes_2d, seed, leak_size, cell, false)?
        .into_iter()
        .next()
}

/// Extended flood-fill returning `(outer_simplified, holes_simplified)`.
/// Aborts and returns `None` if the flood leaks to the bounding-box exterior.
pub fn gp_flood_fill_loop_ex(
    strokes: &[&[(f64, f64)]],
    seed: (f64, f64),
    cell: f64,
    leak_size: f64,
) -> Option<(Vec<(f64, f64)>, Vec<Vec<(f64, f64)>>)> {
    let loops = flood_fill_loops_inner(strokes, seed, leak_size, cell, true)?;
    let mut simplified: Vec<Vec<(f64, f64)>> = loops
        .into_iter()
        .map(|ring| gp_simplify_polyline_2d(&ring, cell * 0.75, true))
        .filter(|ring| ring.len() >= 3 && signed_area(ring).abs() > 1e-12)
        .collect();
    if simplified.is_empty() {
        return None;
    }
    simplified.sort_by(|a, b| signed_area(b).abs().total_cmp(&signed_area(a).abs()));
    let mut outer = simplified.remove(0);
    if signed_area(&outer) < 0.0 {
        outer.reverse();
    }
    let holes = simplified
        .into_iter()
        .map(|mut h| {
            if signed_area(&h) > 0.0 {
                h.reverse();
            }
            h
        })
        .collect();
    Some((outer, holes))
}

/// Marching-squares contours of a scalar image at `threshold`.
/// `pixels[row][col]`, row 0 at y=0. Loops smaller than
/// `min_area_cells` (in cell-area units) are dropped.
pub fn gp_trace_image_loops(
    pixels: &[Vec<f32>],
    threshold: f32,
    min_area_cells: f64,
) -> Vec<Vec<(f64, f64)>> {
    if pixels.is_empty() || pixels[0].is_empty() {
        return Vec::new();
    }
    let h = pixels.len();
    let w = pixels.iter().map(|r| r.len()).min().unwrap_or(0);
    if w < 2 || h < 2 {
        return Vec::new();
    }
    let val = |x: usize, y: usize| pixels[y].get(x).copied().unwrap_or(0.0) as f64;
    let t = threshold as f64;
    // Edge point cache: key ('h',x,y) horizontal edge (x,y)-(x+1,y),
    // ('v',x,y) vertical edge (x,y)-(x,y+1). Values are point ids.
    let mut edge_points: HashMap<(u8, usize, usize), usize> = HashMap::new();
    let mut next_id = 0usize;
    let mut point_of: HashMap<usize, (f64, f64)> = HashMap::new();
    let mut point_for = |key: (u8, usize, usize), p: (f64, f64)| -> usize {
        if let Some(&id) = edge_points.get(&key) {
            return id;
        }
        let id = next_id;
        next_id += 1;
        edge_points.insert(key, id);
        point_of.insert(id, p);
        id
    };
    let lerp_pt = |a: (f64, f64), va: f64, b: (f64, f64), vb: f64| -> (f64, f64) {
        let denom = (vb - va).abs();
        let f = if denom < 1e-30 { 0.5 } else { ((t - va) / (vb - va)).clamp(0.0, 1.0) };
        (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)
    };
    let mut segments: Vec<(usize, usize)> = Vec::new();
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            let v00 = val(x, y);
            let v10 = val(x + 1, y);
            let v11 = val(x + 1, y + 1);
            let v01 = val(x, y + 1);
            let mut case = 0usize;
            if v00 > t {
                case |= 1;
            }
            if v10 > t {
                case |= 2;
            }
            if v11 > t {
                case |= 4;
            }
            if v01 > t {
                case |= 8;
            }
            if case == 0 || case == 15 {
                continue;
            }
            macro_rules! bottom {
                () => {{
                    let p = lerp_pt((x as f64, y as f64), v00, ((x + 1) as f64, y as f64), v10);
                    point_for((b'h', x, y), p)
                }};
            }
            macro_rules! right {
                () => {{
                    let p = lerp_pt(((x + 1) as f64, y as f64), v10, ((x + 1) as f64, (y + 1) as f64), v11);
                    point_for((b'v', x + 1, y), p)
                }};
            }
            macro_rules! top {
                () => {{
                    let p = lerp_pt((x as f64, (y + 1) as f64), v01, ((x + 1) as f64, (y + 1) as f64), v11);
                    point_for((b'h', x, y + 1), p)
                }};
            }
            macro_rules! left {
                () => {{
                    let p = lerp_pt((x as f64, y as f64), v00, (x as f64, (y + 1) as f64), v01);
                    point_for((b'v', x, y), p)
                }};
            }
            let seg = |a: usize, b: usize, segments: &mut Vec<(usize, usize)>| {
                if a != b {
                    segments.push((a, b));
                }
            };
            match case {
                1 | 14 => seg(left!(), bottom!(), &mut segments),
                2 | 13 => seg(bottom!(), right!(), &mut segments),
                3 | 12 => seg(left!(), right!(), &mut segments),
                4 | 11 => seg(right!(), top!(), &mut segments),
                6 | 9 => seg(bottom!(), top!(), &mut segments),
                7 | 8 => seg(left!(), top!(), &mut segments),
                5 => {
                    let center = (v00 + v10 + v11 + v01) * 0.25;
                    if center > t {
                        seg(left!(), bottom!(), &mut segments);
                        seg(right!(), top!(), &mut segments);
                    } else {
                        seg(bottom!(), right!(), &mut segments);
                        seg(left!(), top!(), &mut segments);
                    }
                }
                10 => {
                    let center = (v00 + v10 + v11 + v01) * 0.25;
                    if center > t {
                        seg(bottom!(), right!(), &mut segments);
                        seg(left!(), top!(), &mut segments);
                    } else {
                        seg(left!(), bottom!(), &mut segments);
                        seg(right!(), top!(), &mut segments);
                    }
                }
                _ => {}
            }
        }
    }
    // Stitch segments into loops by shared point ids.
    let mut by_point: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, &(a, b)) in segments.iter().enumerate() {
        by_point.entry(a).or_default().push(i);
        by_point.entry(b).or_default().push(i);
    }
    let mut used = vec![false; segments.len()];
    let mut loops = Vec::new();
    for s in 0..segments.len() {
        if used[s] {
            continue;
        }
        let mut ring: Vec<(f64, f64)> = Vec::new();
        let mut cur = s;
        let mut current_point = segments[s].0;
        loop {
            if used[cur] {
                break;
            }
            used[cur] = true;
            ring.push(point_of[&current_point]);
            let (a, b) = segments[cur];
            let next_point = if a == current_point { b } else { a };
            if next_point == segments[s].0 {
                break;
            }
            match by_point
                .get(&next_point)
                .and_then(|v| v.iter().copied().find(|&i| !used[i]))
            {
                Some(next) => {
                    current_point = next_point;
                    cur = next;
                }
                None => break,
            }
            if ring.len() > segments.len() + 2 {
                break;
            }
        }
        if ring.len() >= 3 && signed_area(&ring).abs() >= min_area_cells {
            loops.push(ring);
        }
    }
    loops
}

/// 2D cubic Bezier span emitted by Potrace contour smoothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpCubicBezierSpan {
    pub p0: (f64, f64),
    pub c1: (f64, f64),
    pub c2: (f64, f64),
    pub p1: (f64, f64),
}

/// Potrace-style corner-preserving contour smoothing to cubic Bezier spans.
/// Vertices whose turning angle is `>= corner_threshold_rad` are kept as sharp
/// corners; smoother vertices are fitted with C1 cubic Bezier spans between
/// edge midpoints.
pub fn gp_trace_image_potrace(
    pixels: &[Vec<f32>],
    threshold: f32,
    min_area_cells: f64,
    corner_threshold_rad: f64,
) -> Vec<Vec<GpCubicBezierSpan>> {
    let raw_loops = gp_trace_image_loops(pixels, threshold, min_area_cells);
    let mut out = Vec::new();
    let lerp2 = |a: (f64, f64), b: (f64, f64), t: f64| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    for ring in raw_loops {
        let pts = gp_simplify_polyline_2d(&ring, 0.35, true);
        let n = pts.len();
        if n < 3 {
            continue;
        }
        let mut spans = Vec::with_capacity(n);
        for i in 0..n {
            let prev = pts[(i + n - 1) % n];
            let curr = pts[i];
            let next = pts[(i + 1) % n];
            let m_in = lerp2(prev, curr, 0.5);
            let m_out = lerp2(curr, next, 0.5);
            let d1 = (curr.0 - prev.0, curr.1 - prev.1);
            let d2 = (next.0 - curr.0, next.1 - curr.1);
            let l1 = d1.0.hypot(d1.1);
            let l2 = d2.0.hypot(d2.1);
            let turn = if l1 > 1e-12 && l2 > 1e-12 {
                let cos_a = ((d1.0 * d2.0 + d1.1 * d2.1) / (l1 * l2)).clamp(-1.0, 1.0);
                cos_a.acos()
            } else {
                0.0
            };
            if turn >= corner_threshold_rad {
                spans.push(GpCubicBezierSpan {
                    p0: m_in,
                    c1: lerp2(m_in, curr, 1.0 / 3.0),
                    c2: lerp2(m_in, curr, 2.0 / 3.0),
                    p1: curr,
                });
                spans.push(GpCubicBezierSpan {
                    p0: curr,
                    c1: lerp2(curr, m_out, 1.0 / 3.0),
                    c2: lerp2(curr, m_out, 2.0 / 3.0),
                    p1: m_out,
                });
            } else {
                spans.push(GpCubicBezierSpan {
                    p0: m_in,
                    c1: lerp2(m_in, curr, 2.0 / 3.0),
                    c2: lerp2(m_out, curr, 2.0 / 3.0),
                    p1: m_out,
                });
            }
        }
        if !spans.is_empty() {
            out.push(spans);
        }
    }
    out
}

/// Skeleton thinning centerline tracer (Zhang–Suen thinning + polyline graph
/// extraction). Drops skeleton branches with fewer than `min_length_cells`
/// pixels (clamped to `>= 2`).
pub fn gp_trace_centerline(
    pixels: &[Vec<f32>],
    threshold: f32,
    min_length_cells: usize,
) -> Vec<Vec<(f64, f64)>> {
    if pixels.is_empty() || pixels[0].is_empty() {
        return Vec::new();
    }
    let h = pixels.len();
    let w = pixels.iter().map(|r| r.len()).min().unwrap_or(0);
    if w < 2 || h < 2 {
        return Vec::new();
    }
    let mut fg = vec![vec![false; w]; h];
    for y in 0..h {
        for x in 0..w {
            fg[y][x] = pixels[y][x] > threshold;
        }
    }
    let get = |g: &[Vec<bool>], x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
            false
        } else {
            g[y as usize][x as usize]
        }
    };
    let max_iters = w * h + 16;
    for _ in 0..max_iters {
        let mut changed = false;
        for phase in 0..2 {
            let mut to_clear: Vec<(usize, usize)> = Vec::new();
            for y in 0..h {
                for x in 0..w {
                    if !fg[y][x] {
                        continue;
                    }
                    let (ix, iy) = (x as isize, y as isize);
                    let p2 = get(&fg, ix, iy - 1);
                    let p3 = get(&fg, ix + 1, iy - 1);
                    let p4 = get(&fg, ix + 1, iy);
                    let p5 = get(&fg, ix + 1, iy + 1);
                    let p6 = get(&fg, ix, iy + 1);
                    let p7 = get(&fg, ix - 1, iy + 1);
                    let p8 = get(&fg, ix - 1, iy);
                    let p9 = get(&fg, ix - 1, iy - 1);
                    let ring = [p2, p3, p4, p5, p6, p7, p8, p9];
                    let b_cnt: usize = ring.iter().filter(|&&v| v).count();
                    if !(2..=6).contains(&b_cnt) {
                        continue;
                    }
                    let mut a_cnt = 0usize;
                    for k in 0..8 {
                        if !ring[k] && ring[(k + 1) % 8] {
                            a_cnt += 1;
                        }
                    }
                    if a_cnt != 1 {
                        continue;
                    }
                    let cond = if phase == 0 {
                        !(p2 && p4 && p6) && !(p4 && p6 && p8)
                    } else {
                        !(p2 && p4 && p8) && !(p2 && p6 && p8)
                    };
                    if cond {
                        to_clear.push((x, y));
                    }
                }
            }
            if !to_clear.is_empty() {
                changed = true;
                for (x, y) in to_clear {
                    fg[y][x] = false;
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Build undirected adjacency over remaining skeleton pixels.
    let mut adj: HashMap<(usize, usize), Vec<(usize, usize)>> = HashMap::new();
    for y in 0..h {
        for x in 0..w {
            if !fg[y][x] {
                continue;
            }
            let mut nbrs = Vec::new();
            for (dx, dy) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                if get(&fg, x as isize + dx, y as isize + dy) {
                    nbrs.push(((x as isize + dx) as usize, (y as isize + dy) as usize));
                }
            }
            for (dx, dy) in [(1isize, 1isize), (1, -1), (-1, 1), (-1, -1)] {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if get(&fg, nx, ny)
                    && !get(&fg, x as isize + dx, y as isize)
                    && !get(&fg, x as isize, y as isize + dy)
                {
                    nbrs.push((nx as usize, ny as usize));
                }
            }
            adj.insert((x, y), nbrs);
        }
    }

    let edge_key = |a: (usize, usize), b: (usize, usize)| {
        if a <= b { (a, b) } else { (b, a) }
    };
    let mut used_edges: HashSet<((usize, usize), (usize, usize))> = HashSet::new();
    let mut polylines: Vec<Vec<(f64, f64)>> = Vec::new();
    let min_pts = min_length_cells.max(2);

    let mut nodes: Vec<(usize, usize)> = adj.keys().copied().collect();
    nodes.sort_unstable();

    // Pass 1: trace open chains starting at endpoints/junctions (deg != 2).
    for &start in &nodes {
        if adj[&start].len() == 2 {
            continue;
        }
        for &next in &adj[&start] {
            let ek = edge_key(start, next);
            if used_edges.contains(&ek) {
                continue;
            }
            used_edges.insert(ek);
            let mut chain = vec![start, next];
            let mut prev = start;
            let mut cur = next;
            while adj[&cur].len() == 2 {
                let cand = adj[&cur].iter().copied().find(|&p| p != prev);
                let Some(nxt) = cand else { break };
                let nek = edge_key(cur, nxt);
                if used_edges.contains(&nek) {
                    break;
                }
                used_edges.insert(nek);
                chain.push(nxt);
                prev = cur;
                cur = nxt;
                if cur == start {
                    break;
                }
            }
            if chain.len() >= min_pts {
                let pts: Vec<(f64, f64)> = chain.iter().map(|&(px, py)| (px as f64, py as f64)).collect();
                polylines.push(gp_simplify_polyline_2d(&pts, 0.5, false));
            }
        }
    }

    // Pass 2: trace remaining closed degree-2 skeleton cycles.
    for &start in &nodes {
        for &next in &adj[&start] {
            let ek = edge_key(start, next);
            if used_edges.contains(&ek) {
                continue;
            }
            used_edges.insert(ek);
            let mut chain = vec![start, next];
            let mut prev = start;
            let mut cur = next;
            loop {
                let cand = adj[&cur].iter().copied().find(|&p| p != prev);
                let Some(nxt) = cand else { break };
                let nek = edge_key(cur, nxt);
                if used_edges.contains(&nek) {
                    break;
                }
                used_edges.insert(nek);
                if nxt == start {
                    break;
                }
                chain.push(nxt);
                prev = cur;
                cur = nxt;
            }
            if chain.len() >= min_pts {
                let pts: Vec<(f64, f64)> = chain.iter().map(|&(px, py)| (px as f64, py as f64)).collect();
                polylines.push(gp_simplify_polyline_2d(&pts, 0.5, true));
            }
        }
    }

    polylines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flood_fill_square_boundary_area() {
        // Closed square ring from (0,0) to (2,2); seed inside.
        let ring = [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0), (0.0, 0.0)];
        let loop_pts =
            gp_flood_fill_loop(&[&ring], (1.0, 1.0), 0.05, 0.05).expect("flood region");
        let area = signed_area(&loop_pts).abs();
        assert!((area - 4.0).abs() < 0.6, "boundary area={area} (rasterized, barrier thickens inward)");
        // Seed outside the ring floods the exterior (bigger region).
        let outer = gp_flood_fill_loop(&[&ring], (3.0, 3.0), 0.05, 0.05).expect("outer");
        assert!(signed_area(&outer).abs() > 4.0);
    }

    #[test]
    fn trace_image_finds_blob_contour() {
        // 9x9 image with a bright 3x3 block at rows/cols 3..6.
        let mut px = vec![vec![0.0f32; 9]; 9];
        for y in 3..6 {
            for x in 3..6 {
                px[y][x] = 1.0;
            }
        }
        let loops = gp_trace_image_loops(&px, 0.5, 1.0);
        assert_eq!(loops.len(), 1, "one blob loop: {}", loops.len());
        let area = signed_area(&loops[0]).abs();
        assert!((area - 9.0).abs() < 1.5, "blob area={area}");
        // Empty image -> no loops.
        let empty = vec![vec![0.0f32; 4]; 4];
        assert!(gp_trace_image_loops(&empty, 0.5, 1.0).is_empty());
    }

    #[test]
    fn flood_fill_ex_returns_holes_and_aborts_on_leak() {
        let outer_ring = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0), (0.0, 0.0)];
        let inner_ring = [(1.5, 1.5), (2.5, 1.5), (2.5, 2.5), (1.5, 2.5), (1.5, 1.5)];
        // Seed in the annulus between outer and inner rings.
        let (outer, holes) =
            gp_flood_fill_loop_ex(&[&outer_ring, &inner_ring], (0.5, 0.5), 0.1, 0.1)
                .expect("annulus flood");
        assert!(signed_area(&outer) > 10.0, "outer CCW area: {}", signed_area(&outer));
        assert_eq!(holes.len(), 1, "one island hole inside annulus");
        assert!(signed_area(&holes[0]) < -0.2, "hole CW area: {}", signed_area(&holes[0]));

        // Open stroke with leak reaches bounding-box exterior -> None.
        let open_c = [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)];
        assert!(gp_flood_fill_loop_ex(&[&open_c], (1.0, 1.0), 0.1, 0.05).is_none());
    }

    #[test]
    fn trace_potrace_and_centerline() {
        // 9x9 square block -> Potrace preserves 4 sharp 90-degree corners.
        let mut sq = vec![vec![0.0f32; 9]; 9];
        for y in 3..6 {
            for x in 3..6 {
                sq[y][x] = 1.0;
            }
        }
        let spans = gp_trace_image_potrace(&sq, 0.5, 1.0, 1.0);
        assert_eq!(spans.len(), 1);
        assert!(spans[0].len() >= 4, "potrace spans: {}", spans[0].len());

        // 9x9 horizontal thick stroke (3 rows tall) -> Zhang-Suen centerline at y=4.
        let mut bar = vec![vec![0.0f32; 11]; 9];
        for y in 3..=5 {
            for x in 1..=9 {
                bar[y][x] = 1.0;
            }
        }
        let lines = gp_trace_centerline(&bar, 0.5, 3);
        assert_eq!(lines.len(), 1, "single centerline stroke");
        assert!(lines[0].iter().all(|&(_, y)| (y - 4.0).abs() <= 0.5));
        assert!((lines[0].last().unwrap().0 - lines[0][0].0).abs() >= 4.0);
    }
}
