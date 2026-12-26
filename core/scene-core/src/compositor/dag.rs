
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use render_gpu::pipeline::compositor_pass::{evaluate_image_op_gpu, GpuImageOp};

use super::algos::{
    alpha_convert_image, alpha_over_image, asc_cdl, bilateral_blur, blend_mix_image,
    blender_lift_gamma_gain,
    bokeh_blur, channel_key_image, chroma_key_image, color_correction, color_key_image,
    color_spill_image, combine_color_value, convolve_general, convolve_separable, crop_image,
    cryptomatte_matte, cryptomatte_name_to_float, defocus_blur, despeckle_median,
    brick_texture_image, checker_texture_image, difference_key_image, dilate_erode_disc,
    directional_blur, displace_image, distance_key_image, eval_color_ramp, eval_math,
    eval_vector_math, exposure_grade, feather_alpha, filter_image, flip_image,
    gaussian_kernel_1d, glare,
    homography_warp, homography_warp_to, hue_correct_image,
    hsv_adjust_image, id_mask_image,     gabor_texture_image, gradient_texture_image, inpaint_fill, invert_image, keying_image,
    keying_screen_image, kuwahara_anisotropic, kuwahara_classic, lens_distortion_image,
    levels_stats, clamp_value, luminance_key_image, magic_texture_image, map_range, map_uv_image,
    noise_texture_image, normalize_image, pixelate, posterize, rgb_curves_image,
    rgb_to_bw_image, separate_color_value, set_alpha_image,
    smaa_edge_smooth, tone_map_photoreceptor, tone_map_simple, transform_image, vector_blur,
    voronoi_texture_image, wave_texture_image, white_noise_image, whitepoint_balance,
    AlphaOverMode, BandsDirection, BlendMode16, BlurType, ClampType, ColorBalanceMode,
    ColorCorrectionBand, ColorRampInterp, ColorStop, CombineMode, DilateErodeMode,
    DirectionalMode, FilterKind, FlipAxis, GlareType, GradientType, KeyChannel, KuwaharaMode,
    LevelsChannel, MapRangeInterp, MathOp, ToneMapType, VectorMathOp, VectorMathResult,
    VoronoiFeature, WaveProfile, WaveType,
};
use super::file_output::{write_file_outputs, FileOutputFormat, FileSlot};
use super::mask::{rasterize_mask, MaskDatablock};
use super::nodes::{apply_node, CompNode, FloatImage};
use super::AovChannel;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SocketType {
    Float,
    Color,
    Vector,
    #[default]
    Image,
    Bundle,
}

impl SocketType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Float => "float",
            Self::Color => "color",
            Self::Vector => "vector",
            Self::Image => "image",
            Self::Bundle => "bundle",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DagValue {
    Float(f32),
    Color([f32; 4]),
    Vector([f32; 3]),
    Image(FloatImage),
    Bundle(BTreeMap<String, DagValue>),
}

impl DagValue {
    pub fn socket_type(&self) -> SocketType {
        match self {
            Self::Float(_) => SocketType::Float,
            Self::Color(_) => SocketType::Color,
            Self::Vector(_) => SocketType::Vector,
            Self::Image(_) => SocketType::Image,
            Self::Bundle(_) => SocketType::Bundle,
        }
    }

    pub fn as_image(&self) -> Option<&FloatImage> {
        match self {
            Self::Image(img) => Some(img),
            _ => None,
        }
    }

    pub fn as_bundle(&self) -> Option<&BTreeMap<String, DagValue>> {
        match self {
            Self::Bundle(map) => Some(map),
            _ => None,
        }
    }
}

fn default_mix_factor() -> f32 {
    0.5
}

fn default_blur_sigma() -> f32 {
    1.0
}

fn default_filter_factor() -> f32 {
    1.0
}

fn default_one_u32() -> u32 {
    1
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_vector_samples() -> u32 {
    8
}

fn default_smaa_threshold() -> f32 {
    0.1
}

fn default_kuwahara_radius() -> u32 {
    2
}

fn default_cdl_one3() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

fn default_temp_6500() -> f32 {
    6500.0
}

fn default_tint_10() -> f32 {
    10.0
}

fn default_start_midtones() -> f32 {
    0.2
}

fn default_end_midtones() -> f32 {
    0.7
}

fn default_true_cc() -> bool {
    true
}

fn default_tone_key() -> f32 {
    0.18
}

fn default_stepped_step() -> f32 {
    0.25
}

fn default_noise_scale() -> f32 {
    5.0
}

fn default_octaves_u32() -> u32 {
    2
}

fn default_brick_c1() -> [f32; 3] {
    [0.8, 0.2, 0.1]
}

fn default_brick_c2() -> [f32; 3] {
    [0.1, 0.2, 0.8]
}

fn default_mortar_c() -> [f32; 3] {
    [0.5, 0.5, 0.5]
}

fn default_brick_width() -> u32 {
    32
}

fn default_row_height() -> u32 {
    16
}

fn default_mortar_size() -> u32 {
    2
}

fn default_offset_freq() -> u32 {
    2
}

fn default_cell_size() -> u32 {
    16
}

fn default_checker_white() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

fn default_combine_values() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn default_colorspace_linear() -> String {
    "linear".to_string()
}

fn default_colorspace_srgb() -> String {
    "srgb_texture".to_string()
}

fn default_display_srgb() -> String {
    "sRGB".to_string()
}

fn default_view_standard() -> String {
    "Standard".to_string()
}

fn default_key_color() -> [f32; 3] {
    [0.0, 1.0, 0.0]
}

fn default_clip_black() -> f32 {
    0.05
}

fn default_clip_white() -> f32 {
    0.5
}

fn default_key_low() -> f32 {
    0.1
}

fn default_key_high() -> f32 {
    0.9
}

fn default_chroma_threshold() -> f32 {
    0.4
}

fn default_glare_threshold() -> f32 {
    1.0
}

fn default_glare_size() -> u32 {
    4
}

fn default_glare_iterations() -> u32 {
    6
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DagSocketDecl {
    pub name: String,
    #[serde(default)]
    pub socket_type: SocketType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DagTemplate {
    pub inputs: Vec<DagSocketDecl>,
    pub outputs: Vec<DagSocketDecl>,
    pub dag: Box<CompositorDag>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitAxis {
    Horizontal,
    #[default]
    Vertical,
}

#[path = "dag_node_kind.rs"]
mod dag_node_kind;
pub use self::dag_node_kind::*;

#[path = "dag_eval_tail.rs"]
mod dag_eval_tail;
use self::dag_eval_tail::eval_node_tail;

#[path = "dag_helpers.rs"]
mod dag_helpers;
use self::dag_helpers::*;


#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DagNode {
    pub id: String,
    pub kind: DagNodeKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DagLink {
    pub from_node: String,
    pub from_socket: String,
    pub to_node: String,
    pub to_socket: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CompositorDag {
    pub nodes: Vec<DagNode>,
    pub links: Vec<DagLink>,
}

fn ensure_finite(node_id: &str, what: &str, values: &[f32]) -> Result<(), String> {
    if values.iter().any(|v| !v.is_finite()) {
        return Err(format!(
            "[CHECK] Compositor DAG node '{node_id}' has non-finite {what} value"
        ));
    }
    Ok(())
}

pub(crate) fn load_image_file(node_id: &str, path: &str) -> Result<FloatImage, String> {
    if path.to_lowercase().ends_with(".exr") {
        use exr::prelude::*;
        let image = read()
            .no_deep_data()
            .largest_resolution_level()
            .all_channels()
            .all_layers()
            .all_attributes()
            .from_file(path)
            .map_err(|e| {
                format!("[CHECK] Compositor DAG node '{node_id}' cannot load EXR '{path}': {e}")
            })?;
        let layer = image.layer_data.first().ok_or_else(|| {
            format!("[CHECK] Compositor DAG node '{node_id}' EXR '{path}' has no layers")
        })?;
        let (w, h) = (layer.size.0 as u32, layer.size.1 as u32);
        let n = (w as usize).checked_mul(h as usize).ok_or_else(|| {
            format!("[CHECK] Compositor DAG node '{node_id}' EXR '{path}' dimensions overflow")
        })?;
        let channel = |name: &str| -> Option<Vec<f32>> {
            layer
                .channel_data
                .list
                .iter()
                .find(|c| c.name.to_string() == name)
                .map(|c| c.sample_data.values_as_f32().collect())
        };
        let (r, g, b) = match (channel("R"), channel("G"), channel("B")) {
            (Some(r), Some(g), Some(b)) => (r, g, b),
            _ => {
                return Err(format!(
                    "[CHECK] Compositor DAG node '{node_id}' EXR '{path}' lacks R/G/B color channels"
                ))
            }
        };
        let a = channel("A").unwrap_or_else(|| vec![1.0f32; n]);
        let mut data = vec![0.0f32; n * 4];
        for i in 0..n {
            data[i * 4] = r[i];
            data[i * 4 + 1] = g[i];
            data[i * 4 + 2] = b[i];
            data[i * 4 + 3] = a[i];
        }
        return FloatImage::new(w, h, data);
    }
    let decoded = image::open(path).map_err(|e| {
        format!("[CHECK] Compositor DAG node '{node_id}' cannot load image '{path}': {e}")
    })?;
    let rgba = decoded.to_rgba32f();
    let (w, h) = (rgba.width(), rgba.height());
    FloatImage::new(w, h, rgba.into_raw())
}

fn aov_pass_name(channel: AovChannel) -> &'static str {
    match channel {
        AovChannel::Combined => "Combined",
        AovChannel::Depth => "Depth",
        AovChannel::Normal => "Normal",
        AovChannel::ObjectMask => "ObjectMask",
        AovChannel::Specular => "Specular",
        AovChannel::GreasePencil => "GreasePencil",
    }
}

#[derive(Debug, Clone, Default)]
pub struct DagEvalContext {
    pub frame: i64,
    pub time_s: f32,
    pub passes: BTreeMap<String, FloatImage>,
    pub strip: Option<StripInfoData>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StripInfoData {
    pub channel: i32,
    pub start_frame: i64,
    pub end_frame: i64,
}

impl DagEvalContext {
    pub fn from_aov_inputs(inputs: &BTreeMap<AovChannel, FloatImage>) -> Self {
        let passes = inputs
            .iter()
            .map(|(channel, img)| (aov_pass_name(*channel).to_string(), img.clone()))
            .collect();
        Self {
            frame: 0,
            time_s: 0.0,
            passes,
            strip: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DagEvalBackend {
    #[default]
    Cpu,
    Gpu,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewportCompositorMode {
    #[default]
    Disabled,
    Camera,
    Always,
}

fn gpu_image(
    op: GpuImageOp,
    img: &FloatImage,
    other: Option<&FloatImage>,
) -> Result<FloatImage, String> {
    let out = evaluate_image_op_gpu(
        op,
        img.width,
        img.height,
        &img.data,
        other.map(|o| o.data.as_slice()),
    )?;
    FloatImage::new(img.width, img.height, out)
}

fn blend_rgb(base: &FloatImage, core: &FloatImage, f: f32) -> FloatImage {
    let mut data = base.data.clone();
    for (i, px) in data.chunks_exact_mut(4).enumerate() {
        for ch in 0..3 {
            px[ch] = base.data[i * 4 + ch] * (1.0 - f) + core.data[i * 4 + ch] * f;
        }
    }
    FloatImage {
        width: base.width,
        height: base.height,
        data,
    }
}

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
fn geometric_mask(
    node_id: &str,
    ellipse: bool,
    width: f32,
    height: f32,
    x: f32,
    y: f32,
    rotation_deg: f32,
    image_width: u32,
    image_height: u32,
) -> Result<FloatImage, String> {
    for (name, v) in [
        ("width", width),
        ("height", height),
        ("x", x),
        ("y", y),
        ("rotation", rotation_deg),
    ] {
        if !v.is_finite() {
            return Err(format!(
                "[CHECK] Compositor DAG node '{node_id}' geometric mask {name} must be finite"
            ));
        }
    }
    if image_width == 0 || image_height == 0 {
        return Err(format!(
            "[CHECK] Compositor DAG node '{node_id}' geometric mask image dimensions must be non-zero"
        ));
    }
    let (iw, ih) = (image_width as f32, image_height as f32);
    let (cx, cy) = (x * (iw - 1.0).max(0.0), y * (ih - 1.0).max(0.0));
    let hw = width * iw * 0.5;
    let hh = height * ih * 0.5;
    let rot = rotation_deg.to_radians();
    let (cos_r, sin_r) = (rot.cos(), rot.sin());
    let mut data = vec![0.0f32; (image_width as usize) * (image_height as usize) * 4];
    for py in 0..image_height {
        for px_ in 0..image_width {
            let dx = px_ as f32 - cx;
            let dy = py as f32 - cy;
            let rx = dx * cos_r + dy * sin_r;
            let ry = -dx * sin_r + dy * cos_r;
            let inside = if hw <= 0.0 || hh <= 0.0 {
                false
            } else if ellipse {
                (rx / hw).powi(2) + (ry / hh).powi(2) <= 1.0
            } else {
                rx.abs() <= hw && ry.abs() <= hh
            };
            let i = ((py * image_width + px_) * 4) as usize;
            let v = if inside { 1.0 } else { 0.0 };
            data[i] = v;
            data[i + 1] = v;
            data[i + 2] = v;
            data[i + 3] = 1.0;
        }
    }
    FloatImage::new(image_width, image_height, data)
}

const MAX_NESTING_DEPTH: usize = 32;

impl CompositorDag {
    fn node_by_id<'a>(&'a self, id: &str) -> Option<&'a DagNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_impl(false)
    }

    fn validate_impl(&self, in_template: bool) -> Result<(), String> {
        let mut ids: HashSet<&str> = HashSet::new();
        for node in &self.nodes {
            if !ids.insert(node.id.as_str()) {
                return Err(format!(
                    "[CHECK] Compositor DAG duplicate node id '{}'",
                    node.id
                ));
            }
        }
        for node in &self.nodes {
            match &node.kind {
                DagNodeKind::GroupInput { .. } | DagNodeKind::GroupOutput { .. }
                    if !in_template =>
                {
                    return Err(format!(
                        "[CHECK] Compositor DAG node '{}' group boundary outside a template",
                        node.id
                    ));
                }
                DagNodeKind::GroupInstance { template } => {
                    validate_template(template, &node.id)?;
                }
                DagNodeKind::RepeatZone {
                    iterations,
                    carried,
                    body,
                } => {
                    if *iterations == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' repeat zone iterations must be >= 1",
                            node.id
                        ));
                    }
                    validate_template(body, &node.id)?;
                    for name in carried {
                        let is_input = body.inputs.iter().any(|d| &d.name == name);
                        let is_output = body.outputs.iter().any(|d| &d.name == name);
                        if !is_input || !is_output {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' carried socket '{name}' must exist in the repeat body interface inputs and outputs",
                                node.id
                            ));
                        }
                    }
                }
                DagNodeKind::BundleCreate { fields }
                | DagNodeKind::Unbundle { fields } => {
                    let mut seen: HashSet<&str> = HashSet::new();
                    for field in fields {
                        if !seen.insert(field.name.as_str()) {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' duplicate bundle field '{}'",
                                node.id, field.name
                            ));
                        }
                    }
                }
                DagNodeKind::FileOutput { slots, exr_path } => {
                    let mut seen: HashSet<&str> = HashSet::new();
                    for slot in slots {
                        if !seen.insert(slot.name.as_str()) {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' duplicate File Output slot '{}'",
                                node.id, slot.name
                            ));
                        }
                    }
                    if slots.iter().any(|s| s.format == FileOutputFormat::Exr)
                        && exr_path.as_deref().map_or(true, |p| p.is_empty())
                    {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' File Output EXR slots require a non-empty exr_path",
                            node.id
                        ));
                    }
                }
                _ => {}
            }
        }
        let mut driven: HashSet<(&str, &str)> = HashSet::new();
        for link in &self.links {
            let from = self.node_by_id(&link.from_node).ok_or_else(|| {
                format!(
                    "[CHECK] Compositor DAG link references unknown from-node '{}'",
                    link.from_node
                )
            })?;
            let to = self.node_by_id(&link.to_node).ok_or_else(|| {
                format!(
                    "[CHECK] Compositor DAG link references unknown to-node '{}'",
                    link.to_node
                )
            })?;
            let from_ty = from
                .kind
                .output_sockets()
                .iter()
                .find(|(name, _)| name.as_str() == link.from_socket)
                .map(|(_, ty)| *ty)
                .ok_or_else(|| {
                    format!(
                        "[CHECK] Compositor DAG node '{}' has no output socket '{}'",
                        link.from_node, link.from_socket
                    )
                })?;
            let to_ty = to
                .kind
                .input_sockets()
                .iter()
                .find(|(name, _)| name.as_str() == link.to_socket)
                .map(|(_, ty)| *ty)
                .ok_or_else(|| {
                    format!(
                        "[CHECK] Compositor DAG node '{}' has no input socket '{}'",
                        link.to_node, link.to_socket
                    )
                })?;
            if from_ty != to_ty {
                return Err(format!(
                    "[CHECK] Compositor DAG link {}.{} -> {}.{} socket type mismatch ({} vs {})",
                    link.from_node,
                    link.from_socket,
                    link.to_node,
                    link.to_socket,
                    from_ty.name(),
                    to_ty.name()
                ));
            }
            if !driven.insert((link.to_node.as_str(), link.to_socket.as_str())) {
                return Err(format!(
                    "[CHECK] Compositor DAG input '{}.{}' is driven by multiple links",
                    link.to_node, link.to_socket
                ));
            }
        }
        self.topological_order()?;
        Ok(())
    }

    pub fn topological_order(&self) -> Result<Vec<String>, String> {
        let mut in_degree: BTreeMap<String, usize> =
            self.nodes.iter().map(|n| (n.id.clone(), 0)).collect();
        let mut adjacency: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for link in &self.links {
            if !in_degree.contains_key(&link.from_node) {
                return Err(format!(
                    "[CHECK] Compositor DAG link references unknown from-node '{}'",
                    link.from_node
                ));
            }
            if !in_degree.contains_key(&link.to_node) {
                return Err(format!(
                    "[CHECK] Compositor DAG link references unknown to-node '{}'",
                    link.to_node
                ));
            }
            *in_degree.get_mut(&link.to_node).expect("checked above") += 1;
            adjacency
                .entry(link.from_node.clone())
                .or_default()
                .push(link.to_node.clone());
        }
        let mut ready: BTreeSet<String> = in_degree
            .iter()
            .filter(|(_, deg)| **deg == 0)
            .map(|(id, _)| id.clone())
            .collect();
        let mut order: Vec<String> = Vec::with_capacity(self.nodes.len());
        while let Some(id) = ready.iter().next().cloned() {
            ready.remove(&id);
            order.push(id.clone());
            if let Some(nexts) = adjacency.get(&id) {
                for next in nexts {
                    let deg = in_degree.get_mut(next).expect("checked above");
                    *deg -= 1;
                    if *deg == 0 {
                        ready.insert(next.clone());
                    }
                }
            }
        }
        if order.len() != self.nodes.len() {
            return Err(format!(
                "[CHECK] Compositor DAG contains a cycle ({} of {} nodes reachable)",
                order.len(),
                self.nodes.len()
            ));
        }
        Ok(order)
    }

    pub fn evaluate(
        &self,
        inputs: &BTreeMap<AovChannel, FloatImage>,
    ) -> Result<BTreeMap<String, DagValue>, String> {
        self.evaluate_with_backend(inputs, DagEvalBackend::Cpu)
    }

    pub fn evaluate_with_backend(
        &self,
        inputs: &BTreeMap<AovChannel, FloatImage>,
        backend: DagEvalBackend,
    ) -> Result<BTreeMap<String, DagValue>, String> {
        let ctx = DagEvalContext::from_aov_inputs(inputs);
        self.evaluate_ctx(&ctx, backend)
    }

    pub fn evaluate_ctx(
        &self,
        ctx: &DagEvalContext,
        backend: DagEvalBackend,
    ) -> Result<BTreeMap<String, DagValue>, String> {
        let mut group_outputs = BTreeMap::new();
        self.eval_nodes(ctx, &BTreeMap::new(), 0, false, backend, &mut group_outputs)
    }

    fn eval_nodes(
        &self,
        ctx: &DagEvalContext,
        overrides: &BTreeMap<String, DagValue>,
        depth: usize,
        in_template: bool,
        backend: DagEvalBackend,
        group_outputs: &mut BTreeMap<String, DagValue>,
    ) -> Result<BTreeMap<String, DagValue>, String> {
        if depth > MAX_NESTING_DEPTH {
            return Err(format!(
                "[CHECK] Compositor DAG group nesting exceeds depth limit {MAX_NESTING_DEPTH}"
            ));
        }
        self.validate_impl(in_template)?;
        let order = self.topological_order()?;
        let incoming: HashMap<(String, String), &DagLink> = self
            .links
            .iter()
            .map(|l| ((l.to_node.clone(), l.to_socket.clone()), l))
            .collect();
        let mut values: BTreeMap<String, DagValue> = BTreeMap::new();

        let resolve = |values: &BTreeMap<String, DagValue>,
                       node_id: &str,
                       socket: &str|
         -> Result<DagValue, String> {
            let link = incoming
                .get(&(node_id.to_string(), socket.to_string()))
                .ok_or_else(|| {
                    format!(
                        "[CHECK] Compositor DAG node '{node_id}' input '{socket}' is not linked"
                    )
                })?;
            let key = format!("{}.{}", link.from_node, link.from_socket);
            values.get(&key).cloned().ok_or_else(|| {
                format!("[CHECK] Compositor DAG link '{key}' has no evaluated value")
            })
        };
        let resolve_image = |values: &BTreeMap<String, DagValue>,
                             node_id: &str,
                             socket: &str|
         -> Result<FloatImage, String> {
            match resolve(values, node_id, socket)? {
                DagValue::Image(img) => Ok(img),
                other => Err(format!(
                    "[CHECK] Compositor DAG node '{node_id}' input '{socket}' expected image, got {}",
                    other.socket_type().name()
                )),
            }
        };
        let resolve_factor = |values: &BTreeMap<String, DagValue>,
                              node_id: &str,
                              default: f32|
         -> Result<f32, String> {
            if incoming.contains_key(&(node_id.to_string(), "factor".to_string())) {
                match resolve(values, node_id, "factor")? {
                    DagValue::Float(v) => Ok(v),
                    other => Err(format!(
                        "[CHECK] Compositor DAG node '{node_id}' input 'factor' expected float, got {}",
                        other.socket_type().name()
                    )),
                }
            } else {
                Ok(default)
            }
        };

        for id in &order {
            let node = self.node_by_id(id).expect("order comes from own nodes");
            let out: Vec<(String, DagValue)> = match &node.kind {
                DagNodeKind::AovImageInput { channel } => {
                    let img = ctx.passes.get(aov_pass_name(*channel)).cloned().ok_or_else(|| {
                        format!(
                            "[CHECK] Compositor DAG node '{}' missing AOV input {:?}",
                            node.id, channel
                        )
                    })?;
                    vec![("image".to_string(), DagValue::Image(img))]
                }
                DagNodeKind::ValueInput { value } => {
                    ensure_finite(&node.id, "float", &[*value])?;
                    vec![("value".to_string(), DagValue::Float(*value))]
                }
                DagNodeKind::ColorInput { color } => {
                    ensure_finite(&node.id, "color", color)?;
                    vec![("color".to_string(), DagValue::Color(*color))]
                }
                DagNodeKind::VectorInput { vector } => {
                    ensure_finite(&node.id, "vector", vector)?;
                    vec![("vector".to_string(), DagValue::Vector(*vector))]
                }
                DagNodeKind::Blur {
                    radius,
                    blur_type,
                    sigma,
                } => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = match (backend, *blur_type) {
                        (DagEvalBackend::Gpu, BlurType::Box) => {
                            gpu_image(GpuImageOp::Blur { radius: *radius as u32 }, &img, None)?
                        }
                        (DagEvalBackend::Gpu, other) => {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' blur type {other:?} not implemented on GPU backend",
                                node.id
                            ))
                        }
                        (DagEvalBackend::Cpu, BlurType::Box) => {
                            let empty = BTreeMap::new();
                            apply_node(&img, &CompNode::Blur { radius: *radius }, &empty)?
                        }
                        (DagEvalBackend::Cpu, BlurType::FastGaussian | BlurType::Gaussian) => {
                            let kernel = gaussian_kernel_1d(*sigma)?;
                            convolve_separable(&img, &kernel, &kernel)?
                        }
                        (DagEvalBackend::Cpu, BlurType::Bokeh) => {
                            let bokeh = resolve_image(&values, &node.id, "bokeh")?;
                            bokeh_blur(&img, &bokeh)?
                        }
                        (DagEvalBackend::Cpu, BlurType::VariableSize) => {
                            let size_img = resolve_image(&values, &node.id, "size")?;
                            if size_img.width != img.width || size_img.height != img.height {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' variable-size blur size image dimensions differ ({}x{} vs {}x{})",
                                    node.id, size_img.width, size_img.height, img.width, img.height
                                ));
                            }
                            if !sigma.is_finite() {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' variable-size sigma must be finite",
                                    node.id
                                ));
                            }
                            let (w, h) = (img.width as i32, img.height as i32);
                            let mut data = vec![0.0f32; img.data.len()];
                            for y in 0..h {
                                for x in 0..w {
                                    let i = ((y * w + x) * 4) as usize;
                                    let r = (size_img.data[i] * *sigma)
                                        .round()
                                        .clamp(0.0, 256.0) as i32;
                                    if r == 0 {
                                        data[i..i + 4].copy_from_slice(&img.data[i..i + 4]);
                                        continue;
                                    }
                                    let mut acc = [0.0f32; 4];
                                    let mut count = 0.0f32;
                                    for dy in -r..=r {
                                        for dx in -r..=r {
                                            let cx = (x + dx).clamp(0, w - 1) as usize;
                                            let cy = (y + dy).clamp(0, h - 1) as usize;
                                            let si = (cy * img.width as usize + cx) * 4;
                                            for ch in 0..4 {
                                                acc[ch] += img.data[si + ch];
                                            }
                                            count += 1.0;
                                        }
                                    }
                                    for ch in 0..4 {
                                        data[i + ch] = acc[ch] / count;
                                    }
                                }
                            }
                            FloatImage {
                                width: img.width,
                                height: img.height,
                                data,
                            }
                        }
                    };
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::DilateErode {
                    iterations,
                    erode,
                    mode,
                    distance,
                } => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = match (*mode, backend) {
                        (DilateErodeMode::Step, DagEvalBackend::Cpu) => {
                            let empty = BTreeMap::new();
                            apply_node(
                                &img,
                                &CompNode::DilateErode {
                                    iterations: *iterations,
                                    erode: *erode,
                                },
                                &empty,
                            )?
                        }
                        (DilateErodeMode::Step, DagEvalBackend::Gpu) => gpu_image(
                            GpuImageOp::DilateErode {
                                iterations: *iterations as u32,
                                erode: *erode,
                            },
                            &img,
                            None,
                        )?,
                        (DilateErodeMode::Distance, DagEvalBackend::Cpu) => {
                            dilate_erode_disc(&img, *erode, *distance)?
                        }
                        (DilateErodeMode::Feather, DagEvalBackend::Cpu) => {
                            feather_alpha(&img, *erode, *distance)?
                        }
                        (other, DagEvalBackend::Gpu) => {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' dilate/erode mode {other:?} not implemented on GPU backend",
                                node.id
                            ))
                        }
                    };
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ColorBalance {
                    lift,
                    gamma,
                    gain,
                    mode,
                    offset,
                    power,
                    slope,
                    factor,
                    input_temperature,
                    input_tint,
                    output_temperature,
                    output_tint,
                } => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let out = match (*mode, backend) {
                        (ColorBalanceMode::LegacyLgg, DagEvalBackend::Cpu) => {
                            let empty = BTreeMap::new();
                            let core = apply_node(
                                &img,
                                &CompNode::ColorBalance {
                                    lift: *lift,
                                    gamma: *gamma,
                                    gain: *gain,
                                },
                                &empty,
                            )?;
                            blend_rgb(&img, &core, f.min(1.0))
                        }
                        (ColorBalanceMode::LegacyLgg, DagEvalBackend::Gpu) => {
                            let core = gpu_image(
                                GpuImageOp::ColorBalance {
                                    lift: *lift,
                                    gamma: *gamma,
                                    gain: *gain,
                                },
                                &img,
                                None,
                            )?;
                            blend_rgb(&img, &core, f.min(1.0))
                        }
                        (ColorBalanceMode::LiftGammaGain, DagEvalBackend::Cpu) => {
                            blender_lift_gamma_gain(&img, *lift, *gamma, *gain, f)
                        }
                        (ColorBalanceMode::AscCdl, DagEvalBackend::Cpu) => {
                            asc_cdl(&img, *offset, *power, *slope, f)
                        }
                        (ColorBalanceMode::Whitepoint, DagEvalBackend::Cpu) => {
                            whitepoint_balance(
                                &img,
                                *input_temperature,
                                *input_tint,
                                *output_temperature,
                                *output_tint,
                                f,
                            )?
                        }
                        (other, DagEvalBackend::Gpu) => {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' color balance mode {other:?} not implemented on GPU backend",
                                node.id
                            ))
                        }
                    };
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::BrightContrast {
                    brightness,
                    contrast,
                } => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = match backend {
                        DagEvalBackend::Cpu => {
                            let empty = BTreeMap::new();
                            apply_node(
                                &img,
                                &CompNode::BrightContrast {
                                    brightness: *brightness,
                                    contrast: *contrast,
                                },
                                &empty,
                            )?
                        }
                        DagEvalBackend::Gpu => gpu_image(
                            GpuImageOp::BrightContrast {
                                brightness: *brightness,
                                contrast: *contrast,
                            },
                            &img,
                            None,
                        )?,
                    };
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Mix { factor } => {
                    let a = resolve_image(&values, &node.id, "image_a")?;
                    let b = resolve_image(&values, &node.id, "image_b")?;
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let out = match backend {
                        DagEvalBackend::Cpu => {
                            let mut staged = BTreeMap::new();
                            staged.insert(AovChannel::Specular, b.clone());
                            apply_node(
                                &a,
                                &CompNode::MixWith {
                                    secondary: AovChannel::Specular,
                                    factor: f,
                                },
                                &staged,
                            )?
                        }
                        DagEvalBackend::Gpu => {
                            gpu_image(GpuImageOp::Mix { factor: f }, &a, Some(&b))?
                        }
                    };
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::MaskMultiply => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let mask = resolve_image(&values, &node.id, "mask")?;
                    let out = match backend {
                        DagEvalBackend::Cpu => {
                            let mut staged = BTreeMap::new();
                            staged.insert(AovChannel::Depth, mask.clone());
                            apply_node(
                                &img,
                                &CompNode::MaskMultiply {
                                    mask: AovChannel::Depth,
                                },
                                &staged,
                            )?
                        }
                        DagEvalBackend::Gpu => {
                            gpu_image(GpuImageOp::MaskMultiply, &img, Some(&mask))?
                        }
                    };
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Viewer => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    vec![("image".to_string(), DagValue::Image(img))]
                }
                DagNodeKind::GroupInput { name, .. } => {
                    let v = overrides.get(name).cloned().ok_or_else(|| {
                        format!(
                            "[CHECK] Compositor DAG node '{}' missing group input '{name}'",
                            node.id
                        )
                    })?;
                    vec![("value".to_string(), v)]
                }
                DagNodeKind::GroupOutput { name, .. } => {
                    let v = resolve(&values, &node.id, "value")?;
                    group_outputs.insert(name.clone(), v);
                    Vec::new()
                }
                DagNodeKind::GroupInstance { template } => {
                    eval_template_instance(
                        &node.id,
                        template,
                        ctx,
                        depth,
                        backend,
                        &values,
                        &incoming,
                    )?
                }
                DagNodeKind::RepeatZone {
                    iterations,
                    carried,
                    body,
                } => eval_repeat_zone(
                    &node.id,
                    body,
                    *iterations,
                    carried,
                    ctx,
                    depth,
                    backend,
                    &values,
                    &incoming,
                )?,
                DagNodeKind::BundleCreate { fields } => {
                    let mut map: BTreeMap<String, DagValue> = BTreeMap::new();
                    for field in fields {
                        let v = resolve(&values, &node.id, &field.name)?;
                        if v.socket_type() != field.socket_type {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' bundle field '{}' expected {}, got {}",
                                node.id,
                                field.name,
                                field.socket_type.name(),
                                v.socket_type().name()
                            ));
                        }
                        map.insert(field.name.clone(), v);
                    }
                    vec![("bundle".to_string(), DagValue::Bundle(map))]
                }
                DagNodeKind::Unbundle { fields } => {
                    let bundle = resolve(&values, &node.id, "bundle")?;
                    let map = bundle.as_bundle().ok_or_else(|| {
                        format!(
                            "[CHECK] Compositor DAG node '{}' input 'bundle' expected bundle, got {}",
                            node.id,
                            bundle.socket_type().name()
                        )
                    })?;
                    let mut outs: Vec<(String, DagValue)> = Vec::with_capacity(fields.len());
                    for field in fields {
                        let v = map.get(&field.name).cloned().ok_or_else(|| {
                            format!(
                                "[CHECK] Compositor DAG node '{}' bundle has no field '{}'",
                                node.id, field.name
                            )
                        })?;
                        if v.socket_type() != field.socket_type {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' bundle field '{}' expected {}, got {}",
                                node.id,
                                field.name,
                                field.socket_type.name(),
                                v.socket_type().name()
                            ));
                        }
                        outs.push((field.name.clone(), v));
                    }
                    outs
                }
                DagNodeKind::Split { axis, factor } => {
                    let a = resolve_image(&values, &node.id, "image_a")?;
                    let b = resolve_image(&values, &node.id, "image_b")?;
                    if a.width != b.width || a.height != b.height {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' split input dimensions differ ({}x{} vs {}x{})",
                            node.id, a.width, a.height, b.width, b.height
                        ));
                    }
                    let f = resolve_factor(&values, &node.id, *factor)?.clamp(0.0, 1.0);
                    let (w, h) = (a.width as usize, a.height as usize);
                    let mut data = vec![0.0f32; a.data.len()];
                    for y in 0..h {
                        for x in 0..w {
                            let take_a = match axis {
                                SplitAxis::Vertical => (x as f32) < f * (w as f32),
                                SplitAxis::Horizontal => (y as f32) < f * (h as f32),
                            };
                            let src = if take_a { &a } else { &b };
                            let i = (y * w + x) * 4;
                            data[i..i + 4].copy_from_slice(&src.data[i..i + 4]);
                        }
                    }
                    vec![(
                        "image".to_string(),
                        DagValue::Image(FloatImage {
                            width: a.width,
                            height: a.height,
                            data,
                        }),
                    )]
                }
                DagNodeKind::RenderLayers { passes } => {
                    let mut outs: Vec<(String, DagValue)> =
                        Vec::with_capacity(passes.len());
                    for name in passes {
                        let img = ctx.passes.get(name).cloned().ok_or_else(|| {
                            format!(
                                "[CHECK] Compositor DAG node '{}' Render Layers pass '{name}' not present in evaluation context",
                                node.id
                            )
                        })?;
                        outs.push((name.clone(), DagValue::Image(img)));
                    }
                    outs
                }
                DagNodeKind::BlankImage {
                    width,
                    height,
                    color,
                } => {
                    ensure_finite(&node.id, "blank image color", color)?;
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' blank image dimensions must be non-zero ({}x{})",
                            node.id, width, height
                        ));
                    }
                    let count = (*width as usize)
                        .checked_mul(*height as usize)
                        .and_then(|n| n.checked_mul(4))
                        .ok_or("[CHECK] Compositor DAG blank image dimensions overflow")?;
                    let mut data = vec![0.0f32; count];
                    for px in data.chunks_exact_mut(4) {
                        px.copy_from_slice(color);
                    }
                    vec![(
                        "image".to_string(),
                        DagValue::Image(FloatImage::new(*width, *height, data)?),
                    )]
                }
                DagNodeKind::SceneTime => {
                    if !ctx.time_s.is_finite() {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' scene time is not finite",
                            node.id
                        ));
                    }
                    vec![
                        ("frame".to_string(), DagValue::Float(ctx.frame as f32)),
                        ("seconds".to_string(), DagValue::Float(ctx.time_s)),
                    ]
                }
                DagNodeKind::Switch { switch_default } => {
                    let a = resolve_image(&values, &node.id, "image_a")?;
                    let b = resolve_image(&values, &node.id, "image_b")?;
                    let pick_b = if incoming
                        .contains_key(&(node.id.clone(), "switch".to_string()))
                    {
                        match resolve(&values, &node.id, "switch")? {
                            DagValue::Float(v) => v != 0.0,
                            other => {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input 'switch' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                ))
                            }
                        }
                    } else {
                        *switch_default
                    };
                    vec![(
                        "image".to_string(),
                        DagValue::Image(if pick_b { b } else { a }),
                    )]
                }
                DagNodeKind::SwitchView => {
                    let left = resolve_image(&values, &node.id, "left")?;
                    let right = resolve_image(&values, &node.id, "right")?;
                    let pick_right = match resolve(&values, &node.id, "view")? {
                        DagValue::Float(v) => v != 0.0,
                        other => {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' input 'view' expected float, got {}",
                                node.id,
                                other.socket_type().name()
                            ))
                        }
                    };
                    vec![(
                        "image".to_string(),
                        DagValue::Image(if pick_right { right } else { left }),
                    )]
                }
                DagNodeKind::DepthCombine { blur_radius } => {
                    let a = resolve_image(&values, &node.id, "image_a")?;
                    let b = resolve_image(&values, &node.id, "image_b")?;
                    let mut da = resolve_image(&values, &node.id, "depth_a")?;
                    let mut db = resolve_image(&values, &node.id, "depth_b")?;
                    if b.width != a.width
                        || b.height != a.height
                        || da.width != a.width
                        || da.height != a.height
                        || db.width != a.width
                        || db.height != a.height
                    {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' depth combine input dimensions differ",
                            node.id
                        ));
                    }
                    if *blur_radius > 0 {
                        let blur = |img: &FloatImage| -> Result<FloatImage, String> {
                            match backend {
                                DagEvalBackend::Cpu => {
                                    let empty = BTreeMap::new();
                                    apply_node(
                                        img,
                                        &CompNode::Blur {
                                            radius: *blur_radius as usize,
                                        },
                                        &empty,
                                    )
                                }
                                DagEvalBackend::Gpu => {
                                    gpu_image(GpuImageOp::Blur { radius: *blur_radius }, img, None)
                                }
                            }
                        };
                        da = blur(&da)?;
                        db = blur(&db)?;
                    }
                    let mut data = vec![0.0f32; a.data.len()];
                    for i in (0..a.data.len()).step_by(4) {
                        let src = if da.data[i] <= db.data[i] { &a } else { &b };
                        data[i..i + 4].copy_from_slice(&src.data[i..i + 4]);
                    }
                    vec![(
                        "image".to_string(),
                        DagValue::Image(FloatImage {
                            width: a.width,
                            height: a.height,
                            data,
                        }),
                    )]
                }
                DagNodeKind::RelativeToPixel { width, height } => {
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' relative-to-pixel reference dimensions must be non-zero ({}x{})",
                            node.id, width, height
                        ));
                    }
                    let v = match resolve(&values, &node.id, "vector")? {
                        DagValue::Vector(v) => v,
                        other => {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' input 'vector' expected vector, got {}",
                                node.id,
                                other.socket_type().name()
                            ))
                        }
                    };
                    let out = [v[0] * *width as f32, v[1] * *height as f32, v[2]];
                    ensure_finite(&node.id, "relative-to-pixel result", &out)?;
                    vec![("vector".to_string(), DagValue::Vector(out))]
                }
                DagNodeKind::Image { path } => {
                    let img = load_image_file(&node.id, path)?;
                    vec![("image".to_string(), DagValue::Image(img))]
                }
                DagNodeKind::ImageInfo => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    vec![
                        (
                            "width".to_string(),
                            DagValue::Float(img.width as f32),
                        ),
                        (
                            "height".to_string(),
                            DagValue::Float(img.height as f32),
                        ),
                    ]
                }
                DagNodeKind::ImageCoordinates { width, height } => {
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' image coordinates dimensions must be non-zero ({}x{})",
                            node.id, width, height
                        ));
                    }
                    let mut data = vec![0.0f32; (*width as usize) * (*height as usize) * 4];
                    for y in 0..*height {
                        for x in 0..*width {
                            let i = ((y * *width + x) * 4) as usize;
                            data[i] = (x as f32 + 0.5) / *width as f32;
                            data[i + 1] = (y as f32 + 0.5) / *height as f32;
                            data[i + 3] = 1.0;
                        }
                    }
                    vec![(
                        "image".to_string(),
                        DagValue::Image(FloatImage::new(*width, *height, data)?),
                    )]
                }
                DagNodeKind::BokehImage {
                    size,
                    blades,
                    rotation_deg,
                    ratio,
                } => {
                    ensure_finite(&node.id, "bokeh rotation", &[*rotation_deg])?;
                    ensure_finite(&node.id, "bokeh ratio", &[*ratio])?;
                    if *size == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' bokeh size must be non-zero",
                            node.id
                        ));
                    }
                    if *blades < 3 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' bokeh blades must be >= 3 (got {})",
                            node.id, blades
                        ));
                    }
                    let center = (*size as f32 - 1.0) * 0.5;
                    let circumradius = *size as f32 * 0.5;
                    let rot = rotation_deg.to_radians();
                    let verts: Vec<(f32, f32)> = (0..*blades)
                        .map(|k| {
                            let a = rot + (k as f32) * std::f32::consts::TAU / *blades as f32;
                            (
                                center + circumradius * a.cos() * *ratio,
                                center + circumradius * a.sin(),
                            )
                        })
                        .collect();
                    let mut data = vec![0.0f32; (*size as usize) * (*size as usize) * 4];
                    for y in 0..*size {
                        for x in 0..*size {
                            let (px, py) = (x as f32, y as f32);
                            let mut inside = true;
                            let mut sign = 0.0f32;
                            for k in 0..verts.len() {
                                let (x1, y1) = verts[k];
                                let (x2, y2) = verts[(k + 1) % verts.len()];
                                let cross =
                                    (x2 - x1) * (py - y1) - (y2 - y1) * (px - x1);
                                if cross.abs() < 1e-9 {
                                    continue;
                                }
                                let s = cross.signum();
                                if sign == 0.0 {
                                    sign = s;
                                } else if s != sign {
                                    inside = false;
                                    break;
                                }
                            }
                            let i = ((y * *size + x) * 4) as usize;
                            let v = if inside { 1.0 } else { 0.0 };
                            data[i] = v;
                            data[i + 1] = v;
                            data[i + 2] = v;
                            data[i + 3] = 1.0;
                        }
                    }
                    vec![(
                        "image".to_string(),
                        DagValue::Image(FloatImage::new(*size, *size, data)?),
                    )]
                }
                DagNodeKind::TimeCurve { points } => {
                    if points.is_empty() {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' time curve needs at least one point",
                            node.id
                        ));
                    }
                    for p in points {
                        ensure_finite(&node.id, "time curve point", p)?;
                    }
                    let t = match resolve(&values, &node.id, "time")? {
                        DagValue::Float(v) => v,
                        other => {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' input 'time' expected float, got {}",
                                node.id,
                                other.socket_type().name()
                            ))
                        }
                    };
                    let mut sorted: Vec<[f32; 2]> = points.clone();
                    sorted.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
                    let last_pt = sorted.last().copied().unwrap_or(sorted[0]);
                    let value = if t <= sorted[0][0] {
                        sorted[0][1]
                    } else if t >= last_pt[0] {
                        last_pt[1]
                    } else {
                        let mut v = last_pt[1];
                        for w in sorted.windows(2) {
                            if t >= w[0][0] && t <= w[1][0] {
                                let span = w[1][0] - w[0][0];
                                let f = if span > 0.0 { (t - w[0][0]) / span } else { 0.0 };
                                v = w[0][1] + (w[1][1] - w[0][1]) * f;
                                break;
                            }
                        }
                        v
                    };
                    ensure_finite(&node.id, "time curve result", &[value])?;
                    vec![("value".to_string(), DagValue::Float(value))]
                }
                DagNodeKind::StripInfo => {
                    let strip = ctx.strip.as_ref().ok_or_else(|| {
                        format!(
                            "[CHECK] Compositor DAG node '{}' Strip Info requires strip context (none in evaluation context)",
                            node.id
                        )
                    })?;
                    vec![
                        (
                            "start_frame".to_string(),
                            DagValue::Float(strip.start_frame as f32),
                        ),
                        (
                            "end_frame".to_string(),
                            DagValue::Float(strip.end_frame as f32),
                        ),
                        (
                            "duration".to_string(),
                            DagValue::Float((strip.end_frame - strip.start_frame) as f32),
                        ),
                        (
                            "channel".to_string(),
                            DagValue::Float(strip.channel as f32),
                        ),
                    ]
                }
                DagNodeKind::BilateralBlur {
                    sigma_color,
                    sigma_space,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' bilateral blur not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = bilateral_blur(&img, *sigma_color, *sigma_space)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::DirectionalBlur {
                    iterations,
                    angle_deg,
                    distance,
                    mode,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' directional blur not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out =
                        directional_blur(&img, *mode, *iterations, *angle_deg, *distance)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Filter { kind, factor } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' filter not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let out = filter_image(&img, *kind, f);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Convolve {
                    kernel,
                    kernel_width,
                    kernel_height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' convolve not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = convolve_general(&img, kernel, *kernel_width, *kernel_height)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Pixelate { pixel_size } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' pixelate not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = pixelate(&img, *pixel_size)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Posterize { steps } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' posterize not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = posterize(&img, *steps)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Glare {
                    glare_type,
                    threshold,
                    mix,
                    size,
                    streaks,
                    angle_deg,
                    iterations,
                    sun_x,
                    sun_y,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' glare not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = glare(
                        &img,
                        *glare_type,
                        *threshold,
                        *mix,
                        *size,
                        *streaks,
                        *angle_deg,
                        *iterations,
                        *sun_x,
                        *sun_y,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::BokehBlur => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' bokeh blur not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let bokeh = resolve_image(&values, &node.id, "bokeh")?;
                    let out = bokeh_blur(&img, &bokeh)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Defocus {
                    focus_z,
                    max_blur,
                    scale,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' defocus not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let z = resolve_image(&values, &node.id, "z")?;
                    let out = defocus_blur(&img, &z, *focus_z, *max_blur, *scale)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::VectorBlur { samples, scale } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' vector blur not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let vector = resolve_image(&values, &node.id, "vector")?;
                    let out = vector_blur(&img, &vector, *samples, *scale)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::AntiAliasing { threshold } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' anti-aliasing not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    if !threshold.is_finite() || *threshold < 0.0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' anti-aliasing threshold must be finite and >= 0",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = smaa_edge_smooth(&img, *threshold);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Denoise {
                    sigma_color,
                    sigma_space,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' denoise not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = bilateral_blur(&img, *sigma_color, *sigma_space)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Despeckle => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' despeckle not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = despeckle_median(&img);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Inpaint => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' inpaint not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let mask = resolve_image(&values, &node.id, "mask")?;
                    let out = inpaint_fill(&img, &mask)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Kuwahara { mode, radius } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' kuwahara not implemented on GPU backend (K-CMP3 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = match mode {
                        KuwaharaMode::Classic => kuwahara_classic(&img, *radius),
                        KuwaharaMode::Anisotropic => kuwahara_anisotropic(&img, *radius),
                    };
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ColorCorrection {
                    master,
                    highlights,
                    midtones,
                    shadows,
                    start_midtones,
                    end_midtones,
                    apply_red,
                    apply_green,
                    apply_blue,
                    mask,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' color correction not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let mask_values: Vec<f32> =
                        if incoming.contains_key(&(node.id.clone(), "mask".to_string())) {
                            let mask_img = resolve_image(&values, &node.id, "mask")?;
                            if mask_img.width != img.width || mask_img.height != img.height {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' color correction mask dimensions differ",
                                    node.id
                                ));
                            }
                            mask_img.data.chunks_exact(4).map(|px| px[0]).collect()
                        } else {
                            vec![*mask; (img.width as usize) * (img.height as usize)]
                        };
                    let out = color_correction(
                        &img,
                        master,
                        highlights,
                        midtones,
                        shadows,
                        *start_midtones,
                        *end_midtones,
                        [*apply_red, *apply_green, *apply_blue],
                        &mask_values,
                    );
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Exposure { exposure } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' exposure not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = exposure_grade(&img, *exposure)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                _ => match eval_node_tail(node, ctx, &values, &incoming, backend)? {
                    Some(res) => res,
                    None => unreachable!("all DagNodeKind variants covered"),
                },
            };
            for (socket, value) in out {
                values.insert(format!("{id}.{socket}"), value);
            }
        }
        Ok(values)
    }

    pub fn evaluate_output(
        &self,
        node_id: &str,
        socket: &str,
        inputs: &BTreeMap<AovChannel, FloatImage>,
    ) -> Result<DagValue, String> {
        let all = self.evaluate(inputs)?;
        let key = format!("{node_id}.{socket}");
        all.get(&key).cloned().ok_or_else(|| {
            format!("[CHECK] Compositor DAG has no evaluated output '{key}'")
        })
    }

    pub fn needs_grease_pencil_pass(&self) -> bool {
        self.nodes.iter().any(|n| {
            matches!(
                &n.kind,
                DagNodeKind::AovImageInput {
                    channel: AovChannel::GreasePencil
                }
            ) || matches!(
                &n.kind,
                DagNodeKind::RenderLayers { passes } if passes.iter().any(|p| p == "GreasePencil")
            )
        })
    }

    pub fn apply_to_rgba8(
        &self,
        width: u32,
        height: u32,
        rgba: &mut [u8],
        backend: DagEvalBackend,
    ) -> Result<(), String> {
        self.apply_to_rgba8_with_passes(width, height, rgba, BTreeMap::new(), backend)
    }

    pub fn apply_to_rgba8_with_passes(
        &self,
        width: u32,
        height: u32,
        rgba: &mut [u8],
        mut extra_passes: BTreeMap<String, FloatImage>,
        backend: DagEvalBackend,
    ) -> Result<(), String> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("[CHECK] Compositor DAG RGBA8 dimensions overflow")?;
        if rgba.len() != expected {
            return Err(format!(
                "[CHECK] Compositor DAG RGBA8 buffer len {} != expected {expected}",
                rgba.len()
            ));
        }
        let viewers: Vec<String> = self
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, DagNodeKind::Viewer))
            .map(|n| n.id.clone())
            .collect();
        if viewers.len() != 1 {
            return Err(format!(
                "[CHECK] Compositor DAG RGBA8 application requires exactly one Viewer node, found {}",
                viewers.len()
            ));
        }
        extra_passes.insert(
            "Combined".to_string(),
            FloatImage::from_rgba8(width, height, rgba)?,
        );
        let ctx = DagEvalContext {
            frame: 0,
            time_s: 0.0,
            passes: extra_passes,
            strip: None,
        };
        let all = self.evaluate_ctx(&ctx, backend)?;
        let key = format!("{}.image", viewers[0]);
        let out = all
            .get(&key)
            .and_then(|v| v.as_image())
            .ok_or_else(|| format!("[CHECK] Compositor DAG Viewer output '{key}' is not an image"))?;
        if out.width != width || out.height != height {
            return Err(format!(
                "[CHECK] Compositor DAG Viewer output dimensions {}x{} differ from frame {}x{}",
                out.width, out.height, width, height
            ));
        }
        rgba.copy_from_slice(&out.to_rgba8());
        Ok(())
    }

    pub fn evaluate_final_image(
        &self,
        ctx: &DagEvalContext,
        backend: DagEvalBackend,
    ) -> Result<FloatImage, String> {
        let viewers: Vec<String> = self
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, DagNodeKind::Viewer))
            .map(|n| n.id.clone())
            .collect();
        if viewers.len() != 1 {
            return Err(format!(
                "[CHECK] Compositor DAG final image requires exactly one Viewer node, found {}",
                viewers.len()
            ));
        }
        let all = self.evaluate_ctx(ctx, backend)?;
        let key = format!("{}.image", viewers[0]);
        all.get(&key)
            .and_then(|v| v.as_image())
            .cloned()
            .ok_or_else(|| format!("[CHECK] Compositor DAG Viewer output '{key}' is not an image"))
    }
}

#[cfg(test)]
#[path = "dag_tests/mod.rs"]
mod tests;
