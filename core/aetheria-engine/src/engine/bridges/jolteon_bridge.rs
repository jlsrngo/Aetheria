//! Jolteon CPU/WASM Offline Lookdev, Visual Oracle & Spatial BVH4 Bridge (`jolteon_bridge.rs`).
//!
//! Connects vendored internal pure-Rust CPU/WASM crates `core/jolteon-{ir,bvh,cpu}`
//! (`MIT License`, Copyright (c) 2026 Jolteon contributors, commit `138fa41`) directly to
//! `aetheria-engine` via native `jolteon-ir::Scene` construction (zero GLB serialize/parse round-trip)
//! and 4-wide SIMD `BVH4` ray picking.

use aetheria_render::camera::Camera3D;
use aetheria_render::mesh::MeshData;
use jolteon_bvh::SceneBvh;
use jolteon_cpu::{render_scene, RenderOutput};
use jolteon_ir::{
    CameraProjection, Mat4 as JMat4, Material as JMaterial, MaterialTextures as JMaterialTextures,
    Mesh as JMesh, OpenPbrParams, Ray as JRay, RenderConfig, RenderEngineKind, Scene, SceneObject,
    Texture2D as JTexture2D, ToneMapper, Vec2 as JVec2, Vec3 as JVec3,
};

/// One evaluated 3D part + optional Material Core baked PBR maps fed directly into `jolteon-ir::Scene`
/// without any intermediate `.glb` serialization or PNG encode/decode round-trip.
pub struct DirectJolteonPart<'a> {
    pub name: &'a str,
    pub mesh: &'a MeshData,
    /// Display sRGB RGBA base color.
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub baked_maps: Option<&'a material_core::BakedMaterialMaps>,
}

#[inline]
fn srgb_to_linear_f32(c: f32) -> f32 {
    let x = c.clamp(0.0, 1.0);
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn apply_camera_to_jolteon_scene(scene: &mut Scene, width: u32, height: u32, camera: Option<&Camera3D>) {
    let aspect = (width.max(32) as f32) / (height.max(32) as f32);
    if let Some(cam) = camera {
        let dir_len = (cam.target - cam.eye).length();
        if dir_len > 1e-4 && cam.eye.is_finite() && cam.target.is_finite() {
            let y2z = JMat4::yup_to_zup();
            scene.camera.pos = y2z.transform_point(JVec3::new(cam.eye.x, cam.eye.y, cam.eye.z));
            scene.camera.target =
                y2z.transform_point(JVec3::new(cam.target.x, cam.target.y, cam.target.z));
            let up_z = y2z.transform_vector(JVec3::new(cam.up.x, cam.up.y, cam.up.z));
            scene.camera.up = if up_z.len() > 1e-5 {
                up_z.normalize()
            } else {
                JVec3::Z
            };
            scene.camera.fov_y_deg = cam.fov_deg.clamp(10.0, 120.0);
            scene.camera.z_near = cam.near.max(1e-3);
            scene.camera.z_far = cam.far.max(scene.camera.z_near + 1.0);
            scene.camera.projection = if let Some(oh) = cam.ortho_height {
                CameraProjection::Orthographic {
                    ortho_scale: oh.max(0.05),
                }
            } else {
                CameraProjection::Perspective
            };
            return;
        }
    }
    let bounds = scene.hero_bounds(false, 0);
    scene.camera.frame_aabb(bounds, 0.72, 32.0, 22.0, aspect);
}

/// Renders evaluated Y-up [`MeshData`] parts + Material Core [`material_core::BakedMaterialMaps`]
/// directly via `jolteon-ir::Scene` + `jolteon-cpu` (zero GLB serialize/parse round-trip!).
pub fn render_parts_direct_offline_cpu(
    parts: &[DirectJolteonPart<'_>],
    width: u32,
    height: u32,
    path_traced: bool,
    spp: u32,
    camera: Option<&Camera3D>,
    transparent_bg: bool,
) -> Result<RenderOutput, String> {
    let mut scene = Scene::default();
    let y2z = JMat4::yup_to_zup();
    let mut added_any = false;

    for (obj_idx, part) in parts.iter().enumerate() {
        if part.mesh.vertices.is_empty() || part.mesh.indices.len() < 3 {
            continue;
        }

        // Convert Y-up MeshData buffers straight into Jolteon Z-up Mesh
        let mut positions = Vec::with_capacity(part.mesh.vertices.len());
        let mut normals = Vec::with_capacity(part.mesh.vertices.len());
        let mut uvs = Vec::with_capacity(part.mesh.vertices.len());
        let mut tangents = Vec::with_capacity(part.mesh.vertices.len());
        for v in &part.mesh.vertices {
            positions.push(y2z.transform_point(JVec3::new(v.pos[0], v.pos[1], v.pos[2])));
            let nz = y2z.transform_vector(JVec3::new(v.normal[0], v.normal[1], v.normal[2]));
            normals.push(if nz.len() > 1e-6 { nz.normalize() } else { JVec3::Z });
            uvs.push(JVec2::new(v.uv[0], v.uv[1]));
            let tz = y2z.transform_vector(JVec3::new(v.tangent[0], v.tangent[1], v.tangent[2]));
            let tn = if tz.len() > 1e-6 { tz.normalize() } else { JVec3::X };
            tangents.push([tn.x, tn.y, tn.z, if v.tangent[3] < 0.0 { -1.0 } else { 1.0 }]);
        }

        let indices: Vec<[u32; 3]> = part
            .mesh
            .indices
            .chunks_exact(3)
            .filter_map(|c| {
                let (a, b, c2) = (c[0] as usize, c[1] as usize, c[2] as usize);
                if a < positions.len() && b < positions.len() && c2 < positions.len() {
                    Some([c[0], c[1], c[2]])
                } else {
                    None
                }
            })
            .collect();
        if indices.is_empty() {
            continue;
        }

        // Build OpenPBR material + direct RGBA8 texture bindings (no PNG encode/decode!)
        let mut pbr = OpenPbrParams {
            base_color: if part.baked_maps.is_some() {
                [1.0, 1.0, 1.0]
            } else {
                [
                    srgb_to_linear_f32(part.base_color[0]),
                    srgb_to_linear_f32(part.base_color[1]),
                    srgb_to_linear_f32(part.base_color[2]),
                ]
            },
            base_metalness: part.metallic.clamp(0.0, 1.0),
            specular_roughness: part.roughness.clamp(0.04, 1.0),
            opacity: part.base_color[3].clamp(0.0, 1.0),
            ..OpenPbrParams::default()
        };
        let em_max = part.emissive[0].max(part.emissive[1]).max(part.emissive[2]);
        if em_max > 1e-4 {
            pbr.emission_color = part.emissive;
            pbr.emission_luminance = 1.0;
        }

        let mut textures = JMaterialTextures::new();
        if let Some(maps) = part.baked_maps {
            if maps.albedo.width > 0 && maps.albedo.height > 0 && !maps.albedo.pixels.is_empty() {
                let tid = scene.add_texture(JTexture2D::from_rgba8(
                    format!("{}_albedo", part.name),
                    maps.albedo.width,
                    maps.albedo.height,
                    maps.albedo.pixels.clone(),
                    true,
                ));
                textures.base_color = Some(tid);
            }
            if maps.orm.width > 0 && maps.orm.height > 0 && !maps.orm.pixels.is_empty() {
                let tid = scene.add_texture(JTexture2D::from_rgba8(
                    format!("{}_orm", part.name),
                    maps.orm.width,
                    maps.orm.height,
                    maps.orm.pixels.clone(),
                    false,
                ));
                textures.metallic_roughness = Some(tid);
                textures.occlusion = Some(tid);
            }
            if maps.normal.width > 0 && maps.normal.height > 0 && !maps.normal.pixels.is_empty() {
                let tid = scene.add_texture(JTexture2D::from_rgba8(
                    format!("{}_normal", part.name),
                    maps.normal.width,
                    maps.normal.height,
                    maps.normal.pixels.clone(),
                    false,
                ));
                textures.normal = Some(tid);
            }
            if let Some(ref em) = maps.emissive {
                if em.width > 0 && em.height > 0 && !em.pixels.is_empty() {
                    let tid = scene.add_texture(JTexture2D::from_rgba8(
                        format!("{}_emissive", part.name),
                        em.width,
                        em.height,
                        em.pixels.clone(),
                        true,
                    ));
                    textures.emissive = Some(tid);
                    pbr.emission_color = [1.0, 1.0, 1.0];
                    pbr.emission_luminance = 1.0;
                }
            }
        }

        let mut mat = JMaterial::from_pbr(part.name, pbr);
        mat.textures = textures;
        let mat_idx = scene.add_material(mat);

        let tri_materials = vec![mat_idx; indices.len()];
        let jm = JMesh {
            name: part.name.to_string(),
            positions,
            normals,
            uvs,
            tangents,
            indices,
            tri_materials,
            ..JMesh::default()
        };
        let mesh_idx = scene.add_mesh(jm);
        let mut obj = SceneObject::new((obj_idx + 1) as u32, part.name, mesh_idx);
        obj.material_override = Some(mat_idx);
        scene.add_object(obj);
        added_any = true;
    }

    if !added_any {
        return Err("[CHECK] Jolteon bridge: scene contained no renderable meshes".into());
    }

    apply_camera_to_jolteon_scene(&mut scene, width, height, camera);

    let cfg = RenderConfig {
        width: width.clamp(32, 1024),
        height: height.clamp(32, 1024),
        engine: if path_traced {
            RenderEngineKind::Path
        } else {
            RenderEngineKind::Fast
        },
        spp: spp.clamp(1, 64),
        tonemap: ToneMapper::Agx,
        transparent_bg,
        ..RenderConfig::default()
    };

    Ok(render_scene(&scene, &cfg))
}

/// Spatial ray-picking across named evaluated [`MeshData`] parts using Jolteon's authoritative
/// 16-bin SAH `BVH4` + Woop (2013) watertight `Tri4SoA` + 4-wide SIMD accelerator (`jolteon-bvh`).
pub fn pick_meshes_with_jolteon_bvh(
    named_meshes: &[(&str, &MeshData)],
    ray_origin: glam::Vec3,
    ray_dir: glam::Vec3,
) -> Option<(String, f32)> {
    let dir = ray_dir.normalize_or_zero();
    if dir.length_squared() < 1e-8 || named_meshes.is_empty() {
        return None;
    }
    let mut scene = Scene::default();
    let mut added_any = false;
    for &(name, mesh_data) in named_meshes {
        if mesh_data.vertices.is_empty() || mesh_data.indices.len() < 3 {
            continue;
        }
        let positions: Vec<JVec3> = mesh_data
            .vertices
            .iter()
            .map(|v| JVec3::new(v.pos[0], v.pos[1], v.pos[2]))
            .collect();
        let indices: Vec<[u32; 3]> = mesh_data
            .indices
            .chunks_exact(3)
            .filter_map(|c| {
                let (a, b, c2) = (c[0] as usize, c[1] as usize, c[2] as usize);
                if a < positions.len() && b < positions.len() && c2 < positions.len() {
                    Some([c[0], c[1], c[2]])
                } else {
                    None
                }
            })
            .collect();
        if indices.is_empty() {
            continue;
        }
        let mut jm = JMesh {
            name: name.to_string(),
            positions,
            indices,
            ..JMesh::default()
        };
        jm.recompute_bounds();
        let mesh_idx = scene.add_mesh(jm);
        scene.add_object(SceneObject::new(0, name, mesh_idx));
        added_any = true;
    }
    if !added_any {
        return None;
    }
    let bvh = SceneBvh::build(&scene, false, 0);
    let ray = JRay::new(
        JVec3::new(ray_origin.x, ray_origin.y, ray_origin.z),
        JVec3::new(dir.x, dir.y, dir.z),
        1e-4,
        f32::INFINITY,
    );
    let hit = bvh.intersect_closest(&ray)?;
    let tri = bvh.tris.get(hit.tri_idx as usize)?;
    let obj = scene.objects.get(tri.obj_idx as usize)?;
    Some((obj.name.clone(), hit.t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::forma_bridge::{poly_mesh_to_mesh_data, Dialect, FormaSceneSession};

    #[test]
    fn jolteon_bridge_renders_forma_scene_directly_without_glb_roundtrip() {
        let mut session = FormaSceneSession::new();
        session
            .eval_script(
                Dialect::Pipe,
                r#"
                pedestal = box(0.8, 0.8, 0.2) | bevel("all", w=0.02, segs=2) | move(0, 0, 0.1) | mat(name="stone", color=(0.72, 0.70, 0.66), metallic=0.05, roughness=0.7)
                orb = sphere(r=0.25, segs=20) | on(pedestal) | mat(name="gold", color=(0.90, 0.72, 0.30), metallic=0.85, roughness=0.25)
                "#,
                true,
            )
            .expect("forma scene eval");

        let ped_poly = session.get_poly_part("pedestal").expect("pedestal");
        let orb_poly = session.get_poly_part("orb").expect("orb");
        let ped_mesh = poly_mesh_to_mesh_data(&ped_poly);
        let orb_mesh = poly_mesh_to_mesh_data(&orb_poly);

        let parts = vec![
            DirectJolteonPart {
                name: "pedestal",
                mesh: &ped_mesh,
                base_color: [0.72, 0.70, 0.66, 1.0],
                metallic: 0.05,
                roughness: 0.7,
                emissive: [0.0; 3],
                baked_maps: None,
            },
            DirectJolteonPart {
                name: "orb",
                mesh: &orb_mesh,
                base_color: [0.90, 0.72, 0.30, 1.0],
                metallic: 0.85,
                roughness: 0.25,
                emissive: [0.0; 3],
                baked_maps: None,
            },
        ];

        let out = render_parts_direct_offline_cpu(&parts, 128, 96, false, 1, None, false)
            .expect("jolteon direct offline cpu render");
        assert_eq!(out.rgba8.len(), 128 * 96 * 4);
        assert!(!out.summary.is_empty());
        assert_eq!(out.audit.nan_count, 0);
        assert!(!out.audit.objects.is_empty(), "audit={:?}", out.audit);

        let cam_front = Camera3D {
            eye: glam::Vec3::new(0.0, 0.7, 2.2),
            target: glam::Vec3::new(0.0, 0.3, 0.0),
            up: glam::Vec3::Y,
            fov_deg: 40.0,
            near: 0.05,
            far: 50.0,
            roll_deg: 0.0,
            ortho_height: None,
        };
        let cam_side = Camera3D {
            eye: glam::Vec3::new(2.2, 1.2, 0.2),
            ..cam_front
        };
        let r_front =
            render_parts_direct_offline_cpu(&parts, 96, 96, false, 1, Some(&cam_front), false)
                .expect("front cam");
        let r_side =
            render_parts_direct_offline_cpu(&parts, 96, 96, false, 1, Some(&cam_side), false)
                .expect("side cam");
        assert_ne!(
            r_front.rgba8, r_side.rgba8,
            "Jolteon must honor caller Camera3D rather than overriding with fixed frame_aabb"
        );
    }
}
