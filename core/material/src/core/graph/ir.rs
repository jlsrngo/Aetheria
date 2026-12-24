
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

pub const MATERIAL_IR_VERSION: u32 = 1;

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
    SmoothF1,
    DistanceToEdge,
    NSphereRadius,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerWeightOutput {
    #[default]
    Facing,
    Fresnel,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraOutput {
    #[default]
    ViewVector,
    ViewZDepth,
    ViewDistance,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TangentAxis {
    X,
    Y,
    #[default]
    Z,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormalMapSpace {
    #[default]
    Tangent,
    Object,
    World,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformSpace {
    #[default]
    World,
    Object,
    Camera,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorTransformKind {
    Point,
    #[default]
    Vector,
    Normal,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointInfoOutput {
    #[default]
    Position,
    Radius,
    Random,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageProjection {
    #[default]
    Flat,
    Box,
    Sphere,
    Tube,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageExtension {
    #[default]
    Repeat,
    Extend,
    Clip,
    Mirror,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvProjection {
    #[default]
    Equirectangular,
    MirrorBall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageInterp {
    #[default]
    Linear,
    Closest,
    Cubic,
    Smart,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImageUdimTile {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[f32; 3]>,
    #[serde(default)]
    pub alpha: Vec<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImageTextureData {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[f32; 3]>,
    #[serde(default)]
    pub alpha: Vec<f32>,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub colorspace: Option<String>,
    #[serde(default)]
    pub udim_tiles: BTreeMap<u32, ImageUdimTile>,
    #[serde(default)]
    pub projection: ImageProjection,
    #[serde(default)]
    pub extension: ImageExtension,
    #[serde(default)]
    pub interpolation: ImageInterp,
    #[serde(default = "default_true_img")]
    pub srgb: bool,
    #[serde(default)]
    pub blend: f32,
}

impl ImageTextureData {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureColorOrFac {
    #[default]
    Color,
    Fac,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveType {
    #[default]
    Bands,
    Rings,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveProfile {
    #[default]
    Sin,
    Saw,
    Tri,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapRangeInterp {
    #[default]
    Linear,
    Stepped,
    Smoothstep,
    Smootherstep,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorRotateMode {
    #[default]
    EulerXyz,
    AxisAngle,
    Quaternion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MappingType {
    #[default]
    Point,
    Texture,
    Vector,
    Normal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    #[default]
    Rgb,
    Hsv,
    Hsl,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum NodeOp {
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
    Blackbody {
        temperature: NodeInput,
    },
    Wavelength {
        wavelength: NodeInput,
    },
    Group {
        name: String,
        #[serde(default)]
        inputs: BTreeMap<String, NodeInput>,
    },
    MixRotation {
        a: NodeInput,
        b: NodeInput,
        t: NodeInput,
    },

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
    Attribute {
        name: String,
    },
    AmbientOcclusion,
    Wireframe {
        #[serde(default = "default_out_max")]
        size_in_pixels: f32,
    },
    #[serde(alias = "strand_info")]
    HairInfo {
        #[serde(default)]
        output: HairInfoOutput,
    },
    ParticleInfo {
        #[serde(default)]
        output: ParticleInfoOutput,
    },
    PointInfo {
        #[serde(default)]
        output: PointInfoOutput,
    },
    UvAlongStroke {
        #[serde(default)]
        use_tips: bool,
    },
    Squeeze {
        value: NodeInput,
        #[serde(default)]
        width: Option<NodeInput>,
        #[serde(default)]
        center: Option<NodeInput>,
    },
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
    EnvironmentTexture {
        image: ImageTextureData,
        #[serde(default)]
        coord: Option<NodeInput>,
        #[serde(default)]
        projection: EnvProjection,
        #[serde(default)]
        space: CoordSpace,
    },

    FloatCurve {
        input: NodeInput,
        points: Vec<[f32; 2]>,
    },
    RgbCurves {
        input: NodeInput,
        curves: [Vec<[f32; 2]>; 3],
    },
    VectorCurves {
        input: NodeInput,
        curves: [Vec<[f32; 2]>; 3],
    },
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
    Displacement {
        height: NodeInput,
        mid_level: NodeInput,
        scale: NodeInput,
    },
    VectorDisplacement {
        height: NodeInput,
        #[serde(default)]
        dir: Option<NodeInput>,
        mid_level: NodeInput,
        scale: NodeInput,
    },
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
    SubsurfaceScattering {
        color: NodeInput,
        #[serde(default)]
        scale: Option<NodeInput>,
        #[serde(default)]
        radius: Option<NodeInput>,
        #[serde(default)]
        ior: Option<NodeInput>,
    },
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
    IesLight {
        profile: Vec<f32>,
        #[serde(default)]
        direction: Option<NodeInput>,
    },
    Background {
        color: NodeInput,
        strength: NodeInput,
    },
    OutputAov {
        input: NodeInput,
        name: String,
    },
    OutputLight {
        #[serde(default)]
        surface: Option<NodeInput>,
        #[serde(default)]
        volume: Option<NodeInput>,
    },
    OutputLineStyle {
        color: NodeInput,
        #[serde(default)]
        alpha: Option<NodeInput>,
        #[serde(default)]
        thickness: Option<NodeInput>,
    },
    LightAccumulation,
    LightEvaluation,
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
    Bevel {
        radius: NodeInput,
        #[serde(default)]
        normal: Option<NodeInput>,
        #[serde(default = "default_bevel_samples")]
        samples: u32,
    },
    VectorTransform {
        vector: NodeInput,
        #[serde(default)]
        kind: VectorTransformKind,
        #[serde(default)]
        convert_from: TransformSpace,
        #[serde(default)]
        convert_to: TransformSpace,
    },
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
    UvMap {
        #[serde(default)]
        uv_map: String,
    },
    ColorAttribute {
        #[serde(default)]
        layer_name: String,
    },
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

#[path = "ir_graph.rs"]
mod ir_graph;
pub use self::ir_graph::*;
use self::ir_graph::default_bevel_samples;
