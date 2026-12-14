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

fn stitch_directed(edges: &[(i64, i64, i64, i64)]) -> Vec<Vec<(f64, f64)>> {
    // Edges over integer grid; stitch by endpoints.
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
        let mut cur = s;
        let mut ring: Vec<(f64, f64)> = Vec::new();
        loop {
            if used[cur] {
                break;
            }
            used[cur] = true;
            ring.push((edges[cur].0 as f64, edges[cur].1 as f64));
            let end = (edges[cur].2, edges[cur].3);
            match by_start.get(&end).and_then(|v| v.iter().copied().find(|&i| !used[i])) {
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
    loops.into_iter().next()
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
}
