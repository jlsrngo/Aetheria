//! 2.5D Mesh Dual Quaternion Skinning (DQS) for flexible PNG artwork attached to Mannequin bones.
//!
//! DQS core math (conversion, antipodal hemisphere check, weighted accumulation, normalization,
//! and vertex/normal transform) is adapted algorithmically from Blender (`GPL-2.0-or-later`):
//! - `source/blender/blenkernel/intern/armature_deform.cc` (`BoneDeformDualQuaternionMixer`)
//! - `source/blender/blenlib/intern/math_rotation_c.cc` (`mat4_to_dquat`, `add_weighted_dq_dq`, `mul_v3m3_dq`)
//!
//! Unlike Linear Blend Skinning (LBS), DQS preserves volume when 2.5D sleeves, limbs, or torsos bend
//! 90 degrees+ at elbows, knees, or waists without collapsing inward ("candy-wrapper" artifact).

use crate::mesh::{MeshData, Vertex};
use crate::skeleton::{BoneId, SkeletonPose, WorldSkeleton};
use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

fn default_clip_space() -> String {
    "uv".to_string()
}

/// Convex polygon clipping mask applied geometrically to a 2.5D part mesh (`Sutherland-Hodgman`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutoutClipPolygonSpec {
    pub vertices: Vec<[f32; 2]>,
    #[serde(default = "default_clip_space")]
    pub space: String,
    /// When true, subtracts the convex polygon (inverse cutout/hole punch) via disjoint half-space partitioning.
    #[serde(default)]
    pub inverted: bool,
}

pub const MAX_INFLUENCES: usize = 4;
const NEAR_FLOOR: f32 = 0.015;
const FAINT_WEIGHT: f32 = 0.01;

#[derive(Debug, Clone, Copy)]
pub struct BoneInfluence {
    pub bone_idx: usize,
    pub weight: f32,
}

/// Rigid-transform Dual Quaternion (`rot + epsilon * dual`), matching Blender's `DualQuat`
/// layout for volume-preserving bone blending.
#[derive(Debug, Clone, Copy)]
pub struct DualQuat {
    /// Non-dual rotation quaternion.
    pub rot: Quat,
    /// Dual translation quaternion in `[w, x, y, z]` order.
    pub dual: [f32; 4],
}

impl DualQuat {
    /// Zero accumulator matching Blender's zero-initialized mixer prior to bone accumulation.
    pub const ZERO: Self = Self {
        rot: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
        dual: [0.0; 4],
    };

    /// Constructs a unit dual quaternion from a rigid transform (`rot`, `translation`).
    pub fn from_rot_translation(rot: Quat, t: Vec3) -> Self {
        let q = rot.normalize();
        // q_dual = 0.5 * (0, t) * q (matching `math_rotation_c.cc` lines 2055-2058)
        let dual = [
            -0.5 * (t.x * q.x + t.y * q.y + t.z * q.z),
            0.5 * (t.x * q.w + t.y * q.z - t.z * q.y),
            0.5 * (-t.x * q.z + t.y * q.w + t.z * q.x),
            0.5 * (t.x * q.y - t.y * q.x + t.z * q.w),
        ];
        Self { rot: q, dual }
    }

    /// Constructs a rigid dual quaternion from a bone skinning transform `M = T_posed * T_rest^-1`.
    pub fn from_rigid_mat4(m: Mat4) -> Self {
        let (_, rot, trans) = m.to_scale_rotation_translation();
        Self::from_rot_translation(rot, trans)
    }

    /// Accumulates `weight * other` using Blender's antipodal hemisphere sign check
    /// (`dot(acc.rot, other.rot) < 0` -> flip sign) so vertices take the shortest rotation arc.
    pub fn add_weighted(&mut self, other: &Self, weight: f32) {
        let w = if self.rot.dot(other.rot) < 0.0 {
            -weight
        } else {
            weight
        };
        self.rot = Quat::from_xyzw(
            self.rot.x + w * other.rot.x,
            self.rot.y + w * other.rot.y,
            self.rot.z + w * other.rot.z,
            self.rot.w + w * other.rot.w,
        );
        for i in 0..4 {
            self.dual[i] += w * other.dual[i];
        }
    }

    /// Scales accumulated components by `1 / total_weight` prior to vertex transformation.
    pub fn normalize_by(&mut self, total_weight: f32) {
        let inv = if total_weight.abs() > 1e-8 {
            1.0 / total_weight
        } else {
            1.0
        };
        self.rot = Quat::from_xyzw(
            self.rot.x * inv,
            self.rot.y * inv,
            self.rot.z * inv,
            self.rot.w * inv,
        );
        for d in &mut self.dual {
            *d *= inv;
        }
    }

    /// Transforms position `p` and normal `n` via `mul_v3m3_dq` (matching `math_rotation_c.cc`
    /// lines 2198-2249) without losing joint volume.
    pub fn transform_point_and_normal(&self, p: Vec3, n: Vec3) -> (Vec3, Vec3) {
        let w = self.rot.w;
        let x = self.rot.x;
        let y = self.rot.y;
        let z = self.rot.z;
        let len2 = w * w + x * x + y * y + z * z;
        if len2 <= 1e-10 {
            return (p, n);
        }
        let inv_len2 = 1.0 / len2;

        let rot_m = Mat3::from_cols(
            Vec3::new(
                w * w + x * x - y * y - z * z,
                2.0 * (x * y + w * z),
                2.0 * (x * z - w * y),
            ),
            Vec3::new(
                2.0 * (x * y - w * z),
                w * w + y * y - x * x - z * z,
                2.0 * (y * z + w * x),
            ),
            Vec3::new(
                2.0 * (x * z + w * y),
                2.0 * (y * z - w * x),
                w * w + z * z - x * x - y * y,
            ),
        );

        let [t0, t1, t2, t3] = self.dual;
        let trans = Vec3::new(
            2.0 * (-t0 * x + w * t1 - t2 * z + y * t3),
            2.0 * (-t0 * y + t1 * z - x * t3 + w * t2),
            2.0 * (-t0 * z + x * t2 + w * t3 - t1 * y),
        );

        let posed_p = (rot_m * p + trans) * inv_len2;
        let posed_n = (rot_m * n).normalize_or_zero();
        (posed_p, posed_n)
    }
}

/// Shortest Euclidean distance from point `p` to 3D line segment `a..b`.
pub fn point_segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-8 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Computes normalized auto-binding weights (`sum == 1.0`, `<= MAX_INFLUENCES`) using
/// inverse-4th-power distance falloff to each bone segment in rest space.
pub fn compute_auto_weights(p_rest: Vec3, segments: &[(Vec3, Vec3)]) -> Vec<BoneInfluence> {
    let mut raw: Vec<BoneInfluence> = segments
        .iter()
        .enumerate()
        .map(|(idx, &(a, b))| {
            let d = point_segment_distance(p_rest, a, b).max(NEAR_FLOOR);
            let inv2 = 1.0 / (d * d);
            BoneInfluence {
                bone_idx: idx,
                weight: inv2 * inv2,
            }
        })
        .collect();

    raw.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    raw.truncate(MAX_INFLUENCES);

    let sum: f32 = raw.iter().map(|i| i.weight).sum();
    if sum <= 1e-9 {
        return vec![BoneInfluence {
            bone_idx: 0,
            weight: 1.0,
        }];
    }
    for inf in &mut raw {
        inf.weight /= sum;
    }
    raw.retain(|i| i.weight >= FAINT_WEIGHT);
    let final_sum: f32 = raw.iter().map(|i| i.weight).sum();
    if final_sum > 1e-9 {
        for inf in &mut raw {
            inf.weight /= final_sum;
        }
    }
    raw
}

pub(crate) fn bone_rest_segment(rest: &WorldSkeleton, bone: BoneId) -> (Vec3, Vec3) {
    let start = rest.bone_pos(bone);
    let child = match bone {
        BoneId::Pelvis => Some(BoneId::SpineLower),
        BoneId::SpineLower => Some(BoneId::SpineUpper),
        BoneId::SpineUpper => Some(BoneId::Neck),
        BoneId::Neck => Some(BoneId::Head),
        BoneId::ClavicleL => Some(BoneId::UpperArmL),
        BoneId::UpperArmL => Some(BoneId::ForeArmL),
        BoneId::ForeArmL => Some(BoneId::HandL),
        BoneId::ClavicleR => Some(BoneId::UpperArmR),
        BoneId::UpperArmR => Some(BoneId::ForeArmR),
        BoneId::ForeArmR => Some(BoneId::HandR),
        BoneId::ThighL => Some(BoneId::ShinL),
        BoneId::ShinL => Some(BoneId::FootL),
        BoneId::FootL => Some(BoneId::ToeL),
        BoneId::ThighR => Some(BoneId::ShinR),
        BoneId::ShinR => Some(BoneId::FootR),
        BoneId::FootR => Some(BoneId::ToeR),
        _ => None,
    };
    let end = match child {
        Some(c) => rest.bone_pos(c),
        None => start + Vec3::new(0.0, 0.14 * rest.scale, 0.0),
    };
    (start, end)
}

/// Builds a smoothly DQS-deformed 2.5D grid mesh in world space centered on the bone chain bounds.
pub fn build_skinned_attachment_mesh(
    skel: &WorldSkeleton,
    skin_bones: &[BoneId],
    size: [f32; 2],
    offset: Vec3,
    cols: u32,
    rows: u32,
) -> MeshData {
    build_skinned_attachment_mesh_with_pivot(
        skel,
        skin_bones,
        size,
        [0.5, 0.5],
        offset,
        false,
        cols,
        rows,
    )
}

/// Builds a smoothly Dual-Quaternion-Skinned (DQS) 2.5D grid mesh anchored at normalized texture
/// `pivot_uv` (`[0, 0]` top-left, `[1, 1]` bottom-right).
/// When `pivot_uv == [0.5, 0.5]`, anchors at the chain bounding-box center; otherwise anchors at
/// the primary bone's rest origin (`skin_bones[0]`) so shoulders/hips align cleanly with joints.
#[allow(clippy::too_many_arguments)]
pub fn build_skinned_attachment_mesh_with_pivot(
    skel: &WorldSkeleton,
    skin_bones: &[BoneId],
    size: [f32; 2],
    pivot_uv: [f32; 2],
    offset: Vec3,
    mirror_x: bool,
    cols: u32,
    rows: u32,
) -> MeshData {
    let cols = cols.clamp(2, 20);
    let rows = rows.clamp(2, 28);
    let rest_pose = SkeletonPose::default();
    let rest = WorldSkeleton::solve(&rest_pose, skel.props, skel.scale);

    let mut segments = Vec::with_capacity(skin_bones.len());
    let mut bone_dqs = Vec::with_capacity(skin_bones.len());
    let mut min_p = Vec3::splat(f32::INFINITY);
    let mut max_p = Vec3::splat(f32::NEG_INFINITY);

    for &b in skin_bones {
        let (a, c) = bone_rest_segment(&rest, b);
        segments.push((a, c));
        min_p = min_p.min(a).min(c);
        max_p = max_p.max(a).max(c);

        let t_rest = Mat4::from_rotation_translation(rest.bone_rot(b), rest.bone_pos(b));
        let t_posed = Mat4::from_rotation_translation(skel.bone_rot(b), skel.bone_pos(b));
        let skin_mat = t_posed * t_rest.inverse();
        bone_dqs.push(DualQuat::from_rigid_mat4(skin_mat));
    }

    let use_chain_center = (pivot_uv[0] - 0.5).abs() < 1e-3 && (pivot_uv[1] - 0.5).abs() < 1e-3;
    let anchor_rest = if use_chain_center || skin_bones.is_empty() {
        (min_p + max_p) * 0.5 + offset * skel.scale
    } else {
        rest.bone_pos(skin_bones[0]) + offset * skel.scale
    };

    let full_w = size[0].clamp(0.04, 4.0) * skel.scale;
    let full_h = size[1].clamp(0.04, 4.0) * skel.scale;
    let pu_raw = pivot_uv[0].clamp(0.0, 1.0);
    let pu_eff = if mirror_x { 1.0 - pu_raw } else { pu_raw };
    let pv = pivot_uv[1].clamp(0.0, 1.0);

    let mut vertices = Vec::with_capacity(((cols + 1) * (rows + 1)) as usize);
    let mut indices = Vec::with_capacity((cols * rows * 6) as usize);

    for iy in 0..=rows {
        let v = iy as f32 / rows as f32; // 0 = top (+Y), 1 = bottom (-Y)
        let ly = (pv - v) * full_h;
        for ix in 0..=cols {
            let u_raw = ix as f32 / cols as f32;
            let lx = (u_raw - pu_eff) * full_w;
            let uv_u = if mirror_x { 1.0 - u_raw } else { u_raw };
            let p_rest = anchor_rest + Vec3::new(lx, ly, 0.0);

            let weights = compute_auto_weights(p_rest, &segments);
            let mut dq_acc = DualQuat::ZERO;
            let mut w_tot = 0.0f32;
            for inf in weights {
                dq_acc.add_weighted(&bone_dqs[inf.bone_idx], inf.weight);
                w_tot += inf.weight;
            }
            dq_acc.normalize_by(w_tot);
            let (p_posed, n) = dq_acc.transform_point_and_normal(p_rest, Vec3::Z);
            let n_arr = if n.length_squared() > 1e-6 {
                n.to_array()
            } else {
                [0.0, 0.0, 1.0]
            };
            vertices.push(Vertex {
                pos: p_posed.to_array(),
                normal: n_arr,
                smooth_normal: n_arr,
                uv: [uv_u, v],
            });
        }
    }

    let stride = cols + 1;
    for iy in 0..rows {
        for ix in 0..cols {
            let a = iy * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    MeshData { vertices, indices }
}

/// Builds a subdivided 2.5D grid `MeshData` transformed by `model` (supporting `DeformTimeline`
/// and geometric clipping on non-skinned cutout parts without duplicating shader geometry).
pub fn build_transformed_quad_grid_mesh(
    model: Mat4,
    cols: u32,
    rows: u32,
    mirror_x: bool,
) -> MeshData {
    let cols = cols.clamp(1, 20);
    let rows = rows.clamp(1, 28);
    let mut vertices = Vec::with_capacity(((cols + 1) * (rows + 1)) as usize);
    let mut indices = Vec::with_capacity((cols * rows * 6) as usize);
    let linear = glam::Mat3::from_mat4(model);
    let normal = (linear * Vec3::Z).normalize_or_zero();
    let n_arr = if normal.length_squared() > 1e-6 {
        normal.to_array()
    } else {
        [0.0, 0.0, 1.0]
    };

    for iy in 0..=rows {
        let v = iy as f32 / rows as f32;
        let ly = 0.5 - v; // +0.5 top to -0.5 bottom, matching quad_25d
        for ix in 0..=cols {
            let u = ix as f32 / cols as f32;
            let lx = u - 0.5;
            let p_w = model.transform_point3(Vec3::new(lx, ly, 0.0));
            let uv_u = if mirror_x { 1.0 - u } else { u };
            vertices.push(Vertex {
                pos: p_w.to_array(),
                normal: n_arr,
                smooth_normal: n_arr,
                uv: [uv_u, v],
            });
        }
    }
    let stride = cols + 1;
    for iy in 0..rows {
        for ix in 0..cols {
            let a = iy * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    MeshData { vertices, indices }
}

/// Applies keyframed 2D deform offsets (`[dx, dy]`) along `tangent_right`/`tangent_up` to `mesh`.
/// Supports exact 1-to-1 per-vertex offsets OR 4-corner / square `(k x k)` cage bilinear sampling.
pub fn apply_2d_vertex_deform(
    mesh: &mut MeshData,
    deltas: &[[f32; 2]],
    tangent_right: Vec3,
    tangent_up: Vec3,
    scale: f32,
) {
    if deltas.is_empty() || mesh.vertices.is_empty() {
        return;
    }
    let s = scale.max(0.1);
    let exact = deltas.len() == mesh.vertices.len();
    let side_n = (deltas.len() as f32).sqrt().round() as usize;
    let is_grid = !exact && side_n >= 2 && side_n * side_n == deltas.len();

    for (vi, vert) in mesh.vertices.iter_mut().enumerate() {
        let [dx, dy] = if exact {
            deltas[vi]
        } else if is_grid {
            let u = vert.uv[0].clamp(0.0, 1.0) * (side_n - 1) as f32;
            let v = vert.uv[1].clamp(0.0, 1.0) * (side_n - 1) as f32;
            let x0 = u.floor() as usize;
            let y0 = v.floor() as usize;
            let x1 = (x0 + 1).min(side_n - 1);
            let y1 = (y0 + 1).min(side_n - 1);
            let tx = u - x0 as f32;
            let ty = v - y0 as f32;
            let d00 = deltas[y0 * side_n + x0];
            let d10 = deltas[y0 * side_n + x1];
            let d01 = deltas[y1 * side_n + x0];
            let d11 = deltas[y1 * side_n + x1];
            let rx = (d00[0] + (d10[0] - d00[0]) * tx) * (1.0 - ty)
                + (d01[0] + (d11[0] - d01[0]) * tx) * ty;
            let ry = (d00[1] + (d10[1] - d00[1]) * tx) * (1.0 - ty)
                + (d01[1] + (d11[1] - d01[1]) * tx) * ty;
            [rx, ry]
        } else {
            deltas[vi % deltas.len()]
        };
        let shift = (tangent_right * dx + tangent_up * dy) * s;
        vert.pos[0] += shift.x;
        vert.pos[1] += shift.y;
        vert.pos[2] += shift.z;
    }
}

fn lerp_vertex(a: &Vertex, b: &Vertex, t: f32) -> Vertex {
    let l3 = |x: [f32; 3], y: [f32; 3]| -> [f32; 3] {
        [
            x[0] + (y[0] - x[0]) * t,
            x[1] + (y[1] - x[1]) * t,
            x[2] + (y[2] - x[2]) * t,
        ]
    };
    Vertex {
        pos: l3(a.pos, b.pos),
        normal: Vec3::from_array(l3(a.normal, b.normal)).normalize_or_zero().to_array(),
        smooth_normal: Vec3::from_array(l3(a.smooth_normal, b.smooth_normal))
            .normalize_or_zero()
            .to_array(),
        uv: [a.uv[0] + (b.uv[0] - a.uv[0]) * t, a.uv[1] + (b.uv[1] - a.uv[1]) * t],
    }
}

fn clip_half_space_polygon(
    work: &[Vertex],
    a: Vec2,
    b: Vec2,
    keep_inside: bool,
    coord: &impl Fn(&Vertex) -> Vec2,
) -> Vec<Vertex> {
    if work.is_empty() {
        return Vec::new();
    }
    let edge = b - a;
    let signed_dist = |v: &Vertex| -> f32 {
        let d = edge.perp_dot(coord(v) - a);
        if keep_inside {
            d
        } else {
            -d
        }
    };
    let mut next = Vec::with_capacity(work.len() + 2);
    let mut prev = work[work.len() - 1];
    let mut prev_dist = signed_dist(&prev);
    for &cur in work {
        let cur_dist = signed_dist(&cur);
        let prev_in = prev_dist >= -1e-6;
        let cur_in = cur_dist >= -1e-6;
        if cur_in != prev_in {
            let denom = prev_dist - cur_dist;
            let t = if denom.abs() > 1e-8 {
                (prev_dist / denom).clamp(0.0, 1.0)
            } else {
                0.5
            };
            next.push(lerp_vertex(&prev, &cur, t));
        }
        if cur_in {
            next.push(cur);
        }
        prev = cur;
        prev_dist = cur_dist;
    }
    next
}

fn emit_convex_fan(out: &mut MeshData, poly: &[Vertex]) {
    if poly.len() < 3 {
        return;
    }
    let base = out.vertices.len() as u32;
    out.vertices.extend_from_slice(poly);
    for k in 1..(poly.len() - 1) {
        out.indices.extend_from_slice(&[base, base + k as u32, base + k as u32 + 1]);
    }
}

/// Geometrically clips `mesh` against a convex 2D polygon using Sutherland-Hodgman half-space clipping
/// (`inverted = false` keeps interior, `inverted = true` subtracts the polygon as disjoint exterior triangles).
pub fn clip_mesh_by_convex_polygon_with_mode(
    mesh: &MeshData,
    poly_pts: &[Vec2],
    use_uv_space: bool,
    inverted: bool,
) -> MeshData {
    if poly_pts.len() < 3 || mesh.indices.len() < 3 {
        return mesh.clone();
    }
    let mut poly = poly_pts.to_vec();
    let mut area2 = 0.0f32;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        area2 += a.x * b.y - b.x * a.y;
    }
    if area2.abs() < 1e-8 {
        return mesh.clone();
    }
    if area2 < 0.0 {
        poly.reverse();
    }

    let coord = |v: &Vertex| -> Vec2 {
        if use_uv_space {
            Vec2::new(v.uv[0], v.uv[1])
        } else {
            Vec2::new(v.pos[0], v.pos[1])
        }
    };

    let mut out = MeshData {
        vertices: Vec::with_capacity(mesh.vertices.len()),
        indices: Vec::with_capacity(mesh.indices.len()),
    };

    for tri in mesh.indices.chunks_exact(3) {
        let mut work = vec![
            mesh.vertices[tri[0] as usize],
            mesh.vertices[tri[1] as usize],
            mesh.vertices[tri[2] as usize],
        ];
        if inverted {
            for i in 0..poly.len() {
                if work.len() < 3 {
                    break;
                }
                let a = poly[i];
                let b = poly[(i + 1) % poly.len()];
                let outside = clip_half_space_polygon(&work, a, b, false, &coord);
                emit_convex_fan(&mut out, &outside);
                work = clip_half_space_polygon(&work, a, b, true, &coord);
            }
        } else {
            for i in 0..poly.len() {
                if work.len() < 3 {
                    break;
                }
                let a = poly[i];
                let b = poly[(i + 1) % poly.len()];
                work = clip_half_space_polygon(&work, a, b, true, &coord);
            }
            emit_convex_fan(&mut out, &work);
        }
    }
    out
}

/// Geometrically clips `mesh` against a convex 2D polygon using Sutherland-Hodgman half-space clipping,
/// slicing triangles smoothly along boundary edges while preserving UV & normal interpolation.
pub fn clip_mesh_by_convex_polygon(
    mesh: &MeshData,
    poly_pts: &[Vec2],
    use_uv_space: bool,
) -> MeshData {
    clip_mesh_by_convex_polygon_with_mode(mesh, poly_pts, use_uv_space, false)
}

/// Computes a camera-facing billboard quaternion at `world_pos` with optional upright Y-only axis
/// and 2D roll angle in degrees (shared by `RigAttachmentSpec`, `CutoutPartSpec`, and `SpriteClip`).
pub fn camera_facing_billboard_rot(
    camera_eye: Vec3,
    world_pos: Vec3,
    upright_y_only: bool,
    roll_deg: f32,
) -> Quat {
    let mut to_cam = camera_eye - world_pos;
    if upright_y_only {
        to_cam.y = 0.0;
    }
    let to_cam = to_cam.normalize_or_zero();
    let right = Vec3::Y.cross(to_cam).normalize_or_zero();
    let roll = Quat::from_rotation_z(roll_deg.to_radians());
    if upright_y_only {
        if right.length_squared() > 1e-4 {
            Quat::from_mat3(&Mat3::from_cols(right, Vec3::Y, to_cam)) * roll
        } else {
            roll
        }
    } else {
        let up = to_cam.cross(right).normalize_or_zero();
        if right.length_squared() > 1e-4 && up.length_squared() > 1e-4 {
            Quat::from_mat3(&Mat3::from_cols(right, up, to_cam)) * roll
        } else {
            roll
        }
    }
}

/// Constructs an unshaded textured 2.5D card `DrawItem` (shared across DQS parts, cutouts, attachments, sprites).
pub fn make_25d_card_draw_item(
    mesh_key: u64,
    model: Mat4,
    texture_key: u64,
    base_color: [f32; 4],
    kind: crate::renderer::DrawKind,
) -> crate::renderer::DrawItem {
    crate::renderer::DrawItem {
        mesh_key,
        model,
        base_color,
        shadow_color: [1.0; 4],
        outline_color: [0.0; 4],
        outline_width: 0.0,
        rim_strength: 0.0,
        fog_strength: 0.0,
        texture_key: Some(texture_key),
        kind,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::RigProportions;

    #[test]
    fn auto_weights_normalize_to_one_and_stay_within_max_influences() {
        let segs = [
            (Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.5, 0.0)),
            (Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 0.0, 0.0)),
            (Vec3::new(0.5, 1.0, 0.0), Vec3::new(0.5, 0.5, 0.0)),
            (Vec3::new(-0.5, 1.0, 0.0), Vec3::new(-0.5, 0.5, 0.0)),
            (Vec3::new(0.0, 1.5, 0.0), Vec3::new(0.0, 1.0, 0.0)),
        ];
        for y in [0.05, 0.3, 0.5, 0.75, 0.98] {
            let w = compute_auto_weights(Vec3::new(0.04, y, 0.0), &segs);
            assert!(!w.is_empty() && w.len() <= MAX_INFLUENCES);
            let sum: f32 = w.iter().map(|i| i.weight).sum();
            assert!((sum - 1.0).abs() < 1e-4, "weights must sum to 1, got {}", sum);
        }
    }

    #[test]
    fn skinned_25d_arm_bends_with_dqs_preserving_elbow_volume_and_antipodal_continuity() {
        let props = RigProportions::default();
        let rest_skel = WorldSkeleton::solve(&SkeletonPose::default(), props, 1.0);
        let mut bent_pose = SkeletonPose::default();
        // Extreme ~155° elbow bend tests both volume preservation and antipodal quaternion continuity
        bent_pose.set_euler(BoneId::ForeArmR, -2.70, 0.0, 0.0);
        let bent_skel = WorldSkeleton::solve(&bent_pose, props, 1.0);

        let bones = [BoneId::UpperArmR, BoneId::ForeArmR];
        let rest_mesh = build_skinned_attachment_mesh(&rest_skel, &bones, [0.16, 0.44], Vec3::ZERO, 4, 8);
        let bent_mesh = build_skinned_attachment_mesh(&bent_skel, &bones, [0.16, 0.44], Vec3::ZERO, 4, 8);

        assert_eq!(rest_mesh.vertices.len(), 45);
        let top_rest = Vec3::from_array(rest_mesh.vertices[2].pos);
        let top_bent = Vec3::from_array(bent_mesh.vertices[2].pos);
        assert!(top_rest.distance(top_bent) < 0.02, "shoulder vertices should stay anchored");

        // Elbow mid-row width across X should NOT collapse even at 155° bend (LBS would shrink toward 0)
        let mid_row = 4 * 5;
        let left_edge = Vec3::from_array(bent_mesh.vertices[mid_row].pos);
        let right_edge = Vec3::from_array(bent_mesh.vertices[mid_row + 4].pos);
        let bent_width = left_edge.distance(right_edge);
        assert!(
            bent_width > 0.12,
            "DQS must preserve elbow card width near 0.16m, got {}",
            bent_width
        );

        // Verify antipodal negation of a quaternion gives identical DQS output
        let dq_pos = DualQuat::from_rot_translation(Quat::from_rotation_x(2.8), Vec3::new(0.1, 0.2, 0.3));
        let mut dq_neg = dq_pos;
        dq_neg.rot = -dq_neg.rot;
        dq_neg.dual = dq_neg.dual.map(|v| -v);

        let dq_base = DualQuat::from_rot_translation(Quat::IDENTITY, Vec3::ZERO);
        let mut acc1 = DualQuat::ZERO;
        acc1.add_weighted(&dq_base, 0.5);
        acc1.add_weighted(&dq_pos, 0.5);
        let mut acc2 = DualQuat::ZERO;
        acc2.add_weighted(&dq_base, 0.5);
        acc2.add_weighted(&dq_neg, 0.5);
        let (p1, _) = acc1.transform_point_and_normal(Vec3::new(0.1, 0.0, 0.0), Vec3::Z);
        let (p2, _) = acc2.transform_point_and_normal(Vec3::new(0.1, 0.0, 0.0), Vec3::Z);
        assert!(p1.distance(p2) < 1e-5, "antipodal hemisphere check must be sign-invariant");

        // Verify mirror_x with off-center pivot preserves anchor alignment & mirrors around joint X
        let m_normal = build_skinned_attachment_mesh_with_pivot(
            &rest_skel,
            &bones,
            [0.24, 0.60],
            [0.25, 0.15],
            Vec3::ZERO,
            false,
            4,
            4,
        );
        let m_mirror = build_skinned_attachment_mesh_with_pivot(
            &rest_skel,
            &bones,
            [0.24, 0.60],
            [0.25, 0.15],
            Vec3::ZERO,
            true,
            4,
            4,
        );
        // Pixel UV (0.25, 0.15) lives at col=1 in m_normal and col=3 (u=0.75 -> uv_u=0.25) in m_mirror;
        // both MUST map directly onto `UpperArmR` rest origin `x = shoulder_R.x`!
        let sh_x = rest_skel.bone_pos(BoneId::UpperArmR).x;
        let row_pivot = 0; // check near top row column alignment
        let n_col1_x = m_normal.vertices[row_pivot * 5 + 1].pos[0];
        let m_col3_x = m_mirror.vertices[row_pivot * 5 + 3].pos[0];
        assert!((n_col1_x - sh_x).abs() < 1e-4, "normal pivot x must equal shoulder: {}", n_col1_x);
        assert!((m_col3_x - sh_x).abs() < 1e-4, "mirrored pivot x must equal shoulder: {}", m_col3_x);
    }

    #[test]
    fn convex_clip_trims_mesh_geometry_cleanly() {
        let model = Mat4::from_scale(Vec3::new(2.0, 2.0, 1.0));
        let quad = build_transformed_quad_grid_mesh(model, 4, 4, false);
        // Clip strictly to upper-left quadrant [0..0.5, 0..0.5] in UV space
        let clip_poly = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(0.5, 0.0),
            Vec2::new(0.5, 0.5),
            Vec2::new(0.0, 0.5),
        ];
        let clipped = clip_mesh_by_convex_polygon(&quad, &clip_poly, true);
        assert!(!clipped.indices.is_empty());
        for v in &clipped.vertices {
            assert!(v.uv[0] <= 0.5001, "uv.x escaped clip right: {}", v.uv[0]);
            assert!(v.uv[1] <= 0.5001, "uv.y escaped clip bottom: {}", v.uv[1]);
        }

        // Verify inverse clipping partitions area cleanly (2x2 world area = 4.0)
        let tri_area_2d = |m: &MeshData| -> f32 {
            m.indices
                .chunks_exact(3)
                .map(|c| {
                    let a = m.vertices[c[0] as usize].uv;
                    let b = m.vertices[c[1] as usize].uv;
                    let d = m.vertices[c[2] as usize].uv;
                    0.5 * ((b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0])).abs()
                })
                .sum()
        };
        let inv_clipped = clip_mesh_by_convex_polygon_with_mode(&quad, &clip_poly, true, true);
        let a_in = tri_area_2d(&clipped);
        let a_out = tri_area_2d(&inv_clipped);
        assert!((a_in - 0.25).abs() < 1e-4, "expected 0.25 UV inside, got {a_in}");
        assert!((a_out - 0.75).abs() < 1e-4, "expected 0.75 UV outside, got {a_out}");
    }
}
