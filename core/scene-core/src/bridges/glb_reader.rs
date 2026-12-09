//! Lean pure-Rust glTF 2.0 `.glb` reader for export roundtrip verification.
//!
//! Parses meshes, primitives (positions, normals, UVs, joints, weights, indices),
//! node hierarchy, skins (joints + inverse bind matrices), and embedded textures —
//! without legacy VRM0/VRM1 character runtime bloat.

use glam::Mat4;

#[derive(Debug, Clone)]
pub struct GltfTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct GltfPrimitive {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tangents: Vec<[f32; 4]>,
    pub uvs: Vec<[f32; 2]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub material_name: String,
}

#[derive(Debug, Clone)]
pub struct GltfMesh {
    pub name: String,
    pub primitives: Vec<GltfPrimitive>,
}

#[derive(Debug, Clone)]
pub struct GltfNode {
    pub name: String,
    pub mesh_idx: Option<usize>,
    pub skin_idx: Option<usize>,
    pub children: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct GltfSkin {
    pub joints: Vec<usize>,
    pub inverse_bind_matrices: Vec<Mat4>,
}

#[derive(Debug, Clone)]
pub struct LoadedGltfModel {
    pub cache_id: String,
    pub nodes: Vec<GltfNode>,
    pub meshes: Vec<GltfMesh>,
    pub skins: Vec<GltfSkin>,
    pub textures: Vec<GltfTexture>,
}

impl LoadedGltfModel {
    pub fn load_from_bytes(bytes: &[u8], cache_id: &str) -> Result<Self, String> {
        let (doc, buffers, images) = gltf::import_slice(bytes)
            .map_err(|e| format!("Failed to parse glTF/GLB '{}': {}", cache_id, e))?;

        let textures = images
            .into_iter()
            .map(|img| {
                let rgba = match img.format {
                    gltf::image::Format::R8G8B8A8 => img.pixels,
                    gltf::image::Format::R8G8B8 => img
                        .pixels
                        .chunks_exact(3)
                        .flat_map(|c| [c[0], c[1], c[2], 255])
                        .collect(),
                    gltf::image::Format::R8 => img
                        .pixels
                        .into_iter()
                        .flat_map(|v| [v, v, v, 255])
                        .collect(),
                    gltf::image::Format::R8G8 => img
                        .pixels
                        .chunks_exact(2)
                        .flat_map(|c| [c[0], c[1], 0, 255])
                        .collect(),
                    _ => vec![255u8; (img.width * img.height * 4) as usize],
                };
                GltfTexture {
                    width: img.width,
                    height: img.height,
                    rgba,
                }
            })
            .collect();

        let nodes = doc
            .nodes()
            .map(|n| GltfNode {
                name: n.name().unwrap_or("").to_string(),
                mesh_idx: n.mesh().map(|m| m.index()),
                skin_idx: n.skin().map(|s| s.index()),
                children: n.children().map(|c| c.index()).collect(),
            })
            .collect();

        let meshes = doc
            .meshes()
            .map(|m| {
                let primitives = m
                    .primitives()
                    .map(|p| {
                        let reader = p.reader(|b| Some(&buffers[b.index()].0[..]));
                        let positions: Vec<[f32; 3]> = reader
                            .read_positions()
                            .map(|it| it.collect())
                            .unwrap_or_default();
                        let normals: Vec<[f32; 3]> = reader
                            .read_normals()
                            .map(|it| it.collect())
                            .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
                        let tangents: Vec<[f32; 4]> = reader
                            .read_tangents()
                            .map(|it| it.collect())
                            .unwrap_or_default();
                        let uvs: Vec<[f32; 2]> = reader
                            .read_tex_coords(0)
                            .map(|tc| tc.into_f32().collect())
                            .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
                        let joints: Vec<[u16; 4]> = reader
                            .read_joints(0)
                            .map(|j| j.into_u16().collect())
                            .unwrap_or_default();
                        let weights: Vec<[f32; 4]> = reader
                            .read_weights(0)
                            .map(|w| w.into_f32().collect())
                            .unwrap_or_default();
                        let indices: Vec<u32> = reader
                            .read_indices()
                            .map(|idx| idx.into_u32().collect())
                            .unwrap_or_else(|| (0..positions.len() as u32).collect());
                        let material_name = p.material().name().unwrap_or("").to_string();
                        GltfPrimitive {
                            positions,
                            normals,
                            tangents,
                            uvs,
                            joints,
                            weights,
                            indices,
                            material_name,
                        }
                    })
                    .collect();
                GltfMesh {
                    name: m.name().unwrap_or("").to_string(),
                    primitives,
                }
            })
            .collect();

        let skins = doc
            .skins()
            .map(|s| {
                let joints: Vec<usize> = s.joints().map(|j| j.index()).collect();
                let reader = s.reader(|b| Some(&buffers[b.index()].0[..]));
                let inverse_bind_matrices: Vec<Mat4> = reader
                    .read_inverse_bind_matrices()
                    .map(|it| it.map(|cols| Mat4::from_cols_array_2d(&cols)).collect())
                    .unwrap_or_else(|| vec![Mat4::IDENTITY; joints.len()]);
                GltfSkin {
                    joints,
                    inverse_bind_matrices,
                }
            })
            .collect();

        Ok(Self {
            cache_id: cache_id.to_string(),
            nodes,
            meshes,
            skins,
            textures,
        })
    }
}
