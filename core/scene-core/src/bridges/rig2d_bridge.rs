//! Rig2D -> UnifiedScene -> render-gpu bridge (kernel B4): a
//! [`Rig2dPlacement`] binds a BoneDry 2D rig (FK pose + skinned 2D
//! meshes) into the 3D scene with a full 3D transform. Evaluation runs
//! the rigging owner's `evaluate_fk_2d` + `deform_skinned_mesh_2d` and
//! converts deformed 2D positions into renderer `MeshData` drawn
//! through the standard mesh pipeline (lighting/depth for free).

use render_gpu::mesh::{MeshData, Vertex};
use rigging::core::{
    Clip2D, IkConstraint2D, IkSolver2DKind, JointId, LinkId, Rig2D, Rot2, Transform2D, Vec2,
};
use rigging::solve::{
    evaluate_fk_2d, solve_fabrik_2d, solve_two_bone_ik_2d, Fabrik2DConfig, TwoBone2DConfig,
};
use std::collections::{HashMap, HashSet, VecDeque};

/// 3D placement transform for a Rig2D entity (degrees Euler XYZ).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rig2dTransform3D {
    pub translation: [f32; 3],
    pub rotation_deg: [f32; 3],
    pub scale: [f32; 3],
    pub billboard: bool,
}

impl Default for Rig2dTransform3D {
    fn default() -> Self {
        Self {
            translation: [0.0; 3],
            rotation_deg: [0.0; 3],
            scale: [1.0; 3],
            billboard: false,
        }
    }
}

impl Rig2dTransform3D {
    pub fn to_mat4(&self) -> glam::Mat4 {
        let rot = glam::Quat::from_euler(
            glam::EulerRot::XYZ,
            self.rotation_deg[0].to_radians(),
            self.rotation_deg[1].to_radians(),
            self.rotation_deg[2].to_radians(),
        );
        glam::Mat4::from_scale_rotation_translation(
            glam::Vec3::from_array(self.scale),
            rot,
            glam::Vec3::from_array(self.translation),
        )
    }
}

/// Camera-facing model matrix for billboarded Rig2D placements:
/// local +Z aims from the placement toward the camera eye.
pub fn rig2d_billboard_model(
    eye: glam::Vec3,
    translation: glam::Vec3,
    scale: glam::Vec3,
) -> glam::Mat4 {
    let mut z_axis = translation - eye;
    if z_axis.length_squared() < 1e-12 {
        z_axis = glam::Vec3::Z;
    } else {
        z_axis = z_axis.normalize();
    }
    let mut x_axis = glam::Vec3::Y.cross(z_axis);
    if x_axis.length_squared() < 1e-12 {
        x_axis = glam::Vec3::X;
    } else {
        x_axis = x_axis.normalize();
    }
    let y_axis = z_axis.cross(x_axis);
    glam::Mat4::from_cols(
        x_axis.extend(0.0) * scale.x,
        y_axis.extend(0.0) * scale.y,
        z_axis.extend(0.0) * scale.z,
        translation.extend(1.0),
    )
}

/// A Rig2D entity placed in the 3D scene.
#[derive(Debug, Clone)]
pub struct Rig2dPlacement {
    pub name: String,
    pub rig: Rig2D,
    pub transform: Rig2dTransform3D,
    /// FK root pose override in rig-local 2D space.
    pub root_pose: Option<Transform2D>,
    /// Revolute/prismatic joint values by joint id.
    pub joint_values: HashMap<JointId, f64>,
    /// Optional 2D animation clip sampled at `clip_time`.
    pub clip: Option<Clip2D>,
    /// Playback time in seconds when `clip` is `Some`.
    pub clip_time: f64,
    /// Per-constraint IK target overrides keyed by `IkConstraint2D::name`.
    pub ik_targets: HashMap<String, Vec2>,
    /// Whether `rig.ik_constraints` are solved after FK/clip sampling.
    pub apply_ik: bool,
    /// Flat base color for the placement's meshes.
    pub color: [f32; 4],
}

impl Rig2dPlacement {
    pub fn new(name: impl Into<String>, rig: Rig2D) -> Self {
        Self {
            name: name.into(),
            rig,
            transform: Rig2dTransform3D::default(),
            root_pose: None,
            joint_values: HashMap::new(),
            clip: None,
            clip_time: 0.0,
            ik_targets: HashMap::new(),
            apply_ik: true,
            color: [1.0, 1.0, 1.0, 1.0],
        }
    }
}

fn bone_length_for(rig: &Rig2D, link_id: LinkId, poses: &[Transform2D], next_link: Option<LinkId>) -> f64 {
    if let Some(len) = rig.links[link_id.0].bone_length {
        if len > 1e-6 {
            return len;
        }
    }
    if let Some(next) = next_link {
        let d = (poses[next.0].pos - poses[link_id.0].pos).length();
        if d > 1e-6 {
            return d;
        }
    }
    0.25
}

/// Solves a 2D IK constraint over `poses` (2-bone analytic Law-of-Cosines
/// via `solve_two_bone_ik_2d`, or planar FABRIK for multi-bone / `Fabrik` /
/// `Sdls` chains) and propagates the rigid delta to non-chain descendants.
pub fn solve_rig2d_ik_chain(
    rig: &Rig2D,
    constraint: &IkConstraint2D,
    poses: &mut [Transform2D],
) -> bool {
    let bones = &constraint.bones;
    if bones.len() < 2 || constraint.mix <= 0.0 {
        return false;
    }
    if bones
        .iter()
        .any(|b| b.0 >= poses.len() || b.0 >= rig.links.len())
    {
        return false;
    }

    let mix = constraint.mix.clamp(0.0, 1.0);
    let old_poses: Vec<Transform2D> = bones.iter().map(|b| poses[b.0]).collect();

    if bones.len() == 2 && constraint.solver == IkSolver2DKind::TwoBone {
        let b0 = bones[0];
        let b1 = bones[1];
        let root = poses[b0.0].pos;
        let l1 = bone_length_for(rig, b0, poses, Some(b1));
        let l2 = bone_length_for(rig, b1, poses, None);
        let res = solve_two_bone_ik_2d(
            root,
            l1,
            l2,
            constraint.target_world,
            &TwoBone2DConfig {
                bend_dir: constraint.bend_dir,
                softness: constraint.softness,
                stretch: constraint.stretch,
                max_stretch: constraint.max_stretch,
            },
        );
        poses[b0.0].rot = poses[b0.0].rot.slerp(Rot2::from_angle(res.angle1), mix);
        poses[b0.0].scale.x *= 1.0 + (res.stretch_scale - 1.0) * mix;
        poses[b1.0].pos = poses[b1.0].pos.lerp(res.mid, mix);
        poses[b1.0].rot = poses[b1.0].rot.slerp(Rot2::from_angle(res.angle2), mix);
        poses[b1.0].scale.x *= 1.0 + (res.stretch_scale - 1.0) * mix;
    } else {
        let mut pts: Vec<Vec2> = Vec::with_capacity(bones.len() + 1);
        for &b in bones {
            pts.push(poses[b.0].pos);
        }
        let last = *bones.last().unwrap();
        let last_len = bone_length_for(rig, last, poses, None);
        pts.push(poses[last.0].transform_point(Vec2::new(last_len, 0.0)));

        let res = solve_fabrik_2d(&pts, constraint.target_world, &Fabrik2DConfig::default());
        for (i, &b) in bones.iter().enumerate() {
            let p0 = res.positions[i];
            let p1 = res.positions[i + 1];
            let dir = p1 - p0;
            if dir.length_sq() > 1e-12 {
                poses[b.0].pos = poses[b.0].pos.lerp(p0, mix);
                poses[b.0].rot = poses[b.0].rot.slerp(Rot2::from_angle(dir.angle()), mix);
            }
        }
    }

    // Propagate world deltas to non-chain descendant links.
    let chain_set: HashSet<LinkId> = bones.iter().copied().collect();
    let (tree_joints, _) = rig.partition_spanning_tree();
    let mut children_of: Vec<Vec<LinkId>> = vec![Vec::new(); rig.links.len()];
    for jid in tree_joints {
        let j = &rig.joints[jid.0];
        children_of[j.parent.0].push(j.child);
    }
    let mut visited: HashSet<LinkId> = chain_set.clone();
    for (bi, &b) in bones.iter().enumerate() {
        let delta = poses[b.0].compose(&old_poses[bi].inverse());
        let mut queue = VecDeque::new();
        for &ch in &children_of[b.0] {
            if !chain_set.contains(&ch) && visited.insert(ch) {
                queue.push_back(ch);
            }
        }
        while let Some(u) = queue.pop_front() {
            poses[u.0] = delta.compose(&poses[u.0]);
            for &ch in &children_of[u.0] {
                if !chain_set.contains(&ch) && visited.insert(ch) {
                    queue.push_back(ch);
                }
            }
        }
    }
    true
}

/// Samples scalar joint keyframes from a [`Clip2D`] at time `t` (seconds).
pub fn sample_clip2d_joint_values(clip: &Clip2D, t: f64) -> HashMap<JointId, f64> {
    let mut out = HashMap::with_capacity(clip.joint_tracks.len());
    if clip.times.is_empty() {
        return out;
    }
    let t = if clip.looped && clip.duration > 1e-9 {
        t.rem_euclid(clip.duration)
    } else {
        t
    };
    let last = clip.times.len() - 1;
    for jt in &clip.joint_tracks {
        if jt.values.is_empty() {
            continue;
        }
        let val = if t <= clip.times[0] || clip.times.len() == 1 || jt.values.len() == 1 {
            jt.values[0]
        } else if t >= clip.times[last] || last >= jt.values.len() {
            let idx = last.min(jt.values.len() - 1);
            jt.values[idx]
        } else {
            let idx = clip
                .times
                .partition_point(|&tk| tk <= t)
                .saturating_sub(1)
                .min(last - 1);
            let t0 = clip.times[idx];
            let t1 = clip.times[idx + 1];
            let alpha = if (t1 - t0).abs() > 1e-12 {
                ((t - t0) / (t1 - t0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            jt.values[idx] + (jt.values[idx + 1] - jt.values[idx]) * alpha
        };
        out.insert(jt.joint_id, val);
    }
    out
}

/// Evaluates world 2D link poses for a [`Rig2dPlacement`] at `time` (seconds):
/// samples `Clip2D` joint & link tracks (if present), runs `evaluate_fk_2d`,
/// and solves active `IkConstraint2D` chains.
pub fn evaluate_rig2d_placement_poses(placement: &Rig2dPlacement, time: f64) -> Vec<Transform2D> {
    let mut joint_values = placement
        .clip
        .as_ref()
        .map(|c| sample_clip2d_joint_values(c, time))
        .unwrap_or_default();
    for (&jid, &val) in &placement.joint_values {
        joint_values.insert(jid, val);
    }
    let mut poses = evaluate_fk_2d(&placement.rig, placement.root_pose, &joint_values);

    if let Some(clip) = &placement.clip {
        let t = if clip.looped && clip.duration > 1e-9 {
            time.rem_euclid(clip.duration)
        } else {
            time
        };
        for link in &placement.rig.links {
            if let Some(pose) = clip.sample_link_pose(link.id, t) {
                poses[link.id.0] = pose;
            }
        }
    }

    for ik in &placement.rig.ik_constraints {
        if placement.apply_ik || placement.ik_targets.contains_key(&ik.name) {
            let mut resolved = ik.clone();
            if let Some(&target) = placement.ik_targets.get(&ik.name) {
                resolved.target_world = target;
            }
            solve_rig2d_ik_chain(&placement.rig, &resolved, &mut poses);
        }
    }

    poses
}

/// Deforms every skinned mesh of the placement at `time` (seconds) and
/// converts it to renderer-local `MeshData` (2D XY plane, +Z normal).
pub fn rig2d_placement_meshes_at(
    placement: &Rig2dPlacement,
    time: f64,
) -> Vec<(String, MeshData, glam::Mat4, [f32; 4])> {
    let poses = evaluate_rig2d_placement_poses(placement, time);
    let model = placement.transform.to_mat4();
    placement
        .rig
        .skinned_meshes
        .iter()
        .map(|sm| {
            let deformed = rigging::bind::deform_skinned_mesh_2d(sm, &poses);
            let vertices: Vec<Vertex> = deformed
                .iter()
                .enumerate()
                .map(|(i, p)| Vertex {
                    pos: [p.x as f32, p.y as f32, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    smooth_normal: [0.0, 0.0, 1.0],
                    uv: sm.mesh.uvs.get(i).copied().unwrap_or([0.0, 0.0]),
                    tangent: [1.0, 0.0, 0.0, 1.0],
                })
                .collect();
            let mut indices: Vec<u32> = Vec::with_capacity(sm.mesh.indices.len() * 3);
            for t in &sm.mesh.indices {
                indices.extend_from_slice(t);
            }
            (
                sm.name.clone(),
                MeshData { vertices, indices },
                model,
                placement.color,
            )
        })
        .collect()
}

/// Deforms every skinned mesh of the placement at `placement.clip_time`
/// and converts it to renderer-local `MeshData` (2D XY plane, +Z normal)
/// plus the model matrix. Billboard rotation is applied by the caller at
/// render time.
pub fn rig2d_placement_meshes(
    placement: &Rig2dPlacement,
) -> Vec<(String, MeshData, glam::Mat4, [f32; 4])> {
    rig2d_placement_meshes_at(placement, placement.clip_time)
}

impl crate::unified_scene::UnifiedScene {
    /// Registers a Rig2D placement and returns its name.
    pub fn add_rig2d_placement(&mut self, placement: Rig2dPlacement) -> String {
        let name = placement.name.clone();
        self.rig2d_placements.push(placement);
        name
    }

    /// Removes a Rig2D placement by name.
    pub fn remove_rig2d_placement(&mut self, name: &str) -> bool {
        let before = self.rig2d_placements.len();
        self.rig2d_placements.retain(|p| p.name != name);
        self.rig2d_placements.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rigging::core::{DeformMode2D, LinkId, Mesh2D, SkinnedMesh2D, Transform2D, Vec2};
    use std::sync::Arc;

    fn quad_rig(root_offset: f64) -> Rig2D {
        let mut rig = Rig2D::new("quad");
        let root = rig.add_bone_world(
            "root",
            None,
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            0,
            None,
        );
        let mesh = Arc::new(Mesh2D::from_parts(
            "quad",
            vec![
                Vec2::new(-0.5, -0.5),
                Vec2::new(0.5, -0.5),
                Vec2::new(0.5, 0.5),
                Vec2::new(-0.5, 0.5),
            ],
            vec![[0, 1, 2], [0, 2, 3]],
            vec![],
        ));
        rig.skinned_meshes.push(SkinnedMesh2D {
            name: "quad".to_string(),
            mesh,
            rest_world: Transform2D::IDENTITY,
            joint_links: vec![root],
            inverse_bind_transforms: vec![Transform2D::IDENTITY],
            joints: vec![[0, 0, 0, 0]; 4],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            cor_centers: None,
            z_order: 0,
            deform_mode: DeformMode2D::Lbs,
        });
        let _ = root_offset;
        rig
    }

    #[test]
    fn rig2d_placement_deforms_and_transforms() {
        let mut placement =
            Rig2dPlacement::new("hero2d", quad_rig(0.0));
        placement.root_pose = Some(Transform2D::from_pos_rot(
            Vec2::new(1.0, 0.0),
            rigging::core::Rot2::IDENTITY,
        ));
        placement.transform.translation = [0.0, 0.0, 2.0];
        let meshes = rig2d_placement_meshes(&placement);
        assert_eq!(meshes.len(), 1);
        let (_, mesh, model, _color) = &meshes[0];
        assert_eq!(mesh.indices.len(), 6);
        assert_eq!(mesh.vertices.len(), 4);
        // Root shifted +1x in 2D: quad x range becomes [0.5, 1.5].
        let xs: Vec<f32> = mesh.vertices.iter().map(|v| v.pos[0]).collect();
        assert!((xs.iter().cloned().fold(f32::INFINITY, f32::min) - 0.5).abs() < 1e-6);
        assert!((xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max) - 1.5).abs() < 1e-6);
        assert_eq!(model.w_axis, glam::Vec4::new(0.0, 0.0, 2.0, 1.0));
        assert_eq!(mesh.vertices[0].normal, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn rig2d_billboard_faces_camera() {
        let eye = glam::Vec3::new(0.0, 0.0, 5.0);
        let at = glam::Vec3::new(1.0, 2.0, 0.0);
        let m = rig2d_billboard_model(eye, at, glam::Vec3::ONE);
        let z = m.transform_vector3(glam::Vec3::Z);
        let expect = (at - eye).normalize();
        assert!(z.distance(expect) < 1e-6, "z {z} want {expect}");
        assert_eq!(m.w_axis, at.extend(1.0));
    }

    #[test]
    fn rig2d_ik_chain_solves_two_bone_and_descendant() {
        let mut rig = Rig2D::new("arm");
        let upper = rig.add_bone_world(
            "upper",
            None,
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            0,
            None,
        );
        let lower = rig.add_bone_world(
            "lower",
            Some(upper),
            Vec2::new(1.0, 0.0),
            Vec2::new(2.0, 0.0),
            0,
            None,
        );
        let hand = rig.add_bone_world(
            "hand",
            Some(lower),
            Vec2::new(2.0, 0.0),
            Vec2::new(2.3, 0.0),
            0,
            None,
        );

        let ik = IkConstraint2D {
            name: "arm_ik".into(),
            bones: vec![upper, lower],
            target_world: Vec2::new(1.0, 1.0),
            bend_dir: 1,
            softness: 0.0,
            stretch: false,
            max_stretch: 1.0,
            mix: 1.0,
            solver: IkSolver2DKind::TwoBone,
        };
        rig.ik_constraints.push(ik.clone());

        let mut poses = evaluate_fk_2d(&rig, None, &HashMap::new());
        assert!(solve_rig2d_ik_chain(&rig, &ik, &mut poses));

        let tip = poses[lower.0].transform_point(Vec2::new(1.0, 0.0));
        assert!(
            tip.distance(Vec2::new(1.0, 1.0)) < 1e-4,
            "2-bone IK tip {tip:?} expected ~(1, 1)"
        );
        // Descendant hand head follows lower tip (1, 1).
        assert!(
            poses[hand.0].pos.distance(Vec2::new(1.0, 1.0)) < 1e-4,
            "hand pos {:?} expected ~(1, 1)",
            poses[hand.0].pos
        );

        // Multi-bone FABRIK solver test
        let ik3 = IkConstraint2D {
            name: "arm3_ik".into(),
            bones: vec![upper, lower, hand],
            target_world: Vec2::new(1.5, 1.2),
            bend_dir: 1,
            softness: 0.0,
            stretch: false,
            max_stretch: 1.0,
            mix: 1.0,
            solver: IkSolver2DKind::Fabrik,
        };
        let mut poses3 = evaluate_fk_2d(&rig, None, &HashMap::new());
        assert!(solve_rig2d_ik_chain(&rig, &ik3, &mut poses3));
        let tip3 = poses3[hand.0].transform_point(Vec2::new(0.3, 0.0));
        assert!(
            tip3.distance(Vec2::new(1.5, 1.2)) < 1e-3,
            "3-bone FABRIK tip {tip3:?}"
        );
    }

    #[test]
    fn rig2d_clip2d_timed_sampling_and_ik_override() {
        use rigging::core::{JointTrack2D, LinkTrack2D};

        let mut rig = Rig2D::new("puppet");
        let root = rig.add_bone_world(
            "root",
            None,
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            0,
            None,
        );
        let arm = rig.add_bone_world(
            "arm",
            Some(root),
            Vec2::new(1.0, 0.0),
            Vec2::new(2.0, 0.0),
            0,
            None,
        );

        let mesh = Arc::new(Mesh2D::from_parts(
            "tip_tri",
            vec![
                Vec2::new(1.0, 0.0),
                Vec2::new(2.0, -0.1),
                Vec2::new(2.0, 0.1),
            ],
            vec![[0, 1, 2]],
            vec![],
        ));
        rig.skinned_meshes.push(SkinnedMesh2D {
            name: "tip_tri".to_string(),
            mesh,
            rest_world: Transform2D::IDENTITY,
            joint_links: vec![arm],
            inverse_bind_transforms: vec![rig.links[arm.0].rest_world.inverse()],
            joints: vec![[0, 0, 0, 0]; 3],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            cor_centers: None,
            z_order: 0,
            deform_mode: DeformMode2D::Lbs,
        });
        rig.ik_constraints.push(IkConstraint2D {
            name: "reach".into(),
            bones: vec![root, arm],
            target_world: Vec2::new(2.0, 0.0),
            bend_dir: 1,
            softness: 0.0,
            stretch: false,
            max_stretch: 1.0,
            mix: 1.0,
            solver: IkSolver2DKind::TwoBone,
        });

        // Build a 1s Clip2D rotating the arm joint from 0 to pi/2 and translating root.
        let mut clip = Clip2D::new("wave", 1.0, 2.0, false); // times = [0.0, 0.5, 1.0]
        let jid = rig.joints[0].id;
        clip.joint_tracks.push(JointTrack2D {
            joint_id: jid,
            joint_name: "j_arm".into(),
            values: vec![0.0, std::f64::consts::FRAC_PI_4, std::f64::consts::FRAC_PI_2],
        });
        clip.link_tracks.push(LinkTrack2D {
            link_id: root,
            link_name: "root".into(),
            positions: vec![Vec2::new(0.0, 0.0), Vec2::new(0.5, 0.0), Vec2::new(1.0, 0.0)],
            angles: vec![0.0, 0.0, 0.0],
            scales: vec![Vec2::ONE; 3],
            shears: vec![Vec2::ZERO; 3],
        });

        let mut placement = Rig2dPlacement::new("hero", rig);
        placement.clip = Some(clip);
        placement.apply_ik = false;
        placement.clip_time = 0.5;

        // At t=0.5 with IK off: root is at (0.5, 0) and arm rotated pi/4.
        let poses_fk = evaluate_rig2d_placement_poses(&placement, 0.5);
        assert!((poses_fk[root.0].pos.x - 0.5).abs() < 1e-6);
        assert!((poses_fk[arm.0].rot.angle() - std::f64::consts::FRAC_PI_4).abs() < 1e-6);

        // Enable IK with target override at (1.5, 1.0) (root at 0.5, 0 -> reachable!).
        placement.ik_targets.insert("reach".into(), Vec2::new(1.5, 1.0));
        let meshes = rig2d_placement_meshes(&placement);
        let (_, m, _, _) = &meshes[0];
        // Vertex 1 & 2 were at local arm tip (x=1, y=±0.1 in arm space), so midpoint is ~(1.5, 1.0).
        let mid_y = 0.5 * (m.vertices[1].pos[1] + m.vertices[2].pos[1]);
        let mid_x = 0.5 * (m.vertices[1].pos[0] + m.vertices[2].pos[0]);
        assert!((mid_x - 1.5).abs() < 1e-3 && (mid_y - 1.0).abs() < 1e-3, "IK tip ({mid_x}, {mid_y})");
        let _ = LinkId(0);
    }
}
