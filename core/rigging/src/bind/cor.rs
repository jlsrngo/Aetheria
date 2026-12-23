use crate::core::{DeformMode, Quat, SkinnedMesh, Transform, Vec3};
use std::collections::{HashMap, HashSet, VecDeque};

const COR_SIGMA_SQ: f64 = 0.1 * 0.1;

#[inline]
pub fn weight_similarity(
    jp: &[u16; 4],
    wp: &[f32; 4],
    jv: &[u16; 4],
    wv: &[f32; 4],
) -> f64 {
    let mut shared: [(f64, f64); 4] = [(0.0, 0.0); 4];
    let mut n_shared = 0usize;
    for a in 0..4 {
        let wpa = wp[a] as f64;
        if wpa <= 1e-6 {
            continue;
        }
        let bone = jp[a];
        for b in 0..4 {
            if jv[b] == bone && wv[b] > 1e-6 {
                shared[n_shared] = (wpa, wv[b] as f64);
                n_shared += 1;
                break;
            }
        }
    }
    if n_shared < 2 {
        return 0.0;
    }

    let mut sum = 0.0f64;
    for j in 0..n_shared {
        let (wpj, wvj) = shared[j];
        for k in (j + 1)..n_shared {
            let (wpk, wvk) = shared[k];
            let diff = wpj * wvk - wpk * wvj;
            let term = wpj * wpk * wvj * wvk * (-(diff * diff) / COR_SIGMA_SQ).exp();
            sum += 2.0 * term;
        }
    }
    sum
}

pub fn compute_cor_centers(skinned: &SkinnedMesh) -> Vec<Vec3> {
    let mesh = &skinned.mesh;
    let n_verts = mesh.positions.len();
    let n_tris = mesh.indices.len();
    if n_verts == 0 || n_tris == 0 {
        return Vec::new();
    }

    let mut tri_centroids = Vec::with_capacity(n_tris);
    let mut tri_areas = Vec::with_capacity(n_tris);
    let mut tri_joints: Vec<[u16; 4]> = Vec::with_capacity(n_tris);
    let mut tri_weights: Vec<[f32; 4]> = Vec::with_capacity(n_tris);

    let mut vert_tris: Vec<Vec<usize>> = vec![Vec::new(); n_verts];

    for (ti, &[i0, i1, i2]) in mesh.indices.iter().enumerate() {
        let a = mesh.positions[i0 as usize];
        let b = mesh.positions[i1 as usize];
        let c = mesh.positions[i2 as usize];
        tri_centroids.push((a + b + c) * (1.0 / 3.0));
        tri_areas.push(0.5 * (b - a).cross(c - a).length());
        vert_tris[i0 as usize].push(ti);
        vert_tris[i1 as usize].push(ti);
        vert_tris[i2 as usize].push(ti);

        let mut accum: Vec<(u16, f32)> = Vec::with_capacity(12);
        for &vi in &[i0 as usize, i1 as usize, i2 as usize] {
            for k in 0..4 {
                let w = skinned.weights[vi][k];
                if w <= 1e-6 {
                    continue;
                }
                let j = skinned.joints[vi][k];
                if let Some(slot) = accum.iter_mut().find(|(bj, _)| *bj == j) {
                    slot.1 += w / 3.0;
                } else {
                    accum.push((j, w / 3.0));
                }
            }
        }
        accum.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut tj = [0u16; 4];
        let mut tw = [0.0f32; 4];
        let mut s = 0.0f32;
        for (k, &(bj, bw)) in accum.iter().take(4).enumerate() {
            tj[k] = bj;
            tw[k] = bw;
            s += bw;
        }
        if s > 1e-6 {
            for w in &mut tw {
                *w /= s;
            }
        }
        tri_joints.push(tj);
        tri_weights.push(tw);
    }

    let mut edge_to_tris: HashMap<(u32, u32), Vec<usize>> = HashMap::with_capacity(n_tris * 3);
    for (ti, &[a, b, c]) in mesh.indices.iter().enumerate() {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let key = if u < v { (u, v) } else { (v, u) };
            edge_to_tris.entry(key).or_default().push(ti);
        }
    }
    let mut tri_adj: Vec<Vec<usize>> = vec![Vec::new(); n_tris];
    for list in edge_to_tris.values() {
        for &t1 in list {
            for &t2 in list {
                if t1 != t2 && !tri_adj[t1].contains(&t2) {
                    tri_adj[t1].push(t2);
                }
            }
        }
    }

    let mut centers = Vec::with_capacity(n_verts);
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();

    for vi in 0..n_verts {
        let jp = &skinned.joints[vi];
        let wp = &skinned.weights[vi];
        if wp[0] >= 0.999 || wp[1] <= 1e-4 {
            centers.push(mesh.positions[vi]);
            continue;
        }

        visited.clear();
        queue.clear();
        for &seed_t in &vert_tris[vi] {
            if visited.insert(seed_t) {
                queue.push_back(seed_t);
            }
        }

        let mut num = Vec3::ZERO;
        let mut den = 0.0f64;

        while let Some(ti) = queue.pop_front() {
            let sim = weight_similarity(jp, wp, &tri_joints[ti], &tri_weights[ti]);
            if sim > 1e-5 {
                let w_tri = sim * tri_areas[ti];
                num += tri_centroids[ti] * w_tri;
                den += w_tri;
                if sim > 1e-4 && visited.len() < 256 {
                    for &nb in &tri_adj[ti] {
                        if visited.insert(nb) {
                            queue.push_back(nb);
                        }
                    }
                }
            }
        }

        if den > 1e-12 {
            centers.push(num / den);
        } else {
            centers.push(mesh.positions[vi]);
        }
    }

    centers
}

fn skin_matrices(skinned: &SkinnedMesh, bone_world_tfs: &[Transform]) -> Vec<Transform> {
    skinned
        .joint_links
        .iter()
        .zip(skinned.inverse_bind_transforms.iter())
        .map(|(&lid, ibm)| {
            let bw = bone_world_tfs.get(lid.0).copied().unwrap_or(Transform::IDENTITY);
            bw.compose(ibm)
        })
        .collect()
}

pub fn deform_lbs(skinned: &SkinnedMesh, bone_world_tfs: &[Transform]) -> Vec<Vec3> {
    let mats = skin_matrices(skinned, bone_world_tfs);
    deform_points_lbs(&skinned.mesh.positions, &skinned.joints, &skinned.weights, &mats)
}

pub fn deform_points_lbs(
    points: &[Vec3],
    joints: &[[u16; 4]],
    weights: &[[f32; 4]],
    skin_mats: &[Transform],
) -> Vec<Vec3> {
    points
        .iter()
        .enumerate()
        .map(|(vi, &p)| {
            let mut acc = Vec3::ZERO;
            let mut wsum = 0.0f64;
            if let (Some(jrow), Some(wrow)) = (joints.get(vi), weights.get(vi)) {
                for k in 0..4 {
                    let w = wrow[k] as f64;
                    if w > 0.0 {
                        if let Some(m) = skin_mats.get(jrow[k] as usize) {
                            acc += m.transform_point(p) * w;
                            wsum += w;
                        }
                    }
                }
            }
            if wsum > 1e-12 {
                if (wsum - 1.0).abs() > 1e-9 {
                    acc * (1.0 / wsum)
                } else {
                    acc
                }
            } else {
                p
            }
        })
        .collect()
}

pub fn deform_dqs(skinned: &SkinnedMesh, bone_world_tfs: &[Transform]) -> Vec<Vec3> {
    let mats = skin_matrices(skinned, bone_world_tfs);
    let dqs: Vec<(Quat, Quat)> = mats
        .iter()
        .map(|tf| {
            let qr = tf.rot.normalize();
            let tq = Quat::from_xyzw(tf.pos.x, tf.pos.y, tf.pos.z, 0.0);
            let qd = tq.mul(qr);
            let qd = Quat::from_xyzw(0.5 * qd.x, 0.5 * qd.y, 0.5 * qd.z, 0.5 * qd.w);
            (qr, qd)
        })
        .collect();

    let n = skinned.mesh.positions.len();
    let mut out = Vec::with_capacity(n);
    for vi in 0..n {
        let p = skinned.mesh.positions[vi];
        let mut br = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
        let mut bd = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
        let ref_q = dqs[skinned.joints[vi][0] as usize].0;
        for k in 0..4 {
            let w = skinned.weights[vi][k] as f64;
            if w <= 0.0 {
                continue;
            }
            let (qr, qd) = dqs[skinned.joints[vi][k] as usize];
            let s = if qr.dot(ref_q) < 0.0 { -w } else { w };
            br.x += s * qr.x;
            br.y += s * qr.y;
            br.z += s * qr.z;
            br.w += s * qr.w;
            bd.x += s * qd.x;
            bd.y += s * qd.y;
            bd.z += s * qd.z;
            bd.w += s * qd.w;
        }
        let norm = br.norm().max(1e-12);
        let qr = Quat::from_xyzw(br.x / norm, br.y / norm, br.z / norm, br.w / norm);
        let qd = Quat::from_xyzw(bd.x / norm, bd.y / norm, bd.z / norm, bd.w / norm);
        let tq = qd.mul(qr.conjugate());
        let t = Vec3::new(2.0 * tq.x, 2.0 * tq.y, 2.0 * tq.z);
        out.push(qr.rotate_vec3(p) + t);
    }
    out
}

pub fn deform_cor(skinned: &SkinnedMesh, bone_world_tfs: &[Transform]) -> Vec<Vec3> {
    let mats = skin_matrices(skinned, bone_world_tfs);
    let n = skinned.mesh.positions.len();
    let centers = skinned.cor_centers.as_deref();
    let mut out = Vec::with_capacity(n);

    for vi in 0..n {
        let p = skinned.mesh.positions[vi];
        let p_star = centers.and_then(|c| c.get(vi).copied()).unwrap_or(p);

        let ref_q = mats[skinned.joints[vi][0] as usize].rot.normalize();
        let mut q_acc = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
        let mut p_star_lbs = Vec3::ZERO;

        for k in 0..4 {
            let w = skinned.weights[vi][k] as f64;
            if w <= 0.0 {
                continue;
            }
            let m = &mats[skinned.joints[vi][k] as usize];
            let qj = m.rot.normalize();
            let sign = if qj.dot(ref_q) < 0.0 { -1.0 } else { 1.0 };
            q_acc.x += w * sign * qj.x;
            q_acc.y += w * sign * qj.y;
            q_acc.z += w * sign * qj.z;
            q_acc.w += w * sign * qj.w;

            p_star_lbs += m.transform_point(p_star) * w;
        }
        let q_p = q_acc.normalize();
        let t_i = p_star_lbs - q_p.rotate_vec3(p_star);
        out.push(q_p.rotate_vec3(p) + t_i);
    }
    out
}

pub fn deform_skinned_mesh(skinned: &SkinnedMesh, bone_world_tfs: &[Transform]) -> Vec<Vec3> {
    match skinned.deform_mode {
        DeformMode::Cor => deform_cor(skinned, bone_world_tfs),
        DeformMode::Dqs => deform_dqs(skinned, bone_world_tfs),
        DeformMode::Lbs => deform_lbs(skinned, bone_world_tfs),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deform_points_lbs_blends_and_passes_unweighted_through() {
        let bones = [
            Transform::from_pos(Vec3::new(1.0, 0.0, 0.0)),
            Transform::from_pos(Vec3::new(2.0, 0.0, 0.0)),
        ];
        let pts = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0)];
        let joints = vec![[0u16, 1, 0, 0], [0, 0, 0, 0]];
        let weights = vec![[0.5f32, 0.5, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0]];
        let out = deform_points_lbs(&pts, &joints, &weights, &bones);
        assert!((out[0].x - 1.5).abs() < 1e-9, "blend x={}", out[0].x);
        assert_eq!(out[1], pts[1], "unweighted point passes through");
    }
}
