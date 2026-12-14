//! Rig2D -> UnifiedScene -> render-gpu bridge (kernel B4): a
//! [`Rig2dPlacement`] binds a BoneDry 2D rig (FK pose + skinned 2D
//! meshes) into the 3D scene with a full 3D transform. Evaluation runs
//! the rigging owner's `evaluate_fk_2d` + `deform_skinned_mesh_2d` and
//! converts deformed 2D positions into renderer `MeshData` drawn
//! through the standard mesh pipeline (lighting/depth for free).

use render_gpu::mesh::{MeshData, Vertex};
use rigging::core::{JointId, Rig2D, Transform2D};
use std::collections::HashMap;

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
            color: [1.0, 1.0, 1.0, 1.0],
        }
    }
}

/// Deforms every skinned mesh of the placement and converts it to
/// renderer-local `MeshData` (2D XY plane, +Z normal) plus the model
/// matrix. Billboard rotation is applied by the caller at render time.
pub fn rig2d_placement_meshes(
    placement: &Rig2dPlacement,
) -> Vec<(String, MeshData, glam::Mat4, [f32; 4])> {
    let poses = rigging::solve::evaluate_fk_2d(
        &placement.rig,
        placement.root_pose,
        &placement.joint_values,
    );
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
}
