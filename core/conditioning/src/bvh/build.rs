//! Parallel binned-SAH build: partition, leaf packing, and BVH4 collapse.
use crate::math::{Aabb, Vec3};

use super::codec::encode_leaf;
use super::types::{BinNode, BuildTri, Bvh4Node, TriHot, TriPacket4};

#[inline(always)]
pub(crate) fn shares_vertex(t1: [usize; 3], t2: [usize; 3]) -> bool {
    t1[0] == t2[0]
        || t1[0] == t2[1]
        || t1[0] == t2[2]
        || t1[1] == t2[0]
        || t1[1] == t2[1]
        || t1[1] == t2[2]
        || t1[2] == t2[0]
        || t1[2] == t2[1]
        || t1[2] == t2[2]
}

#[inline(always)]
pub(crate) fn aabb_f32_overlaps(
    amin: [f32; 3],
    amax: [f32; 3],
    bmin: [f32; 3],
    bmax: [f32; 3],
) -> bool {
    amin[0] <= bmax[0]
        && amax[0] >= bmin[0]
        && amin[1] <= bmax[1]
        && amax[1] >= bmin[1]
        && amin[2] <= bmax[2]
        && amax[2] >= bmin[2]
}

pub(crate) fn pack_leaf_packets(
    tri_hot: &[TriHot],
    shift: Vec3,
    start: usize,
    count: usize,
    packets: &mut Vec<TriPacket4>,
) -> (usize, usize) {
    let pkt_start = packets.len();
    let mut off = 0usize;
    while off < count {
        let len = (count - off).min(4);
        let mut pkt = TriPacket4 {
            v0x: [0.0; 4],
            v0y: [0.0; 4],
            v0z: [0.0; 4],
            e1x: [0.0; 4],
            e1y: [0.0; 4],
            e1z: [0.0; 4],
            e2x: [0.0; 4],
            e2y: [0.0; 4],
            e2z: [0.0; 4],
            tri_start: (start + off) as u32,
            lane_count: len as u8,
        };
        for lane in 0..len {
            let t = &tri_hot[start + off + lane];
            let v0 = t.v0 - shift;
            let e1 = t.v1 - t.v0;
            let e2 = t.v2 - t.v0;
            pkt.v0x[lane] = v0.x as f32;
            pkt.v0y[lane] = v0.y as f32;
            pkt.v0z[lane] = v0.z as f32;
            pkt.e1x[lane] = e1.x as f32;
            pkt.e1y[lane] = e1.y as f32;
            pkt.e1z[lane] = e1.z as f32;
            pkt.e2x[lane] = e2.x as f32;
            pkt.e2y[lane] = e2.y as f32;
            pkt.e2z[lane] = e2.z as f32;
        }
        packets.push(pkt);
        off += len;
    }
    (pkt_start, packets.len() - pkt_start)
}

/// Top-down collapse of a binary SAH BVH into a 4-wide `Bvh4Node` tree (Embree largest-area split).
pub(crate) fn collapse_to_bvh4(
    bin_nodes: &[BinNode],
    bin_idx: usize,
    tri_hot: &[TriHot],
    shift: Vec3,
    nodes4: &mut Vec<Bvh4Node>,
    packets: &mut Vec<TriPacket4>,
    leaf_overflow: &mut Vec<(u32, u32)>,
) -> usize {
    let my_idx = nodes4.len();
    nodes4.push(Bvh4Node::empty());

    let root_bn = &bin_nodes[bin_idx];
    let mut slots = [0usize; 4];
    slots[0] = root_bn.left();
    slots[1] = root_bn.right();
    let mut n_slots = 2usize;

    while n_slots < 4 {
        let mut best_slot = None;
        let mut best_area = -1.0f32;
        for s in 0..n_slots {
            let bn = &bin_nodes[slots[s]];
            if !bn.is_leaf() {
                let area = bn.half_area();
                if area > best_area {
                    best_area = area;
                    best_slot = Some(s);
                }
            }
        }
        let Some(s) = best_slot else { break };
        let bn = &bin_nodes[slots[s]];
        slots[s] = bn.left();
        slots[n_slots] = bn.right();
        n_slots += 1;
    }

    let mut node4 = Bvh4Node::empty();
    node4.valid_mask = (1u32 << n_slots) - 1;
    for i in 0..n_slots {
        let c_idx = slots[i];
        let bn = &bin_nodes[c_idx];
        node4.min_x[i] = bn.min[0];
        node4.max_x[i] = bn.max[0];
        node4.min_y[i] = bn.min[1];
        node4.max_y[i] = bn.max[1];
        node4.min_z[i] = bn.min[2];
        node4.max_z[i] = bn.max[2];
        if bn.is_leaf() {
            let (pkt_s, pkt_c) = pack_leaf_packets(tri_hot, shift, bn.start(), bn.count(), packets);
            node4.children[i] = encode_leaf(pkt_s, pkt_c, leaf_overflow);
        } else {
            let child4 = collapse_to_bvh4(
                bin_nodes,
                c_idx,
                tri_hot,
                shift,
                nodes4,
                packets,
                leaf_overflow,
            );
            node4.children[i] = child4 as u32;
        }
    }
    nodes4[my_idx] = node4;
    my_idx
}

#[inline]
fn aabb_half_area(bb: &Aabb) -> f64 {
    if !bb.is_valid() {
        return 0.0;
    }
    let s = bb.size();
    s.x * s.y + s.y * s.z + s.z * s.x
}

pub(crate) fn build_node_par(
    tris: &mut [BuildTri],
    nodes: &mut Vec<BinNode>,
    shift: Vec3,
    start: usize,
    end: usize,
    depth: usize,
) -> usize {
    let mut bb = Aabb::empty();
    let mut cbb = Aabb::empty();
    for t in &tris[start..end] {
        bb.expand(t.aabb.min);
        bb.expand(t.aabb.max);
        cbb.expand(t.centroid);
    }
    let idx = nodes.len();
    let count = end - start;
    if count <= 4 {
        nodes.push(BinNode::leaf(&bb, shift, start, count));
        return idx;
    }

    let mid = partition_sah(tris, start, end, &cbb);

    #[cfg(not(target_arch = "wasm32"))]
    if depth < 3 && count >= 2048 && mid > start && mid < end {
        let (left_slice, right_slice) = tris[start..end].split_at_mut(mid - start);
        let (mut l_nodes, mut r_nodes) = std::thread::scope(|s| {
            let hl = s.spawn(|| {
                let mut ln = Vec::with_capacity(left_slice.len() * 2);
                build_node_local(
                    left_slice,
                    &mut ln,
                    shift,
                    0,
                    left_slice.len(),
                    start,
                    depth + 1,
                );
                ln
            });
            let hr = s.spawn(|| {
                let mut rn = Vec::with_capacity(right_slice.len() * 2);
                build_node_local(
                    right_slice,
                    &mut rn,
                    shift,
                    0,
                    right_slice.len(),
                    mid,
                    depth + 1,
                );
                rn
            });
            (hl.join().unwrap(), hr.join().unwrap())
        });
        let left_base = idx + 1;
        let right_base = left_base + l_nodes.len();
        for n in &mut l_nodes {
            if !n.is_leaf() {
                n.a += left_base as u32;
                n.b += left_base as u32;
            }
        }
        for n in &mut r_nodes {
            if !n.is_leaf() {
                n.a += right_base as u32;
                n.b += right_base as u32;
            }
        }
        nodes.push(BinNode::internal(&bb, shift, left_base, right_base));
        nodes.extend_from_slice(&l_nodes);
        nodes.extend_from_slice(&r_nodes);
        return idx;
    }

    nodes.push(BinNode::internal(&bb, shift, 0, 0));
    let left = build_node_par(tris, nodes, shift, start, mid, depth + 1);
    let right = build_node_par(tris, nodes, shift, mid, end, depth + 1);
    nodes[idx].a = left as u32;
    nodes[idx].b = right as u32;
    idx
}

#[cfg(not(target_arch = "wasm32"))]
fn build_node_local(
    tris: &mut [BuildTri],
    nodes: &mut Vec<BinNode>,
    shift: Vec3,
    start: usize,
    end: usize,
    global_offset: usize,
    depth: usize,
) -> usize {
    let mut bb = Aabb::empty();
    let mut cbb = Aabb::empty();
    for t in &tris[start..end] {
        bb.expand(t.aabb.min);
        bb.expand(t.aabb.max);
        cbb.expand(t.centroid);
    }
    let idx = nodes.len();
    let count = end - start;
    if count <= 4 {
        nodes.push(BinNode::leaf(&bb, shift, global_offset + start, count));
        return idx;
    }
    let mid = partition_sah(tris, start, end, &cbb);
    if depth < 3 && count >= 2048 && mid > start && mid < end {
        let (left_slice, right_slice) = tris[start..end].split_at_mut(mid - start);
        let (mut l_nodes, mut r_nodes) = std::thread::scope(|s| {
            let hl = s.spawn(|| {
                let mut ln = Vec::with_capacity(left_slice.len() * 2);
                build_node_local(
                    left_slice,
                    &mut ln,
                    shift,
                    0,
                    left_slice.len(),
                    global_offset + start,
                    depth + 1,
                );
                ln
            });
            let hr = s.spawn(|| {
                let mut rn = Vec::with_capacity(right_slice.len() * 2);
                build_node_local(
                    right_slice,
                    &mut rn,
                    shift,
                    0,
                    right_slice.len(),
                    global_offset + mid,
                    depth + 1,
                );
                rn
            });
            (hl.join().unwrap(), hr.join().unwrap())
        });
        let left_base = idx + 1;
        let right_base = left_base + l_nodes.len();
        for n in &mut l_nodes {
            if !n.is_leaf() {
                n.a += left_base as u32;
                n.b += left_base as u32;
            }
        }
        for n in &mut r_nodes {
            if !n.is_leaf() {
                n.a += right_base as u32;
                n.b += right_base as u32;
            }
        }
        nodes.push(BinNode::internal(&bb, shift, left_base, right_base));
        nodes.extend_from_slice(&l_nodes);
        nodes.extend_from_slice(&r_nodes);
        return idx;
    }
    nodes.push(BinNode::internal(&bb, shift, 0, 0));
    let left = build_node_local(tris, nodes, shift, start, mid, global_offset, depth + 1);
    let right = build_node_local(tris, nodes, shift, mid, end, global_offset, depth + 1);
    nodes[idx].a = left as u32;
    nodes[idx].b = right as u32;
    idx
}

fn partition_sah(tris: &mut [BuildTri], start: usize, end: usize, cbb: &Aabb) -> usize {
    let count = end - start;
    const BINS: usize = 8;
    let csize = cbb.size();
    let mut best_cost = f64::INFINITY;
    let mut best_axis = 0usize;
    let mut best_split_pos = 0.0_f64;

    for axis in 0..3 {
        let span = csize.get(axis);
        if span < 1e-9 {
            continue;
        }
        let lo = cbb.min.get(axis);
        let scale = BINS as f64 / span;
        let mut bin_bb = [Aabb::empty(); BINS];
        let mut bin_cnt = [0usize; BINS];

        for t in &tris[start..end] {
            let b = (((t.centroid.get(axis) - lo) * scale) as usize).min(BINS - 1);
            bin_cnt[b] += 1;
            bin_bb[b].expand(t.aabb.min);
            bin_bb[b].expand(t.aabb.max);
        }

        let mut left_area = [0.0_f64; BINS - 1];
        let mut left_cnt = [0usize; BINS - 1];
        let mut cur_bb = Aabb::empty();
        let mut cur_c = 0usize;
        for i in 0..(BINS - 1) {
            if bin_cnt[i] > 0 {
                cur_bb.expand(bin_bb[i].min);
                cur_bb.expand(bin_bb[i].max);
                cur_c += bin_cnt[i];
            }
            left_area[i] = aabb_half_area(&cur_bb);
            left_cnt[i] = cur_c;
        }

        let mut cur_r_bb = Aabb::empty();
        let mut cur_rc = 0usize;
        for i in (1..BINS).rev() {
            if bin_cnt[i] > 0 {
                cur_r_bb.expand(bin_bb[i].min);
                cur_r_bb.expand(bin_bb[i].max);
                cur_rc += bin_cnt[i];
            }
            let lc = left_cnt[i - 1];
            if lc > 0 && cur_rc > 0 {
                let cost = lc as f64 * left_area[i - 1] + cur_rc as f64 * aabb_half_area(&cur_r_bb);
                if cost < best_cost {
                    best_cost = cost;
                    best_axis = axis;
                    best_split_pos = lo + (i as f64) * (span / BINS as f64);
                }
            }
        }
    }

    let mut mid = start;
    if best_cost.is_finite() {
        let mut i = start;
        let mut j = end;
        while i < j {
            if tris[i].centroid.get(best_axis) < best_split_pos {
                i += 1;
            } else {
                j -= 1;
                tris.swap(i, j);
            }
        }
        mid = i;
    }
    if mid == start || mid == end {
        let axis = if csize.x >= csize.y && csize.x >= csize.z {
            0
        } else if csize.y >= csize.z {
            1
        } else {
            2
        };
        mid = start + count / 2;
        tris[start..end].select_nth_unstable_by(count / 2, |a, b| {
            a.centroid
                .get(axis)
                .partial_cmp(&b.centroid.get(axis))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    mid
}

#[inline]
pub(crate) fn ray_tri(
    orig: Vec3,
    dir: Vec3,
    v0: Vec3,
    v1: Vec3,
    v2: Vec3,
    t_min: f64,
    t_max: f64,
) -> Option<(f64, f64, f64)> {
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let h = dir.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-12 {
        return None;
    }
    let f = 1.0 / a;
    let s = orig - v0;
    let u = f * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = f * dir.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * e2.dot(q);
    if t >= t_min && t <= t_max {
        Some((t, u, v))
    } else {
        None
    }
}
