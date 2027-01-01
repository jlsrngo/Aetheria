use crate::film::project_registry::{resolve_active_dir_from_request, resolve_active_film_root};
use crate::paths::contains_path;
use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use base64::Engine as _;
use glam::{Mat4, Vec3};
use render_gpu::{
    derive_cel_shadow, encode_rgba_png, DrawItem, DrawKind, MeshData, NprV3Settings, RenderProfile,
    Vertex,
};
use scene_core::scene_registry::{
    build_studio_camera, compute_frame_target_yup, scene_registry, with_cached_rig_renderer,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, UNIX_EPOCH};

const FLOOR_MESH_KEY: u64 = 0xAE74_E12A_F100_0001;
const FLOOR_GRID_TEX_KEY: u64 = 0xAE74_E12A_F100_0002;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportModelEntry {
    pub name: String,
    pub path: String,
    pub relative_path: String,
    pub bytes: u64,
    pub modified_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportPartInfo {
    pub name: String,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub base_color: [f32; 4],
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportRenderRequest {
    #[serde(default)]
    pub model_path: Option<String>,
    #[serde(default)]
    pub scene_id: Option<String>,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default = "default_orbit")]
    pub orbit_deg: f32,
    #[serde(default = "default_pitch")]
    pub pitch_deg: f32,
    #[serde(default)]
    pub distance: Option<f32>,
    #[serde(default)]
    pub pan: [f32; 2],
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default = "default_true")]
    pub show_floor: bool,
    #[serde(default)]
    pub hidden_parts: Vec<usize>,
    #[serde(default)]
    pub view_preset: Option<String>,
    #[serde(default)]
    pub focus_parts: Vec<String>,
    #[serde(default)]
    pub background_color: Option<[f32; 4]>,
    #[serde(default)]
    pub silhouette_mode: bool,
}

fn default_width() -> u32 {
    720
}

fn default_height() -> u32 {
    540
}

fn default_orbit() -> f32 {
    35.0
}

fn default_pitch() -> f32 {
    18.0
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct ViewportRenderOutput {
    pub png_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub model_name: String,
    pub model_path: String,
    pub parts: Vec<ViewportPartInfo>,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub bounds_center: [f32; 3],
    pub bounds_radius: f32,
    pub suggested_distance: f32,
    pub render_ms: u64,
    pub adapter_summary: String,
}

#[derive(Clone)]
struct CachedGlbPrim {
    mesh_key: u64,
    mesh: MeshData,
    model: Mat4,
    base_color: [f32; 4],
    roughness: f32,
    metallic: f32,
    emissive: [f32; 3],
    alpha_cutoff: f32,
    alpha_blend: bool,
    double_sided: bool,
    texture_key: Option<u64>,
    world_min: Vec3,
    world_max: Vec3,
}

#[derive(Clone)]
struct CachedGlbTexture {
    key: u64,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

#[derive(Clone)]
struct CachedGlbScene {
    cache_stamp: (u64, u64),
    model_name: String,
    prims: Vec<CachedGlbPrim>,
    textures: Vec<CachedGlbTexture>,
    parts: Vec<ViewportPartInfo>,
    vertex_count: usize,
    triangle_count: usize,
    bounds_min: Vec3,
    bounds_max: Vec3,
}

fn glb_cache() -> &'static Mutex<HashMap<String, CachedGlbScene>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedGlbScene>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn linear_to_srgb_channel(c: f32) -> f32 {
    let x = c.clamp(0.0, 1.0);
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

fn linear_rgba_to_srgb(c: [f32; 4]) -> [f32; 4] {
    [
        linear_to_srgb_channel(c[0]),
        linear_to_srgb_channel(c[1]),
        linear_to_srgb_channel(c[2]),
        c[3].clamp(0.0, 1.0),
    ]
}

fn hash_u64<T: Hash>(value: &T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

fn file_stamp(path: &Path) -> (u64, u64) {
    let meta = std::fs::metadata(path).ok();
    let bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mod_ms = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    (bytes, mod_ms)
}

fn scan_models_dir(root: &Path, current: &Path, acc: &mut Vec<ViewportModelEntry>, depth: usize) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if name.starts_with('.') || name == "node_modules" || name == "target" {
                continue;
            }
            scan_models_dir(root, &path, acc, depth + 1);
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "glb" | "gltf" | "vrm") {
            continue;
        }
        let (bytes, modified_ms) = file_stamp(&path);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("model.glb")
            .to_string();
        let relative_path = path
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| name.clone());
        acc.push(ViewportModelEntry {
            name,
            path: path.to_string_lossy().to_string(),
            relative_path,
            bytes,
            modified_ms,
        });
    }
}

pub fn list_workspace_models(ws_root: &Path) -> Vec<ViewportModelEntry> {
    let mut scan_roots = vec![ws_root.to_path_buf()];
    if let Some(film_dir) = resolve_active_film_root(ws_root) {
        if film_dir != ws_root {
            scan_roots.insert(0, film_dir);
        }
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for base in &scan_roots {
        for sub in ["models", "3d", "assets", "public", "output", "export"] {
            let dir = base.join(sub);
            if dir.is_dir() {
                let mut found = Vec::new();
                scan_models_dir(base, &dir, &mut found, 0);
                for item in found {
                    if seen.insert(item.path.clone()) {
                        out.push(item);
                    }
                }
            }
        }
        let mut top_found = Vec::new();
        scan_models_dir(base, base, &mut top_found, 4);
        for item in top_found {
            if seen.insert(item.path.clone()) {
                out.push(item);
            }
        }
    }
    out.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then_with(|| a.name.cmp(&b.name)));
    out
}

fn build_blender_grid_texture(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let center = size as i32 / 2;
    let major_step = (size / 8).max(1) as i32;
    let minor_step = (major_step / 4).max(1);
    for y in 0..size as i32 {
        for x in 0..size as i32 {
            let mut c = [104.0f32, 105.0, 109.0];
            let dx_c = (x - center).abs();
            let dy_c = (y - center).abs();
            let on_minor = (x % minor_step == 0) || (y % minor_step == 0);
            let on_major = (x % major_step == 0) || (y % major_step == 0);
            if on_minor {
                c = [118.0, 120.0, 124.0];
            }
            if on_major {
                c = [138.0, 140.0, 146.0];
            }
            if dy_c <= 1 {
                c = [196.0, 82.0, 82.0];
            } else if dx_c <= 1 {
                c = [82.0, 132.0, 206.0];
            }
            let idx = ((y as u32 * size + x as u32) * 4) as usize;
            rgba[idx] = c[0] as u8;
            rgba[idx + 1] = c[1] as u8;
            rgba[idx + 2] = c[2] as u8;
            rgba[idx + 3] = 255;
        }
    }
    rgba
}

fn build_floor_mesh(size: f32, y: f32) -> MeshData {
    let h = size * 0.5;
    MeshData {
        vertices: vec![
            Vertex {
                pos: [-h, y, -h],
                normal: [0.0, 1.0, 0.0],
                smooth_normal: [0.0, 1.0, 0.0],
                uv: [0.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            Vertex {
                pos: [h, y, -h],
                normal: [0.0, 1.0, 0.0],
                smooth_normal: [0.0, 1.0, 0.0],
                uv: [1.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            Vertex {
                pos: [h, y, h],
                normal: [0.0, 1.0, 0.0],
                smooth_normal: [0.0, 1.0, 0.0],
                uv: [1.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            Vertex {
                pos: [-h, y, h],
                normal: [0.0, 1.0, 0.0],
                smooth_normal: [0.0, 1.0, 0.0],
                uv: [0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
        ],
        indices: vec![0, 2, 1, 0, 3, 2],
    }
}

fn collect_node_transforms(
    node: &gltf::Node<'_>,
    parent: Mat4,
    out: &mut Vec<(usize, String, Mat4)>,
) {
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    let world = parent * local;
    if let Some(mesh) = node.mesh() {
        let label = node
            .name()
            .filter(|s| !s.is_empty())
            .or_else(|| mesh.name().filter(|s| !s.is_empty()))
            .unwrap_or("")
            .to_string();
        out.push((mesh.index(), label, world));
    }
    for child in node.children() {
        collect_node_transforms(&child, world, out);
    }
}

fn load_and_cache_glb(path: &Path) -> Result<CachedGlbScene, String> {
    let canon = std::fs::canonicalize(path)
        .map_err(|e| format!("Cannot access 3D model '{}': {e}", path.display()))?;
    let key_str = canon.to_string_lossy().to_string();
    let stamp = file_stamp(&canon);

    if let Ok(cache) = glb_cache().lock() {
        if let Some(hit) = cache.get(&key_str) {
            if hit.cache_stamp == stamp {
                return Ok(hit.clone());
            }
        }
    }

    let bytes = std::fs::read(&canon)
        .map_err(|e| format!("Failed reading 3D model '{}': {e}", canon.display()))?;
    let (doc, buffers, images) = gltf::import_slice(&bytes)
        .map_err(|e| format!("Failed parsing glTF/GLB '{}': {e}", canon.display()))?;

    let textures: Vec<CachedGlbTexture> = images
        .into_iter()
        .enumerate()
        .map(|(idx, img)| {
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
            CachedGlbTexture {
                key: hash_u64(&(&key_str, "tex", idx, stamp.1)),
                width: img.width.max(1),
                height: img.height.max(1),
                rgba,
            }
        })
        .collect();

    let mut mesh_instances: Vec<(usize, String, Mat4)> = Vec::new();
    if let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) {
        for node in scene.nodes() {
            collect_node_transforms(&node, Mat4::IDENTITY, &mut mesh_instances);
        }
    } else {
        for mesh in doc.meshes() {
            let label = mesh.name().unwrap_or("").to_string();
            mesh_instances.push((mesh.index(), label, Mat4::IDENTITY));
        }
    }

    let meshes: Vec<gltf::Mesh<'_>> = doc.meshes().collect();
    let mut prims = Vec::new();
    let mut parts = Vec::new();
    let mut total_verts = 0usize;
    let mut total_tris = 0usize;
    let mut bounds_min = Vec3::splat(f32::INFINITY);
    let mut bounds_max = Vec3::splat(f32::NEG_INFINITY);

    for (inst_idx, (mesh_idx, node_label, world)) in mesh_instances.into_iter().enumerate() {
        let Some(mesh) = meshes.get(mesh_idx) else {
            continue;
        };
        let mesh_name = if !node_label.is_empty() {
            node_label
        } else {
            mesh.name()
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("Part {}", inst_idx + 1))
        };

        for (prim_idx, prim) in mesh.primitives().enumerate() {
            let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let positions: Vec<[f32; 3]> = reader
                .read_positions()
                .map(|it| it.collect())
                .unwrap_or_default();
            if positions.is_empty() {
                continue;
            }
            let indices: Vec<u32> = reader
                .read_indices()
                .map(|idx| idx.into_u32().collect())
                .unwrap_or_else(|| (0..positions.len() as u32).collect());
            if indices.len() < 3 {
                continue;
            }
            let normals: Vec<[f32; 3]> = reader
                .read_normals()
                .map(|it| it.collect())
                .unwrap_or_else(|| {
                    let mut nrm = vec![Vec3::ZERO; positions.len()];
                    for tri in indices.chunks_exact(3) {
                        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                        if i0 < positions.len() && i1 < positions.len() && i2 < positions.len() {
                            let p0 = Vec3::from_array(positions[i0]);
                            let p1 = Vec3::from_array(positions[i1]);
                            let p2 = Vec3::from_array(positions[i2]);
                            let fnrm = (p1 - p0).cross(p2 - p0);
                            nrm[i0] += fnrm;
                            nrm[i1] += fnrm;
                            nrm[i2] += fnrm;
                        }
                    }
                    nrm.into_iter()
                        .map(|n| {
                            let v = n.normalize_or_zero();
                            if v.length_squared() > 1e-6 {
                                v.to_array()
                            } else {
                                [0.0, 1.0, 0.0]
                            }
                        })
                        .collect()
                });
            let uvs: Vec<[f32; 2]> = reader
                .read_tex_coords(0)
                .map(|tc| tc.into_f32().collect())
                .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
            let tangents: Vec<[f32; 4]> = reader
                .read_tangents()
                .map(|it| it.collect())
                .unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 1.0]; positions.len()]);

            let mut vertices = Vec::with_capacity(positions.len());
            let mut prim_min = Vec3::splat(f32::INFINITY);
            let mut prim_max = Vec3::splat(f32::NEG_INFINITY);
            for i in 0..positions.len() {
                let p = positions[i];
                let wp = (world * Vec3::from_array(p).extend(1.0)).truncate();
                if wp.is_finite() {
                    bounds_min = bounds_min.min(wp);
                    bounds_max = bounds_max.max(wp);
                    prim_min = prim_min.min(wp);
                    prim_max = prim_max.max(wp);
                }
                let n = normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
                vertices.push(Vertex {
                    pos: p,
                    normal: n,
                    smooth_normal: n,
                    uv: uvs.get(i).copied().unwrap_or([0.0, 0.0]),
                    tangent: tangents.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 1.0]),
                });
            }
            if !prim_min.x.is_finite() || !prim_max.x.is_finite() {
                prim_min = Vec3::ZERO;
                prim_max = Vec3::ZERO;
            }
            let mut mesh_data = MeshData { vertices, indices };
            mesh_data.compute_welded_smooth_normals();

            let mat = prim.material();
            let pbr = mat.pbr_metallic_roughness();
            let base_color = pbr.base_color_factor();
            let roughness = pbr.roughness_factor();
            let metallic = pbr.metallic_factor();
            let emissive = mat.emissive_factor();
            let double_sided = mat.double_sided();
            let (alpha_cutoff, alpha_blend) = match mat.alpha_mode() {
                gltf::material::AlphaMode::Opaque => (-1.0, false),
                gltf::material::AlphaMode::Mask => (mat.alpha_cutoff().unwrap_or(0.5), false),
                gltf::material::AlphaMode::Blend => (-1.0, true),
            };
            let tex_key = pbr
                .base_color_texture()
                .and_then(|info| textures.get(info.texture().source().index()))
                .map(|t| t.key);

            let part_name = if prim_idx == 0 {
                mesh_name.clone()
            } else {
                format!("{mesh_name} ({})", prim_idx + 1)
            };
            let v_count = mesh_data.vertices.len();
            let t_count = mesh_data.indices.len() / 3;
            total_verts += v_count;
            total_tris += t_count;
            parts.push(ViewportPartInfo {
                name: part_name.clone(),
                vertex_count: v_count,
                triangle_count: t_count,
                base_color,
            });
            prims.push(CachedGlbPrim {
                mesh_key: hash_u64(&(&key_str, "mesh", mesh_idx, prim_idx, stamp.1)),
                mesh: mesh_data,
                model: world,
                base_color,
                roughness,
                metallic,
                emissive,
                alpha_cutoff,
                alpha_blend,
                double_sided,
                texture_key: tex_key,
                world_min: prim_min,
                world_max: prim_max,
            });
        }
    }

    if prims.is_empty() {
        return Err(format!(
            "3D model '{}' contains no renderable triangle meshes",
            canon.display()
        ));
    }

    if !bounds_min.x.is_finite() || !bounds_max.x.is_finite() {
        bounds_min = Vec3::splat(-0.5);
        bounds_max = Vec3::splat(0.5);
    }

    let model_name = canon
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("model.glb")
        .to_string();

    let scene = CachedGlbScene {
        cache_stamp: stamp,
        model_name,
        prims,
        textures,
        parts,
        vertex_count: total_verts,
        triangle_count: total_tris,
        bounds_min,
        bounds_max,
    };

    if let Ok(mut cache) = glb_cache().lock() {
        if cache.len() >= 12 {
            if let Some(first_key) = cache.keys().next().cloned() {
                cache.remove(&first_key);
            }
        }
        cache.insert(key_str, scene.clone());
    }

    Ok(scene)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewportRenderMode {
    Legacy,
    NprV2,
    NprV3,
    Pbr,
    Clay,
    Stylized,
}

fn parse_profile(raw: Option<&str>) -> (RenderProfile, ViewportRenderMode) {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("pbr") | Some("realistic") | Some("sss") => {
            (RenderProfile::NprV3, ViewportRenderMode::Pbr)
        }
        Some("clay") | Some("matcap") | Some("sculpt") => {
            (RenderProfile::NprV3, ViewportRenderMode::Clay)
        }
        Some("stylized") | Some("anime") | Some("soft") => {
            (RenderProfile::NprV3, ViewportRenderMode::Stylized)
        }
        Some("npr_v3") | Some("nprv3") => (RenderProfile::NprV3, ViewportRenderMode::NprV3),
        Some("legacy") => (RenderProfile::Legacy, ViewportRenderMode::Legacy),
        _ => (RenderProfile::NprV2, ViewportRenderMode::NprV2),
    }
}

fn build_viewport_npr_v3_settings(mode: ViewportRenderMode) -> Option<NprV3Settings> {
    match mode {
        ViewportRenderMode::Pbr => Some(NprV3Settings {
            outline_width_px: 0.0,
            outline_width_scale: Some(0.0),
            rim_strength: Some(0.0),
            shade_steps: 0,
            ssao_strength: 0.34,
            ibl_sky_tint: [0.85, 0.88, 0.94],
            ibl_intensity: 0.16,
            sss_strength: 0.35,
            sss_radius: 0.85,
            agx_tonemap: false,
            pcss_softness: 0.45,
            ..NprV3Settings::default()
        }),
        ViewportRenderMode::Clay => Some(NprV3Settings {
            outline_width_px: 0.0,
            outline_width_scale: Some(0.0),
            rim_strength: Some(0.0),
            shade_steps: 0,
            ssao_strength: 0.34,
            ibl_sky_tint: [0.92, 0.88, 0.84],
            ibl_intensity: 0.14,
            sss_strength: 0.0,
            agx_tonemap: false,
            pcss_softness: 0.45,
            ..NprV3Settings::default()
        }),
        ViewportRenderMode::Stylized => Some(NprV3Settings {
            outline_width_px: 0.45,
            outline_width_scale: Some(1.0),
            outline_darken: 0.36,
            outline_ink_hex: None,
            crease_deg: 72.0,
            albedo_edge_thresh: 0.96,
            rim_strength: Some(0.0),
            shade_steps: 0,
            ssao_strength: 0.24,
            ibl_sky_tint: [1.0, 0.94, 0.86],
            ibl_intensity: 0.12,
            sss_strength: 0.30,
            sss_radius: 0.75,
            agx_tonemap: false,
            pcss_softness: 0.65,
            ..NprV3Settings::default()
        }),
        _ => None,
    }
}

fn resolve_view_preset(preset: Option<&str>, orbit_deg: f32, pitch_deg: f32) -> (f32, f32) {
    match preset.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("front") => (0.0, 0.0),
        Some("back") | Some("rear") => (180.0, 0.0),
        Some("left") => (-90.0, 0.0),
        Some("right") | Some("side") => (90.0, 0.0),
        Some("top") => (0.0, 88.0),
        Some("bottom") => (0.0, -85.0),
        Some("iso") | Some("hero") | Some("three_quarter") => (35.0, 18.0),
        _ => (orbit_deg, pitch_deg),
    }
}

fn compute_focus_bounds(
    scene: &CachedGlbScene,
    focus_parts: &[String],
) -> (Vec3, Vec3) {
    if focus_parts.is_empty() {
        return (scene.bounds_min, scene.bounds_max);
    }
    let needles: Vec<String> = focus_parts
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if needles.is_empty() {
        return (scene.bounds_min, scene.bounds_max);
    }
    let mut fmin = Vec3::splat(f32::INFINITY);
    let mut fmax = Vec3::splat(f32::NEG_INFINITY);
    let mut matched = false;
    for (idx, part) in scene.parts.iter().enumerate() {
        let pname = part.name.to_ascii_lowercase();
        if needles.iter().any(|n| pname == *n || pname.contains(n.as_str())) {
            if let Some(prim) = scene.prims.get(idx) {
                fmin = fmin.min(prim.world_min);
                fmax = fmax.max(prim.world_max);
                matched = true;
            }
        }
    }
    if matched && fmin.x.is_finite() && fmax.x.is_finite() {
        (fmin, fmax)
    } else {
        (scene.bounds_min, scene.bounds_max)
    }
}

pub fn render_viewport_frame(req: &ViewportRenderRequest) -> Result<ViewportRenderOutput, String> {
    let t0 = Instant::now();
    let width = req.width.clamp(128, 1280);
    let height = req.height.clamp(128, 1280);
    let (profile, mode) = parse_profile(req.profile.as_deref());
    let smooth_settings = build_viewport_npr_v3_settings(mode);
    let (orbit_deg, pitch_deg) =
        resolve_view_preset(req.view_preset.as_deref(), req.orbit_deg, req.pitch_deg);
    let clear_color = req.background_color.unwrap_or(if req.silhouette_mode {
        [0.98, 0.98, 0.98, 1.0]
    } else {
        [0.24, 0.24, 0.25, 1.0]
    });
    let light_dir = if mode == ViewportRenderMode::Stylized {
        Vec3::new(-0.38, 0.58, 0.72).normalize()
    } else {
        Vec3::new(0.42, 0.72, 0.56).normalize()
    };

    if let Some(ref model_path) = req.model_path {
        let p = Path::new(model_path);
        if !p.is_file() {
            return Err(format!("3D model file not found: {}", p.display()));
        }
        let scene = load_and_cache_glb(p)?;
        let (bmin, bmax) = compute_focus_bounds(&scene, &req.focus_parts);
        let center = (bmin + bmax) * 0.5;
        let extent = (bmax - bmin).max(Vec3::splat(0.1));
        let radius = (extent.length() * 0.5).max(0.08);
        let suggested_distance = (radius * 2.75).clamp(0.45, 12.0);
        let dist = req.distance.unwrap_or(suggested_distance).clamp(0.35, 24.0);
        let camera = build_studio_camera(
            orbit_deg,
            Some(pitch_deg),
            Some(dist.clamp(0.35, 12.0)),
            Some(req.pan),
            center,
        );

        let mut draw_items = Vec::with_capacity(scene.prims.len() + 1);
        let (rgba, adapter_summary) = with_cached_rig_renderer(|renderer| {
            renderer.set_render_profile(profile);
            renderer.set_npr_v3_settings(smooth_settings.clone());

            if !req.silhouette_mode {
                for tex in &scene.textures {
                    if !renderer.has_texture(tex.key) {
                        renderer.upload_rgba_texture(tex.key, tex.width, tex.height, &tex.rgba);
                    }
                }
            }

            if req.show_floor && !req.silhouette_mode {
                let floor_size = (radius * 8.0).clamp(4.0, 40.0);
                let floor_mesh = build_floor_mesh(floor_size, scene.bounds_min.y - 0.002);
                renderer.upload_mesh(FLOOR_MESH_KEY, &floor_mesh);
                if !renderer.has_texture(FLOOR_GRID_TEX_KEY) {
                    let grid_rgba = build_blender_grid_texture(512);
                    renderer.upload_rgba_texture(FLOOR_GRID_TEX_KEY, 512, 512, &grid_rgba);
                }
                draw_items.push(DrawItem {
                    mesh_key: FLOOR_MESH_KEY,
                    model: Mat4::IDENTITY,
                    base_color: [0.95, 0.95, 0.97, 1.0],
                    shadow_color: [0.68, 0.70, 0.74, 1.0],
                    outline_color: [0.0, 0.0, 0.0, 1.0],
                    outline_width: 0.0,
                    rim_strength: 0.0,
                    fog_strength: 0.52,
                    texture_key: Some(FLOOR_GRID_TEX_KEY),
                    kind: DrawKind::MToonNoOutline,
                    double_sided: true,
                    ..DrawItem::default()
                });
            }

            let hidden_set: HashSet<usize> = req.hidden_parts.iter().copied().collect();
            for (idx, prim) in scene.prims.iter().enumerate() {
                if hidden_set.contains(&idx) {
                    continue;
                }
                if !renderer.has_mesh(prim.mesh_key) {
                    renderer.upload_mesh(prim.mesh_key, &prim.mesh);
                }
                let (base_color, shadow_color, outline_width, rim_strength, tex_key, kind, rough, metal) =
                    if req.silhouette_mode {
                        (
                            [0.12, 0.12, 0.14, 1.0],
                            [0.12, 0.12, 0.14, 1.0],
                            0.0,
                            0.0,
                            None,
                            DrawKind::MToonNoOutline,
                            1.0,
                            0.0,
                        )
                    } else if mode == ViewportRenderMode::Clay {
                        let clay = [0.48, 0.49, 0.51, 1.0];
                        let clay_shadow = [0.14, 0.15, 0.17, 1.0];
                        (
                            clay,
                            clay_shadow,
                            0.0,
                            0.0,
                            None,
                            DrawKind::ToonNoOutline,
                            0.38,
                            0.08,
                        )
                    } else if mode == ViewportRenderMode::Pbr
                        || mode == ViewportRenderMode::Stylized
                    {
                        let soft_shadow = [
                            prim.base_color[0] * 0.34,
                            prim.base_color[1] * 0.29,
                            prim.base_color[2] * 0.27,
                            1.0,
                        ];
                        let k = if mode == ViewportRenderMode::Stylized {
                            if prim.texture_key.is_some() {
                                DrawKind::MToon
                            } else {
                                DrawKind::Toon
                            }
                        } else if prim.texture_key.is_some() {
                            DrawKind::MToonNoOutline
                        } else {
                            DrawKind::ToonNoOutline
                        };
                        (
                            prim.base_color,
                            soft_shadow,
                            0.0,
                            0.0,
                            prim.texture_key,
                            k,
                            prim.roughness.max(0.28),
                            prim.metallic,
                        )
                    } else {
                        let srgb_base = linear_rgba_to_srgb(prim.base_color);
                        let shadow = derive_cel_shadow(srgb_base);
                        let lifted_shadow = [
                            (srgb_base[0] * 0.62 + shadow[0] * 0.38).min(1.0),
                            (srgb_base[1] * 0.62 + shadow[1] * 0.38).min(1.0),
                            (srgb_base[2] * 0.62 + shadow[2] * 0.38).min(1.0),
                            1.0,
                        ];
                        let k = if prim.texture_key.is_some() {
                            DrawKind::MToon
                        } else {
                            DrawKind::Toon
                        };
                        let ow = if profile == RenderProfile::Legacy {
                            0.0
                        } else {
                            (radius * 0.0032).clamp(0.001, 0.008)
                        };
                        (
                            srgb_base,
                            lifted_shadow,
                            ow,
                            0.28,
                            prim.texture_key,
                            k,
                            prim.roughness,
                            prim.metallic,
                        )
                    };
                let pbr_mode_flag = if req.silhouette_mode {
                    1.0
                } else if mode == ViewportRenderMode::Stylized {
                    3.0
                } else if mode == ViewportRenderMode::Clay {
                    2.0
                } else {
                    1.0
                };
                draw_items.push(DrawItem {
                    mesh_key: prim.mesh_key,
                    model: prim.model,
                    base_color,
                    shadow_color,
                    outline_color: [0.08, 0.08, 0.09, 1.0],
                    outline_width,
                    rim_strength,
                    fog_strength: 0.0,
                    texture_key: tex_key,
                    kind,
                    object_id: (idx + 1) as u32,
                    alpha_cutoff: prim.alpha_cutoff,
                    double_sided: prim.double_sided,
                    alpha_blend: prim.alpha_blend,
                    pbr_factors: [
                        rough,
                        metal,
                        if prim.alpha_blend { 1.0 } else { 0.0 },
                        pbr_mode_flag,
                    ],
                    emissive_factor: if req.silhouette_mode {
                        [0.0, 0.0, 0.0]
                    } else {
                        prim.emissive
                    },
                    ..DrawItem::default()
                });
            }

            let pixels =
                renderer.render_frame_rgba(width, height, clear_color, light_dir, &camera, &draw_items)?;
            Ok((pixels, renderer.adapter_summary().to_string()))
        })?;

        let png_bytes = encode_rgba_png(width, height, rgba)?;
        return Ok(ViewportRenderOutput {
            png_bytes,
            width,
            height,
            model_name: scene.model_name,
            model_path: model_path.clone(),
            parts: scene.parts,
            vertex_count: scene.vertex_count,
            triangle_count: scene.triangle_count,
            bounds_center: center.to_array(),
            bounds_radius: radius,
            suggested_distance,
            render_ms: t0.elapsed().as_millis() as u64,
            adapter_summary,
        });
    }

    if let Some(ref scene_id) = req.scene_id {
        let mut reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get_mut(scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{scene_id}'"))?;
        scene.render_profile = Some(profile);
        let frame_for_cam = scene.evaluate_at(0.0)?;
        let auto_target = compute_frame_target_yup(&frame_for_cam);
        let camera = build_studio_camera(
            orbit_deg,
            Some(pitch_deg),
            req.distance.or(Some(3.1)),
            Some(req.pan),
            auto_target,
        );
        let (rgba, adapter_summary) = with_cached_rig_renderer(|renderer| {
            renderer.set_render_profile(profile);
            renderer.set_npr_v3_settings(smooth_settings.clone());
            let (_frame, pixels, sum) = scene.render_frame_with_backend(
                scene_core::unified_scene::RenderBackend::AetheriaWgpu,
                Some(renderer),
                width,
                height,
                &camera,
                0.0,
                clear_color,
                light_dir,
            )?;
            Ok((
                pixels,
                sum.unwrap_or_else(|| renderer.adapter_summary().to_string()),
            ))
        })?;
        let parts: Vec<ViewportPartInfo> = frame_for_cam
            .parts
            .iter()
            .map(|(name, part)| ViewportPartInfo {
                name: name.clone(),
                vertex_count: part.mesh_data.vertices.len(),
                triangle_count: part.mesh_data.indices.len() / 3,
                base_color: [0.78, 0.78, 0.80, 1.0],
            })
            .collect();
        let vertex_count: usize = parts.iter().map(|p| p.vertex_count).sum();
        let triangle_count: usize = parts.iter().map(|p| p.triangle_count).sum();
        let png_bytes = encode_rgba_png(width, height, rgba)?;
        return Ok(ViewportRenderOutput {
            png_bytes,
            width,
            height,
            model_name: scene_id.clone(),
            model_path: String::new(),
            parts,
            vertex_count,
            triangle_count,
            bounds_center: auto_target.to_array(),
            bounds_radius: 1.0,
            suggested_distance: 3.1,
            render_ms: t0.elapsed().as_millis() as u64,
            adapter_summary,
        });
    }

    Err("No modelPath or sceneId provided for viewport render".to_string())
}

pub async fn handle_viewport_models(
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let active_dir = resolve_active_dir_from_request(&q, &headers);
    let models = tokio::task::spawn_blocking(move || {
        let Some(ws) = active_dir else {
            return Vec::new();
        };
        list_workspace_models(&ws)
    })
    .await
    .unwrap_or_default();
    Json(json!({ "success": true, "data": models }))
}

pub async fn handle_viewport_render(
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(mut req): Json<ViewportRenderRequest>,
) -> impl IntoResponse {
    if let Some(ref model_path) = req.model_path {
        if let Some(ws) = resolve_active_dir_from_request(&q, &headers) {
            let candidate = if Path::new(model_path).is_absolute() {
                PathBuf::from(model_path)
            } else {
                ws.join(model_path)
            };
            if !contains_path(&ws, &candidate) {
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({ "success": false, "error": "Model path is outside active workspace" })),
                )
                    .into_response();
            }
            req.model_path = Some(candidate.to_string_lossy().to_string());
        }
    }

    let res = tokio::task::spawn_blocking(move || render_viewport_frame(&req)).await;
    match res {
        Ok(Ok(out)) => {
            let png_base64 = base64::engine::general_purpose::STANDARD.encode(&out.png_bytes);
            (
                StatusCode::OK,
                Json(json!({
                    "success": true,
                    "data": {
                        "pngBase64": png_base64,
                        "width": out.width,
                        "height": out.height,
                        "modelName": out.model_name,
                        "modelPath": out.model_path,
                        "parts": out.parts,
                        "vertexCount": out.vertex_count,
                        "triangleCount": out.triangle_count,
                        "boundsCenter": out.bounds_center,
                        "boundsRadius": out.bounds_radius,
                        "suggestedDistance": out.suggested_distance,
                        "renderMs": out.render_ms,
                        "adapterSummary": out.adapter_summary,
                    }
                })),
            )
                .into_response()
        }
        Ok(Err(err)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "success": false, "error": err })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Viewport worker failed: {e}") })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_blender_golden_chair_parity() {
        let model_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/debug/models/chair_001.glb");
        if !model_path.is_file() {
            return;
        }
        let req_all = ViewportRenderRequest {
            model_path: Some(model_path.to_string_lossy().to_string()),
            scene_id: None,
            width: 800,
            height: 600,
            orbit_deg: 35.0,
            pitch_deg: 18.0,
            distance: None,
            pan: [0.0, 0.0],
            profile: Some("npr_v2".to_string()),
            show_floor: true,
            hidden_parts: Vec::new(),
            view_preset: None,
            focus_parts: Vec::new(),
            background_color: None,
            silhouette_mode: false,
        };
        let out_all = render_viewport_frame(&req_all).expect("render all parts");
        assert_eq!(out_all.parts.len(), 9, "expected 9 chair nodes");
        assert!(
            out_all.parts.iter().any(|p| p.name == "seat")
                && out_all.parts.iter().any(|p| p.name == "back_top")
                && out_all.parts.iter().any(|p| p.name == "leg_fr"),
            "expected distinct glTF node names, got: {:?}",
            out_all.parts.iter().map(|p| &p.name).collect::<Vec<_>>()
        );
        assert!((out_all.bounds_radius - 0.591).abs() < 0.05);

        let img = image::load_from_memory(&out_all.png_bytes)
            .expect("decode png")
            .to_rgba8();
        let corner = img.get_pixel(8, 8);
        assert!(
            corner[0] >= 50 && corner[1] >= 50 && corner[2] >= 50,
            "studio backdrop too dark: {:?}",
            corner
        );

        let mut req_hide = req_all;
        req_hide.hidden_parts = vec![6];
        let out_hide = render_viewport_frame(&req_hide).expect("render with hidden seat");
        assert_ne!(
            out_all.png_bytes, out_hide.png_bytes,
            "hiding part index 6 (seat) must visibly change the rendered frame"
        );

        let out_file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/debug/aetheria_chair_preview.png");
        let _ = std::fs::write(&out_file, &out_all.png_bytes);
    }

    #[test]
    fn viewport_silhouette_and_preset_framing() {
        let model_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/debug/models/chair_001.glb");
        if !model_path.is_file() {
            return;
        }
        let base = ViewportRenderRequest {
            model_path: Some(model_path.to_string_lossy().to_string()),
            scene_id: None,
            width: 320,
            height: 240,
            orbit_deg: 35.0,
            pitch_deg: 18.0,
            distance: None,
            pan: [0.0, 0.0],
            profile: Some("npr_v2".to_string()),
            show_floor: true,
            hidden_parts: Vec::new(),
            view_preset: Some("front".to_string()),
            focus_parts: Vec::new(),
            background_color: None,
            silhouette_mode: true,
        };
        let out_sil = render_viewport_frame(&base).expect("render silhouette");
        let img = image::load_from_memory(&out_sil.png_bytes)
            .expect("decode silhouette png")
            .to_rgba8();
        let corner = img.get_pixel(4, 4);
        assert!(
            corner[0] >= 245 && corner[1] >= 245 && corner[2] >= 245,
            "expected clean light silhouette backdrop, got {:?}",
            corner
        );

        let mut top_req = base.clone();
        top_req.view_preset = Some("top".to_string());
        let out_top = render_viewport_frame(&top_req).expect("render top preset");
        assert_ne!(out_sil.png_bytes, out_top.png_bytes);

        let mut focus_req = base;
        focus_req.focus_parts = vec!["seat".to_string()];
        let out_focus = render_viewport_frame(&focus_req).expect("render focused seat");
        assert!(
            out_focus.bounds_radius < out_sil.bounds_radius,
            "expected focused bounds ({}) < full bounds ({})",
            out_focus.bounds_radius,
            out_sil.bounds_radius
        );
    }

    #[test]
    fn parse_profile_supports_pbr_and_clay_smooth_modes() {
        let (p_pbr, m_pbr) = parse_profile(Some("pbr"));
        assert_eq!(p_pbr, RenderProfile::NprV3);
        assert_eq!(m_pbr, ViewportRenderMode::Pbr);
        let cfg_pbr = build_viewport_npr_v3_settings(m_pbr).expect("pbr settings");
        assert_eq!(cfg_pbr.outline_width_px, 0.0);
        assert_eq!(cfg_pbr.shade_steps, 0);
        assert!(cfg_pbr.sss_strength > 0.0);
        assert!(cfg_pbr.ssao_strength > 0.15 && cfg_pbr.ssao_strength <= 0.35);

        let (p_clay, m_clay) = parse_profile(Some("clay"));
        assert_eq!(p_clay, RenderProfile::NprV3);
        assert_eq!(m_clay, ViewportRenderMode::Clay);
        let cfg_clay = build_viewport_npr_v3_settings(m_clay).expect("clay settings");
        assert_eq!(cfg_clay.outline_width_px, 0.0);
        assert_eq!(cfg_clay.shade_steps, 0);
        assert_eq!(cfg_clay.sss_strength, 0.0);
        assert!(cfg_clay.ssao_strength > 0.15 && cfg_clay.ssao_strength <= 0.35);

        let (p_sty, m_sty) = parse_profile(Some("stylized"));
        assert_eq!(p_sty, RenderProfile::NprV3);
        assert_eq!(m_sty, ViewportRenderMode::Stylized);
        let cfg_sty = build_viewport_npr_v3_settings(m_sty).expect("stylized settings");
        assert!(cfg_sty.outline_width_px > 0.0 && cfg_sty.outline_width_px <= 1.0);
        assert_eq!(cfg_sty.shade_steps, 0);
        assert!(cfg_sty.outline_ink_hex.is_none());
        assert!(cfg_sty.ssao_strength > 0.15 && cfg_sty.ssao_strength <= 0.30);

        let (p_def, m_def) = parse_profile(None);
        assert_eq!(p_def, RenderProfile::NprV2);
        assert_eq!(m_def, ViewportRenderMode::NprV2);
        assert!(build_viewport_npr_v3_settings(m_def).is_none());
    }
}
