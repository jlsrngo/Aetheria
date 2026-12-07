//! CPU skeletal skinning, world matrix hierarchy evaluation, and BlendShape morph weights
//! for `.vrm`/`.glb` actors.

use crate::face_atlas::{FaceState, Viseme};
use crate::gltf_model::{GltfPrimitive, LoadedGltfModel};
use crate::mesh::{MeshData, Vertex};
use crate::vrm_extensions::EvaluatedVrmExpressions;
use glam::{Mat4, Quat, Vec3};

pub(crate) fn compute_world_matrices(
    model: &LoadedGltfModel,
    node_t: &[Vec3],
    node_r: &[Quat],
    node_s: &[Vec3],
) -> Vec<Mat4> {
    let n = model.nodes.len();
    let mut mats = vec![Mat4::IDENTITY; n];
    let mut done = vec![false; n];

    fn resolve(
        i: usize,
        model: &LoadedGltfModel,
        nt: &[Vec3],
        nr: &[Quat],
        ns: &[Vec3],
        mats: &mut [Mat4],
        done: &mut [bool],
    ) {
        if done[i] {
            return;
        }
        let local_m = Mat4::from_scale_rotation_translation(ns[i], nr[i], nt[i]);
        if let Some(p) = model.nodes[i].parent {
            if p < model.nodes.len() && p != i {
                resolve(p, model, nt, nr, ns, mats, done);
                mats[i] = mats[p] * local_m;
                done[i] = true;
                return;
            }
        }
        mats[i] = local_m;
        done[i] = true;
    }

    for i in 0..n {
        resolve(i, model, node_t, node_r, node_s, &mut mats, &mut done);
    }
    mats
}

pub(crate) fn morph_weight_for_target(
    name: &str,
    face: &FaceState,
    global_t: f32,
    action_name: &str,
) -> f32 {
    let n = name.trim().to_ascii_lowercase();
    let expr = face.expr.trim().to_ascii_lowercase();
    let mo = face.mouth_open.clamp(0.0, 1.0);
    let is_joy = action_name.eq_ignore_ascii_case("joy_dance");

    if is_joy {
        let jt = global_t % 6.0;
        let smooth_box = |a: f32, b: f32, r: f32| -> f32 {
            let in_w = ((jt - (a - r)) / (2.0 * r)).clamp(0.0, 1.0);
            let out_w = ((b + r - jt) / (2.0 * r)).clamp(0.0, 1.0);
            let s1 = in_w * in_w * (3.0 - 2.0 * in_w);
            let s2 = out_w * out_w * (3.0 - 2.0 * out_w);
            s1 * s2
        };
        let beat3_w = smooth_box(2.15, 3.75, 0.16);
        let beat2_sq = smooth_box(1.35, 1.95, 0.16);
        let eyes_closed = (beat3_w + beat2_sq).clamp(0.0, 1.0);
        let hop_laugh = 0.45 + 0.45 * (global_t * 6.8).sin().abs();

        if n == "eye_v" {
            return beat3_w * 0.95;
        }
        if n == "eye_smile" {
            return beat2_sq * 0.90;
        }
        if n == "face_happy" {
            return beat2_sq * 0.45;
        }
        if n == "eye_open" || n == "eye_brow_up" {
            return (1.0 - eyes_closed) * 0.75;
        }
        if n == "cheek" || n == "cheek_pop" {
            return 0.65 + 0.28 * beat3_w + 0.12 * hop_laugh;
        }
        if n == "lip_a" || n == "mouse_open" {
            return (hop_laugh * (0.75 + 0.25 * beat3_w)).clamp(0.28, 0.94);
        }
        if n == "mouth_wide" || n == "lip_up" {
            return 0.80;
        }
        if n == "look_left" {
            return (global_t * 1.4).sin().max(0.0) * 0.35;
        }
        if n == "look_right" {
            return (-(global_t * 1.4).sin()).max(0.0) * 0.35;
        }
        if n.contains("blink") || n == "eye_close" || n == "fcl_eye_close" {
            return (1.0 - eyes_closed) * face.blink.clamp(0.0, 1.0);
        }
        return 0.0;
    }

    if n == "aa"
        || n == "a"
        || n == "vrc.v_aa"
        || n == "fcl_mth_a"
        || n == "lip_a"
        || n == "mouse_open"
    {
        return if face.viseme == Viseme::A {
            mo.max(0.15)
        } else {
            0.0
        };
    }
    if n == "ih" || n == "i" || n == "vrc.v_ih" || n == "fcl_mth_i" || n == "lip_i" {
        return if face.viseme == Viseme::I {
            mo.max(0.15)
        } else {
            0.0
        };
    }
    if n == "ou" || n == "u" || n == "vrc.v_ou" || n == "fcl_mth_u" || n == "lip_u" {
        return if face.viseme == Viseme::U {
            mo.max(0.15)
        } else {
            0.0
        };
    }
    if n == "ee" || n == "e" || n == "vrc.v_e" || n == "fcl_mth_e" || n == "lip_e" {
        return if face.viseme == Viseme::E {
            mo.max(0.15)
        } else {
            0.0
        };
    }
    if n == "oh" || n == "o" || n == "vrc.v_oh" || n == "fcl_mth_o" || n == "lip_o" {
        return if face.viseme == Viseme::O {
            mo.max(0.15)
        } else {
            0.0
        };
    }
    if n.contains("blink") || n == "eye_close" || n == "fcl_eye_close" {
        return face.blink.clamp(0.0, 1.0);
    }
    if (n.contains("happy") || n.contains("joy") || n.contains("smile") || n == "cheek")
        && (expr == "senang" || expr == "semangat" || expr == "happy")
    {
        return 0.85;
    }
    if (n.contains("angry") || n.contains("anger")) && (expr == "marah" || expr == "angry") {
        return 0.85;
    }
    if (n.contains("sad") || n.contains("sorrow")) && (expr == "sedih" || expr == "sad") {
        return 0.85;
    }
    if n == "look_left" || n == "lookleft" {
        return (-face.look[0].clamp(-1.0, 1.0)).max(0.0);
    }
    if n == "look_right" || n == "lookright" {
        return face.look[0].clamp(-1.0, 1.0).max(0.0);
    }
    if n == "look_up" || n == "lookup" {
        return face.look[1].clamp(-1.0, 1.0).max(0.0);
    }
    if n == "look_down" || n == "lookdown" {
        return (-face.look[1].clamp(-1.0, 1.0)).max(0.0);
    }
    if (n.contains("surprised") || n.contains("shock") || n == "face_surprise")
        && (expr == "kaget" || expr == "surprised")
    {
        return 0.85;
    }
    0.0
}

pub(crate) fn build_skinned_mesh(
    prim: &GltfPrimitive,
    mesh_idx: usize,
    skin_mats: Option<&[Mat4]>,
    foot_joint_mask: Option<&[bool]>,
    node_mat: Mat4,
    face: &FaceState,
    global_t: f32,
    action_name: &str,
    expr_eval: &EvaluatedVrmExpressions,
) -> (MeshData, f32) {
    let vcount = prim.positions.len();
    let has_skin =
        skin_mats.is_some() && prim.joints.len() == vcount && prim.weights.len() == vcount;

    let morph_ws: Vec<f32> = prim
        .morph_targets
        .iter()
        .enumerate()
        .map(|(mi, mt)| {
            let bind_w = expr_eval
                .morph_weights
                .get(&(mesh_idx, mi))
                .copied()
                .unwrap_or(0.0);
            let name_w = morph_weight_for_target(&mt.name, face, global_t, action_name);
            bind_w.max(name_w)
        })
        .collect();

    let mut foot_min_y = f32::INFINITY;
    let mut vertices = Vec::with_capacity(vcount);
    for i in 0..vcount {
        let mut p = Vec3::from_array(prim.positions[i]);
        for (mi, mt) in prim.morph_targets.iter().enumerate() {
            let w = morph_ws[mi];
            if w > 1e-4 {
                p += Vec3::from_array(mt.pos_deltas[i]) * w;
            }
        }
        let n = Vec3::from_array(prim.normals[i]);
        let tan_in = prim
            .tangents
            .get(i)
            .copied()
            .unwrap_or([1.0, 0.0, 0.0, 1.0]);
        let t_in = Vec3::new(tan_in[0], tan_in[1], tan_in[2]);
        let t_w = tan_in[3];

        let mut foot_w = 0.0f32;
        let (final_p, final_n, final_t) = if let Some(mats) = skin_mats.filter(|_| has_skin) {
            let js = prim.joints[i];
            let ws = prim.weights[i];
            let mut sum_p = Vec3::ZERO;
            let mut sum_n = Vec3::ZERO;
            let mut sum_t = Vec3::ZERO;
            let mut w_tot = 0.0f32;
            for k in 0..4 {
                let w = ws[k];
                let ji = js[k] as usize;
                if w > 1e-5 && ji < mats.len() {
                    let m = mats[ji];
                    sum_p += m.transform_point3(p) * w;
                    sum_n += m.transform_vector3(n) * w;
                    sum_t += m.transform_vector3(t_in) * w;
                    w_tot += w;
                    if let Some(mask) = foot_joint_mask {
                        if mask.get(ji).copied().unwrap_or(false) {
                            foot_w += w;
                        }
                    }
                }
            }
            if w_tot > 1e-4 {
                (
                    (sum_p / w_tot),
                    sum_n.normalize_or_zero(),
                    sum_t.normalize_or_zero(),
                )
            } else {
                (
                    node_mat.transform_point3(p),
                    node_mat.transform_vector3(n).normalize_or_zero(),
                    node_mat.transform_vector3(t_in).normalize_or_zero(),
                )
            }
        } else {
            (
                node_mat.transform_point3(p),
                node_mat.transform_vector3(n).normalize_or_zero(),
                node_mat.transform_vector3(t_in).normalize_or_zero(),
            )
        };

        if foot_w > 0.25 && final_p.y.is_finite() && final_p.y < foot_min_y {
            foot_min_y = final_p.y;
        }
        let nn = if final_n.length_squared() > 1e-6 {
            final_n
        } else {
            Vec3::Y
        };
        let tt = (final_t - nn * nn.dot(final_t)).normalize_or_zero();
        let tangent = if tt.length_squared() > 1e-6 {
            [tt.x, tt.y, tt.z, if t_w < 0.0 { -1.0 } else { 1.0 }]
        } else {
            [1.0, 0.0, 0.0, 1.0]
        };
        vertices.push(Vertex {
            pos: final_p.to_array(),
            normal: nn.to_array(),
            smooth_normal: nn.to_array(),
            uv: prim.uvs[i],
            tangent,
        });
    }

    let mut mesh = MeshData {
        vertices,
        indices: prim.indices.clone(),
    };
    mesh.compute_welded_smooth_normals();
    (mesh, foot_min_y)
}

/// Computes world-space joint matrices (`BoneId -> Mat4`) for a normalized VRM/glTF model so 3D
/// accessories (`PartSetSpec`) anchor directly to VRM humanoid joints within <= 1 cm (Prompt 20 M2 G4).
pub fn compute_vrm_humanoid_joint_matrices(
    model: &LoadedGltfModel,
    node_t: &[Vec3],
    node_r: &[Quat],
    node_s: &[Vec3],
    world_pos: Vec3,
    yaw_deg: f32,
    scale: f32,
) -> std::collections::HashMap<crate::skeleton::BoneId, Mat4> {
    let local_mats = compute_world_matrices(model, node_t, node_r, node_s);
    let norm_s = (1.65 * scale) / model.rest_height_m.max(0.1);
    let root_m = Mat4::from_translation(world_pos + Vec3::new(0.0, 0.003, 0.0))
        * Mat4::from_rotation_y(yaw_deg.to_radians())
        * Mat4::from_scale(Vec3::splat(norm_s))
        * Mat4::from_translation(Vec3::new(0.0, -model.min_y, 0.0));
    let mut out = std::collections::HashMap::with_capacity(model.humanoid_map.len());
    for (&bid, &ni) in &model.humanoid_map {
        if let Some(&m) = local_mats.get(ni) {
            let rest_inv = model
                .rest_world_rots
                .get(ni)
                .copied()
                .unwrap_or(Quat::IDENTITY)
                .inverse();
            out.insert(bid, root_m * m * Mat4::from_quat(rest_inv));
        }
    }
    out
}

/// Counts triangles whose geometric winding normal (`(p1-p0) x (p2-p0)`) opposes the average vertex
/// normal (`dot < 0.0`), used by G5 winding/inversion checks (Prompt 20 M0.3).
pub fn count_inverted_triangles(mesh: &MeshData) -> usize {
    let mut inverted = 0usize;
    for tri in mesh.indices.chunks_exact(3) {
        let (Some(v0), Some(v1), Some(v2)) = (
            mesh.vertices.get(tri[0] as usize),
            mesh.vertices.get(tri[1] as usize),
            mesh.vertices.get(tri[2] as usize),
        ) else {
            continue;
        };
        let p0 = Vec3::from_array(v0.pos);
        let p1 = Vec3::from_array(v1.pos);
        let p2 = Vec3::from_array(v2.pos);
        let face_n = (p1 - p0).cross(p2 - p0);
        if face_n.length_squared() < 1e-12 {
            continue;
        }
        let avg_n =
            Vec3::from_array(v0.normal) + Vec3::from_array(v1.normal) + Vec3::from_array(v2.normal);
        if avg_n.length_squared() > 1e-12 && face_n.dot(avg_n) < 0.0 {
            inverted += 1;
        }
    }
    inverted
}

/// Counts inverted triangles across all single-sided rest-pose primitives in a `LoadedGltfModel`.
pub fn count_model_inverted_triangles(model: &LoadedGltfModel) -> usize {
    let mut total = 0usize;
    for mesh_def in &model.meshes {
        for prim in &mesh_def.primitives {
            if prim.double_sided {
                continue;
            }
            for tri in prim.indices.chunks_exact(3) {
                let (Some(&p0), Some(&p1), Some(&p2)) = (
                    prim.positions.get(tri[0] as usize),
                    prim.positions.get(tri[1] as usize),
                    prim.positions.get(tri[2] as usize),
                ) else {
                    continue;
                };
                let (Some(&n0), Some(&n1), Some(&n2)) = (
                    prim.normals.get(tri[0] as usize),
                    prim.normals.get(tri[1] as usize),
                    prim.normals.get(tri[2] as usize),
                ) else {
                    continue;
                };
                let face_n = (Vec3::from_array(p1) - Vec3::from_array(p0))
                    .cross(Vec3::from_array(p2) - Vec3::from_array(p0));
                if face_n.length_squared() < 1e-12 {
                    continue;
                }
                let avg_n = Vec3::from_array(n0) + Vec3::from_array(n1) + Vec3::from_array(n2);
                if avg_n.length_squared() > 1e-12 && face_n.dot(avg_n) < 0.0 {
                    total += 1;
                }
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverted_triangle_counter_detects_flipped_winding() {
        let ccw = MeshData {
            vertices: vec![
                Vertex {
                    pos: [0.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    smooth_normal: [0.0, 0.0, 1.0],
                    uv: [0.0, 0.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                },
                Vertex {
                    pos: [1.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    smooth_normal: [0.0, 0.0, 1.0],
                    uv: [1.0, 0.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                },
                Vertex {
                    pos: [0.0, 1.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    smooth_normal: [0.0, 0.0, 1.0],
                    uv: [0.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                },
            ],
            indices: vec![0, 1, 2],
        };
        assert_eq!(count_inverted_triangles(&ccw), 0);

        let cw = MeshData {
            vertices: ccw.vertices.clone(),
            indices: vec![0, 2, 1],
        };
        assert_eq!(count_inverted_triangles(&cw), 1);
    }
}
