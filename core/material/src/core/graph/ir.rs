//! Declarative Material Intermediate Representation (`ir.rs`).
//!
//! Domain-agnostic composable node DAG validated into a topological evaluation plan.
//! All object semantics and presets live in external JSON data rather than Rust enums.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Supported IR schema version.
pub const MATERIAL_IR_VERSION: u32 = 1;

/// Polymorphic value used for parameters and node constants (`Scalar` or linear RGB / XYZ `Vec3`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Scalar(f32),
    Vec3([f32; 3]),
}

impl ParamValue {
    pub fn as_scalar(self) -> f32 {
        match self {
            ParamValue::Scalar(v) => v,
            ParamValue::Vec3(c) => 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2],
        }
    }

    pub fn as_vec3(self) -> [f32; 3] {
        match self {
            ParamValue::Scalar(v) => [v, v, v],
            ParamValue::Vec3(c) => c,
        }
    }

    pub fn is_finite(self) -> bool {
        match self {
            ParamValue::Scalar(v) => v.is_finite(),
            ParamValue::Vec3(c) => c.iter().all(|x| x.is_finite()),
        }
    }
}

/// Input reference inside a node: literal scalar, literal vec3, or upstream node id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NodeInput {
    Scalar(f32),
    Vec3([f32; 3]),
    Node(String),
}

impl NodeInput {
    pub fn referenced_node(&self) -> Option<&str> {
        match self {
            NodeInput::Node(id) => Some(id.as_str()),
            _ => None,
        }
    }

    pub fn is_finite(&self) -> bool {
        match self {
            NodeInput::Scalar(v) => v.is_finite(),
            NodeInput::Vec3(c) => c.iter().all(|x| x.is_finite()),
            NodeInput::Node(_) => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordSpace {
    #[default]
    Object3d,
    World3d,
    Uv,
    Triplanar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttrKind {
    Position,
    Normal,
    Uv,
    AxisHeight,
    BoundaryDist,
    Curvature,
    Ao,
    EdgeWear,
    TagMask,
    BentNormal,
    Thickness,
    WorldNormal,
    MatId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseKind {
    Value,
    #[default]
    Perlin,
    Worley,
    Ridged,
    Multifractal,
    HeteroTerrain,
    Wave,
    Gabor,
    Brick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellMode {
    #[default]
    F1,
    F2MinusF1,
    CellId,
    /// K-MAT13 Blender Voronoi Smooth F1 (polynomial smooth-min, Cycles formula).
    SmoothF1,
    /// K-MAT13 Blender Voronoi Distance to Edge (exact Cycles algorithm).
    DistanceToEdge,
    /// K-MAT13 Blender Voronoi N-Sphere Radius.
    NSphereRadius,
}

/// Blender Gradient Texture types (`SHD_BLEND_*`, K-MAT13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientTextureKind {
    #[default]
    Linear,
    Quadratic,
    Easing,
    Diagonal,
    Radial,
    QuadraticSphere,
    Spherical,
}

/// Layer Weight output selector (K-MAT12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerWeightOutput {
    #[default]
    Facing,
    Fresnel,
}

/// Geometry node output selector (K-MAT12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeometryOutput {
    Position,
    #[default]
    Normal,
    TrueNormal,
    Incoming,
    Parametric,
    Backfacing,
    Pointiness,
}

/// Light Path node output selector (K-MAT12; bake context = camera ray).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightPathOutput {
    #[default]
    IsCameraRay,
    IsShadowRay,
    IsDiffuseRay,
    IsGlossyRay,
    IsSingularRay,
    IsReflectionRay,
    IsTransmissionRay,
    RayLength,
    RayDepth,
}

/// Object Info node output selector (K-MAT12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectInfoOutput {
    #[default]
    Location,
    Color,
    Alpha,
    Index,
    Random,
}

/// Camera Data node output selector (K-MAT12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraOutput {
    #[default]
    ViewVector,
    ViewZDepth,
    ViewDistance,
}

/// Texture Coordinate node output selector (K-MAT12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TexCoordOutput {
    #[default]
    Generated,
    Normal,
    Uv,
    Object,
    Camera,
    Window,
    Reflection,
}

/// Tangent node axis (K-MAT12 radial modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TangentAxis {
    X,
    Y,
    #[default]
    Z,
}

/// Normal Map node space (K-MAT14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormalMapSpace {
    #[default]
    Tangent,
    Object,
    World,
}

/// Vector Transform node space (Blender ShaderNodeVectorTransform).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformSpace {
    #[default]
    World,
    Object,
    Camera,
}

/// Vector Transform node vector kind (Blender ShaderNodeVectorTransform).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorTransformKind {
    Point,
    #[default]
    Vector,
    Normal,
}

/// Hair Info node output selector (K-MAT12; bake context = no strands).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HairInfoOutput {
    #[default]
    IsStrand,
    Intercept,
    Length,
    Thickness,
    TangentNormal,
    Random,
}

/// Particle Info node output (`MAT-08`, Blender `ShaderNodeParticleInfo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleInfoOutput {
    #[default]
    Index,
    Random,
    Age,
    Lifetime,
    Location,
    Size,
    Velocity,
    AngularVelocity,
}

/// Point Info node output (`MAT-08`, Blender `ShaderNodePointInfo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointInfoOutput {
    #[default]
    Position,
    Radius,
    Random,
}

/// Image Texture projection modes (K-MAT13; Blender `image_projection`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageProjection {
    #[default]
    Flat,
    Box,
    Sphere,
    Tube,
}

/// Image Texture extension modes (K-MAT13; Blender `image_extension`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageExtension {
    #[default]
    Repeat,
    Extend,
    Clip,
    Mirror,
}

/// Environment Texture projection modes (`MAT-03`, Blender `ShaderNodeTexEnvironment`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvProjection {
    #[default]
    Equirectangular,
    MirrorBall,
}

/// Image Texture interpolation modes (K-MAT13; Smart falls back to Linear
/// without a mipmap pyramid — documented deviation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageInterp {
    #[default]
    Linear,
    Closest,
    Cubic,
    Smart,
}

/// One UDIM tile image buffer (`MAT-06`, tile keys `1001 + u + v * 10`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImageUdimTile {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[f32; 3]>,
    #[serde(default)]
    pub alpha: Vec<f32>,
}

/// Embedded raster for the Image Texture node (linear/sRGB RGB + optional alpha/path/UDIM, `MAT-06`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImageTextureData {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[f32; 3]>,
    /// Optional per-texel alpha (`len == width * height`, empty = opaque 1.0).
    #[serde(default)]
    pub alpha: Vec<f32>,
    /// Optional source file path or datablock name.
    #[serde(default)]
    pub source_path: Option<String>,
    /// Explicit OCIO color space tag (e.g. `"sRGB"`, `"Non-Color"`, `"Linear"`).
    #[serde(default)]
    pub colorspace: Option<String>,
    /// Optional Blender UDIM tiles (`1001..`).
    #[serde(default)]
    pub udim_tiles: BTreeMap<u32, ImageUdimTile>,
    #[serde(default)]
    pub projection: ImageProjection,
    #[serde(default)]
    pub extension: ImageExtension,
    #[serde(default)]
    pub interpolation: ImageInterp,
    /// Decode texels from sRGB (Blender default color space for color maps).
    #[serde(default = "default_true_img")]
    pub srgb: bool,
    /// Box projection blend factor (0 = hard triplanar seams).
    #[serde(default)]
    pub blend: f32,
}

impl ImageTextureData {
    /// Resolves `$F` / `$F4` / `####` frame tokens in `source_path` (`MAT-06`).
    pub fn resolve_source_path(&self, frame: Option<u32>) -> Option<String> {
        let raw = self.source_path.as_deref()?;
        let f = frame.unwrap_or(1);
        let mut out = raw.replace("$F4", &format!("{f:04}"));
        out = out.replace("$F", &f.to_string());
        if out.contains("####") {
            out = out.replace("####", &format!("{f:04}"));
        }
        Some(out)
    }

    /// Loads `pixels` and `alpha` from `source_path` when `pixels` is empty (`MAT-06`).
    /// Supports PNG/standard formats via `image` crate, Radiance `.hdr` (RGBE), and OpenEXR `.exr` natively.
    pub fn load_from_source_path(&mut self, frame: Option<u32>) -> Result<(), String> {
        let path = self
            .resolve_source_path(frame)
            .ok_or_else(|| "[CHECK] image_texture: missing source_path".to_string())?;
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".hdr") {
            let bytes = std::fs::read(&path)
                .map_err(|e| format!("[CHECK] image_texture: failed to read HDR '{path}': {e}"))?;
            let (w, h, pixels) = decode_radiance_hdr(&bytes)
                .map_err(|e| format!("[CHECK] image_texture: invalid HDR '{path}': {e}"))?;
            self.width = w;
            self.height = h;
            self.alpha = vec![1.0; pixels.len()];
            self.pixels = pixels;
            return Ok(());
        }
        if lower.ends_with(".exr") {
            let (w, h, pixels, alpha) = decode_exr_file(&path)
                .map_err(|e| format!("[CHECK] image_texture: invalid EXR '{path}': {e}"))?;
            self.width = w;
            self.height = h;
            self.pixels = pixels;
            self.alpha = alpha;
            return Ok(());
        }
        let img = image::open(&path)
            .map_err(|e| format!("[CHECK] image_texture: failed to load '{path}': {e}"))?;
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        if w == 0 || h == 0 {
            return Err(format!("[CHECK] image_texture '{path}' has zero dimensions"));
        }
        let non_color = self
            .colorspace
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case("Non-Color") || c.eq_ignore_ascii_case("Linear"));
        let decode_srgb = self.srgb && !non_color;
        let to_lin = |u: u8| -> f32 {
            let x = u as f32 / 255.0;
            if !decode_srgb {
                x
            } else if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        let mut pixels = Vec::with_capacity((w as usize) * (h as usize));
        let mut alpha = Vec::with_capacity((w as usize) * (h as usize));
        for p in rgba.pixels() {
            pixels.push([to_lin(p[0]), to_lin(p[1]), to_lin(p[2])]);
            alpha.push(p[3] as f32 / 255.0);
        }
        self.width = w;
        self.height = h;
        self.pixels = pixels;
        self.alpha = alpha;
        Ok(())
    }

    /// Builds a box-filtered mipmap pyramid down to 1x1 for `Smart` filtering (`MAT-06`).
    pub fn generate_mip_pyramid(&self) -> Vec<(u32, u32, Vec<[f32; 3]>)> {
        if self.width == 0 || self.height == 0 || self.pixels.is_empty() {
            return Vec::new();
        }
        let mut levels = vec![(self.width, self.height, self.pixels.clone())];
        while let Some((pw, ph, prev)) = levels.last() {
            if *pw <= 1 && *ph <= 1 {
                break;
            }
            let nw = (*pw / 2).max(1);
            let nh = (*ph / 2).max(1);
            let mut next = Vec::with_capacity((nw as usize) * (nh as usize));
            for y in 0..nh {
                for x in 0..nw {
                    let sx0 = (x * 2).min(*pw - 1) as usize;
                    let sx1 = (x * 2 + 1).min(*pw - 1) as usize;
                    let sy0 = (y * 2).min(*ph - 1) as usize;
                    let sy1 = (y * 2 + 1).min(*ph - 1) as usize;
                    let w_u = *pw as usize;
                    let c00 = prev[sy0 * w_u + sx0];
                    let c10 = prev[sy0 * w_u + sx1];
                    let c01 = prev[sy1 * w_u + sx0];
                    let c11 = prev[sy1 * w_u + sx1];
                    next.push([
                        0.25 * (c00[0] + c10[0] + c01[0] + c11[0]),
                        0.25 * (c00[1] + c10[1] + c01[1] + c11[1]),
                        0.25 * (c00[2] + c10[2] + c01[2] + c11[2]),
                    ]);
                }
            }
            levels.push((nw, nh, next));
        }
        levels
    }
}

fn decode_exr_file(path: &str) -> Result<(u32, u32, Vec<[f32; 3]>, Vec<f32>), String> {
    use exr::prelude::*;
    let image = read_first_rgba_layer_from_file(
        path,
        |resolution, _| {
            let count = resolution.width() * resolution.height();
            (
                resolution.width(),
                resolution.height(),
                vec![[0.0f32; 3]; count],
                vec![1.0f32; count],
            )
        },
        |(w, _h, rgb, alpha), position, (r, g, b, a): (f32, f32, f32, f32)| {
            let idx = position.y() * *w + position.x();
            if idx < rgb.len() {
                rgb[idx] = [r, g, b];
                alpha[idx] = a;
            }
        },
    )
    .map_err(|e| format!("{e}"))?;
    let (w, h, pixels, alpha) = image.layer_data.channel_data.pixels;
    if w == 0 || h == 0 {
        return Err("zero EXR dimensions".into());
    }
    Ok((w as u32, h as u32, pixels, alpha))
}

fn decode_radiance_hdr(data: &[u8]) -> Result<(u32, u32, Vec<[f32; 3]>), String> {
    let mut pos = 0usize;
    let mut found_format = false;
    while pos < data.len() {
        let line_end = data[pos..]
            .iter()
            .position(|&b| b == b'\n')
            .map(|p| pos + p)
            .unwrap_or(data.len());
        let line = std::str::from_utf8(&data[pos..line_end])
            .unwrap_or("")
            .trim_end_matches('\r');
        pos = (line_end + 1).min(data.len());
        if line.is_empty() {
            break;
        }
        if line.starts_with("FORMAT=") && line.contains("32-bit_rle_rgbe") {
            found_format = true;
        }
    }
    if !found_format {
        return Err("missing FORMAT=32-bit_rle_rgbe header".into());
    }
    let res_end = data[pos..]
        .iter()
        .position(|&b| b == b'\n')
        .map(|p| pos + p)
        .unwrap_or(data.len());
    let res_line = std::str::from_utf8(&data[pos..res_end])
        .map_err(|_| "invalid resolution line".to_string())?
        .trim();
    pos = (res_end + 1).min(data.len());
    let parts: Vec<&str> = res_line.split_whitespace().collect();
    if parts.len() != 4 {
        return Err(format!("invalid HDR resolution '{res_line}'"));
    }
    let h: usize = parts[1].parse().map_err(|_| "bad HDR height".to_string())?;
    let w: usize = parts[3].parse().map_err(|_| "bad HDR width".to_string())?;
    if w == 0 || h == 0 {
        return Err("zero HDR dimensions".into());
    }
    let mut scanline = vec![[0u8; 4]; w];
    let mut pixels = Vec::with_capacity(w * h);
    let rgbe_to_rgb = |c: [u8; 4]| -> [f32; 3] {
        if c[3] == 0 {
            [0.0, 0.0, 0.0]
        } else {
            let f = 2.0f32.powi(c[3] as i32 - 128 - 8);
            [c[0] as f32 * f, c[1] as f32 * f, c[2] as f32 * f]
        }
    };
    for _y in 0..h {
        if pos + 4 > data.len() {
            return Err("truncated HDR scanline".into());
        }
        if data[pos] == 2 && data[pos + 1] == 2 && (((data[pos + 2] as usize) << 8) | data[pos + 3] as usize) == w {
            pos += 4;
            for ch in 0..4 {
                let mut x = 0usize;
                while x < w {
                    if pos >= data.len() {
                        return Err("truncated HDR RLE".into());
                    }
                    let count = data[pos] as usize;
                    pos += 1;
                    if count > 128 {
                        let run = count - 128;
                        if pos >= data.len() || x + run > w {
                            return Err("invalid HDR RLE run".into());
                        }
                        let val = data[pos];
                        pos += 1;
                        for k in 0..run {
                            scanline[x + k][ch] = val;
                        }
                        x += run;
                    } else {
                        if count == 0 || pos + count > data.len() || x + count > w {
                            return Err("invalid HDR RLE literal".into());
                        }
                        for k in 0..count {
                            scanline[x + k][ch] = data[pos + k];
                        }
                        pos += count;
                        x += count;
                    }
                }
            }
        } else {
            for px in &mut scanline {
                if pos + 4 > data.len() {
                    return Err("truncated raw HDR scanline".into());
                }
                *px = [data[pos], data[pos + 1], data[pos + 2], data[pos + 3]];
                pos += 4;
            }
        }
        for &px in &scanline {
            pixels.push(rgbe_to_rgb(px));
        }
    }
    Ok((w as u32, h as u32, pixels))
}

fn default_true_img() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Linear,
    Radial,
    Mirror,
    AlongBoundary,
}

fn default_radial_sides() -> f32 {
    6.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum SdfShape {
    Circle {
        center: [f32; 2],
        radius: f32,
    },
    Segment {
        a: [f32; 2],
        b: [f32; 2],
        radius: f32,
    },
    Box {
        center: [f32; 2],
        half_extents: [f32; 2],
        #[serde(default)]
        round: f32,
    },
    Polygon {
        points: Vec<[f32; 2]>,
    },
    Bezier {
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
        width: f32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SdfFrame {
    Uv {
        #[serde(default)]
        origin: [f32; 2],
        #[serde(default = "default_uv_scale")]
        scale: [f32; 2],
    },
    Anchored {
        #[serde(default = "default_anchor_point")]
        point: [f32; 3],
        #[serde(default = "default_anchor_up")]
        up: [f32; 3],
        #[serde(default)]
        normal: Option<[f32; 3]>,
        #[serde(default = "default_anchored_scale")]
        scale: [f32; 2],
        #[serde(default)]
        point_param: Option<String>,
        #[serde(default)]
        up_param: Option<String>,
        #[serde(default)]
        normal_param: Option<String>,
        #[serde(default)]
        scale_param: Option<String>,
    },
}

fn default_uv_scale() -> [f32; 2] {
    [1.0, 1.0]
}

fn default_anchor_point() -> [f32; 3] {
    [0.0, 0.0, 0.0]
}

fn default_anchor_up() -> [f32; 3] {
    [0.0, 1.0, 0.0]
}

fn default_anchored_scale() -> [f32; 2] {
    [0.18, 0.18]
}

/// Procedural checkerboard texture output (`MAT-03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureColorOrFac {
    #[default]
    Color,
    Fac,
}

/// Wave Texture wave geometry (`MAT-03`, Blender `SHD_WAVE_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveType {
    #[default]
    Bands,
    Rings,
}

/// Wave Texture directional profile axis (`MAT-03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveDirection {
    #[default]
    X,
    Y,
    Z,
    Diagonal,
    Spherical,
}

/// Wave Texture periodic waveform profile (`MAT-03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveProfile {
    #[default]
    Sin,
    Saw,
    Tri,
}

/// Gabor Texture dimensionality (`MAT-03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GaborType {
    #[default]
    Dim2,
    Dim3,
}

fn default_scale_five() -> f32 {
    5.0
}

fn default_brick_mortar() -> f32 {
    0.02
}

fn default_brick_mortar_smooth() -> f32 {
    0.1
}

fn default_brick_width() -> f32 {
    0.5
}

fn default_brick_row_height() -> f32 {
    0.25
}

fn default_brick_freq() -> u32 {
    2
}

fn default_squash_one() -> f32 {
    1.0
}

fn default_wave_detail() -> f32 {
    2.0
}

fn default_gabor_freq() -> f32 {
    2.0
}

fn default_color_white() -> NodeInput {
    NodeInput::Vec3([0.8, 0.8, 0.8])
}

fn default_color_mid() -> NodeInput {
    NodeInput::Vec3([0.2, 0.2, 0.2])
}

fn default_color_black() -> NodeInput {
    NodeInput::Vec3([0.0, 0.0, 0.0])
}

fn default_turbidity() -> f32 {
    2.2
}

fn default_noise4_perlin() -> bool {
    true
}

fn default_true_map_range() -> bool {
    true
}

fn default_octaves() -> u32 {
    3
}

fn default_seed() -> u32 {
    101
}

fn default_jitter() -> f32 {
    1.0
}

fn default_duty() -> f32 {
    0.5
}

fn default_softness() -> f32 {
    0.08
}

fn default_ratio() -> f32 {
    0.5
}

fn default_depth() -> f32 {
    1.0
}

fn default_axis_x() -> [f32; 3] {
    [1.0, 0.0, 0.0]
}

fn default_out_max() -> f32 {
    1.0
}

fn default_contrast() -> f32 {
    0.1
}

fn default_half() -> f32 {
    0.5
}

fn default_wear_soft() -> f32 {
    0.2
}

fn default_wear_noise() -> f32 {
    0.35
}

fn default_wear_scale() -> f32 {
    6.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    pub pos: f32,
    pub color: ParamValue,
}

/// Blender Math node operations (`NODE_MATH_*`, K-MAT14; full 42-op set).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MathOp {
    #[default]
    Add,
    Subtract,
    Multiply,
    Divide,
    Sine,
    Cosine,
    Tangent,
    Arcsine,
    Arccosine,
    Arctangent,
    Power,
    Logarithm,
    Minimum,
    Maximum,
    Round,
    LessThan,
    GreaterThan,
    Modulo,
    Absolute,
    Arctan2,
    Floor,
    Ceil,
    Fraction,
    Sqrt,
    InvSqrt,
    Sign,
    Exponent,
    Radians,
    Degrees,
    Sinh,
    Cosh,
    Tanh,
    Trunc,
    Snap,
    Wrap,
    Compare,
    MultiplyAdd,
    Pingpong,
    SmoothMin,
    SmoothMax,
    FlooredModulo,
}

/// Blender Vector Math node operations (`NODE_VECTOR_MATH_*`, K-MAT14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorMathOp {
    #[default]
    Add,
    Subtract,
    Multiply,
    Divide,
    CrossProduct,
    Project,
    Reflect,
    DotProduct,
    Distance,
    Length,
    Scale,
    Normalize,
    Snap,
    Floor,
    Ceil,
    Modulo,
    Fraction,
    Absolute,
    Minimum,
    Maximum,
    Wrap,
    Sine,
    Cosine,
    Tangent,
    Refract,
    Faceforward,
    MultiplyAdd,
    Power,
    Sign,
    Round,
}

/// Blender Map Range interpolation types (`NODE_MAP_RANGE_*`, K-MAT14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapRangeInterp {
    #[default]
    Linear,
    Stepped,
    Smoothstep,
    Smootherstep,
}

/// ColorRamp interpolation (`ColorBand` interp types, K-MAT14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RampInterp {
    #[default]
    Linear,
    Constant,
    Ease,
    BSpline,
    Cardinal,
}

/// Blender Vector Rotate modes (K-MAT14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorRotateMode {
    #[default]
    EulerXyz,
    AxisAngle,
    Quaternion,
}

/// Mapping node vector transform type (`MAT-08`, Blender `ShaderNodeMapping`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MappingType {
    #[default]
    Point,
    Texture,
    Vector,
    Normal,
}

/// Separate/Combine color space (K-MAT14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    #[default]
    Rgb,
    Hsv,
    Hsl,
}

/// Closed v1 composable operator set for surface graphs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum NodeOp {
    // --- Sources ---
    Const {
        value: ParamValue,
    },
    Param {
        name: String,
    },
    Attr {
        attr: AttrKind,
        #[serde(default)]
        tag: Option<String>,
    },

    // --- Fields ---
    Noise {
        #[serde(default)]
        kind: NoiseKind,
        scale: f32,
        #[serde(default = "default_octaves")]
        octaves: u32,
        #[serde(default = "default_seed")]
        seed: u32,
        #[serde(default)]
        space: CoordSpace,
        #[serde(default)]
        coord: Option<NodeInput>,
    },
    Warp {
        #[serde(default)]
        coord: Option<NodeInput>,
        offset: NodeInput,
        strength: f32,
        #[serde(default)]
        space: CoordSpace,
    },
    Gradient {
        input: NodeInput,
        stops: Vec<GradientStop>,
        /// K-MAT14 ColorRamp interpolation between stops (default linear).
        #[serde(default)]
        interp: RampInterp,
    },
    Stretch {
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default = "default_axis_x")]
        axis: [f32; 3],
        factor: f32,
        #[serde(default)]
        space: CoordSpace,
    },

    // --- Patterns ---
    Stripes {
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default = "default_axis_x")]
        axis: [f32; 3],
        freq: f32,
        #[serde(default = "default_duty")]
        duty: f32,
        #[serde(default = "default_softness")]
        softness: f32,
        #[serde(default)]
        space: CoordSpace,
    },
    Weave {
        #[serde(default)]
        coord: Option<NodeInput>,
        freq_u: f32,
        freq_v: f32,
        #[serde(default = "default_ratio")]
        ratio: f32,
        #[serde(default = "default_depth")]
        depth: f32,
        #[serde(default)]
        space: CoordSpace,
    },
    Cells {
        #[serde(default)]
        coord: Option<NodeInput>,
        scale: f32,
        #[serde(default = "default_jitter")]
        jitter: f32,
        #[serde(default = "default_seed")]
        seed: u32,
        #[serde(default)]
        mode: CellMode,
        /// K-MAT13 Smooth F1 smoothness (Blender default 1.0; kernel uses
        /// `clamp(smoothness/2, 0, 0.5)` exactly as upstream CPU path).
        #[serde(default = "default_out_max")]
        smoothness: f32,
        #[serde(default)]
        space: CoordSpace,
    },
    Sdf {
        #[serde(flatten)]
        shape: SdfShape,
        frame: SdfFrame,
        #[serde(default)]
        feather: f32,
        fill: NodeInput,
        #[serde(default)]
        background: Option<NodeInput>,
    },
    Repeat {
        #[serde(default)]
        coord: Option<NodeInput>,
        mode: RepeatMode,
        period: f32,
        #[serde(default)]
        count: Option<u32>,
        #[serde(default)]
        space: CoordSpace,
    },

    // --- Math ---
    Add {
        a: NodeInput,
        b: NodeInput,
    },
    Mul {
        a: NodeInput,
        b: NodeInput,
    },
    Mix {
        a: NodeInput,
        b: NodeInput,
        t: NodeInput,
    },
    Remap {
        input: NodeInput,
        in_min: f32,
        in_max: f32,
        #[serde(default)]
        out_min: f32,
        #[serde(default = "default_out_max")]
        out_max: f32,
    },
    Clamp {
        input: NodeInput,
        #[serde(default)]
        min: f32,
        #[serde(default = "default_out_max")]
        max: f32,
    },
    Smoothstep {
        input: NodeInput,
        edge0: f32,
        edge1: f32,
    },
    Pow {
        input: NodeInput,
        exp: f32,
    },
    Invert {
        input: NodeInput,
    },
    Threshold {
        input: NodeInput,
        cutoff: f32,
        #[serde(default)]
        softness: f32,
    },

    // --- Blend ---
    Over {
        bottom: NodeInput,
        top: NodeInput,
        alpha: NodeInput,
    },
    Multiply {
        a: NodeInput,
        b: NodeInput,
        #[serde(default = "default_out_max")]
        factor: f32,
    },
    Screen {
        a: NodeInput,
        b: NodeInput,
        #[serde(default = "default_out_max")]
        factor: f32,
    },
    Overlay {
        a: NodeInput,
        b: NodeInput,
        #[serde(default = "default_out_max")]
        factor: f32,
    },
    HeightBlend {
        a: NodeInput,
        b: NodeInput,
        height_a: NodeInput,
        height_b: NodeInput,
        #[serde(default = "default_contrast")]
        contrast: f32,
    },
    Blend {
        mode: crate::blend::BlendMode,
        a: NodeInput,
        b: NodeInput,
        #[serde(default = "default_out_max")]
        factor: f32,
    },
    Levels {
        input: NodeInput,
        #[serde(default)]
        in_low: f32,
        #[serde(default = "default_out_max")]
        in_high: f32,
        #[serde(default = "default_out_max")]
        gamma: f32,
        #[serde(default)]
        out_low: f32,
        #[serde(default = "default_out_max")]
        out_high: f32,
    },
    // --- K-MAT14 full Blender math/vector/color node catalog ---
    /// Blender Math node: `a` (Value), `b` (Value_001), `c` (Value_002,
    /// used by wrap/compare/multiply_add/smooth_min/max).
    Math {
        #[serde(rename = "operation")]
        op: MathOp,
        a: NodeInput,
        #[serde(default)]
        b: Option<NodeInput>,
        #[serde(default)]
        c: Option<NodeInput>,
        #[serde(default)]
        clamp: bool,
    },
    /// Blender Vector Math node; `scale` is the Scale socket (also IOR for
    /// refract), `c` is the third vector (multiply_add / wrap max / refract
    /// unused / faceforward reference).
    VectorMath {
        #[serde(rename = "operation")]
        op: VectorMathOp,
        a: NodeInput,
        #[serde(default)]
        b: Option<NodeInput>,
        #[serde(default)]
        c: Option<NodeInput>,
        #[serde(default = "default_out_max")]
        scale: f32,
    },
    VectorRotate {
        vector: NodeInput,
        #[serde(default)]
        rotation: Option<NodeInput>,
        #[serde(default)]
        angle: Option<NodeInput>,
        #[serde(default)]
        mode: VectorRotateMode,
    },
    /// 2-operand math on a single component of a vector (Separate XYZ/Color
    /// read port: component 0/1/2 of the input's vec3 interpretation).
    SeparateXyz {
        input: NodeInput,
        #[serde(default)]
        component: u8,
    },
    CombineXyz {
        x: NodeInput,
        y: NodeInput,
        z: NodeInput,
    },
    SeparateColor {
        input: NodeInput,
        #[serde(default)]
        component: u8,
        #[serde(default)]
        mode: ColorMode,
    },
    CombineColor {
        a: NodeInput,
        b: NodeInput,
        c: NodeInput,
        #[serde(default)]
        mode: ColorMode,
    },
    /// Blender Hue/Saturation/Value node (hue input 0.5 = neutral shift).
    HsvAdjust {
        input: NodeInput,
        hue: NodeInput,
        saturation: NodeInput,
        value: NodeInput,
        #[serde(default)]
        fac: Option<NodeInput>,
    },
    BrightContrast {
        input: NodeInput,
        bright: NodeInput,
        contrast: NodeInput,
    },
    Gamma {
        input: NodeInput,
        gamma: NodeInput,
    },
    RgbToBw {
        input: NodeInput,
    },
    MapRange {
        input: NodeInput,
        from_min: f32,
        from_max: f32,
        #[serde(default)]
        to_min: f32,
        #[serde(default = "default_out_max")]
        to_max: f32,
        #[serde(default)]
        interp: MapRangeInterp,
        #[serde(default = "default_true_map_range")]
        clamp: bool,
    },
    /// Blender Blackbody node (temperature in Kelvin, clamped 800..12000
    /// by the upstream table design; values outside use endpoint rows).
    Blackbody {
        temperature: NodeInput,
    },
    /// Blender Wavelength node (380..780 nm, linear RGB output).
    Wavelength {
        wavelength: NodeInput,
    },
    /// K-MAT15 Node Group instance: feeds `inputs` into the named group
    /// definition's interface params; value = group output node.
    Group {
        name: String,
        #[serde(default)]
        inputs: BTreeMap<String, NodeInput>,
    },
    /// Blender Mix node in Rotation mode: quaternion slerp of Euler XYZ.
    MixRotation {
        a: NodeInput,
        b: NodeInput,
        t: NodeInput,
    },

    // --- K-MAT12 runtime input/context nodes ---
    Fresnel {
        #[serde(default)]
        normal: Option<NodeInput>,
        ior: NodeInput,
    },
    LayerWeight {
        blend: NodeInput,
        #[serde(default)]
        normal: Option<NodeInput>,
        #[serde(default)]
        output: LayerWeightOutput,
    },
    GeometryInfo {
        #[serde(default)]
        output: GeometryOutput,
    },
    LightPathInfo {
        #[serde(default)]
        output: LightPathOutput,
    },
    ObjectInfo {
        #[serde(default)]
        output: ObjectInfoOutput,
    },
    CameraData {
        #[serde(default)]
        output: CameraOutput,
    },
    TextureCoordinate {
        #[serde(default)]
        output: TexCoordOutput,
    },
    TangentRadial {
        #[serde(default)]
        axis: TangentAxis,
        #[serde(default)]
        uv_map_tangent: bool,
    },
    /// Blender Attribute node by name (mapped onto the closed AttrKind set;
    /// unknown names are [CHECK] errors at validation).
    Attribute {
        name: String,
    },
    /// Blender Ambient Occlusion node (bake-time: surface AO attribute).
    AmbientOcclusion,
    /// Blender Wireframe node (bake-time approximation: 0 without
    /// barycentric coordinates in the sample — documented deviation).
    Wireframe {
        #[serde(default = "default_out_max")]
        size_in_pixels: f32,
    },
    #[serde(alias = "strand_info")]
    HairInfo {
        #[serde(default)]
        output: HairInfoOutput,
    },
    /// Particle Info (`MAT-08`, Blender `ShaderNodeParticleInfo`).
    ParticleInfo {
        #[serde(default)]
        output: ParticleInfoOutput,
    },
    /// Point Info (`MAT-08`, Blender `ShaderNodePointInfo`).
    PointInfo {
        #[serde(default)]
        output: PointInfoOutput,
    },
    /// UV Along Stroke (`MAT-08`, Blender `ShaderNodeUVAlongStroke`).
    UvAlongStroke {
        #[serde(default)]
        use_tips: bool,
    },
    /// Squeeze Value (`MAT-08`, Blender `ShaderNodeSqueeze`).
    Squeeze {
        value: NodeInput,
        #[serde(default)]
        width: Option<NodeInput>,
        #[serde(default)]
        center: Option<NodeInput>,
    },
    /// Radial Tiling (`MAT-08`, Blender `ShaderNodeRadialTiling`).
    RadialTiling {
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default = "default_radial_sides")]
        sides: f32,
        #[serde(default)]
        roundness: f32,
        #[serde(default)]
        normalize: bool,
        #[serde(default)]
        space: CoordSpace,
    },

    // --- K-MAT13 texture nodes ---
    GradientTexture {
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default)]
        kind: GradientTextureKind,
        #[serde(default)]
        space: CoordSpace,
    },
    WhiteNoise {
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default = "default_seed")]
        seed: u32,
        #[serde(default)]
        space: CoordSpace,
    },
    /// Blender Magic texture (sin/cos turbulence nest, depth 0..7).
    MagicTexture {
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default = "default_out_max")]
        scale: f32,
        #[serde(default = "default_out_max")]
        distortion: f32,
        #[serde(default)]
        depth: u32,
        #[serde(default)]
        space: CoordSpace,
    },
    /// 4D noise (Blender Noise node with W). Kinds: Value / Perlin.
    Noise4d {
        #[serde(default = "default_noise4_perlin")]
        perlin: bool,
        scale: f32,
        #[serde(default = "default_octaves")]
        octaves: u32,
        #[serde(default = "default_seed")]
        seed: u32,
        w: NodeInput,
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default)]
        space: CoordSpace,
    },
    ImageTexture {
        image: ImageTextureData,
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default)]
        space: CoordSpace,
    },
    /// Environment Texture (`MAT-03`, Blender `ShaderNodeTexEnvironment`).
    EnvironmentTexture {
        image: ImageTextureData,
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default)]
        projection: EnvProjection,
        #[serde(default)]
        space: CoordSpace,
    },

    // --- K-MAT14 curves + perturbation ---
    FloatCurve {
        input: NodeInput,
        points: Vec<[f32; 2]>,
    },
    RgbCurves {
        input: NodeInput,
        /// Per-channel `[x, y]` control points (R, G, B).
        curves: [Vec<[f32; 2]>; 3],
    },
    VectorCurves {
        input: NodeInput,
        curves: [Vec<[f32; 2]>; 3],
    },
    /// Blender Bump node (finite-difference height taps in the bake
    /// evaluator; see `evaluator.rs` tap closure documentation).
    Bump {
        height: NodeInput,
        strength: NodeInput,
        distance: NodeInput,
        #[serde(default)]
        normal: Option<NodeInput>,
    },
    NormalMap {
        color: NodeInput,
        strength: NodeInput,
        #[serde(default)]
        normal: Option<NodeInput>,
        #[serde(default)]
        space: NormalMapSpace,
    },
    /// Scalar displacement amount `(height - mid_level) * scale`.
    Displacement {
        height: NodeInput,
        mid_level: NodeInput,
        scale: NodeInput,
    },
    /// Vector displacement offset `dir * (height - mid_level) * scale`.
    VectorDisplacement {
        height: NodeInput,
        #[serde(default)]
        dir: Option<NodeInput>,
        mid_level: NodeInput,
        scale: NodeInput,
    },
    // --- K-MAT9/K-MAT10/K-MAT11/K-MAT16/K-MAT20 closure, volume, world/light nodes ---
    /// Principled BSDF (`MAT-01`: full Blender Principled BSDF socket surface;
    /// evaluator propagates connected metallic/roughness/ior/alpha/emission/normal
    /// and surface lobe weights into `EvalResult`).
    Principled {
        base_color: NodeInput,
        #[serde(default)]
        metallic: Option<NodeInput>,
        #[serde(default)]
        roughness: Option<NodeInput>,
        #[serde(default)]
        ior: Option<NodeInput>,
        #[serde(default)]
        alpha: Option<NodeInput>,
        #[serde(default)]
        normal: Option<NodeInput>,
        #[serde(default)]
        tangent: Option<NodeInput>,
        #[serde(default)]
        diffuse_roughness: Option<NodeInput>,
        #[serde(default)]
        subsurface_weight: Option<NodeInput>,
        #[serde(default)]
        subsurface_radius: Option<NodeInput>,
        #[serde(default)]
        subsurface_scale: Option<NodeInput>,
        #[serde(default)]
        subsurface_ior: Option<NodeInput>,
        #[serde(default)]
        subsurface_anisotropy: Option<NodeInput>,
        #[serde(default)]
        specular_ior_level: Option<NodeInput>,
        #[serde(default)]
        specular_tint: Option<NodeInput>,
        #[serde(default)]
        anisotropic: Option<NodeInput>,
        #[serde(default)]
        anisotropic_rotation: Option<NodeInput>,
        #[serde(default)]
        transmission_weight: Option<NodeInput>,
        #[serde(default)]
        transmission_roughness: Option<NodeInput>,
        #[serde(default)]
        transmission_dispersion: Option<NodeInput>,
        #[serde(default)]
        transmission_dispersion_scale: Option<NodeInput>,
        #[serde(default)]
        transmission_dispersion_abbe_number: Option<NodeInput>,
        #[serde(default)]
        coat_weight: Option<NodeInput>,
        #[serde(default)]
        coat_roughness: Option<NodeInput>,
        #[serde(default)]
        coat_ior: Option<NodeInput>,
        #[serde(default)]
        coat_tint: Option<NodeInput>,
        #[serde(default)]
        coat_normal: Option<NodeInput>,
        #[serde(default)]
        sheen_weight: Option<NodeInput>,
        #[serde(default)]
        sheen_roughness: Option<NodeInput>,
        #[serde(default)]
        sheen_tint: Option<NodeInput>,
        #[serde(default)]
        thin_film_thickness: Option<NodeInput>,
        #[serde(default)]
        thin_film_ior: Option<NodeInput>,
        #[serde(default)]
        thin_walled: Option<NodeInput>,
        #[serde(default)]
        emission: Option<NodeInput>,
        #[serde(default)]
        emission_strength: Option<NodeInput>,
        #[serde(default)]
        weight: Option<NodeInput>,
    },
    /// OpenPBR Surface (subset of lobes carried as named inputs).
    OpenPbr {
        base_color: NodeInput,
        #[serde(default)]
        metallic: Option<NodeInput>,
        #[serde(default)]
        roughness: Option<NodeInput>,
        #[serde(default)]
        ior: Option<NodeInput>,
        #[serde(default)]
        transmission: Option<NodeInput>,
        #[serde(default)]
        coat_weight: Option<NodeInput>,
        #[serde(default)]
        coat_roughness: Option<NodeInput>,
        #[serde(default)]
        sheen_weight: Option<NodeInput>,
        #[serde(default)]
        emission: Option<NodeInput>,
        #[serde(default)]
        emission_strength: Option<NodeInput>,
    },
    Diffuse {
        color: NodeInput,
        #[serde(default)]
        roughness: Option<NodeInput>,
    },
    Glossy {
        color: NodeInput,
        #[serde(default)]
        distribution: GlossyDistribution,
        #[serde(default)]
        roughness: Option<NodeInput>,
    },
    Glass {
        color: NodeInput,
        #[serde(default)]
        distribution: GlossyDistribution,
        #[serde(default)]
        roughness: Option<NodeInput>,
        #[serde(default)]
        ior: Option<NodeInput>,
    },
    Refraction {
        color: NodeInput,
        #[serde(default)]
        distribution: GlossyDistribution,
        #[serde(default)]
        roughness: Option<NodeInput>,
        #[serde(default)]
        ior: Option<NodeInput>,
    },
    /// Toon BSDF (K-MAT11): Size/Smooth stepped response.
    Toon {
        color: NodeInput,
        #[serde(default)]
        kind: ToonKind,
        size: NodeInput,
        smooth: NodeInput,
    },
    Translucent {
        color: NodeInput,
    },
    Transparent {
        color: NodeInput,
    },
    Sheen {
        color: NodeInput,
        #[serde(default)]
        roughness: Option<NodeInput>,
    },
    Emission {
        color: NodeInput,
        #[serde(default)]
        strength: Option<NodeInput>,
    },
    Holdout,
    Specular {
        color: NodeInput,
        #[serde(default)]
        distribution: GlossyDistribution,
        #[serde(default)]
        roughness: Option<NodeInput>,
    },
    /// EEVEE Specular BSDF (`MAT-08`, Blender `ShaderNodeEeveeSpecular`).
    EeveeSpecular {
        base_color: NodeInput,
        #[serde(default)]
        specular: Option<NodeInput>,
        #[serde(default)]
        roughness: Option<NodeInput>,
        #[serde(default)]
        emissive_color: Option<NodeInput>,
        #[serde(default)]
        transparency: Option<NodeInput>,
    },
    /// Standalone Subsurface Scattering BSDF (`MAT-08`, Blender `ShaderNodeSubsurfaceScattering`).
    SubsurfaceScattering {
        color: NodeInput,
        #[serde(default)]
        scale: Option<NodeInput>,
        #[serde(default)]
        radius: Option<NodeInput>,
        #[serde(default)]
        ior: Option<NodeInput>,
    },
    /// Metallic BSDF (`MAT-08`, Blender `ShaderNodeBsdfMetallic` F82 conductor).
    BsdfMetallic {
        base_color: NodeInput,
        #[serde(default)]
        edge_tint: Option<NodeInput>,
        #[serde(default)]
        roughness: Option<NodeInput>,
        #[serde(default)]
        ior: Option<NodeInput>,
        #[serde(default)]
        extinction: Option<NodeInput>,
        #[serde(default)]
        distribution: GlossyDistribution,
    },
    #[serde(alias = "fiber_bsdf")]
    Hair {
        color: NodeInput,
        #[serde(default)]
        offset: Option<NodeInput>,
        #[serde(default)]
        roughness: Option<NodeInput>,
    },
    #[serde(alias = "principled_fiber")]
    PrincipledHair {
        color: NodeInput,
        #[serde(default)]
        melanin: Option<NodeInput>,
        #[serde(default)]
        roughness: Option<NodeInput>,
        #[serde(default)]
        ior: Option<NodeInput>,
    },
    RayPortal,
    MixShader {
        fac: NodeInput,
        a: NodeInput,
        b: NodeInput,
    },
    AddShader {
        a: NodeInput,
        b: NodeInput,
    },
    VolumePrincipled {
        color: NodeInput,
        density: NodeInput,
        #[serde(default)]
        anisotropy: Option<NodeInput>,
        #[serde(default)]
        emission: Option<NodeInput>,
        #[serde(default)]
        emission_strength: Option<NodeInput>,
    },
    VolumeAbsorption {
        color: NodeInput,
        density: NodeInput,
    },
    VolumeScatter {
        color: NodeInput,
        density: NodeInput,
        #[serde(default)]
        anisotropy: Option<NodeInput>,
    },
    VolumeCoefficients {
        absorption: NodeInput,
        scattering: NodeInput,
        #[serde(default)]
        anisotropy: Option<NodeInput>,
    },
    VolumeInfo {
        #[serde(default)]
        output: VolumeInfoOutput,
        #[serde(default)]
        color: Option<NodeInput>,
        #[serde(default)]
        density: Option<NodeInput>,
    },
    /// Shader To RGB bridge (K-MAT11): bake passthrough of closure color;
    /// runtime NPR conversion happens in render-gpu (documented).
    ShaderToRgb {
        input: NodeInput,
    },
    Raycast {
        #[serde(default)]
        output: RaycastOutput,
    },
    LightInfo {
        #[serde(default)]
        output: LightInfoOutput,
    },
    NormalDot {
        a: NodeInput,
        b: NodeInput,
    },
    /// Sky Texture (K-MAT20): supports `Preetham`; `Nishita` and
    /// `HosekWilkie` are explicitly rejected with `[CHECK]` during validation.
    SkyTexture {
        #[serde(default)]
        model: SkyModel,
        #[serde(default)]
        sun_elevation: f32,
        #[serde(default)]
        sun_rotation: f32,
        #[serde(default = "default_turbidity")]
        turbidity: f32,
        #[serde(default)]
        coord: Option<NodeInput>,
    },
    LightFalloff {
        #[serde(default)]
        kind: LightFalloffKind,
        strength: NodeInput,
        distance: NodeInput,
    },
    /// IES light profile (uniform-azimuth candela table over 0..180 deg).
    IesLight {
        profile: Vec<f32>,
        #[serde(default)]
        direction: Option<NodeInput>,
    },
    /// World Background (color * strength).
    Background {
        color: NodeInput,
        strength: NodeInput,
    },
    /// Custom AOV passthrough (K-MAT20): value also registered in outputs.aovs.
    OutputAov {
        input: NodeInput,
        name: String,
    },
    /// Light Output (`MAT-08`, Blender `ShaderNodeOutputLight`).
    OutputLight {
        #[serde(default)]
        surface: Option<NodeInput>,
        #[serde(default)]
        volume: Option<NodeInput>,
    },
    /// Line Style Output (`MAT-08`, Blender `ShaderNodeOutputLineStyle`).
    OutputLineStyle {
        color: NodeInput,
        #[serde(default)]
        alpha: Option<NodeInput>,
        #[serde(default)]
        thickness: Option<NodeInput>,
    },
    /// EEVEE Light Accumulation (`MAT-08`, Blender `ShaderNodeLightAccumulation`).
    LightAccumulation,
    /// EEVEE Light Evaluation (`MAT-08`, Blender `ShaderNodeLightEvaluation`).
    LightEvaluation,
    /// EEVEE Shadow Raycast (`MAT-08`, Blender `ShaderNodeShadowRaycast`).
    ShadowRaycast {
        #[serde(default)]
        direction: Option<NodeInput>,
        #[serde(default)]
        length: Option<NodeInput>,
        #[serde(default)]
        only_shadow: bool,
    },
    WearMask {
        kind: crate::generators::GeneratorKind,
        #[serde(default = "default_half")]
        level: f32,
        #[serde(default = "default_wear_soft")]
        softness: f32,
        #[serde(default = "default_wear_noise")]
        noise_amount: f32,
        #[serde(default = "default_wear_scale")]
        noise_scale: f32,
        #[serde(default = "default_seed")]
        seed: u32,
        #[serde(default)]
        invert: bool,
    },
    /// Blender ShaderNodeBevel: rounds surface normal along sharp edges/corners.
    /// CPU bake evaluation uses an `edge_wear`/`curvature` + `bent_normal` geometric
    /// proxy (ignoring multi-ray `samples`); GPU WGSL rejects `bevel` with `[CHECK]`.
    Bevel {
        radius: NodeInput,
        #[serde(default)]
        normal: Option<NodeInput>,
        #[serde(default = "default_bevel_samples")]
        samples: u32,
    },
    /// Blender ShaderNodeVectorTransform: converts point/vector/normal between World/Object/Camera.
    VectorTransform {
        vector: NodeInput,
        #[serde(default)]
        kind: VectorTransformKind,
        #[serde(default)]
        convert_from: TransformSpace,
        #[serde(default)]
        convert_to: TransformSpace,
    },
    /// Blender `ShaderNodeMapping` (`MAT-08`): transform coordinate vectors by
    /// Euler XYZ rotation, scale, and translation in Point/Texture/Vector/Normal mode.
    Mapping {
        #[serde(default)]
        vector: Option<NodeInput>,
        #[serde(default)]
        location: Option<NodeInput>,
        #[serde(default)]
        rotation: Option<NodeInput>,
        #[serde(default)]
        scale: Option<NodeInput>,
        #[serde(default)]
        vector_type: MappingType,
        #[serde(default)]
        space: CoordSpace,
    },
    /// Blender `ShaderNodeUVMap` (`MAT-08`): UV coordinate source (falls back to active UVs).
    UvMap {
        #[serde(default)]
        uv_map: String,
    },
    /// Blender `ShaderNodeVertexColor` / Color Attribute (`MAT-08`).
    ColorAttribute {
        #[serde(default)]
        layer_name: String,
    },
    /// Blender `ShaderNodeTexBrick` (`MAT-03`): staggered brick masonry with mortar, bias, squash & frequency.
    BrickTexture {
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default = "default_color_white")]
        color1: NodeInput,
        #[serde(default = "default_color_mid")]
        color2: NodeInput,
        #[serde(default = "default_color_black")]
        mortar: NodeInput,
        #[serde(default = "default_scale_five")]
        scale: f32,
        #[serde(default = "default_brick_mortar")]
        mortar_size: f32,
        #[serde(default = "default_brick_mortar_smooth")]
        mortar_smooth: f32,
        #[serde(default)]
        bias: f32,
        #[serde(default = "default_brick_width")]
        brick_width: f32,
        #[serde(default = "default_brick_row_height")]
        row_height: f32,
        #[serde(default = "default_half")]
        offset: f32,
        #[serde(default = "default_brick_freq")]
        offset_frequency: u32,
        #[serde(default = "default_squash_one")]
        squash: f32,
        #[serde(default = "default_brick_freq")]
        squash_frequency: u32,
        #[serde(default)]
        output: TextureColorOrFac,
        #[serde(default)]
        space: CoordSpace,
        #[serde(default = "default_seed")]
        seed: u32,
    },
    /// Blender `ShaderNodeTexChecker` (`MAT-03`): 2D/3D procedural checkerboard.
    CheckerTexture {
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default = "default_color_white")]
        color1: NodeInput,
        #[serde(default = "default_color_mid")]
        color2: NodeInput,
        #[serde(default = "default_scale_five")]
        scale: f32,
        #[serde(default)]
        output: TextureColorOrFac,
        #[serde(default)]
        space: CoordSpace,
    },
    /// Blender `ShaderNodeTexWave` (`MAT-03`): bands/rings wave profiles with distortion & detail.
    WaveTexture {
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default)]
        wave_type: WaveType,
        #[serde(default)]
        direction: WaveDirection,
        #[serde(default)]
        wave_profile: WaveProfile,
        #[serde(default = "default_scale_five")]
        scale: f32,
        #[serde(default)]
        distortion: f32,
        #[serde(default = "default_wave_detail")]
        detail: f32,
        #[serde(default = "default_squash_one")]
        detail_scale: f32,
        #[serde(default = "default_half")]
        detail_roughness: f32,
        #[serde(default)]
        phase_offset: f32,
        #[serde(default)]
        space: CoordSpace,
        #[serde(default = "default_seed")]
        seed: u32,
    },
    /// Blender `ShaderNodeTexGabor` (`MAT-03`): 2D/3D oriented harmonic Gabor filter noise.
    GaborTexture {
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default)]
        gabor_type: GaborType,
        #[serde(default = "default_scale_five")]
        scale: f32,
        #[serde(default = "default_gabor_freq")]
        frequency: f32,
        #[serde(default = "default_squash_one")]
        anisotropy: f32,
        #[serde(default = "default_axis_x")]
        orientation: [f32; 3],
        #[serde(default)]
        space: CoordSpace,
        #[serde(default = "default_seed")]
        seed: u32,
    },
}

impl NodeOp {
    pub fn collect_inputs<'a>(&'a self, out: &mut Vec<&'a NodeInput>) {
        match self {
            NodeOp::Const { .. } | NodeOp::Param { .. } | NodeOp::Attr { .. } => {}
            NodeOp::Noise { coord, .. }
            | NodeOp::Stretch { coord, .. }
            | NodeOp::Stripes { coord, .. }
            | NodeOp::Weave { coord, .. }
            | NodeOp::Cells { coord, .. }
            | NodeOp::Repeat { coord, .. } => {
                if let Some(c) = coord {
                    out.push(c);
                }
            }
            NodeOp::Warp { coord, offset, .. } => {
                if let Some(c) = coord {
                    out.push(c);
                }
                out.push(offset);
            }
            NodeOp::Gradient { input, .. }
            | NodeOp::Remap { input, .. }
            | NodeOp::Clamp { input, .. }
            | NodeOp::Smoothstep { input, .. }
            | NodeOp::Pow { input, .. }
            | NodeOp::Invert { input }
            | NodeOp::Threshold { input, .. }
            | NodeOp::Levels { input, .. } => out.push(input),
            NodeOp::WearMask { .. } => {}
            NodeOp::Sdf {
                fill, background, ..
            } => {
                out.push(fill);
                if let Some(bg) = background {
                    out.push(bg);
                }
            }
            NodeOp::Add { a, b }
            | NodeOp::Mul { a, b }
            | NodeOp::Multiply { a, b, .. }
            | NodeOp::Screen { a, b, .. }
            | NodeOp::Overlay { a, b, .. }
            | NodeOp::Blend { a, b, .. } => {
                out.push(a);
                out.push(b);
            }
            NodeOp::Mix { a, b, t } => {
                out.push(a);
                out.push(b);
                out.push(t);
            }
            NodeOp::Over { bottom, top, alpha } => {
                out.push(bottom);
                out.push(top);
                out.push(alpha);
            }
            NodeOp::HeightBlend {
                a,
                b,
                height_a,
                height_b,
                ..
            } => {
                out.push(a);
                out.push(b);
                out.push(height_a);
                out.push(height_b);
            }
            NodeOp::Math { a, b, c, .. } | NodeOp::VectorMath { a, b, c, .. } => {
                out.push(a);
                if let Some(i) = b {
                    out.push(i);
                }
                if let Some(i) = c {
                    out.push(i);
                }
            }
            NodeOp::VectorRotate { vector, rotation, angle, .. } => {
                out.push(vector);
                if let Some(i) = rotation {
                    out.push(i);
                }
                if let Some(i) = angle {
                    out.push(i);
                }
            }
            NodeOp::SeparateXyz { input, .. }
            | NodeOp::SeparateColor { input, .. }
            | NodeOp::RgbToBw { input }
            | NodeOp::MapRange { input, .. }
            | NodeOp::Blackbody { temperature: input }
            | NodeOp::Wavelength { wavelength: input } => out.push(input),
            NodeOp::CombineXyz { x, y, z } => {
                out.push(x);
                out.push(y);
                out.push(z);
            }
            NodeOp::CombineColor { a, b, c, .. } => {
                out.push(a);
                out.push(b);
                out.push(c);
            }
            NodeOp::HsvAdjust { input, hue, saturation, value, fac } => {
                out.push(input);
                out.push(hue);
                out.push(saturation);
                out.push(value);
                if let Some(f) = fac {
                    out.push(f);
                }
            }
            NodeOp::BrightContrast { input, bright, contrast } => {
                out.push(input);
                out.push(bright);
                out.push(contrast);
            }
            NodeOp::Gamma { input, gamma } => {
                out.push(input);
                out.push(gamma);
            }
            NodeOp::MixRotation { a, b, t } => {
                out.push(a);
                out.push(b);
                out.push(t);
            }
            NodeOp::Group { inputs, .. } => {
                for inp in inputs.values() {
                    out.push(inp);
                }
            }
            NodeOp::Fresnel { normal, ior } => {
                out.push(ior);
                if let Some(n) = normal {
                    out.push(n);
                }
            }
            NodeOp::LayerWeight { blend, normal, .. } => {
                out.push(blend);
                if let Some(n) = normal {
                    out.push(n);
                }
            }
            NodeOp::GeometryInfo { .. }
            | NodeOp::LightPathInfo { .. }
            | NodeOp::ObjectInfo { .. }
            | NodeOp::CameraData { .. }
            | NodeOp::TextureCoordinate { .. }
            | NodeOp::TangentRadial { .. }
            | NodeOp::Attribute { .. }
            | NodeOp::AmbientOcclusion
            | NodeOp::Wireframe { .. }
            | NodeOp::HairInfo { .. }
            | NodeOp::ParticleInfo { .. }
            | NodeOp::PointInfo { .. }
            | NodeOp::UvAlongStroke { .. } => {}
            NodeOp::Squeeze { value, width, center } => {
                out.push(value);
                for o in [width, center].into_iter().flatten() {
                    out.push(o);
                }
            }
            NodeOp::RadialTiling { coord, .. } => {
                if let Some(c) = coord {
                    out.push(c);
                }
            }
            NodeOp::GradientTexture { coord, .. }
            | NodeOp::WhiteNoise { coord, .. }
            | NodeOp::MagicTexture { coord, .. } => {
                if let Some(c) = coord {
                    out.push(c);
                }
            }
            NodeOp::Noise4d { w, coord, .. } => {
                out.push(w);
                if let Some(c) = coord {
                    out.push(c);
                }
            }
            NodeOp::ImageTexture { coord, .. } | NodeOp::EnvironmentTexture { coord, .. } => {
                if let Some(c) = coord {
                    out.push(c);
                }
            }
            NodeOp::FloatCurve { input, .. }
            | NodeOp::RgbCurves { input, .. }
            | NodeOp::VectorCurves { input, .. } => out.push(input),
            NodeOp::Bump { height, strength, distance, normal } => {
                out.push(height);
                out.push(strength);
                out.push(distance);
                if let Some(n) = normal {
                    out.push(n);
                }
            }
            NodeOp::NormalMap { color, strength, normal, .. } => {
                out.push(color);
                out.push(strength);
                if let Some(n) = normal {
                    out.push(n);
                }
            }
            NodeOp::Bevel { radius, normal, .. } => {
                out.push(radius);
                if let Some(n) = normal {
                    out.push(n);
                }
            }
            NodeOp::VectorTransform { vector, .. } => out.push(vector),
            NodeOp::Displacement { height, mid_level, scale } => {
                out.push(height);
                out.push(mid_level);
                out.push(scale);
            }
            NodeOp::VectorDisplacement { height, dir, mid_level, scale } => {
                out.push(height);
                if let Some(d) = dir {
                    out.push(d);
                }
                out.push(mid_level);
                out.push(scale);
            }
            NodeOp::Principled {
                base_color,
                metallic,
                roughness,
                ior,
                alpha,
                normal,
                tangent,
                diffuse_roughness,
                subsurface_weight,
                subsurface_radius,
                subsurface_scale,
                subsurface_ior,
                subsurface_anisotropy,
                specular_ior_level,
                specular_tint,
                anisotropic,
                anisotropic_rotation,
                transmission_weight,
                transmission_roughness,
                transmission_dispersion,
                transmission_dispersion_scale,
                transmission_dispersion_abbe_number,
                coat_weight,
                coat_roughness,
                coat_ior,
                coat_tint,
                coat_normal,
                sheen_weight,
                sheen_roughness,
                sheen_tint,
                thin_film_thickness,
                thin_film_ior,
                thin_walled,
                emission,
                emission_strength,
                weight,
            } => {
                out.push(base_color);
                for o in [
                    metallic,
                    roughness,
                    ior,
                    alpha,
                    normal,
                    tangent,
                    diffuse_roughness,
                    subsurface_weight,
                    subsurface_radius,
                    subsurface_scale,
                    subsurface_ior,
                    subsurface_anisotropy,
                    specular_ior_level,
                    specular_tint,
                    anisotropic,
                    anisotropic_rotation,
                    transmission_weight,
                    transmission_roughness,
                    transmission_dispersion,
                    transmission_dispersion_scale,
                    transmission_dispersion_abbe_number,
                    coat_weight,
                    coat_roughness,
                    coat_ior,
                    coat_tint,
                    coat_normal,
                    sheen_weight,
                    sheen_roughness,
                    sheen_tint,
                    thin_film_thickness,
                    thin_film_ior,
                    thin_walled,
                    emission,
                    emission_strength,
                    weight,
                ] {
                    if let Some(i) = o {
                        out.push(i);
                    }
                }
            }
            NodeOp::OpenPbr { base_color, metallic, roughness, ior, transmission, coat_weight, coat_roughness, sheen_weight, emission, emission_strength } => {
                out.push(base_color);
                for o in [metallic, roughness, ior, transmission, coat_weight, coat_roughness, sheen_weight, emission, emission_strength] {
                    if let Some(i) = o {
                        out.push(i);
                    }
                }
            }
            NodeOp::Diffuse { color, roughness } => {
                out.push(color);
                if let Some(i) = roughness {
                    out.push(i);
                }
            }
            NodeOp::Glossy { color, roughness, .. }
            | NodeOp::Specular { color, roughness, .. } => {
                out.push(color);
                if let Some(i) = roughness {
                    out.push(i);
                }
            }
            NodeOp::EeveeSpecular { base_color, specular, roughness, emissive_color, transparency } => {
                out.push(base_color);
                for o in [specular, roughness, emissive_color, transparency].into_iter().flatten() {
                    out.push(o);
                }
            }
            NodeOp::SubsurfaceScattering { color, scale, radius, ior } => {
                out.push(color);
                for o in [scale, radius, ior].into_iter().flatten() {
                    out.push(o);
                }
            }
            NodeOp::BsdfMetallic { base_color, edge_tint, roughness, ior, extinction, .. } => {
                out.push(base_color);
                for o in [edge_tint, roughness, ior, extinction].into_iter().flatten() {
                    out.push(o);
                }
            }
            NodeOp::Glass { color, roughness, ior, .. }
            | NodeOp::Refraction { color, roughness, ior, .. } => {
                out.push(color);
                if let Some(i) = roughness {
                    out.push(i);
                }
                if let Some(i) = ior {
                    out.push(i);
                }
            }
            NodeOp::Toon { color, size, smooth, .. } => {
                out.push(color);
                out.push(size);
                out.push(smooth);
            }
            NodeOp::Translucent { color }
            | NodeOp::Transparent { color }
            | NodeOp::ShaderToRgb { input: color } => out.push(color),
            NodeOp::Sheen { color, roughness } => {
                out.push(color);
                if let Some(i) = roughness {
                    out.push(i);
                }
            }
            NodeOp::Emission { color, strength } => {
                out.push(color);
                if let Some(i) = strength {
                    out.push(i);
                }
            }
            NodeOp::Holdout | NodeOp::RayPortal => {}
            NodeOp::Hair { color, offset, roughness } => {
                out.push(color);
                if let Some(i) = offset {
                    out.push(i);
                }
                if let Some(i) = roughness {
                    out.push(i);
                }
            }
            NodeOp::PrincipledHair { color, melanin, roughness, ior } => {
                out.push(color);
                for o in [melanin, roughness, ior] {
                    if let Some(i) = o {
                        out.push(i);
                    }
                }
            }
            NodeOp::MixShader { fac, a, b } => {
                out.push(fac);
                out.push(a);
                out.push(b);
            }
            NodeOp::AddShader { a, b } => {
                out.push(a);
                out.push(b);
            }
            NodeOp::VolumePrincipled { color, density, anisotropy, emission, emission_strength } => {
                out.push(color);
                out.push(density);
                for o in [anisotropy, emission, emission_strength] {
                    if let Some(i) = o {
                        out.push(i);
                    }
                }
            }
            NodeOp::VolumeAbsorption { color, density } | NodeOp::VolumeScatter { color, density, .. } => {
                out.push(color);
                out.push(density);
            }
            NodeOp::VolumeCoefficients { absorption, scattering, anisotropy } => {
                out.push(absorption);
                out.push(scattering);
                if let Some(i) = anisotropy {
                    out.push(i);
                }
            }
            NodeOp::VolumeInfo { color, density, .. } => {
                if let Some(i) = color {
                    out.push(i);
                }
                if let Some(i) = density {
                    out.push(i);
                }
            }
            NodeOp::Raycast { .. } | NodeOp::LightInfo { .. } => {}
            NodeOp::NormalDot { a, b } => {
                out.push(a);
                out.push(b);
            }
            NodeOp::SkyTexture { coord, .. } => {
                if let Some(i) = coord {
                    out.push(i);
                }
            }
            NodeOp::LightFalloff { strength, distance, .. } => {
                out.push(strength);
                out.push(distance);
            }
            NodeOp::IesLight { direction, .. } => {
                if let Some(i) = direction {
                    out.push(i);
                }
            }
            NodeOp::Background { color, strength } => {
                out.push(color);
                out.push(strength);
            }
            NodeOp::OutputAov { input, .. } => out.push(input),
            NodeOp::OutputLight { surface, volume } => {
                for o in [surface, volume].into_iter().flatten() {
                    out.push(o);
                }
            }
            NodeOp::OutputLineStyle { color, alpha, thickness } => {
                out.push(color);
                for o in [alpha, thickness].into_iter().flatten() {
                    out.push(o);
                }
            }
            NodeOp::LightAccumulation | NodeOp::LightEvaluation => {}
            NodeOp::ShadowRaycast { direction, length, .. } => {
                for o in [direction, length].into_iter().flatten() {
                    out.push(o);
                }
            }
            NodeOp::Mapping { vector, location, rotation, scale, .. } => {
                for o in [vector, location, rotation, scale] {
                    if let Some(i) = o {
                        out.push(i);
                    }
                }
            }
            NodeOp::UvMap { .. } | NodeOp::ColorAttribute { .. } => {}
            NodeOp::BrickTexture { coord, color1, color2, mortar, .. } => {
                if let Some(c) = coord {
                    out.push(c);
                }
                out.push(color1);
                out.push(color2);
                out.push(mortar);
            }
            NodeOp::CheckerTexture { coord, color1, color2, .. } => {
                if let Some(c) = coord {
                    out.push(c);
                }
                out.push(color1);
                out.push(color2);
            }
            NodeOp::WaveTexture { coord, .. } | NodeOp::GaborTexture { coord, .. } => {
                if let Some(c) = coord {
                    out.push(c);
                }
            }
        }
    }
}

/// Optional stylized shader override serialized inside a material graph (single source of lookdev).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceShaderMode {
    #[default]
    Standard,
    FaceSdf,
    AnisotropicStrand,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ToonOverride {
    #[serde(default)]
    pub shade_shift: Option<f32>,
    #[serde(default)]
    pub shade_toony: Option<f32>,
    #[serde(default)]
    pub shade_tint: Option<[f32; 3]>,
    #[serde(default)]
    pub rim_strength: Option<f32>,
    #[serde(default)]
    pub rim_power: Option<f32>,
    #[serde(default)]
    pub outline_width: Option<f32>,
    #[serde(default)]
    pub surface_mode: Option<SurfaceShaderMode>,
}

/// Output channels emitted by evaluating a [`MaterialGraph`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct OutputSlots {
    pub base_color: NodeInput,
    pub roughness: NodeInput,
    pub metallic: NodeInput,
    pub height: NodeInput,
    pub ao: NodeInput,
    #[serde(default)]
    pub emissive: Option<NodeInput>,
    #[serde(default)]
    pub opacity: Option<NodeInput>,
    /// World/shading normal output slot (`MAT-08`, drives tangent normal map bake / WGSL `GraphOut.normal`).
    #[serde(default)]
    pub normal: Option<NodeInput>,
    /// K-MAT20 custom AOV outputs by name (from `OutputAov` nodes).
    #[serde(default)]
    pub aovs: std::collections::BTreeMap<String, NodeInput>,
}

/// K-MAT20 shader editor context (Object | World | Light graph).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShaderContext {
    #[default]
    Object,
    World,
    Light,
}

/// Glossy/Glass distribution modes (Blender `SHD_GLOSSY_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlossyDistribution {
    #[default]
    Ggx,
    Beckmann,
    AshikhminShirley,
    MultiGgx,
}

/// Toon BSDF component type (K-MAT11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToonKind {
    #[default]
    Diffuse,
    Glossy,
}

/// Sky texture model (K-MAT20). Only `Preetham` is currently implemented;
/// `Nishita` and `HosekWilkie` are rejected with `[CHECK]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkyModel {
    #[default]
    Preetham,
    Nishita,
    HosekWilkie,
}

/// Light falloff curve (K-MAT20, Blender Light Falloff node).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightFalloffKind {
    #[default]
    Quadratic,
    Linear,
    Constant,
}

/// Raycast node output selector (K-MAT11; bake context has no raycaster).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RaycastOutput {
    #[default]
    IsHit,
    SelfHit,
    HitDistance,
    HitPosition,
    HitNormal,
}

/// Light Info node output selector (K-MAT11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightInfoOutput {
    #[default]
    Position,
    Normal,
    Roughness,
    LightIndex,
    Factor,
    Mask,
    Direction,
    Distance,
}

/// Volume Info node output selector (K-MAT16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeInfoOutput {
    #[default]
    Color,
    Density,
    Flame,
    Temperature,
}

/// Complete serializable surface synthesis graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialGraph {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub params: BTreeMap<String, ParamValue>,
    pub nodes: BTreeMap<String, NodeOp>,
    pub outputs: OutputSlots,
    #[serde(default)]
    pub toon: Option<ToonOverride>,
    #[serde(default)]
    pub bake_lighting_into_albedo: bool,
    /// K-MAT20 shader context this graph belongs to (Object/World/Light).
    #[serde(default)]
    pub context: ShaderContext,
    /// K-MAT15 reusable node-group definitions by name (expanded at compile).
    #[serde(default)]
    pub groups: BTreeMap<String, NodeGroupDef>,
}

/// K-MAT15 reusable node group: a named subgraph with interface inputs
/// (referenced by `Param` nodes inside) and one designated output node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeGroupDef {
    /// Interface input names (matched by `Param` nodes inside the group).
    pub inputs: Vec<String>,
    pub graph: Box<MaterialGraph>,
    /// Node id inside `graph` whose value is the group output.
    pub output: String,
}

fn default_version() -> u32 {
    MATERIAL_IR_VERSION
}

impl MaterialGraph {
    /// K-MAT15: expands all `NodeOp::Group` instances into flat nodes
    /// (subgraph inlining with prefixed ids; interface `Param` nodes are
    /// substituted by the caller's inputs). Returns a group-free graph.
    pub fn expand_groups(&self) -> Result<MaterialGraph, String> {
        let mut registry: BTreeMap<String, NodeGroupDef> = self.groups.clone();
        self.expand_with_registry(&registry, &mut Vec::new())
            .map(|(g, _)| g)
            .map(|mut g| {
                g.groups.clear();
                g
            })
            .inspect_err(|_| {
                let _ = &mut registry;
            })
    }

    fn expand_with_registry(
        &self,
        registry: &BTreeMap<String, NodeGroupDef>,
        stack: &mut Vec<String>,
    ) -> Result<(MaterialGraph, BTreeMap<String, NodeInput>), String> {
        if stack.len() > 16 {
            return Err("[CHECK] expand_groups: nesting deeper than 16".into());
        }
        let mut out = self.clone();
        out.groups.clear();
        out.nodes.clear();
        // alias: node id (in the ORIGINAL outer namespace or prefixed def
        // namespace) -> replacement input.
        let mut alias: BTreeMap<String, NodeInput> = BTreeMap::new();
        for (nid, op) in &self.nodes {
            match op {
                NodeOp::Group { name, inputs } => {
                    if stack.contains(name) {
                        return Err(format!("[CHECK] expand_groups: cyclic group '{name}'"));
                    }
                    let def = registry
                        .get(name)
                        .ok_or_else(|| format!("[CHECK] expand_groups: unknown group '{name}'"))?;
                    for key in inputs.keys() {
                        if !def.inputs.iter().any(|i| i == key) {
                            return Err(format!(
                                "[CHECK] expand_groups: group '{name}' has no input '{key}'"
                            ));
                        }
                    }
                    if !def.graph.nodes.contains_key(&def.output) {
                        return Err(format!(
                            "[CHECK] expand_groups: group '{name}' output node '{}' missing",
                            def.output
                        ));
                    }
                    // Merge registries: def's own groups shadow outer ones.
                    let mut merged = registry.clone();
                    for (k2, v2) in &def.graph.groups {
                        merged.insert(k2.clone(), v2.clone());
                    }
                    stack.push(name.clone());
                    let (expanded_def, def_alias) = def
                        .graph
                        .expand_with_registry(&merged, stack)
                        .map_err(|e| format!("[CHECK] expand_groups group '{name}': {e}"))?;
                    stack.pop();
                    let prefix = format!("{nid}__");
                    // Interface params: alias Param nodes to caller inputs
                    // (or to a Const node holding the def-graph default).
                    let mut local_alias: BTreeMap<String, NodeInput> = BTreeMap::new();
                    for (dnid, dop) in &expanded_def.nodes {
                        let new_id = format!("{prefix}{dnid}");
                        match dop {
                            NodeOp::Param { name: pname } if def.inputs.iter().any(|i| i == pname) => {
                                if let Some(inp) = inputs.get(pname) {
                                    local_alias.insert(new_id.clone(), inp.clone());
                                } else if let Some(deflt) = expanded_def.params.get(pname) {
                                    out.nodes.insert(new_id.clone(), NodeOp::Const { value: *deflt });
                                    local_alias.insert(new_id.clone(), NodeInput::Node(new_id.clone()));
                                } else {
                                    return Err(format!(
                                        "[CHECK] expand_groups: group '{name}' input '{pname}' not bound and has no default"
                                    ));
                                }
                            }
                            NodeOp::Param { name: pname } => {
                                let val = expanded_def.params.get(pname).ok_or_else(|| {
                                    format!("[CHECK] expand_groups: group '{name}' param '{pname}' undefined")
                                })?;
                                out.params.insert(format!("{prefix}{pname}"), *val);
                                out.nodes.insert(
                                    new_id,
                                    NodeOp::Param { name: format!("{prefix}{pname}") },
                                );
                            }
                            other => {
                                // Rewrite def-internal refs: nested-expansion
                                // aliases key on def-local ids; remaining
                                // def-local refs get the group prefix.
                                let mut rewritten = other.clone();
                                map_inputs_mut(&mut rewritten, &mut |inp| {
                                    if let NodeInput::Node(id) = inp.clone() {
                                        if let Some(rep) = def_alias.get(&id) {
                                            *inp = match rep {
                                                NodeInput::Node(rid) if expanded_def.nodes.contains_key(rid) => {
                                                    NodeInput::Node(format!("{prefix}{rid}"))
                                                }
                                                other => other.clone(),
                                            };
                                        } else if expanded_def.nodes.contains_key(&id) {
                                            *inp = NodeInput::Node(format!("{prefix}{id}"));
                                        }
                                    }
                                });
                                out.nodes.insert(new_id, rewritten);
                            }
                        }
                    }
                    for (k, v) in local_alias {
                        alias.insert(k, v);
                    }
                    // Group output may itself be a nested Group node: resolve
                    // through the def's alias map before prefixing.
                    let out_inp = match def_alias.get(&def.output) {
                        Some(NodeInput::Node(inner_id)) => {
                            NodeInput::Node(format!("{prefix}{inner_id}"))
                        }
                        Some(other) => other.clone(),
                        None => NodeInput::Node(format!("{prefix}{}", def.output)),
                    };
                    alias.insert(nid.clone(), out_inp);
                }
                other => {
                    out.nodes.insert(nid.clone(), other.clone());
                }
            }
        }
        // Final rewrite pass over all nodes + outputs through the alias map
        // (group outputs and interface substitutions chain to outer inputs).
        let rewritten_nodes: BTreeMap<String, NodeOp> = out
            .nodes
            .iter()
            .map(|(nid, op)| (nid.clone(), rewrite_op_inputs(op, &alias)))
            .collect();
        out.nodes = rewritten_nodes;
        out.outputs = OutputSlots {
            base_color: rewrite_input(&out.outputs.base_color, &alias),
            roughness: rewrite_input(&out.outputs.roughness, &alias),
            metallic: rewrite_input(&out.outputs.metallic, &alias),
            height: rewrite_input(&out.outputs.height, &alias),
            ao: rewrite_input(&out.outputs.ao, &alias),
            emissive: out.outputs.emissive.as_ref().map(|i| rewrite_input(i, &alias)),
            opacity: out.outputs.opacity.as_ref().map(|i| rewrite_input(i, &alias)),
            normal: out.outputs.normal.as_ref().map(|i| rewrite_input(i, &alias)),
            aovs: out
                .outputs
                .aovs
                .iter()
                .map(|(k, v)| (k.clone(), rewrite_input(v, &alias)))
                .collect(),
        };
        Ok((out, alias))
    }
}

/// Rewrites `Node(id)` inputs through an alias map (one step; callers chain
/// by re-applying on the rewritten graph where needed — the expansion pass
/// applies aliasing at every nesting level, so one step per level suffices).
fn rewrite_input(inp: &NodeInput, alias: &BTreeMap<String, NodeInput>) -> NodeInput {
    match inp {
        NodeInput::Node(id) => alias.get(id).cloned().unwrap_or_else(|| inp.clone()),
        other => other.clone(),
    }
}

fn rewrite_op_inputs(op: &NodeOp, alias: &BTreeMap<String, NodeInput>) -> NodeOp {
    let mut op = op.clone();
    map_inputs_mut(&mut op, &mut |inp| *inp = rewrite_input(inp, alias));
    op
}

/// Applies `f` to every `NodeInput` slot of an op (mirror of `collect_inputs`).
fn map_inputs_mut(op: &mut NodeOp, f: &mut dyn FnMut(&mut NodeInput)) {
    fn opt(slot: &mut Option<NodeInput>, f: &mut dyn FnMut(&mut NodeInput)) {
        if let Some(i) = slot {
            f(i);
        }
    }
    match op {
        NodeOp::Const { .. } | NodeOp::Param { .. } | NodeOp::Attr { .. } => {}
        NodeOp::Noise { coord, .. }
        | NodeOp::Stretch { coord, .. }
        | NodeOp::Stripes { coord, .. }
        | NodeOp::Weave { coord, .. }
        | NodeOp::Cells { coord, .. }
        | NodeOp::Repeat { coord, .. } => opt(coord, f),
        NodeOp::Warp { coord, offset, .. } => {
            opt(coord, f);
            f(offset);
        }
        NodeOp::Gradient { input, .. }
        | NodeOp::Remap { input, .. }
        | NodeOp::Clamp { input, .. }
        | NodeOp::Smoothstep { input, .. }
        | NodeOp::Pow { input, .. }
        | NodeOp::Invert { input }
        | NodeOp::Threshold { input, .. }
        | NodeOp::Levels { input, .. }
        | NodeOp::FloatCurve { input, .. }
        | NodeOp::RgbCurves { input, .. }
        | NodeOp::VectorCurves { input, .. }
        | NodeOp::SeparateXyz { input, .. }
        | NodeOp::SeparateColor { input, .. }
        | NodeOp::RgbToBw { input }
        | NodeOp::MapRange { input, .. }
        | NodeOp::Gamma { input, .. } => f(input),
        NodeOp::Blackbody { temperature } => f(temperature),
        NodeOp::Wavelength { wavelength } => f(wavelength),
        NodeOp::WearMask { .. } => {}
        NodeOp::Sdf { fill, background, .. } => {
            f(fill);
            opt(background, f);
        }
        NodeOp::Add { a, b }
        | NodeOp::Mul { a, b }
        | NodeOp::Multiply { a, b, .. }
        | NodeOp::Screen { a, b, .. }
        | NodeOp::Overlay { a, b, .. }
        | NodeOp::Blend { a, b, .. } => {
            f(a);
            f(b);
        }
        NodeOp::Mix { a, b, t } => {
            f(a);
            f(b);
            f(t);
        }
        NodeOp::Over { bottom, top, alpha } => {
            f(bottom);
            f(top);
            f(alpha);
        }
        NodeOp::HeightBlend { a, b, height_a, height_b, .. } => {
            f(a);
            f(b);
            f(height_a);
            f(height_b);
        }
        NodeOp::Math { a, b, c, .. } | NodeOp::VectorMath { a, b, c, .. } => {
            f(a);
            opt(b, f);
            opt(c, f);
        }
        NodeOp::VectorRotate { vector, rotation, angle, .. } => {
            f(vector);
            opt(rotation, f);
            opt(angle, f);
        }
        NodeOp::CombineXyz { x, y, z } => {
            f(x);
            f(y);
            f(z);
        }
        NodeOp::CombineColor { a, b, c, .. } => {
            f(a);
            f(b);
            f(c);
        }
        NodeOp::HsvAdjust { input, hue, saturation, value, fac } => {
            f(input);
            f(hue);
            f(saturation);
            f(value);
            opt(fac, f);
        }
        NodeOp::BrightContrast { input, bright, contrast } => {
            f(input);
            f(bright);
            f(contrast);
        }
        NodeOp::MixRotation { a, b, t } => {
            f(a);
            f(b);
            f(t);
        }
        NodeOp::Group { inputs, .. } => {
            for v in inputs.values_mut() {
                f(v);
            }
        }
        NodeOp::Fresnel { normal, ior } => {
            f(ior);
            opt(normal, f);
        }
        NodeOp::LayerWeight { blend, normal, .. } => {
            f(blend);
            opt(normal, f);
        }
        NodeOp::GeometryInfo { .. }
        | NodeOp::LightPathInfo { .. }
        | NodeOp::ObjectInfo { .. }
        | NodeOp::CameraData { .. }
        | NodeOp::TextureCoordinate { .. }
        | NodeOp::TangentRadial { .. }
        | NodeOp::Attribute { .. }
        | NodeOp::AmbientOcclusion
        | NodeOp::Wireframe { .. }
        | NodeOp::HairInfo { .. }
        | NodeOp::ParticleInfo { .. }
        | NodeOp::PointInfo { .. }
        | NodeOp::UvAlongStroke { .. } => {}
        NodeOp::Squeeze { value, width, center } => {
            f(value);
            opt(width, f);
            opt(center, f);
        }
        NodeOp::RadialTiling { coord, .. } => opt(coord, f),
        NodeOp::GradientTexture { coord, .. }
        | NodeOp::WhiteNoise { coord, .. }
        | NodeOp::MagicTexture { coord, .. }
        | NodeOp::ImageTexture { coord, .. }
        | NodeOp::EnvironmentTexture { coord, .. } => opt(coord, f),
        NodeOp::Noise4d { w, coord, .. } => {
            f(w);
            opt(coord, f);
        }
        NodeOp::Bump { height, strength, distance, normal } => {
            f(height);
            f(strength);
            f(distance);
            opt(normal, f);
        }
        NodeOp::NormalMap { color, strength, normal, .. } => {
            f(color);
            f(strength);
            opt(normal, f);
        }
        NodeOp::Bevel { radius, normal, .. } => {
            f(radius);
            opt(normal, f);
        }
        NodeOp::VectorTransform { vector, .. } => f(vector),
        NodeOp::Displacement { height, mid_level, scale } => {
            f(height);
            f(mid_level);
            f(scale);
        }
        NodeOp::VectorDisplacement { height, dir, mid_level, scale } => {
            f(height);
            opt(dir, f);
            f(mid_level);
            f(scale);
        }
        NodeOp::Principled {
            base_color,
            metallic,
            roughness,
            ior,
            alpha,
            normal,
            tangent,
            diffuse_roughness,
            subsurface_weight,
            subsurface_radius,
            subsurface_scale,
            subsurface_ior,
            subsurface_anisotropy,
            specular_ior_level,
            specular_tint,
            anisotropic,
            anisotropic_rotation,
            transmission_weight,
            transmission_roughness,
            transmission_dispersion,
            transmission_dispersion_scale,
            transmission_dispersion_abbe_number,
            coat_weight,
            coat_roughness,
            coat_ior,
            coat_tint,
            coat_normal,
            sheen_weight,
            sheen_roughness,
            sheen_tint,
            thin_film_thickness,
            thin_film_ior,
            thin_walled,
            emission,
            emission_strength,
            weight,
        } => {
            f(base_color);
            for o in [
                metallic,
                roughness,
                ior,
                alpha,
                normal,
                tangent,
                diffuse_roughness,
                subsurface_weight,
                subsurface_radius,
                subsurface_scale,
                subsurface_ior,
                subsurface_anisotropy,
                specular_ior_level,
                specular_tint,
                anisotropic,
                anisotropic_rotation,
                transmission_weight,
                transmission_roughness,
                transmission_dispersion,
                transmission_dispersion_scale,
                transmission_dispersion_abbe_number,
                coat_weight,
                coat_roughness,
                coat_ior,
                coat_tint,
                coat_normal,
                sheen_weight,
                sheen_roughness,
                sheen_tint,
                thin_film_thickness,
                thin_film_ior,
                thin_walled,
                emission,
                emission_strength,
                weight,
            ] {
                opt(o, f);
            }
        }
        NodeOp::OpenPbr { base_color, metallic, roughness, ior, transmission, coat_weight, coat_roughness, sheen_weight, emission, emission_strength } => {
            f(base_color);
            for o in [metallic, roughness, ior, transmission, coat_weight, coat_roughness, sheen_weight, emission, emission_strength] {
                opt(o, f);
            }
        }
        NodeOp::Diffuse { color, roughness } => {
            f(color);
            opt(roughness, f);
        }
        NodeOp::Glossy { color, roughness, .. } | NodeOp::Specular { color, roughness, .. } => {
            f(color);
            opt(roughness, f);
        }
        NodeOp::EeveeSpecular { base_color, specular, roughness, emissive_color, transparency } => {
            f(base_color);
            opt(specular, f);
            opt(roughness, f);
            opt(emissive_color, f);
            opt(transparency, f);
        }
        NodeOp::SubsurfaceScattering { color, scale, radius, ior } => {
            f(color);
            opt(scale, f);
            opt(radius, f);
            opt(ior, f);
        }
        NodeOp::BsdfMetallic { base_color, edge_tint, roughness, ior, extinction, .. } => {
            f(base_color);
            opt(edge_tint, f);
            opt(roughness, f);
            opt(ior, f);
            opt(extinction, f);
        }
        NodeOp::Glass { color, roughness, ior, .. } | NodeOp::Refraction { color, roughness, ior, .. } => {
            f(color);
            opt(roughness, f);
            opt(ior, f);
        }
        NodeOp::Toon { color, size, smooth, .. } => {
            f(color);
            f(size);
            f(smooth);
        }
        NodeOp::Translucent { color } | NodeOp::Transparent { color } | NodeOp::ShaderToRgb { input: color } => {
            f(color)
        }
        NodeOp::Sheen { color, roughness } => {
            f(color);
            opt(roughness, f);
        }
        NodeOp::Emission { color, strength } => {
            f(color);
            opt(strength, f);
        }
        NodeOp::Holdout | NodeOp::RayPortal => {}
        NodeOp::Hair { color, offset, roughness } => {
            f(color);
            opt(offset, f);
            opt(roughness, f);
        }
        NodeOp::PrincipledHair { color, melanin, roughness, ior } => {
            f(color);
            for o in [melanin, roughness, ior] {
                opt(o, f);
            }
        }
        NodeOp::MixShader { fac, a, b } => {
            f(fac);
            f(a);
            f(b);
        }
        NodeOp::AddShader { a, b } => {
            f(a);
            f(b);
        }
        NodeOp::VolumePrincipled { color, density, anisotropy, emission, emission_strength } => {
            f(color);
            f(density);
            for o in [anisotropy, emission, emission_strength] {
                opt(o, f);
            }
        }
        NodeOp::VolumeAbsorption { color, density } => {
            f(color);
            f(density);
        }
        NodeOp::VolumeScatter { color, density, anisotropy } => {
            f(color);
            f(density);
            opt(anisotropy, f);
        }
        NodeOp::VolumeCoefficients { absorption, scattering, anisotropy } => {
            f(absorption);
            f(scattering);
            opt(anisotropy, f);
        }
        NodeOp::VolumeInfo { color, density, .. } => {
            opt(color, f);
            opt(density, f);
        }
        NodeOp::Raycast { .. } | NodeOp::LightInfo { .. } => {}
        NodeOp::NormalDot { a, b } => {
            f(a);
            f(b);
        }
        NodeOp::SkyTexture { coord, .. } => opt(coord, f),
        NodeOp::LightFalloff { strength, distance, .. } => {
            f(strength);
            f(distance);
        }
        NodeOp::IesLight { direction, .. } => opt(direction, f),
        NodeOp::Background { color, strength } => {
            f(color);
            f(strength);
        }
        NodeOp::OutputAov { input, .. } => f(input),
        NodeOp::OutputLight { surface, volume } => {
            opt(surface, f);
            opt(volume, f);
        }
        NodeOp::OutputLineStyle { color, alpha, thickness } => {
            f(color);
            opt(alpha, f);
            opt(thickness, f);
        }
        NodeOp::LightAccumulation | NodeOp::LightEvaluation => {}
        NodeOp::ShadowRaycast { direction, length, .. } => {
            opt(direction, f);
            opt(length, f);
        }
        NodeOp::Mapping { vector, location, rotation, scale, .. } => {
            for o in [vector, location, rotation, scale] {
                opt(o, f);
            }
        }
        NodeOp::UvMap { .. } | NodeOp::ColorAttribute { .. } => {}
        NodeOp::BrickTexture { coord, color1, color2, mortar, .. } => {
            opt(coord, f);
            f(color1);
            f(color2);
            f(mortar);
        }
        NodeOp::CheckerTexture { coord, color1, color2, .. } => {
            opt(coord, f);
            f(color1);
            f(color2);
        }
        NodeOp::WaveTexture { coord, .. } | NodeOp::GaborTexture { coord, .. } => {
            opt(coord, f);
        }
    }
}

/// Material reference in a document or preset composition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[allow(clippy::large_enum_variant)]
pub enum MaterialRef {
    Preset {
        preset: String,
        #[serde(default)]
        params: BTreeMap<String, ParamValue>,
    },
    Inline(MaterialGraph),
}

/// Maps a Blender Attribute node name onto the closed bake-time AttrKind set.
pub fn attr_kind_from_name(name: &str) -> Option<AttrKind> {
    Some(match name {
        "position" => AttrKind::Position,
        "normal" => AttrKind::Normal,
        "uv" => AttrKind::Uv,
        "axis_height" => AttrKind::AxisHeight,
        "boundary_dist" => AttrKind::BoundaryDist,
        "curvature" => AttrKind::Curvature,
        "ao" => AttrKind::Ao,
        "edge_wear" => AttrKind::EdgeWear,
        "bent_normal" => AttrKind::BentNormal,
        "thickness" => AttrKind::Thickness,
        "world_normal" => AttrKind::WorldNormal,
        "mat_id" => AttrKind::MatId,
        _ => return None,
    })
}

/// Validates schema version, parameter finiteness, references, and acyclicity,
/// returning topological node ID evaluation order.
pub fn validate_graph(graph: &MaterialGraph, path: &str) -> Result<Vec<String>, String> {
    if graph.version != MATERIAL_IR_VERSION {
        return Err(format!(
            "[CHECK] {path}.version: expected {}, got {}",
            MATERIAL_IR_VERSION, graph.version
        ));
    }
    for (pname, pval) in &graph.params {
        if !pval.is_finite() {
            return Err(format!(
                "[CHECK] {path}.params.{pname}: non-finite parameter value"
            ));
        }
    }

    let check_ref = |inp: &NodeInput, field: &str| -> Result<(), String> {
        if !inp.is_finite() {
            return Err(format!("[CHECK] {path}.{field}: non-finite literal"));
        }
        if let Some(id) = inp.referenced_node() {
            if !graph.nodes.contains_key(id) {
                return Err(format!(
                    "[CHECK] {path}.{field}: unknown node reference '{id}'"
                ));
            }
        }
        Ok(())
    };

    check_ref(&graph.outputs.base_color, "outputs.base_color")?;
    check_ref(&graph.outputs.roughness, "outputs.roughness")?;
    check_ref(&graph.outputs.metallic, "outputs.metallic")?;
    check_ref(&graph.outputs.height, "outputs.height")?;
    check_ref(&graph.outputs.ao, "outputs.ao")?;
    if let Some(ref em) = graph.outputs.emissive {
        check_ref(em, "outputs.emissive")?;
    }
    if let Some(ref op) = graph.outputs.opacity {
        check_ref(op, "outputs.opacity")?;
    }
    if let Some(ref nrm) = graph.outputs.normal {
        check_ref(nrm, "outputs.normal")?;
    }

    let mut in_deg: BTreeMap<&str, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for id in graph.nodes.keys() {
        in_deg.insert(id.as_str(), 0);
        dependents.insert(id.as_str(), BTreeSet::new());
    }

    let mut buf = Vec::new();
    for (nid, op) in &graph.nodes {
        buf.clear();
        op.collect_inputs(&mut buf);
        for inp in &buf {
            check_ref(inp, &format!("nodes.{nid}"))?;
            if let Some(dep) = inp.referenced_node() {
                if dep == nid {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: self-referential cycle"
                    ));
                }
                if let Some(set) = dependents.get_mut(dep) {
                    if set.insert(nid.as_str()) {
                        *in_deg.get_mut(nid.as_str()).expect("node exists") += 1;
                    }
                }
            }
        }

        // Validate operator-specific invariants
        match op {
            NodeOp::Param { name } => {
                if !graph.params.contains_key(name) {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}.name: unknown param '{name}'"
                    ));
                }
            }
            NodeOp::Attr {
                attr: AttrKind::TagMask,
                tag,
            } => {
                if tag.as_deref().unwrap_or("").trim().is_empty() {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}.tag: tag_mask requires non-empty tag"
                    ));
                }
            }
            NodeOp::Noise { scale, octaves, .. } => {
                if !scale.is_finite() || *scale <= 0.0 || *octaves == 0 || *octaves > 8 {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: invalid noise scale/octaves"
                    ));
                }
            }
            NodeOp::Cells { scale, jitter, .. } => {
                if !scale.is_finite() || *scale <= 0.0 || !jitter.is_finite() {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: invalid cells parameters"
                    ));
                }
            }
            NodeOp::Stripes { freq, duty, .. } => {
                if !freq.is_finite() || *freq <= 0.0 || !duty.is_finite() {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: invalid stripes parameters"
                    ));
                }
            }
            NodeOp::Weave { freq_u, freq_v, .. } => {
                if !freq_u.is_finite() || *freq_u <= 0.0 || !freq_v.is_finite() || *freq_v <= 0.0 {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: invalid weave frequencies"
                    ));
                }
            }
            NodeOp::Repeat { period, .. } => {
                if !period.is_finite() || *period <= 1e-6 {
                    return Err(format!("[CHECK] {path}.nodes.{nid}.period: must be > 0"));
                }
            }
            NodeOp::Gradient { stops, .. } => {
                if stops.len() < 2
                    || stops
                        .iter()
                        .any(|s| !s.pos.is_finite() || !s.color.is_finite())
                {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}.stops: need >= 2 finite gradient stops"
                    ));
                }
            }
            NodeOp::Remap {
                in_min,
                in_max,
                out_min,
                out_max,
                ..
            } => {
                if ![*in_min, *in_max, *out_min, *out_max]
                    .iter()
                    .all(|v| v.is_finite())
                    || (*in_max - *in_min).abs() < 1e-12
                {
                    return Err(format!("[CHECK] {path}.nodes.{nid}: invalid remap range"));
                }
            }
            NodeOp::Pow { exp, .. } => {
                if !exp.is_finite() {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}.exp: non-finite exponent"
                    ));
                }
            }
            NodeOp::Sdf {
                shape,
                frame,
                feather,
                ..
            } => {
                if let SdfShape::Polygon { points } = shape {
                    if points.len() < 3 || !feather.is_finite() {
                        return Err(format!(
                            "[CHECK] {path}.nodes.{nid}: SDF polygon needs >= 3 points"
                        ));
                    }
                }
                if let SdfFrame::Anchored {
                    point_param,
                    up_param,
                    normal_param,
                    scale_param,
                    ..
                } = frame
                {
                    for (label, pname) in [
                        ("point_param", point_param),
                        ("up_param", up_param),
                        ("normal_param", normal_param),
                        ("scale_param", scale_param),
                    ] {
                        if let Some(p) = pname {
                            if !graph.params.contains_key(p) {
                                return Err(format!(
                                    "[CHECK] {path}.nodes.{nid}.{label}: unknown param '{p}'"
                                ));
                            }
                        }
                    }
                }
            }
            NodeOp::Blend { factor, .. } => {
                if !factor.is_finite() {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}.factor: non-finite blend factor"
                    ));
                }
            }
            NodeOp::Levels {
                in_low,
                in_high,
                gamma,
                out_low,
                out_high,
                ..
            } => {
                if ![*in_low, *in_high, *gamma, *out_low, *out_high]
                    .iter()
                    .all(|v| v.is_finite())
                    || *gamma <= 0.0
                    || (*in_high - *in_low).abs() < 1e-6
                {
                    return Err(format!("[CHECK] {path}.nodes.{nid}: invalid levels range"));
                }
            }
            NodeOp::WearMask {
                level,
                softness,
                noise_amount,
                noise_scale,
                ..
            } => {
                if ![*level, *softness, *noise_amount, *noise_scale]
                    .iter()
                    .all(|v| v.is_finite())
                    || *noise_scale <= 0.0
                {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: invalid wear_mask parameters"
                    ));
                }
            }
            NodeOp::SeparateXyz { component, .. } | NodeOp::SeparateColor { component, .. } => {
                if *component > 2 {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: separate component {component} outside 0..=2"
                    ));
                }
            }
            NodeOp::MapRange { from_min, from_max, to_min, to_max, .. } => {
                if ![*from_min, *from_max, *to_min, *to_max].iter().all(|v| v.is_finite())
                    || (from_max - from_min).abs() < 1e-12
                {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: invalid map_range range"
                    ));
                }
            }
            NodeOp::VectorMath { scale, .. } => {
                if !scale.is_finite() {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: non-finite vector_math scale"
                    ));
                }
            }
            NodeOp::Group { name, inputs } => {
                let Some(def) = graph.groups.get(name) else {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: unknown node group '{name}'"
                    ));
                };
                for key in inputs.keys() {
                    if !def.inputs.iter().any(|i| i == key) {
                        return Err(format!(
                            "[CHECK] {path}.nodes.{nid}: group '{name}' has no input '{key}'"
                        ));
                    }
                }
            }
            NodeOp::Attribute { name } => {
                if attr_kind_from_name(name).is_none() {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: unknown attribute name '{name}'"
                    ));
                }
            }
            NodeOp::ImageTexture { image, .. } | NodeOp::EnvironmentTexture { image, .. } => {
                if image.pixels.is_empty()
                    && image.source_path.as_deref().is_some_and(|s| !s.is_empty())
                {
                    continue;
                }
                let expect = (image.width as usize)
                    .checked_mul(image.height as usize)
                    .unwrap_or(usize::MAX);
                if image.width == 0
                    || image.height == 0
                    || image.pixels.len() != expect
                    || image.pixels.iter().any(|p| p.iter().any(|c| !c.is_finite()))
                {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: image_texture pixels {} != {}x{}",
                        image.pixels.len(),
                        image.width,
                        image.height
                    ));
                }
            }
            NodeOp::FloatCurve { points, .. } => {
                if points.len() < 2
                    || points.iter().any(|p| !p.iter().all(|c| c.is_finite()))
                    || points.windows(2).any(|w| w[1][0] <= w[0][0])
                {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: float_curve needs >=2 finite increasing points"
                    ));
                }
            }
            NodeOp::RgbCurves { curves, .. } | NodeOp::VectorCurves { curves, .. } => {
                for ch in curves.iter() {
                    if ch.len() < 2
                        || ch.iter().any(|p| !p.iter().all(|c| c.is_finite()))
                        || ch.windows(2).any(|w| w[1][0] <= w[0][0])
                    {
                        return Err(format!(
                            "[CHECK] {path}.nodes.{nid}: curves need >=2 finite increasing points per channel"
                        ));
                    }
                }
            }
            NodeOp::OutputAov { name, .. } => {
                if name.trim().is_empty() {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: output_aov requires a non-empty name"
                    ));
                }
            }
            NodeOp::SkyTexture { model, turbidity, sun_elevation, sun_rotation, .. } => {
                if !matches!(model, SkyModel::Preetham | SkyModel::Nishita) {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: unsupported sky_texture model '{model:?}' (only 'preetham' and 'nishita' are supported; hosek_wilkie is not implemented)"
                    ));
                }
                if !turbidity.is_finite() || *turbidity <= 0.0 || !sun_elevation.is_finite() || !sun_rotation.is_finite() {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: invalid sky_texture parameters"
                    ));
                }
            }
            NodeOp::IesLight { profile, .. } => {
                if profile.is_empty() || profile.iter().any(|v| !v.is_finite()) {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: ies_light profile must be non-empty finite candela values"
                    ));
                }
            }
            NodeOp::MagicTexture { depth, .. } => {
                if *depth > 7 {
                    return Err(format!(
                        "[CHECK] {path}.nodes.{nid}: magic texture depth {depth} outside 0..=7"
                    ));
                }
            }
            _ => {}
        }
    }

    // Deterministic Kahn topological sort
    let mut ready = VecDeque::new();
    for (&nid, &deg) in &in_deg {
        if deg == 0 {
            ready.push_back(nid);
        }
    }
    let mut order = Vec::with_capacity(graph.nodes.len());
    while let Some(nid) = ready.pop_front() {
        order.push(nid.to_string());
        if let Some(deps) = dependents.get(nid) {
            for &dep in deps {
                if let Some(d) = in_deg.get_mut(dep) {
                    *d -= 1;
                    if *d == 0 {
                        ready.push_back(dep);
                    }
                }
            }
        }
    }

    if order.len() != graph.nodes.len() {
        return Err(format!(
            "[CHECK] {path}.nodes: cyclic dependency detected"
        ));
    }
    Ok(order)
}

fn default_bevel_samples() -> u32 {
    4
}
